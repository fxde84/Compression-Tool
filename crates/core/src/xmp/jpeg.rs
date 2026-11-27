//! Adobe XMP Part 3, §1.1.3.1: JPEG transport and partitioning of complete RDF properties.
use super::{MAX_BYTES, NOTE, RDF, document, property_value};
use anyhow::{Context, Result, ensure};
use roxmltree::{Document, Node};
use std::{borrow::Cow, collections::HashSet, ops::Range, str};

pub(crate) const STANDARD_ID: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
pub(crate) const EXTENDED_ID: &[u8] = b"http://ns.adobe.com/xmp/extension/\0";
const STANDARD_MAX: usize = 65_502; // Adobe's interoperability limit
const CHUNK_BYTES: usize = u16::MAX as usize - 2 - EXTENDED_ID.len() - 40;
const PACKET_START: &str = "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>";
const PACKET_END: &str = "<?xpacket end=\"w\"?>";
const XML: &str = "http://www.w3.org/XML/1998/namespace";
const LINK: &str = "HasExtendedXMP";

pub(crate) struct Chunks {
    guid: [u8; 32],
    bytes: Vec<u8>,
    covered: Vec<bool>,
    received: usize,
}

impl Chunks {
    pub fn add(parts: &mut Option<Self>, data: &[u8]) -> Result<()> {
        ensure!(
            data.len() > 40,
            "Abgeschnittenes oder leeres Extended-XMP-Segment"
        );
        let mut guid: [u8; 32] = data[..32].try_into()?;
        ensure!(
            guid.iter().all(u8::is_ascii_hexdigit),
            "Ungültige Extended-XMP-Kennung"
        );
        guid.make_ascii_uppercase();
        let size = u32::from_be_bytes(data[32..36].try_into()?) as usize;
        let start = u32::from_be_bytes(data[36..40].try_into()?) as usize;
        let payload = &data[40..];
        ensure!(
            size <= MAX_BYTES && start <= size && payload.len() <= size - start,
            "Ungültige Extended-XMP-Länge oder Segmentgrenze"
        );
        let parts = parts.get_or_insert_with(|| Self {
            guid,
            bytes: vec![0; size],
            covered: vec![false; size],
            received: 0,
        });
        ensure!(
            parts.guid == guid && parts.bytes.len() == size,
            "Widersprüchliche Extended-XMP-Segmente"
        );
        let range = start..start + payload.len();
        ensure!(
            !parts.covered[range.clone()].contains(&true),
            "Überlappende Extended-XMP-Segmente"
        );
        parts.covered[range.clone()].fill(true);
        parts.bytes[range].copy_from_slice(payload);
        parts.received += payload.len();
        Ok(())
    }

    pub fn finish(self) -> Result<Vec<u8>> {
        ensure!(
            self.received == self.bytes.len(),
            "Unvollständiges Extended XMP"
        );
        ensure!(
            digest(&self.bytes).as_bytes() == self.guid,
            "Extended-XMP-Prüfsumme stimmt nicht"
        );
        Ok(self.bytes)
    }
}

fn digest(data: &[u8]) -> String {
    format!("{:032X}", md5::compute(data))
}

pub(crate) fn app1(bytes: &mut Vec<u8>, id: &[u8], header: &[u8], data: &[u8]) -> Result<()> {
    let size = u16::try_from(2 + id.len() + header.len() + data.len())
        .context("Metadaten zu groß für JPEG-APP1")?;
    bytes.extend_from_slice(&[0xff, 0xe1]);
    bytes.extend_from_slice(&size.to_be_bytes());
    bytes.extend_from_slice(id);
    bytes.extend_from_slice(header);
    bytes.extend_from_slice(data);
    Ok(())
}

pub(crate) struct Packets<'a> {
    pub standard: Cow<'a, [u8]>,
    pub extended: Option<Vec<u8>>,
}

impl Packets<'_> {
    pub fn write(&self, bytes: &mut Vec<u8>) -> Result<()> {
        app1(bytes, STANDARD_ID, &[], &self.standard)?;
        if let Some(ext) = &self.extended {
            let mut header = [0; 40];
            header[..32].copy_from_slice(digest(ext).as_bytes());
            header[32..36].copy_from_slice(&(ext.len() as u32).to_be_bytes());
            for (i, chunk) in ext.chunks(CHUNK_BYTES).enumerate() {
                header[36..].copy_from_slice(&((i * CHUNK_BYTES) as u32).to_be_bytes());
                app1(bytes, EXTENDED_ID, &header, chunk)?;
            }
        }
        Ok(())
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
        .context("Extended XMP erfordert ein RDF-Dokument")?;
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
        "Ungültige RDF-Bildbeschreibung in Extended XMP"
    );
    Ok(nodes)
}

fn qname<'a>(text: &'a str, node: Node) -> &'a str {
    let name = &text[node.range().start + 1..node.range().end];
    &name[..name.find([' ', '\r', '\n', '\t', '/', '>']).unwrap()]
}

// Ranges are complete, disjoint top-level properties, in document order.
fn excluding(text: &str, range: Range<usize>, omitted: &[Range<usize>]) -> String {
    let mut start = range.start;
    let mut out = String::new();
    for r in omitted {
        out.push_str(&text[start..r.start]);
        start = r.end;
    }
    out.push_str(&text[start..range.end]);
    out
}

struct Property<'a, 'i> {
    name: (Option<&'a str>, &'a str),
    range: Range<usize>,
    element: Option<Node<'a, 'i>>,
}

fn members<'a, 'i>(desc: Node<'a, 'i>) -> impl Iterator<Item = Property<'a, 'i>> {
    let attrs = desc.attributes().filter(|a| {
        a.namespace() != Some(XML)
            && !(a.namespace() == Some(RDF) && matches!(a.name(), "about" | "ID" | "nodeID"))
    });
    attrs
        .map(|a| Property {
            name: (a.namespace(), a.name()),
            range: a.range(),
            element: None,
        })
        .chain(desc.children().filter(Node::is_element).map(|n| Property {
            name: (n.tag_name().namespace(), n.tag_name().name()),
            range: n.range(),
            element: Some(n),
        }))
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

// RDF permits multiple rdf:Description elements for the same subject. Move each with its
// own namespace scope so that equal prefixes in different packets keep their original URIs.
fn portable_description(text: &str, node: Node, omit: Option<&Range<usize>>) -> String {
    let name = qname(text, node);
    let mut out = format!("<{name}");
    for ns in node.namespaces() {
        out.push_str(" xmlns");
        if let Some(prefix) = ns.name() {
            out.push(':');
            out.push_str(prefix);
        }
        out.push_str(&format!("=\"{}\"", escaped(ns.uri())));
    }
    for attr in node.attributes().filter(|a| Some(&a.range()) != omit) {
        out.push(' ');
        out.push_str(&text[attr.range()]);
    }
    for key in ["lang", "space", "base"] {
        if node.attribute((XML, key)).is_none() {
            if let Some(v) = node
                .ancestors()
                .skip(1)
                .find_map(|n| n.attribute((XML, key)))
            {
                out.push_str(&format!(" xml:{key}=\"{}\"", escaped(v)));
            }
        }
    }
    out.push('>');
    if let Some(first) = node.first_child() {
        let end = node.range().start + text[node.range()].rfind("</").unwrap();
        let body = first.range().start..end;
        if let Some(r) = omit.filter(|r| body.contains(&r.start)) {
            out.push_str(&text[body.start..r.start]);
            out.push_str(&text[r.end..end]);
        } else {
            out.push_str(&text[body]);
        }
    }
    out.push_str(&format!("</{name}>"));
    out
}

pub(crate) fn merge(standard: &[u8], extended: Vec<u8>) -> Result<Vec<u8>> {
    let main = str::from_utf8(standard).context("Standard-XMP erfordert UTF-8")?;
    let ext = str::from_utf8(&extended).context("Extended XMP erfordert UTF-8")?;
    let main_doc = document(main)?;
    let ext_doc = document(ext)?;
    let ext_rdf = rdf_root(&ext_doc)?;
    let mut properties = HashSet::new();
    for desc in descriptions(ext_rdf)? {
        let subject = desc.attribute((RDF, "about")).unwrap_or("");
        for p in members(desc) {
            ensure!(
                p.name != (Some(NOTE), LINK),
                "Verschachtelter Extended-XMP-Verweis"
            );
            properties.insert((subject, p.name));
        }
    }
    let mut reference = None;
    let mut extra = String::new();
    for desc in descriptions(rdf_root(&main_doc)?)? {
        let subject = desc.attribute((RDF, "about")).unwrap_or("");
        let mut link = None;
        let mut has_properties = false;
        for p in members(desc) {
            if p.name == (Some(NOTE), LINK) {
                ensure!(reference.is_none(), "Mehrere Extended-XMP-Verweise");
                reference = Some(match p.element {
                    Some(n) => property_value(n, main)?.1.trim(),
                    None => desc.attribute((NOTE, LINK)).unwrap().trim(),
                });
                link = Some(p.range);
            } else {
                ensure!(
                    !properties.contains(&(subject, p.name)),
                    "XMP-Eigenschaft in beiden Teilpaketen: {}",
                    p.name.1
                );
                has_properties = true;
            }
        }
        if has_properties {
            extra.push_str(&portable_description(main, desc, link.as_ref()));
            ensure!(
                extra.len() <= MAX_BYTES,
                "Zusammengeführtes XMP überschreitet 8 MiB"
            );
        }
    }
    ensure!(
        reference.is_some_and(|r| r.eq_ignore_ascii_case(&digest(&extended))),
        "Standard-XMP verweist nicht auf das vorhandene Extended XMP"
    );
    if extra.is_empty() {
        return Ok(extended);
    }
    let mut merged =
        format!("<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"{RDF}\">{extra}");
    for desc in descriptions(ext_rdf)? {
        if members(desc).next().is_some() {
            merged.push_str(&portable_description(ext, desc, None));
            ensure!(
                merged.len() <= MAX_BYTES,
                "Zusammengeführtes XMP überschreitet 8 MiB"
            );
        }
    }
    merged.push_str("</rdf:RDF></x:xmpmeta>");
    ensure!(
        merged.len() <= MAX_BYTES,
        "Zusammengeführtes XMP überschreitet 8 MiB"
    );
    Ok(merged.into_bytes())
}

pub(crate) fn package(bytes: &[u8]) -> Result<Packets<'_>> {
    if bytes.len() <= STANDARD_MAX {
        return Ok(Packets {
            standard: Cow::Borrowed(bytes),
            extended: None,
        });
    }
    let text = str::from_utf8(bytes)?;
    let doc = document(text)?;
    let root = doc.root_element().range();
    let bare = &text[root.clone()];
    // The existing reader also accepts a standalone description. Give it an RDF
    // envelope when serializing Adobe's standard and extended partitions.
    let envelope = |xml: &str| {
        if doc.root_element().has_tag_name((RDF, "Description")) {
            format!("<rdf:RDF xmlns:rdf=\"{RDF}\">{xml}</rdf:RDF>")
        } else {
            xml.to_owned()
        }
    };
    let compact = format!("{PACKET_START}{}{PACKET_END}", envelope(bare));
    if compact.len() <= STANDARD_MAX {
        return Ok(Packets {
            standard: Cow::Owned(compact.into_bytes()),
            extended: None,
        });
    }
    let descs = descriptions(rdf_root(&doc)?)?;
    let first = descs[0];
    let mut prefix = "extNote".to_owned();
    while first.lookup_namespace_uri(Some(&prefix)).is_some() {
        prefix.push('_');
    }
    let link = |guid: &str| match first.lookup_prefix(NOTE) {
        Some(existing) => format!(" {existing}:{LINK}=\"{guid}\""),
        None => format!(" xmlns:{prefix}=\"{NOTE}\" {prefix}:{LINK}=\"{guid}\""),
    };
    let mut main_size = compact.len() + link("00000000000000000000000000000000").len();
    let mut properties = Vec::new();
    for desc in descs {
        properties.extend(members(desc).map(|p| p.range));
    }
    // Move the largest whole properties first. Nested arrays, structures and qualifiers stay together.
    properties.sort_by_key(|r| std::cmp::Reverse(r.len()));
    let mut count = 0;
    while main_size > STANDARD_MAX && count < properties.len() {
        main_size -= properties[count].len();
        count += 1;
    }
    if main_size <= STANDARD_MAX && count < properties.len() {
        let (large, small) = properties.split_at_mut(count);
        large.sort_by_key(|r| r.start);
        small.sort_by_key(|r| r.start);
        let ext = envelope(&excluding(text, root.clone(), small)).into_bytes();
        let mut main = excluding(text, root.clone(), large);
        let pos = first.range().start - root.start + 1 + qname(text, first).len();
        main.insert_str(pos, &link(&digest(&ext)));
        let standard = format!("{PACKET_START}{}{PACKET_END}", envelope(&main)).into_bytes();
        // Reintroducing namespace scopes can grow the merged XML. At the logical XMP limit
        // use a link-only standard packet, which round-trips the complete original RDF tree.
        if merge(&standard, ext.clone())
            .and_then(super::Packet::parse)
            .is_ok()
        {
            return Ok(Packets {
                standard: Cow::Owned(standard),
                extended: Some(ext),
            });
        }
    }
    let ext = envelope(bare).into_bytes();
    ensure!(ext.len() <= MAX_BYTES, "Extended XMP überschreitet 8 MiB");
    let main = format!(
        "{PACKET_START}<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><r:RDF xmlns:r=\"{RDF}\"><r:Description r:about=\"\" xmlns:n=\"{NOTE}\" n:{LINK}=\"{}\"/></r:RDF></x:xmpmeta>{PACKET_END}",
        digest(&ext)
    );
    Ok(Packets {
        standard: Cow::Owned(main.into_bytes()),
        extended: Some(ext),
    })
}
