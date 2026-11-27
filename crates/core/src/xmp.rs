use crate::XmpConflict;
use anyhow::{Context, Result, ensure};
use roxmltree::{Attribute, Document, Node, ParsingOptions};
use std::cell::OnceCell;
use std::ops::Range;
pub(crate) mod jpeg;
mod reconcile;

pub(crate) const MAX_BYTES: usize = 8 * 1024 * 1024;
const TIFF: &str = "http://ns.adobe.com/tiff/1.0/";
const EXIF: &str = "http://ns.adobe.com/exif/1.0/";
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const NOTE: &str = "http://ns.adobe.com/xmp/note/";

#[derive(Clone, Copy)]
enum Field {
    Orientation,
    Width,
    Height,
}

impl Field {
    fn named(namespace: Option<&str>, name: &str) -> Result<Option<Self>> {
        Ok(match (namespace, name) {
            (Some(TIFF), "Orientation") => Some(Self::Orientation),
            (Some(TIFF), "ImageWidth") | (Some(EXIF), "PixelXDimension") => Some(Self::Width),
            (Some(TIFF), "ImageLength") | (Some(EXIF), "PixelYDimension") => Some(Self::Height),
            (Some(NOTE), "HasExtendedXMP") => {
                anyhow::bail!("XMP-Verweis ohne zugehöriges Extended XMP")
            }
            _ => None,
        })
    }
}

pub(crate) struct Packet {
    text: String,
    edits: Vec<(Range<usize>, Field)>,
    pub orientation: Option<u8>,
}

pub(crate) struct Source {
    packet: Packet,
    second: Option<Box<EmbeddedPacket>>,
}

type MergedPacket = OnceCell<Result<(Packet, usize)>>;

struct EmbeddedPacket {
    packet: Packet,
    strict: MergedPacket,
    prefer_native: MergedPacket,
    prefer_tag: MergedPacket,
}

impl Source {
    fn orientations(&self) -> (Option<u8>, Option<u8>) {
        (
            self.packet.orientation,
            self.second.as_ref().and_then(|tag| tag.packet.orientation),
        )
    }

    pub fn common_orientation(&self) -> Option<u8> {
        let (first, second) = self.orientations();
        match (first, second) {
            (Some(a), Some(b)) if a != b => None,
            _ => first.or(second),
        }
    }

    pub fn orientation(
        &self,
        policy: XmpConflict,
        exif_orientation: Option<u8>,
    ) -> Result<Option<u8>> {
        let (first, second) = self.orientations();
        if let (Some(a), Some(b)) = (first, second) {
            ensure!(
                policy != XmpConflict::Error || exif_orientation.is_some() || a == b,
                "Widersprüchliche XMP-Ausrichtungen im Bildformat ({a}) und in EXIF-Tag 700 ({b})"
            );
        }
        Ok(if policy == XmpConflict::PreferTag700 {
            second.or(first)
        } else {
            first.or(second)
        })
    }

    pub fn normalized(
        &self,
        policy: XmpConflict,
        width: u32,
        height: u32,
    ) -> Result<(Vec<u8>, usize)> {
        let Some(second) = &self.second else {
            return Ok((self.packet.normalized(width, height)?, 0));
        };
        let cache = match policy {
            XmpConflict::Error => &second.strict,
            XmpConflict::PreferNative => &second.prefer_native,
            XmpConflict::PreferTag700 => &second.prefer_tag,
        };
        let (packet, conflicts) = cache
            .get_or_init(|| {
                reconcile::merge(&self.packet.text, &second.packet.text, policy)
                    .and_then(|(bytes, count)| {
                        Ok((
                            Packet::from_xml(bytes, policy == XmpConflict::Error)?,
                            count,
                        ))
                    })
                    .context("XMP im Bildformat und in EXIF-Tag 700 zusammenführen")
            })
            .as_ref()
            .map_err(|err| anyhow::anyhow!("{err:#}"))?;
        Ok((packet.normalized(width, height)?, *conflicts))
    }
}

pub(crate) fn read_sources(
    native: Option<Vec<u8>>,
    embedded: Option<&[u8]>,
) -> Result<Option<Source>> {
    let second = match (native.as_deref(), embedded) {
        (Some(bytes), Some(tag)) if bytes != tag => Some(Box::new(EmbeddedPacket {
            packet: Packet::parse(tag.to_vec())?,
            strict: OnceCell::new(),
            prefer_native: OnceCell::new(),
            prefer_tag: OnceCell::new(),
        })),
        _ => None,
    };
    let bytes = match (native, embedded) {
        (Some(bytes), _) => bytes,
        (None, Some(tag)) => tag.to_vec(),
        (None, None) => return Ok(None),
    };
    Ok(Some(Source {
        packet: Packet::parse(bytes)?,
        second,
    }))
}

fn attribute_range(text: &str, attr: Attribute) -> Range<usize> {
    let full = attr.range();
    let quote = text[full.clone()].find(['\'', '"']).unwrap();
    full.start + quote + 1..full.end - 1
}

fn property_value<'a>(node: Node<'a, '_>, packet: &str) -> Result<(Range<usize>, &'a str)> {
    let container = node
        .children()
        .find(|n| n.has_tag_name((RDF, "Description")))
        .unwrap_or(node);
    let mut qualified = container
        .children()
        .filter(|n| n.has_tag_name((RDF, "value")));
    let node = qualified.next().unwrap_or(node);
    ensure!(
        qualified.next().is_none(),
        "Mehrdeutiger XMP-Eigenschaftswert"
    );
    if let Some(attr) = node.attribute_node((RDF, "resource")) {
        ensure!(!node.has_children(), "Mehrdeutiger XMP-Eigenschaftswert");
        return Ok((attribute_range(packet, attr), attr.value()));
    }
    let text = node
        .first_child()
        .filter(|c| c.is_text() && c.next_sibling().is_none())
        .context("Nicht unterstützte XMP-Darstellung eines Bildfelds")?;
    // roxmltree merges adjacent text and CDATA but reports the range of the first token.
    let element = node.range();
    let closing = packet[element.clone()]
        .rfind("</")
        .context("XMP-Endtag fehlt")?;
    Ok((
        text.range().start..element.start + closing,
        text.text().unwrap(),
    ))
}

impl Packet {
    pub fn parse(bytes: Vec<u8>) -> Result<Self> {
        Self::from_xml(bytes, true)
    }

    // Input packets always require one consistent orientation. A resolved export may
    // contain hints on distinct RDF subjects; all of them are reset after rendering.
    fn from_xml(bytes: Vec<u8>, require_single_orientation: bool) -> Result<Self> {
        ensure!(bytes.len() <= MAX_BYTES, "XMP-Paket überschreitet 8 MiB");
        let text = String::from_utf8(bytes).context("XMP erfordert UTF-8")?;
        let doc = document(&text)?;
        let mut edits = Vec::new();
        let mut orientation = None;
        let mut record = |field: Field, range: Range<usize>, value: &str| -> Result<()> {
            if matches!(field, Field::Orientation) {
                let v = value
                    .trim()
                    .parse::<u8>()
                    .context("Ungültige XMP-Ausrichtung")?;
                ensure!(
                    (1..=8).contains(&v)
                        && (!require_single_orientation || orientation.is_none_or(|old| old == v)),
                    "Ungültige oder widersprüchliche XMP-Ausrichtung"
                );
                orientation = Some(v);
            }
            edits.push((range, field));
            Ok(())
        };
        for desc in doc.descendants().filter(|n| {
            n.has_tag_name((RDF, "Description"))
                && (n.parent().is_some_and(|p| p.is_root())
                    || n.parent_element()
                        .is_some_and(|p| p.has_tag_name((RDF, "RDF"))))
                && !n
                    .ancestors()
                    .skip(1)
                    .any(|p| p.has_tag_name((RDF, "Description")))
        }) {
            for attr in desc.attributes() {
                if let Some(field) = Field::named(attr.namespace(), attr.name())? {
                    record(field, attribute_range(&text, attr), attr.value())?;
                }
            }
            for node in desc.children().filter(Node::is_element) {
                if let Some(field) =
                    Field::named(node.tag_name().namespace(), node.tag_name().name())?
                {
                    let (range, value) = property_value(node, &text)?;
                    record(field, range, value)?;
                }
            }
        }
        edits.sort_by_key(|(r, _)| r.start);
        Ok(Self {
            text,
            edits,
            orientation,
        })
    }

    pub fn normalized(&self, width: u32, height: u32) -> Result<Vec<u8>> {
        let mut out = String::with_capacity(self.text.len());
        let mut offset = 0;
        for (range, field) in &self.edits {
            out.push_str(&self.text[offset..range.start]);
            let value = match field {
                Field::Orientation => 1,
                Field::Width => width,
                Field::Height => height,
            };
            out.push_str(&value.to_string());
            offset = range.end;
        }
        out.push_str(&self.text[offset..]);
        ensure!(
            out.len() <= MAX_BYTES,
            "XMP-Ausgabepaket überschreitet 8 MiB"
        );
        Ok(out.into_bytes())
    }
}

fn rdf_root<'a, 'i>(doc: &'a Document<'i>) -> Result<Node<'a, 'i>> {
    let root = doc.root_element();
    if root.has_tag_name((RDF, "RDF")) || root.has_tag_name((RDF, "Description")) {
        return Ok(root);
    }
    let mut roots = root.children().filter(|n| n.has_tag_name((RDF, "RDF")));
    let rdf = roots
        .next()
        .context("XMP-Zusammenführung erfordert ein RDF-Dokument")?;
    ensure!(roots.next().is_none(), "Mehrere RDF-Wurzeln im XMP-Paket");
    Ok(rdf)
}

fn descriptions<'a, 'i>(rdf: Node<'a, 'i>) -> Result<Vec<Node<'a, 'i>>> {
    if rdf.has_tag_name((RDF, "Description")) {
        return Ok(vec![rdf]);
    }
    let nodes: Vec<_> = rdf.children().filter(Node::is_element).collect();
    ensure!(
        !nodes.is_empty() && nodes.iter().all(|n| n.has_tag_name((RDF, "Description"))),
        "Ungültige RDF-Bildbeschreibung im XMP-Paket"
    );
    Ok(nodes)
}

fn escaped(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('\t', "&#9;")
        .replace('\n', "&#10;")
        .replace('\r', "&#13;")
}

fn document(text: &str) -> Result<Document<'_>> {
    ensure!(text.len() <= MAX_BYTES, "XMP-Paket überschreitet 8 MiB");
    Document::parse_with_options(
        text,
        ParsingOptions {
            nodes_limit: 250_000,
            ..Default::default()
        },
    )
    .context("Ungültiges XMP-XML")
}
