use anyhow::{Context, Result, ensure};
use fast_image_resize::images::Image;

/// Read only the primary image directory. A thumbnail can have its own orientation.
pub(crate) fn orientation(tiff: &[u8]) -> Result<u8> {
    let header = tiff.get(..8).context("EXIF-TIFF-Kopf abgeschnitten")?;
    let little = match &header[..4] {
        b"II\x2a\0" => true,
        b"MM\0\x2a" => false,
        _ => anyhow::bail!("Ungültiger EXIF-TIFF-Kopf"),
    };
    let short = |bytes: &[u8]| {
        let pair = [bytes[0], bytes[1]];
        if little {
            u16::from_le_bytes(pair)
        } else {
            u16::from_be_bytes(pair)
        }
    };
    let long = |bytes: &[u8]| {
        let word = [bytes[0], bytes[1], bytes[2], bytes[3]];
        if little {
            u32::from_le_bytes(word)
        } else {
            u32::from_be_bytes(word)
        }
    };
    let offset = long(&header[4..]) as usize;
    ensure!(offset >= 8, "Ungültiger EXIF-IFD0-Offset");
    let directory = tiff.get(offset..).context("EXIF-IFD0 fehlt")?;
    let count = short(directory.get(..2).context("EXIF-IFD0 abgeschnitten")?) as usize;
    let end = 2 + count * 12;
    ensure!(directory.len() >= end + 4, "EXIF-IFD0 abgeschnitten");
    let mut orientation = None;
    for entry in directory[2..end].chunks_exact(12) {
        if short(entry) == 0x0112 {
            ensure!(orientation.is_none(), "Doppelte EXIF-Ausrichtung in IFD0");
            ensure!(
                short(&entry[2..]) == 3 && long(&entry[4..]) == 1,
                "EXIF-Ausrichtung erfordert einen einzelnen SHORT-Wert"
            );
            let value = short(&entry[8..]);
            ensure!(
                (1..=8).contains(&value),
                "Ungültige EXIF-Ausrichtung {value}"
            );
            orientation = Some(value as u8);
        }
    }
    Ok(orientation.unwrap_or(1))
}

/// Copy whole native pixels (RGBA8 or RGBA16), including hidden color and alpha.
pub(crate) fn orient(input: Image<'static>, orientation: u8) -> Image<'static> {
    if orientation == 1 {
        return input;
    }
    let (width, height) = (input.width(), input.height());
    let (out_w, out_h) = if orientation >= 5 {
        (height, width)
    } else {
        (width, height)
    };
    let mut output = Image::new(out_w, out_h, input.pixel_type());
    let bytes = input.pixel_type().size();
    let source = input.buffer();
    for (y, row) in output
        .buffer_mut()
        .chunks_exact_mut(out_w as usize * bytes)
        .enumerate()
    {
        for (x, pixel) in row.chunks_exact_mut(bytes).enumerate() {
            let (w, h) = (width as usize, height as usize);
            let (sx, sy) = match orientation {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                8 => (w - 1 - y, x),
                _ => unreachable!("validated TIFF orientation"),
            };
            let start = (sy * w + sx) * bytes;
            pixel.copy_from_slice(&source[start..start + bytes]);
        }
    }
    output
}
