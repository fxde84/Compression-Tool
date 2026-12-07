//! Single-file MP4 web exports. Video data stays on disk throughout planning and encoding.
mod probe;
mod process;

use anyhow::{Context, Result, bail, ensure};
use probe::{Container, inspect_file, rate};
use process::{Cancelled, check_cancel, command, execute};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioTrack {
    /// Absolute container stream index used by FFmpeg's `-map 0:INDEX`.
    pub index: u32,
    pub codec: String,
    pub title: Option<String>,
    pub language: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VideoSource {
    pub path: PathBuf,
    pub input_bytes: u64,
    pub duration_seconds: f64,
    pub width: u32,
    pub height: u32,
    pub frame_rate: String,
    pub video_stream_index: u32,
    pub video_codec: String,
    pub sample_aspect_ratio: String,
    pub audio_tracks: Vec<AudioTrack>,
    pub omitted_streams: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VideoPlan {
    pub schema_version: u32,
    pub kind: String,
    pub source: VideoSource,
    pub source_sha256: String,
    pub destination: PathBuf,
    pub destination_exists: bool,
    pub audio_stream_index: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoReport {
    pub schema_version: u32,
    pub status: String,
    pub destination: PathBuf,
    pub input_bytes: u64,
    pub output_bytes: Option<u64>,
    pub saved_bytes: Option<i64>,
    pub saved_percent: Option<f64>,
    pub audio_stream_index: Option<u32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_seconds: Option<f64>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
}

fn encoder(cancel: &AtomicBool) -> Result<&'static str> {
    let mut ffmpeg = command("ffmpeg")?;
    let output = execute(ffmpeg.args(["-hide_banner", "-encoders"]), cancel)?;
    let names = String::from_utf8_lossy(&output);
    let supports = |name| {
        names
            .lines()
            .any(|line| line.split_whitespace().nth(1) == Some(name))
    };
    ensure!(
        supports("aac"),
        "Der installierte FFmpeg-Build enthält keinen AAC-Encoder"
    );
    ["libx264", "libopenh264"]
        .into_iter()
        .find(|name| supports(name))
        .context(
            "Der installierte FFmpeg-Build benötigt libx264 oder libopenh264 für die MP4-Ausgabe",
        )
}

pub fn capabilities() -> Value {
    let cancel = AtomicBool::new(false);
    let available = (|| {
        execute(command("ffprobe")?.arg("-version"), &cancel)?;
        encoder(&cancel)
    })();
    match available {
        Ok(name) => json!({"available":true, "profile":"mp4_h264_aac", "encoder":name}),
        Err(err) => {
            json!({"available":false, "profile":"mp4_h264_aac", "reason":format!("{err:#}")})
        }
    }
}

pub fn inspect(source: &Path) -> Result<VideoSource> {
    inspect_cancellable(source, &AtomicBool::new(false))
}

pub fn inspect_cancellable(source: &Path, cancel: &AtomicBool) -> Result<VideoSource> {
    check_cancel(cancel)?;
    inspect_file(source, cancel)
}

fn fingerprint(source: &Path, cancel: &AtomicBool) -> Result<String> {
    let mut file = File::open(source)?;
    let mut buffer = vec![0u8; 256 * 1024];
    let mut sha = Sha256::new();
    loop {
        check_cancel(cancel)?;
        let length = file.read(&mut buffer)?;
        if length == 0 {
            break;
        }
        sha.update(&buffer[..length]);
    }
    Ok(format!("{:x}", sha.finalize()))
}

fn selected_audio(source: &VideoSource, requested: Option<u32>) -> Result<Option<u32>> {
    let chosen = match (requested, source.audio_tracks.as_slice()) {
        (Some(index), tracks) => tracks
            .iter()
            .find(|track| track.index == index)
            .with_context(|| {
                format!("Die Aufnahme enthält keine Tonspur mit Streamindex {index}")
            })?,
        (None, []) => return Ok(None),
        (None, [only]) => only,
        (None, _) => bail!("Die Aufnahme enthält mehrere Tonspuren. Bitte eine Tonspur wählen."),
    };
    ensure!(
        chosen.codec == "aac",
        "Tonspur #{} verwendet {}. Dieses Profil unterstützt AAC-Eingangston",
        chosen.index,
        chosen.codec
    );
    Ok(Some(chosen.index))
}

fn destination_exists(source: &Path, destination: &Path) -> Result<bool> {
    ensure!(
        destination
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4")),
        "Für den MP4-Export einen Zieldateinamen mit .mp4 wählen"
    );
    match fs::symlink_metadata(destination) {
        Ok(metadata) => {
            ensure!(
                !metadata.is_dir(),
                "Am Ziel liegt ein Ordner: {}",
                destination.display()
            );
            if destination.exists() {
                ensure!(
                    !same_file::is_same_file(source, destination)?,
                    "Die Aufnahme und die Zieldatei müssen verschieden sein"
                );
            }
            Ok(true)
        }
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err.into()),
    }
}

pub fn plan(
    source: &Path,
    destination: &Path,
    audio_stream_index: Option<u32>,
) -> Result<VideoPlan> {
    plan_cancellable(
        source,
        destination,
        audio_stream_index,
        &AtomicBool::new(false),
    )
}

pub fn plan_cancellable(
    source: &Path,
    destination: &Path,
    audio_stream_index: Option<u32>,
    cancel: &AtomicBool,
) -> Result<VideoPlan> {
    let source = inspect_cancellable(source, cancel)?;
    let audio_stream_index = selected_audio(&source, audio_stream_index)?;
    let destination = std::path::absolute(destination)?;
    let destination_exists = destination_exists(&source.path, &destination)?;
    encoder(cancel)?;
    let source_sha256 = fingerprint(&source.path, cancel)?;
    Ok(VideoPlan {
        schema_version: 1,
        kind: "video_mp4".into(),
        source,
        destination,
        source_sha256,
        destination_exists,
        audio_stream_index,
    })
}

fn encode(plan: &VideoPlan, name: &str, path: &Path, cancel: &AtomicBool) -> Result<()> {
    let source = &plan.source;
    let mut cmd = command("ffmpeg")?;
    cmd.args(["-hide_banner", "-nostdin", "-v", "error", "-xerror", "-y"]);
    Container::detect(&source.path)?.input(&mut cmd, &source.path);
    cmd.arg("-map")
        .arg(format!("0:{}", source.video_stream_index));
    if let Some(index) = plan.audio_stream_index {
        cmd.arg("-map").arg(format!("0:{index}"));
        cmd.args(["-c:a", "aac", "-b:a", "128k"]);
    } else {
        cmd.arg("-an");
    }
    cmd.args(["-map_metadata", "-1", "-map_chapters", "-1", "-c:v", name]);
    if name == "libx264" {
        cmd.args(["-crf", "24", "-preset", "medium"]);
    } else {
        let fps = rate(&source.frame_rate).context("Bildrate ungültig")?;
        let bits = f64::from(source.width) * f64::from(source.height) * fps * 0.075;
        cmd.arg("-b:v")
            .arg((bits.clamp(128_000.0, 24_000_000.0) as u64).to_string());
    }
    cmd.args([
        "-pix_fmt",
        "yuv420p",
        "-fps_mode",
        "passthrough",
        "-movflags",
        "+faststart",
        "-f",
        "mp4",
    ])
    .arg(path);
    execute(&mut cmd, cancel)?;
    Ok(())
}

fn verify_output(plan: &VideoPlan, path: &Path, cancel: &AtomicBool) -> Result<VideoSource> {
    let output = inspect_file(path, cancel)?;
    let source = &plan.source;
    ensure!(
        output.width == source.width
            && output.height == source.height
            && output.sample_aspect_ratio == source.sample_aspect_ratio,
        "Ausgabeprüfung: Die Bildmaße oder das Seitenverhältnis weichen ab"
    );
    let fps = rate(&source.frame_rate).context("Bildrate der Quelle ungültig")?;
    let out_fps = rate(&output.frame_rate).context("Bildrate der Ausgabe ungültig")?;
    ensure!(
        (fps - out_fps).abs() <= fps * 0.001,
        "Ausgabeprüfung: Die Bildrate weicht ab"
    );
    ensure!(
        (output.duration_seconds - source.duration_seconds).abs() <= (2.0 / fps).max(0.15),
        "Ausgabeprüfung: Die Dauer weicht ab (Quelle {:.3} s, Ausgabe {:.3} s)",
        source.duration_seconds,
        output.duration_seconds
    );
    let audio_ok = match (plan.audio_stream_index, &output.audio_tracks[..]) {
        (Some(_), [track]) => track.codec == "aac",
        (None, []) => true,
        _ => false,
    };
    ensure!(
        audio_ok && output.omitted_streams.is_empty(),
        "Ausgabeprüfung: Unerwartete Streams in MP4"
    );
    Ok(output)
}

impl VideoPlan {
    fn report(&self, status: &str) -> VideoReport {
        VideoReport {
            schema_version: 1,
            status: status.into(),
            destination: self.destination.clone(),
            input_bytes: self.source.input_bytes,
            output_bytes: None,
            saved_bytes: None,
            saved_percent: None,
            audio_stream_index: self.audio_stream_index,
            width: None,
            height: None,
            duration_seconds: None,
            video_codec: None,
            audio_codec: None,
        }
    }
}

fn run_checked(plan: &VideoPlan, cancel: &AtomicBool) -> Result<VideoReport> {
    ensure!(
        plan.schema_version == 1 && plan.kind == "video_mp4",
        "Unbekannter Videoplan"
    );
    ensure!(
        plan.destination.is_absolute() && plan.source.path.is_absolute(),
        "Videoplan enthält relative Pfade"
    );
    check_cancel(cancel)?;
    let source = inspect_file(&plan.source.path, cancel)?;
    ensure!(
        source == plan.source && fingerprint(&source.path, cancel)? == plan.source_sha256,
        "Die Aufnahme wurde seit der Planung geändert. Bitte neu planen."
    );
    ensure!(
        selected_audio(&source, plan.audio_stream_index)? == plan.audio_stream_index,
        "Die Tonspur im Videoplan ist ungültig"
    );
    if destination_exists(&source.path, &plan.destination)? {
        return Ok(plan.report("skipped_existing"));
    }
    ensure!(
        !plan.destination_exists,
        "Das bei der Planung belegte Ziel ist inzwischen frei. Bitte neu planen."
    );
    let name = encoder(cancel)?;
    let parent = plan.destination.parent().context("Zielordner fehlt")?;
    fs::create_dir_all(parent)?;
    let tmp = tempfile::Builder::new()
        .prefix(".video-")
        .suffix(".mp4")
        .tempfile_in(parent)?
        .into_temp_path();
    encode(plan, name, &tmp, cancel)?;
    let output = verify_output(plan, &tmp, cancel)?;
    ensure!(
        fingerprint(&source.path, cancel)? == plan.source_sha256,
        "Die Aufnahme wurde während des Exports geändert"
    );
    let saving = i64::try_from(i128::from(source.input_bytes) - i128::from(output.input_bytes))?;
    check_cancel(cancel)?;
    match tmp.persist_noclobber(&plan.destination) {
        Ok(()) => (),
        Err(err) if err.error.kind() == ErrorKind::AlreadyExists => {
            return Ok(plan.report("skipped_existing"));
        }
        Err(err) => return Err(err.into()),
    }
    let mut report = plan.report("written");
    report.output_bytes = Some(output.input_bytes);
    report.saved_bytes = Some(saving);
    report.saved_percent = Some(100.0 * saving as f64 / source.input_bytes as f64);
    report.width = Some(output.width);
    report.height = Some(output.height);
    report.duration_seconds = Some(output.duration_seconds);
    report.video_codec = Some(output.video_codec);
    report.audio_codec = output
        .audio_tracks
        .into_iter()
        .next()
        .map(|track| track.codec);
    Ok(report)
}

pub fn run(plan: &VideoPlan, cancel: &AtomicBool) -> Result<VideoReport> {
    match run_checked(plan, cancel) {
        Err(err) if err.is::<Cancelled>() => Ok(plan.report("cancelled")),
        result => result,
    }
}
