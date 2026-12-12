use super::{
    FinishedReport, Jobs, ReportArgs,
    report::{self, ReportView},
};
use crate::{access::Access, report_file};
use anyhow::{Context, Result, ensure};
use compression_core::{JobPlan, OutputCheckpoints, Plan};
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{File, TryLockError};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const DIRECTORY: &str = ".bildkompression-auftraege";
const RECORD: usize = 40;

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct HistoryArgs {
    offset: Option<usize>,
    #[schemars(range(min = 1, max = 100))]
    limit: Option<usize>,
}

pub(super) fn file_hash(path: &Path) -> Result<(String, u64)> {
    let (digest, size) = read_hash(path)?;
    Ok((
        format!("{:x}", sha2::digest::Output::<Sha256>::from(digest)),
        size,
    ))
}

fn read_hash(path: &Path) -> Result<([u8; 32], u64)> {
    let mut sha = Sha256::new();
    let size = io::copy(&mut File::open(path)?, &mut sha)?;
    Ok((sha.finalize().into(), size))
}

fn checked_file(access: &Access, relative: &Path) -> Result<PathBuf> {
    let path = access.output.destination(relative)?;
    ensure!(
        path.is_file(),
        "Gespeicherte Datei fehlt: {}",
        relative.display()
    );
    Ok(path)
}

#[derive(Serialize, Deserialize, Clone)]
struct State {
    schema_version: u32,
    job_id: String,
    version: String,
    source_root: PathBuf,
    output_root: PathBuf,
    request: Value,
    identity: String,
    resume_job_id: Option<String>,
    total: usize,
    completed: usize,
    status: String,
    result: Option<Value>,
}

impl State {
    fn save(&self, access: &Access, create: bool) -> Result<()> {
        access.output.with_report_directory(DIRECTORY, |dir| {
            let mut temp = tempfile::NamedTempFile::new_in(dir)?;
            serde_json::to_writer(&mut temp, self)?;
            temp.as_file().sync_all()?;
            let path = dir.join(format!("{}.json", self.job_id));
            if create {
                temp.persist_noclobber(path)?;
            } else {
                temp.persist(path)?;
            }
            Ok(())
        })
    }

    fn load(access: &Access, id: &str) -> Result<Self> {
        ensure!(
            id.starts_with("job-")
                && id.len() <= 100
                && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
            "Unbekannter Auftrag"
        );
        let path = checked_file(access, &Path::new(DIRECTORY).join(format!("{id}.json")))?;
        let state: Self = serde_json::from_reader(BufReader::new(File::open(path)?))?;
        ensure!(
            state.schema_version == 1
                && state.job_id == id
                && state.source_root == access.source.canonical
                && state.output_root == access.output.canonical,
            "Auftrag gehört zu anderen Freigaben"
        );
        Ok(state)
    }

    fn journal(&self, access: &Access) -> Result<File> {
        let path = checked_file(
            access,
            &Path::new(DIRECTORY).join(format!("{}.proof", self.job_id)),
        )?;
        Ok(File::open(path)?)
    }

    fn status(&self, access: &Access) -> Result<Value> {
        let mut status = self.status.as_str();
        let mut completed = self.completed;
        if status == "running" {
            let file = self.journal(access)?;
            match file.try_lock_shared() {
                Ok(()) => status = "interrupted",
                Err(TryLockError::WouldBlock) => (),
                Err(TryLockError::Error(e)) => return Err(e.into()),
            }
            completed = (file.metadata()?.len() / RECORD as u64) as usize;
        }
        let mut result = json!({"job_id":self.job_id,"status":status,"total_outputs":self.total,
            "completed_outputs":completed.min(self.total),"version":self.version,"resume_job_id":self.resume_job_id});
        if let Some(saved) = &self.result {
            for field in [
                "report_file",
                "report_file_error",
                "delivery_manifest",
                "delivery_manifest_error",
                "message",
            ] {
                if let Some(value) = saved.get(field) {
                    result[field] = value.clone();
                }
            }
        }
        Ok(result)
    }
}

pub(super) fn status(access: &Access, id: &str) -> Result<Value> {
    State::load(access, id)?.status(access)
}

pub(super) struct Definition {
    pub(super) total_inputs: usize,
    state: State,
    indices: Arc<HashMap<PathBuf, usize>>,
    reuse: Arc<HashMap<usize, [u8; 32]>>,
}

impl Definition {
    pub(super) fn reused(&self) -> usize {
        self.reuse.len()
    }
    pub(super) fn is_resume(&self) -> bool {
        self.state.resume_job_id.is_some()
    }
    pub(super) fn new(
        access: &Access,
        plan: &JobPlan,
        request: Value,
        resume_job_id: Option<String>,
    ) -> Result<Self> {
        // Recreate every plan from the current grants and recipe. Persisted job
        // data is evidence only and never supplies executable paths.
        let mut sha = Sha256::new();
        serde_json::to_writer(&mut sha, &(&request, &plan.omitted_variants))?;
        let mut indices = HashMap::new();
        let mut sources = HashSet::new();
        for (i, p) in plan
            .inputs
            .iter()
            .flat_map(|group| &group.outputs)
            .enumerate()
        {
            ensure!(
                !p.destination
                    .starts_with(access.output.path.join(DIRECTORY)),
                "Ziel kollidiert mit Auftragsverzeichnis"
            );
            serde_json::to_writer(
                &mut sha,
                &(
                    &p.source,
                    &p.archive_member,
                    &p.source_sha256,
                    &p.destination,
                    compression_core::delivery::variant_hash(p)?,
                ),
            )?;
            sources.insert((&p.source, &p.archive_member));
            indices.insert(p.destination.clone(), i);
        }
        // An input omitted by every condition has no output plan carrying
        // its digest. Hash its file (or enclosing archive) once as well.
        let mut extra = HashSet::new();
        for row in &plan.omitted_variants {
            if sources.insert((&row.source, &row.archive_member)) && extra.insert(&row.source) {
                let file = access
                    .source
                    .file(row.source.strip_prefix(&access.source.path)?)?;
                let digest =
                    read_hash(&file).context("--source-root: ausgelassene Quelle lesen")?;
                serde_json::to_writer(&mut sha, &(&row.source, digest))?;
            }
        }
        let state = State {
            schema_version: 1,
            version: compression_core::VERSION.into(),
            job_id: String::new(),
            source_root: access.source.canonical.clone(),
            output_root: access.output.canonical.clone(),
            request,
            identity: format!("{:x}", sha.finalize()),
            resume_job_id,
            total: indices.len(),
            completed: 0,
            status: "running".into(),
            result: None,
        };
        let mut reuse = HashMap::new();
        if let Some(id) = &state.resume_job_id {
            let old = State::load(access, id)?;
            ensure!(
                old.request == state.request,
                "Konflikt: Rezept, Eingabe oder Ziel wurde geändert"
            );
            ensure!(
                old.identity == state.identity && old.total == state.total,
                "Konflikt: Quellen, wirksames Rezept oder Zielpfade wurden geändert"
            );
            let file = old.journal(access)?;
            file.try_lock_shared()
                .context("Der frühere Auftrag läuft noch")?;
            let mut reader = BufReader::new(file);
            let mut evidence = HashMap::new();
            let mut row = [0; RECORD];
            loop {
                match reader.read_exact(&mut row) {
                    Ok(()) => (),
                    Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
                    Err(e) => return Err(e.into()),
                }
                let index = usize::try_from(u64::from_le_bytes(row[..8].try_into()?))?;
                let digest: [u8; 32] = row[8..].try_into()?;
                ensure!(
                    index < state.total && evidence.insert(index, digest).is_none(),
                    "Ungültiger Prüfnachweis"
                );
            }
            for (i, p) in plan.inputs.iter().flat_map(|g| &g.outputs).enumerate() {
                if p.destination_exists {
                    let digest = evidence.get(&i).with_context(|| {
                        format!(
                            "Konflikt: Fremde Datei ohne Prüfnachweis: {}",
                            p.destination.display()
                        )
                    })?;
                    verify_file(access, p, digest)?;
                    reuse.insert(i, *digest);
                }
            }
        }
        Ok(Self {
            total_inputs: sources.len(),
            state,
            indices: Arc::new(indices),
            reuse: Arc::new(reuse),
        })
    }
}

fn verify_file(access: &Access, plan: &Plan, digest: &[u8; 32]) -> Result<usize> {
    let path = checked_file(access, plan.destination.strip_prefix(&access.output.path)?)?;
    let (actual, size) = read_hash(&path)?;
    ensure!(
        &actual == digest,
        "Konflikt: Ausgabe wurde geändert: {}",
        path.display()
    );
    Ok(usize::try_from(size)?)
}

pub(super) struct Log {
    access: Arc<Access>,
    state: State,
    indices: Arc<HashMap<PathBuf, usize>>,
    reuse: Arc<HashMap<usize, [u8; 32]>>,
    file: Mutex<File>,
}

fn append(file: &mut File, index: usize, digest: [u8; 32]) -> Result<()> {
    let mut row = [0; RECORD];
    row[..8].copy_from_slice(&(index as u64).to_le_bytes());
    row[8..].copy_from_slice(&digest);
    file.write_all(&row).context("Prüfnachweis schreiben")
}

impl Log {
    pub(super) fn begin(access: Arc<Access>, id: &str, definition: &Definition) -> Result<Self> {
        let mut state = definition.state.clone();
        state.job_id = id.into();
        let file = access.output.with_report_directory(DIRECTORY, |dir| {
            let mut file = File::create_new(dir.join(format!("{id}.proof")))?;
            file.try_lock()?;
            for (&index, &digest) in definition.reuse.iter() {
                append(&mut file, index, digest)?;
            }
            file.sync_all()?;
            Ok(file)
        })?;
        state.save(&access, true)?;
        Ok(Self {
            access,
            state,
            indices: definition.indices.clone(),
            reuse: definition.reuse.clone(),
            file: Mutex::new(file),
        })
    }

    pub(super) fn failed(mut self, access: &Access, error: &anyhow::Error) -> Result<()> {
        self.state.status = "error".into();
        self.state.result = Some(json!({"message":format!("{error:#}")}));
        self.state.save(access, false)
    }

    pub(super) fn finish(mut self, access: &Access, report: &FinishedReport) -> Result<()> {
        self.file.get_mut().unwrap().sync_all()?;
        self.state.status = report.status().into();
        self.state.completed = report.completed_outputs();
        self.state.result = Some(report.response(&ReportArgs {
            job_id: self.state.job_id.clone(),
            view: ReportView::Summary,
            offset: None,
            limit: None,
        })?);
        self.state.save(access, false)
    }
}

impl OutputCheckpoints for Log {
    fn prepared(&self, plan: &Plan, digest: [u8; 32]) -> Result<()> {
        let index = self.indices[&plan.destination];
        ensure!(
            !self.reuse.contains_key(&index),
            "Konflikt: Ziel seit der Planung entfernt"
        );
        append(&mut self.file.lock().unwrap(), index, digest)
    }
    fn reuse(&self, plan: &Plan) -> Result<Option<([u8; 32], usize)>> {
        if self.state.resume_job_id.is_none() {
            return Ok(None);
        }
        let index = self.indices[&plan.destination];
        let digest = self
            .reuse
            .get(&index)
            .context("Konflikt: Ziel seit der Planung belegt")?;
        Ok(Some((*digest, verify_file(&self.access, plan, digest)?)))
    }
}

// Keep at most one report in its compact representation after a restart.
// Decode only the requested rows into JSON values, even for very large exports.
#[derive(Deserialize)]
pub(super) struct SavedReport {
    outputs: Vec<Box<serde_json::value::RawValue>>,
}

impl Jobs {
    pub(crate) fn history(&self, args: HistoryArgs) -> Result<Value> {
        let dir = self.access.output.directory(Path::new(DIRECTORY))?;
        let mut ids = Vec::new();
        if dir.exists() {
            for entry in std::fs::read_dir(dir)? {
                let entry = entry?;
                let name = entry.file_name();
                if let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".json"))
                    && id.starts_with("job-")
                {
                    ids.push((entry.metadata()?.modified()?, id.to_owned()));
                }
            }
        }
        ids.sort_unstable_by(|a, b| b.cmp(a));
        let offset = args.offset.unwrap_or(0);
        let limit = args.limit.unwrap_or(report::DEFAULT_ROWS);
        let records: Vec<_> = ids
            .iter()
            .filter_map(|(_, id)| status(&self.access, id).ok())
            .collect();
        let (jobs, next) = report::page(&records, offset, limit)?;
        Ok(json!({"jobs":jobs,"offset":offset,"next_offset":next}))
    }

    pub(super) fn saved_report(&self, args: &ReportArgs) -> Result<Value> {
        let state = State::load(&self.access, &args.job_id)?;
        let mut result = state
            .result
            .context("Abschlussbericht fehlt. Status auf Unterbrechung prüfen")?;
        ensure!(result["mode"] == "summary", "Abschlussbericht fehlt");
        let page = args.view == ReportView::Page || args.offset.is_some() || args.limit.is_some();
        ensure!(
            !page || args.view != ReportView::Summary,
            "Zusammenfassung ohne offset und limit aufrufen"
        );
        if !page
            && (args.view == ReportView::Summary
                || result["report_file"]["bytes"].as_u64().unwrap_or(u64::MAX)
                    > report::MAX_BYTES as u64)
        {
            return Ok(result);
        }
        let sha = result["report_file"]["sha256"]
            .as_str()
            .context("Berichtsdatei fehlt")?;
        ensure!(
            sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
            "Ungültiger Berichtsnachweis"
        );
        let relative =
            Path::new(report_file::DIRECTORY).join(format!("{}-{sha}.json", args.job_id));
        let file = checked_file(&self.access, &relative)?;
        let read = || -> Result<Vec<u8>> {
            let raw = std::fs::read(&file)?;
            ensure!(
                format!("{:x}", Sha256::digest(&raw)) == sha,
                "Prüfsumme der Berichtsdatei stimmt nicht"
            );
            Ok(raw)
        };
        if page {
            let mut cache = self.saved.lock().unwrap();
            if cache.as_ref().is_none_or(|(key, _)| key != sha) {
                *cache = Some((sha.into(), serde_json::from_slice(&read()?)?));
            }
            let offset = args.offset.unwrap_or(0);
            let outputs = &cache.as_ref().unwrap().1.outputs;
            let (rows, next) =
                report::page(outputs, offset, args.limit.unwrap_or(report::DEFAULT_ROWS))?;
            result["mode"] = json!("page");
            result["offset"] = json!(offset);
            result["next_offset"] = json!(next);
            result["outputs"] = rows;
        } else {
            let value = serde_json::from_slice(&read()?)?;
            result["mode"] = json!("full");
            result["report"] = value;
        }
        Ok(result)
    }
}
