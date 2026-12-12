mod recipe_command;

use anyhow::{Context, Result, bail, ensure};
use compression_core::{
    JobPlan, JobReport, PerformanceOptions, Plan, Preset, plan_job, plan_job_cancellable,
    prepare_with_quality, reopen, run_cancellable, run_job_with_output_digests, with_performance,
};
use compression_core::{audio, video};
use serde::Deserialize;
use serde_json::{Value, json};
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};

const USAGE: &str = "compression-tool capabilities\ncompression-tool plan QUELLE ZIEL [--preset fast|fast_rgba|adaptive|thorough|webp_max_lossless|smallest_pixel_exact|smallest_pixel_exact_rgba] [--webp-lossy QUALITÄT|--avif-lossy QUALITÄT|--heic-lossy QUALITÄT|--gif-lossy QUALITÄT|--jpeg-quality QUALITÄT]\ncompression-tool run QUELLE ZIEL [--preset fast|fast_rgba|adaptive|thorough|webp_max_lossless|smallest_pixel_exact|smallest_pixel_exact_rgba] [--webp-lossy QUALITÄT|--avif-lossy QUALITÄT|--heic-lossy QUALITÄT|--gif-lossy QUALITÄT|--jpeg-quality QUALITÄT]\ncompression-tool plan --recipe REZEPT.json (--input ORDNER_ODER_ZIP [--include-source SCHLÜSSEL]... | --file BILD [--file BILD ...]) [--output ZIELORDNER]\ncompression-tool run --recipe REZEPT.json (--input ORDNER_ODER_ZIP [--include-source SCHLÜSSEL]... | --file BILD [--file BILD ...]) [--output ZIELORDNER] [--progress]\ncompression-tool plan --job AUFTRAG.json\ncompression-tool run --job AUFTRAG.json [--progress]\ncompression-tool run --plan PLAN.json [--progress bei Stapelplänen]\nStapel mit --recipe, --job oder --plan erlauben [--threads N] [--ram-mib M]. Ohne Angaben gelten automatische Obergrenzen.\nStapel mit Strg+C abbrechen. --progress meldet Ausgaben als JSON-Zeilen auf stderr.\nPSD-Gesamtbilder (RGB8) lassen sich als WebP ausgeben.\nAufträge können je Quelle mehrere Größen als PNG, JPEG, WebP, TIFF, AVIF, HEIC, JPEG XL oder GIF ausgeben. Verlustfrei ist Standard. WebP-, AVIF-, HEIC- und GIF-Qualität: 0 bis 100.";

#[derive(Deserialize)]
#[serde(untagged)]
enum SavedPlan {
    Single(Plan),
    Batch(JobPlan),
    Video(video::VideoPlan),
    Audio(audio::AudioPlan),
    VideoBatch(video::batch::Plan),
}

static CANCELLED: AtomicBool = AtomicBool::new(false);

fn run_single(job: compression_core::Prepared) -> Result<Value> {
    if job.plan().preset == Preset::WebpMaxLossless {
        handle_interrupt()?;
    }
    match run_cancellable(job, &CANCELLED)? {
        Some(report) => Ok(serde_json::to_value(report)?),
        None => Ok(json!({"schema_version": 1, "status": "cancelled"})),
    }
}

fn handle_interrupt() -> Result<()> {
    ctrlc::set_handler(|| CANCELLED.store(true, Ordering::Relaxed))
        .context("Stapelabbruch einrichten")
}

fn run_batch(plan: JobPlan, progress: bool) -> Result<Value> {
    Ok(serde_json::to_value(run_batch_report(
        plan, progress, false,
    )?)?)
}

fn run_batch_report(plan: JobPlan, progress: bool, digests: bool) -> Result<JobReport> {
    let mut err = io::stderr().lock();
    run_job_with_output_digests(
        plan,
        &CANCELLED,
        digests,
        |event| {
            if progress && serde_json::to_writer(&mut err, &event).is_ok() {
                let _ = writeln!(err);
            }
        },
        |_| {},
    )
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
        [cmd, action, flag, _, source, _, ..]
            if cmd == "delivery"
                && (action == "check" || action == "repair")
                && flag == "--recipe"
                && (source == "--input" || source == "--file") =>
        {
            6
        }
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
            if [
                "--output",
                "--include-source",
                "--file",
                "--manifest",
                "--approved-plan",
            ]
            .iter()
            .any(|name| flag == *name)
            {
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
        [cmd, args @ ..] if cmd == "delivery" => recipe_command::delivery(args),
        [cmd, rest @ ..] if cmd == "audio" => match audio_command(rest) {
            Err(_) if CANCELLED.load(Ordering::Relaxed) => {
                Ok(json!({"schema_version":1,"status":"cancelled"}))
            }
            result => result,
        },
        [cmd, flag, path, source_flag, first, rest @ ..]
            if (cmd == "plan" || cmd == "run") && flag == "--recipe" =>
        {
            let action = if cmd == "plan" {
                recipe_command::Action::Plan
            } else {
                recipe_command::Action::Run
            };
            recipe_command::execute(action, Path::new(path), source_flag, first, rest)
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
                SavedPlan::VideoBatch(plan) => {
                    ensure!(
                        !explicit_limits,
                        "--threads und --ram-mib erfordern einen Bildstapel"
                    );
                    handle_interrupt()?;
                    run_video_batch(&plan, progress)
                }
                SavedPlan::Single(plan) => {
                    ensure!(!progress, "--progress erfordert einen Stapelplan");
                    ensure!(
                        !explicit_limits,
                        "--threads und --ram-mib erfordern einen Stapelplan"
                    );
                    run_single(reopen(plan)?)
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
                            Some("adaptive") => Preset::Adaptive,
                            Some("thorough") => Preset::Thorough,
                            Some("webp_max_lossless") => Preset::WebpMaxLossless,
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
                run_single(job)
            }
        }
        _ => bail!(USAGE),
    }
}

const VIDEO_USAGE: &str = "compression-tool video inspect QUELLE\ncompression-tool video plan|run QUELLE (ZIEL.mp4|ZIEL.webm) [--audio-stream INDEX] [--max-bytes N]\ncompression-tool video plan|run --batch AUFTRAG.json [--progress bei run]\ncompression-tool run --plan VIDEOPLAN.json [--progress bei Stapelplänen]";

fn run_video_batch(plan: &video::batch::Plan, progress: bool) -> Result<Value> {
    let report = video::batch::run(plan, &CANCELLED, |index, row| {
        if progress {
            let item = &plan.items[index];
            let status = row.map_or("started", |row| row.status.as_str());
            let event = json!({"schema_version":1, "index":index + 1, "total":plan.items.len(), "source":item.source,
                "destination":item.destination, "status":status});
            let mut err = io::stderr().lock();
            if serde_json::to_writer(&mut err, &event).is_ok() {
                let _ = writeln!(err);
            }
        }
    })?;
    Ok(serde_json::to_value(report)?)
}

fn video_batch(action: &OsString, path: &Path, options: &[OsString]) -> Result<Value> {
    let progress = progress_option(options)?;
    ensure!(action == "run" || !progress, "--progress erfordert run");
    let path = std::path::absolute(path)?;
    let base = path.parent().context("Auftragsordner fehlt")?;
    let file = std::fs::File::open(&path).context("Videostapeldatei öffnen")?;
    let mut request: video::batch::Request =
        serde_json::from_reader(file).context("Videostapeldatei lesen")?;
    ensure!(
        !request.output_root.as_os_str().is_empty(),
        "Bitte einen Zielordner wählen"
    );
    for item in &mut request.items {
        item.source = base.join(&item.source);
    }
    request.output_root = base.join(&request.output_root);
    handle_interrupt()?;
    let planned = video::batch::plan(&request, &CANCELLED);
    if CANCELLED.load(Ordering::Relaxed) {
        return Ok(
            json!({"schema_version":1,"kind":"video_batch","status":"cancelled",
            "phase":"planning","items":[]}),
        );
    }
    let plan = planned?;
    if action == "plan" {
        Ok(serde_json::to_value(plan)?)
    } else {
        run_video_batch(&plan, progress)
    }
}

fn video_command(args: &[OsString]) -> Result<Value> {
    match args {
        [action, source] if action == "inspect" => {
            Ok(serde_json::to_value(video::inspect(Path::new(source))?)?)
        }
        [action, flag, path, options @ ..]
            if (action == "plan" || action == "run") && flag == "--batch" =>
        {
            video_batch(action, Path::new(path), options)
        }
        [action, source, destination, options @ ..] if action == "plan" || action == "run" => {
            let mut audio_stream = None;
            let mut max_bytes = None;
            for option in options.chunks(2) {
                match option {
                    [flag, index] if flag == "--audio-stream" && audio_stream.is_none() => {
                        audio_stream = Some(
                            index
                                .to_str()
                                .and_then(|value| value.parse::<u32>().ok())
                                .context(
                                    "--audio-stream erwartet einen nichtnegativen Streamindex",
                                )?,
                        );
                    }
                    [flag, bytes] if flag == "--max-bytes" && max_bytes.is_none() => {
                        max_bytes = Some(
                            bytes
                                .to_str()
                                .and_then(|value| value.parse::<u64>().ok())
                                .filter(|value| *value > 0)
                                .context("--max-bytes erwartet eine positive ganze Zahl in Byte")?,
                        );
                    }
                    _ => bail!(VIDEO_USAGE),
                }
            }
            let plan = video::plan_with_limit(
                Path::new(source),
                Path::new(destination),
                audio_stream,
                max_bytes,
            )?;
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
    if args.len() == 1 && (args[0] == "--version" || args[0] == "-V") {
        println!("compression-tool {}", compression_core::VERSION);
        return ExitCode::SUCCESS;
    }
    if args.len() == 1 && (args[0] == "--help" || args[0] == "-h") {
        println!(
            "compression-tool --version\n{USAGE}\n{VIDEO_USAGE}\n{AUDIO_USAGE}\n{}",
            recipe_command::DELIVERY_USAGE
        );
        return ExitCode::SUCCESS;
    }
    let (value, code) = match dispatch(&args) {
        Ok(value) => {
            let code = match value["status"].as_str() {
                Some("cancelled") => ExitCode::from(130),
                Some("partial" | "failed" | "error" | "byte_limit_unmet") => ExitCode::FAILURE,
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
