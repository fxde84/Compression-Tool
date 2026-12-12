mod iptc;

use crate::xmp::jpeg::{self as xmp_jpeg, Chunks, EXTENDED_ID, STANDARD_ID};
use crate::{Candidate, Metadata, Preset, png_image::MAX_BYTES};
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::ops::Range;
use turbojpeg::{Colorspace, Transform};

pub struct Fingerprint {
    pub width: u32,
    pub height: u32,
    pub colorspace: Colorspace,
    progressive: bool,
    metadata: [u8; 32],
    coefficients: [u8; 32],
}

struct Markers {
    hash: [u8; 32],
    metadata: Metadata,
    extended: Option<Vec<u8>>,
    exif_segment: Option<Range<usize>>,
    xmp_segment: Option<Range<usize>>,
    insert_exif: usize,
    iptc_copyright: Option<String>,
    app13: Vec<Range<usize>>,
}

// Read marker boundaries even between progressive scans. A byte-stuffed FF or
// restart marker inside entropy data does not introduce a metadata segment.
#[derive(Clone, Copy, PartialEq)]
enum MarkerUse {
    Fingerprint,
    Naming,
    Copyright,
    Resize,
}

fn scan_markers(data: &[u8], purpose: MarkerUse) -> Result<Markers> {
    let mut rest = data
        .strip_prefix(&[0xff, 0xd8])
        .context("JPEG-Signatur fehlt")?;
    let mut hash = Sha256::new();
    let mut frame = false;
    let mut scans = 0;
    let mut entropy = false;
    let mut icc_parts = Vec::new();
    let mut metadata = Metadata::default();
    let mut chunks = None;
    let mut exif_segment = None;
    let mut xmp_segment = None;
    let mut insert_exif = 2;
    let mut iptc_copyright = None;
    let mut app13 = Vec::new();
    loop {
        if entropy {
            let offset = rest
                .iter()
                .position(|&b| b == 0xff)
                .context("JPEG-Ende fehlt")?;
            rest = &rest[offset..];
        }
        ensure!(rest.first() == Some(&0xff), "Ungültiger JPEG-Marker");
        let marker = rest
            .iter()
            .position(|&b| b != 0xff)
            .context("JPEG-Marker abgeschnitten")?;
        let code = rest[marker];
        rest = &rest[marker + 1..];
        if entropy && matches!(code, 0x00 | 0xd0..=0xd7) {
            continue;
        }
        entropy = false;
        if code == 0xd9 {
            ensure!(
                frame && scans > 0 && rest.is_empty(),
                "Unvollständiges JPEG oder zusätzliche Daten nach dem Bildende"
            );
            if !icc_parts.is_empty() {
                let parts = icc_parts
                    .into_iter()
                    .collect::<Option<Vec<&[u8]>>>()
                    .context("Unvollständige JPEG-ICC-Segmente")?;
                metadata.icc = Some(parts.concat());
            }
            return Ok(Markers {
                hash: hash.finalize().into(),
                metadata,
                extended: chunks.map(Chunks::finish).transpose()?,
                exif_segment,
                xmp_segment,
                insert_exif,
                iptc_copyright,
                app13,
            });
        }
        let length = usize::from(u16::from_be_bytes(
            rest.get(..2).context("JPEG-Segment fehlt")?.try_into()?,
        ));
        ensure!(
            length >= 2 && length <= rest.len(),
            "JPEG-Segment abgeschnitten"
        );
        let (segment, next) = rest.split_at(length);
        rest = next;
        let body = &segment[2..];
        let end = data.len() - rest.len();
        let range = end - length - 2..end;
        if range.start == 2 && code == 0xe0 {
            insert_exif = end;
        }
        match code {
            0xc0..=0xc2 => {
                ensure!(
                    !frame && body.len() >= 6 && body[0] == 8,
                    "Nur Einzelbilder mit 8-Bit-DCT werden unterstützt"
                );
                let channels = usize::from(body[5]);
                ensure!(
                    matches!(channels, 1 | 3 | 4) && body.len() == 6 + 3 * channels,
                    "Ungültige JPEG-Komponenten"
                );
                let height = usize::from(u16::from_be_bytes(body[1..3].try_into()?));
                let width = usize::from(u16::from_be_bytes(body[3..5].try_into()?));
                ensure!(
                    width > 0 && height > 0 && width * height <= MAX_BYTES / channels,
                    "JPEG-Abmessungen überschreiten das Pixelpufferlimit"
                );
                hash.update(body); // includes component IDs, sampling and quantization table selectors
                frame = true;
            }
            0xe0..=0xef | 0xfe => {
                if purpose == MarkerUse::Copyright && code == 0xed {
                    if let Some(value) = iptc::copyright(body)? {
                        ensure!(
                            iptc_copyright.as_ref().is_none_or(|old| *old == value),
                            "Widersprüchliche IPTC-Copyright-Vermerke in JPEG-APP13"
                        );
                        iptc_copyright = Some(value);
                    }
                    app13.push(range.clone());
                }
                if purpose == MarkerUse::Resize
                    && code == 0xe2
                    && body.starts_with(b"ICC_PROFILE\0")
                {
                    ensure!(body.len() > 14, "Leeres JPEG-ICC-Segment");
                    let (index, count) = (usize::from(body[12]), usize::from(body[13]));
                    ensure!(
                        index > 0 && index <= count,
                        "Ungültiger JPEG-ICC-Segmentindex"
                    );
                    if icc_parts.is_empty() {
                        icc_parts.resize(count, None);
                    }
                    ensure!(
                        count == icc_parts.len()
                            && icc_parts[index - 1].replace(&body[14..]).is_none(),
                        "Doppelte oder widersprüchliche JPEG-ICC-Segmente"
                    );
                } else if purpose != MarkerUse::Fingerprint
                    && code == 0xe1
                    && body.starts_with(b"Exif\0\0")
                {
                    metadata.read_exif(&body[6..])?;
                    exif_segment = Some(range);
                } else if purpose != MarkerUse::Fingerprint
                    && code == 0xe1
                    && body.starts_with(STANDARD_ID)
                {
                    ensure!(metadata.xmp.is_none(), "Mehrere JPEG-XMP-Segmente");
                    metadata.xmp = Some(body[STANDARD_ID.len()..].to_vec());
                    xmp_segment = Some(range);
                } else if purpose != MarkerUse::Fingerprint
                    && code == 0xe1
                    && body.starts_with(EXTENDED_ID)
                {
                    Chunks::add(&mut chunks, &body[EXTENDED_ID.len()..])?;
                } else if purpose == MarkerUse::Resize {
                    ensure!(
                        (code == 0xe0
                            && body.starts_with(b"JFIF\0")
                            && body.len() == 14
                            && body[12..] == [0, 0])
                            || (code == 0xee && body.starts_with(b"Adobe") && body.len() == 12),
                        "Größenänderung unterstützt das JPEG-Metadatensegment FF{code:02X} noch nicht"
                    );
                }
                ensure!(
                    !(code == 0xe2 && body.starts_with(b"MPF\0")),
                    "Mehrbild-JPEG wird nicht unterstützt"
                );
                ensure!(
                    !(code == 0xeb && body.starts_with(b"JP")),
                    "JPEG mit JUMBF-Container wird nicht unterstützt"
                );
                hash.update([code]);
                hash.update(segment);
            }
            0xda => {
                ensure!(frame && scans < 100, "Ungültige oder zu viele JPEG-Scans");
                scans += 1;
                entropy = true;
            }
            0xc4 | 0xdb | 0xdd => {} // Huffman tables, quantization tables, restart interval
            _ => bail!("Nicht unterstützter JPEG-Marker FF{code:02X}"),
        }
    }
}

fn transcode(data: &[u8], progressive: bool, copy_metadata: bool) -> Result<turbojpeg::OwnedBuf> {
    let mut transform = Transform::default();
    transform.optimize = true;
    transform.progressive = progressive;
    transform.copy_none = !copy_metadata;
    Ok(turbojpeg::transform(&transform, data)?)
}

pub fn archive_header(data: &[u8]) -> Result<turbojpeg::DecompressHeader> {
    scan_markers(data, MarkerUse::Fingerprint)?;
    Ok(turbojpeg::read_header(data)?)
}

pub fn inspect(data: &[u8]) -> Result<Fingerprint> {
    let metadata = scan_markers(data, MarkerUse::Fingerprint)?.hash;
    let header = turbojpeg::read_header(data)?;
    // A fixed sequential, optimized serialization gives the same byte stream
    // for the same quantized blocks, quantization tables and component layout.
    let normalized = transcode(data, false, false)?;
    Ok(Fingerprint {
        width: header.width.try_into()?,
        height: header.height.try_into()?,
        colorspace: header.colorspace,
        progressive: header.is_progressive,
        metadata,
        coefficients: Sha256::digest(&*normalized).into(),
    })
}

fn marker_metadata(markers: Markers) -> Result<Metadata> {
    let mut metadata = markers.metadata;
    if let Some(ext) = markers.extended {
        let standard = metadata
            .xmp
            .as_deref()
            .context("Extended XMP ohne Standard-XMP")?;
        metadata.xmp = Some(xmp_jpeg::merge(standard, ext)?);
    }
    Ok(metadata)
}

pub fn naming_metadata(data: &[u8]) -> Result<Metadata> {
    marker_metadata(scan_markers(data, MarkerUse::Naming)?)
}

pub(crate) fn copyright_metadata(data: &[u8]) -> Result<(Metadata, Option<String>)> {
    let mut markers = scan_markers(data, MarkerUse::Copyright)?;
    let legacy = markers.iptc_copyright.take();
    Ok((marker_metadata(markers)?, legacy))
}

pub(crate) fn copyright_app1_markers(
    exif: &[u8],
    xmp: Option<&[u8]>,
) -> Result<(Vec<u8>, Option<Vec<u8>>)> {
    let mut exif_segment = Vec::new();
    xmp_jpeg::app1(&mut exif_segment, EXIF_ID, &[], exif)
        .context("EXIF-Copyright passt nicht in JPEG-APP1")?;
    let xmp_segment = xmp
        .map(|packet| {
            let mut segment = Vec::new();
            xmp_jpeg::app1(&mut segment, STANDARD_ID, &[], packet)
                .context("Geändertes XMP-Copyright passt nicht in JPEG-APP1")?;
            Ok::<_, anyhow::Error>(segment)
        })
        .transpose()?;
    Ok((exif_segment, xmp_segment))
}

pub(crate) fn copyright_segments(
    data: &[u8],
    exif: &[u8],
    xmp: Option<&[u8]>,
    notice: Option<&str>,
    xmp_has_iptc_digest: bool,
) -> Result<Vec<(Range<usize>, Vec<u8>)>> {
    let markers = scan_markers(data, MarkerUse::Copyright)?;
    let existing_exif = markers.exif_segment.is_some();
    let exif_range = markers
        .exif_segment
        .unwrap_or(markers.insert_exif..markers.insert_exif);
    let (exif_segment, xmp_segment) = copyright_app1_markers(exif, xmp)?;
    let mut changes = vec![(exif_range.clone(), exif_segment)];
    if let Some(segment) = xmp_segment {
        ensure!(
            markers.extended.is_none(),
            "Copyright-Ersetzung in JPEG mit Extended XMP wird noch nicht unterstützt"
        );
        // A newly created XMP follows the EXIF marker, including when both are new.
        // Private camera offsets from the start of the JPEG therefore stay valid.
        let range = markers
            .xmp_segment
            .unwrap_or(exif_range.end..exif_range.end);
        ensure!(
            !existing_exif || range.start > exif_range.start || range.len() == segment.len(),
            "XMP vor dem EXIF-Segment würde die Position der Kamerametadaten verändern"
        );
        changes.push((range, segment));
    }
    let mut iim_changed = false;
    let mut separate_digest = false;
    for range in markers.app13 {
        let original = &data[range.start + 4..range.end];
        let Some(notice) = notice else { break };
        let Some(body) = iptc::replace_copyright(original, notice)? else {
            separate_digest |= iptc::has_digest(original)?;
            continue;
        };
        iim_changed = true;
        let size = u16::try_from(body.len() + 2)
            .context("Geändertes IPTC-Copyright passt nicht in JPEG-APP13")?;
        let mut segment = vec![0xff, 0xed];
        segment.extend_from_slice(&size.to_be_bytes());
        segment.extend_from_slice(&body);
        ensure!(
            !existing_exif || range.start > exif_range.start || range.len() == segment.len(),
            "IPTC vor dem EXIF-Segment würde die Position der Kamerametadaten verändern"
        );
        changes.push((range, segment));
    }
    ensure!(
        !iim_changed || (!xmp_has_iptc_digest && !separate_digest),
        "IPTC-Ersetzung würde einen separaten Prüfsummenverweis in XMP oder APP13 ungültig machen"
    );
    changes.sort_by_key(|(r, _)| (r.start, r.end));
    Ok(changes)
}

pub(crate) fn with_copyright_metadata(
    data: &[u8],
    exif: &[u8],
    xmp: Option<&[u8]>,
    notice: Option<&str>,
    xmp_has_iptc_digest: bool,
) -> Result<Vec<u8>> {
    let changes = copyright_segments(data, exif, xmp, notice, xmp_has_iptc_digest)?;
    let mut out = Vec::with_capacity(data.len());
    let mut pos = 0;
    for (range, new) in changes {
        out.extend_from_slice(&data[pos..range.start]);
        out.extend_from_slice(&new);
        pos = range.end;
    }
    out.extend_from_slice(&data[pos..]);
    Ok(out)
}

pub fn for_resize(data: &[u8]) -> Result<(crate::resize::Raster, Metadata)> {
    let metadata = marker_metadata(scan_markers(data, MarkerUse::Resize)?)?;
    let header = turbojpeg::read_header(data)?;
    let (width, height) = (header.width.try_into()?, header.height.try_into()?);
    crate::resize::check_dimensions(width, height, fast_image_resize::PixelType::U8x4)?;
    ensure!(
        matches!(
            header.colorspace,
            Colorspace::Gray | Colorspace::RGB | Colorspace::YCbCr
        ),
        "Größenänderung unterstützt nur RGB-, YCbCr- und Graustufen-JPEGs"
    );
    let image = turbojpeg::decompress(data, turbojpeg::PixelFormat::RGBA)?;
    let mut raster = crate::resize::Raster::from_rgba8(crate::webp_image::Image {
        width,
        height,
        alpha: false,
        pixels: image.pixels,
        metadata: Default::default(),
        source_is_vp8: false,
    })?;
    if metadata.icc.is_some() && header.colorspace == Colorspace::Gray {
        raster.color = png::ColorType::Grayscale;
    }
    Ok((raster, metadata))
}

pub const MAX_AXIS: u32 = 65_500;
const ICC_PART_BYTES: usize = u16::MAX as usize - 2 - 14;
pub const MAX_ICC_BYTES: usize = ICC_PART_BYTES * 255;
const EXIF_ID: &[u8] = b"Exif\0\0";

pub fn check_app1_sizes(metadata: &Metadata) -> Result<()> {
    ensure!(
        metadata
            .exif
            .as_ref()
            .is_none_or(|v| v.len() <= u16::MAX as usize - 2 - EXIF_ID.len()),
        "EXIF-Paket ist zu groß für JPEG-APP1"
    );
    if let Some(xmp) = &metadata.xmp {
        xmp_jpeg::package(xmp)?;
    }
    Ok(())
}

pub fn encode_resized(
    image: &crate::webp_image::Image,
    quality: u8,
    preset: Preset,
    icc: Option<&crate::icc::IccProfile>,
    metadata: &Metadata,
) -> Result<Vec<u8>> {
    let mut compressor = turbojpeg::Compressor::new()?;
    compressor.set_quality(i32::from(quality))?;
    let gray = icc.is_some_and(|profile| profile.is_gray());
    let subsamp = if gray {
        turbojpeg::Subsamp::Gray
    } else {
        turbojpeg::Subsamp::None
    };
    compressor.set_subsamp(subsamp)?;
    let thorough = preset == Preset::Thorough;
    compressor.set_optimize(thorough)?;
    compressor.set_progressive(thorough)?;
    let (width, height) = (image.width as usize, image.height as usize);
    let gray_pixels;
    let (samples, pitch, format) = if gray {
        gray_pixels = image
            .pixels
            .chunks_exact(4)
            .map(|p| p[0])
            .collect::<Vec<_>>();
        (gray_pixels.as_slice(), width, turbojpeg::PixelFormat::GRAY)
    } else {
        (
            image.pixels.as_slice(),
            width * 4,
            turbojpeg::PixelFormat::RGBX,
        )
    };
    let input = turbojpeg::Image {
        pixels: samples,
        width,
        height,
        pitch,
        format,
    };
    let encoded = compressor.compress_to_owned(input)?;
    let encoded = if icc.is_some() || metadata.exif.is_some() || metadata.xmp.is_some() {
        // Keep the encoder's leading APP0/JFIF marker directly after SOI.
        let offset = if encoded.get(2..4) == Some(&[0xff, 0xe0]) {
            4 + usize::from(u16::from_be_bytes(encoded[4..6].try_into()?))
        } else {
            2
        };
        let mut bytes = encoded[..offset].to_vec();
        if let Some(data) = &metadata.exif {
            xmp_jpeg::app1(&mut bytes, EXIF_ID, &[], data)?;
        }
        let packets = metadata.xmp.as_deref().map(xmp_jpeg::package).transpose()?;
        if let Some(p) = &packets {
            p.write(&mut bytes)?;
        }
        if let Some(icc) = icc {
            let count = u8::try_from(icc.bytes.len().div_ceil(ICC_PART_BYTES))
                .context("ICC-Profil für JPEG zu groß")?;
            for (i, part) in icc.bytes.chunks(ICC_PART_BYTES).enumerate() {
                bytes.extend_from_slice(&[0xff, 0xe2]);
                bytes.extend_from_slice(&((part.len() + 16) as u16).to_be_bytes());
                bytes.extend_from_slice(b"ICC_PROFILE\0");
                bytes.extend_from_slice(&[i as u8 + 1, count]);
                bytes.extend_from_slice(part);
            }
        }
        bytes.extend_from_slice(&encoded[offset..]);
        let actual = scan_markers(&bytes, MarkerUse::Resize)?;
        ensure!(
            actual.metadata.icc.as_ref() == icc.map(|p| &p.bytes)
                && actual.metadata.exif == metadata.exif
                && actual.metadata.xmp.as_deref() == packets.as_ref().map(|p| p.standard.as_ref())
                && actual.extended.as_deref()
                    == packets.as_ref().and_then(|p| p.extended.as_deref()),
            "JPEG-Prüfung von ICC, EXIF oder XMP fehlgeschlagen"
        );
        bytes
    } else {
        encoded.to_vec()
    };
    let header = turbojpeg::read_header(&encoded)?;
    ensure!(
        (header.width, header.height) == (width, height)
            && header.is_progressive == thorough
            && header.subsamp == subsamp,
        "JPEG-Prüfung von Abmessungen oder Kodiermodus fehlgeschlagen"
    );
    turbojpeg::decompress(&encoded, turbojpeg::PixelFormat::RGB)?;
    Ok(encoded)
}

pub fn optimize(data: &[u8], reference: &Fingerprint, preset: Preset) -> Result<Candidate> {
    let mut best = Candidate::Original("no_savings");
    let mut best_len = data.len();
    let modes = [reference.progressive, !reference.progressive];
    let count = if preset == Preset::Thorough { 2 } else { 1 };
    for &progressive in &modes[..count] {
        let output = transcode(data, progressive, true)?;
        if output.len() >= best_len {
            continue;
        }
        let actual = inspect(&output)?;
        if actual.metadata == reference.metadata
            && actual.colorspace == reference.colorspace
            && actual.coefficients == reference.coefficients
        {
            best_len = output.len();
            best = Candidate::Smaller(output.to_vec());
        } else if matches!(best, Candidate::Original(_)) {
            best = Candidate::Original("properties_changed");
        }
    }
    Ok(best)
}
