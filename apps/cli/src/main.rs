use anyhow::{Context, Result, bail, ensure};
use compression_core::{
    JobPlan, PerformanceOptions, Plan, Preset, Recipe, plan_job, plan_job_cancellable,
    plan_recipe_files_with_diagnostics, plan_recipe_selection_with_diagnostics,
    prepare_with_quality, reopen, run, run_job_with_progress, with_performance,
};
use compression_core::{audio, video};
use serde::Deserialize;
use serde_json::{Value, json};
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};

const USAGE: &str = "compression-tool capabilities\ncompression-tool plan QUELLE ZIEL [--preset fast|fast_rgba|thorough|smallest_pixel_exact|smallest_pixel_exact_rgba] [--webp-lossy QUALITÄT|--avif-lossy QUALITÄT|--heic-lossy QUALITÄT|--gif-lossy QUALITÄT|--jpeg-quality QUALITÄT]\ncompression-tool run QUELLE ZIEL [--preset fast|fast_rgba|thorough|smallest_pixel_exact|smallest_pixel_exact_rgba] [--webp-lossy QUALITÄT|--avif-lossy QUALITÄT|--heic-lossy QUALITÄT|--gif-lossy QUALITÄT|--jpeg-quality QUALITÄT]\ncompression-tool plan --recipe REZEPT.json (--input ORDNER_ODER_ZIP [--include-source SCHLÜSSEL]... | --file BILD [--file BILD ...]) [--output ZIELORDNER]\ncompression-tool run --recipe REZEPT.json (--input ORDNER_ODER_ZIP [--include-source SCHLÜSSEL]... | --file BILD [--file BILD ...]) [--output ZIELORDNER] [--progress]\ncompression-tool plan --job AUFTRAG.json\ncompression-tool run --job AUFTRAG.json [--progress]\ncompression-tool run --plan PLAN.json [--progress bei Stapelplänen]\nStapel mit --recipe, --job oder --plan erlauben [--threads N] [--ram-mib M]. Ohne Angaben gelten automatische Obergrenzen.\nStapel mit Strg+C abbrechen. --progress meldet Ausgaben als JSON-Zeilen auf stderr.\nPSD-Gesamtbilder (RGB8) lassen sich als WebP ausgeben.\nAufträge können je Quelle mehrere Größen als PNG, JPEG, WebP, TIFF, AVIF, HEIC, JPEG XL oder GIF ausgeben. Verlustfrei ist Standard. WebP-, AVIF-, HEIC- und GIF-Qualität: 0 bis 100.";

#[derive(Deserialize)]
#[serde(untagged)]
enum SavedPlan {
    Single(Plan),
    Batch(JobPlan),
    Video(video::VideoPlan),
    Audio(audio::AudioPlan),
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
    let tail = match args {
        [cmd, kind, _, source, _, ..]
            if (cmd == "plan" || cmd == "run")
                && kind == "--recipe"
                && (source == "--input" || source == "--file") =>
        {
            5
        }
        [cmd, kind, _, ..] if (cmd == "plan" || cmd == "run") && kind == "--job" => 3,
        [cmd, kind, _, ..] if cmd == "run" && kind == "--plan" => 3,
        _ => return dispatch_command(args, false),
    };
    let mut command = args[..tail].to_vec();
    let mut limits = PerformanceOptions::default();
    let mut options = args[tail..].iter();
    while let Some(flag) = options.next() {
        if flag == "--threads" || flag == "--ram-mib" {
            let value = options
                .next()
                .and_then(|value| value.to_str())
                .and_then(|value| value.parse::<u64>().ok())
                .filter(|value| *value > 0)
                .with_context(|| {
                    format!(
                        "{} erwartet eine positive ganze Zahl",
                        flag.to_string_lossy()
                    )
                })?;
            if flag == "--threads" {
                ensure!(limits.threads.is_none(), "--threads mehrfach angegeben");
                limits.threads = Some(usize::try_from(value)?);
            } else {
                ensure!(limits.ram_mib.is_none(), "--ram-mib mehrfach angegeben");
                limits.ram_mib = Some(value);
            }
        } else {
            command.push(flag.clone());
            // These flags consume one argument even when its filename starts with "--".
            if flag == "--output" || flag == "--include-source" || flag == "--file" {
                command.push(options.next().context(USAGE)?.clone());
            }
        }
    }
    let explicit = limits.threads.is_some() || limits.ram_mib.is_some();
    with_performance(limits, || dispatch_command(&command, explicit))
}

fn dispatch_command(args: &[OsString], explicit_limits: bool) -> Result<Value> {
    match args {
        [cmd] if cmd == "capabilities" => Ok(compression_core::capabilities()),
        [cmd, rest @ ..] if cmd == "video" => video_command(rest),
        [cmd, rest @ ..] if cmd == "audio" => match audio_command(rest) {
            Err(_) if CANCELLED.load(Ordering::Relaxed) => {
                Ok(json!({"schema_version":1,"status":"cancelled"}))
            }
            result => result,
        },
        [cmd, flag, path, source_flag, first, rest @ ..]
            if (cmd == "plan" || cmd == "run")
                && flag == "--recipe"
                && (source_flag == "--input" || source_flag == "--file") =>
        {
            let mut args = rest;
            let mut files = Vec::new();
            let mut selected = Vec::new();
            let mut output = None;
            let mut progress = false;
            if source_flag == "--file" {
                files.push(PathBuf::from(first));
            }
            while !args.is_empty() {
                args = match args {
                    [flag, path, tail @ ..] if flag == "--file" && source_flag == "--file" => {
                        files.push(PathBuf::from(path));
                        tail
                    }
                    [flag, key, tail @ ..] if flag == "--include-source" => {
                        ensure!(
                            source_flag == "--input",
                            "--include-source erfordert --input mit einem Ordner oder ZIP"
                        );
                        selected.push(
                            key.to_str()
                                .context("Quellenschlüssel ist kein Unicode-Text")?
                                .to_owned(),
                        );
                        tail
                    }
                    [flag, dir, tail @ ..] if flag == "--output" && output.is_none() => {
                        output = Some(Path::new(dir));
                        tail
                    }
                    [flag, tail @ ..] if flag == "--progress" && !progress => {
                        progress = true;
                        tail
                    }
                    _ => bail!(USAGE),
                };
            }
            ensure!(cmd == "run" || !progress, "--progress erfordert run");
            let recipe: Recipe =
                serde_json::from_reader(std::fs::File::open(path).context("Rezept öffnen")?)
                    .context("Rezept lesen")?;
            handle_interrupt()?;
            let plan = if files.is_empty() {
                let input = Path::new(first);
                let output = recipe.output_directory(input, output)?;
                let keys = (!selected.is_empty()).then_some(selected.as_slice());
                plan_recipe_selection_with_diagnostics(
                    recipe,
                    input,
                    &output,
                    keys,
                    &CANCELLED,
                    |_| {},
                )?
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
            let saved = serde_json::from_reader(file).context("Plandatei lesen")?;
            if matches!(saved, SavedPlan::Video(_) | SavedPlan::Audio(_)) {
                ensure!(
                    !explicit_limits && !progress,
                    "Stapeloptionen erfordern einen Bildstapel"
                );
                handle_interrupt()?;
            }
            match saved {
                SavedPlan::Video(plan) => Ok(serde_json::to_value(video::run(&plan, &CANCELLED)?)?),
                SavedPlan::Audio(plan) => Ok(serde_json::to_value(audio::run(&plan, &CANCELLED)?)?),
                SavedPlan::Single(plan) => {
                    ensure!(!progress, "--progress erfordert einen Stapelplan");
                    ensure!(
                        !explicit_limits,
                        "--threads und --ram-mib erfordern einen Stapelplan"
                    );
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
                            Some("fast_rgba") => Preset::FastRgba,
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

const VIDEO_USAGE: &str = "compression-tool video inspect QUELLE\ncompression-tool video plan|run QUELLE (ZIEL.mp4|ZIEL.webm) [--audio-stream INDEX]\ncompression-tool run --plan VIDEOPLAN.json";

fn video_command(args: &[OsString]) -> Result<Value> {
    match args {
        [action, source] if action == "inspect" => {
            Ok(serde_json::to_value(video::inspect(Path::new(source))?)?)
        }
        [action, source, destination, options @ ..] if action == "plan" || action == "run" => {
            let audio_stream = match options {
                [] => None,
                [flag, index] if flag == "--audio-stream" => Some(
                    index
                        .to_str()
                        .and_then(|value| value.parse::<u32>().ok())
                        .context("--audio-stream erwartet einen nichtnegativen Streamindex")?,
                ),
                _ => bail!(VIDEO_USAGE),
            };
            let plan = video::plan(Path::new(source), Path::new(destination), audio_stream)?;
            if action == "plan" {
                Ok(serde_json::to_value(plan)?)
            } else {
                handle_interrupt()?;
                Ok(serde_json::to_value(video::run(&plan, &CANCELLED)?)?)
            }
        }
        _ => bail!(VIDEO_USAGE),
    }
}

const AUDIO_USAGE: &str = "compression-tool audio inspect QUELLE\ncompression-tool audio plan|run QUELLE (ZIEL.flac|ZIEL.wav|ZIEL.mp3|ZIEL.m4a|ZIEL.opus) [--bitrate-kbps 64|96|128|192|256]\n    Bitrate nur für MP3, M4A und Opus (Standard 128 kbit/s).\ncompression-tool run --plan AUDIOPLAN.json";

fn audio_command(args: &[OsString]) -> Result<Value> {
    match args {
        [action, source] if action == "inspect" => {
            handle_interrupt()?;
            Ok(serde_json::to_value(audio::inspect_cancellable(
                Path::new(source),
                &CANCELLED,
            )?)?)
        }
        [action, source, destination, options @ ..] if action == "plan" || action == "run" => {
            let bitrate = match options {
                [] => None,
                [flag, value] if flag == "--bitrate-kbps" => Some(
                    value
                        .to_str()
                        .and_then(|v| v.parse::<u32>().ok())
                        .context("--bitrate-kbps erwartet eine ganze Zahl in kbit/s")?,
                ),
                _ => bail!(AUDIO_USAGE),
            };
            handle_interrupt()?;
            let plan = audio::plan_cancellable(
                Path::new(source),
                Path::new(destination),
                bitrate,
                &CANCELLED,
            )?;
            if action == "plan" {
                Ok(serde_json::to_value(plan)?)
            } else {
                Ok(serde_json::to_value(audio::run(&plan, &CANCELLED)?)?)
            }
        }
        _ => bail!(AUDIO_USAGE),
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() == 1 && (args[0] == "--help" || args[0] == "-h") {
        println!("{USAGE}\n{VIDEO_USAGE}\n{AUDIO_USAGE}");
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
        Err(e) => (compression_core::error_report(&e), ExitCode::FAILURE),
    };
    let mut out = io::stdout().lock();
    if serde_json::to_writer_pretty(&mut out, &value).is_err() || writeln!(out).is_err() {
        return ExitCode::FAILURE;
    }
    code
}
