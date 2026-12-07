use super::*;

pub fn repair_file(path: &Path, current: &JobPlan, approved: &RepairPlan) -> Result<RepairResult> {
    repair_file_cancellable(path, current, approved, &AtomicBool::new(false))
}

pub fn repair_file_cancellable(
    path: &Path,
    current: &JobPlan,
    approved: &RepairPlan,
    cancelled: &AtomicBool,
) -> Result<RepairResult> {
    named_paths(path, current)?;
    let root = current
        .output_root
        .as_deref()
        .context("Ausgabeordner fehlt")?;
    let _guard = lock(root)?;
    let mut manifest = check::load(path, root)?;
    let (fresh, plans) = check::plan(&manifest, current, cancelled)?;
    ensure!(
        &fresh == approved,
        "Freigegebener Reparaturplan ist veraltet. Lieferung erneut prüfen"
    );
    let mut outcome = RepairResult::default();
    let mut persisted_hash = approved.manifest_sha256.clone();
    let mut indices: BTreeMap<_, _> = manifest
        .entries
        .iter()
        .enumerate()
        .map(|(i, r)| (check::key(&r.destination), i))
        .collect();

    // Publish verified outputs one at a time. Flush successful changes also on partial failure.
    let result: Result<()> = (|| {
        for entry in &fresh.entries {
            if !entry.status.is_repairable() {
                continue;
            }
            ensure!(!cancelled.load(Ordering::Acquire), "Reparatur abgebrochen");
            let id = check::key(&entry.destination);
            let p = plans[&id];
            let output = repair_one(root, entry, p, current, cancelled, |output| {
                let previous = indices.get(&id).map(|&i| &manifest.entries[i]);
                if previous.is_none_or(|r| r.output_sha256.is_none() || r.awaiting_publication) {
                    // Record the exact expected bytes before creating a previously unowned
                    // path. After a crash, a different occupant is still classified as foreign.
                    let mut pending = output.clone();
                    pending.awaiting_publication = true;
                    upsert(&mut manifest, &mut indices, &id, pending);
                    save_progress(path, &manifest, &mut persisted_hash)?;
                }
                Ok(())
            })?;
            match output.output_sha256.as_ref() {
                None => outcome.omitted.push(entry.destination.clone()),
                Some(digest) if Some(digest) == entry.observed_sha256.as_ref() => {
                    outcome.reverified.push(entry.destination.clone())
                }
                Some(_) => outcome.written.push(entry.destination.clone()),
            }
            upsert(&mut manifest, &mut indices, &id, output);
            outcome.repaired.push(entry.destination.clone());
        }
        Ok(())
    })();
    if !outcome.repaired.is_empty() {
        save_progress(path, &manifest, &mut persisted_hash)?;
    }
    result?;
    Ok(outcome)
}

fn upsert(
    manifest: &mut DeliveryManifest,
    indices: &mut BTreeMap<PathBuf, usize>,
    id: &Path,
    output: DeliveredOutput,
) {
    if let Some(&i) = indices.get(id) {
        manifest.entries[i] = output;
    } else {
        indices.insert(id.to_owned(), manifest.entries.len());
        manifest.entries.push(output);
    }
}

fn save_progress(path: &Path, manifest: &DeliveryManifest, expected: &mut String) -> Result<()> {
    ensure!(
        fingerprint(&check::load(path, &manifest.output_root)?)? == *expected,
        "Liefermanifest wurde während der Reparatur geändert"
    );
    persist(path, manifest, false)?;
    *expected = fingerprint(manifest)?;
    Ok(())
}

fn repair_one(
    root: &Path,
    entry: &RepairEntry,
    plan: &Plan,
    current: &JobPlan,
    cancelled: &AtomicBool,
    mut before_create: impl FnMut(&DeliveredOutput) -> Result<()>,
) -> Result<DeliveredOutput> {
    let target = root.join(&entry.destination);
    let unchanged = || -> Result<()> {
        ensure!(
            job::path_key(root)? == root
                && relative_destination(root, &plan.destination)? == entry.destination
                && relative_destination(root, &target)? == entry.destination
                && file_hash(&target)? == entry.observed_sha256,
            "Ziel seit Prüfung geändert: {}. Lieferung erneut prüfen",
            entry.destination.display()
        );
        Ok(())
    };
    unchanged()?;
    let parent = target.parent().context("Zielordner fehlt")?;
    fs::create_dir_all(parent)?;
    let mut staged = NamedTempFile::new_in(parent)?;
    let report = job::stage_delivery(plan, &mut staged, current.performance_options, cancelled)?;
    ensure!(!cancelled.load(Ordering::Acquire), "Reparatur abgebrochen");
    if !report.verified {
        unchanged()?;
        ensure!(
            entry.observed_sha256.is_none()
                && matches!(report.reason, "larger_than_original" | "byte_limit_unmet"),
            "Rezept erzeugt keine Ersatzdatei für {} ({})",
            entry.destination.display(),
            report.reason
        );
        return delivered(entry.destination.clone(), plan, None, Some(report.reason));
    }
    let digest = report
        .output_digest
        .context("Prüfsumme der Reparaturausgabe fehlt")?;
    let actual = originals::file_digest(&staged.reopen()?)?;
    ensure!(
        actual.as_slice() == digest,
        "Prüfsumme der temporären Reparaturdatei weicht ab"
    );
    let hex = format!("{actual:x}");
    let output = delivered(entry.destination.clone(), plan, Some(hex.clone()), None)?;
    if entry.observed_sha256.is_none() {
        before_create(&output)?;
    }
    unchanged()?;
    match &entry.observed_sha256 {
        None => {
            staged.persist_noclobber(&target)?;
        }
        Some(observed) if observed != &hex => {
            staged.persist(&target)?;
        }
        // The new recipe can produce identical bytes, also after a crash immediately before
        // manifest publication. Keep the existing file and update only its proof of origin.
        Some(_) => (),
    }
    Ok(output)
}
