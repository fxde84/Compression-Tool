use crate::{XmpConflict, exif::Exif, xmp};
use anyhow::{Context, Result, ensure};
use time::{Date, PrimitiveDateTime, Time, format_description::well_known::Iso8601};

/// EXIF and XMP of the original, independent of which blocks an output keeps.
pub(crate) struct Tags {
    pub exif: Option<Exif>,
    pub xmp: Option<xmp::Source>,
}

impl Tags {
    pub fn parse(exif: Option<Vec<u8>>, native_xmp: Option<Vec<u8>>) -> Result<Self> {
        let exif = exif.map(Exif::parse).transpose()?;
        let xmp = xmp::read_sources(native_xmp, exif.as_ref().and_then(Exif::embedded_xmp))?;
        Ok(Self { exif, xmp })
    }

    pub fn values(
        &self,
        bytes: &[u8],
        policy: XmpConflict,
        title: bool,
        capture: bool,
    ) -> Result<Values> {
        let mut values = Values::default();
        if title {
            values.title = self.text(("http://purl.org/dc/elements/1.1/", "title"), policy)?;
        }
        // Standalone TIFF stores IFD0 and the camera sub-IFD in the file itself.
        let mut stamp = None;
        if (title && values.title.is_none()) || capture {
            if let Some(exif) = &self.exif {
                stamp = values.read_exif(exif, title, capture)?;
            } else if crate::tiff_image::has_signature(bytes) {
                stamp = values.read_exif(&Exif::parse(bytes)?, title, capture)?;
            }
        }
        if capture {
            let (date, time) = if let Some(raw) = stamp
                .filter(|s| s != "0000:00:00 00:00:00" && !s.chars().all(|c| c == ' ' || c == ':'))
            {
                capture_exif(&raw)
                    .with_context(|| format!("Ungültiges EXIF-Aufnahmedatum {raw:?}"))?
            } else {
                let raw = match self.text(
                    ("http://ns.adobe.com/exif/1.0/", "DateTimeOriginal"),
                    policy,
                )? {
                    Some(v) => Some(v),
                    None => self.text(
                        ("http://ns.adobe.com/photoshop/1.0/", "DateCreated"),
                        policy,
                    )?,
                }
                .context("Kein Aufnahmedatum in den Bildmetadaten")?;
                capture_xmp(&raw)
                    .with_context(|| format!("Ungültiges XMP-Aufnahmedatum {raw:?}"))?
            };
            values.date = Some(date);
            values.time = time;
        }
        Ok(values)
    }

    fn text(
        &self,
        key: (&'static str, &'static str),
        policy: XmpConflict,
    ) -> Result<Option<String>> {
        self.xmp
            .as_ref()
            .map(|x| x.photo_text(key, policy))
            .transpose()
            .map(Option::flatten)
    }
}

#[derive(Default)]
pub(crate) struct Values {
    pub title: Option<String>,
    pub date: Option<Date>,
    pub time: Option<Time>,
}

impl Values {
    fn read_exif<B: AsRef<[u8]>>(
        &mut self,
        exif: &Exif<B>,
        title: bool,
        capture: bool,
    ) -> Result<Option<String>> {
        if title && self.title.is_none() {
            self.title = exif.title()?;
        }
        if capture { exif.capture() } else { Ok(None) }
    }
}

fn capture_exif(raw: &str) -> Result<(Date, Option<Time>)> {
    let bytes = raw.as_bytes();
    ensure!(
        bytes.len() == 19
            && raw.is_ascii()
            && bytes[4] == b':'
            && bytes[7] == b':'
            && bytes[10] == b' '
            && bytes[13] == b':'
            && bytes[16] == b':',
        "EXIF erwartet JJJJ:MM:TT HH:MM:SS"
    );
    let iso = format!("{}T{}", raw[..10].replace(':', "-"), &raw[11..]);
    capture_xmp(&iso)
}

fn capture_xmp(raw: &str) -> Result<(Date, Option<Time>)> {
    // Retain the camera's local wall clock, also when an XMP offset is present.
    ensure!(
        raw.len() >= 10
            && raw.as_bytes().get(4) == Some(&b'-')
            && raw.as_bytes().get(7) == Some(&b'-'),
        "Vollständiges Kalenderdatum erforderlich"
    );
    if raw.len() == 10 {
        return Ok((Date::parse(raw, &Iso8601::DEFAULT)?, None));
    }
    ensure!(
        raw.as_bytes().get(10) == Some(&b'T'),
        "Ungültige Aufnahmezeit"
    );
    let stamp = PrimitiveDateTime::parse(raw, &Iso8601::DEFAULT)?;
    Ok((stamp.date(), Some(stamp.time())))
}
