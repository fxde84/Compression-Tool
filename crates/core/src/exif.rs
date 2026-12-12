use anyhow::{Context, Result, ensure};
use fast_image_resize::images::Image;
use std::collections::HashSet;
use std::ops::Range;

struct EmbeddedXmp {
    entry: usize,
    data: Range<usize>,
}

#[cfg(test)]
mod copyright_tests {
    use super::*;

    fn entry(bytes: &mut [u8], pos: usize, tag: u16, kind: u16, count: u32, value: u32) {
        bytes[pos..pos + 2].copy_from_slice(&tag.to_le_bytes());
        bytes[pos + 2..pos + 4].copy_from_slice(&kind.to_le_bytes());
        bytes[pos + 4..pos + 8].copy_from_slice(&count.to_le_bytes());
        bytes[pos + 8..pos + 12].copy_from_slice(&value.to_le_bytes());
    }

    #[test]
    fn unicode_copyright_preserves_camera_and_thumbnail_offsets() -> Result<()> {
        let mut raw = vec![0; 168];
        raw[..8].copy_from_slice(b"II\x2a\0\x08\0\0\0");
        raw[8..10].copy_from_slice(&3u16.to_le_bytes());
        entry(&mut raw, 10, 0x010e, 2, 6, 112);
        entry(&mut raw, 22, 0x0112, 3, 1, 6);
        entry(&mut raw, 34, 0x8769, 4, 1, 64);
        raw[46..50].copy_from_slice(&144u32.to_le_bytes());
        raw[64..66].copy_from_slice(&2u16.to_le_bytes());
        entry(&mut raw, 66, 0x9003, 2, 20, 120);
        entry(&mut raw, 78, 0x927c, 7, 8, 160);
        raw[112..118].copy_from_slice(b"Title\0");
        raw[120..140].copy_from_slice(b"2026:11:30 17:20:22\0");
        raw[160..].copy_from_slice(b"MAKER\x70\0\0");
        let output = Exif::parse(&raw)?.with_copyright("© Müller", None)?;
        assert_eq!(&output[..4], &raw[..4]);
        assert_eq!(&output[8..raw.len()], &raw[8..]);
        let edited = Exif::parse(&output)?;
        assert_eq!(edited.title()?.as_deref(), Some("Title"));
        assert_eq!(edited.capture()?.as_deref(), Some("2026:11:30 17:20:22"));
        assert_eq!(edited.orientation, Some(6));
        assert_eq!(edited.long(edited.primary.end), 144);
        let field = edited.entry(edited.primary.clone(), 0x8298)?.unwrap();
        assert_eq!(edited.short(field + 2), 129);
        assert_eq!(edited.copyright()?.as_deref(), Some("© Müller"));
        Ok(())
    }

    #[test]
    fn big_endian_inline_and_existing_copyright() -> Result<()> {
        let raw = b"MM\0\x2a\0\0\0\x08\0\0\0\0\0\0";
        let first = Exif::parse(raw)?.with_copyright("©", None)?;
        let exif = Exif::parse(first)?;
        assert_eq!(exif.copyright()?.as_deref(), Some("©"));
        let edited = Exif::parse(exif.with_copyright("XY", None)?)?;
        let field = edited.entry(edited.primary.clone(), 0x8298)?.unwrap();
        assert_eq!(edited.short(field + 2), 2);
        assert_eq!(edited.long(field + 4), 3);
        assert_eq!(edited.copyright()?.as_deref(), Some("XY"));
        Ok(())
    }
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

    pub fn copyright(&self) -> Result<Option<String>> {
        let Some(entry) = self.entry(self.primary.clone(), 0x8298)? else {
            return Ok(None);
        };
        let kind = self.short(entry + 2);
        ensure!(
            matches!(kind, 2 | 129),
            "EXIF-Copyright erfordert ASCII oder UTF-8"
        );
        let bytes = &self.bytes.as_ref()[self.value_range(entry, self.long(entry + 4) as usize)?];
        let mut parts = Vec::new();
        for value in bytes.split(|&v| v == 0).filter(|v| !v.is_empty()) {
            let text = match std::str::from_utf8(value) {
                Ok(text) => text.to_owned(),
                // Older cameras and editors also used Latin-1 for TIFF ASCII.
                Err(_) if kind == 2 && !value.iter().any(|b| (0x80..0xa0).contains(b)) => {
                    value.iter().copied().map(char::from).collect()
                }
                Err(_) => anyhow::bail!("Unbekannte Zeichenkodierung im EXIF-Copyright"),
            };
            if !text.trim().is_empty() {
                parts.push(text);
            }
        }
        ensure!(
            parts.len() <= 2,
            "Mehrdeutige mehrteilige EXIF-Copyright-Angabe"
        );
        Ok((!parts.is_empty()).then(|| parts.join(" / ")))
    }

    /// Append the new values and IFD0, retaining every original TIFF offset (including
    /// unknown MakerNote internals and the original thumbnail chain).
    pub fn with_copyright(&self, value: &str, updated_xmp: Option<&[u8]>) -> Result<Vec<u8>> {
        let mut bytes = value.as_bytes().to_vec();
        bytes.push(0);
        self.with_entries(
            &[(0x8298, if value.is_ascii() { 2 } else { 129 }, bytes)],
            updated_xmp,
        )
    }

    pub(crate) fn with_entries(
        &self,
        replacements: &[(u16, u16, Vec<u8>)],
        updated_xmp: Option<&[u8]>,
    ) -> Result<Vec<u8>> {
        let endian16 = |n: u16| {
            if self.little {
                n.to_le_bytes()
            } else {
                n.to_be_bytes()
            }
        };
        let endian32 = |n: u32| {
            if self.little {
                n.to_le_bytes()
            } else {
                n.to_be_bytes()
            }
        };
        let old = self.bytes.as_ref();
        let mut out = old.to_vec();
        let mut new_entry = |tag: u16, kind: u16, data: &[u8]| -> Result<[u8; 12]> {
            let mut field = [0; 12];
            field[..2].copy_from_slice(&endian16(tag));
            field[2..4].copy_from_slice(&endian16(kind));
            field[4..8].copy_from_slice(&endian32(u32::try_from(data.len())?));
            if data.len() > 4 {
                if out.len() % 2 != 0 {
                    out.push(0);
                }
                field[8..].copy_from_slice(&endian32(u32::try_from(out.len())?));
                out.extend_from_slice(data);
            } else {
                field[8..8 + data.len()].copy_from_slice(data);
            }
            Ok(field)
        };
        let mut entries = Vec::<(u16, [u8; 12])>::new();
        for pos in self.primary.clone().step_by(12) {
            let tag = self.short(pos);
            if !replacements.iter().any(|entry| entry.0 == tag) {
                let entry = if let (700, Some(xmp)) = (tag, updated_xmp) {
                    new_entry(tag, self.short(pos + 2), xmp)?
                } else {
                    old[pos..pos + 12].try_into()?
                };
                entries.push((tag, entry));
            }
        }
        for (tag, kind, data) in replacements {
            if !data.is_empty() {
                entries.push((*tag, new_entry(*tag, *kind, data)?));
            }
        }
        entries.sort_by_key(|(tag, _)| *tag);
        if out.len() % 2 != 0 {
            out.push(0);
        }
        let offset = endian32(u32::try_from(out.len())?);
        out[4..8].copy_from_slice(&offset);
        out.extend_from_slice(&endian16(
            u16::try_from(entries.len()).context("EXIF-Hauptverzeichnis ist voll")?,
        ));
        for (_, entry) in entries {
            out.extend_from_slice(&entry);
        }
        out.extend_from_slice(&old[self.primary.end..self.primary.end + 4]);
        Ok(out)
    }

    fn entry(&self, dir: Range<usize>, tag: u16) -> Result<Option<usize>> {
        let mut entries = dir.step_by(12).filter(|&e| self.short(e) == tag);
        let first = entries.next();
        ensure!(entries.next().is_none(), "Doppeltes EXIF-Feld {tag:#06x}");
        Ok(first)
    }

    pub(crate) fn editable_text(&self, tag: u16) -> Result<Option<String>> {
        self.name_text(self.primary.clone(), tag)
    }

    fn name_text(&self, dir: Range<usize>, tag: u16) -> Result<Option<String>> {
        let Some(e) = self.entry(dir, tag)? else {
            return Ok(None);
        };
        let xp_title = (0x9c9b..=0x9c9f).contains(&tag);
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
                    1 | 2 | 6 | 7 | 129 => 1,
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
