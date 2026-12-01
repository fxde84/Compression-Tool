use super::{MAX_BYTES, RDF, TIFF, document, rdf_root};
use anyhow::{Context, Result, ensure};
use roxmltree::Node;
use std::ops::Range;

const DC: &str = "http://purl.org/dc/elements/1.1/";
const XML: &str = "http://www.w3.org/XML/1998/namespace";

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(attrs: &str, content: &str) -> String {
        format!(
            r#"<r:Description xmlns:r="{RDF}" xmlns:d="{DC}" {attrs}>{content}</r:Description>"#
        )
    }

    #[test]
    fn literal_and_attribute_replacements_preserve_untouched_xml() -> Result<()> {
        let raw = packet(
            "d:rights='Old &amp; More' keep='verbatim'",
            "<d:rights><![CDATA[Old & More]]></d:rights>",
        );
        let found = Rights::read(Some(raw.as_bytes()))?;
        assert_eq!(found.value.as_deref(), Some("Old & More"));
        let desired = "© O'Brien & Müller <x>\nZeile 2";
        let edited = found.updated(Some(raw.as_bytes()), desired)?.unwrap();
        assert_eq!(Rights::read(Some(&edited))?.value.as_deref(), Some(desired));
        assert!(std::str::from_utf8(&edited)?.contains("keep='verbatim'"));
        Ok(())
    }

    #[test]
    fn fills_empty_scalar_and_empty_rdf_alternatives() -> Result<()> {
        for content in [
            "<d:rights/>",
            "<d:rights><r:Alt/></d:rights>",
            "<d:rights><r:Alt> </r:Alt></d:rights>",
        ] {
            let raw = packet("", content);
            let found = Rights::read(Some(raw.as_bytes()))?;
            assert!(found.value.is_none());
            let edited = found.updated(Some(raw.as_bytes()), "Müller")?.unwrap();
            assert_eq!(
                Rights::read(Some(&edited))?.value.as_deref(),
                Some("Müller")
            );
        }
        Ok(())
    }

    #[test]
    fn synchronized_languages_can_change_and_translations_survive() -> Result<()> {
        let raw = packet(
            "",
            "<d:rights><r:Alt><r:li xml:lang='de'>Alt</r:li><r:li xml:lang='x-default'>Alt</r:li></r:Alt></d:rights>",
        );
        let rights = Rights::read(Some(raw.as_bytes()))?;
        let edited = rights.updated(Some(raw.as_bytes()), "Neu")?.unwrap();
        assert_eq!(std::str::from_utf8(&edited)?.matches(">Neu<").count(), 2);

        let translated = raw.replace("'de'>Alt", "'de'>Übersetzung");
        let rights = Rights::read(Some(translated.as_bytes()))?;
        assert_eq!(rights.value.as_deref(), Some("Alt"));
        assert!(
            rights
                .updated(Some(translated.as_bytes()), "Alt")?
                .is_none()
        );
        assert!(rights.updated(Some(translated.as_bytes()), "Neu").is_err());
        Ok(())
    }

    #[test]
    fn adds_native_rights_to_new_and_existing_packets() -> Result<()> {
        let empty = format!(r#"<r:Description xmlns:r="{RDF}" keep='verbatim'/>"#);
        let full = packet("keep='verbatim'", "<d:title>Autumn</d:title>");
        for original in [None, Some(empty.as_bytes()), Some(full.as_bytes())] {
            let desired = "© Müller & Co.";
            let updated = add_dc_rights(original, desired)?;
            let rights = Rights::read(Some(&updated))?;
            assert!(rights.has_dc_rights);
            assert_eq!(rights.value.as_deref(), Some(desired));
            let xml = std::str::from_utf8(&updated)?;
            assert!(xml.contains(r#"xml:lang="x-default""#));
            if original.is_some() {
                assert!(xml.contains("keep='verbatim'"));
            }
            if original == Some(full.as_bytes()) {
                assert!(xml.contains("<d:title>Autumn</d:title>"));
            }
        }
        Ok(())
    }
}

struct Literal {
    range: Range<usize>,
    text: String,
    empty_element: Option<String>,
    insert_default: bool,
}

#[derive(Default)]
pub(crate) struct Rights {
    pub value: Option<String>,
    pub has_iptc_digest: bool,
    pub has_dc_rights: bool,
    pub has_dc_value: bool,
    literals: Vec<Literal>,
}

fn literal(node: Node<'_, '_>, xml: &str) -> Result<Literal> {
    ensure!(
        node.children().all(|n| n.is_text())
            && node.attributes().all(|attr| (attr.namespace() == Some(XML)
                && matches!(attr.name(), "lang" | "space"))
                || (attr.namespace() == Some(RDF) && attr.name() == "datatype")),
        "Nicht unterstützte strukturierte XMP-Copyright-Angabe"
    );
    let range = node.range();
    let element = &xml[range.clone()];
    if element.ends_with("/>") {
        let name = element[1..]
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap();
        return Ok(Literal {
            range: range.end - 2..range.end,
            text: String::new(),
            empty_element: Some(name.into()),
            insert_default: false,
        });
    }
    // A quoted XML attribute value may itself contain '>'.
    let mut quote = None;
    let open = element
        .char_indices()
        .find_map(|(i, c)| {
            if quote == Some(c) {
                quote = None;
            } else if quote.is_none() {
                if matches!(c, '\'' | '"') {
                    quote = Some(c);
                } else if c == '>' {
                    return Some(i + 1);
                }
            }
            None
        })
        .context("Ungültiges XMP-Copyright-Element")?;
    let close = element.rfind("</").context("XMP-Copyright-Endtag fehlt")?;
    let text: String = node.children().filter_map(|n| n.text()).collect();
    Ok(Literal {
        range: range.start + open..range.start + close,
        text,
        empty_element: None,
        insert_default: false,
    })
}

/// Insert the native dc:rights property understood by Windows and other IPTC/XMP readers.
/// Preserve packet wrappers, namespace spellings and all other original XML bytes.
pub(crate) fn add_dc_rights(original: Option<&[u8]>, desired: &str) -> Result<Vec<u8>> {
    const EMPTY: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about=""/></rdf:RDF></x:xmpmeta>"#;
    let raw = original.unwrap_or(EMPTY.as_bytes());
    let xml = std::str::from_utf8(raw)?;
    let doc = document(xml)?;
    let rdf = rdf_root(&doc)?;
    let needs_description = rdf.has_tag_name((RDF, "RDF")) && rdf.first_element_child().is_none();
    let desc = if needs_description || rdf.has_tag_name((RDF, "Description")) {
        rdf
    } else {
        let descs = super::descriptions(rdf)?;
        if let Some(image) = descs
            .iter()
            .find(|n| n.attribute((RDF, "about")).unwrap_or("").is_empty())
        {
            *image
        } else {
            let subject = descs[0].attribute((RDF, "about"));
            ensure!(
                descs.iter().all(|n| n.attribute((RDF, "about")) == subject),
                "XMP-Copyright kann keinem eindeutigen Bildsubjekt zugeordnet werden"
            );
            descs[0]
        }
    };
    ensure!(
        desired.len() <= MAX_BYTES,
        "Geändertes XMP-Paket überschreitet 8 MiB"
    );
    let desired = super::escaped(desired).replace('>', "&gt;");
    let mut property = format!(
        r#"<dc:rights xmlns:dc="{DC}"><rdf:Alt xmlns:rdf="{RDF}"><rdf:li xml:lang="x-default">{desired}</rdf:li></rdf:Alt></dc:rights>"#
    );
    if needs_description {
        property = format!(
            r#"<rdf:Description xmlns:rdf="{RDF}" rdf:about="">{property}</rdf:Description>"#
        );
    }
    let range = desc.range();
    let element = &xml[range.clone()];
    let (replace, added) = if element.ends_with("/>") {
        let name = element[1..]
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap();
        (range.end - 2..range.end, format!(">{property}</{name}>"))
    } else {
        let end = range.start
            + element
                .rfind("</")
                .context("Endtag der XMP-Bildbeschreibung fehlt")?;
        (end..end, property)
    };
    ensure!(
        raw.len() - replace.len() + added.len() <= MAX_BYTES,
        "Geändertes XMP-Paket überschreitet 8 MiB"
    );
    let mut output = raw[..replace.start].to_vec();
    output.extend_from_slice(added.as_bytes());
    output.extend_from_slice(&raw[replace.end..]);
    Ok(output)
}

impl Rights {
    fn add_value(&mut self, value: &str, dc_rights: bool) -> Result<()> {
        if !value.trim().is_empty() {
            self.has_dc_value |= dc_rights;
            ensure!(
                self.value.as_deref().is_none_or(|old| old == value),
                "Widersprüchliche Copyright-Felder im XMP-Paket"
            );
            self.value = Some(value.to_owned());
        }
        Ok(())
    }

    pub fn read(bytes: Option<&[u8]>) -> Result<Self> {
        let mut found = Self::default();
        let Some(bytes) = bytes else {
            return Ok(found);
        };
        let xml = std::str::from_utf8(bytes).context("XMP-Copyright benötigt UTF-8")?;
        let doc = document(xml)?;
        let digest = ("http://ns.adobe.com/photoshop/1.0/", "LegacyIPTCDigest");
        found.has_iptc_digest = doc
            .descendants()
            .any(|node| node.has_tag_name(digest) || node.has_attribute(digest));
        let rdf = rdf_root(&doc)?;
        let descriptions = if rdf.has_tag_name((RDF, "Description")) {
            vec![rdf]
        } else {
            rdf.children().filter(Node::is_element).collect()
        };
        let has_image = descriptions
            .iter()
            .any(|n| n.attribute((RDF, "about")).unwrap_or("").is_empty());
        let subject = descriptions
            .first()
            .and_then(|n| n.attribute((RDF, "about")))
            .unwrap_or("");
        let ambiguous = !has_image
            && descriptions
                .iter()
                .any(|n| n.attribute((RDF, "about")).unwrap_or("") != subject);
        for desc in descriptions {
            let about = desc.attribute((RDF, "about")).unwrap_or("");
            if has_image && !about.is_empty() {
                continue;
            }
            for key in [(DC, "rights"), (TIFF, "Copyright")] {
                if desc.attribute(key).is_none() && !desc.children().any(|n| n.has_tag_name(key)) {
                    continue;
                }
                ensure!(!ambiguous, "XMP-Copyright hat mehrere Bildsubjekte");
                found.has_dc_rights |= key == (DC, "rights");
                if let Some(attr) = desc.attribute_node(key) {
                    found.add_value(attr.value(), key == (DC, "rights"))?;
                    found.literals.push(Literal {
                        range: attr.range_value(),
                        text: attr.value().into(),
                        empty_element: None,
                        insert_default: false,
                    });
                }
                for prop in desc.children().filter(|n| n.has_tag_name(key)) {
                    let Some(alt) = prop.first_element_child() else {
                        let field = literal(prop, xml)?;
                        found.add_value(&field.text, key == (DC, "rights"))?;
                        found.literals.push(field);
                        continue;
                    };
                    ensure!(
                        alt.has_tag_name((RDF, "Alt"))
                            && prop.children().filter(Node::is_element).count() == 1,
                        "XMP-Copyright enthält eine nicht unterstützte RDF-Struktur"
                    );
                    let mut primary = None;
                    let start = found.literals.len();
                    for li in alt.children().filter(Node::is_element) {
                        ensure!(
                            li.has_tag_name((RDF, "li")),
                            "Ungültige XMP-Copyright-Sprachalternative"
                        );
                        if li.attribute((XML, "lang")) == Some("x-default") {
                            ensure!(
                                primary.replace(found.literals.len()).is_none(),
                                "Doppeltes x-default im XMP-Copyright"
                            );
                        }
                        found.literals.push(literal(li, xml)?);
                    }
                    if found.literals.len() == start {
                        let mut field = literal(alt, xml)?;
                        ensure!(
                            field.text.trim().is_empty(),
                            "Ungültiger Text in leeren XMP-Copyright-Alternativen"
                        );
                        field.insert_default = true;
                        found.literals.push(field);
                        continue;
                    }
                    let value = primary
                        .map(|i| &found.literals[i])
                        .filter(|l| !l.text.trim().is_empty())
                        .or_else(|| {
                            found.literals[start..]
                                .iter()
                                .find(|l| !l.text.trim().is_empty())
                        });
                    if let Some(value) = value.map(|l| l.text.clone()) {
                        found.add_value(&value, key == (DC, "rights"))?;
                    }
                }
            }
        }
        Ok(found)
    }

    pub fn updated(&self, original: Option<&[u8]>, desired: &str) -> Result<Option<Vec<u8>>> {
        let equal = self.value.as_deref() == Some(desired);
        let mut fields: Vec<_> = self
            .literals
            .iter()
            .filter(|l| !equal || l.text.trim().is_empty())
            .collect();
        if fields.is_empty() {
            return Ok(None);
        }
        ensure!(
            fields
                .iter()
                .all(|l| l.text.trim().is_empty() || Some(&l.text) == self.value.as_ref()),
            "XMP-Copyright enthält unterschiedliche Sprachfassungen; eine eindeutige Ersetzung ist nicht möglich"
        );
        ensure!(
            desired.len() <= MAX_BYTES,
            "Geändertes XMP-Paket überschreitet 8 MiB"
        );
        let escaped = super::escaped(desired)
            .replace('\'', "&apos;")
            .replace('>', "&gt;");
        let packet = original.context("XMP-Quellpaket fehlt")?;
        fields.sort_by_key(|l| l.range.start);
        let mut output = Vec::new();
        let mut cursor = 0;
        for field in fields {
            output.extend_from_slice(&packet[cursor..field.range.start]);
            if field.empty_element.is_some() {
                output.push(b'>');
            }
            if field.insert_default {
                output.extend_from_slice(br#"<rdf:li xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xml:lang="x-default">"#);
            }
            output.extend_from_slice(escaped.as_bytes());
            if field.insert_default {
                output.extend_from_slice(b"</rdf:li>");
            }
            if let Some(name) = &field.empty_element {
                output.extend_from_slice(b"</");
                output.extend_from_slice(name.as_bytes());
                output.push(b'>');
            }
            ensure!(
                output.len() <= MAX_BYTES,
                "Geändertes XMP-Paket überschreitet 8 MiB"
            );
            cursor = field.range.end;
        }
        output.extend_from_slice(&packet[cursor..]);
        ensure!(
            output.len() <= MAX_BYTES,
            "Geändertes XMP-Paket überschreitet 8 MiB"
        );
        Ok(Some(output))
    }
}
