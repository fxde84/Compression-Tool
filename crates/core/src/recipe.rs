mod condition_facts;
pub(crate) mod conditions;
mod file_info;

use crate::{
    JobPlan, Output, Preset, ResizeSettings, Source, check_destination, extension, job,
    read_source_sized, source_from_reader,
};
use anyhow::{Context, Result, bail, ensure};
use file_info::FileDates;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs::{self, File},
    io::{Read, Seek},
    num::NonZeroU8,
    path::{Path, PathBuf},
    sync::Arc,
    sync::atomic::{AtomicBool, Ordering},
};
use time::OffsetDateTime;
use zip::ZipArchive;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub schema_version: u32,
    #[serde(default)]
    pub original_action: crate::OriginalAction,
    #[serde(default)]
    pub use_input_folder: bool,
    #[serde(default)]
    pub skip_if_larger: bool,
    #[serde(default = "yes")]
    pub preserve_folders: bool,
    pub name: Option<String>,
    pub batch_title: Option<String>,
    #[serde(default)]
    pub missing_title: MissingTitle,
    pub outputs: Vec<Variant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copyright: Option<crate::CopyrightEdit>,
    // Append optional fields to preserve positionally encoded schema-v1 data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series_crop: Option<crate::SeriesCropSettings>,
}

impl Recipe {
    fn output_templates(&self, output: &Path) -> Result<Vec<(PathBuf, Arc<Template>)>> {
        ensure!(self.schema_version == 1, "Unbekannte Rezeptversion");
        ensure!(!self.outputs.is_empty(), "Rezept enthält keine Ausgaben");
        if let Some(crop) = self.series_crop {
            crop.validate()?;
        }
        if let Some(edit) = &self.copyright {
            edit.validate()?;
        }
        if let MissingTitle::Text { text } = &self.missing_title {
            ensure!(
                !text.trim().is_empty(),
                "Ersatztext für fehlende Bildtitel ist leer"
            );
        }
        self.outputs
            .iter()
            .map(|variant| {
                if let Some(conditions) = &variant.when {
                    conditions.validate()?;
                }
                let folder = variant.directory(output)?;
                ensure!(
                    !variant.copy_original
                        || (variant.format.is_none()
                            && variant.preset.is_none()
                            && variant.quality.is_none()
                            && variant.max_bytes.is_none()
                            && variant.min_quality.is_none()
                            && variant.resize.is_none()),
                    "Originalkopie erlaubt keine Format-, Preset-, Qualitäts- oder Größenänderung"
                );
                if let Some(preset) = variant.preset {
                    preset.validate_webp(
                        variant.format.as_deref(),
                        variant.quality,
                        variant.max_bytes,
                    )?;
                }
                limit_qualities(
                    variant.format.as_deref(),
                    variant.max_bytes,
                    variant.min_quality,
                    variant.quality,
                )?;
                ensure!(
                    variant.max_bytes.is_none() || !variant.preset.is_some_and(Preset::is_png_only),
                    "Ein PNG-Preset kann kein Dateigrößenlimit für JPEG oder WebP verwenden"
                );
                if let Some(ext) = &variant.format {
                    ensure!(
                        image_extension(ext) || ext == "avif",
                        "Unbekanntes Zielformat: {ext}"
                    );
                    ensure!(
                        !variant.preset.is_some_and(Preset::is_png_only) || ext == "png",
                        "Dieses PNG-Preset erfordert PNG als Zielformat"
                    );
                }
                let pattern = variant
                    .name
                    .as_deref()
                    .or(self.name.as_deref())
                    .unwrap_or("{name}");
                Ok((folder, Arc::new(Template::parse(pattern)?)))
            })
            .collect()
    }

    /// Validate source-independent settings before persisting a reusable recipe.
    pub fn validate_settings(&self) -> Result<()> {
        self.output_templates(Path::new(""))?;
        for (index, variant) in self.outputs.iter().enumerate() {
            if let Some(resize) = variant.resize {
                resize.photo_edit.validate()?;
                resize
                    .size
                    .validate()
                    .with_context(|| format!("Ausgabe {}: Größenangabe prüfen", index + 1))?;
            }
            ensure!(
                variant.quality.is_none_or(|value| value <= 100),
                "Ausgabe {}: Qualität muss zwischen 0 und 100 liegen",
                index + 1
            );
        }
        Ok(())
    }

    pub fn files_output_directory(
        &self,
        files: &[PathBuf],
        explicit: Option<&Path>,
    ) -> Result<PathBuf> {
        let first = files.first().context("Keine Bilddateien ausgewählt")?;
        if let Some(output) = explicit {
            return Ok(output.to_owned());
        }
        ensure!(
            self.use_input_folder,
            "Zielordner fehlt: --output angeben oder use_input_folder im Rezept aktivieren"
        );
        let first = std::path::absolute(first)?;
        let parent = first.parent().context("Ordner der Eingabedatei fehlt")?;
        let key = job::path_key(parent)?;
        for path in &files[1..] {
            let path = std::path::absolute(path)?;
            ensure!(
                job::path_key(path.parent().context("Ordner der Eingabedatei fehlt")?)? == key,
                "Die Bilder liegen in verschiedenen Ordnern. Bitte einen gemeinsamen Zielordner wählen."
            );
        }
        Ok(parent.to_owned())
    }

    pub fn output_directory(&self, input: &Path, explicit: Option<&Path>) -> Result<PathBuf> {
        if let Some(path) = explicit {
            return Ok(path.to_owned());
        }
        ensure!(
            self.use_input_folder,
            "Zielordner fehlt: --output angeben oder use_input_folder im Rezept aktivieren"
        );
        let input = std::path::absolute(input)?;
        if input.is_dir() {
            Ok(input)
        } else {
            Ok(input
                .parent()
                .context("Ordner der Eingabedatei fehlt")?
                .to_owned())
        }
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(tag = "use", rename_all = "snake_case", deny_unknown_fields)]
pub enum MissingTitle {
    #[default]
    OriginalName,
    Text {
        text: String,
    },
    Index {
        #[serde(default = "three_digits")]
        digits: NonZeroU8,
    },
}

fn three_digits() -> NonZeroU8 {
    NonZeroU8::new(3).unwrap()
}

struct PhotoNaming {
    batch_title: Option<String>,
    missing_title: MissingTitle,
}

enum Part {
    Literal(String),
    Field(String),
}

struct Template(Vec<Part>);

impl Template {
    fn parse(pattern: &str) -> Result<Self> {
        let mut parts = Vec::new();
        let mut literal = String::new();
        let mut chars = pattern.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '{' if chars.next_if_eq(&'{').is_some() => literal.push('{'),
                '}' if chars.next_if_eq(&'}').is_some() => literal.push('}'),
                '}' => bail!("Ungepaarte schließende Klammer im Namensmuster"),
                '{' => {
                    if !literal.is_empty() {
                        parts.push(Part::Literal(std::mem::take(&mut literal)))
                    }
                    let mut key = String::new();
                    loop {
                        match chars.next().context("Unvollständiger Namensbaustein")? {
                            '}' => break,
                            c => key.push(c),
                        }
                    }
                    parts.push(Part::Field(key));
                }
                c => literal.push(c),
            }
        }
        if !literal.is_empty() {
            parts.push(Part::Literal(literal));
        }
        Ok(Self(parts))
    }

    fn uses(&self, keys: &[&str]) -> bool {
        self.0
            .iter()
            .any(|p| matches!(p,Part::Field(name) if keys.contains(&name.as_str())))
    }
}

fn yes() -> bool {
    true
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Variant {
    pub skip_if_larger: Option<bool>,
    #[serde(default)]
    pub folder: String,
    pub format: Option<String>,
    pub name: Option<String>,
    pub preset: Option<Preset>,
    pub quality: Option<u8>,
    pub resize: Option<ResizeSettings>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub copy_original: bool,
    /// Optional display name in the recipe editor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_quality: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<Arc<conditions::VariantConditions>>,
}

impl Variant {
    fn directory(&self, output: &Path) -> Result<PathBuf> {
        if self.folder.is_empty() {
            Ok(output.to_owned())
        } else {
            Ok(output.join(relative_path(&self.folder)?))
        }
    }
}

fn image_extension(ext: &str) -> bool {
    matches!(
        ext,
        "png" | "jpg" | "jpeg" | "jpe" | "webp" | "tif" | "tiff" | "heic" | "heif" | "jxl" | "gif"
    )
}

fn source_extension(ext: &str) -> bool {
    ext == "psd" || image_extension(ext)
}

pub fn is_recipe_image(path: &Path) -> bool {
    source_extension(&extension(path))
}

fn format_family(ext: &str) -> &str {
    match ext {
        "jpe" | "jpeg" => "jpg",
        "tiff" => "tif",
        "heif" => "heic",
        other => other,
    }
}

/// Validate a recipe before sources are known and resolve the range again for its actual format.
pub(crate) fn limit_qualities(
    format: Option<&str>,
    max_bytes: Option<u64>,
    min_quality: Option<u8>,
    quality: Option<u8>,
) -> Result<Option<(u8, u8)>> {
    let Some(bytes) = max_bytes else {
        ensure!(
            min_quality.is_none(),
            "Mindestqualität erfordert ein Dateigrößenlimit"
        );
        return Ok(None);
    };
    ensure!(
        bytes > 0,
        "Das Dateigrößenlimit muss mindestens 1 Byte betragen"
    );
    let format = format.map(format_family);
    ensure!(
        matches!(format, None | Some("jpg" | "webp")),
        "Dateigrößenlimit erfordert eine JPEG- oder WebP-Ausgabe"
    );
    let floor = u8::from(format == Some("jpg"));
    let min = min_quality.unwrap_or(floor);
    let max = quality.unwrap_or(100);
    ensure!(
        min >= floor && min <= max && max <= 100,
        "Mindest- und Höchstqualität müssen zwischen {floor} und 100 liegen, mit Mindestqualität ≤ Höchstqualität"
    );
    Ok(Some((min, max)))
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
    conditions: Option<Arc<conditions::VariantConditions>>,
    label: Option<String>,
    file_dates: FileDates,
    template: Arc<Template>,
    photo: Arc<PhotoNaming>,
    relative: PathBuf,
    index: usize,
    time: OffsetDateTime,
    root_name: String,
}

pub(crate) struct Target<'a> {
    pub path: &'a Path,
    pub allow_replacement: bool,
    pub naming: Option<&'a PackName>,
    pub skip_if_larger: bool,
    pub max_bytes: Option<u64>,
    pub min_quality: Option<u8>,
    pub copyright: Option<&'a crate::CopyrightEdit>,
}

impl<'a> Target<'a> {
    pub fn plain(path: &'a Path) -> Self {
        Self {
            path,
            allow_replacement: false,
            naming: None,
            skip_if_larger: false,
            max_bytes: None,
            min_quality: None,
            copyright: None,
        }
    }
    pub fn from_plan(plan: &'a crate::Plan) -> Self {
        Self {
            skip_if_larger: plan.skip_if_larger,
            max_bytes: plan.max_bytes,
            min_quality: plan.min_quality,
            copyright: plan.copyright.as_ref().map(|notice| &notice.edit),
            ..Self::plain(&plan.destination)
        }
    }
    pub fn plan_copyright(&self, source: &Source) -> Result<Option<crate::PlannedCopyright>> {
        let Some(edit) = self.copyright else {
            return Ok(None);
        };
        ensure!(
            matches!(
                extension(self.path).as_str(),
                "jpg" | "jpeg" | "jpe" | "png" | "webp"
            ),
            "Copyright-Bearbeitung unterstützt JPEG, statisches PNG und statisches WebP als Ziel"
        );
        let change = crate::copyright::inspect(&source.bytes, edit)?;
        Ok(Some(crate::PlannedCopyright {
            edit: edit.clone(),
            change,
        }))
    }
    pub fn needs_dimensions(&self) -> bool {
        self.naming.is_some_and(|n| {
            n.template
                .uses(&["width", "height", "original_width", "original_height"])
        })
    }
    pub fn needs_photo(&self) -> bool {
        self.naming
            .is_some_and(|n| n.template.uses(&["title", "capture_date", "capture_time"]))
    }
    pub fn photo_values(
        &self,
        source: &Source,
        tags: &crate::photo::Tags,
        policy: crate::XmpConflict,
    ) -> Result<crate::photo::Values> {
        let Some(n) = self.naming else {
            return Ok(Default::default());
        };
        tags.values(
            &source.bytes,
            policy,
            n.template.uses(&["title"]),
            n.template.uses(&["capture_date", "capture_time"]),
        )
    }
    pub fn resolve(
        &self,
        source: &Source,
        original: (u32, u32),
        output: (u32, u32),
        photo: &crate::photo::Values,
    ) -> Result<(PathBuf, bool)> {
        if let Some(n) = self.naming {
            let ext = self
                .path
                .extension()
                .and_then(|s| s.to_str())
                .context("Dateiendung fehlt")?;
            let stem = n.render(ext, original, output, photo, source.bytes.len())?;
            return check_destination(
                &source.path,
                &self.path.with_file_name(format!("{stem}.{ext}")),
                self.allow_replacement,
            );
        }
        check_destination(&source.path, self.path, self.allow_replacement)
    }
}

impl PackName {
    fn original_name(&self) -> Result<&str> {
        self.relative
            .file_stem()
            .and_then(|p| p.to_str())
            .context("Originalname fehlt")
    }

    fn render(
        &self,
        ext: &str,
        original: (u32, u32),
        output: (u32, u32),
        photo: &crate::photo::Values,
        source_bytes: usize,
    ) -> Result<String> {
        let mut name = String::new();
        for part in &self.template.0 {
            match part {
                Part::Field(key) => {
                    let value = match key.as_str() {
                        "name" => self.original_name()?.to_owned(),
                        "batch_title" => self
                            .photo
                            .batch_title
                            .as_deref()
                            .filter(|v| !v.trim().is_empty())
                            .context("Stapelbezeichnung batch_title fehlt im Rezept")?
                            .to_owned(),
                        "title" => match &photo.title {
                            Some(v) => v.clone(),
                            None => match &self.photo.missing_title {
                                MissingTitle::OriginalName => self.original_name()?.to_owned(),
                                MissingTitle::Text { text } => text.clone(),
                                MissingTitle::Index { digits } => format!(
                                    "{:0width$}",
                                    self.index,
                                    width = usize::from(digits.get())
                                ),
                            },
                        },
                        "capture_date" => photo.date.context("Aufnahmedatum fehlt")?.to_string(),
                        "capture_time" => {
                            let t = photo
                                .time
                                .context("Aufnahmezeit fehlt in den Bildmetadaten")?;
                            format!("{:02}-{:02}-{:02}", t.hour(), t.minute(), t.second())
                        }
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
                        "created_date" => self
                            .file_dates
                            .created
                            .context("Erstellungsdatum der Quelldatei fehlt")?
                            .to_string(),
                        "accessed_date" => self
                            .file_dates
                            .accessed
                            .context("Zugriffsdatum der Quelldatei fehlt")?
                            .to_string(),
                        "size_bytes" => source_bytes.to_string(),
                        "size_kb" => file_info::decimal_size(source_bytes, 1000),
                        "size_auto" => file_info::auto_size(source_bytes),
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
                Part::Literal(text) => name.push_str(text),
            }
        }
        valid_component(&name)?;
        Ok(name)
    }
}

#[derive(Default)]
pub(crate) struct SourceReader {
    archive: Option<(PathBuf, MemberArchive)>,
}

struct MemberArchive {
    zip: ZipArchive<File>,
    // UTF-8 names already have a direct index in the library. Cache the
    // additional decoded names so that a legacy alias never shadows a member.
    legacy_names: HashMap<String, Option<usize>>,
}

impl MemberArchive {
    fn image_index(&self, member: &str) -> Result<usize> {
        let index = if let Some(index) = self.legacy_names.get(member) {
            index.with_context(|| format!("Mehrdeutiger Eintragsname im ZIP: {member}"))?
        } else {
            self.zip
                .index_for_name_raw(member.as_bytes())
                .with_context(|| format!("ZIP-Eintrag fehlt: {member}"))?
        };
        let entry = self.zip.by_index_data(index)?;
        ensure!(
            entry.is_file() && !entry.is_symlink(),
            "ZIP-Eintrag ist keine Bilddatei: {member}"
        );
        Ok(index)
    }
}

fn open_archive<R: Read + Seek>(reader: R) -> Result<ZipArchive<R>> {
    let archive = ZipArchive::new(reader).context("ZIP-Verzeichnis lesen")?;
    ensure!(
        !archive.has_duplicate_names(),
        "ZIP enthält mehrfach denselben Eintragsnamen"
    );
    Ok(archive)
}

impl SourceReader {
    fn archive(&mut self, path: &Path) -> Result<&mut MemberArchive> {
        if self.archive.as_ref().is_none_or(|(p, _)| p != path) {
            let zip = open_archive(File::open(path)?)?;
            let mut legacy_names = HashMap::new();
            for index in 0..zip.len() {
                let entry = zip.by_index_data(index)?;
                if let Ok(name) = entry.name()
                    && name.as_bytes() != entry.name_raw()
                {
                    let unique = zip
                        .index_for_name_raw(name.as_bytes())
                        .is_none()
                        .then_some(index);
                    legacy_names
                        .entry(name.into_owned())
                        .and_modify(|slot| *slot = None)
                        .or_insert(unique);
                }
            }
            self.archive = Some((path.to_owned(), MemberArchive { zip, legacy_names }));
        }
        Ok(&mut self.archive.as_mut().unwrap().1)
    }
    pub fn read(&mut self, path: &Path, member: Option<&str>) -> Result<Source> {
        self.read_sized(path, member, None)
    }

    pub(crate) fn byte_len(&mut self, path: &Path, member: Option<&str>) -> Result<u64> {
        if let Some(member) = member {
            let archive = self.archive(path)?;
            let index = archive.image_index(member)?;
            return Ok(archive.zip.by_index_data(index)?.size());
        }
        let metadata =
            fs::metadata(path).with_context(|| format!("Quelle öffnen: {}", path.display()))?;
        ensure!(metadata.is_file(), "Quelle ist keine reguläre Datei");
        Ok(metadata.len())
    }

    pub(crate) fn read_sized(
        &mut self,
        path: &Path,
        member: Option<&str>,
        expected_len: Option<usize>,
    ) -> Result<Source> {
        let Some(member) = member else {
            return read_source_sized(path, expected_len);
        };
        let archive = self.archive(path)?;
        let index = archive.image_index(member)?;
        let file = archive
            .zip
            .by_index(index)
            .with_context(|| format!("ZIP-Eintrag öffnen: {member}"))?;
        let size = file.size();
        let source = source_from_reader(
            path.to_owned(),
            Some(member.to_owned()),
            file,
            size,
            expected_len,
        )
        .with_context(|| format!("ZIP-Eintrag lesen: {member}"))?;
        ensure!(
            source.bytes.len() as u64 == size,
            "ZIP-Eintrag ist unvollständig: {member}"
        );
        Ok(source)
    }
}

struct Entry {
    dates: FileDates,
    input_bytes: u64,
    path: PathBuf,
    relative: PathBuf,
    member: Option<String>,
}

fn folder_key(relative: &Path) -> Option<String> {
    let text = relative.to_str()?;
    // On Unix a backslash can be a literal filename character.
    Some(if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.to_owned()
    })
}

/// Stable identifier shared by source discovery and the rows of a container plan.
pub fn recipe_source_selection_key(
    input: &Path,
    source: &Path,
    archive_member: Option<&str>,
) -> Result<String> {
    if let Some(member) = archive_member {
        return Ok(member.to_owned());
    }
    let root = std::path::absolute(input)?;
    folder_key(source.strip_prefix(root)?).context("Quellenschlüssel ist kein Unicode-Text")
}

struct SelectedSources<'a> {
    keys: BTreeSet<&'a str>,
    directories: HashSet<&'a str>,
}

impl<'a> SelectedSources<'a> {
    fn new(keys: &'a [String]) -> Result<Self> {
        ensure!(
            !keys.is_empty(),
            "Keine Bilder aus dem Ordner oder ZIP ausgewählt"
        );
        let keys: BTreeSet<_> = keys.iter().map(String::as_str).collect();
        let directories = keys
            .iter()
            .flat_map(|&key| key.match_indices('/').map(move |(i, _)| &key[..i]))
            .collect();
        Ok(Self { keys, directories })
    }

    fn verify(mut self, entries: &[Entry]) -> Result<()> {
        for entry in entries {
            if let Some(member) = &entry.member {
                self.keys.remove(member.as_str());
            } else if let Some(key) = folder_key(&entry.relative) {
                self.keys.remove(key.as_str());
            }
        }
        if let Some(key) = self.keys.first() {
            bail!("Ausgewählte Quelle fehlt oder ist nicht mehr verfügbar: {key}");
        }
        Ok(())
    }
}

fn folder_entries(
    root: &Path,
    excluded: &[PathBuf],
    need_dates: bool,
    selection: Option<&SelectedSources<'_>>,
    cancelled: &AtomicBool,
) -> Result<Vec<Entry>> {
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
            let path = item.path();
            let relative = path.strip_prefix(root)?;
            let (include_file, enter_directory) = if let Some(selected) = selection {
                let Some(key) = folder_key(relative) else {
                    continue;
                };
                (
                    selected.keys.contains(key.as_str()),
                    selected.directories.contains(key.as_str()),
                )
            } else {
                (true, true)
            };
            if !include_file && !enter_directory {
                continue;
            }
            let ty = item.file_type()?;
            if enter_directory && ty.is_dir() {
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
            } else if include_file && ty.is_file() && is_recipe_image(&path) {
                let metadata = item
                    .metadata()
                    .with_context(|| format!("Dateiangaben lesen: {}", path.display()))?;
                entries.push(Entry {
                    input_bytes: metadata.len(),
                    dates: if need_dates {
                        FileDates::from_metadata(&metadata)
                    } else {
                        FileDates::default()
                    },
                    relative: relative.into(),
                    path,
                    member: None,
                });
            }
        }
    }
    Ok(entries)
}

fn zip_entries(
    path: &Path,
    need_dates: bool,
    selection: Option<&SelectedSources<'_>>,
    listing: bool,
    cancelled: &AtomicBool,
) -> Result<Vec<Entry>> {
    let file = File::open(path)?;
    let mut zip = open_archive(&file)?;
    let mut entries = Vec::new();
    let mut names = HashSet::new();
    let mut common_root = path.file_stem();
    for i in 0..zip.len() {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(entries);
        }
        let item = zip.by_index_data(i)?;
        if !item.is_file() || item.is_symlink() {
            continue;
        }
        let member = item.name()?.into_owned();
        if !is_recipe_image(Path::new(&member)) {
            continue;
        }
        let portable = member.replace('\\', "/");
        let portable = portable.trim_start_matches("./");
        // Keep the pack layout stable even when only pictures in one folder are selected.
        if let Some(stem) = common_root
            && !Path::new(portable)
                .parent()
                .is_some_and(|parent| parent.starts_with(stem))
        {
            common_root = None;
        }
        if selection.is_some_and(|s| !s.keys.contains(member.as_str())) {
            continue;
        }
        // Discovery shows original member names. Validate export paths only for
        // the selected members, so collisions can be resolved in the source list.
        let (relative, key) = if listing {
            (PathBuf::from(portable), member.as_str())
        } else {
            (relative_path(portable)?, portable)
        };
        ensure!(
            names.insert(key.to_owned()),
            "Mehrdeutiger relativer Bildpfad im ZIP: {}",
            relative.display()
        );
        entries.push(Entry {
            input_bytes: item.size(),
            dates: if need_dates {
                FileDates::from_zip(&mut zip, i, &file)
                    .with_context(|| format!("Dateiangaben im ZIP lesen: {member}"))?
            } else {
                FileDates::default()
            },
            path: path.to_owned(),
            relative,
            member: Some(member),
        });
    }
    if let Some(stem) = common_root {
        for entry in &mut entries {
            entry.relative = entry.relative.strip_prefix(stem)?.into();
        }
    }
    Ok(entries)
}

enum Enumeration<'a> {
    List,
    Plan {
        need_dates: bool,
        selected: Option<&'a [String]>,
    },
}

// Both the source list and the planner enumerate containers in recipe index order.
fn container_entries(
    input: &Path,
    output: &Path,
    variants: &[Variant],
    query: Enumeration<'_>,
    cancelled: &AtomicBool,
) -> Result<(Vec<Entry>, String)> {
    let input = std::path::absolute(input)?;
    let (need_dates, selection) = match query {
        Enumeration::List => (false, None),
        Enumeration::Plan {
            need_dates,
            selected,
        } => (need_dates, selected.map(SelectedSources::new).transpose()?),
    };
    let (mut entries, name) = if input.is_dir() {
        let output_key = job::path_key(output)?;
        let excluded = if job::path_key(&input)? == output_key {
            variants
                .iter()
                .map(|variant| job::path_key(&variant.directory(output)?))
                .collect::<Result<Vec<_>>>()?
        } else {
            vec![output_key]
        };
        (
            folder_entries(&input, &excluded, need_dates, selection.as_ref(), cancelled)?,
            input.file_name(),
        )
    } else {
        ensure!(
            extension(&input) == "zip",
            "Rezeptquelle muss ein Ordner oder ZIP sein"
        );
        (
            zip_entries(
                &input,
                need_dates,
                selection.as_ref(),
                matches!(query, Enumeration::List),
                cancelled,
            )?,
            input.file_stem(),
        )
    };
    if !cancelled.load(Ordering::Relaxed) {
        if let Some(selected) = selection {
            selected.verify(&entries)?;
        }
        entries.sort_by(|a, b| a.relative.cmp(&b.relative));
    }
    Ok((
        entries,
        name.and_then(|n| n.to_str()).unwrap_or("").to_owned(),
    ))
}

#[derive(Serialize)]
pub struct RecipeSourceRow {
    pub name: String,
    pub input_bytes: u64,
    pub selection_key: String,
    pub source: PathBuf,
    pub archive_member: Option<String>,
}

/// Enumerate image paths without opening the images or preparing their outputs.
pub fn list_recipe_sources(
    recipe: &Recipe,
    input: &Path,
    output: &Path,
    cancelled: &AtomicBool,
) -> Result<Option<Vec<RecipeSourceRow>>> {
    if cancelled.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let output = std::path::absolute(output)?;
    let (entries, _) = container_entries(
        input,
        &output,
        &recipe.outputs,
        Enumeration::List,
        cancelled,
    )?;
    let mut rows = Vec::with_capacity(entries.len());
    for entry in entries {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        rows.push(RecipeSourceRow {
            input_bytes: entry.input_bytes,
            selection_key: recipe_source_selection_key(
                input,
                &entry.path,
                entry.member.as_deref(),
            )?,
            name: entry
                .relative
                .file_name()
                .context("Dateiname fehlt")?
                .to_string_lossy()
                .into_owned(),
            source: entry.path,
            archive_member: entry.member,
        });
    }
    Ok((!cancelled.load(Ordering::Relaxed)).then_some(rows))
}

fn file_entries(files: &[PathBuf], need_dates: bool, cancelled: &AtomicBool) -> Result<Vec<Entry>> {
    ensure!(!files.is_empty(), "Keine Bilddateien ausgewählt");
    let mut entries = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for file in files {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let path = std::path::absolute(file)?;
        ensure!(
            is_recipe_image(&path),
            "Nicht unterstützte Bilddatei: {}",
            path.display()
        );
        let metadata =
            fs::metadata(&path).with_context(|| format!("Bilddatei prüfen: {}", path.display()))?;
        ensure!(
            metadata.is_file(),
            "Quelle ist keine Bilddatei: {}",
            path.display()
        );
        if seen.insert(job::path_key(&path)?) {
            entries.push(Entry {
                input_bytes: metadata.len(),
                relative: path.file_name().context("Dateiname fehlt")?.into(),
                dates: if need_dates {
                    FileDates::from_metadata(&metadata)
                } else {
                    FileDates::default()
                },
                path,
                member: None,
            });
        }
    }
    Ok(entries)
}

enum RecipeSource<'a> {
    Container(&'a Path, Option<&'a [String]>),
    Files(&'a [PathBuf]),
}

pub fn plan_recipe(
    recipe: Recipe,
    input: &Path,
    output: &Path,
    cancelled: &AtomicBool,
) -> Result<Option<JobPlan>> {
    plan_recipe_with_diagnostics(recipe, input, output, cancelled, |_| {})
}

pub fn plan_recipe_with_diagnostics(
    recipe: Recipe,
    input: &Path,
    output: &Path,
    cancelled: &AtomicBool,
    on_blocked: impl FnMut(&job::BlockedOutput),
) -> Result<Option<JobPlan>> {
    plan_recipe_selection_with_diagnostics(recipe, input, output, None, cancelled, on_blocked)
}

pub fn plan_recipe_selection_with_diagnostics(
    recipe: Recipe,
    input: &Path,
    output: &Path,
    selected: Option<&[String]>,
    cancelled: &AtomicBool,
    on_blocked: impl FnMut(&job::BlockedOutput),
) -> Result<Option<JobPlan>> {
    plan_recipe_with_clock(
        recipe,
        RecipeSource::Container(input, selected),
        output,
        cancelled,
        OffsetDateTime::now_utc,
        on_blocked,
    )
}

pub fn plan_recipe_files_with_diagnostics(
    recipe: Recipe,
    files: &[PathBuf],
    output: &Path,
    cancelled: &AtomicBool,
    on_blocked: impl FnMut(&job::BlockedOutput),
) -> Result<Option<JobPlan>> {
    plan_recipe_with_clock(
        recipe,
        RecipeSource::Files(files),
        output,
        cancelled,
        OffsetDateTime::now_utc,
        on_blocked,
    )
}

fn plan_recipe_with_clock(
    recipe: Recipe,
    source: RecipeSource<'_>,
    output: &Path,
    cancelled: &AtomicBool,
    export_clock: impl FnOnce() -> OffsetDateTime,
    on_blocked: impl FnMut(&job::BlockedOutput),
) -> Result<Option<JobPlan>> {
    let output = std::path::absolute(output)?;
    let folders = recipe.output_templates(&output)?;
    let root = job::path_key(&output)?;
    let photo = Arc::new(PhotoNaming {
        batch_title: recipe.batch_title,
        missing_title: recipe.missing_title,
    });
    let need_dates = folders
        .iter()
        .any(|(_, t)| t.uses(&["created_date", "accessed_date"]));
    let (entries, container_name) = match source {
        RecipeSource::Files(files) => (file_entries(files, need_dates, cancelled)?, None),
        RecipeSource::Container(input, selected) => {
            let (entries, name) = container_entries(
                input,
                &output,
                &recipe.outputs,
                Enumeration::Plan {
                    need_dates,
                    selected,
                },
                cancelled,
            )?;
            if cancelled.load(Ordering::Relaxed) {
                return Ok(None);
            }
            ensure!(
                !entries.is_empty(),
                "Keine unterstützten Bilddateien in {}",
                input.display()
            );
            (entries, Some(name))
        }
    };
    if cancelled.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let time = export_clock();
    let mut inputs = Vec::new();
    for (i, e) in entries.into_iter().enumerate() {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let mut outputs = Vec::new();
        let root_name = container_name.as_deref().unwrap_or_else(|| {
            e.path
                .parent()
                .and_then(Path::file_name)
                .and_then(|n| n.to_str())
                .unwrap_or("")
        });
        let src_ext = extension(&e.relative);
        for (variant, (folder, template)) in recipe.outputs.iter().zip(&folders) {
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
            } else if !variant.copy_original && src_ext == "psd" {
                destination.set_extension("webp");
            }
            let naming = PackName {
                conditions: variant.when.clone(),
                label: variant.when.as_ref().and(variant.label.clone()),
                file_dates: e.dates,
                template: Arc::clone(template),
                photo: Arc::clone(&photo),
                relative: e.relative.clone(),
                index: i + 1,
                time,
                root_name: root_name.to_owned(),
            };
            let dest_ext = extension(&destination);
            let source_format = format_family(&src_ext);
            let target_format = format_family(&dest_ext);
            let resize = variant.resize.or_else(|| {
                if recipe.series_crop.is_some() && !variant.copy_original {
                    return Some(ResizeSettings::original_size());
                }
                (source_format != target_format
                    && source_format != "jxl"
                    && !(source_format == "jpg" && target_format == "jxl"))
                    .then(ResizeSettings::original_size)
            });
            outputs.push((
                Output {
                    copy_original: variant.copy_original,
                    copyright: if variant.copy_original {
                        None
                    } else {
                        recipe.copyright.clone()
                    },
                    skip_if_larger: variant.skip_if_larger.unwrap_or(recipe.skip_if_larger),
                    destination,
                    resize,
                    preset: variant.preset,
                    quality: variant.quality,
                    max_bytes: variant.max_bytes,
                    min_quality: variant.min_quality,
                },
                Some(naming),
            ));
        }
        inputs.push(job::BatchInput {
            original_action: recipe.original_action,
            source: e.path,
            archive_member: e.member,
            outputs,
        });
    }
    job::plan_inputs(
        inputs,
        Path::new(""),
        cancelled,
        Some(root),
        recipe.series_crop,
        on_blocked,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn reusable_recipe_validates_sizes_and_variants_without_images() -> Result<()> {
        for variant in [
            serde_json::json!({"resize":{"size":{"mode":"box","width":0,"height":3}}}),
            serde_json::json!({"resize":{"size":{"mode":"percent","percent":-5}}}),
            serde_json::json!({"resize":{"size":{"mode":"long_edge","length":65536}}}),
            serde_json::json!({"folder":"../anderer Ordner"}),
            serde_json::json!({"format":"pdf"}),
            serde_json::json!({"format":"webp","preset":"smallest_pixel_exact"}),
            serde_json::json!({"format":"png","preset":"webp_max_lossless"}),
            serde_json::json!({"format":"webp","preset":"webp_max_lossless","quality":100}),
            serde_json::json!({"format":"webp","preset":"webp_max_lossless","max_bytes":4096}),
            serde_json::json!({"quality":101}),
            serde_json::json!({"format":"jpg","max_bytes":0}),
            serde_json::json!({"format":"jpg","max_bytes":500_000,"min_quality":0}),
            serde_json::json!({"format":"webp","max_bytes":500_000,"min_quality":76,"quality":75}),
            serde_json::json!({"format":"webp","min_quality":75}),
            serde_json::json!({"format":"png","max_bytes":500_000}),
            serde_json::json!({"preset":"fast_rgba","max_bytes":500_000}),
            serde_json::json!({"copy_original":true,"max_bytes":500_000}),
        ] {
            let recipe: Recipe = serde_json::from_value(
                serde_json::json!({"schema_version":1,"outputs":[variant]}),
            )?;
            assert!(recipe.validate_settings().is_err(), "{variant}");
        }
        Ok(())
    }

    #[test]
    fn folder_source_list_excludes_output_paths_without_decoding_images() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let input = temp.path();
        let output = input.join("Export");
        fs::create_dir(&output)?;
        fs::write(input.join("Motiv.PNG"), b"not decoded during discovery")?;
        fs::write(input.join("Notizen.txt"), b"")?;
        fs::write(output.join("Motiv.png"), b"previous export")?;
        let recipe =
            serde_json::from_str(r#"{"schema_version":1,"outputs":[{"folder":"Export"}]}"#)?;
        let cancel = AtomicBool::new(false);
        for destination in [input, output.as_path()] {
            let rows = list_recipe_sources(&recipe, input, destination, &cancel)?
                .context("Quellensuche abgebrochen")?;
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].name, "Motiv.PNG");
            assert_eq!(
                rows[0].input_bytes,
                b"not decoded during discovery".len() as u64
            );
            assert_eq!(rows[0].selection_key, "Motiv.PNG");
            assert_eq!(rows[0].source, input.join("Motiv.PNG"));
            assert!(rows[0].archive_member.is_none());
        }
        fs::remove_file(input.join("Motiv.PNG"))?;
        assert!(
            list_recipe_sources(&recipe, input, &output, &cancel)?
                .unwrap()
                .is_empty()
        );
        cancel.store(true, Ordering::Relaxed);
        assert!(list_recipe_sources(&recipe, input, &output, &cancel)?.is_none());
        Ok(())
    }

    #[test]
    fn zip_subset_preserves_pack_layout_and_reads_only_selected_local_headers() -> Result<()> {
        use std::io::{Cursor, Write};
        use zip::{ZipWriter, write::SimpleFileOptions};
        let temp = tempfile::tempdir()?;
        let archive = temp.path().join("Album.zip");
        let output = temp.path().join("Export");
        let cancel = AtomicBool::new(false);
        let recipe: Recipe = serde_json::from_str(r#"{"schema_version":1,"outputs":[{}]}"#)?;
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for member in ["Album/Bild.png", "./Album/Bild.png", "Fremd/Alt.png"] {
            writer.start_file(member, SimpleFileOptions::default())?;
            writer.write_all(b"image contents are not needed for discovery")?;
        }
        let mut bytes = writer.finish()?.into_inner();
        // Change just the local filename; central directory discovery still works.
        let name = b"Fremd/Alt.png";
        let local = bytes.windows(name.len()).position(|w| w == name).unwrap();
        bytes[local] = b'X';
        fs::write(&archive, bytes)?;
        let rows = list_recipe_sources(&recipe, &archive, &output, &cancel)?.unwrap();
        assert_eq!(rows.len(), 3);
        assert!(
            rows.iter().all(|row| row.input_bytes
                == b"image contents are not needed for discovery".len() as u64)
        );
        assert!(rows.iter().any(|r| r.selection_key == "./Album/Bild.png"));
        let select = |keys: &[String], need_dates| {
            container_entries(
                &archive,
                &output,
                &recipe.outputs,
                Enumeration::Plan {
                    need_dates,
                    selected: Some(keys),
                },
                &cancel,
            )
        };
        let (one, _) = select(&["./Album/Bild.png".to_owned()], true)?;
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].relative, Path::new("Album/Bild.png"));
        assert_eq!(one[0].member.as_deref(), Some("./Album/Bild.png"));
        assert!(
            select(&[], false)
                .err()
                .unwrap()
                .to_string()
                .contains("Keine Bilder")
        );
        assert!(
            select(&["album/Bild.png".to_owned()], false)
                .err()
                .unwrap()
                .to_string()
                .contains("album/Bild.png")
        );
        assert!(
            select(
                &["Album/Bild.png".to_owned(), "./Album/Bild.png".to_owned()],
                false
            )
            .err()
            .unwrap()
            .to_string()
            .contains("Mehrdeutiger")
        );
        assert!(
            select(&["Fremd/Alt.png".to_owned()], true)
                .err()
                .unwrap()
                .to_string()
                .contains("Dateiangaben")
        );
        Ok(())
    }

    #[test]
    fn saved_zip_member_reads_respect_unique_decoded_names() -> Result<()> {
        use std::io::Write;
        use zip::{ZipWriter, write::SimpleFileOptions};
        let temp = tempfile::tempdir()?;
        let archive = temp.path().join("Fotos.zip");
        let mut writer = ZipWriter::new(File::create(&archive)?);
        for (raw, bytes) in [
            (b"\x82.png".as_slice(), b"legacy".as_slice()),
            ("é.png".as_bytes(), b"utf8"),
            (b"\x81.png", b"unambiguous"),
        ] {
            writer.start_file_with_options(SimpleFileOptions::default().name(raw))?;
            writer.write_all(bytes)?;
        }
        drop(writer.finish()?);
        let mut reader = SourceReader::default();
        assert_eq!(
            reader.read(&archive, Some("ü.png"))?.bytes.as_slice(),
            b"unambiguous"
        );
        assert!(
            reader
                .read(&archive, Some("é.png"))
                .err()
                .unwrap()
                .to_string()
                .contains("Mehrdeutiger")
        );
        Ok(())
    }

    #[test]
    fn selected_file_cannot_be_another_selected_files_target() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let output = temp.path().join("Export");
        fs::create_dir(&output)?;
        let first = temp.path().join("Foto.png");
        let second = output.join("1.png");
        let picture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/avif-astronaut.png");
        fs::copy(&picture, &first)?;
        fs::copy(&picture, &second)?;
        let recipe = serde_json::from_str(
            r#"{"schema_version":1,"name":"{index}","original_action":"delete","outputs":[{}]}"#,
        )?;
        let error = plan_recipe_files_with_diagnostics(
            recipe,
            &[first.clone(), output.join("../Export/1.png")],
            &output,
            &AtomicBool::new(false),
            |_| {},
        )
        .err()
        .context("Die Vorschau hätte das Quellbild als Ziel erkennen müssen")?;
        assert!(
            error.to_string().contains("Ziel ist eine Quelle"),
            "{error:#}"
        );
        assert_eq!(fs::read(first)?, fs::read(&picture)?);
        assert_eq!(fs::read(second)?, fs::read(&picture)?);
        assert!(!output.join("2.png").exists());
        Ok(())
    }

    #[test]
    fn legacy_recipe_replays_the_original_export_second() -> Result<()> {
        #[derive(Deserialize)]
        struct Baseline {
            export_unix_seconds: i64,
            cases: BTreeMap<String, Expected>,
        }
        #[derive(Deserialize)]
        struct Expected {
            paths: BTreeMap<String, Vec<String>>,
        }
        let fixtures =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/recipe-compat");
        let expected: Baseline =
            serde_json::from_reader(File::open(fixtures.join("referenz.json"))?)?;
        let when = OffsetDateTime::from_unix_timestamp(expected.export_unix_seconds)?;
        let recipe = serde_json::from_reader(File::open(fixtures.join("masse-uhr.json"))?)?;
        let temp = tempfile::tempdir()?;
        let archive = temp.path().join("Sommerreise.zip");
        fs::copy(fixtures.join("Sommerreise.zip"), &archive)?;
        let dest = temp.path().join("Export");
        let expected = &expected.cases["masse-uhr"].paths;
        let rows = list_recipe_sources(&recipe, &archive, &dest, &AtomicBool::new(false))?
            .context("Auflisten der ZIP-Einträge abgebrochen")?;
        assert_eq!(rows.len(), expected.len());
        for (row, member) in rows.iter().zip(expected.keys()) {
            assert_eq!(row.name, "DSC_4822.jpg");
            assert_eq!(&row.selection_key, member);
            assert_eq!(row.source, archive);
            assert_eq!(row.archive_member.as_deref(), Some(member.as_str()));
        }
        let plan = plan_recipe_with_clock(
            recipe,
            RecipeSource::Container(&archive, None),
            &dest,
            &AtomicBool::new(false),
            || when,
            |_| {},
        )?
        .context("Referenzplanung abgebrochen")?;
        let mut actual = BTreeMap::<String, Vec<String>>::new();
        for input in &plan.inputs {
            for row in &input.outputs {
                let path = row
                    .destination
                    .strip_prefix(&dest)?
                    .to_str()
                    .context("Dateiname ohne Unicode")?
                    .replace('\\', "/");
                actual
                    .entry(row.archive_member.clone().context("ZIP-Eintrag fehlt")?)
                    .or_default()
                    .push(path);
            }
        }
        assert_eq!(&actual, expected);
        assert!(!dest.exists());
        let report = job::run_job(plan)?;
        assert_eq!(report.status, "completed");
        for path in expected.values().flatten() {
            assert!(dest.join(path).is_file(), "Erwartete Ausgabe fehlt: {path}");
        }
        Ok(())
    }
}
