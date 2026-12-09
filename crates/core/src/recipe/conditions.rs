use super::{
    PackName,
    condition_facts::{ConditionFacts, source_format},
    format_family, source_extension,
};
use crate::{Output, PerformanceLimits, Source, job::OmittedVariant};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct VariantConditions {
    #[serde(skip_serializing_if = "Option::is_none")]
    source_formats: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    transparency: Option<Transparency>,
    #[serde(skip_serializing_if = "Option::is_none")]
    min_width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    min_height: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Transparency {
    Transparent,
    Opaque,
}

impl VariantConditions {
    pub(super) fn validate(&self) -> Result<()> {
        if let Some(formats) = &self.source_formats {
            ensure!(!formats.is_empty(), "Liste der Quellformate ist leer");
            for format in formats {
                ensure!(
                    source_extension(format),
                    "Unbekanntes Quellformat: {format}"
                );
            }
        }
        ensure!(
            self.min_width != Some(0) && self.min_height != Some(0),
            "Mindestmaße der Quelle müssen mindestens 1 Pixel betragen"
        );
        Ok(())
    }

    fn matches_format(&self, format: &str) -> bool {
        self.source_formats.as_ref().is_none_or(|formats| {
            formats
                .iter()
                .any(|allowed| format_family(allowed) == format_family(format))
        })
    }

    fn reasons(&self, facts: &ConditionFacts) -> Vec<String> {
        if !self.matches_format(facts.format) {
            let allowed = self
                .source_formats
                .iter()
                .flatten()
                .map(|s| s.to_uppercase())
                .collect::<Vec<_>>()
                .join(", ");
            return vec![format!(
                "Quellformat {}. Erlaubt: {allowed}.",
                facts.format.to_uppercase()
            )];
        }
        let mut reasons = Vec::new();
        match (self.transparency, facts.transparent) {
            (Some(Transparency::Transparent), Some(false)) =>
                reasons.push("Die Quelle ist vollständig deckend. Transparente Pixel sind erforderlich.".into()),
            (Some(Transparency::Opaque), Some(true)) =>
                reasons.push("Die Quelle enthält transparente Pixel. Ein vollständig deckendes Bild ist erforderlich.".into()),
            _ => {}
        }
        if let Some((width, height)) = facts.dimensions {
            if let Some(min) = self.min_width
                && width < min
            {
                reasons.push(format!(
                    "Die Quelle ist {width} px breit. Mindestbreite: {min} px."
                ));
            }
            if let Some(min) = self.min_height
                && height < min
            {
                reasons.push(format!(
                    "Die Quelle ist {height} px hoch. Mindesthöhe: {min} px."
                ));
            }
        }
        reasons
    }
}

/// Filter before deriving any output-specific codec settings or resolving destination names.
pub(crate) fn apply(
    source: &Source,
    outputs: &mut Vec<(Output, Option<PackName>)>,
    limits: &PerformanceLimits,
    omitted: &mut Vec<OmittedVariant>,
) -> Result<()> {
    let mut rules = outputs
        .iter()
        .filter_map(|(_, name)| name.as_ref()?.conditions.as_deref())
        .filter(|rule| **rule != VariantConditions::default())
        .peekable();
    if rules.peek().is_none() {
        return Ok(());
    }
    let name = source
        .archive_member
        .as_deref()
        .map(Path::new)
        .unwrap_or(&source.path);
    let format = source_format(source, name)?;
    let mut need_dimensions = false;
    let mut need_transparency = false;
    for rule in rules.filter(|rule| rule.matches_format(format)) {
        need_dimensions |= rule.min_width.is_some() || rule.min_height.is_some();
        need_transparency |= rule.transparency.is_some();
    }
    let facts =
        ConditionFacts::inspect(source, format, need_dimensions, need_transparency, limits)?;
    let mut next_index = 0;
    outputs.retain(|(_, naming)| {
        let variant_index = next_index;
        next_index += 1;
        let Some(name) = naming else { return true };
        let Some(rule) = &name.conditions else {
            return true;
        };
        let reasons = rule.reasons(&facts);
        if reasons.is_empty() {
            return true;
        }
        omitted.push(OmittedVariant {
            source: source.path.clone(),
            archive_member: source.archive_member.clone(),
            input_bytes: source.bytes.len(),
            variant_index,
            label: name.label.clone(),
            reasons,
        });
        false
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{OriginalAction, Recipe, plan_recipe, run_job};
    use serde_json::json;
    use std::{fs, sync::atomic::AtomicBool};

    fn image(path: &Path, width: u32) -> Result<()> {
        let mut bytes = Vec::new();
        let mut png = png::Encoder::new(&mut bytes, width, 2);
        png.set_color(png::ColorType::Rgb);
        png.set_depth(png::BitDepth::Eight);
        png.write_header()?
            .write_image_data(&vec![128; width as usize * 6])?;
        Ok(fs::write(path, bytes)?)
    }

    #[test]
    fn rejects_invalid_rules_even_before_sources_are_known() -> Result<()> {
        for rule in [
            json!({"min_width":0}),
            json!({"min_height":0}),
            json!({"source_formats":[]}),
            json!({"source_formats":["avif"]}),
        ] {
            let recipe: Recipe = serde_json::from_value(json!({"schema_version":1,
                "outputs":[{"when":rule}]}))?;
            assert!(recipe.validate_settings().is_err());
        }
        let recipe: Recipe = serde_json::from_value(json!({"schema_version":1,
            "outputs":[{"when":{}},{"when":{"source_formats":["jpg","tiff","heif"]}}]}))?;
        recipe.validate_settings()
    }

    #[test]
    fn fully_omitted_images_are_protected_and_perform_no_original_action() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let root = folder.path();
        let active = root.join("Breit.png");
        let other = root.join("Klein.png");
        image(&active, 4)?;
        image(&other, 2)?;
        let bytes = fs::read(&other)?;
        let cancel = AtomicBool::new(false);
        let recipe = serde_json::from_value(json!({"schema_version":1,"original_action":"delete",
            "outputs":[{"name":"Klein","when":{"min_width":3}}]}))?;
        let error = plan_recipe(recipe, root, root, &cancel).err().unwrap();
        assert!(
            format!("{error:#}").contains("Ziel ist eine Quelle"),
            "{error:#}"
        );

        let recipe = serde_json::from_value(json!({"schema_version":1,"original_action":"delete",
            "outputs":[{"folder":"Export","when":{"min_width":20}}]}))?;
        let plan = plan_recipe(recipe, root, root, &cancel)?.unwrap();
        assert_eq!(plan.omitted_variants.len(), 2);
        assert!(plan.inputs.is_empty());
        assert_eq!(plan.estimate_size(&cancel)?.totals.output_bytes, 0);
        let result = run_job(plan)?;
        assert!(result.outputs.is_empty() && result.original_actions.is_empty());
        assert_eq!(result.omitted_variants.len(), 2);
        assert!(active.exists() && fs::read(other)? == bytes && !root.join("Export").exists());
        Ok(())
    }

    #[test]
    fn conditional_replacement_keeps_source_when_only_derivative_applies() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let root = folder.path();
        let source = root.join("Klein.png");
        image(&source, 2)?;
        let original = fs::read(&source)?;
        let recipe =
            serde_json::from_value(json!({"schema_version":1,"original_action":"replace",
            "outputs":[{"when":{"min_width":3}},{"folder":"Kopie","copy_original":true}]}))?;
        let plan = plan_recipe(recipe, root, root, &AtomicBool::new(false))?.unwrap();
        assert_eq!(plan.inputs[0].original_action, OriginalAction::Keep);
        let report = run_job(plan)?;
        assert_eq!(report.outputs.len(), 1);
        assert_eq!(report.omitted_variants.len(), 1);
        assert!(report.original_actions.is_empty());
        assert_eq!(fs::read(&source)?, original);
        assert_eq!(fs::read(root.join("Kopie/Klein.png"))?, original);
        Ok(())
    }
}
