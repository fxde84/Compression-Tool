use super::{Approved, FinishedReport, Jobs, Phase, lock, report};
use crate::{access::Access, report_file};
use anyhow::{Context, Result, bail, ensure};
use compression_core::{
    JobPlan,
    delivery::{self, RepairPlan},
};
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum DeliveryMode {
    Record,
    Check,
}

pub(super) fn manifest_path(access: &Access, output: &Path) -> Result<PathBuf> {
    let relative = output
        .strip_prefix(&access.output.path)?
        .join(delivery::MANIFEST_NAME);
    access.output.destination(&relative)
}

pub(super) struct Review {
    current: JobPlan,
    output: PathBuf,
    approved: RepairPlan,
}

impl Review {
    pub(super) fn validate(&self, access: &Access) -> Result<()> {
        access.validate_plan(&self.current, &self.output)?;
        manifest_path(access, &self.output)?;
        Ok(())
    }

    pub(super) fn run(
        self,
        access: &Access,
        id: &str,
        cancel: &AtomicBool,
    ) -> Result<FinishedReport> {
        let path = manifest_path(access, &self.output)?;
        let result =
            delivery::repair_file_cancellable(&path, &self.current, &self.approved, cancel)?;
        let file = report_file::save(&access.output, id, &result);
        Ok(FinishedReport::repair(result, file))
    }

    fn page(&self, offset: usize, limit: usize) -> Result<Value> {
        ensure!(
            offset <= self.approved.entries.len(),
            "Offset liegt hinter dem letzten Eintrag"
        );
        ensure!(
            (1..=report::MAX_ROWS).contains(&limit),
            "Ungültige Seitengröße"
        );
        let (entries, next) = report::page(&self.approved.entries, offset, limit)?;
        Ok(json!({"offset":offset,"entries":entries,"next_offset":next}))
    }
}

impl Jobs {
    pub(super) fn check_delivery(&self, current: JobPlan, output: PathBuf) -> Result<Value> {
        let path = manifest_path(&self.access, &output)?;
        let approved = delivery::check_file(&path, &current)?;
        let mut counts = BTreeMap::<String, usize>::new();
        let mut repairs = 0;
        for row in &approved.entries {
            let status = serde_json::to_value(&row.status)?;
            *counts
                .entry(
                    status
                        .as_str()
                        .context("Unbekannter Lieferstatus")?
                        .to_owned(),
                )
                .or_default() += 1;
            repairs += usize::from(row.status.is_repairable());
        }
        let review = Review {
            current,
            output,
            approved,
        };
        let mut result = review.page(0, report::DEFAULT_ROWS)?;
        result["counts"] = json!(counts);
        result["repairable"] = json!(repairs);
        result["plan_id"] = json!(self.register(Approved::Repair(review), repairs)?);
        Ok(result)
    }

    pub(crate) fn delivery_page(
        &self,
        plan_id: &str,
        offset: usize,
        limit: Option<usize>,
    ) -> Result<Value> {
        let key = self.key(plan_id, "plan")?;
        let registry = lock(&self.registry);
        let entry = registry
            .entries
            .get(&key)
            .context("Unbekannter Reparaturplan")?;
        let Phase::Planned(Approved::Repair(review)) = &entry.phase else {
            bail!("Kein offener Reparaturplan");
        };
        review.page(offset, limit.unwrap_or(report::DEFAULT_ROWS))
    }
}
