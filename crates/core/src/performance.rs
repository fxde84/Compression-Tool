//! Local resource detection and memory estimates used by the batch coordinator.
use crate::{Operation, Plan, Preset, Resampling};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::cell::Cell;

const MIB: u64 = 1 << 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PerformanceOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub threads: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ram_mib: Option<u64>,
}

thread_local! {
    static REQUESTED: Cell<PerformanceOptions> = Cell::new(PerformanceOptions::default());
}

/// Scope options to this caller. Other desktop/MCP requests can choose different limits.
pub fn with_performance<T>(options: PerformanceOptions, action: impl FnOnce() -> T) -> T {
    struct Restore(PerformanceOptions);
    impl Drop for Restore {
        fn drop(&mut self) {
            REQUESTED.set(self.0);
        }
    }
    let _restore = Restore(REQUESTED.replace(options));
    action()
}

impl PerformanceOptions {
    pub fn current() -> Result<Self> {
        let requested = REQUESTED.get();
        requested.validate()?;
        let environment = Self {
            threads: env_number("BILDKERN_THREADS")?
                .map(usize::try_from)
                .transpose()
                .context("Threadzahl zu groß")?,
            ram_mib: env_number("BILDKERN_RAM_MIB")?,
        };
        environment.validate()?;
        Ok(Self {
            threads: [requested.threads, environment.threads]
                .into_iter()
                .flatten()
                .min(),
            ram_mib: [requested.ram_mib, environment.ram_mib]
                .into_iter()
                .flatten()
                .min(),
        })
    }

    fn validate(self) -> Result<()> {
        ensure!(
            self.threads != Some(0),
            "Threadlimit muss mindestens 1 sein"
        );
        ensure!(
            self.ram_mib != Some(0),
            "RAM-Limit muss mindestens 1 MiB sein"
        );
        ensure!(
            self.ram_mib.unwrap_or(0) <= u64::MAX / MIB,
            "RAM-Limit zu groß"
        );
        Ok(())
    }
}

fn env_number(name: &str) -> Result<Option<u64>> {
    std::env::var_os(name)
        .map(|value| {
            value
                .to_str()
                .and_then(|s| s.parse::<u64>().ok())
                .filter(|v| *v > 0)
                .with_context(|| format!("{name} erfordert eine positive ganze Zahl"))
        })
        .transpose()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PerformanceLimits {
    pub logical_cpus: usize,
    pub max_threads: usize,
    pub total_memory_bytes: u64,
    pub available_memory_bytes: u64,
    pub ram_budget_bytes: u64,
}

impl PerformanceLimits {
    pub fn detect() -> Result<Self> {
        Self::for_plan(PerformanceOptions::default())
    }

    /// Saved limits remain ceilings; a different receiving machine may lower them further.
    pub fn for_plan(stored: PerformanceOptions) -> Result<Self> {
        let current = PerformanceOptions::current()?;
        stored.validate()?;
        let cpus = std::thread::available_parallelism()
            .context("Nutzbare Prozessoren ermitteln")?
            .get();
        let (total, available) = physical_memory()?;
        Ok(Self {
            logical_cpus: cpus,
            max_threads: [current.threads, stored.threads]
                .into_iter()
                .flatten()
                .fold(cpus, usize::min),
            total_memory_bytes: total,
            available_memory_bytes: available,
            ram_budget_bytes: [current.ram_mib, stored.ram_mib]
                .into_iter()
                .flatten()
                .map(|mib| mib * MIB)
                .fold(available / 2, u64::min),
        })
    }

    pub fn check_input(&self, bytes: u64) -> Result<()> {
        check_budget(bytes, self.ram_budget_bytes)
    }
}

fn check_budget(bytes: u64, budget: u64) -> Result<()> {
    ensure!(
        bytes <= budget,
        "RAM-Limit zu klein: geschätzt {} MiB für diese Eingabe, verfügbarer Auftragsrahmen {} MiB",
        bytes.div_ceil(MIB),
        budget / MIB
    );
    Ok(())
}

// Batch workers already hold their share of the budget. Standalone operations
// such as CLI image inspection have no reservation and sample available RAM.
pub(crate) fn check_working_set(bytes: u64) -> Result<()> {
    if let Some(budget) = crate::job::scheduler::current_reservation() {
        check_budget(bytes, budget)
    } else {
        PerformanceLimits::detect()?.check_input(bytes)
    }
}

#[cfg(windows)]
fn physical_memory() -> Result<(u64, u64)> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // The initialized structure and dwLength match the SDK layout for this architecture.
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return Err(std::io::Error::last_os_error()).context("Windows-Arbeitsspeicher ermitteln");
    }
    Ok((status.ullTotalPhys, status.ullAvailPhys))
}

#[cfg(target_os = "linux")]
fn physical_memory() -> Result<(u64, u64)> {
    use std::{
        fs,
        path::{Component, Path},
    };
    let info = fs::read_to_string("/proc/meminfo").context("Linux-Arbeitsspeicher ermitteln")?;
    let kib = |key| {
        info.lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| *name == key)
            .and_then(|(_, value)| value.split_whitespace().next())
            .and_then(|n| n.parse::<u64>().ok())
            .and_then(|n| n.checked_mul(1024))
            .with_context(|| format!("Speicherangabe fehlt in /proc/meminfo: {key}"))
    };
    let (mut total, mut available) = (kib("MemTotal")?, kib("MemAvailable")?);
    // A container can see host-wide MemAvailable while its own cgroup is much smaller.
    // Check accessible parents too: the effective cap may live above the current group.
    let groups = fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    for line in groups.lines() {
        let mut fields = line.splitn(3, ':');
        let (_, Some(controllers), Some(relative)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let (mount, limit, usage) = if controllers.is_empty() {
            (Path::new("/sys/fs/cgroup"), "memory.max", "memory.current")
        } else if controllers
            .split(',')
            .any(|controller| controller == "memory")
        {
            (
                Path::new("/sys/fs/cgroup/memory"),
                "memory.limit_in_bytes",
                "memory.usage_in_bytes",
            )
        } else {
            continue;
        };
        let relative = Path::new(relative.trim_start_matches('/'));
        let leaf = if relative
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
        {
            mount.join(relative)
        } else {
            mount.to_owned()
        };
        for dir in leaf.ancestors().take_while(|dir| dir.starts_with(mount)) {
            let number = |name| {
                fs::read_to_string(dir.join(name))
                    .ok()?
                    .trim()
                    .parse::<u64>()
                    .ok()
            };
            if let (Some(cap), Some(current)) = (number(limit), number(usage)) {
                total = total.min(cap);
                available = available.min(cap.saturating_sub(current));
            }
        }
    }
    Ok((total, available))
}

#[cfg(not(any(windows, target_os = "linux")))]
fn physical_memory() -> Result<(u64, u64)> {
    anyhow::bail!("Automatische RAM-Erkennung erfordert Windows oder Linux")
}

/// File bytes, temporary compressed candidates and fixed codec/worker overhead.
pub(crate) fn estimate_read_bytes(file_size: u64) -> u64 {
    (16 * MIB).saturating_add(file_size.saturating_mul(3))
}

fn pixels(width: u32, height: u32) -> u64 {
    u64::from(width) * u64::from(height)
}

// Large original-size PNGs use only the serial lossless encoder. Reserve its
// decoded, unfiltered, filtered, candidate and verification buffers, including
// room for Adam7 rows and optional metadata. Resampling has a different cost.
pub(crate) fn large_png_weight(file_size: u64, width: u32, height: u32, depth: u8) -> Option<u64> {
    let rgba = pixels(width, height).saturating_mul(if depth > 8 { 8 } else { 4 });
    (rgba > crate::png_image::MAX_BYTES as u64).then(|| {
        estimate_read_bytes(file_size)
            .saturating_add(128 * MIB)
            .saturating_add(rgba.saturating_mul(6))
    })
}

pub(crate) fn large_png_header_weight(data: &[u8]) -> Option<u64> {
    if !data.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
        return None;
    }
    let (width, height) = header_dimensions(data)?;
    large_png_weight(data.len() as u64, width, height, *data.get(24)?)
}

pub(crate) fn source_weight(file_size: u64, width: u32, height: u32) -> u64 {
    estimate_read_bytes(file_size).saturating_add(pixels(width, height).saturating_mul(32))
}

// Read container metadata before any full raster allocation. If a format/header
// is invalid, the normal decoder supplies its existing format-specific error.
fn header_dimensions(data: &[u8]) -> Option<(u32, u32)> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
        return Some((
            u32::from_be_bytes(data.get(16..20)?.try_into().ok()?),
            u32::from_be_bytes(data.get(20..24)?.try_into().ok()?),
        ));
    }
    if data.starts_with(&[0xff, 0xd8]) {
        let header = turbojpeg::read_header(data).ok()?;
        return Some((
            header.width.try_into().ok()?,
            header.height.try_into().ok()?,
        ));
    }
    if crate::psd_image::has_signature(data) {
        return Some((
            u32::from_be_bytes(data.get(18..22)?.try_into().ok()?),
            u32::from_be_bytes(data.get(14..18)?.try_into().ok()?),
        ));
    }
    if crate::gif_image::has_signature(data) {
        return Some((
            u16::from_le_bytes(data.get(6..8)?.try_into().ok()?) as u32,
            u16::from_le_bytes(data.get(8..10)?.try_into().ok()?) as u32,
        ));
    }
    if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        let header = webp::BitstreamFeatures::new(data)?;
        return Some((header.width(), header.height()));
    }
    if crate::tiff_image::has_signature(data) {
        let mut decoder = tiff::decoder::Decoder::new(std::io::Cursor::new(data)).ok()?;
        return decoder.dimensions().ok();
    }
    if crate::heic_image::has_signature(data) {
        let header = heifer::read_info(data).ok()?;
        return Some((header.width, header.height));
    }
    if crate::jxl_image::has_signature(data) {
        return crate::jxl_image::dimensions(data);
    }
    None
}

fn filter_scratch(src: (u32, u32), dest: (u32, u32), filter: Resampling) -> u64 {
    if filter == Resampling::Nearest || src == dest {
        return 0;
    }
    // Convolution may allocate in either axis order, with up to four f32 channels.
    pixels(src.0, dest.1)
        .max(pixels(dest.0, src.1))
        .saturating_mul(16)
}

// GIF planning also renders to validate its palette. EXIF/XMP can swap source axes
// before the full planner resolves orientation. Bound both valid orientations here.
fn gif_planning_scratch(size: (u32, u32), settings: crate::ResizeSettings) -> u64 {
    [size, (size.1, size.0)]
        .into_iter()
        .filter_map(|src| {
            let dest = settings.estimated_dimensions(src.0, src.1)?;
            let edited = settings.photo_edit.dimensions(src).ok()?;
            let edit_bytes = if settings.photo_edit.is_empty() {
                0
            } else {
                pixels(src.0, src.1).saturating_mul(16)
            };
            Some(
                pixels(dest.0, dest.1)
                    .saturating_mul(32)
                    .saturating_add(edit_bytes)
                    .saturating_add(filter_scratch(edited, dest, settings.resampling)),
            )
        })
        .max()
        .unwrap_or(0)
}

pub(crate) fn estimate_series_scan_bytes(data: &[u8]) -> u64 {
    header_dimensions(data).map_or_else(
        || estimate_read_bytes(data.len() as u64),
        |(w, h)| source_weight(data.len() as u64, w, h),
    )
}

pub(crate) fn estimate_batch_planning_bytes(
    data: &[u8],
    outputs: &[(crate::Output, Option<crate::recipe::PackName>)],
    frame: Option<crate::SeriesCrop>,
) -> u64 {
    if outputs.iter().all(|(output, _)| output.copy_original) {
        return estimate_read_bytes(data.len() as u64);
    }
    if frame.is_none()
        && let Some(weight) = large_png_header_weight(data)
        && outputs.iter().all(|(out, _)| {
            out.copy_original || out.resize.is_none() && crate::extension(&out.destination) == "png"
        })
    {
        return weight;
    }
    let Some(size) = header_dimensions(data) else {
        return estimate_read_bytes(data.len() as u64);
    };
    let mut base = source_weight(data.len() as u64, size.0, size.1);
    let working_size = if let Some(frame) = frame {
        let Ok(canvas) = frame.canvas_size() else {
            return u64::MAX;
        };
        base = base.saturating_add(pixels(canvas.0, canvas.1).saturating_mul(8));
        canvas
    } else {
        size
    };
    let scratch = outputs
        .iter()
        .filter_map(|(out, _)| {
            if !out.copy_original && crate::extension(&out.destination) == "gif" {
                let settings = out.resize.or_else(|| {
                    crate::ResizeSettings::for_conversion(data, &out.destination, out.quality)
                })?;
                let mut scratch = gif_planning_scratch(working_size, settings);
                if frame.is_some() && settings.resampling != Resampling::Nearest {
                    // A padded frame can dwarf the source; color conversion may build a full F32x4 plane.
                    scratch = scratch
                        .saturating_add(pixels(working_size.0, working_size.1).saturating_mul(16));
                }
                Some(scratch)
            } else {
                None
            }
        })
        .max()
        .unwrap_or(0);
    base.saturating_add(scratch)
}

pub(crate) fn estimate_execution_bytes(data: &[u8], outputs: &[Plan]) -> Result<u64> {
    // A saved plan is editable. Confirm the header area and recipe geometry before
    // recreating a candidate can decode it or render a GIF at an unexpected size.
    if let Some((w, h)) = header_dimensions(data) {
        for plan in outputs {
            if plan.operation == Operation::OptimizePngLossless {
                ensure!(
                    data.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
                        && data.get(24) == Some(&plan.bit_depth),
                    "PNG-Bittiefe stimmt nicht mit dem Bildkopf überein. Auftrag neu planen"
                );
            }
            ensure!(
                plan.operation != Operation::CopyOriginal || plan.resize.is_none(),
                "Originalkopie enthält eine Größenänderung. Auftrag neu planen"
            );
            ensure!(
                (plan.width, plan.height) == (w, h) || (plan.width, plan.height) == (h, w),
                "Plan und Bildkopf haben unterschiedliche Abmessungen. Auftrag neu planen"
            );
            if let Some(resize) = &plan.resize {
                let working_size = if let Some(frame) = resize.series_crop {
                    ensure!(
                        frame.width > 0
                            && frame.height > 0
                            && frame
                                .x
                                .checked_add(frame.width)
                                .is_some_and(|x| x <= plan.width)
                            && frame
                                .y
                                .checked_add(frame.height)
                                .is_some_and(|y| y <= plan.height),
                        "Serienrahmen liegt außerhalb der Quelle. Auftrag neu planen"
                    );
                    frame.canvas_size()?
                } else {
                    (plan.width, plan.height)
                };
                ensure!(
                    resize
                        .settings
                        .estimated_dimensions(working_size.0, working_size.1)
                        == Some((resize.output_width, resize.output_height)),
                    "Zielmaße stimmen nicht mit dem Rezept überein. Auftrag neu planen"
                );
            }
        }
    }
    Ok(estimate_input_bytes(outputs))
}

// Variants are produced one after the other from the same decoded source.
pub(crate) fn estimate_input_bytes(outputs: &[Plan]) -> u64 {
    outputs
        .iter()
        .map(|plan| {
            if plan.operation == Operation::CopyOriginal && plan.resize.is_none() {
                return estimate_read_bytes(plan.input_bytes as u64);
            }
            if plan.operation == Operation::OptimizePngLossless
                && plan.resize.is_none()
                && let Some(weight) = large_png_weight(
                    plan.input_bytes as u64,
                    plan.width,
                    plan.height,
                    plan.bit_depth,
                )
            {
                return weight;
            }
            let mut weight = source_weight(plan.input_bytes as u64, plan.width, plan.height);
            if plan.bit_depth > 8 {
                weight = weight.saturating_add(pixels(plan.width, plan.height).saturating_mul(8));
            }
            let (w, h) = plan.resize.as_ref().map_or((plan.width, plan.height), |r| {
                (r.output_width, r.output_height)
            });
            let (target_bpp, scratch) = match plan.operation {
                Operation::ResizeToAvifLossless
                | Operation::ResizeToAvifLossy
                | Operation::ResizeToHeicLossless
                | Operation::ResizeToHeicLossy
                | Operation::ResizeToJxlLossless
                | Operation::ArchiveJpegToJxl
                | Operation::RestoreJpegFromJxl => (96, 32 * MIB),
                _ if matches!(
                    plan.preset,
                    Preset::SmallestPixelExact | Preset::SmallestPixelExactRgba
                ) =>
                {
                    (64, 32 * MIB)
                }
                _ if plan.preset == Preset::Adaptive
                    && pixels(w, h) <= crate::png_image::MAX_SEARCH_PIXELS =>
                {
                    // Only the bounded second search retains the fast candidate and
                    // the indexed pixel buffers. Larger images finish in the fast path.
                    (32, pixels(w, h) * 8)
                }
                _ => (32, 0),
            };
            weight = weight
                .saturating_add(pixels(w, h).saturating_mul(target_bpp))
                .saturating_add(scratch);
            if plan.preset == Preset::WebpMaxLossless
                || (plan.max_bytes.is_some() && plan.min_quality != plan.quality)
            {
                // Keep one verified candidate while encoding the next variant.
                let candidate = pixels(w, h)
                    .saturating_mul(8)
                    .saturating_add(estimate_read_bytes(plan.input_bytes as u64));
                weight = weight.saturating_add(candidate.min(plan.max_bytes.unwrap_or(u64::MAX)));
            }
            if let Some(resize) = &plan.resize {
                let working_size = if let Some(frame) = resize.series_crop {
                    let Ok(canvas) = frame.canvas_size() else {
                        return u64::MAX;
                    };
                    let bytes_per_pixel = if resize.settings.resampling == Resampling::Nearest {
                        8
                    } else {
                        24
                    };
                    weight = weight
                        .saturating_add(pixels(canvas.0, canvas.1).saturating_mul(bytes_per_pixel));
                    canvas
                } else {
                    (plan.width, plan.height)
                };
                let Ok(edited_size) = resize.settings.photo_edit.dimensions(working_size) else {
                    return u64::MAX;
                };
                if !resize.settings.photo_edit.is_empty() {
                    weight = weight
                        .saturating_add(pixels(working_size.0, working_size.1).saturating_mul(16));
                }
                weight = weight.saturating_add(filter_scratch(
                    edited_size,
                    (w, h),
                    resize.settings.resampling,
                ));
                if let Some(timing) = &resize.gif_timing {
                    let palette_check =
                        source_weight(plan.input_bytes as u64, plan.width, plan.height)
                            .saturating_add(gif_planning_scratch(working_size, resize.settings));
                    weight = weight.max(palette_check).saturating_add(
                        pixels(w, h)
                            .saturating_mul(timing.delays_cs.len() as u64)
                            .saturating_mul(2),
                    );
                }
            }
            weight
        })
        .max()
        .unwrap_or(0)
}

/// Upper bound: smaller inputs can overlap while a heavier input waits for RAM.
pub(crate) fn estimated_parallel_inputs(weights: &[u64], limits: &PerformanceLimits) -> usize {
    let mut smallest_first = weights.to_vec();
    smallest_first.sort_unstable();
    let mut remaining = limits.ram_budget_bytes;
    let mut count = 0;
    for bytes in smallest_first.into_iter().take(limits.max_threads) {
        if bytes > remaining {
            break;
        }
        remaining -= bytes;
        count += 1;
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_respects_mixed_weights_and_single_image_refusal() {
        let limits = PerformanceLimits {
            logical_cpus: 16,
            max_threads: 2,
            total_memory_bytes: 4096,
            available_memory_bytes: 256,
            ram_budget_bytes: 128,
        };
        assert_eq!(estimated_parallel_inputs(&[129], &limits), 0);
        assert!(limits.check_input(129).is_err());
        assert_eq!(estimated_parallel_inputs(&[127, 2, 60, 65], &limits), 2);
        assert_eq!(estimated_parallel_inputs(&[40, 100, 40], &limits), 2);
        assert_eq!(estimated_parallel_inputs(&[80, 80, 80], &limits), 1);
        assert_eq!(estimated_parallel_inputs(&[], &limits), 0);
    }

    #[test]
    fn adaptive_png_reserves_extra_memory_only_up_to_its_search_limit() {
        let mut plan: Plan = serde_json::from_value(serde_json::json!({
            "schema_version": 1, "operation": "optimize_png_lossless",
            "source": "quelle.png", "destination": "export.png", "preset": "fast",
            "source_sha256": "", "input_bytes": 1000, "width": 2048, "height": 2048,
            "bit_depth": 8, "color_type": "Rgba", "destination_exists": false,
        }))
        .unwrap();
        for (height, expected_extra) in [(2048, 32 * MIB), (2049, 0)] {
            plan.height = height;
            plan.preset = Preset::Fast;
            let fast = estimate_input_bytes(std::slice::from_ref(&plan));
            plan.preset = Preset::Adaptive;
            assert_eq!(
                estimate_input_bytes(std::slice::from_ref(&plan)),
                fast + expected_extra
            );
        }
    }

    #[test]
    fn large_native_png_reserves_the_same_budget_from_header_and_saved_plan() -> Result<()> {
        let mut header = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        header.extend(13000u32.to_be_bytes());
        header.extend(6500u32.to_be_bytes());
        header.extend([8, 2, 0, 0, 0]);
        let mut plan: Plan = serde_json::from_value(serde_json::json!({
            "schema_version": 1, "operation": "optimize_png_lossless",
            "source": "quelle.png", "destination": "export.png", "preset": "fast",
            "source_sha256": "", "input_bytes": header.len(), "width": 13000, "height": 6500,
            "bit_depth": 8, "color_type": "Rgb", "destination_exists": false,
        }))?;
        let estimated = estimate_execution_bytes(&header, std::slice::from_ref(&plan))?;
        assert_eq!(Some(estimated), large_png_header_weight(&header));
        assert!(estimated > 128 * MIB);
        assert!(large_png_weight(50_000, 4000, 4000, 8).is_none());
        assert_eq!(
            large_png_weight(u64::MAX, u32::MAX, u32::MAX, 16),
            Some(u64::MAX)
        );
        plan.bit_depth = 16;
        assert!(estimate_execution_bytes(&header, &[plan]).is_err());
        Ok(())
    }

    #[test]
    fn saturated_weights_and_invalid_options_do_not_wrap() {
        assert_eq!(source_weight(u64::MAX, u32::MAX, u32::MAX), u64::MAX);
        assert!(
            PerformanceOptions {
                threads: Some(0),
                ram_mib: None
            }
            .validate()
            .is_err()
        );
        assert!(
            PerformanceOptions {
                threads: None,
                ram_mib: Some(u64::MAX)
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn scoped_options_survive_nested_calls_and_panic() {
        let outer = PerformanceOptions {
            threads: Some(2),
            ram_mib: Some(200),
        };
        with_performance(outer, || {
            let _ = std::panic::catch_unwind(|| {
                with_performance(PerformanceOptions::default(), || panic!("test"))
            });
            assert_eq!(REQUESTED.get(), outer);
        });
        assert_eq!(REQUESTED.get(), PerformanceOptions::default());
    }
}
