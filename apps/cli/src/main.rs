use anyhow::{Context, Result, bail, ensure};
use compression_core::{
    JobPlan, Plan, Preset, Recipe, plan_job, plan_job_cancellable, plan_recipe,
    plan_recipe_files_with_diagnostics, prepare_with_quality, reopen, run, run_job_with_progress,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};

const USAGE: &str = "compression-tool capabilities\ncompression-tool plan QUELLE ZIEL [--preset fast|thorough|smallest_pixel_exact|smallest_pixel_exact_rgba] [--webp-lossy QUALITÄT|--avif-lossy QUALITÄT|--heic-lossy QUALITÄT|--gif-lossy QUALITÄT|--jpeg-quality QUALITÄT]\ncompression-tool run QUELLE ZIEL [--preset fast|thorough|smallest_pixel_exact|smallest_pixel_exact_rgba] [--webp-lossy QUALITÄT|--avif-lossy QUALITÄT|--heic-lossy QUALITÄT|--gif-lossy QUALITÄT|--jpeg-quality QUALITÄT]\ncompression-tool plan --recipe REZEPT.json (--input ORDNER_ODER_ZIP | --file BILD [--file BILD ...]) [--output ZIELORDNER]\ncompression-tool run --recipe REZEPT.json (--input ORDNER_ODER_ZIP | --file BILD [--file BILD ...]) [--output ZIELORDNER] [--progress]\ncompression-tool plan --job AUFTRAG.json\ncompression-tool run --job AUFTRAG.json [--progress]\ncompression-tool run --plan PLAN.json [--progress bei Stapelplänen]\nStapel mit Strg+C abbrechen. --progress meldet Ausgaben als JSON-Zeilen auf stderr.\nAufträge können je Quelle mehrere Größen als PNG, JPEG, WebP, TIFF, AVIF, HEIC, JPEG XL oder GIF ausgeben. Verlustfrei ist Standard. WebP-, AVIF-, HEIC- und GIF-Qualität: 0 bis 100.";

#[derive(Deserialize)]
#[serde(untagged)]
enum SavedPlan {
    Single(Plan),
    Batch(JobPlan),
}

static CANCELLED: AtomicBool = AtomicBool::new(false);

fn handle_interrupt() -> Result<()> {
    ctrlc::set_handler(|| CANCELLED.store(true, Ordering::Relaxed))
        .context("Stapelabbruch einrichten")
}

fn run_batch(plan: JobPlan, progress: bool) -> Result<Value> {
    let mut err = io::stderr().lock();
    let report = run_job_with_progress(plan, &CANCELLED, |event| {
        if progress && serde_json::to_writer(&mut err, &event).is_ok() {
            let _ = writeln!(err);
        }
    })?;
    Ok(serde_json::to_value(report)?)
}

fn progress_option(options: &[OsString]) -> Result<bool> {
    match options {
        [] => Ok(false),
        [flag] if flag == "--progress" => Ok(true),
        _ => bail!(USAGE),
    }
}

fn dispatch(args: &[OsString]) -> Result<Value> {
    match args {
        [cmd] if cmd == "capabilities" => Ok(json!({
            "schema_version": 1, "commands": ["capabilities", "plan", "run"],
            "operations": ["edit_copyright", "optimize_png_lossless", "optimize_jpeg_lossless", "optimize_webp_lossless", "reencode_webp_lossy", "convert_png_to_webp_lossless", "convert_png_to_webp_lossy", "resize_to_png_lossless", "resize_to_tiff_lossless", "resize_to_avif_lossless", "resize_to_avif_lossy", "resize_to_heic_lossless", "resize_to_heic_lossy", "resize_to_gif_lossless", "resize_to_gif_lossy", "resize_to_jxl_lossless", "archive_jpeg_to_jxl", "restore_jpeg_from_jxl", "resize_to_jpeg_lossy", "resize_to_webp_lossless", "resize_to_webp_lossy"], "presets": ["fast", "thorough", "smallest_pixel_exact", "smallest_pixel_exact_rgba"],
            "png": {"lossless_search_presets": ["smallest_pixel_exact", "smallest_pixel_exact_rgba"], "exact_palette_max_rgba_values": 256, "require_rgba_preset": "smallest_pixel_exact_rgba"},
            "codecs": {"optimize_png_lossless": "oxipng 10.2.1", "optimize_jpeg_lossless": "libjpeg-turbo (turbojpeg 1.5.1)", "optimize_webp_lossless": "libwebp", "reencode_webp_lossy": "libwebp", "convert_png_to_webp_lossless": "libwebp", "convert_png_to_webp_lossy": "libwebp", "resize_to_png_lossless": "oxipng 10.2.1", "resize_to_avif_lossless": "libavif/libaom", "resize_to_avif_lossy": "libavif/libaom", "resize_to_heic_lossless": "heifer-hevc-enc", "resize_to_heic_lossy": "heifer-hevc-enc", "resize_to_gif_lossless": "gif/weezl", "resize_to_gif_lossy": "gif/weezl", "resize_to_jxl_lossless": "libjxl", "archive_jpeg_to_jxl": "libjxl", "restore_jpeg_from_jxl": "libjxl", "resize_to_tiff_lossless": "tiff 0.11.3 (Deflate)", "resize_to_jpeg_lossy": "libjpeg-turbo (turbojpeg 1.5.1)", "resize_to_webp_lossless": "libwebp", "resize_to_webp_lossy": "libwebp"},
            "copyright": {"formats": ["jpeg", "png", "webp"], "modes": ["fill_missing", "replace"], "default_mode": "fill_missing"},
            "webp": {"animated": false, "png_sources": ["Rgb8", "Rgba8"], "metadata": ["ICC", "EXIF", "XMP"], "default_mode": "lossless", "lossless_exact": true, "lossy_quality": {"min": 0, "max": 100}},
            "resize": {
                "command_option": "--job", "source_formats": ["png", "jpeg", "webp", "tiff", "heic", "gif"],
                "jxl": {"bit_depths": [8,16], "lossless": true, "alpha_lossless": true, "icc": true, "exif": true, "xmp": true, "reversible_jpeg": true},
                "gif": {"animated": true, "animation_output_formats": ["gif"], "max_palette_entries": 256, "alpha": "binary", "delay_unit": "centiseconds", "repeat": "absent_infinite_or_finite", "icc": "rgb", "xmp": true, "lossy_quality": {"min": 0, "max": 100}},
                "heic": {"input_only": false, "lossless_default": true, "lossy_quality": {"min": 0, "max": 100}, "alpha_lossless": true, "bit_depths": [8], "single_primary_image": true, "sdr": true, "container_orientation": true, "icc": true, "exif": true, "xmp": true},
                "output_formats": ["png", "jpeg", "webp", "tiff", "avif", "heic", "jxl", "gif"], "size_modes": ["percent", "width", "height", "box", "short_edge", "long_edge"],
                "png_16bit": {"source_color_types": ["Grayscale", "GrayscaleAlpha", "Rgb", "Rgba"], "output_formats": ["png", "tiff", "jxl"], "output_bit_depth": 16},
                "avif": {"output_only": true, "animated": false, "bit_depths": [8], "lossless_default": true, "lossy_quality": {"min": 0, "max": 100}, "alpha_lossless": true, "max_axis": 32768},
                "tiff": {"pages": 1, "bit_depths": [8, 16], "color": ["gray", "gray_alpha", "rgb", "rgba"], "alpha": "unassociated", "write_compression": "deflate", "orientation": true, "icc": true, "xmp": true, "exif_copy": false},
                "jpeg_quality": {"min": 1, "max": 100}, "max_jpeg_axis": 65500,
                "box_fits": ["contain", "pad", "crop", "stretch"], "default_fit": "contain",
                "allow_upscale": false, "resampling": ["smooth", "nearest"], "default_resampling": "smooth",
                "working_color_space": "linear_srgb", "resizer": "fast_image_resize 6.2.0",
                "exif": {"orientations": [1, 2, 3, 4, 5, 6, 7, 8], "orientation_action": "apply_before_resize", "output_exif": "omit_by_default"},
                "metadata": {"per_output": true, "default": {"exif": false, "xmp": false}, "xmp_conflict": {"default": "error", "values": ["error", "prefer_native", "prefer_tag_700"]}, "xmp_conflict_details": true, "source_orientation_priority": ["exif", "xmp"], "retained_orientation": 1, "jpeg_extended_xmp": true, "reads_exif_xmp_tag_700": true, "merges_native_and_exif_xmp": true, "max_xmp_bytes": 8388608},
                "icc": {"engine": "Little CMS 2", "color_spaces": ["RGB", "GRAY"], "versions": [2, 4], "working_color_spaces": ["linear_profile_channels", "cie_xyz_d50"], "intent": "relative_colorimetric", "gray_webp_output": "srgb"},
                "max_axis": 65535, "max_rgba_bytes": 134217728, "max_convolution_intermediate_bytes": 268435456
            },
            "default_preset": "fast", "on_conflict": "skip", "codec": "oxipng 10.2.1",
            "recipe": {"schema_version": 1, "input": ["folder","zip","files"], "recursive": true, "preserve_folders_default": true, "use_input_folder_default": false, "skip_if_larger_default": false, "name_tokens": ["name","folder","format","width","height","original_width","original_height","index","date","time","batch_title","title","capture_date","capture_time","created_date","accessed_date","size_bytes","size_kb","size_auto"], "export_clock": "UTC", "file_date_clock": "UTC", "size_unit_base": 1000, "missing_title": ["original_name","text","index"], "missing_title_default": "original_name"},
            "batch": {"progress_option": "--progress", "progress_stream": "stderr", "cancel": "ctrl_c", "cancelled_exit_code": 130, "reports_blocked_outputs": true,
                "original_actions": ["keep", "replace", "trash", "delete"], "default_original_action": "keep"},
            "max_input_bytes": 134217728, "max_decoded_bytes": 134217728
        })),
        [cmd, flag, path, source_flag, first, rest @ ..]
            if (cmd == "plan" || cmd == "run")
                && flag == "--recipe"
                && (source_flag == "--input" || source_flag == "--file") =>
        {
            let mut args = rest;
            let mut files = Vec::new();
            if source_flag == "--file" {
                files.push(PathBuf::from(first));
                while let [flag, file, rest @ ..] = args {
                    if flag != "--file" {
                        break;
                    }
                    files.push(PathBuf::from(file));
                    args = rest;
                }
            }
            let (output, options) = match args {
                [flag, dir, rest @ ..] if flag == "--output" => (Some(Path::new(dir)), rest),
                _ => (None, args),
            };
            let progress = progress_option(options)?;
            ensure!(cmd == "run" || !progress, "--progress erfordert run");
            let recipe: Recipe =
                serde_json::from_reader(std::fs::File::open(path).context("Rezept öffnen")?)
                    .context("Rezept lesen")?;
            handle_interrupt()?;
            let plan = if files.is_empty() {
                let input = Path::new(first);
                let output = recipe.output_directory(input, output)?;
                plan_recipe(recipe, input, &output, &CANCELLED)?
            } else {
                let output = recipe.files_output_directory(&files, output)?;
                plan_recipe_files_with_diagnostics(recipe, &files, &output, &CANCELLED, |_| {})?
            };
            match plan {
                Some(plan) if cmd == "plan" => Ok(serde_json::to_value(plan)?),
                Some(plan) => run_batch(plan, progress),
                None => Ok(
                    json!({"schema_version":1,"status":"cancelled","phase":"planning","outputs":[]}),
                ),
            }
        }
        [cmd, flag, path, options @ ..] if cmd == "run" && flag == "--plan" => {
            let progress = progress_option(options)?;
            let file = std::fs::File::open(path).context("Plandatei öffnen")?;
            match serde_json::from_reader(file).context("Plandatei lesen")? {
                SavedPlan::Single(plan) => {
                    ensure!(!progress, "--progress erfordert einen Stapelplan");
                    Ok(serde_json::to_value(run(reopen(plan)?)?)?)
                }
                SavedPlan::Batch(plan) => {
                    handle_interrupt()?;
                    run_batch(plan, progress)
                }
            }
        }
        [cmd, flag, path, options @ ..] if (cmd == "plan" || cmd == "run") && flag == "--job" => {
            let progress = progress_option(options)?;
            ensure!(cmd == "run" || !progress, "--progress erfordert run");
            let path = std::path::absolute(path)?;
            let file = std::fs::File::open(&path).context("Auftragsdatei öffnen")?;
            let job = serde_json::from_reader(file).context("Auftragsdatei lesen")?;
            let base = path.parent().context("Auftragsordner fehlt")?;
            if cmd == "plan" {
                return Ok(serde_json::to_value(plan_job(job, base)?)?);
            }
            handle_interrupt()?;
            match plan_job_cancellable(job, base, &CANCELLED)? {
                Some(plan) => run_batch(plan, progress),
                None => Ok(
                    json!({"schema_version": 1, "status": "cancelled", "phase": "planning", "outputs": []}),
                ),
            }
        }
        [cmd, source, dest, options @ ..] if cmd == "plan" || cmd == "run" => {
            let mut preset = None;
            let mut quality = None;
            let extension = Path::new(dest)
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let jpeg_target = matches!(extension.as_str(), "jpg" | "jpeg" | "jpe");
            for pair in options.chunks(2) {
                match pair {
                    [flag, name] if flag == "--preset" && preset.is_none() => {
                        preset = Some(match name.to_str() {
                            Some("fast") => Preset::Fast,
                            Some("thorough") => Preset::Thorough,
                            Some("smallest_pixel_exact") => Preset::SmallestPixelExact,
                            Some("smallest_pixel_exact_rgba") => Preset::SmallestPixelExactRgba,
                            _ => bail!(USAGE),
                        });
                    }
                    [flag, value] if flag == "--jpeg-quality" && quality.is_none() => {
                        ensure!(jpeg_target, "--jpeg-quality erfordert ein JPEG-Ziel");
                        quality =
                            Some(value.to_str().and_then(|s| s.parse::<u8>().ok()).context(
                                "JPEG-Qualität muss eine ganze Zahl von 1 bis 100 sein",
                            )?);
                    }
                    [flag, value] if flag == "--avif-lossy" && quality.is_none() => {
                        ensure!(extension == "avif", "--avif-lossy erfordert ein AVIF-Ziel");
                        quality =
                            Some(value.to_str().and_then(|s| s.parse::<u8>().ok()).context(
                                "AVIF-Qualität muss eine ganze Zahl von 0 bis 100 sein",
                            )?);
                    }
                    [flag, value] if flag == "--heic-lossy" && quality.is_none() => {
                        ensure!(
                            matches!(extension.as_str(), "heic" | "heif"),
                            "--heic-lossy erfordert ein HEIC-Ziel"
                        );
                        quality =
                            Some(value.to_str().and_then(|s| s.parse::<u8>().ok()).context(
                                "HEIC-Qualität muss eine ganze Zahl von 0 bis 100 sein",
                            )?);
                    }
                    [flag, value] if flag == "--gif-lossy" && quality.is_none() => {
                        ensure!(extension == "gif", "--gif-lossy erfordert ein GIF-Ziel");
                        quality = Some(
                            value
                                .to_str()
                                .and_then(|s| s.parse::<u8>().ok())
                                .context("GIF-Qualität muss eine ganze Zahl von 0 bis 100 sein")?,
                        );
                    }
                    [flag, value] if flag == "--webp-lossy" && quality.is_none() => {
                        ensure!(
                            extension != "gif",
                            "Für GIF die Option --gif-lossy verwenden"
                        );
                        ensure!(
                            !matches!(extension.as_str(), "heic" | "heif"),
                            "Für HEIC die Option --heic-lossy verwenden"
                        );
                        ensure!(
                            extension != "avif",
                            "Für AVIF die Option --avif-lossy verwenden"
                        );
                        ensure!(!jpeg_target, "Für JPEG die Option --jpeg-quality verwenden");
                        quality =
                            Some(value.to_str().and_then(|s| s.parse::<u8>().ok()).context(
                                "WebP-Qualität muss eine ganze Zahl von 0 bis 100 sein",
                            )?);
                    }
                    _ => bail!(USAGE),
                }
            }
            let job = prepare_with_quality(
                Path::new(source),
                Path::new(dest),
                preset.unwrap_or(Preset::Fast),
                quality,
            )?;
            if cmd == "plan" {
                Ok(serde_json::to_value(job.plan())?)
            } else {
                Ok(serde_json::to_value(run(job)?)?)
            }
        }
        _ => bail!(USAGE),
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() == 1 && (args[0] == "--help" || args[0] == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let (value, code) = match dispatch(&args) {
        Ok(value) => {
            let code = match value["status"].as_str() {
                Some("cancelled") => ExitCode::from(130),
                Some("partial" | "error") => ExitCode::FAILURE,
                _ => ExitCode::SUCCESS,
            };
            (value, code)
        }
        Err(e) => {
            let mut error =
                json!({"schema_version": 1, "status": "error", "message": format!("{e:#}")});
            if let Some(failures) = e.downcast_ref::<compression_core::PlanningFailures>() {
                error["message"] = json!(failures.blocked_outputs[0].message);
                error["blocked_outputs"] = json!(failures.blocked_outputs);
            }
            if let Some(conflict) = e.downcast_ref::<compression_core::XmpConflictError>() {
                error["destination"] = json!(conflict.destination);
                error["xmp_conflicts"] = json!(conflict.conflicts);
                if let Some(pair) = conflict.orientation {
                    error["xmp_orientation_conflict"] = json!(pair);
                }
            }
            (error, ExitCode::FAILURE)
        }
    };
    let mut out = io::stdout().lock();
    if serde_json::to_writer_pretty(&mut out, &value).is_err() || writeln!(out).is_err() {
        return ExitCode::FAILURE;
    }
    code
}
