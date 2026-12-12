use super::{ComparisonSide, SharedSession};
use compression_core::{
    DeferredPreview, PerformanceLimits, PerformanceOptions, PreviewMeasurement, PreviewStart,
    VariantPreview,
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tauri::State;

const STALE: &str = "Diese Bildvorschau ist nicht mehr aktuell.";

#[derive(Default)]
struct PendingImages {
    sides: [Vec<u8>; 2],
    display_ram_bytes: u64,
    options: PerformanceOptions,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct VariantKey {
    id: u64,
    input: usize,
    output: usize,
}

#[derive(Default)]
pub(super) struct VisualPreview {
    request: u64,
    cancel: Option<Arc<AtomicBool>>,
    // Both sides are moved to IPC exactly once. Closing drops any unread side.
    images: Option<PendingImages>,
    measurement: Option<(VariantKey, Box<DeferredPreview>)>,
    // Only the exact byte count survives closing, never a bitmap or container.
    last_size: Option<(VariantKey, usize)>,
}

impl VisualPreview {
    pub(super) fn clear(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.images = None;
        self.measurement = None;
    }

    pub(super) fn reset(&mut self) {
        self.clear();
        self.request = 0;
        self.last_size = None;
    }

    fn begin(&mut self, request: u64) -> Result<Arc<AtomicBool>, String> {
        if request <= self.request {
            return Err(STALE.into());
        }
        self.clear();
        self.request = request;
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Some(cancel.clone());
        Ok(cancel)
    }

    fn release(&mut self, request: u64) {
        // A close can arrive before an asynchronous request has entered its handler.
        if request >= self.request {
            self.clear();
            self.request = request;
        }
    }

    fn take_image(&mut self, request: u64, side: ComparisonSide) -> Result<Vec<u8>, String> {
        if self.request != request {
            return Err(STALE.into());
        }
        let images = self.images.as_mut().ok_or(STALE)?;
        let index = match side {
            ComparisonSide::Before => 0,
            ComparisonSide::After => 1,
        };
        if images.sides[index].is_empty() {
            return Err(STALE.into());
        }
        // A large trial may have encoded for minutes since the initial RAM check.
        if images.display_ram_bytes > 0
            && let Err(error) = PerformanceLimits::for_plan(images.options)
                .and_then(|limits| limits.check_input(images.display_ram_bytes))
        {
            self.clear();
            return Err(error.to_string());
        }
        let bytes = std::mem::take(&mut images.sides[index]);
        if images.sides.iter().all(Vec::is_empty) {
            self.images = None;
        }
        Ok(bytes)
    }
}

#[tauri::command]
pub(super) async fn preview_variant(
    id: u64,
    input_index: usize,
    output_index: usize,
    request: u64,
    state: State<'_, SharedSession>,
    reader: State<'_, tauri::async_runtime::Mutex<()>>,
) -> Result<Value, String> {
    let key = VariantKey {
        id,
        input: input_index,
        output: output_index,
    };
    let (cancel, cached_size) = {
        let mut session = state.lock().unwrap();
        if session.id != id || session.preview.is_none() {
            return Err(STALE.into());
        }
        let cancel = session.visual.begin(request)?;
        let cached = session
            .visual
            .last_size
            .filter(|(k, _)| *k == key)
            .map(|(_, size)| size);
        (cancel, cached)
    };
    let (output, action, options) = {
        let session = state.lock().unwrap();
        let plan = session
            .preview
            .as_ref()
            .filter(|_| session.id == id)
            .ok_or(STALE)?;
        let input = plan
            .inputs
            .get(input_index)
            .ok_or("Das gewählte Bild fehlt im Plan.")?;
        let output = input
            .outputs
            .get(output_index)
            .ok_or("Die gewählte Variante fehlt im Plan.")?;
        (
            output.clone(),
            input.original_action,
            plan.performance_options,
        )
    };
    let before_bytes = output.input_bytes;
    let worker_cancel = cancel.clone();
    let early_plan = output.clone();
    let early = tauri::async_runtime::spawn_blocking(move || {
        early_plan.start_visual_preview(action, options, cached_size.is_some(), &worker_cancel)
    })
    .await
    .map_err(|error| error.to_string())?;
    let result = match early {
        Ok(None) => {
            let _slot = reader.lock().await;
            if cancel.load(Ordering::Relaxed) {
                return Err(STALE.into());
            }
            let worker_cancel = cancel.clone();
            tauri::async_runtime::spawn_blocking(move || {
                output
                    .preview_images(action, options, &worker_cancel)
                    .map(PreviewStart::Complete)
            })
            .await
            .map_err(|error| error.to_string())?
        }
        Ok(Some(early)) => Ok(early),
        Err(error) => Err(error),
    };
    let mut session = state.lock().unwrap();
    if cancel.load(Ordering::Relaxed) {
        return Err(STALE.into());
    }
    match result {
        Ok(PreviewStart::Source(probe)) => {
            let display_ram_bytes = probe.display_ram_bytes;
            let status = if probe.same_pixels {
                "measuring"
            } else {
                "rendering"
            };
            let mut response = json!({"status":status, "before_bytes":before_bytes});
            let available_size = session
                .visual
                .last_size
                .filter(|(k, _)| *k == key && probe.same_pixels);
            let bytes = if let Some((_, size)) = available_size {
                response["after_bytes"] = json!(size);
                probe.into_bytes()
            } else {
                // Both the encoder and the IPC response need the verified source.
                let bytes = probe.bytes().to_vec();
                session.visual.measurement = Some((key, probe));
                bytes
            };
            session.visual.images = Some(PendingImages {
                sides: [bytes, Vec::new()],
                display_ram_bytes,
                options,
            });
            Ok(response)
        }
        Ok(PreviewStart::Complete(VariantPreview::Ready(images))) => {
            let response = json!({
                "status": "ready", "before_bytes": before_bytes,
                "after_bytes": images.output_bytes, "byte_limit": images.byte_limit,
                "webp_selection": images.webp_selection
            });
            session.visual.images = Some(PendingImages {
                sides: [images.before, images.after],
                display_ram_bytes: images.display_ram_bytes,
                options,
            });
            Ok(response)
        }
        Ok(PreviewStart::Complete(VariantPreview::Skipped { reason, byte_limit })) => {
            session.visual.clear();
            Ok(json!({"status": "skipped", "reason": reason, "byte_limit": byte_limit}))
        }
        Err(error) => {
            session.visual.clear();
            Err(format!("{error:#}"))
        }
    }
}

#[tauri::command]
pub(super) async fn measure_preview_variant(
    id: u64,
    request: u64,
    input_index: usize,
    output_index: usize,
    state: State<'_, SharedSession>,
    reader: State<'_, tauri::async_runtime::Mutex<()>>,
) -> Result<Value, String> {
    let key = VariantKey {
        id,
        input: input_index,
        output: output_index,
    };
    let _slot = reader.lock().await;
    let (probe, cancel, cached) = {
        let mut session = state.lock().unwrap();
        if session.id != id
            || session.visual.request != request
            || !session
                .visual
                .measurement
                .as_ref()
                .is_some_and(|(k, _)| *k == key)
        {
            return Err(STALE.into());
        }
        let cancel = session.visual.cancel.clone().ok_or(STALE)?;
        let cached = session
            .visual
            .last_size
            .filter(|(k, _)| *k == key)
            .map(|(_, size)| size);
        (
            session.visual.measurement.take().ok_or(STALE)?.1,
            cancel,
            cached,
        )
    };
    let before_bytes = probe.bytes().len();
    let worker_cancel = cancel.clone();
    let display_ram_bytes = probe.display_ram_bytes;
    let options = probe.options;
    let measured =
        tauri::async_runtime::spawn_blocking(move || probe.measure(cached, &worker_cancel))
            .await
            .map_err(|error| error.to_string())?;
    let mut session = state.lock().unwrap();
    if session.id != id || session.preview.is_none() {
        return Err(STALE.into());
    }
    // A close cannot interrupt a running codec. Its completed PNG measurement
    // remains valid for this immutable plan and can serve an immediately reopened row.
    if let Ok(PreviewMeasurement::Ready {
        output_bytes,
        after: None,
        ..
    }) = &measured
    {
        session.visual.last_size = Some((key, *output_bytes));
    }
    if session.visual.request != request || cancel.load(Ordering::Relaxed) {
        return Err(STALE.into());
    }
    match measured.map_err(|error| format!("{error:#}"))? {
        PreviewMeasurement::Ready {
            output_bytes,
            after,
            byte_limit,
            webp_selection,
        } => {
            if let Some(bytes) = after {
                let pending = session.visual.images.get_or_insert_with(|| PendingImages {
                    sides: Default::default(),
                    display_ram_bytes,
                    options,
                });
                pending.sides[1] = bytes;
            }
            Ok(
                json!({"status":"ready", "before_bytes":before_bytes, "after_bytes":output_bytes, "byte_limit":byte_limit, "webp_selection":webp_selection}),
            )
        }
        PreviewMeasurement::Skipped { reason, byte_limit } => {
            Ok(json!({"status":"skipped", "reason":reason, "byte_limit":byte_limit}))
        }
    }
}

#[tauri::command]
pub(super) async fn preview_variant_image(
    id: u64,
    request: u64,
    side: ComparisonSide,
    state: State<'_, SharedSession>,
) -> Result<tauri::ipc::Response, String> {
    let mut session = state.lock().unwrap();
    if session.id != id {
        return Err(STALE.into());
    }
    Ok(tauri::ipc::Response::new(
        session.visual.take_image(request, side)?,
    ))
}

#[tauri::command]
pub(super) fn release_variant_preview(id: u64, request: u64, state: State<'_, SharedSession>) {
    let mut session = state.lock().unwrap();
    if session.id == id {
        session.visual.release(request);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::Session;
    use compression_core::JobPlan;

    #[test]
    fn a_late_open_or_close_cannot_replace_the_current_pixels() {
        let mut visual = VisualPreview::default();
        let first = visual.begin(1).unwrap();
        let second = visual.begin(2).unwrap();
        assert!(first.load(Ordering::Relaxed));
        visual.images = Some(PendingImages {
            sides: [vec![7], vec![8]],
            ..Default::default()
        });
        visual.release(1);
        assert!(!second.load(Ordering::Relaxed));
        assert!(visual.take_image(1, ComparisonSide::After).is_err());
        assert_eq!(visual.take_image(2, ComparisonSide::Before).unwrap(), [7]);
        assert!(visual.take_image(2, ComparisonSide::Before).is_err());
        assert_eq!(visual.take_image(2, ComparisonSide::After).unwrap(), [8]);
        assert!(visual.images.is_none());
        visual.release(3);
        assert!(visual.begin(3).is_err());
        visual.reset();
        assert!(visual.begin(1).is_ok());
    }

    #[test]
    fn rejects_large_browser_handoff_and_releases_buffers_when_ram_is_too_low() {
        let mut visual = VisualPreview::default();
        visual.begin(1).unwrap();
        visual.images = Some(PendingImages {
            sides: [vec![7], vec![8]],
            display_ram_bytes: 2 * 1024 * 1024,
            options: PerformanceOptions {
                threads: None,
                ram_mib: Some(1),
            },
        });
        let error = visual.take_image(1, ComparisonSide::Before).unwrap_err();
        assert!(error.contains("RAM-Limit"));
        assert!(visual.images.is_none());
    }

    #[test]
    fn export_cancels_the_in_flight_trial_and_releases_unread_images() {
        let mut session = Session {
            id: 8,
            preview: Some(JobPlan {
                schema_version: 1,
                output_root: None,
                inputs: vec![],
                omitted_variants: vec![],
                performance_options: Default::default(),
                performance: None,
            }),
            ..Default::default()
        };
        let trial = session.visual.begin(1).unwrap();
        session.visual.images = Some(PendingImages {
            sides: [vec![7], vec![8]],
            ..Default::default()
        });
        assert!(session.begin_export(8, Arc::default()).is_some());
        assert!(trial.load(Ordering::Relaxed));
        assert!(
            session
                .visual
                .take_image(1, ComparisonSide::Before)
                .is_err()
        );
    }
}
