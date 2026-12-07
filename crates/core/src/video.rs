//! MP4 and WebM web exports. Video data stays on disk throughout planning and encoding.
pub mod batch;
mod probe;
mod process;

use anyhow::{Context, Result, bail, ensure};
use probe::{Container, inspect_file, inspect_output, rate};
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bytes: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoReport {
    pub schema_version: u32,
    #[serde(default = "mp4_report_kind")]
    pub kind: String,
    pub status: String,
    pub destination: PathBuf,
    pub input_bytes: u64,
    pub output_bytes: Option<u64>,
    pub saved_bytes: Option<i64>,
    pub saved_percent: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smallest_tested_bytes: Option<u64>,
    pub audio_stream_index: Option<u32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_seconds: Option<f64>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
}

fn mp4_report_kind() -> String {
    Profile::Mp4.kind().into()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Profile {
    Mp4,
    Webm,
}

impl Profile {
    fn for_path(path: &Path) -> Result<Self> {
        let ext = path.extension().unwrap_or_default();
        if ext.eq_ignore_ascii_case("mp4") {
            Ok(Self::Mp4)
        } else if ext.eq_ignore_ascii_case("webm") {
            Ok(Self::Webm)
        } else {
            bail!("Für den Videoexport einen Zieldateinamen mit .mp4 oder .webm wählen")
        }
    }

    fn kind(self) -> &'static str {
        match self {
            Self::Mp4 => "video_mp4",
            Self::Webm => "video_webm",
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4_h264_aac",
            Self::Webm => "webm_vp9_opus",
        }
    }

    fn default_audio_bps(self) -> u32 {
        match self {
            Self::Mp4 => 128_000,
            Self::Webm => 96_000,
        }
    }

    fn audio_codec(self) -> &'static str {
        match self {
            Self::Mp4 => "aac",
            Self::Webm => "opus",
        }
    }

    fn encoder(self, names: &str) -> Result<&'static str> {
        let supports = |name| {
            names
                .lines()
                .any(|line| line.split_whitespace().nth(1) == Some(name))
        };
        match self {
            Self::Mp4 => {
                ensure!(
                    supports("aac"),
                    "Der installierte FFmpeg-Build enthält keinen AAC-Encoder"
                );
                ["libx264", "libopenh264"].into_iter().find(|name| supports(name))
                    .context("Der installierte FFmpeg-Build benötigt libx264 oder libopenh264 für die MP4-Ausgabe")
            }
            Self::Webm => {
                ensure!(
                    supports("libvpx-vp9"),
                    "Der installierte FFmpeg-Build benötigt libvpx-vp9 für die WebM-Ausgabe"
                );
                ensure!(
                    supports("libopus"),
                    "Der installierte FFmpeg-Build benötigt libopus für die WebM-Ausgabe"
                );
                Ok("libvpx-vp9")
            }
        }
    }
}

fn encoder_list(cancel: &AtomicBool) -> Result<String> {
    let output = execute(
        command("ffmpeg")?.args(["-hide_banner", "-encoders"]),
        cancel,
    )?;
    Ok(String::from_utf8_lossy(&output).into_owned())
}

pub fn capabilities() -> Value {
    let cancel = AtomicBool::new(false);
    let encoders = (|| {
        execute(command("ffprobe")?.arg("-version"), &cancel)?;
        encoder_list(&cancel)
    })();
    let describe = |profile: Profile| {
        let available = encoders
            .as_ref()
            .map_err(|e| format!("{e:#}"))
            .and_then(|names| profile.encoder(names).map_err(|e| format!("{e:#}")));
        match available {
            Ok(name) => {
                json!({"available":true, "profile":profile.id(), "encoder":name, "max_bytes":true})
            }
            Err(reason) => {
                json!({"available":false, "profile":profile.id(), "reason":reason, "max_bytes":true})
            }
        }
    };
    let mut result = describe(Profile::Mp4);
    let mp4 = result.clone();
    result["batch"] = json!(true);
    result["profiles"] = json!({"mp4_h264_aac":mp4, "webm_vp9_opus":describe(Profile::Webm)});
    result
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
    plan_with_limit(source, destination, audio_stream_index, None)
}

pub fn plan_with_limit(
    source: &Path,
    destination: &Path,
    audio_stream_index: Option<u32>,
    max_bytes: Option<u64>,
) -> Result<VideoPlan> {
    plan_cancellable_with_limit(
        source,
        destination,
        audio_stream_index,
        max_bytes,
        &AtomicBool::new(false),
    )
}

pub fn plan_cancellable(
    source: &Path,
    destination: &Path,
    audio_stream_index: Option<u32>,
    cancel: &AtomicBool,
) -> Result<VideoPlan> {
    plan_cancellable_with_limit(source, destination, audio_stream_index, None, cancel)
}

fn validate_limit(max_bytes: Option<u64>) -> Result<()> {
    ensure!(
        max_bytes != Some(0),
        "max_bytes muss eine positive Byteobergrenze sein"
    );
    Ok(())
}

pub fn plan_cancellable_with_limit(
    source: &Path,
    destination: &Path,
    audio_stream_index: Option<u32>,
    max_bytes: Option<u64>,
    cancel: &AtomicBool,
) -> Result<VideoPlan> {
    validate_limit(max_bytes)?;
    let profile = Profile::for_path(destination)?;
    let source = inspect_cancellable(source, cancel)?;
    let audio_stream_index = selected_audio(&source, audio_stream_index)?;
    let destination = std::path::absolute(destination)?;
    let destination_exists = destination_exists(&source.path, &destination)?;
    profile.encoder(&encoder_list(cancel)?)?;
    let source_sha256 = fingerprint(&source.path, cancel)?;
    Ok(VideoPlan {
        schema_version: 1,
        kind: profile.kind().into(),
        source,
        destination,
        source_sha256,
        destination_exists,
        audio_stream_index,
        max_bytes,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Bitrates {
    video: u32,
    audio: u32, // Zero for a silent source.
}

impl Bitrates {
    // All supported encoders accept these rates. The complete file may still
    // be larger, e.g. when frame headers alone exceed the available budget.
    const MIN_VIDEO: u32 = 2_000;
    const MIN_AUDIO: u32 = 8_000;

    fn minimum(with_audio: bool) -> Self {
        Self {
            video: Self::MIN_VIDEO,
            audio: if with_audio { Self::MIN_AUDIO } else { 0 },
        }
    }

    fn for_limit(limit: u64, seconds: f64, profile: Profile, with_audio: bool) -> Self {
        // Leave headroom for packet tables, codec headers and muxer overhead.
        // This is a starting point only. Actual measured bytes decide acceptance.
        let total_bps = limit.saturating_sub(1024) as f64 * 8.0 * 0.94 / seconds;
        let audio = if with_audio {
            (total_bps * 0.20).clamp(
                f64::from(Self::MIN_AUDIO),
                f64::from(profile.default_audio_bps()),
            ) as u32
        } else {
            0
        };
        let video =
            (total_bps - f64::from(audio)).clamp(f64::from(Self::MIN_VIDEO), 100_000_000.0) as u32;
        Self { video, audio }
    }

    fn reduced(self, limit: u64, measured: u64) -> Self {
        let factor = (0.90 * limit as f64 / measured as f64).min(0.85);
        let floor = Self::minimum(self.audio > 0);
        Self {
            video: ((f64::from(self.video) * factor) as u32).max(floor.video),
            audio: ((f64::from(self.audio) * factor) as u32).max(floor.audio),
        }
    }
}

fn encode(
    plan: &VideoPlan,
    profile: Profile,
    name: &str,
    rates: Option<Bitrates>,
    path: &Path,
    cancel: &AtomicBool,
) -> Result<()> {
    let source = &plan.source;
    let mut cmd = command("ffmpeg")?;
    cmd.args(["-hide_banner", "-nostdin", "-v", "error", "-xerror", "-y"]);
    Container::detect(&source.path)?.input(&mut cmd, &source.path);
    cmd.arg("-map")
        .arg(format!("0:{}", source.video_stream_index));
    if let Some(index) = plan.audio_stream_index {
        cmd.arg("-map").arg(format!("0:{index}"));
        match profile {
            Profile::Mp4 => cmd.args(["-c:a", "aac"]),
            Profile::Webm => cmd.args(["-c:a", "libopus", "-ar", "48000"]),
        };
        let audio_bps = rates.map_or(profile.default_audio_bps(), |r| r.audio);
        cmd.arg("-b:a").arg(audio_bps.to_string());
    } else {
        cmd.arg("-an");
    }
    cmd.args(["-map_metadata", "-1", "-map_chapters", "-1", "-c:v", name]);
    if let Some(rates) = rates {
        let video_bps = rates.video.to_string();
        cmd.arg("-b:v").arg(&video_bps);
        match name {
            "libopenh264" => {
                // CABAC in Main profile and explicit QP limits let OpenH264
                // reduce bitrate on complex clips while keeping every frame.
                cmd.args([
                    "-rc_mode",
                    "bitrate",
                    "-allow_skip_frames",
                    "0",
                    "-profile:v",
                    "main",
                    "-coder",
                    "cabac",
                    "-qmin",
                    "2",
                    "-qmax",
                    "51",
                ])
            }
            "libvpx-vp9" => cmd.args(["-cpu-used", "5", "-drop-threshold", "0"]),
            _ => cmd.args([
                "-preset", "medium", "-maxrate", &video_bps, "-bufsize", &video_bps,
            ]),
        };
    } else if profile == Profile::Webm {
        cmd.args(["-crf", "36", "-b:v", "0", "-cpu-used", "5"]);
    } else if name == "libx264" {
        cmd.args(["-crf", "24", "-preset", "medium"]);
    } else {
        let fps = rate(&source.frame_rate).context("Bildrate ungültig")?;
        let bits = f64::from(source.width) * f64::from(source.height) * fps * 0.075;
        cmd.arg("-b:v")
            .arg((bits.clamp(128_000.0, 24_000_000.0) as u64).to_string());
    }
    cmd.args(["-pix_fmt", "yuv420p", "-fps_mode", "passthrough"]);
    match profile {
        Profile::Mp4 => cmd.args(["-movflags", "+faststart", "-f", "mp4"]),
        Profile::Webm => cmd.args(["-f", "webm"]),
    }
    .arg(path);
    execute(&mut cmd, cancel)?;
    Ok(())
}

fn verify_output(
    plan: &VideoPlan,
    profile: Profile,
    path: &Path,
    cancel: &AtomicBool,
) -> Result<VideoSource> {
    let output = inspect_output(path, profile, cancel)?;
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
        (Some(_), [track]) => track.codec == profile.audio_codec(),
        (None, []) => true,
        _ => false,
    };
    ensure!(
        audio_ok && output.omitted_streams.is_empty(),
        "Ausgabeprüfung: Die Streams entsprechen nicht dem gewählten Profil"
    );
    Ok(output)
}

enum Trial {
    Fits(VideoSource),
    LimitUnmet { smallest: u64 },
}

fn encode_and_measure(
    plan: &VideoPlan,
    profile: Profile,
    encoder: &str,
    path: &Path,
    cancel: &AtomicBool,
) -> Result<Trial> {
    // First keep the normal profile when it already fits. Retry with a
    // duration-based budget, measured feedback, and finally the rate floor.
    const MAX_ATTEMPTS: usize = 4;
    let mut rates: Option<Bitrates> = None;
    let mut smallest = u64::MAX;
    for attempt in 1..=MAX_ATTEMPTS {
        check_cancel(cancel)?;
        encode(plan, profile, encoder, rates, path, cancel)?;
        let output = verify_output(plan, profile, path, cancel)?;
        let measured = output.input_bytes;
        smallest = smallest.min(measured);
        let Some(limit) = plan.max_bytes.filter(|&limit| measured > limit) else {
            return Ok(Trial::Fits(output));
        };
        let with_audio = plan.audio_stream_index.is_some();
        let floor = Bitrates::minimum(with_audio);
        if rates == Some(floor) || attempt == MAX_ATTEMPTS {
            break;
        }
        rates = Some(match rates {
            None => Bitrates::for_limit(limit, plan.source.duration_seconds, profile, with_audio),
            Some(_) if attempt == MAX_ATTEMPTS - 1 => floor,
            Some(previous) => previous.reduced(limit, measured),
        });
    }
    Ok(Trial::LimitUnmet { smallest })
}

impl VideoPlan {
    fn report(&self, status: &str) -> VideoReport {
        VideoReport {
            schema_version: 1,
            kind: self.kind.clone(),
            status: status.into(),
            destination: self.destination.clone(),
            input_bytes: self.source.input_bytes,
            output_bytes: None,
            saved_bytes: None,
            saved_percent: None,
            max_bytes: self.max_bytes,
            smallest_tested_bytes: None,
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
    validate_limit(plan.max_bytes)?;
    let profile = Profile::for_path(&plan.destination)?;
    ensure!(
        plan.schema_version == 1 && plan.kind == profile.kind(),
        "Videoplan und Zielformat passen nicht zusammen oder die Planversion wird nicht unterstützt"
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
    let name = profile.encoder(&encoder_list(cancel)?)?;
    let parent = plan.destination.parent().context("Zielordner fehlt")?;
    fs::create_dir_all(parent)?;
    let tmp = tempfile::Builder::new()
        .prefix(".video-")
        .suffix(match profile {
            Profile::Mp4 => ".mp4",
            Profile::Webm => ".webm",
        })
        .tempfile_in(parent)?
        .into_temp_path();
    let trial = encode_and_measure(plan, profile, name, &tmp, cancel)?;
    ensure!(
        fingerprint(&source.path, cancel)? == plan.source_sha256,
        "Die Aufnahme wurde während des Exports geändert"
    );
    check_cancel(cancel)?;
    let output = match trial {
        Trial::Fits(output) => output,
        Trial::LimitUnmet { smallest } => {
            let mut report = plan.report("byte_limit_unmet");
            report.smallest_tested_bytes = Some(smallest);
            return Ok(report);
        }
    };
    let bytes = fs::metadata(&tmp)?.len();
    ensure!(
        bytes == output.input_bytes && plan.max_bytes.is_none_or(|limit| bytes <= limit),
        "Die temporäre Videoausgabe wurde nach der Prüfung geändert"
    );
    let saving = i64::try_from(i128::from(source.input_bytes) - i128::from(bytes))?;
    match tmp.persist_noclobber(&plan.destination) {
        Ok(()) => (),
        Err(err) if err.error.kind() == ErrorKind::AlreadyExists => {
            return Ok(plan.report("skipped_existing"));
        }
        Err(err) => return Err(err.into()),
    }
    let mut report = plan.report("written");
    report.output_bytes = Some(bytes);
    report.smallest_tested_bytes = plan.max_bytes.map(|_| bytes);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budgets_preserve_audio_selection_and_reserve_muxer_space() {
        let with_audio = Bitrates::for_limit(1_000_000, 10.0, Profile::Mp4, true);
        let silent = Bitrates::for_limit(1_000_000, 10.0, Profile::Mp4, false);
        assert!(with_audio.video < silent.video);
        assert_eq!(silent.audio, 0);
        assert_eq!(with_audio.audio, 128_000);
        assert!(silent.video < 800_000);
        assert_eq!(
            Bitrates::for_limit(1, 10.0, Profile::Webm, true),
            Bitrates::minimum(true)
        );
        assert_eq!(
            Bitrates::for_limit(1, 10.0, Profile::Webm, false),
            Bitrates::minimum(false)
        );
    }

    #[test]
    fn measured_retry_reduces_rates_and_stops_at_floors() {
        for with_audio in [false, true] {
            let initial = Bitrates::for_limit(100_000, 3.0, Profile::Webm, with_audio);
            let retry = initial.reduced(100_000, 120_000);
            assert!(retry.video < initial.video);
            assert_eq!(retry.audio != 0, with_audio);
            assert_eq!(retry.reduced(1, 10_000_000), Bitrates::minimum(with_audio));
        }
        assert!(validate_limit(Some(0)).is_err());
        assert!(validate_limit(Some(u64::MAX)).is_ok());
    }
}
