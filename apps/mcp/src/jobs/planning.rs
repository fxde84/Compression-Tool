use super::{Approved, Jobs, Workload, lock, report, storage};
use crate::PlanArgs;
use anyhow::{Context, Result, bail, ensure};
use compression_core::{JobPlan, PerformanceOptions, PlanningFailures, with_performance};
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct PlanningId {
    pub(crate) planning_id: String,
}

pub(super) struct Task {
    id: String,
    result: Arc<Mutex<Option<Value>>>,
    pub(super) worker: JoinHandle<()>,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Row<'a> {
    Output {
        input_index: usize,
        output_index: usize,
        estimated_ram_bytes: Option<u64>,
        original_action: compression_core::OriginalAction,
        #[serde(skip_serializing_if = "Option::is_none")]
        original_output_count: Option<usize>,
        output: &'a compression_core::Plan,
    },
    Omitted {
        omitted: &'a compression_core::OmittedVariant,
    },
}

impl Jobs {
    pub(crate) fn submit(self: &Arc<Self>, args: PlanArgs) -> Result<Value> {
        self.open()?;
        if !args.background {
            return self.prepare(args);
        }
        let mut slot = self.planning.lock().unwrap();
        ensure!(
            slot.as_ref().is_none_or(|task| task.worker.is_finished()),
            "Eine Hintergrundplanung läuft bereits"
        );
        let id = {
            let mut registry = lock(&self.registry);
            registry.next += 1;
            format!("planning-{}-{}", self.session, registry.next)
        };
        let service = Arc::clone(self);
        let result = Arc::new(Mutex::new(None));
        let done = Arc::clone(&result);
        let worker = thread::Builder::new()
            .name("mcp-plan".into())
            .spawn(move || {
                let value = match service.prepare(args) {
                    Ok(mut value) => {
                        if value["mode"] != "blocked" {
                            value["status"] = json!("ready");
                        }
                        value
                    }
                    Err(error) => compression_core::error_report(&error),
                };
                *done.lock().unwrap() = Some(value);
            })?;
        let initial = json!({"planning_id":id, "status":"planning"});
        *slot = Some(Task { id, result, worker });
        Ok(initial)
    }

    pub(crate) fn planning_status(&self, id: &str) -> Result<Value> {
        let slot = self.planning.lock().unwrap();
        let task = slot
            .as_ref()
            .filter(|t| t.id == id)
            .context("Unbekannte Planungs-ID")?;
        let result = task.result.lock().unwrap();
        if let Some(value) = result.as_ref() {
            return Ok(value.clone());
        }
        ensure!(
            !task.worker.is_finished(),
            "Hintergrundplanung unerwartet beendet"
        );
        Ok(json!({"planning_id":id,"status":"planning"}))
    }

    fn prepare(&self, args: PlanArgs) -> Result<Value> {
        let limits = PerformanceOptions {
            threads: args.threads,
            ram_mib: args.ram_mib,
        };
        let mut error = match with_performance(limits, || self.plan_job(args)) {
            Ok(view) => return Ok(view),
            Err(error) => error,
        };
        if let Some(failed) = error.downcast_mut::<PlanningFailures>()
            && (failed.blocked_outputs.len() > report::MAX_ROWS
                || report::encode_bounded(
                    &failed.blocked_outputs,
                    &mut vec![0; report::MAX_BYTES / 2],
                )?
                .is_none())
        {
            let blocked = std::mem::take(&mut failed.blocked_outputs);
            let count = blocked.len();
            let id = self.register(Approved::Blocked(blocked), 0)?;
            return Ok(json!({"mode":"blocked","status":"error","plan_id":id,
                "message":"Planung blockiert. Details mit get_plan_page prüfen.",
                "conflicts":count,"total_rows":count,"next_offset":0}));
        }
        Err(error)
    }

    pub(super) fn preview(
        &self,
        plan: JobPlan,
        output: PathBuf,
        record: bool,
        checkpoint: storage::Definition,
    ) -> Result<Value> {
        let work = Workload::from_plan(&plan);
        let count = work.total_outputs + work.omitted_variants;
        let mut result = json!({"mode":"summary","workload":work,"total_rows":count,
            "total_inputs":checkpoint.total_inputs,"conflicts":work.existing_outputs-checkpoint.reused(),
            "warnings":work.hint.iter().collect::<Vec<_>>(),
            "plan":{"schema_version":plan.schema_version,"performance":plan.performance,
                "output_root":plan.output_root,"performance_options":plan.performance_options},
            "next_offset":0});
        if count <= report::MAX_ROWS
            && report::encode_bounded(&plan, &mut vec![0; report::MAX_BYTES])?.is_some()
        {
            result["mode"] = json!("full");
            result["plan"] = serde_json::to_value(&plan)?;
            result["next_offset"] = Value::Null;
        }
        if checkpoint.is_resume() {
            result["resume"] = json!({"reused":checkpoint.reused(),"pending":work.total_outputs-checkpoint.reused()});
        }
        let id = self.register(
            Approved::Images {
                plan,
                output,
                record,
                checkpoint,
            },
            work.total_outputs,
        )?;
        result["plan_id"] = json!(id);
        Ok(result)
    }

    pub(crate) fn plan_page(&self, id: &str, offset: usize, limit: Option<usize>) -> Result<Value> {
        let key = self.key(id, "plan")?;
        let book = lock(&self.registry);
        let entry = book.entries.get(&key).context("Unbekannter Plan")?;
        let limit = limit.unwrap_or(report::DEFAULT_ROWS);
        let (values, next) = match &entry.phase {
            super::Phase::Planned(Approved::Images { plan, .. }) => {
                let rows = plan
                    .inputs
                    .iter()
                    .enumerate()
                    .flat_map(|(index, group)| {
                        group
                            .outputs
                            .iter()
                            .enumerate()
                            .map(move |(variant, output)| Row::Output {
                                input_index: index,
                                output_index: variant,
                                output,
                                estimated_ram_bytes: group.estimated_ram_bytes,
                                original_action: group.original_action,
                                original_output_count: group.original_output_count,
                            })
                    })
                    .chain(
                        plan.omitted_variants
                            .iter()
                            .map(|omitted| Row::Omitted { omitted }),
                    );
                report::rows(
                    rows.skip(offset),
                    entry.total + plan.omitted_variants.len(),
                    offset,
                    limit,
                    "Planzeile",
                )?
            }
            super::Phase::Planned(Approved::Blocked(rows)) => report::rows(
                rows.iter().skip(offset),
                rows.len(),
                offset,
                limit,
                "Konfliktzeile",
            )?,
            _ => bail!("Kein offener Bildplan"),
        };
        Ok(json!({"plan_id":id,"offset":offset,"rows":values,"next_offset":next}))
    }
}
