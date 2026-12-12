use crate::{
    MetadataSettings, XmpConflict, XmpConflictDetail, XmpConflictError, XmpOrientationConflict,
};
use anyhow::{Context, Result, ensure};
use roxmltree::{Attribute, Document, Node, ParsingOptions};
use std::cell::OnceCell;
use std::ops::Range;
pub(crate) mod jpeg;
mod reconcile;
pub(crate) mod report;
pub(crate) mod rights;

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
    fn output(self, width: u32, height: u32) -> u32 {
        match self {
            Self::Orientation => 1,
            Self::Width => width,
            Self::Height => height,
        }
    }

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

type MergedPacket = OnceCell<(Packet, Vec<XmpConflictDetail>)>;

struct EmbeddedPacket {
    packet: Packet,
    strict: MergedPacket,
    strict_conflict: OnceCell<XmpConflictError>,
    prefer_native: MergedPacket,
    prefer_tag: MergedPacket,
}

impl EmbeddedPacket {
    fn merge(
        &self,
        native: &Packet,
        policy: XmpConflict,
    ) -> Result<(Vec<u8>, Vec<XmpConflictDetail>)> {
        if policy == XmpConflict::Error
            && let Some(conflict) = self.strict_conflict.get()
        {
            return Err(conflict.clone().into());
        }
        let result = reconcile::merge(&native.text, &self.packet.text, policy);
        // All strict outputs for this source compare the same RDF packets. Cache
        // the source diagnostics before the batch attaches a destination to each.
        if let Err(error) = &result
            && let Some(conflict) = error.downcast_ref::<XmpConflictError>()
        {
            self.strict_conflict.get_or_init(|| conflict.clone());
        }
        result
    }
}

impl Source {
    pub fn photo_text(
        &self,
        key: (&'static str, &'static str),
        policy: XmpConflict,
    ) -> Result<Option<String>> {
        reconcile::name_text(
            &self.packet.text,
            self.second.as_ref().map(|s| s.packet.text.as_str()),
            key,
            policy,
        )
    }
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

    pub fn orientation_conflict(&self) -> Option<XmpOrientationConflict> {
        let (native, tag_700) = self.orientations();
        let pair = XmpOrientationConflict {
            native: native?,
            tag_700: tag_700?,
        };
        (pair.native != pair.tag_700).then_some(pair)
    }

    pub fn orientation(
        &self,
        settings: MetadataSettings,
        exif_orientation: Option<u8>,
    ) -> Result<Option<u8>> {
        let (first, second) = self.orientations();
        let policy = settings.xmp_conflict;
        if policy == XmpConflict::Error
            && (settings.xmp || exif_orientation.is_none())
            && let Some(pair) = self.orientation_conflict()
        {
            let message = format!(
                "Widersprüchliche XMP-Ausrichtungen im Bildformat ({}) und in EXIF-Tag 700 ({})",
                pair.native, pair.tag_700
            );
            // Report the other conflicting RDF fields as well when this output retains XMP.
            let mut conflicts = Vec::new();
            if settings.xmp
                && let Some(tag) = &self.second
                && let Err(err) = tag.merge(&self.packet, policy)
            {
                conflicts = err
                    .downcast::<XmpConflictError>()
                    .map_err(|err| err.context(message.clone()))?
                    .conflicts;
            }
            return Err(XmpConflictError {
                message,
                conflicts,
                orientation: Some(pair),
                destination: Default::default(),
            }
            .into());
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
    ) -> Result<(Vec<u8>, &[XmpConflictDetail])> {
        let Some(second) = &self.second else {
            return Ok((self.packet.normalized(width, height)?, &[]));
        };
        let cache = match policy {
            XmpConflict::Error => &second.strict,
            XmpConflict::PreferNative => &second.prefer_native,
            XmpConflict::PreferTag700 => &second.prefer_tag,
        };
        let (packet, conflicts) = if let Some(cached) = cache.get() {
            cached
        } else {
            let (bytes, conflicts) = second
                .merge(&self.packet, policy)
                .context("XMP im Bildformat und in EXIF-Tag 700 zusammenführen")?;
            let packet = Packet::from_xml(bytes, policy == XmpConflict::Error)?;
            cache.get_or_init(|| (packet, conflicts))
        };
        Ok((packet.normalized(width, height)?, conflicts))
    }
}

impl XmpConflictDetail {
    pub(crate) fn for_output(&self, width: u32, height: u32) -> Result<Self> {
        let mut detail = self.clone();
        // Only direct properties of the image description (or their rdf:value) are normalized.
        let name = match self.path.as_slice() {
            [name] => name,
            [name, value] if value.as_ref() == format!("{{{RDF}}}value") => name,
            _ => return Ok(detail),
        };
        if let Some((namespace, local)) = name.strip_prefix('{').and_then(|n| n.rsplit_once('}'))
            && let Some(field) = Field::named(Some(namespace), local)?
        {
            detail.normalized_text = Some(field.output(width, height).to_string());
        }
        Ok(detail)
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
            strict_conflict: OnceCell::new(),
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

pub(crate) fn attribute_range(text: &str, attr: Attribute) -> Range<usize> {
    let full = attr.range();
    let quote = text[full.clone()].find(['\'', '"']).unwrap();
    full.start + quote + 1..full.end - 1
}

pub(crate) fn property_value<'a>(
    node: Node<'a, '_>,
    packet: &str,
) -> Result<(Range<usize>, &'a str)> {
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
            let value = field.output(width, height);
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

pub(crate) fn escaped(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('\t', "&#9;")
        .replace('\n', "&#10;")
        .replace('\r', "&#13;")
}

pub(crate) fn document(text: &str) -> Result<Document<'_>> {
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
