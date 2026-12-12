use crate::{Metadata, exif::Exif, jpeg_image, png_image, webp_image, xmp::rights::Rights};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CopyrightEdit {
    pub value: String,
    #[serde(default)]
    pub mode: CopyrightMode,
}

impl CopyrightEdit {
    pub fn validate(&self) -> Result<()> {
        ensure!(!self.value.trim().is_empty(), "Copyright-Vermerk fehlt");
        ensure!(
            self.value.chars().all(|c| matches!(c, '\t' | '\r' | '\n')
                || (c >= ' ' && !matches!(c, '\u{fffe}' | '\u{ffff}'))),
            "Copyright enthält unzulässige Steuer- oder XML-Zeichen"
        );
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CopyrightMode {
    #[default]
    FillMissing,
    Replace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CopyrightAction {
    Added,
    Replaced,
    Unchanged,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct CopyrightChange {
    pub before: Option<String>,
    pub after: String,
    pub action: CopyrightAction,
}

#[derive(Clone, Copy)]
enum Format {
    Jpeg,
    Png,
    Webp,
}

pub(crate) const EMPTY_TIFF: &[u8] = b"II\x2a\x00\x08\x00\x00\x00\x00\x00\x00\x00\x00\x00";

struct Notice {
    format: Format,
    metadata: Metadata,
    native: Rights,
    embedded: Rights,
    before: Option<String>,
}

impl Notice {
    fn xmp_has_iptc_digest(&self) -> bool {
        self.native.has_iptc_digest || self.embedded.has_iptc_digest
    }

    fn read(bytes: &[u8]) -> Result<Self> {
        let (format, metadata, text, iptc) = if bytes.starts_with(&[0xff, 0xd8]) {
            let (metadata, iptc) = jpeg_image::copyright_metadata(bytes)?;
            (Format::Jpeg, metadata, None, iptc)
        } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            (
                Format::Png,
                png_image::copyright_metadata(bytes)?,
                png_image::text_copyright(bytes)?,
                None,
            )
        } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
            (
                Format::Webp,
                webp_image::copyright_metadata(bytes)?,
                None,
                None,
            )
        } else {
            bail!("Copyright-Bearbeitung unterstützt JPEG, statisches PNG und statisches WebP");
        };
        Self::from_metadata(format, metadata, text, iptc)
    }

    fn from_metadata(
        format: Format,
        metadata: Metadata,
        text: Option<String>,
        iptc: Option<String>,
    ) -> Result<Self> {
        let exif = Exif::parse(metadata.exif.as_deref().unwrap_or(EMPTY_TIFF))?;
        let native =
            Rights::read(metadata.xmp.as_deref()).context("Copyright im XMP-Paket lesen")?;
        let embedded =
            Rights::read(exif.embedded_xmp()).context("Copyright in EXIF-Tag 700 lesen")?;
        let mut before = exif.copyright()?;
        for value in [
            native.value.as_ref(),
            embedded.value.as_ref(),
            text.as_ref(),
            iptc.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            ensure!(
                before.as_ref().is_none_or(|old| old == value),
                "Widersprüchliche Copyright-Angaben in den Bildmetadaten"
            );
            before.get_or_insert_with(|| value.clone());
        }
        Ok(Self {
            format,
            metadata,
            native,
            embedded,
            before,
        })
    }

    fn already_applied(&self, change: &CopyrightChange) -> bool {
        self.before.as_ref() == Some(&change.after)
            && change.action == CopyrightAction::Unchanged
            && (!matches!(self.format, Format::Jpeg)
                || change.after.is_ascii()
                || self.native.has_dc_value)
    }

    fn updated_packets(&self, desired: &str) -> Result<(Vec<u8>, Option<Vec<u8>>)> {
        if matches!(self.format, Format::Jpeg) {
            ensure!(
                desired.len() <= u16::MAX as usize,
                "EXIF-Copyright passt nicht in JPEG-APP1"
            );
        }
        let raw = self.metadata.exif.as_deref().unwrap_or(EMPTY_TIFF);
        let exif = Exif::parse(raw)?;
        let embedded = self.embedded.updated(exif.embedded_xmp(), desired)?;
        let mut native = self.native.updated(self.metadata.xmp.as_deref(), desired)?;
        if matches!(self.format, Format::Jpeg) && !desired.is_ascii() && !self.native.has_dc_rights
        {
            native = Some(crate::xmp::rights::add_dc_rights(
                native.as_deref().or(self.metadata.xmp.as_deref()),
                desired,
            )?);
        }
        let tiff = if exif.copyright()?.as_deref() == Some(desired) && embedded.is_none() {
            raw.to_vec()
        } else {
            exif.with_copyright(desired, embedded.as_deref())?
        };
        Ok((tiff, native))
    }
}

pub(crate) fn check_jpeg_output(metadata: Metadata, change: &CopyrightChange) -> Result<()> {
    let target = Notice::from_metadata(Format::Jpeg, metadata, None, None)?;
    if !target.already_applied(change) {
        let (exif, xmp) = target.updated_packets(&change.after)?;
        jpeg_image::copyright_app1_markers(&exif, xmp.as_deref())?;
    }
    Ok(())
}

pub(crate) fn current(bytes: &[u8]) -> Result<Option<String>> {
    Ok(Notice::read(bytes)?.before)
}

pub(crate) fn inspect(bytes: &[u8], edit: &CopyrightEdit) -> Result<CopyrightChange> {
    edit.validate()?;
    let notice = Notice::read(bytes)?;
    let (after, action) = match notice.before.as_ref() {
        None => (&edit.value, CopyrightAction::Added),
        Some(old) if edit.mode == CopyrightMode::FillMissing || old == &edit.value => {
            (old, CopyrightAction::Unchanged)
        }
        Some(_) => (&edit.value, CopyrightAction::Replaced),
    };
    if action != CopyrightAction::Unchanged {
        let (exif, native) = notice.updated_packets(after)?;
        if matches!(notice.format, Format::Jpeg) {
            jpeg_image::copyright_segments(
                bytes,
                &exif,
                native.as_deref(),
                Some(after),
                notice.xmp_has_iptc_digest(),
            )?;
        }
    }
    Ok(CopyrightChange {
        after: after.clone(),
        before: notice.before,
        action,
    })
}

pub(crate) fn apply(bytes: &[u8], change: &CopyrightChange) -> Result<Vec<u8>> {
    let notice = Notice::read(bytes)?;
    let explorer_xmp = matches!(notice.format, Format::Jpeg) && !change.after.is_ascii();
    if notice.already_applied(change) {
        return Ok(bytes.to_vec());
    }
    let (exif, xmp) = notice.updated_packets(&change.after)?;
    let output = match notice.format {
        Format::Jpeg => jpeg_image::with_copyright_metadata(
            bytes,
            &exif,
            xmp.as_deref(),
            Some(&change.after),
            notice.xmp_has_iptc_digest(),
        )?,
        Format::Png => {
            png_image::with_copyright_metadata(bytes, &exif, xmp.as_deref(), Some(&change.after))?
        }
        Format::Webp => webp_image::with_copyright_metadata(bytes, &exif, xmp.as_deref())?,
    };
    let checked = Notice::read(&output)?;
    ensure!(
        checked.before.as_ref() == Some(&change.after)
            && checked.metadata.exif.as_deref() == Some(exif.as_slice())
            && (!explorer_xmp
                || (checked.native.has_dc_value
                    && checked.native.value.as_ref() == Some(&change.after))),
        "Gespeicherten Copyright-Vermerk verifizieren fehlgeschlagen"
    );
    Ok(output)
}
