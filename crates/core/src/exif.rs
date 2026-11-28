use anyhow::{Context, Result, ensure};
use fast_image_resize::images::Image;
use std::collections::HashSet;
use std::ops::Range;

struct EmbeddedXmp {
    entry: usize,
    data: Range<usize>,
}

fn overlaps(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

/// Keep the original TIFF layout so that offsets in private camera fields stay valid.
pub(crate) struct Exif<B = Vec<u8>> {
    bytes: B,
    little: bool,
    primary: Range<usize>,
    xmp: Option<EmbeddedXmp>,
    pub orientation: Option<u8>,
}

impl<B: AsRef<[u8]>> Exif<B> {
    pub fn parse(bytes: B) -> Result<Self> {
        let header = bytes
            .as_ref()
            .get(..8)
            .context("EXIF-TIFF-Kopf abgeschnitten")?;
        let little = match &header[..4] {
            b"II\x2a\0" => true,
            b"MM\0\x2a" => false,
            _ => anyhow::bail!("Ungültiger EXIF-TIFF-Kopf"),
        };
        let mut exif = Self {
            bytes,
            little,
            primary: 0..0,
            xmp: None,
            orientation: None,
        };
        exif.primary = exif.directory(exif.long(4))?;
        for entry in exif.primary.clone().step_by(12) {
            if exif.short(entry) == 700 {
                ensure!(exif.xmp.is_none(), "Doppelter EXIF-Tag 700 für XMP");
                ensure!(
                    matches!(exif.short(entry + 2), 1 | 7),
                    "XMP in EXIF-Tag 700 erfordert BYTE oder UNDEFINED"
                );
                let size = exif.long(entry + 4) as usize;
                ensure!(
                    (1..=crate::xmp::MAX_BYTES).contains(&size),
                    "XMP in EXIF-Tag 700 muss zwischen 1 Byte und 8 MiB enthalten"
                );
                let data = exif
                    .value_range(entry, size)
                    .context("Ungültiger Datenbereich für XMP in EXIF-Tag 700")?;
                ensure!(
                    size <= 4 || !overlaps(&data, &(exif.primary.start - 2..exif.primary.end + 4)),
                    "XMP überlappt das EXIF-Hauptverzeichnis"
                );
                exif.xmp = Some(EmbeddedXmp { entry, data });
            }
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
            offset >= 8 && offset <= self.bytes.as_ref().len() - 2,
            "Ungültiger EXIF-Verzeichnisoffset"
        );
        let start = offset + 2;
        let end = start + usize::from(self.short(offset)) * 12;
        ensure!(
            end + 4 <= self.bytes.as_ref().len(),
            "EXIF-Verzeichnis abgeschnitten"
        );
        Ok(start..end)
    }

    // All offsets below refer to the checked TIFF header or complete directory entries.
    fn short(&self, pos: usize) -> u16 {
        let bytes = self.bytes.as_ref()[pos..pos + 2].try_into().unwrap();
        if self.little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        }
    }

    fn long(&self, pos: usize) -> u32 {
        let bytes = self.bytes.as_ref()[pos..pos + 4].try_into().unwrap();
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

    fn value_range(&self, entry: usize, size: usize) -> Result<Range<usize>> {
        if size <= 4 {
            return Ok(entry + 8..entry + 8 + size);
        }
        let offset = self.long(entry + 8) as usize;
        ensure!(
            offset >= 8 && size <= self.bytes.as_ref().len().saturating_sub(offset),
            "Ungültiger EXIF-Datenoffset"
        );
        Ok(offset..offset + size)
    }

    pub fn embedded_xmp(&self) -> Option<&[u8]> {
        self.xmp
            .as_ref()
            .map(|xmp| &self.bytes.as_ref()[xmp.data.clone()])
    }

    fn entry(&self, dir: Range<usize>, tag: u16) -> Result<Option<usize>> {
        let mut entries = dir.step_by(12).filter(|&e| self.short(e) == tag);
        let first = entries.next();
        ensure!(entries.next().is_none(), "Doppeltes EXIF-Feld {tag:#06x}");
        Ok(first)
    }

    fn name_text(&self, dir: Range<usize>, tag: u16) -> Result<Option<String>> {
        let Some(e) = self.entry(dir, tag)? else {
            return Ok(None);
        };
        let xp_title = tag == 0x9c9b;
        ensure!(
            self.short(e + 2) == if xp_title { 1 } else { 2 },
            "Ungültiger EXIF-Texttyp für {tag:#06x}"
        );
        let data = &self.bytes.as_ref()[self.value_range(e, self.long(e + 4) as usize)?];
        let text = if xp_title {
            ensure!(data.len() % 2 == 0, "Unvollständiger UTF-16-Bildtitel");
            let units = data
                .chunks_exact(2)
                .map(|p| u16::from_le_bytes([p[0], p[1]]))
                .take_while(|&v| v != 0);
            char::decode_utf16(units)
                .collect::<std::result::Result<String, _>>()
                .context("Ungültiger UTF-16-Bildtitel")?
        } else {
            std::str::from_utf8(data.split(|&b| b == 0).next().unwrap_or_default())
                .context("Ungültiger EXIF-Text")?
                .to_owned()
        };
        let text = text.trim();
        Ok((!text.is_empty()).then(|| text.to_owned()))
    }

    pub fn title(&self) -> Result<Option<String>> {
        match self.name_text(self.primary.clone(), 0x9c9b)? {
            Some(title) => Ok(Some(title)),
            None => self.name_text(self.primary.clone(), 0x010e),
        }
    }

    pub fn capture(&self) -> Result<Option<String>> {
        if let Some(e) = self.entry(self.primary.clone(), 0x8769)? {
            ensure!(
                self.short(e + 2) == 4 && self.long(e + 4) == 1,
                "Ungültiger EXIF-Unterverzeichniszeiger"
            );
            if let Some(stamp) = self.name_text(self.directory(self.long(e + 8))?, 0x9003)? {
                return Ok(Some(stamp));
            }
        }
        // Some writers put DateTimeOriginal directly in IFD0.
        self.name_text(self.primary.clone(), 0x9003)
    }

    // Before clearing packet bytes, verify that reachable directory tables and field values
    // do not also own those bytes or point into the IFD0 table being compacted.
    fn check_xmp_layout(&self, xmp: &EmbeddedXmp) -> Result<()> {
        let primary = self.primary.start - 2..self.primary.end + 4;
        let check = |range: &Range<usize>| -> Result<()> {
            ensure!(
                !overlaps(range, &primary) && !overlaps(range, &xmp.data),
                "EXIF-Daten überlappen XMP oder das EXIF-Hauptverzeichnis"
            );
            Ok(())
        };
        let mut pending = vec![self.long(4)];
        let mut seen = HashSet::new();
        let mut budget = self.bytes.as_ref().len();
        while let Some(offset) = pending.pop() {
            if !seen.insert(offset) {
                continue;
            }
            let entries = self.directory(offset)?;
            let table = entries.start - 2..entries.end + 4;
            budget = budget
                .checked_sub(table.len())
                .context("Überlappende EXIF-Verzeichnisse")?;
            if table != primary {
                check(&table)?;
                let next = self.long(entries.end);
                if next != 0 {
                    pending.push(next);
                }
            }
            for entry in entries.step_by(12).filter(|&e| e != xmp.entry) {
                ensure!(
                    self.short(entry) != 700,
                    "Zusätzliches XMP in einem EXIF-Unterverzeichnis"
                );
                let kind = self.short(entry + 2);
                let unit = match kind {
                    1 | 2 | 6 | 7 => 1,
                    3 | 8 => 2,
                    4 | 9 | 11 | 13 => 4,
                    5 | 10 | 12 => 8,
                    _ => anyhow::bail!("Unbekannter EXIF-Feldtyp {kind} beim Trennen von XMP"),
                };
                let size = (self.long(entry + 4) as usize)
                    .checked_mul(unit)
                    .context("EXIF-Feld zu groß")?;
                let data = self.value_range(entry, size)?;
                if size > 4 {
                    check(&data)?;
                }
                if kind == 13 || matches!(self.short(entry), 330 | 34665 | 34853 | 40965) {
                    ensure!(matches!(kind, 4 | 13), "Ungültiger EXIF-Verzeichniszeiger");
                    if size > 4 {
                        budget = budget
                            .checked_sub(size)
                            .context("Zu viele EXIF-Verzeichniszeiger")?;
                    }
                    pending.extend(
                        data.step_by(4)
                            .map(|pos| self.long(pos))
                            .filter(|&p| p != 0),
                    );
                }
            }
        }
        Ok(())
    }

    pub fn normalized(&self, width: u32, height: u32) -> Result<Option<Vec<u8>>> {
        if let Some(xmp) = &self.xmp {
            if self.primary.len() == 12 {
                return Ok(None);
            }
            self.check_xmp_layout(xmp)?;
        }
        let mut out = self.bytes.as_ref().to_vec();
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
        if let Some(xmp) = &self.xmp {
            let count_pos = self.primary.start - 2;
            let count = self.short(count_pos) - 1;
            out[count_pos..self.primary.start].copy_from_slice(&if self.little {
                count.to_le_bytes()
            } else {
                count.to_be_bytes()
            });
            let end = self.primary.end + 4;
            out.copy_within(xmp.entry + 12..end, xmp.entry);
            out[end - 12..end].fill(0);
            if xmp.data.len() > 4 {
                if matches!(&out[xmp.data.end..], [] | [0]) {
                    out.truncate(xmp.data.start);
                } else {
                    out[xmp.data.clone()].fill(0);
                }
            }
        }
        Ok(Some(out))
    }
}

pub(crate) fn oriented_size(width: u32, height: u32, orientation: u8) -> (u32, u32) {
    if orientation >= 5 {
        (height, width)
    } else {
        (width, height)
    }
}

/// Copy whole native pixels (RGBA8 or RGBA16), including hidden color and alpha.
pub(crate) fn orient(input: &Image<'static>, orientation: u8) -> Image<'static> {
    if orientation == 1 {
        return input.copy();
    }
    let (width, height) = (input.width(), input.height());
    let (out_w, out_h) = oriented_size(width, height, orientation);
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
