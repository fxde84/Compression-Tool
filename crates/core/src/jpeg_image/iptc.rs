use anyhow::{Context, Result, bail, ensure};

const PHOTOSHOP: &[u8] = b"Photoshop 3.0\0";
const IPTC: u16 = 0x0404;
const IPTC_DIGEST: u16 = 0x0425;

fn take<'a>(input: &mut &'a [u8], length: usize) -> Result<&'a [u8]> {
    let (value, rest) = input
        .split_at_checked(length)
        .context("Abgeschnittene Photoshop-/IPTC-Daten in JPEG-APP13")?;
    *input = rest;
    Ok(value)
}

fn merge(found: &mut Option<String>, value: String) -> Result<()> {
    if !value.trim().is_empty() {
        ensure!(
            found.as_ref().is_none_or(|old| *old == value),
            "Widersprüchliche IPTC-Copyright-Vermerke in JPEG-APP13"
        );
        *found = Some(value);
    }
    Ok(())
}

struct Resource<'a> {
    id: u16,
    raw: &'a [u8],
    header: &'a [u8],
    data: &'a [u8],
}

fn resources(body: &[u8]) -> Result<Vec<Resource<'_>>> {
    let Some(mut pending) = body.strip_prefix(PHOTOSHOP) else {
        return Ok(Vec::new());
    };
    let mut result = Vec::new();
    while !pending.is_empty() {
        let start = pending;
        let prefix = take(&mut pending, 7)?;
        ensure!(
            &prefix[..4] == b"8BIM",
            "Unbekannte Photoshop-Ressource in JPEG-APP13"
        );
        let id = u16::from_be_bytes([prefix[4], prefix[5]]);
        let name_len = usize::from(prefix[6]);
        // The Pascal name (with length byte) and the resource data are each even-padded.
        take(&mut pending, name_len + (1 + name_len) % 2)?;
        let header = &start[..start.len() - pending.len()];
        let length = u32::from_be_bytes(take(&mut pending, 4)?.try_into()?) as usize;
        let data = take(&mut pending, length)?;
        take(&mut pending, length % 2)?;
        result.push(Resource {
            id,
            raw: &start[..start.len() - pending.len()],
            header,
            data,
        });
    }
    Ok(result)
}

#[derive(Clone, Copy)]
enum Encoding {
    Utf8,
    Latin1,
    Undeclared,
}

impl Encoding {
    fn read(value: Option<&[u8]>) -> Result<Self> {
        match value {
            Some(b"\x1b%G") => Ok(Self::Utf8),
            Some(b"\x1b-A" | b"\x1b.A") => Ok(Self::Latin1),
            None => Ok(Self::Undeclared),
            _ => bail!("Zeichensatz des vorhandenen IPTC-Copyrights wird nicht unterstützt"),
        }
    }

    fn decode(self, raw: &[u8]) -> Result<String> {
        let latin1 = || raw.iter().copied().map(char::from).collect();
        match self {
            Self::Utf8 => Ok(std::str::from_utf8(raw)
                .context("Ungültiges UTF-8 im IPTC-Copyright")?
                .to_owned()),
            Self::Latin1 => Ok(latin1()),
            Self::Undeclared => Ok(std::str::from_utf8(raw)
                .map(str::to_owned)
                .unwrap_or_else(|_| latin1())),
        }
    }

    fn encode(self, old: &[u8], desired: &str) -> Result<Vec<u8>> {
        let bytes = match self {
            Self::Utf8 => desired.as_bytes().to_vec(),
            Self::Latin1 | Self::Undeclared => {
                if matches!(self, Self::Undeclared) && !desired.is_ascii() {
                    ensure!(
                        std::str::from_utf8(old).is_err()
                            && !old.iter().any(|b| (0x80..0xa0).contains(b)),
                        "IPTC-Zeichensatz ist nicht deklariert; nicht-ASCII-Zieltext lässt sich nicht eindeutig kodieren"
                    );
                }
                desired.chars().map(|c| u8::try_from(u32::from(c))
                    .context("Zieltext ist im vorhandenen IPTC-Zeichensatz Latin-1 nicht darstellbar"))
                    .collect::<Result<Vec<_>>>()?
            }
        };
        ensure!(
            bytes.len() <= 128,
            "IPTC-Copyright (2:116) überschreitet die zulässigen 128 Byte"
        );
        Ok(bytes)
    }
}

struct NoticeField<'a> {
    start: usize,
    value: &'a [u8],
    end: usize,
}

struct Iim<'a> {
    data: &'a [u8],
    encoding: Encoding,
    fields: Vec<NoticeField<'a>>,
}

impl<'a> Iim<'a> {
    fn parse(data: &'a [u8]) -> Result<Self> {
        let mut pending = data;
        let mut fields = Vec::new();
        let mut charset = None;
        let mut conflicting_charset = false;
        while !pending.is_empty() {
            let start = data.len() - pending.len();
            let header = take(&mut pending, 5)?;
            ensure!(
                header[0] == 0x1c,
                "Ungültiger IPTC-IIM-Datensatz in JPEG-APP13"
            );
            let size = u16::from_be_bytes([header[3], header[4]]);
            let length = if size & 0x8000 == 0 {
                usize::from(size)
            } else {
                let count = usize::from(size & 0x7fff);
                ensure!(count > 0, "Ungültige erweiterte IPTC-IIM-Länge");
                take(&mut pending, count)?
                    .iter()
                    .try_fold(0usize, |n, &b| {
                        n.checked_mul(256)?.checked_add(usize::from(b))
                    })
                    .context("IPTC-IIM-Länge überschreitet die Dateigröße")?
            };
            let value = take(&mut pending, length)?;
            match (header[1], header[2]) {
                (1, 90) => {
                    conflicting_charset |= charset.is_some_and(|old| old != value);
                    charset = Some(value);
                }
                (2, 116) => fields.push(NoticeField {
                    start,
                    value,
                    end: data.len() - pending.len(),
                }),
                _ => {}
            }
        }
        let encoding = if fields.is_empty() {
            Encoding::Undeclared
        } else {
            ensure!(!conflicting_charset, "Widersprüchliche IPTC-Zeichensätze");
            Encoding::read(charset)?
        };
        Ok(Self {
            data,
            fields,
            encoding,
        })
    }

    fn replaced(&self, desired: &str) -> Result<Option<Vec<u8>>> {
        let mut result = Vec::new();
        let mut copied = 0;
        for field in &self.fields {
            if self.encoding.decode(field.value)? == desired {
                continue;
            }
            let bytes = self.encoding.encode(field.value, desired)?;
            result.extend_from_slice(&self.data[copied..field.start + 3]);
            result.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
            result.extend_from_slice(&bytes);
            copied = field.end;
        }
        if copied == 0 {
            return Ok(None);
        }
        result.extend_from_slice(&self.data[copied..]);
        Ok(Some(result))
    }
}

/// Read legacy IIM record 2:116 without touching unrelated Photoshop resources.
pub(super) fn copyright(app13_body: &[u8]) -> Result<Option<String>> {
    let mut found = None;
    for res in resources(app13_body)?.into_iter().filter(|r| r.id == IPTC) {
        let records = Iim::parse(res.data)?;
        for field in records.fields {
            merge(&mut found, records.encoding.decode(field.value)?)?;
        }
    }
    Ok(found)
}

pub(super) fn has_digest(body: &[u8]) -> Result<bool> {
    Ok(resources(body)?.iter().any(|r| r.id == IPTC_DIGEST))
}

/// Rewrite existing IIM notices and their Photoshop digest, preserving every other resource.
pub(super) fn replace_copyright(body: &[u8], desired: &str) -> Result<Option<Vec<u8>>> {
    let items = resources(body)?;
    let has_digest = items.iter().any(|r| r.id == IPTC_DIGEST);
    let mut patches = vec![None; items.len()];
    let mut digests = None;
    for (i, res) in items.iter().enumerate().filter(|(_, r)| r.id == IPTC) {
        if let Some(new) = Iim::parse(res.data)?.replaced(desired)? {
            if has_digest {
                ensure!(
                    items.iter().filter(|r| r.id == IPTC).count() == 1,
                    "IPTC-Digest bei mehreren Photoshop-IPTC-Ressourcen ist nicht eindeutig"
                );
                digests = Some((md5::compute(res.data), md5::compute(&new)));
            }
            patches[i] = Some(new);
        }
    }
    if patches.iter().all(Option::is_none) {
        return Ok(None);
    }
    let mut output = PHOTOSHOP.to_vec();
    for (res, mut patch) in items.iter().zip(patches) {
        if res.id == IPTC_DIGEST
            && let Some((old, new)) = digests
        {
            ensure!(
                res.data == old.0,
                "Vorhandener Photoshop-IPTC-Digest passt nicht zum IPTC-Datensatz"
            );
            patch = Some(new.0.to_vec());
        }
        if let Some(data) = patch {
            output.extend_from_slice(res.header);
            output.extend_from_slice(&(data.len() as u32).to_be_bytes());
            output.extend_from_slice(&data);
            if data.len() % 2 == 1 {
                output.push(0);
            }
        } else {
            output.extend_from_slice(res.raw);
        }
    }
    ensure!(
        output.len() <= usize::from(u16::MAX) - 2,
        "IPTC-Änderung überschreitet die JPEG-APP13-Segmentgröße"
    );
    Ok(Some(output))
}
