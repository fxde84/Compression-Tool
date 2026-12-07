use super::process::{command, execute};
use super::{AudioTrack, VideoSource};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Container {
    Mp4,
    Matroska,
}

impl Container {
    pub(super) fn detect(path: &Path) -> Result<Self> {
        let mut header = [0; 8];
        File::open(path)?
            .read_exact(&mut header)
            .context("Videodatei enthält keinen vollständigen Containerkopf")?;
        let ext = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default();
        if ext.eq_ignore_ascii_case("mp4") && &header[4..] == b"ftyp" {
            return Ok(Self::Mp4);
        }
        if ext.eq_ignore_ascii_case("mkv") && header[..4] == [0x1a, 0x45, 0xdf, 0xa3] {
            return Ok(Self::Matroska);
        }
        bail!("Erwartet wird eine .mp4- oder .mkv-Datei mit passendem Containerkopf")
    }

    pub(super) fn input(self, cmd: &mut Command, path: &Path) {
        cmd.args(["-protocol_whitelist", "file", "-f"]);
        match self {
            Self::Mp4 => {
                cmd.args(["mov", "-enable_drefs", "0", "-use_absolute_path", "0"]);
            }
            Self::Matroska => {
                cmd.arg("matroska");
            }
        }
        cmd.arg("-i").arg(path);
    }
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
    index: u32,
    codec_type: String,
    codec_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    pix_fmt: Option<String>,
    r_frame_rate: Option<String>,
    avg_frame_rate: Option<String>,
    color_transfer: Option<String>,
    color_primaries: Option<String>,
    field_order: Option<String>,
    sample_aspect_ratio: Option<String>,
    #[serde(default)]
    tags: Tags,
    disposition: Disposition,
    #[serde(default)]
    side_data_list: Vec<SideData>,
}

#[derive(Deserialize, Default)]
struct Tags {
    title: Option<String>,
    name: Option<String>,
    handler_name: Option<String>,
    language: Option<String>,
}

#[derive(Deserialize)]
struct Disposition {
    attached_pic: u8,
}

#[derive(Deserialize)]
struct SideData {
    side_data_type: String,
}

pub(super) fn rate(value: &str) -> Option<f64> {
    let (top, bottom) = value.split_once('/')?;
    let rate = top.parse::<u32>().ok()? as f64 / bottom.parse::<u32>().ok()? as f64;
    (rate.is_finite() && rate > 0.0).then_some(rate)
}

pub(super) fn inspect_file(path: &Path, cancel: &AtomicBool) -> Result<VideoSource> {
    let path = std::path::absolute(path)?;
    let metadata =
        fs::metadata(&path).with_context(|| format!("Quelle öffnen: {}", path.display()))?;
    ensure!(
        metadata.is_file(),
        "Als Videoquelle eine reguläre Datei wählen"
    );
    let container = Container::detect(&path)?;
    let mut cmd = command("ffprobe")?;
    cmd.args(["-v", "error", "-of", "json", "-show_entries",
        "format=duration:stream=index,codec_type,codec_name,width,height,pix_fmt,r_frame_rate,avg_frame_rate,color_transfer,color_primaries,field_order,sample_aspect_ratio:stream_tags=title,name,handler_name,language:stream_disposition=attached_pic:stream_side_data=side_data_type"]);
    container.input(&mut cmd, &path);
    let probe: Description = serde_json::from_slice(&execute(&mut cmd, cancel)?)
        .context("FFprobe-Spurinformationen lesen")?;
    let duration_seconds = probe
        .format
        .duration
        .as_deref()
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|s| s.is_finite() && *s > 0.0)
        .context("Aufnahmedauer fehlt oder ist ungültig")?;
    let video = probe
        .streams
        .iter()
        .find(|s| s.codec_type == "video" && s.disposition.attached_pic == 0)
        .context("Die Aufnahme enthält keine Videospur")?;
    ensure!(
        video.codec_name.as_deref() == Some("h264"),
        "Der MP4-Export unterstützt derzeit H.264. Videocodec der Aufnahme: {}",
        video.codec_name.as_deref().unwrap_or("unbekannt")
    );
    ensure!(
        matches!(
            video.color_transfer.as_deref(),
            None | Some(
                "unknown"
                    | "bt709"
                    | "smpte170m"
                    | "bt470bg"
                    | "gamma22"
                    | "gamma28"
                    | "iec61966-2-1"
            )
        ) && video.color_primaries.as_deref() != Some("bt2020")
            && !video
                .side_data_list
                .iter()
                .any(|d| d.side_data_type.contains("Mastering display")
                    || d.side_data_type.contains("Content light")),
        "Der MP4-Export unterstützt SDR-Aufnahmen mit Standardfarbraum. HDR und erweiterte Farbräume sind noch nicht unterstützt"
    );
    ensure!(
        matches!(video.pix_fmt.as_deref(), Some("yuv420p" | "yuvj420p")),
        "Der MP4-Export unterstützt derzeit 8-Bit-Video mit 4:2:0-Farbabtastung"
    );
    ensure!(
        matches!(
            video.field_order.as_deref(),
            None | Some("unknown" | "progressive")
        ),
        "Interlaced-Aufnahmen sind noch nicht unterstützt"
    );
    ensure!(
        !video
            .side_data_list
            .iter()
            .any(|d| d.side_data_type == "Display Matrix"),
        "Video mit gespeicherter Drehung oder Spiegelung ist noch nicht unterstützt"
    );
    let (width, height) = (
        video.width.unwrap_or_default(),
        video.height.unwrap_or_default(),
    );
    ensure!(
        width > 0 && height > 0 && width % 2 == 0 && height % 2 == 0,
        "Für H.264 4:2:0 werden gerade, positive Bildmaße benötigt"
    );
    let frame_rate = video.r_frame_rate.as_deref().context("Bildrate fehlt")?;
    let fps = rate(frame_rate).context("Bildrate ist ungültig")?;
    if let Some(avg) = video.avg_frame_rate.as_deref().and_then(rate) {
        // The first fragment can include AAC priming time; short CFR recordings
        // may thus have a slightly different container average.
        ensure!(
            (fps - avg).abs() <= fps * 0.02,
            "Die Aufnahme weist wechselnde Bildraten auf. Dieses Profil unterstützt konstante Bildraten"
        );
    }
    let audio_tracks = probe
        .streams
        .iter()
        .filter(|s| s.codec_type == "audio")
        .map(|s| AudioTrack {
            index: s.index,
            codec: s.codec_name.clone().unwrap_or_else(|| "unknown".into()),
            title: s
                .tags
                .title
                .clone()
                .or_else(|| s.tags.name.clone())
                .or_else(|| {
                    s.tags.handler_name.clone().filter(|n| {
                        !matches!(
                            n.as_str(),
                            "OBS Audio Handler" | "SoundHandler" | "Core Media Audio"
                        )
                    })
                }),
            language: s.tags.language.clone(),
        })
        .collect();
    let omitted_streams = probe
        .streams
        .iter()
        .filter(|s| s.index != video.index && s.codec_type != "audio")
        .map(|s| {
            format!(
                "#{} {} ({})",
                s.index,
                s.codec_type,
                s.codec_name.as_deref().unwrap_or("unbekannt")
            )
        })
        .collect();
    Ok(VideoSource {
        path,
        input_bytes: metadata.len(),
        duration_seconds,
        width,
        height,
        frame_rate: frame_rate.into(),
        video_stream_index: video.index,
        video_codec: "h264".into(),
        sample_aspect_ratio: video
            .sample_aspect_ratio
            .as_deref()
            .filter(|s| *s != "N/A" && *s != "0:1")
            .unwrap_or("1:1")
            .into(),
        audio_tracks,
        omitted_streams,
    })
}
