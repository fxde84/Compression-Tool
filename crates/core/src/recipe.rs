use crate::{
    JobPlan, Output, Preset, Resampling, ResizeSettings, Size, Source, check_destination,
    extension, job, read_source, source_from_reader,
};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use time::OffsetDateTime;
use zip::ZipArchive;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub schema_version: u32,
    #[serde(default = "yes")]
    pub preserve_folders: bool,
    pub name: Option<String>,
    pub outputs: Vec<Variant>,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variant {
    #[serde(default)]
    pub folder: String,
    pub format: Option<String>,
    pub name: Option<String>,
    pub preset: Option<Preset>,
    pub quality: Option<u8>,
    pub resize: Option<ResizeSettings>,
}

fn image_extension(ext: &str) -> bool {
    matches!(
        ext,
        "png" | "jpg" | "jpeg" | "jpe" | "webp" | "tif" | "tiff" | "heic" | "heif" | "jxl" | "gif"
    )
}

fn format_family(ext: &str) -> &str {
    match ext {
        "jpe" | "jpeg" => "jpg",
        "tiff" => "tif",
        "heif" => "heic",
        other => other,
    }
}

fn valid_component(name: &str) -> Result<()> {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let device = matches!(
        stem.as_str(),
        "CON" | "NUL" | "AUX" | "PRN" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|p| {
        stem.strip_prefix(p).is_some_and(|n| {
            matches!(
                n,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    });
    ensure!(
        !name.is_empty()
            && !name.ends_with(['.', ' '])
            && !device
            && !name
                .chars()
                .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c)),
        "Ungültiger Dateiname oder Ordnername: {name:?}"
    );
    Ok(())
}

fn relative_path(name: &str) -> Result<PathBuf> {
    let mut path = PathBuf::new();
    for component in name.split('/') {
        valid_component(component)?;
        path.push(component);
    }
    Ok(path)
}

pub(crate) struct PackName {
    pattern: String,
    relative: PathBuf,
    index: usize,
    time: OffsetDateTime,
    root_name: String,
}

pub(crate) struct Target<'a> {
    pub path: &'a Path,
    pub naming: Option<&'a PackName>,
}

impl<'a> Target<'a> {
    pub fn plain(path: &'a Path) -> Self {
        Self { path, naming: None }
    }
    pub fn needs_dimensions(&self) -> bool {
        self.naming.is_some_and(|n| {
            [
                "{width}",
                "{height}",
                "{original_width}",
                "{original_height}",
            ]
            .iter()
            .any(|k| n.pattern.contains(k))
        })
    }
    pub fn resolve(
        self,
        source: &Source,
        original: (u32, u32),
        output: (u32, u32),
    ) -> Result<(PathBuf, bool)> {
        if let Some(n) = self.naming {
            let ext = self
                .path
                .extension()
                .and_then(|s| s.to_str())
                .context("Dateiendung fehlt")?;
            let stem = n.render(ext, original, output)?;
            return check_destination(
                &source.path,
                &self.path.with_file_name(format!("{stem}.{ext}")),
            );
        }
        check_destination(&source.path, self.path)
    }
}

impl PackName {
    fn render(&self, ext: &str, original: (u32, u32), output: (u32, u32)) -> Result<String> {
        let mut name = String::new();
        let mut chars = self.pattern.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '{' if chars.next_if_eq(&'{').is_some() => name.push('{'),
                '}' if chars.next_if_eq(&'}').is_some() => name.push('}'),
                '}' => bail!("Ungepaarte schließende Klammer im Namensmuster"),
                '{' => {
                    let mut key = String::new();
                    loop {
                        match chars.next().context("Unvollständiger Namensbaustein")? {
                            '}' => break,
                            c => key.push(c),
                        }
                    }
                    let value = match key.as_str() {
                        "name" => self
                            .relative
                            .file_stem()
                            .and_then(|p| p.to_str())
                            .context("Originalname fehlt")?
                            .to_owned(),
                        "folder" => self
                            .relative
                            .parent()
                            .and_then(Path::file_name)
                            .and_then(|p| p.to_str())
                            .unwrap_or(&self.root_name)
                            .to_owned(),
                        "format" => ext.to_owned(),
                        "width" => output.0.to_string(),
                        "height" => output.1.to_string(),
                        "original_width" => original.0.to_string(),
                        "original_height" => original.1.to_string(),
                        "index" => self.index.to_string(),
                        "date" => self.time.date().to_string(),
                        "time" => format!(
                            "{:02}-{:02}-{:02}",
                            self.time.hour(),
                            self.time.minute(),
                            self.time.second()
                        ),
                        _ => bail!("Unbekannter Namensbaustein: {{{key}}}"),
                    };
                    name.push_str(&value);
                }
                literal => name.push(literal),
            }
        }
        valid_component(&name)?;
        Ok(name)
    }
}

#[derive(Default)]
pub(crate) struct SourceReader {
    archive: Option<(PathBuf, ZipArchive<File>)>,
}

impl SourceReader {
    fn archive(&mut self, path: &Path) -> Result<&mut ZipArchive<File>> {
        if self.archive.as_ref().is_none_or(|(p, _)| p != path) {
            let archive = ZipArchive::new(File::open(path)?).context("ZIP-Verzeichnis lesen")?;
            ensure!(
                !archive.has_duplicate_names(),
                "ZIP enthält mehrfach denselben Eintragsnamen"
            );
            self.archive = Some((path.to_owned(), archive));
        }
        Ok(&mut self.archive.as_mut().unwrap().1)
    }
    pub fn read(&mut self, path: &Path, member: Option<&str>) -> Result<Source> {
        let Some(member) = member else {
            return read_source(path);
        };
        let file = self
            .archive(path)?
            .by_name(member)
            .with_context(|| format!("ZIP-Eintrag öffnen: {member}"))?;
        ensure!(
            file.is_file() && !file.is_symlink(),
            "ZIP-Eintrag ist keine Bilddatei: {member}"
        );
        let size = file.size();
        let source = source_from_reader(path.to_owned(), Some(member.to_owned()), file, size)
            .with_context(|| format!("ZIP-Eintrag lesen: {member}"))?;
        ensure!(
            source.bytes.len() as u64 == size,
            "ZIP-Eintrag ist unvollständig: {member}"
        );
        Ok(source)
    }
}

struct Entry {
    path: PathBuf,
    relative: PathBuf,
    member: Option<String>,
}

fn folder_entries(root: &Path, excluded: &[PathBuf], cancelled: &AtomicBool) -> Result<Vec<Entry>> {
    let mut pending = vec![root.to_owned()];
    let mut entries = Vec::new();
    while let Some(dir) = pending.pop() {
        for item in
            fs::read_dir(&dir).with_context(|| format!("Ordner lesen: {}", dir.display()))?
        {
            if cancelled.load(Ordering::Relaxed) {
                return Ok(entries);
            }
            let item = item?;
            let ty = item.file_type()?;
            let path = item.path();
            if ty.is_dir() {
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    // Junctions can point back to a parent without being symbolic links.
                    if item.metadata()?.file_attributes() & 0x400 != 0 {
                        continue;
                    }
                }
                if !excluded.contains(&job::path_key(&path)?) {
                    pending.push(path);
                }
            } else if ty.is_file() && image_extension(&extension(&path)) {
                entries.push(Entry {
                    relative: path.strip_prefix(root)?.into(),
                    path,
                    member: None,
                });
            }
        }
    }
    Ok(entries)
}

fn zip_entries(path: &Path, cancelled: &AtomicBool) -> Result<Vec<Entry>> {
    let mut reader = SourceReader::default();
    let zip = reader.archive(path)?;
    let mut entries = Vec::new();
    let mut names = std::collections::HashSet::new();
    for i in 0..zip.len() {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(entries);
        }
        let item = zip.by_index_data(i)?;
        if !item.is_file() || item.is_symlink() {
            continue;
        }
        let member = item.name()?.into_owned();
        if !image_extension(&extension(Path::new(&member))) {
            continue;
        }
        let portable = member.replace('\\', "/");
        let relative = relative_path(portable.trim_start_matches("./"))?;
        ensure!(
            names.insert(relative.clone()),
            "Mehrdeutiger relativer Bildpfad im ZIP: {}",
            relative.display()
        );
        entries.push(Entry {
            path: path.to_owned(),
            relative,
            member: Some(member),
        });
    }
    if let Some(stem) = path.file_stem()
        && entries
            .iter()
            .all(|e| e.relative.parent().is_some_and(|p| p.starts_with(stem)))
    {
        for entry in &mut entries {
            entry.relative = entry.relative.strip_prefix(stem)?.into();
        }
    }
    Ok(entries)
}

pub fn plan_recipe(
    recipe: Recipe,
    input: &Path,
    output: &Path,
    cancelled: &AtomicBool,
) -> Result<Option<JobPlan>> {
    ensure!(recipe.schema_version == 1, "Unbekannte Rezeptversion");
    ensure!(!recipe.outputs.is_empty(), "Rezept enthält keine Ausgaben");
    let input = std::path::absolute(input)?;
    let output = std::path::absolute(output)?;
    let root = job::path_key(&output)?;
    let mut folders = Vec::new();
    for variant in &recipe.outputs {
        let folder = if variant.folder.is_empty() {
            output.clone()
        } else {
            output.join(relative_path(&variant.folder)?)
        };
        if let Some(ext) = &variant.format {
            ensure!(
                image_extension(ext) || ext == "avif",
                "Unbekanntes Zielformat: {ext}"
            );
        }
        folders.push(folder);
    }
    let is_folder = input.is_dir();
    let mut entries = if is_folder {
        let input_key = job::path_key(&input)?;
        let excludes = if input_key == root {
            folders
                .iter()
                .map(|f| job::path_key(f))
                .collect::<Result<Vec<_>>>()?
        } else {
            vec![root.clone()]
        };
        folder_entries(&input, &excludes, cancelled)?
    } else {
        ensure!(
            extension(&input) == "zip",
            "Rezeptquelle muss ein Ordner oder ZIP sein"
        );
        zip_entries(&input, cancelled)?
    };
    if cancelled.load(Ordering::Relaxed) {
        return Ok(None);
    }
    ensure!(
        !entries.is_empty(),
        "Keine unterstützten Bilddateien in {}",
        input.display()
    );
    entries.sort_by(|a, b| a.relative.cmp(&b.relative));
    let time = OffsetDateTime::now_utc();
    let root_name = if is_folder {
        input.file_name()
    } else {
        input.file_stem()
    }
    .and_then(|p| p.to_str())
    .unwrap_or("")
    .to_owned();
    let mut inputs = Vec::new();
    for (i, e) in entries.into_iter().enumerate() {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let mut outputs = Vec::new();
        for (variant, folder) in recipe.outputs.iter().zip(&folders) {
            let mut dir = folder.clone();
            if recipe.preserve_folders
                && let Some(parent) = e.relative.parent()
            {
                for component in parent.iter() {
                    valid_component(
                        component
                            .to_str()
                            .context("Ordnername ist kein Unicode-Text")?,
                    )?;
                }
                dir.push(parent);
            }
            let file = e.relative.file_name().context("Dateiname fehlt")?;
            let mut destination = dir.join(file);
            if let Some(ext) = &variant.format {
                destination.set_extension(ext);
            }
            let naming = PackName {
                pattern: variant
                    .name
                    .as_ref()
                    .or(recipe.name.as_ref())
                    .map_or("{name}", String::as_str)
                    .to_owned(),
                relative: e.relative.clone(),
                index: i + 1,
                time,
                root_name: root_name.clone(),
            };
            let src_ext = extension(&e.relative);
            let dest_ext = extension(&destination);
            let source_format = format_family(&src_ext);
            let target_format = format_family(&dest_ext);
            let resize = variant.resize.or_else(|| {
                (source_format != target_format
                    && source_format != "jxl"
                    && !(source_format == "jpg" && target_format == "jxl"))
                    .then_some(ResizeSettings {
                        size: Size::Percent { percent: 100.0 },
                        allow_upscale: false,
                        resampling: Resampling::Nearest,
                        metadata: Default::default(),
                    })
            });
            outputs.push((
                Output {
                    destination,
                    resize,
                    preset: variant.preset,
                    quality: variant.quality,
                },
                Some(naming),
            ));
        }
        inputs.push(job::BatchInput {
            source: e.path,
            archive_member: e.member,
            outputs,
        });
    }
    job::plan_inputs(inputs, Path::new(""), cancelled, Some(root))
}
