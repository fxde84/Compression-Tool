use super::*;

pub(super) fn key(relative: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        PathBuf::from(relative.to_string_lossy().to_lowercase())
    }
    #[cfg(not(windows))]
    {
        relative.to_owned()
    }
}

pub(super) fn load(path: &Path, root: &Path) -> Result<DeliveryManifest> {
    let file =
        File::open(path).with_context(|| format!("Liefermanifest öffnen: {}", path.display()))?;
    let manifest: DeliveryManifest =
        serde_json::from_reader(BufReader::new(file)).context("Liefermanifest lesen")?;
    ensure!(
        manifest.schema_version == 1 && manifest.output_root == root,
        "Liefermanifest gehört zu einer anderen Version oder einem anderen Ausgabeordner"
    );
    let mut keys = HashSet::new();
    for row in &manifest.entries {
        ensure!(
            safe_relative(&row.destination) && keys.insert(key(&row.destination)),
            "Ungültiger oder doppelter Zielpfad im Liefermanifest"
        );
        ensure!(
            row.output_sha256.is_some() != row.omitted_reason.is_some(),
            "Ungültiger Ausgabenachweis im Manifest"
        );
        let target = root.join(&row.destination);
        ensure!(
            relative_destination(root, &target).is_ok()
                && job::path_key(&target)? != job::path_key(path)?
                && key(&row.destination) != Path::new(LOCK_NAME),
            "Ungültiges Manifestziel: {}",
            row.destination.display()
        );
    }
    Ok(manifest)
}

pub(super) fn plan<'a>(
    manifest: &DeliveryManifest,
    current: &'a JobPlan,
    cancelled: &AtomicBool,
) -> Result<(RepairPlan, BTreeMap<PathBuf, &'a Plan>)> {
    let root = &manifest.output_root;
    let mut old: BTreeMap<_, _> = manifest
        .entries
        .iter()
        .map(|r| (key(&r.destination), r))
        .collect();
    let mut reader = SourceReader::default();
    let mut entries = Vec::new();
    let mut plans = BTreeMap::new();
    for input in &current.inputs {
        ensure!(
            !cancelled.load(Ordering::Acquire),
            "Lieferprüfung abgebrochen"
        );
        let first = input
            .outputs
            .first()
            .context("Ausgaben für Quelle fehlen")?;
        let source = reader.read_sized(
            &first.source,
            first.archive_member.as_deref(),
            Some(first.input_bytes),
        )?;
        ensure!(
            source.sha256 == first.source_sha256
                && input.outputs.iter().all(|p| p.source == first.source
                    && p.archive_member == first.archive_member
                    && p.source_sha256 == first.source_sha256),
            "Quelle seit Planung geändert. Lieferung neu planen: {}",
            first.source.display()
        );
        drop(source);
        for p in &input.outputs {
            ensure!(
                !cancelled.load(Ordering::Acquire),
                "Lieferprüfung abgebrochen"
            );
            let destination = relative_destination(root, &p.destination)?;
            let id = key(&destination);
            plans.insert(id.clone(), p);
            let observed = file_hash(&p.destination)?;
            let variant = variant_hash(p)?;
            let prior = old.remove(&id);
            let current_recipe = prior.is_some_and(|row| {
                row.source == p.source
                    && row.archive_member == p.archive_member
                    && row.source_sha256 == p.source_sha256
                    && row.variant_sha256 == variant
                    && row.core_version == CORE_VERSION
            });
            let status = match (prior, observed.as_ref()) {
                (Some(row), Some(hash))
                    if row.awaiting_publication && row.output_sha256.as_ref() != Some(hash) =>
                {
                    DeliveryStatus::Untracked
                }
                (Some(row), Some(_)) if row.output_sha256.is_none() => DeliveryStatus::Untracked,
                (None, Some(_)) => DeliveryStatus::Untracked,
                (Some(row), None) if row.omitted_reason.is_some() && current_recipe => {
                    DeliveryStatus::Omitted
                }
                (_, None) => DeliveryStatus::Missing,
                (Some(_), _) if !current_recipe => DeliveryStatus::Outdated,
                (Some(row), Some(digest)) if row.output_sha256.as_ref() != Some(digest) => {
                    DeliveryStatus::Damaged
                }
                _ => DeliveryStatus::Valid,
            };
            entries.push(RepairEntry {
                destination,
                status,
                observed_sha256: observed,
                variant_sha256: Some(variant),
                source_sha256: Some(p.source_sha256.clone()),
                source_identity_sha256: Some(fingerprint(&(&p.source, &p.archive_member))?),
            });
        }
    }
    for (_, row) in old {
        entries.push(RepairEntry {
            destination: row.destination.clone(),
            status: DeliveryStatus::Obsolete,
            observed_sha256: None,
            variant_sha256: None,
            source_sha256: None,
            source_identity_sha256: None,
        });
    }
    Ok((
        RepairPlan {
            schema_version: 1,
            manifest_sha256: fingerprint(manifest)?,
            entries,
        },
        plans,
    ))
}

pub fn check_file(path: &Path, current: &JobPlan) -> Result<RepairPlan> {
    named_paths(path, current)?;
    let root = current
        .output_root
        .as_deref()
        .context("Ausgabeordner fehlt")?;
    // A check may inspect a copied manifest in a read-only folder without its original lock file.
    let guard_path = root.join(LOCK_NAME);
    let _guard = if check_node(&guard_path)?.is_some() {
        let file = File::open(guard_path)?;
        file.try_lock_shared()
            .context("Eine Reparatur verändert die Lieferung")?;
        Some(file)
    } else {
        None
    };
    let manifest = load(path, root)?;
    Ok(plan(&manifest, current, &AtomicBool::new(false))?.0)
}
