use anyhow::{Context, Result, bail};
use compression_core::{Preset, prepare_with_quality, reopen, run};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "compression-tool capabilities\ncompression-tool plan QUELLE ZIEL [--preset fast|thorough] [--webp-lossy QUALITÄT]\ncompression-tool run QUELLE ZIEL [--preset fast|thorough] [--webp-lossy QUALITÄT]\ncompression-tool run --plan PLAN.json\nFormate: PNG, JPEG und WebP in Originalgröße. Verlustfrei ist Standard. WebP-Qualität: 0 bis 100.";

fn dispatch(args: &[OsString]) -> Result<Value> {
    match args {
        [cmd] if cmd == "capabilities" => Ok(json!({
            "schema_version": 1, "commands": ["capabilities", "plan", "run"],
            "operations": ["optimize_png_lossless", "optimize_jpeg_lossless", "optimize_webp_lossless", "reencode_webp_lossy", "convert_png_to_webp_lossless", "convert_png_to_webp_lossy"], "presets": ["fast", "thorough"],
            "codecs": {"optimize_png_lossless": "oxipng 10.2.1", "optimize_jpeg_lossless": "libjpeg-turbo (turbojpeg 1.5.1)", "optimize_webp_lossless": "libwebp", "reencode_webp_lossy": "libwebp", "convert_png_to_webp_lossless": "libwebp", "convert_png_to_webp_lossy": "libwebp"},
            "webp": {"animated": false, "png_sources": ["Rgb8", "Rgba8"], "metadata": ["ICC", "EXIF", "XMP"], "default_mode": "lossless", "lossless_exact": true, "lossy_quality": {"min": 0, "max": 100}},
            "default_preset": "fast", "on_conflict": "skip", "codec": "oxipng 10.2.1",
            "max_input_bytes": 134217728, "max_decoded_bytes": 134217728
        })),
        [cmd, flag, path] if cmd == "run" && flag == "--plan" => {
            let file = std::fs::File::open(path).context("Plandatei öffnen")?;
            let plan = serde_json::from_reader(file).context("Plandatei lesen")?;
            Ok(serde_json::to_value(run(reopen(plan)?)?)?)
        }
        [cmd, source, dest, options @ ..] if cmd == "plan" || cmd == "run" => {
            let mut preset = None;
            let mut quality = None;
            for pair in options.chunks(2) {
                match pair {
                    [flag, name] if flag == "--preset" && preset.is_none() => {
                        preset = Some(match name.to_str() {
                            Some("fast") => Preset::Fast,
                            Some("thorough") => Preset::Thorough,
                            _ => bail!(USAGE),
                        });
                    }
                    [flag, value] if flag == "--webp-lossy" && quality.is_none() => {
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
        Ok(value) => (value, ExitCode::SUCCESS),
        Err(e) => (
            json!({"schema_version": 1, "status": "error", "message": format!("{e:#}")}),
            ExitCode::FAILURE,
        ),
    };
    let mut out = io::stdout().lock();
    if serde_json::to_writer_pretty(&mut out, &value).is_err() || writeln!(out).is_err() {
        return ExitCode::FAILURE;
    }
    code
}
