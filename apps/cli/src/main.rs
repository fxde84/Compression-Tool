use anyhow::{Context, Result, bail};
use compression_core::{Preset, prepare, reopen, run};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "compression-tool capabilities\ncompression-tool plan QUELLE ZIEL [--preset fast|thorough]\ncompression-tool run QUELLE ZIEL [--preset fast|thorough]\ncompression-tool run --plan PLAN.json\nFormate: PNG und JPEG in Originalgröße";

fn dispatch(args: &[OsString]) -> Result<Value> {
    match args {
        [cmd] if cmd == "capabilities" => Ok(json!({
            "schema_version": 1, "commands": ["capabilities", "plan", "run"],
            "operations": ["optimize_png_lossless", "optimize_jpeg_lossless"], "presets": ["fast", "thorough"],
            "codecs": {"optimize_png_lossless": "oxipng 10.2.1", "optimize_jpeg_lossless": "libjpeg-turbo (turbojpeg 1.5.1)"},
            "default_preset": "fast", "on_conflict": "skip", "codec": "oxipng 10.2.1",
            "max_input_bytes": 134217728, "max_decoded_bytes": 134217728
        })),
        [cmd, flag, path] if cmd == "run" && flag == "--plan" => {
            let file = std::fs::File::open(path).context("Plandatei öffnen")?;
            let plan = serde_json::from_reader(file).context("Plandatei lesen")?;
            Ok(serde_json::to_value(run(reopen(plan)?)?)?)
        }
        [cmd, source, dest, options @ ..] if cmd == "plan" || cmd == "run" => {
            let preset = match options {
                [] => Preset::Fast,
                [flag, name] if flag == "--preset" && name == "fast" => Preset::Fast,
                [flag, name] if flag == "--preset" && name == "thorough" => Preset::Thorough,
                _ => bail!(USAGE),
            };
            let job = prepare(Path::new(source), Path::new(dest), preset)?;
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
