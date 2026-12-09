use super::{AudioTrack, Profile, VideoSource, track_names};
use crate::media::{check_cancel, command, execute};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use std::collections::BTreeMap;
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

// FFprobe uses one demuxer and format name for both WebM and Matroska.
// Read the DocType element from the bounded EBML header of our encoded output.
fn ebml_vint(bytes: &mut &[u8], is_id: bool) -> Option<u64> {
    let (&first, _) = bytes.split_first()?;
    let width = first.leading_zeros() as usize + 1;
    if width > if is_id { 4 } else { 8 } {
        return None;
    }
    let (encoded, rest) = bytes.split_at_checked(width)?;
    let mut value = u64::from(if is_id {
        first
    } else {
        first ^ (1 << (8 - width))
    });
    for &byte in &encoded[1..] {
        value = (value << 8) | u64::from(byte);
    }
    *bytes = rest;
    Some(value)
}

fn ebml_element<'a>(input: &mut &'a [u8]) -> Option<(u64, &'a [u8])> {
    let id = ebml_vint(input, true)?;
    let length = usize::try_from(ebml_vint(input, false)?).ok()?;
    let (body, rest) = input.split_at_checked(length)?;
    *input = rest;
    Some((id, body))
}

fn has_webm_doctype(mut header: &[u8]) -> bool {
    let Some((0x1a45dfa3, mut fields)) = ebml_element(&mut header) else {
        return false;
    };
    while !fields.is_empty() {
        let Some((id, body)) = ebml_element(&mut fields) else {
            return false;
        };
        if id == 0x4282 {
            return body == b"webm";
        }
    }
    false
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
    id: Option<String>,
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

impl Tags {
    fn track_name(&self) -> Option<&str> {
        [&self.title, &self.name]
            .into_iter()
            .filter_map(|value| value.as_deref())
            .find(|name| !name.trim().is_empty())
    }
}

impl Stream {
    fn mp4_track_id(&self) -> Option<u32> {
        let id = self.id.as_deref()?;
        if let Some(hex) = id.strip_prefix("0x") {
            u32::from_str_radix(hex, 16).ok()
        } else {
            id.parse().ok()
        }
    }

    fn audio_track(&self, names: &BTreeMap<u32, String>) -> AudioTrack {
        let title = self
            .tags
            .track_name()
            .or_else(|| names.get(&self.mp4_track_id()?).map(String::as_str))
            .or_else(|| {
                self.tags.handler_name.as_deref().filter(|name| {
                    !name.trim().is_empty()
                        && !matches!(
                            *name,
                            "OBS Audio Handler" | "SoundHandler" | "Core Media Audio"
                        )
                })
            });
        AudioTrack {
            index: self.index,
            codec: self.codec_name.clone().unwrap_or_else(|| "unknown".into()),
            title: title.map(str::to_owned),
            language: self.tags.language.clone(),
        }
    }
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
    inspect_media(path, None, cancel)
}

pub(super) fn inspect_output(
    path: &Path,
    profile: Profile,
    cancel: &AtomicBool,
) -> Result<VideoSource> {
    inspect_media(path, Some(profile), cancel)
}

fn inspect_media(path: &Path, output: Option<Profile>, cancel: &AtomicBool) -> Result<VideoSource> {
    let path = std::path::absolute(path)?;
    let metadata =
        fs::metadata(&path).with_context(|| format!("Quelle öffnen: {}", path.display()))?;
    ensure!(
        metadata.is_file(),
        "Als Videoquelle eine reguläre Datei wählen"
    );
    let (container, expected_codec) = if output == Some(Profile::Webm) {
        let mut header = Vec::new();
        File::open(&path)?.take(4096).read_to_end(&mut header)?;
        ensure!(
            has_webm_doctype(&header),
            "Ausgabeprüfung: Der EBML-Dokumenttyp ist kein WebM"
        );
        (Container::Matroska, "vp9")
    } else {
        let container = Container::detect(&path)?;
        ensure!(
            output.is_none() || container == Container::Mp4,
            "Ausgabeprüfung: MP4-Container erwartet"
        );
        (container, "h264")
    };
    let mut cmd = command("ffprobe")?;
    cmd.args(["-v", "error", "-of", "json", "-show_entries",
        "format=duration:stream=index,id,codec_type,codec_name,width,height,pix_fmt,r_frame_rate,avg_frame_rate,color_transfer,color_primaries,field_order,sample_aspect_ratio:stream_tags=title,name,handler_name,language:stream_disposition=attached_pic:stream_side_data=side_data_type"]);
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
        video.codec_name.as_deref() == Some(expected_codec),
        "Videocodec {} erwartet, gefunden: {}",
        expected_codec,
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
        "Der Videoexport unterstützt SDR-Aufnahmen mit Standardfarbraum. HDR und erweiterte Farbräume sind noch nicht unterstützt"
    );
    ensure!(
        matches!(video.pix_fmt.as_deref(), Some("yuv420p" | "yuvj420p")),
        "Der Videoexport unterstützt derzeit 8-Bit-Video mit 4:2:0-Farbabtastung"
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
        "Für Video mit 4:2:0 werden gerade, positive Bildmaße benötigt"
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
    let audio = probe.streams.iter().filter(|s| s.codec_type == "audio");
    let mut names = BTreeMap::new();
    if output.is_none()
        && container == Container::Mp4
        && audio
            .clone()
            .any(|s| s.tags.track_name().is_none() && s.mp4_track_id().is_some())
    {
        // Older MOV demuxers expose the track ID but omit OBS's per-track name.
        // Optional metadata must not prevent a playable recording from opening.
        names = track_names::read(&path, cancel).unwrap_or_default();
        check_cancel(cancel)?;
    }
    let audio_tracks = audio.map(|stream| stream.audio_track(&names)).collect();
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
        video_codec: expected_codec.into(),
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

#[cfg(test)]
mod tests {
    use super::{Stream, has_webm_doctype};
    use serde_json::json;
    use std::collections::BTreeMap;

    #[test]
    fn resolves_audio_titles_by_container_id_and_preserves_probe_metadata() {
        let names = BTreeMap::from([(1, "Andere Spur".into()), (42, "Mikrofon".into())]);
        let mut stream: Stream = serde_json::from_value(json!({
            "index": 1, "id": "0x2a", "codec_type": "audio", "codec_name": "aac",
            "disposition": {"attached_pic": 0},
            "tags": {"handler_name": "OBS Audio Handler"}
        }))
        .unwrap();
        let track = stream.audio_track(&names);
        assert_eq!(track.index, 1);
        assert_eq!(track.title.as_deref(), Some("Mikrofon"));

        stream.tags.name = Some("Name aus FFprobe".into());
        assert_eq!(stream.audio_track(&names).title, stream.tags.name);
        stream.tags.title = Some("Gesetzter Titel".into());
        assert_eq!(stream.audio_track(&names).title, stream.tags.title);

        stream.id = None;
        stream.tags.name = None;
        stream.tags.title = None;
        assert_eq!(stream.audio_track(&names).title, None);
        stream.tags.handler_name = Some("Kommentar".into());
        assert_eq!(stream.audio_track(&names).title, stream.tags.handler_name);
    }

    #[test]
    fn checks_the_ebml_doctype_element() {
        assert!(has_webm_doctype(
            b"\x1a\x45\xdf\xa3\x40\x0b\x42\x86\x81\x01\x42\x82\x84webm"
        ));
        assert!(!has_webm_doctype(
            b"\x1a\x45\xdf\xa3\x8b\x42\x82\x88matroska"
        ));
        assert!(!has_webm_doctype(b"\x1a\x45\xdf\xa3\x87\x42\x86\x84webm"));
        assert!(!has_webm_doctype(b"\x1a\x45\xdf\xa3\x87\x42\x82\x84web"));
    }
}
