use anyhow::{Context, Result, ensure};
use fast_image_resize::images::Image;
use std::ops::Range;

/// Keep the original TIFF layout so that offsets in private camera fields stay valid.
pub(crate) struct Exif {
    bytes: Vec<u8>,
    little: bool,
    primary: Range<usize>,
    pub orientation: Option<u8>,
}

impl Exif {
    pub fn parse(bytes: Vec<u8>) -> Result<Self> {
        let header = bytes.get(..8).context("EXIF-TIFF-Kopf abgeschnitten")?;
        let little = match &header[..4] {
            b"II\x2a\0" => true,
            b"MM\0\x2a" => false,
            _ => anyhow::bail!("Ungültiger EXIF-TIFF-Kopf"),
        };
        let mut exif = Self {
            bytes,
            little,
            primary: 0..0,
            orientation: None,
        };
        exif.primary = exif.directory(exif.long(4))?;
        for entry in exif.primary.clone().step_by(12) {
            if exif.short(entry) == 0x0112 {
                ensure!(
                    exif.orientation.is_none(),
                    "Doppelte EXIF-Ausrichtung in IFD0"
                );
                ensure!(
                    exif.short(entry + 2) == 3 && exif.long(entry + 4) == 1,
                    "EXIF-Ausrichtung erfordert einen einzelnen SHORT-Wert"
                );
                let value = exif.short(entry + 8);
                ensure!(
                    (1..=8).contains(&value),
                    "Ungültige EXIF-Ausrichtung {value}"
                );
                exif.orientation = Some(value as u8);
            }
        }
        Ok(exif)
    }

    fn directory(&self, offset: u32) -> Result<Range<usize>> {
        let offset = offset as usize;
        ensure!(
            offset >= 8 && offset <= self.bytes.len() - 2,
            "Ungültiger EXIF-Verzeichnisoffset"
        );
        let start = offset + 2;
        let end = start + usize::from(self.short(offset)) * 12;
        ensure!(
            end + 4 <= self.bytes.len(),
            "EXIF-Verzeichnis abgeschnitten"
        );
        Ok(start..end)
    }

    // All offsets below refer to the checked TIFF header or complete directory entries.
    fn short(&self, pos: usize) -> u16 {
        let bytes = self.bytes[pos..pos + 2].try_into().unwrap();
        if self.little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        }
    }

    fn long(&self, pos: usize) -> u32 {
        let bytes = self.bytes[pos..pos + 4].try_into().unwrap();
        if self.little {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        }
    }

    fn set_value(&self, output: &mut [u8], entry: usize, value: u32) -> Result<()> {
        ensure!(
            self.long(entry + 4) == 1,
            "Ungültige EXIF-Feldanzahl für ein Bildmaß"
        );
        let dst = &mut output[entry + 8..entry + 12];
        match self.short(entry + 2) {
            3 => {
                let v = u16::try_from(value)?;
                dst[..2].copy_from_slice(&if self.little {
                    v.to_le_bytes()
                } else {
                    v.to_be_bytes()
                });
            }
            4 => dst.copy_from_slice(&if self.little {
                value.to_le_bytes()
            } else {
                value.to_be_bytes()
            }),
            _ => anyhow::bail!("Ungültiger EXIF-Feldtyp für ein Bildmaß"),
        }
        Ok(())
    }

    pub fn has_embedded_xmp(&self) -> bool {
        self.primary
            .clone()
            .step_by(12)
            .any(|entry| self.short(entry) == 700)
    }

    pub fn normalized(&self, width: u32, height: u32) -> Result<Vec<u8>> {
        let mut out = self.bytes.clone();
        let mut sub_ifd = None;
        for entry in self.primary.clone().step_by(12) {
            match self.short(entry) {
                0x0112 => self.set_value(&mut out, entry, 1)?,
                0x0100 => self.set_value(&mut out, entry, width)?,
                0x0101 => self.set_value(&mut out, entry, height)?,
                0x8769 => {
                    ensure!(
                        sub_ifd.is_none()
                            && self.short(entry + 2) == 4
                            && self.long(entry + 4) == 1,
                        "Ungültiger EXIF-Unterverzeichniszeiger"
                    );
                    let sub = self.directory(self.long(entry + 8))?;
                    ensure!(
                        sub.end + 4 <= self.primary.start - 2
                            || self.primary.end + 4 <= sub.start - 2,
                        "Überlappende EXIF-Verzeichnisse"
                    );
                    sub_ifd = Some(sub);
                }
                _ => {}
            }
        }
        if let Some(sub) = sub_ifd {
            for entry in sub.step_by(12) {
                match self.short(entry) {
                    0xa002 => self.set_value(&mut out, entry, width)?,
                    0xa003 => self.set_value(&mut out, entry, height)?,
                    _ => {}
                }
            }
        }
        // The original thumbnail may describe a different crop. Unlink IFD1 without moving private data.
        out[self.primary.end..self.primary.end + 4].fill(0);
        Ok(out)
    }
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
