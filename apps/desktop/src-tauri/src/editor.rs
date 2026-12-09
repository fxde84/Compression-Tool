use anyhow::{Context, Result, ensure};
use compression_core::Recipe;
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};
use tauri::Window;
use tauri_plugin_dialog::DialogExt;
use tempfile::NamedTempFile;

pub fn parse_draft(draft: Value) -> Result<Recipe> {
    ensure!(draft.is_object(), "Das Rezept muss ein JSON-Objekt sein.");
    let recipe: Recipe = serde_json::from_value(draft).context("Rezeptfelder lesen")?;
    recipe.validate_settings()?;
    Ok(recipe)
}

// Serde also accepts positional struct fields and object-form unit enums. Compare
// their shape with the typed recipe so the editor always receives named fields.
fn needs_normalization(value: &Value, named: &Value) -> bool {
    match value {
        Value::Array(items) => named.as_array().is_none_or(|expected| {
            items
                .iter()
                .zip(expected)
                .any(|(item, field)| needs_normalization(item, field))
        }),
        Value::Object(fields) => {
            named.is_string()
                || fields
                    .iter()
                    .any(|(key, item)| needs_normalization(item, &named[key]))
        }
        _ => false,
    }
}

fn read_recipe(path: &Path) -> Result<Value> {
    ensure!(
        path.is_absolute(),
        "Bitte den vollständigen Pfad der Rezeptdatei wählen."
    );
    let bytes =
        std::fs::read(path).with_context(|| format!("Rezept öffnen: {}", path.display()))?;
    // Validate the original text so duplicate fields are handled exactly as in the CLI.
    let recipe: Recipe = serde_json::from_slice(&bytes).context("JSON-Rezept lesen")?;
    recipe.validate_settings()?;
    // Keep omissions and explicit defaults in ordinary named JSON unchanged.
    let draft: Value = serde_json::from_slice(&bytes)?;
    let named = serde_json::to_value(recipe)?;
    Ok(if needs_normalization(&draft, &named) {
        named
    } else {
        draft
    })
}

fn write_recipe(path: &Path, draft: &Value) -> Result<()> {
    ensure!(
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json")),
        "Bitte eine Datei mit der Endung .json wählen."
    );
    let mut temporary = NamedTempFile::new_in(path.parent().context("Rezeptordner fehlt")?)?;
    serde_json::to_writer_pretty(temporary.as_file_mut(), draft)?;
    temporary.write_all(b"\n")?;
    temporary.as_file().sync_all()?;
    temporary.persist(path)?;
    Ok(())
}

#[tauri::command]
pub async fn read_editor_recipe(path: PathBuf) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || read_recipe(&path))
        .await
        .context("Rezept laden")
        .and_then(|result| result)
        .map_err(|error| format!("{error:#}"))
}

#[tauri::command]
pub async fn save_editor_recipe(
    window: Window,
    draft: Value,
    english: Option<bool>,
) -> Result<Option<PathBuf>, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<_> {
        parse_draft(draft.clone())?;
        let (title, file_name, filter) = if english.unwrap_or_default() {
            ("Save recipe", "Recipe.json", "JSON recipe")
        } else {
            ("Rezept speichern", "Rezept.json", "JSON-Rezept")
        };
        let selection = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title(title)
            .set_file_name(file_name)
            .add_filter(filter, &["json"])
            .blocking_save_file();
        let Some(selection) = selection else {
            return Ok(None);
        };
        let path = selection
            .into_path()
            .context("Lokalen Speicherpfad lesen")?;
        write_recipe(&path, &draft)
            .with_context(|| format!("Rezept speichern: {}", path.display()))?;
        Ok(Some(path))
    })
    .await
    .context("Rezept speichern")
    .and_then(|result| result)
    .map_err(|error| format!("{error:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    #[test]
    fn editor_round_trip_keeps_optional_recipe_fields() -> Result<()> {
        let draft = json!({"schema_version":1,"preserve_folders":false,
            "missing_title":{"use":"text","text":"Größe"},"name":"{index}_{title}",
            "outputs":[{"label":"Vorschau / Größe M","name":"{name}_m","format":"webp","folder":"Web","quality":78,"skip_if_larger":false,
                "when":{"source_formats":["jpg","png"],"transparency":"opaque","min_width":400,"min_height":120},
                "resize":{"size":{"mode":"percent","percent":31.75},"resampling":"nearest",
                    "metadata":{"exif":true,"xmp":true,"xmp_conflict":"prefer_tag_700"}}},
                {"copy_original":true,"folder":"Master"}]});
        let temp = tempfile::tempdir()?;
        let file = temp.path().join("Größen.JSON");
        fs::write(&file, b"old contents")?;
        let recipe = parse_draft(draft.clone())?;
        assert_eq!(
            recipe.outputs[0].label.as_deref(),
            Some("Vorschau / Größe M")
        );
        assert_eq!(recipe.outputs[0].name.as_deref(), Some("{name}_m"));
        assert!(
            serde_json::to_value(recipe)?["outputs"][1]
                .get("label")
                .is_none()
        );
        write_recipe(&file, &draft)?;
        assert_eq!(read_recipe(&file)?, draft);
        let image = temp.path().join("Foto.png");
        fs::write(&image, b"original")?;
        assert!(write_recipe(&image, &draft).is_err());
        assert_eq!(fs::read(image)?, b"original");
        fs::write(
            &file,
            br#"{"schema_version":1,"schema_version":1,"outputs":[{}]}"#,
        )?;
        assert!(read_recipe(&file).is_err());
        Ok(())
    }

    #[test]
    fn editor_imports_positionally_encoded_cli_recipes_as_named_fields() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let file = temp.path().join("Positionen.json");
        let size = json!({"mode":"percent","percent":100});
        for draft in [
            json!({"schema_version":1,"outputs":[[null,"Web","png",null,null,null,null]]}),
            json!({"schema_version":1,"outputs":[{"format":"png","resize":[size,false,"smooth",{}]}]}),
            json!({"schema_version":1,"outputs":[{"format":"png","resize":{"size":size,"metadata":[true,false,"prefer_native"]}}]}),
            json!([1,"keep",false,false,true,null,null,{"use":"original_name"},[[null,"Web","png",null,null,null,[size,false,"smooth",{}]]]]),
        ] {
            fs::write(&file, serde_json::to_vec(&draft)?)?;
            let cli_recipe: Recipe = serde_json::from_value(draft)?;
            let editable = read_recipe(&file)?;
            assert!(editable.is_object());
            let variant = &editable["outputs"][0];
            assert!(variant.is_object());
            if !variant["resize"].is_null() {
                assert!(variant["resize"].is_object());
                assert!(variant["resize"]["size"].is_object());
                assert!(!variant["resize"]["metadata"].is_array());
            }
            assert_eq!(
                serde_json::to_value(parse_draft(editable)?)?,
                serde_json::to_value(cli_recipe)?
            );
        }
        Ok(())
    }
}
