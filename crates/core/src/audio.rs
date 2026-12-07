//! Local single-track audio conversion. The plan selects a codec from the destination extension.
mod probe;

use crate::media::{
    Cancelled, check_cancel, command, destination_exists, encoder_list, execute, fingerprint,
    has_encoder,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

pub const INPUT_EXTENSIONS: &[&str] = &["wav", "flac", "mp3", "m4a", "ogg", "opus"];
const BITRATES: &[u32] = &[64, 96, 128, 192, 256];
const DEFAULT_BITRATE: u32 = 128;

pub fn is_audio_path(path: &Path) -> bool {
    INPUT_EXTENSIONS.contains(&crate::extension(path).as_str())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioSource {
    pub path: PathBuf,
    pub input_bytes: u64,
    pub codec: String,
    pub sample_format: String,
    pub sample_rate: u32,
    pub bits_per_sample: Option<u32>,
    pub channels: u32,
    pub channel_layout: Option<String>,
    pub duration_seconds: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioPlan {
    pub schema_version: u32,
    pub kind: String,
    pub source: AudioSource,
    pub source_sha256: String,
    pub destination: PathBuf,
    pub destination_exists: bool,
    pub output_codec: String,
    pub output_sample_rate: u32,
    pub bitrate_kbps: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AudioReport {
    pub schema_version: u32,
    pub kind: String,
    pub status: String,
    pub destination: PathBuf,
    pub input_bytes: u64,
    pub output_bytes: Option<u64>,
    pub saved_bytes: Option<i128>,
    pub saved_percent: Option<f64>,
    pub codec: Option<String>,
    pub duration_seconds: Option<f64>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u32>,
    pub bitrate_kbps: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Profile {
    Flac,
    Wav,
    Mp3,
    Aac,
    Opus,
}

impl Profile {
    fn for_path(path: &Path) -> Result<Self> {
        Ok(match crate::extension(path).as_str() {
            "flac" => Self::Flac,
            "wav" => Self::Wav,
            "mp3" => Self::Mp3,
            "m4a" => Self::Aac,
            "opus" => Self::Opus,
            _ => bail!(
                "Für den Audioexport eine Zieldatei mit .flac, .wav, .mp3, .m4a oder .opus wählen"
            ),
        })
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Flac => "flac",
            Self::Wav => "wav",
            Self::Mp3 => "mp3",
            Self::Aac => "m4a",
            Self::Opus => "opus",
        }
    }

    fn pcm_preserving(self) -> bool {
        matches!(self, Self::Wav | Self::Flac)
    }

    fn settings(self, source: &AudioSource, requested: Option<u32>) -> Result<Settings> {
        let bitrate = if self.pcm_preserving() {
            ensure!(
                requested.is_none(),
                "Für WAV und FLAC wird keine Zielbitrate eingestellt"
            );
            None
        } else {
            let n = requested.unwrap_or(DEFAULT_BITRATE);
            ensure!(
                BITRATES.contains(&n),
                "Bitrate als 64, 96, 128, 192 oder 256 kbit/s wählen"
            );
            Some(n)
        };
        let rate = source.sample_rate;
        let (codec, encoder, sample_rate) = match self {
            Self::Flac => {
                let integer = matches!(
                    source.codec.as_str(),
                    "flac"
                        | "alac"
                        | "pcm_u8"
                        | "pcm_s16le"
                        | "pcm_s16be"
                        | "pcm_s24le"
                        | "pcm_s24be"
                        | "pcm_s32le"
                        | "pcm_s32be"
                );
                ensure!(
                    integer
                        && source
                            .bits_per_sample
                            .is_some_and(|n| (1..=24).contains(&n)),
                    "Verlustfreier FLAC-Export benötigt ganzzahlige PCM-, ALAC- oder FLAC-Samples mit höchstens 24 Bit"
                );
                ensure!(
                    source.channels <= 8 && rate <= 655350,
                    "Abtastrate oder Kanalanzahl überschreitet die FLAC-Grenze"
                );
                ("flac", "flac", rate)
            }
            Self::Wav => {
                let codec = match source.sample_format.trim_end_matches('p') {
                    "u8" => "pcm_u8",
                    "s16" => "pcm_s16le",
                    "s32" if source.bits_per_sample.is_some_and(|n| n <= 24) => "pcm_s24le",
                    "s32" => "pcm_s32le",
                    "flt" => "pcm_f32le",
                    "dbl" => "pcm_f64le",
                    other => {
                        bail!("Sampleformat {other} wird beim WAV-Export noch nicht unterstützt")
                    }
                };
                (codec, codec, rate)
            }
            Self::Mp3 => {
                ensure!(
                    source.channels <= 2,
                    "MP3 unterstützt Mono und Stereo. Die Quelle hat {} Kanäle.",
                    source.channels
                );
                let rate = nearest_rate(
                    rate,
                    &[8000, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000],
                );
                // LAME silently clamps CBR on MPEG-2.5 and MPEG-2 streams.
                let max_kbps = match rate {
                    8000..=12000 => 64,
                    16000..=24000 => 128, // 160 is not an available preset.
                    _ => 256,
                };
                ensure!(
                    bitrate.is_some_and(|n| n <= max_kbps),
                    "Für MP3 mit {rate} Hz höchstens {max_kbps} kbit/s wählen"
                );
                ("mp3", "libmp3lame", rate)
            }
            Self::Aac => {
                ensure!(
                    source.channels <= 8,
                    "Das AAC-Profil unterstützt bis zu acht Kanäle"
                );
                let rate = nearest_rate(
                    rate,
                    &[
                        7350, 8000, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000, 64000,
                        88200, 96000,
                    ],
                );
                ensure!(
                    bitrate.unwrap_or_default() * 1000 <= 6 * rate * source.channels,
                    "Die gewählte AAC-Bitrate ist für diese Abtastrate und Kanalanzahl zu hoch"
                );
                ("aac", "aac", rate)
            }
            Self::Opus => {
                ensure!(
                    source.channels <= 8,
                    "Das Opus-Profil unterstützt bis zu acht Kanäle"
                );
                ("opus", "libopus", 48000)
            }
        };
        Ok(Settings {
            codec,
            encoder,
            sample_rate,
            bitrate,
        })
    }
}

fn nearest_rate(rate: u32, choices: &[u32]) -> u32 {
    *choices
        .iter()
        .min_by_key(|&&choice| choice.abs_diff(rate))
        .unwrap()
}

struct Settings {
    codec: &'static str,
    encoder: &'static str,
    sample_rate: u32,
    bitrate: Option<u32>,
}

pub(crate) fn describe_capabilities(encoders: &Result<String>) -> Value {
    let mut profiles = json!({});
    for (profile, encoder) in [
        (Profile::Flac, "flac"),
        (Profile::Wav, "pcm_s16le"),
        (Profile::Mp3, "libmp3lame"),
        (Profile::Aac, "aac"),
        (Profile::Opus, "libopus"),
    ] {
        let reason = match encoders {
            Err(error) => Some(format!("{error:#}")),
            Ok(names) if !has_encoder(names, encoder) => {
                Some(format!("FFmpeg-Encoder {encoder} fehlt"))
            }
            Ok(_) => None,
        };
        profiles[profile.extension()] = json!({"available":reason.is_none(), "reason":reason, "lossless":profile.pcm_preserving()});
    }
    json!({"input_extensions": INPUT_EXTENSIONS, "profiles": profiles, "bitrates_kbps": BITRATES, "default_bitrate_kbps":DEFAULT_BITRATE})
}

pub fn inspect_cancellable(source: &Path, cancel: &AtomicBool) -> Result<AudioSource> {
    check_cancel(cancel)?;
    probe::inspect(source, cancel)
}

pub fn plan_cancellable(
    source: &Path,
    destination: &Path,
    bitrate_kbps: Option<u32>,
    cancel: &AtomicBool,
) -> Result<AudioPlan> {
    let profile = Profile::for_path(destination)?;
    let source = inspect_cancellable(source, cancel)?;
    let settings = profile.settings(&source, bitrate_kbps)?;
    ensure!(
        has_encoder(&encoder_list(cancel)?, settings.encoder),
        "FFmpeg-Encoder {} fehlt",
        settings.encoder
    );
    let destination = std::path::absolute(destination)?;
    let exists = destination_exists(&source.path, &destination)?;
    let source_sha256 = fingerprint(&source.path, cancel)?;
    Ok(AudioPlan {
        schema_version: 1,
        kind: "audio_export".into(),
        destination,
        destination_exists: exists,
        source,
        source_sha256,
        output_codec: settings.codec.into(),
        output_sample_rate: settings.sample_rate,
        bitrate_kbps: settings.bitrate,
    })
}

fn audio_command(source: &Path) -> Result<std::process::Command> {
    let mut cmd = command("ffmpeg")?;
    cmd.args(["-nostdin", "-hide_banner", "-v", "error", "-xerror", "-y"]);
    probe::set_input(&mut cmd, source)?;
    cmd.args([
        "-map",
        "0:a:0",
        "-map_metadata",
        "-1",
        "-map_metadata:s",
        "-1",
        "-map_chapters",
        "-1",
    ]);
    Ok(cmd)
}

fn encode(
    plan: &AudioPlan,
    profile: Profile,
    settings: &Settings,
    temp: &Path,
    cancel: &AtomicBool,
) -> Result<()> {
    let mut cmd = audio_command(&plan.source.path)?;
    cmd.args(["-c:a", settings.encoder, "-ar"])
        .arg(settings.sample_rate.to_string());
    if let Some(kbps) = settings.bitrate {
        cmd.arg("-b:a").arg(format!("{kbps}k"));
    }
    match profile {
        Profile::Flac => {
            cmd.args(["-compression_level", "8"]);
        }
        Profile::Wav => {
            cmd.args(["-rf64", "auto"]);
        }
        Profile::Aac => {
            cmd.args(["-movflags", "+faststart"]);
        }
        _ => {}
    }
    execute(cmd.arg(temp), cancel)?;
    Ok(())
}

// FFmpeg decodes both streams to the same packed PCM representation and hashes the
// samples in playback order. Only the digest crosses the process boundary.
fn pcm_hash(path: &Path, codec: &str, cancel: &AtomicBool) -> Result<Vec<u8>> {
    let mut cmd = audio_command(path)?;
    let hash = execute(
        cmd.args(["-c:a", codec, "-f", "hash", "-hash", "sha256", "pipe:1"]),
        cancel,
    )?;
    ensure!(
        hash.starts_with(b"SHA256=") && hash.len() >= 71,
        "PCM-Prüfsumme fehlt"
    );
    Ok(hash)
}

fn verify(
    plan: &AudioPlan,
    profile: Profile,
    temp: &Path,
    cancel: &AtomicBool,
) -> Result<AudioSource> {
    let output = inspect_cancellable(temp, cancel)?;
    ensure!(
        output.codec == plan.output_codec
            && output.sample_rate == plan.output_sample_rate
            && output.channels == plan.source.channels,
        "Audio-Ausgabeprüfung: Codec, Abtastrate oder Kanalanzahl weichen ab"
    );
    if let (Some(a), Some(b)) = (&plan.source.channel_layout, &output.channel_layout) {
        ensure!(
            a == b,
            "Audio-Ausgabeprüfung: Kanalbelegung weicht ab ({a} → {b})"
        );
    }
    if profile.pcm_preserving() {
        let pcm = match plan.output_codec.as_str() {
            "pcm_f32le" => "pcm_f32le",
            "pcm_f64le" => "pcm_f64le",
            _ => "pcm_s32le",
        };
        ensure!(
            pcm_hash(&plan.source.path, pcm, cancel)? == pcm_hash(temp, pcm, cancel)?,
            "Audio-Ausgabeprüfung: Die dekodierten Samples weichen von der Quelle ab"
        );
    } else {
        // Framed codecs can include encoder delay and padding in container duration.
        let tolerance = 4096.0 / f64::from(plan.source.sample_rate.min(output.sample_rate));
        ensure!(
            (output.duration_seconds - plan.source.duration_seconds).abs() <= tolerance.max(0.15),
            "Audio-Ausgabeprüfung: Die Dauer weicht ab (Quelle {:.3} s, Ausgabe {:.3} s)",
            plan.source.duration_seconds,
            output.duration_seconds
        );
    }
    Ok(output)
}

impl AudioPlan {
    fn report(&self, status: &str, output: Option<AudioSource>) -> AudioReport {
        let bytes = output.as_ref().map(|s| s.input_bytes);
        let saved = bytes.map(|n| i128::from(self.source.input_bytes) - i128::from(n));
        AudioReport {
            schema_version: 1,
            kind: self.kind.clone(),
            status: status.into(),
            destination: self.destination.clone(),
            input_bytes: self.source.input_bytes,
            output_bytes: bytes,
            saved_bytes: saved,
            saved_percent: saved.map(|n| 100.0 * n as f64 / self.source.input_bytes as f64),
            sample_rate: output.as_ref().map(|s| s.sample_rate),
            channels: output.as_ref().map(|s| s.channels),
            duration_seconds: output.as_ref().map(|s| s.duration_seconds),
            codec: output.map(|s| s.codec),
            bitrate_kbps: self.bitrate_kbps,
        }
    }
}

fn run_checked(plan: &AudioPlan, cancel: &AtomicBool) -> Result<AudioReport> {
    ensure!(
        plan.schema_version == 1
            && plan.kind == "audio_export"
            && plan.source.path.is_absolute()
            && plan.destination.is_absolute(),
        "Ungültige Audio-Planversion, Auftragsart oder Pfade"
    );
    let profile = Profile::for_path(&plan.destination)?;
    let source = inspect_cancellable(&plan.source.path, cancel)?;
    ensure!(
        source == plan.source && fingerprint(&source.path, cancel)? == plan.source_sha256,
        "Die Audioquelle wurde seit der Planung geändert. Bitte neu planen."
    );
    let settings = profile.settings(&source, plan.bitrate_kbps)?;
    ensure!(
        plan.output_codec == settings.codec
            && plan.output_sample_rate == settings.sample_rate
            && plan.bitrate_kbps == settings.bitrate,
        "Audioeinstellungen und Plan stimmen nicht überein"
    );
    if destination_exists(&source.path, &plan.destination)? {
        return Ok(plan.report("skipped_existing", None));
    }
    ensure!(
        !plan.destination_exists,
        "Das bei der Planung belegte Ziel ist inzwischen frei. Bitte neu planen."
    );
    let parent = plan.destination.parent().context("Zielordner fehlt")?;
    fs::create_dir_all(parent)?;
    let temp = tempfile::Builder::new()
        .prefix(".audio-")
        .suffix(&format!(".{}", profile.extension()))
        .tempfile_in(parent)?
        .into_temp_path();
    encode(plan, profile, &settings, &temp, cancel)?;
    let output = verify(plan, profile, &temp, cancel)?;
    ensure!(
        fingerprint(&source.path, cancel)? == plan.source_sha256,
        "Die Audioquelle wurde während des Exports geändert"
    );
    check_cancel(cancel)?;
    match temp.persist_noclobber(&plan.destination) {
        Ok(()) => Ok(plan.report("written", Some(output))),
        Err(e) if e.error.kind() == ErrorKind::AlreadyExists => {
            Ok(plan.report("skipped_existing", None))
        }
        Err(e) => Err(e.into()),
    }
}

pub fn run(plan: &AudioPlan, cancel: &AtomicBool) -> Result<AudioReport> {
    match run_checked(plan, cancel) {
        Err(e) if e.is::<Cancelled>() => Ok(plan.report("cancelled", None)),
        result => result,
    }
}
