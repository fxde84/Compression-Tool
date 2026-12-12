mod max_lossless;
pub(crate) use max_lossless::{SETTINGS, select};
pub use max_lossless::{WebpAttempt, WebpSelection, WebpSettings};

use crate::{Candidate, Metadata, Preset, png_image::MAX_BYTES};
use anyhow::{Context, Result, bail, ensure};
use webp::{BitstreamFeatures, Encoder, WebPConfig};

pub(crate) struct Image {
    pub width: u32,
    pub height: u32,
    pub alpha: bool,
    pub pixels: Vec<u8>, // Straight (unassociated) RGBA8, including RGB at alpha zero.
    pub metadata: Metadata,
    pub source_is_vp8: bool,
}

pub fn check_dimensions(w: u32, h: u32) -> Result<()> {
    ensure!(
        (1..=16383).contains(&w) && (1..=16383).contains(&h),
        "WebP erlaubt hier 1 bis 16383 Pixel je Achse"
    );
    ensure!(
        u64::from(w) * u64::from(h) * 4 <= MAX_BYTES as u64,
        "WebP-Pixelpuffer überschreitet 128 MiB"
    );
    Ok(())
}

#[derive(Default)]
struct Container<'a> {
    header: Option<&'a [u8]>,
    alpha: Option<&'a [u8]>,
    picture: Option<(&'a [u8], &'a [u8])>,
    icc: Option<&'a [u8]>,
    exif: Option<&'a [u8]>,
    xmp: Option<&'a [u8]>,
}

fn parse(data: &[u8]) -> Result<Container<'_>> {
    ensure!(
        data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP",
        "WebP-Signatur fehlt"
    );
    ensure!(
        u32::from_le_bytes(data[4..8].try_into()?) as usize == data.len() - 8,
        "Ungültige WebP-Containerlänge"
    );
    let mut chunks = &data[12..];
    let mut c = Container::default();
    let mut first = true;
    while !chunks.is_empty() {
        ensure!(chunks.len() >= 8, "WebP-Chunk ist abgeschnitten");
        let kind = &chunks[..4];
        let len = u32::from_le_bytes(chunks[4..8].try_into()?) as usize;
        let body = chunks
            .get(8..)
            .and_then(|v| v.get(..len))
            .context("WebP-Chunklänge ungültig")?;
        let padded = 8 + len + len % 2;
        ensure!(
            padded <= chunks.len() && (len % 2 == 0 || chunks[padded - 1] == 0),
            "WebP-Füllbyte ungültig"
        );
        match kind {
            b"VP8X" => {
                ensure!(
                    first && len == 10 && body[0] & !0x3e == 0 && body[1..4] == [0; 3],
                    "Ungültiger VP8X-Header"
                );
                ensure!(
                    body[0] & 2 == 0,
                    "Animierte WebP-Dateien werden noch nicht unterstützt"
                );
                c.header = Some(body);
            }
            b"ICCP" => ensure!(
                c.picture.is_none() && c.icc.replace(body).is_none(),
                "Unerwartetes ICC-Profil"
            ),
            b"ALPH" => ensure!(
                c.picture.is_none() && c.alpha.replace(body).is_none(),
                "Unerwarteter WebP-Alphablock"
            ),
            b"VP8 " | b"VP8L" => {
                ensure!(
                    c.picture.replace((kind, body)).is_none(),
                    "Mehrere WebP-Bilder"
                );
                ensure!(kind != b"VP8L" || c.alpha.is_none(), "Doppelter Alphakanal");
            }
            b"EXIF" => ensure!(c.exif.replace(body).is_none(), "Mehrere EXIF-Blöcke"),
            b"XMP " => ensure!(c.xmp.replace(body).is_none(), "Mehrere XMP-Blöcke"),
            b"ANIM" | b"ANMF" => bail!("Animierte WebP-Dateien werden noch nicht unterstützt"),
            _ => bail!(
                "Nicht unterstützter WebP-Block: {}",
                String::from_utf8_lossy(kind)
            ),
        }
        chunks = &chunks[padded..];
        first = false;
    }
    let (kind, payload) = c.picture.context("WebP-Bilddaten fehlen")?;
    let flags = c.header.map_or(0, |h| h[0]);
    ensure!(
        (flags & 0x20 != 0) == c.icc.is_some()
            && (flags & 8 != 0) == c.exif.is_some()
            && (flags & 4 != 0) == c.xmp.is_some(),
        "WebP-Metadaten passen nicht zum Header"
    );
    if kind == b"VP8 " {
        ensure!(
            (flags & 0x10 != 0) == c.alpha.is_some(),
            "WebP-Alphablock passt nicht zum Header"
        );
    }
    ensure!(
        if kind == b"VP8L" {
            payload.first() == Some(&0x2f)
        } else {
            payload.get(3..6) == Some(&[0x9d, 0x01, 0x2a])
        },
        "WebP-Bilddaten passen nicht zum Blocktyp"
    );
    let f = BitstreamFeatures::new(payload).context("Ungültige WebP-Bilddaten")?;
    check_dimensions(f.width(), f.height())?;
    if let Some(header) = c.header {
        let dimension = |v: &[u8]| 1 + u32::from_le_bytes([v[0], v[1], v[2], 0]);
        ensure!(
            (dimension(&header[4..7]), dimension(&header[7..10])) == (f.width(), f.height()),
            "WebP-Abmessungen widersprechen sich"
        );
    }
    Ok(c)
}

pub(super) fn naming_metadata(bytes: &[u8]) -> Result<Metadata> {
    let container = parse(bytes)?;
    Ok(Metadata {
        exif: container
            .exif
            .map(|v| v.strip_prefix(b"Exif\0\0").unwrap_or(v).to_vec()),
        xmp: container.xmp.map(<[u8]>::to_vec),
        ..Default::default()
    })
}

pub fn read(bytes: &[u8]) -> Result<Image> {
    let c = parse(bytes)?;
    let f = BitstreamFeatures::new(bytes).context("Ungültiger WebP-Header")?;
    let (width, height) = (f.width(), f.height());
    check_dimensions(width, height)?;
    let stride = width as usize * 4;
    let mut pixels = vec![0u8; stride * height as usize];
    // VP8L's alpha_is_used bit is only a hint. Always request all four channels.
    // Both slices live for the entire call. The dimension check bounds stride
    // and the writable buffer, whose exact length is passed to the decoder.
    let result = unsafe {
        libwebp_sys::WebPDecodeRGBAInto(
            bytes.as_ptr(),
            bytes.len(),
            pixels.as_mut_ptr(),
            pixels.len(),
            stride as i32,
        )
    };
    ensure!(!result.is_null(), "WebP konnte nicht dekodiert werden");
    let alpha = f.has_alpha() || pixels[3..].iter().step_by(4).any(|v| *v != 255);
    Ok(Image {
        width,
        height,
        alpha,
        pixels,
        metadata: Metadata {
            icc: c.icc.map(<[u8]>::to_vec),
            exif: c.exif.map(<[u8]>::to_vec),
            xmp: c.xmp.map(<[u8]>::to_vec),
        },
        source_is_vp8: c.picture.context("WebP-Bilddaten fehlen")?.0 == b"VP8 ",
    })
}

fn append(out: &mut Vec<u8>, kind: &[u8], data: &[u8]) {
    out.extend_from_slice(kind);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
}

pub(crate) fn copyright_metadata(bytes: &[u8]) -> Result<Metadata> {
    let c = parse(bytes)?;
    Ok(Metadata {
        exif: c
            .exif
            .map(|b| b.strip_prefix(b"Exif\0\0").unwrap_or(b).to_vec()),
        xmp: c.xmp.map(<[u8]>::to_vec),
        ..Default::default()
    })
}

pub(crate) fn with_copyright_metadata(
    bytes: &[u8],
    exif: &[u8],
    updated_xmp: Option<&[u8]>,
) -> Result<Vec<u8>> {
    let c = parse(bytes)?;
    let (kind, picture) = c.picture.context("WebP-Bilddaten fehlen")?;
    let mut out = b"RIFF\0\0\0\0WEBP".to_vec();
    let mut header = [0; 10];
    if let Some(old) = c.header {
        header.copy_from_slice(old);
    } else {
        let features = BitstreamFeatures::new(bytes).context("Ungültiger WebP-Header")?;
        // A simple VP8L can contain transparent pixels even with its optional alpha hint unset.
        if features.has_alpha() || (kind == b"VP8L" && read(bytes)?.alpha) {
            header[0] |= 0x10;
        }
        header[4..7].copy_from_slice(&(features.width() - 1).to_le_bytes()[..3]);
        header[7..10].copy_from_slice(&(features.height() - 1).to_le_bytes()[..3]);
    }
    header[0] |= 8;
    if updated_xmp.is_some() {
        header[0] |= 4;
    }
    append(&mut out, b"VP8X", &header);
    if let Some(icc) = c.icc {
        append(&mut out, b"ICCP", icc);
    }
    if let Some(alpha) = c.alpha {
        append(&mut out, b"ALPH", alpha);
    }
    append(&mut out, kind, picture);
    if c.exif.is_some_and(|b| b.starts_with(b"Exif\0\0")) {
        append(&mut out, b"EXIF", &[b"Exif\0\0".as_slice(), exif].concat());
    } else {
        append(&mut out, b"EXIF", exif);
    }
    if let Some(xmp) = updated_xmp.or(c.xmp) {
        append(&mut out, b"XMP ", xmp);
    }
    let len = u32::try_from(out.len() - 8)?;
    out[4..8].copy_from_slice(&len.to_le_bytes());
    Ok(out)
}

fn with_metadata(encoded: &[u8], image: &Image) -> Result<Vec<u8>> {
    let c = parse(encoded)?;
    let (kind, payload) = c.picture.context("WebP-Bilddaten fehlen")?;
    let m = &image.metadata;
    let mut out = b"RIFF\0\0\0\0WEBP".to_vec();
    let mut flags = 0;
    if m.icc.is_some() {
        flags |= 0x20;
    }
    if m.exif.is_some() {
        flags |= 8;
    }
    if m.xmp.is_some() {
        flags |= 4;
    }
    if flags != 0 || c.alpha.is_some() {
        let mut h = [0; 10];
        h[0] = flags
            | if c.alpha.is_some() || (kind == b"VP8L" && image.alpha) {
                0x10
            } else {
                0
            };
        h[4..7].copy_from_slice(&(image.width - 1).to_le_bytes()[..3]);
        h[7..10].copy_from_slice(&(image.height - 1).to_le_bytes()[..3]);
        append(&mut out, b"VP8X", &h);
    }
    if let Some(v) = &m.icc {
        append(&mut out, b"ICCP", v);
    }
    if let Some(v) = c.alpha {
        append(&mut out, b"ALPH", v);
    }
    let offset = out.len();
    append(&mut out, kind, payload);
    if kind == b"VP8L" && image.alpha {
        // Preserve an explicitly supplied alpha channel even when all samples are opaque.
        out[offset + 8 + 4] |= 0x10;
    }
    if let Some(v) = &m.exif {
        append(&mut out, b"EXIF", v);
    }
    if let Some(v) = &m.xmp {
        append(&mut out, b"XMP ", v);
    }
    let size = u32::try_from(out.len() - 8)?;
    out[4..8].copy_from_slice(&size.to_le_bytes());
    Ok(out)
}

pub fn encode(
    image: &Image,
    preset: Preset,
    quality: Option<u8>,
    original_size: Option<usize>,
) -> Result<Candidate> {
    if original_size.is_some() && quality.is_none() && image.source_is_vp8 {
        return Ok(Candidate::Original("existing_lossy_bitstream"));
    }
    let settings = if preset == Preset::Fast {
        WebpSettings {
            method: 1,
            effort: 75,
        }
    } else {
        max_lossless::THOROUGH
    };
    let bytes = encode_bytes(image, settings, quality)?;
    if quality.is_none() && original_size.is_some_and(|size| bytes.len() >= size) {
        return Ok(Candidate::Original("no_savings"));
    }
    verify(image, &bytes, quality)?;
    Ok(if quality.is_some() || original_size.is_none() {
        Candidate::Encoded(bytes)
    } else {
        Candidate::Smaller(bytes)
    })
}

fn encode_bytes(image: &Image, settings: WebpSettings, quality: Option<u8>) -> Result<Vec<u8>> {
    let mut config = WebPConfig::new().map_err(|_| anyhow::anyhow!("WebP-Konfiguration fehlt"))?;
    config.lossless = i32::from(quality.is_none());
    config.exact = 1;
    config.quality = f32::from(quality.unwrap_or(settings.effort));
    config.method = i32::from(settings.method);
    config.alpha_quality = 100;
    let encoder = Encoder::from_rgba(&image.pixels, image.width, image.height);
    let encoded = encoder
        .encode_advanced(&config)
        .map_err(|e| anyhow::anyhow!("WebP-Kodierung fehlgeschlagen: {e:?}"))?;
    with_metadata(&encoded, image)
}

fn verify(image: &Image, bytes: &[u8], quality: Option<u8>) -> Result<()> {
    let check = read(bytes)?;
    ensure!(
        check.width == image.width
            && check.height == image.height
            && check.metadata == image.metadata,
        "WebP-Prüfung von Abmessungen oder Metadaten fehlgeschlagen"
    );
    if quality.is_none() {
        ensure!(
            !check.source_is_vp8 && image.alpha == check.alpha && image.pixels == check.pixels,
            "WebP-Pixelprüfung fehlgeschlagen"
        );
    } else {
        let alpha_matches = image.pixels[3..]
            .iter()
            .step_by(4)
            .eq(check.pixels[3..].iter().step_by(4));
        ensure!(
            check.source_is_vp8 && alpha_matches,
            "WebP-Prüfung von Modus oder Alpha fehlgeschlagen"
        );
    }
    Ok(())
}
