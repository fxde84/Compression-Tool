use super::{AudioSource, INPUT_EXTENSIONS};
use crate::media::{command, execute};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::AtomicBool;

pub(super) fn set_input(command: &mut Command, path: &Path) -> Result<()> {
    let extension = crate::extension(path);
    ensure!(
        INPUT_EXTENSIONS.contains(&extension.as_str()),
        "Audioquelle als WAV, FLAC, MP3, M4A, Ogg oder Opus wählen"
    );
    let mut header = [0; 12];
    File::open(path)?
        .read_exact(&mut header)
        .context("Audiodatei enthält keinen vollständigen Containerkopf")?;
    let demuxer = match extension.as_str() {
        "wav"
            if matches!(&header[..4], b"RIFF" | b"RF64" | b"BW64" | b"RIFX")
                && &header[8..] == b"WAVE" =>
        {
            "wav"
        }
        "flac" if header.starts_with(b"fLaC") || header.starts_with(b"ID3") => "flac",
        "mp3" if header.starts_with(b"ID3") || (header[0] == 0xff && header[1] & 0xe0 == 0xe0) => {
            "mp3"
        }
        "m4a" if &header[4..8] == b"ftyp" => "mov",
        "ogg" | "opus" if header.starts_with(b"OggS") => "ogg",
        _ => bail!("Audiodatei hat keinen zur Endung .{extension} passenden Containerkopf"),
    };
    // Restrict both probing and decoding to the local file and its actual demuxer.
    command.args(["-protocol_whitelist", "file", "-f", demuxer]);
    if demuxer == "mov" {
        command.args(["-enable_drefs", "0", "-use_absolute_path", "0"]);
    }
    command.arg("-i").arg(path);
    Ok(())
}

#[derive(Deserialize)]
struct Description {
    streams: Vec<Stream>,
    format: Format,
}

#[derive(Deserialize)]
struct Format {
    duration: Option<String>,
}

#[derive(Deserialize)]
struct Stream {
    codec_type: String,
    codec_name: Option<String>,
    sample_fmt: Option<String>,
    sample_rate: Option<String>,
    channels: Option<u32>,
    channel_layout: Option<String>,
    bits_per_raw_sample: Option<String>,
    bits_per_sample: Option<u32>,
    duration: Option<String>,
    disposition: Disposition,
}

#[derive(Deserialize)]
struct Disposition {
    attached_pic: u8,
}

pub(super) fn inspect(path: &Path, cancel: &AtomicBool) -> Result<AudioSource> {
    let path = std::path::absolute(path)?;
    let metadata =
        fs::metadata(&path).with_context(|| format!("Audioquelle öffnen: {}", path.display()))?;
    ensure!(
        metadata.is_file(),
        "Als Audioquelle eine reguläre Datei wählen"
    );
    let mut cmd = command("ffprobe")?;
    cmd.args(["-v", "error", "-of", "json", "-show_entries",
        "format=duration:stream=codec_type,codec_name,sample_fmt,sample_rate,channels,channel_layout,bits_per_raw_sample,bits_per_sample,duration:stream_disposition=attached_pic"]);
    set_input(&mut cmd, &path)?;
    let info: Description = serde_json::from_slice(&execute(&mut cmd, cancel)?)?;
    ensure!(
        !info
            .streams
            .iter()
            .any(|s| s.codec_type == "video" && s.disposition.attached_pic == 0),
        "Die Datei enthält Video. Bitte eine Audiodatei wählen."
    );
    let mut streams = info.streams.iter().filter(|s| s.codec_type == "audio");
    let stream = streams
        .next()
        .context("Die Datei enthält keine Audiospur")?;
    ensure!(
        streams.next().is_none(),
        "Für den Audioexport eine Datei mit genau einer Audiospur wählen"
    );
    let codec = stream.codec_name.as_deref().context("Audiocodec fehlt")?;
    let supported = match crate::extension(&path).as_str() {
        "wav" => codec.starts_with("pcm_"),
        "flac" => codec == "flac",
        "mp3" => codec == "mp3",
        "m4a" => matches!(codec, "aac" | "alac"),
        "ogg" => matches!(codec, "vorbis" | "opus"),
        "opus" => codec == "opus",
        _ => false,
    };
    ensure!(
        supported,
        "Audiocodec {codec} wird in diesem Container noch nicht unterstützt"
    );
    let sample_rate = stream
        .sample_rate
        .as_deref()
        .and_then(|s| s.parse().ok())
        .filter(|&n| n > 0)
        .context("Abtastrate fehlt")?;
    let channels = stream
        .channels
        .filter(|&n| n > 0)
        .context("Kanalanzahl fehlt")?;
    let duration_seconds = [stream.duration.as_deref(), info.format.duration.as_deref()]
        .into_iter()
        .flatten()
        .find_map(|s| s.parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0))
        .context("Audiodauer fehlt oder ist ungültig")?;
    let bits_per_sample = stream
        .bits_per_raw_sample
        .as_deref()
        .and_then(|s| s.parse().ok())
        .filter(|&n| n > 0)
        .or(stream.bits_per_sample.filter(|&n| n > 0));
    Ok(AudioSource {
        path,
        codec: codec.to_owned(),
        input_bytes: metadata.len(),
        duration_seconds,
        sample_rate,
        channels,
        bits_per_sample,
        sample_format: stream.sample_fmt.clone().context("Sampleformat fehlt")?,
        channel_layout: stream.channel_layout.clone(),
    })
}
