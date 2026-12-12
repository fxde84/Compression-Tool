use anyhow::{Context, Result, bail, ensure};
use compression_core::{JobPlan, OriginalAction};
use same_file::Handle;
use std::collections::HashSet;
use std::fs::{self, File, Metadata};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) struct Access {
    pub(crate) source: Root,
    pub(crate) output: Root,
}

pub(crate) struct Root {
    pub(crate) path: PathBuf,
    pub(crate) canonical: PathBuf,
    identity: Handle,
}

fn is_link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Includes junctions, mount points and non-symlink reparse providers.
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.file_type().is_symlink()
}

fn relative(path: &Path) -> Result<PathBuf> {
    let text = path.to_str().context("Pfad ist kein Unicode-Text")?;
    ensure!(
        !text.is_empty() && !text.starts_with(['/', '\\']),
        "Relativer Pfad innerhalb der Freigabe erforderlich"
    );
    let mut result = PathBuf::new();
    for name in text.split(['/', '\\']) {
        if name == "." || name.is_empty() {
            continue;
        }
        ensure!(
            name != ".."
                && !name.ends_with([' ', '.'])
                && !name.contains([':', '<', '>', '|', '"', '*', '?'])
                && !name.chars().any(char::is_control),
            "Ungültiger relativer Pfadbestandteil: {name:?}"
        );
        let stem = name
            .split('.')
            .next()
            .unwrap()
            .trim_end()
            .to_ascii_uppercase();
        let device = matches!(
            stem.as_str(),
            "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
        ) || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|s| {
                matches!(
                    s,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            });
        ensure!(!device, "Reservierter Gerätename im Pfad: {name:?}");
        result.push(name);
    }
    Ok(result)
}

impl Root {
    fn new(path: &Path) -> Result<Self> {
        // Drop a trailing separator before lstat so that a symlink-to-directory
        // cannot be mistaken for its target when the root was written as "dir/".
        let path: PathBuf = std::path::absolute(path)?.components().collect();
        let meta = fs::symlink_metadata(&path).context("Ordnerattribute lesen")?;
        ensure!(
            meta.is_dir() && !is_link(&meta),
            "Freigabe muss ein echter Ordner sein: {}",
            path.display()
        );
        Ok(Self {
            canonical: path
                .canonicalize()
                .context("Vollständigen Ordnerpfad auflösen")?,
            identity: Handle::from_path(&path).context("Ordner zur Identitätsprüfung öffnen")?,
            path,
        })
    }

    fn verify(&self) -> Result<()> {
        ensure!(
            !is_link(&fs::symlink_metadata(&self.path)?)
                && self.path.canonicalize()? == self.canonical
                && Handle::from_path(&self.path)? == self.identity,
            "Freigegebener Ordner wurde ausgetauscht: {}",
            self.path.display()
        );
        Ok(())
    }

    // Nothing below an absent component can already exist. Existing components
    // are inspected without following links, including dangling links.
    fn resolve(&self, user: &Path, allow_missing: bool) -> Result<(PathBuf, Option<Metadata>)> {
        self.verify()?;
        let relative = relative(user)?;
        let mut current = self.path.clone();
        let mut meta = Some(fs::symlink_metadata(&current)?);
        for component in relative.iter() {
            current.push(component);
            if let Some(parent) = &meta {
                ensure!(
                    parent.is_dir(),
                    "Übergeordneter Pfad ist kein Ordner: {}",
                    current.display()
                );
                meta = match fs::symlink_metadata(&current) {
                    Ok(meta) => {
                        ensure!(
                            !is_link(&meta),
                            "Links und Reparse-Punkte sind nicht freigegeben: {}",
                            current.display()
                        );
                        Some(meta)
                    }
                    Err(e) if allow_missing && e.kind() == ErrorKind::NotFound => None,
                    Err(e) => {
                        return Err(e)
                            .with_context(|| format!("Pfad prüfen: {}", current.display()));
                    }
                };
            }
        }
        Ok((current, meta))
    }

    /// Authorize a batch source even when it has disappeared. Planning reports
    /// that recording's error alongside the remaining, usable recordings.
    pub(crate) fn source_candidate(&self, user: &Path) -> Result<PathBuf> {
        Ok(self.resolve(user, true)?.0)
    }

    pub(crate) fn file(&self, user: &Path) -> Result<PathBuf> {
        let (path, meta) = self.resolve(user, false)?;
        ensure!(
            meta.is_some_and(|m| m.is_file()),
            "Reguläre Datei erforderlich: {}",
            path.display()
        );
        Ok(path)
    }

    // A real directory is safe to inspect. A batch that expects a file at
    // this name can report the conflict on that row and run its other rows.
    pub(crate) fn destination_candidate(&self, user: &Path) -> Result<(PathBuf, Option<Metadata>)> {
        let (path, meta) = self.resolve(user, true)?;
        if let Some(meta) = meta.as_ref().filter(|m| m.is_file()) {
            check_links(&path, meta)?;
        }
        Ok((path, meta))
    }

    pub(crate) fn destination(&self, user: &Path) -> Result<PathBuf> {
        let (path, meta) = self.destination_candidate(user)?;
        ensure!(
            meta.is_none_or(|m| m.is_file()),
            "Ausgabe ist keine reguläre Datei: {}",
            path.display()
        );
        Ok(path)
    }

    pub(crate) fn container(&self, user: &Path) -> Result<PathBuf> {
        let (path, meta) = self.resolve(user, false)?;
        ensure!(
            meta.is_some_and(|m| m.is_dir()
                || (m.is_file()
                    && path
                        .extension()
                        .is_some_and(|s| s.eq_ignore_ascii_case("zip")))),
            "Eingabe muss ein freigegebener Ordner oder ein ZIP sein"
        );
        Ok(path)
    }

    pub(crate) fn directory(&self, user: &Path) -> Result<PathBuf> {
        let (path, meta) = self.resolve(user, true)?;
        ensure!(
            meta.is_none_or(|m| m.is_dir()),
            "Ziel ist kein Ordner: {}",
            path.display()
        );
        Ok(path)
    }

    /// Keep the authorized root and its immediate report directory open through publication.
    pub(crate) fn with_report_directory<T>(
        &self,
        name: &str,
        publish: impl FnOnce(&Path) -> Result<T>,
    ) -> Result<T> {
        let relative = relative(Path::new(name))?;
        ensure!(
            relative.components().count() == 1,
            "Ein Berichtsordner erforderlich"
        );
        self.verify()?;
        let root = open_directory(&self.path)?;
        ensure!(
            Handle::from_file(root.try_clone()?)? == self.identity,
            "Ausgabefreigabe wurde ausgetauscht"
        );
        let path = anchored_directory(&root, &self.path).join(&relative);
        match fs::create_dir(&path) {
            Ok(()) => (),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => (),
            Err(error) => return Err(error).context("Berichtsordner anlegen"),
        }
        let directory = open_directory(&path)?;
        let identity = Handle::from_file(directory.try_clone()?)?;
        let check_directory = || -> Result<()> {
            let current = self.directory(&relative)?;
            ensure!(
                Handle::from_path(current)? == identity,
                "Berichtsordner wurde ausgetauscht"
            );
            Ok(())
        };
        check_directory()?;
        let result = publish(&anchored_directory(&directory, &path))?;
        #[cfg(unix)]
        {
            directory.sync_all()?;
            root.sync_all()?;
        }
        check_directory()?;
        Ok(result)
    }
}

fn open_directory(path: &Path) -> Result<File> {
    let before = fs::symlink_metadata(path)?;
    ensure!(
        before.is_dir() && !is_link(&before),
        "Berichtspfad muss ein echter Ordner sein: {}",
        path.display()
    );
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // BACKUP_SEMANTICS | OPEN_REPARSE_POINT. Keep the directory name pinned.
        // Publishing a child with MoveFileExW also needs FILE_SHARE_WRITE here.
        options
            .custom_flags(0x0200_0000 | 0x0020_0000)
            .share_mode(1 | 2);
    }
    // On Unix a trailing /. requires a directory even if the entry changes
    // between lstat and open (in particular, a FIFO must never block the worker).
    #[cfg(unix)]
    let file = options.open(path.join("."))?;
    #[cfg(not(unix))]
    let file = options.open(path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_dir() && !is_link(&meta),
        "Berichtspfad muss ein echter Ordner sein: {}",
        path.display()
    );
    Ok(file)
}

fn anchored_directory(_file: &File, _path: &Path) -> PathBuf {
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        PathBuf::from(format!("/proc/self/fd/{}", _file.as_raw_fd()))
    }
    #[cfg(not(target_os = "linux"))]
    {
        _path.to_path_buf()
    }
}

impl Access {
    pub(crate) fn new(source: PathBuf, output: PathBuf) -> Result<Self> {
        fn open(path: &Path, flag: &str) -> Result<Root> {
            Root::new(path).map_err(|error| {
                let hint = match error.downcast_ref::<std::io::Error>().map(|e| e.kind()) {
                    Some(ErrorKind::NotFound) => {
                        " Der konfigurierte Ordner muss vor dem Start existieren."
                    }
                    Some(ErrorKind::PermissionDenied) => {
                        " Ordnerzugriff des MCP-Prozesses im Client und im Dateisystem prüfen."
                    }
                    _ => "",
                };
                let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
                error.context(format!(
                    "Freigabe {flag} öffnen ({}).{hint}",
                    path.display()
                ))
            })
        }
        let access = Self {
            source: open(&source, "--source-root")?,
            output: open(&output, "--output-root")?,
        };
        access.check_read()?;
        Ok(access)
    }

    pub(crate) fn check_read(&self) -> Result<()> {
        self.source
            .verify()
            .context("--source-root: Freigabe prüfen")?;
        fs::read_dir(&self.source.path)
            .and_then(|mut entries| entries.next().transpose())
            .with_context(|| {
                format!(
                    "--source-root: Ordner lesen ({})",
                    self.source.path.display()
                )
            })?;
        Ok(())
    }

    /// Probe only existing ancestors. Do not create a planned export tree.
    pub(crate) fn check_write(&self, plan: Option<&JobPlan>) -> Result<()> {
        self.output
            .verify()
            .context("--output-root: Freigabe prüfen")?;
        let mut checked = HashSet::new();
        let mut probe = |dir: &Path| -> Result<()> {
            let existing = dir
                .ancestors()
                .find(|p| p.is_dir())
                .context("Kein erreichbarer Zielordner")?;
            ensure!(
                existing.starts_with(&self.output.path),
                "Ziel außerhalb der Freigabe"
            );
            if checked.insert(existing.to_owned()) {
                let relative = existing.strip_prefix(&self.output.path)?;
                self.output.directory(if relative.as_os_str().is_empty() {
                    Path::new(".")
                } else {
                    relative
                })?;
                let temp = tempfile::tempdir_in(existing).with_context(|| {
                    format!(
                        "--output-root: Schreibprobe, Unterordner anlegen ({})",
                        existing.display()
                    )
                })?;
                // A directory can grant permission to create subdirectories
                // without allowing new files in the directory itself.
                let mut file = tempfile::NamedTempFile::new_in(existing).with_context(|| {
                    format!(
                        "--output-root: Schreibprobe, Datei anlegen ({})",
                        existing.display()
                    )
                })?;
                file.write_all(b"probe").with_context(|| {
                    format!(
                        "--output-root: Prüfdatei schreiben ({})",
                        existing.display()
                    )
                })?;
                file.close()
                    .context("--output-root: eigene Prüfdatei entfernen")?;
                temp.close()
                    .context("--output-root: eigenen Prüfordner entfernen")?;
            }
            Ok(())
        };
        probe(&self.output.path)?;
        if let Some(plan) = plan {
            for path in plan
                .inputs
                .iter()
                .flat_map(|i| &i.outputs)
                .filter_map(|p| p.destination.parent())
                .collect::<HashSet<_>>()
            {
                probe(path)?;
            }
        }
        Ok(())
    }

    pub(crate) fn check_tree(
        &self,
        input: &Path,
        excluded: &[PathBuf],
        closing: &AtomicBool,
    ) -> Result<()> {
        let mut dirs = vec![input.to_owned()];
        while let Some(dir) = dirs.pop() {
            for entry in fs::read_dir(&dir)? {
                ensure!(!closing.load(Ordering::Relaxed), "Server wird beendet");
                let path = entry?.path();
                let meta = fs::symlink_metadata(&path)?;
                ensure!(
                    !is_link(&meta),
                    "Link oder Reparse-Punkt im geprüften Ordner: {}",
                    path.display()
                );
                if meta.is_dir() && !excluded.contains(&path) {
                    dirs.push(path);
                }
            }
        }
        Ok(())
    }

    pub(crate) fn validate_plan(&self, plan: &JobPlan, output: &Path) -> Result<()> {
        // The core stores its own canonical key in plan.output_root. Compare the
        // actual destination names with the authorized path in its original spelling.
        ensure!(plan.output_root.is_some(), "Geprüfte Zielbasis fehlt");
        let relative_output = output.strip_prefix(&self.output.path)?;
        self.output
            .directory(if relative_output.as_os_str().is_empty() {
                Path::new(".")
            } else {
                relative_output
            })?;
        let mut sources = HashSet::new();
        for omission in &plan.omitted_variants {
            if sources.insert(&omission.source) {
                self.source
                    .file(omission.source.strip_prefix(&self.source.path)?)?;
            }
        }
        for input in &plan.inputs {
            ensure!(
                input.original_action == OriginalAction::Keep,
                "MCP bewahrt die Originaldateien"
            );
            for row in &input.outputs {
                if sources.insert(&row.source) {
                    self.source
                        .file(row.source.strip_prefix(&self.source.path)?)?;
                }
                ensure!(
                    row.destination.starts_with(output),
                    "Ziel außerhalb der geplanten Zielbasis"
                );
                self.output
                    .destination(row.destination.strip_prefix(&self.output.path)?)?;
            }
        }
        Ok(())
    }
}

fn check_links(path: &Path, _meta: &Metadata) -> Result<()> {
    #[cfg(unix)]
    let n = {
        use std::os::unix::fs::MetadataExt;
        _meta.nlink()
    };
    #[cfg(windows)]
    let n = winapi_util::file::information(&fs::File::open(path)?)?.number_of_links();
    #[cfg(any(unix, windows))]
    if n > 1 {
        bail!("Ziel ist mehrfach hartverlinkt: {}", path.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_root_identifies_argument_path_and_io_cause() -> Result<()> {
        let parent = tempfile::tempdir()?;
        let missing = parent.path().join("fehlende Freigabe");
        for (source, output, option) in [
            (missing.as_path(), parent.path(), "--source-root"),
            (parent.path(), missing.as_path(), "--output-root"),
        ] {
            let error = Access::new(source.to_owned(), output.to_owned())
                .err()
                .context("Start mit fehlender Freigabe wurde akzeptiert")?;
            let message = format!("{error:#}");
            assert!(
                message.contains(option) && message.contains(&*missing.to_string_lossy()),
                "{message}"
            );
            assert!(message.contains("vor dem Start existieren"), "{message}");
            assert_eq!(
                error.downcast_ref::<std::io::Error>().unwrap().kind(),
                ErrorKind::NotFound
            );
        }
        Ok(())
    }

    #[test]
    fn paths_are_relative_on_both_client_platforms() {
        for value in [
            "",
            "../x",
            "ordner/../x",
            r"ordner\..\x",
            "/x",
            r"\x",
            r"\\server\share",
            r"C:\x",
            "C:x",
            "a.txt:stream",
            "NUL.png",
            "LPT¹.txt",
            "Endpunkt. ",
            "ab?c",
        ] {
            assert!(relative(Path::new(value)).is_err(), "{value:?}");
        }
        assert_eq!(relative(Path::new(".")).unwrap(), Path::new(""));
        assert_eq!(
            relative(Path::new(r"Unterordner\Bilder/Foto.jpg")).unwrap(),
            Path::new("Unterordner").join("Bilder").join("Foto.jpg")
        );
    }

    #[test]
    fn existing_files_and_hard_link_targets_are_checked() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = Root::new(dir.path())?;
        fs::write(dir.path().join("original.png"), b"original")?;
        let file = root.file(Path::new("original.png"))?;
        assert!(root.directory(Path::new("original.png/child")).is_err());
        assert!(root.file(Path::new("missing")).is_err());
        let pending = root.directory(Path::new("still/missing"))?;
        assert!(!pending.exists());
        check_links(&file, &fs::symlink_metadata(&file)?)?;
        let link = dir.path().join("alias.png");
        fs::hard_link(&file, &link)?;
        assert!(check_links(&link, &fs::symlink_metadata(&link)?).is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlinks_before_folder_traversal_and_after_root_exchange() -> Result<()> {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir()?;
        let scope = dir.path().join("scope");
        let outside = dir.path().join("outside");
        fs::create_dir(&scope)?;
        fs::create_dir(&outside)?;
        let access = Access::new(scope.clone(), scope.clone())?;
        symlink(&outside, scope.join("linked"))?;
        symlink(outside.join("absent"), scope.join("dangling"))?;
        assert!(access.source.file(Path::new("linked/photo.png")).is_err());
        assert!(access.output.directory(Path::new("dangling/sub")).is_err());
        assert!(
            access
                .check_tree(&scope, &[], &AtomicBool::new(false))
                .is_err()
        );
        assert!(Root::new(&scope.join("linked/")).is_err());
        fs::rename(&scope, dir.path().join("former"))?;
        fs::create_dir(&scope)?;
        assert!(access.output.directory(Path::new("pending/sub")).is_err());
        Ok(())
    }
}
