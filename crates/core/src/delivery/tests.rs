use super::*;
use std::sync::atomic::AtomicBool;

fn recipe(source: &Path, output: &Path) -> Result<JobPlan> {
    let recipe = serde_json::from_value(serde_json::json!({"schema_version":1,"outputs":[{}]}))?;
    crate::plan_recipe(recipe, source, output, &AtomicBool::new(false))?.context("Plan fehlt")
}

#[test]
fn unchanged_foreign_targets_never_become_owned_and_crash_receipt_needs_exact_bytes() -> Result<()>
{
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("input");
    let output = temp.path().join("output");
    fs::create_dir(&source)?;
    fs::create_dir(&output)?;
    fs::write(
        source.join("a.png"),
        include_bytes!("../../../../tests/fixtures/avif-astronaut.png"),
    )?;
    let path = output.join(MANIFEST_NAME);
    let initial = recipe(&source, &output)?;
    assert!(check_file(&path, &initial).is_err());
    assert!(!output.join(LOCK_NAME).exists());
    validate_manifest_export(&path, &initial)?;
    let report =
        crate::run_job_with_output_digests(initial, &AtomicBool::new(false), true, |_| {}, |_| {})?;
    let mut manifest = create_manifest(&path, &output, &report)?;
    assert!(create_manifest(&path, &output, &report).is_err());
    let current = recipe(&source, &output)?;
    let target = output.join(&manifest.entries[0].destination);

    // Interrupted publication of a new path only proves ownership of the exact staged bytes.
    manifest.entries[0].awaiting_publication = true;
    persist(&path, &manifest, false)?;
    assert_eq!(
        check_file(&path, &current)?.entries[0].status,
        DeliveryStatus::Valid
    );
    fs::write(&target, b"foreign")?;
    let foreign = check_file(&path, &current)?;
    assert_eq!(foreign.entries[0].status, DeliveryStatus::Untracked);
    assert!(repair_file(&path, &current, &foreign)?.repaired.is_empty());
    assert_eq!(fs::read(&target)?, b"foreign");
    fs::remove_file(&target)?;
    let missing = recipe(&source, &output)?;
    let check = check_file(&path, &missing)?;
    assert_eq!(check.entries[0].status, DeliveryStatus::Missing);
    assert!(repair_file_cancellable(&path, &missing, &check, &AtomicBool::new(true)).is_err());
    assert!(!target.exists());
    fs::write(&target, b"new occupant")?;
    assert!(repair_file(&path, &missing, &check).is_err());
    assert_eq!(fs::read(target)?, b"new occupant");
    Ok(())
}

#[test]
fn moved_manifest_and_unsafe_record_paths_do_not_authorize_repair() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("input");
    let output = temp.path().join("output");
    fs::create_dir(&source)?;
    fs::write(
        source.join("a.png"),
        include_bytes!("../../../../tests/fixtures/avif-astronaut.png"),
    )?;
    let path = output.join(MANIFEST_NAME);
    let initial = recipe(&source, &output)?;
    let report =
        crate::run_job_with_output_digests(initial, &AtomicBool::new(false), true, |_| {}, |_| {})?;
    let mut manifest = create_manifest(&path, &output, &report)?;
    let other = temp.path().join("other");
    fs::create_dir(&other)?;
    let copied = other.join(MANIFEST_NAME);
    fs::copy(&path, &copied)?;
    assert!(check_file(&copied, &recipe(&source, &other)?).is_err());
    manifest.entries[0].destination = "../input/a.png".into();
    persist(&path, &manifest, false)?;
    assert!(check_file(&path, &recipe(&source, &output)?).is_err());
    Ok(())
}
