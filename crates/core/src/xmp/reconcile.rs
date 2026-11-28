//! Reconcile two complete XMP descriptions before normalizing the output geometry.
use super::{MAX_BYTES, RDF, descriptions, document, escaped, rdf_root};
use crate::{XmpConflict, XmpConflictDetail, XmpConflictError, XmpValue, XmpValueSource};
use anyhow::{Context, Result, bail, ensure};
use oxiri::IriRef;
use roxmltree::Node;
use std::borrow::Cow;
use std::collections::{BTreeMap, btree_map::Entry};
use std::fmt::Write;
use std::sync::Arc;

const XML: &str = "http://www.w3.org/XML/1998/namespace";
type Name<'a> = (&'a str, &'a str);
type Fields<'a> = BTreeMap<Name<'a>, Value<'a>>;
type Subjects<'a> = BTreeMap<String, Fields<'a>>;

// Inspect only the requested naming field. A conflict in an unrelated property
// matters when copying the packet, but need not prevent using its title.
fn naming_fields<'a>(
    doc: &'a roxmltree::Document<'_>,
    key: Name<'a>,
    budget: &mut usize,
) -> Result<Subjects<'a>> {
    let mut found = Subjects::new();
    let rdf = rdf_root(doc)?;
    if rdf.has_tag_name((RDF, "RDF")) && !rdf.children().any(|n| n.is_element()) {
        return Ok(found);
    }
    for desc in descriptions(rdf)? {
        let subject = iri(desc, desc.attribute((RDF, "about")).unwrap_or(""), budget)?;
        let fields = found.entry(subject).or_default();
        if let Some(v) = desc.attribute(key) {
            insert(
                fields,
                key,
                literal(desc, v.into(), budget)?,
                &mut Resolution::default(),
            )?;
        }
        for child in desc.children().filter(|n| n.has_tag_name(key)) {
            ensure!(
                child
                    .descendants()
                    .filter(Node::is_element)
                    .all(|n| n.ancestors().nth(64).is_none()),
                "XMP-Namensfeld zu tief verschachtelt"
            );
            insert(
                fields,
                key,
                value(child, budget)?,
                &mut Resolution::default(),
            )?;
        }
    }
    Ok(found)
}

impl Value<'_> {
    fn name_text(&self) -> Result<Option<&str>> {
        match self {
            Self::Literal { text, .. } => Ok(Some(text.trim()).filter(|v| !v.is_empty())),
            Self::Record(f) => f
                .get(&(RDF, "value"))
                .context("XMP-Namensfeld ohne Textwert")?
                .name_text(),
            Self::Languages(items) => {
                for item in items.get("x-default").into_iter().chain(items.values()) {
                    if let Some(s) = item.name_text()? {
                        return Ok(Some(s));
                    }
                }
                Ok(None)
            }
            Self::Alternatives(items) => {
                for item in items {
                    if let Some(s) = item.name_text()? {
                        return Ok(Some(s));
                    }
                }
                Ok(None)
            }
            _ => bail!("XMP-Namensfeld enthält keinen Text"),
        }
    }
}

pub(super) fn name_text(
    native: &str,
    embedded: Option<&str>,
    key: Name<'static>,
    policy: XmpConflict,
) -> Result<Option<String>> {
    let first = document(native)?;
    let second = embedded.map(document).transpose()?;
    let mut budget = 4 * MAX_BYTES;
    let mut left = naming_fields(&first, key, &mut budget)?;
    let mut right = second
        .as_ref()
        .map(|doc| naming_fields(doc, key, &mut budget))
        .transpose()?
        .unwrap_or_default();
    // An empty about denotes the image itself. A sole named subject is also
    // unambiguous. Never combine a linked resource's title with the image.
    if left.values().chain(right.values()).all(|f| f.is_empty()) {
        return Ok(None);
    }
    let subject = if left.contains_key("") || right.contains_key("") {
        String::new()
    } else {
        let mut keys = left.keys().chain(right.keys());
        let Some(subject) = keys.next() else {
            return Ok(None);
        };
        ensure!(
            keys.all(|k| k == subject),
            "XMP hat mehrere Subjekte ohne eindeutige Bildbeschreibung"
        );
        subject.clone()
    };
    let mut fields = left.remove(&subject).unwrap_or_default();
    let supplement = right.remove(&subject).unwrap_or_default();
    let mut resolution = Resolution {
        policy,
        subject: Some(subject.into()),
        ..Default::default()
    };
    merge_fields(&mut fields, supplement, &mut resolution)?;
    resolution.check()?;
    Ok(fields
        .get(&key)
        .map(Value::name_text)
        .transpose()?
        .flatten()
        .map(str::to_owned))
}

#[derive(Default)]
struct Resolution {
    policy: XmpConflict,
    subject: Option<Arc<str>>,
    path: Vec<Arc<str>>,
    language: Option<String>,
    conflicts: Vec<XmpConflictDetail>,
    first_error: Option<String>,
}

fn expanded((ns, name): Name<'_>) -> String {
    format!("{{{ns}}}{name}")
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Value<'a> {
    Literal {
        text: Cow<'a, str>,
        lang: String,
        space: &'a str,
        datatype: Option<String>,
    },
    Uri(String),
    Record(Fields<'a>),
    Bag(BTreeMap<Self, usize>),
    Sequence(Vec<Self>),
    Alternatives(Vec<Self>),
    Languages(BTreeMap<String, Self>),
}

impl<'a> Value<'a> {
    fn numeric_literal(&self) -> Option<(u32, &str, &str, Option<&str>)> {
        let Self::Literal {
            text,
            lang,
            space,
            datatype,
        } = self
        else {
            return None;
        };
        Some((text.trim().parse().ok()?, lang, space, datatype.as_deref()))
    }

    fn reported(&self) -> XmpValue {
        match self {
            Self::Literal {
                text,
                lang,
                space,
                datatype,
            } => XmpValue::Literal {
                text: text.to_string(),
                lang: lang.clone(),
                space: space.to_string(),
                datatype: datatype.clone(),
            },
            Self::Uri(uri) => XmpValue::Uri(uri.clone()),
            Self::Record(fields) => XmpValue::Record(
                fields
                    .iter()
                    .map(|(&name, value)| (expanded(name), value.reported()))
                    .collect(),
            ),
            Self::Bag(items) => XmpValue::Bag(
                items
                    .iter()
                    .flat_map(|(v, n)| std::iter::repeat_with(|| v.reported()).take(*n))
                    .collect(),
            ),
            Self::Sequence(items) => XmpValue::Sequence(items.iter().map(Self::reported).collect()),
            Self::Alternatives(items) => {
                XmpValue::Alternatives(items.iter().map(Self::reported).collect())
            }
            Self::Languages(items) => XmpValue::Languages(
                items
                    .iter()
                    .map(|(lang, v)| (lang.clone(), v.reported()))
                    .collect(),
            ),
        }
    }

    fn preview(&self) -> String {
        let short = |text: &str| {
            let mut chars = text.chars();
            let mut snippet: String = chars.by_ref().take(64).collect();
            if chars.next().is_some() {
                snippet.push('…');
            }
            snippet
        };
        match self {
            Self::Literal {
                text,
                lang,
                datatype,
                ..
            } => {
                let mut value = format!("{:?}", short(text));
                if !lang.is_empty() {
                    value.push('@');
                    value.push_str(&short(lang));
                }
                if let Some(t) = datatype {
                    value.push_str(&format!("^^<{}>", short(t)));
                }
                value
            }
            Self::Uri(uri) => format!("<{}>", short(uri)),
            Self::Record(_) => "Struktur".into(),
            Self::Bag(items) => format!("Bag ({} verschiedene Einträge)", items.len()),
            Self::Sequence(items) => format!("Seq ({} Einträge)", items.len()),
            Self::Alternatives(items) => format!("Alt ({} Einträge)", items.len()),
            Self::Languages(items) => format!("Alt ({} Sprachen)", items.len()),
        }
    }

    fn merge(&mut self, other: Self, resolution: &mut Resolution) -> Result<()> {
        match (self, other) {
            (Self::Record(left), Self::Record(right))
                if left.contains_key(&(RDF, "value")) == right.contains_key(&(RDF, "value")) =>
            {
                merge_fields(left, right, resolution)
            }
            (Self::Record(left), right) if left.contains_key(&(RDF, "value")) => {
                insert(left, (RDF, "value"), right, resolution)
            }
            (left, Self::Record(right)) if right.contains_key(&(RDF, "value")) => {
                let plain = std::mem::replace(left, Self::Record(Fields::new()));
                *left = Self::Record(BTreeMap::from([((RDF, "value"), plain)]));
                left.merge(Self::Record(right), resolution)
            }
            (left @ Self::Alternatives(_), right @ Self::Languages(_)) if matches!(&*left, Self::Alternatives(v) if v.is_empty()) =>
            {
                *left = right;
                Ok(())
            }
            (Self::Languages(_), Self::Alternatives(v)) if v.is_empty() => Ok(()),
            (Self::Languages(left), Self::Languages(right)) => {
                for (lang, item) in right {
                    match left.entry(lang) {
                        Entry::Vacant(entry) => {
                            entry.insert(item);
                        }
                        Entry::Occupied(mut entry) => {
                            let lang = entry.key().clone();
                            resolution.language = Some(lang.clone());
                            entry
                                .get_mut()
                                .merge(item, resolution)
                                .with_context(|| format!("Sprache {lang}"))?;
                            resolution.language = None;
                        }
                    }
                }
                Ok(())
            }
            (Self::Bag(left), Self::Bag(right)) => {
                for (item, count) in right {
                    let n = left.entry(item).or_default();
                    *n = count.max(*n);
                }
                Ok(())
            }
            // Lists without language keys are a single value. Only a conflict at this
            // leaf (or between incompatible types) needs the output's source preference.
            (left, right) => {
                if *left != right {
                    resolution.record(left, right)?;
                }
                Ok(())
            }
        }
    }

    fn disagreement(&self, other: &Self) -> String {
        match (self, other) {
            (Self::Sequence(left), Self::Sequence(right))
            | (Self::Alternatives(left), Self::Alternatives(right)) => {
                if left.len() != right.len() {
                    return format!(
                        "Widersprüchliche XMP-Listenlängen {} und {}",
                        left.len(),
                        right.len()
                    );
                }
                for (pos, (a, b)) in left.iter().zip(right).enumerate() {
                    if a != b {
                        return format!(
                            "Widersprüchliche XMP-Werte an Listenposition {}: {} und {}",
                            pos + 1,
                            a.preview(),
                            b.preview()
                        );
                    }
                }
            }
            _ => {}
        }
        format!(
            "Widersprüchliche XMP-Werte: {} und {}",
            self.preview(),
            other.preview()
        )
    }
}

impl Resolution {
    fn check(&mut self) -> Result<()> {
        if let Some(message) = self.first_error.take() {
            return Err(XmpConflictError {
                message,
                conflicts: std::mem::take(&mut self.conflicts),
                orientation: None,
                destination: Default::default(),
            }
            .into());
        }
        Ok(())
    }
    fn record<'a>(&mut self, left: &mut Value<'a>, right: Value<'a>) -> Result<()> {
        let Some(subject) = &self.subject else {
            bail!("{}", left.disagreement(&right));
        };
        let native = Arc::new(left.reported());
        let tag_700 = Arc::new(right.reported());
        let (selected_source, selected_value) = match self.policy {
            XmpConflict::PreferNative => (Some(XmpValueSource::Native), Some(native.clone())),
            XmpConflict::PreferTag700 => {
                *left = right;
                (Some(XmpValueSource::Tag700), Some(tag_700.clone()))
            }
            XmpConflict::Error => {
                self.first_error.get_or_insert_with(|| {
                    format!(
                        "RDF-Bildbeschreibung {subject:?}, XMP-Eigenschaft {}{}: {}",
                        self.path.join(" / "),
                        self.language
                            .as_ref()
                            .map(|l| format!(" (Sprache {l})"))
                            .unwrap_or_default(),
                        left.disagreement(&right)
                    )
                });
                (None, None)
            }
        };
        self.conflicts.push(XmpConflictDetail {
            subject: subject.clone(),
            path: self.path.clone(),
            language: self.language.clone(),
            native,
            tag_700,
            selected_source,
            selected_value,
            normalized_text: None,
        });
        Ok(())
    }
}

fn insert<'a>(
    fields: &mut Fields<'a>,
    name: Name<'a>,
    value: Value<'a>,
    resolution: &mut Resolution,
) -> Result<()> {
    match fields.entry(name) {
        Entry::Vacant(entry) => {
            entry.insert(value);
        }
        Entry::Occupied(mut entry) => {
            if matches!(
                name,
                (super::TIFF, "Orientation" | "ImageWidth" | "ImageLength")
                    | (super::EXIF, "PixelXDimension" | "PixelYDimension")
            ) && let Some(number) = entry.get().numeric_literal()
                && value.numeric_literal() == Some(number)
            {
                return Ok(());
            }
            if resolution.subject.is_some() {
                resolution.path.push(expanded(name).into());
            }
            entry
                .get_mut()
                .merge(value, resolution)
                .with_context(|| format!("XMP-Eigenschaft {{{}}}{}", name.0, name.1))?;
            resolution.path.pop();
        }
    }
    Ok(())
}

fn merge_fields<'a>(
    fields: &mut Fields<'a>,
    other: Fields<'a>,
    resolution: &mut Resolution,
) -> Result<()> {
    for (name, value) in other {
        insert(fields, name, value, resolution)?;
    }
    Ok(())
}

fn inherited<'a>(node: Node<'a, '_>, local: &str) -> &'a str {
    node.ancestors()
        .find_map(|n| n.attribute((XML, local)))
        .unwrap_or("")
}

fn literal<'a>(node: Node<'a, '_>, text: Cow<'a, str>, budget: &mut usize) -> Result<Value<'a>> {
    let lang = inherited(node, "lang");
    *budget = budget
        .checked_sub(lang.len())
        .context("XMP-Sprachangaben überschreiten das Größenlimit")?;
    Ok(Value::Literal {
        text,
        lang: lang.to_ascii_lowercase(),
        space: inherited(node, "space"),
        datatype: None,
    })
}

// Resolve against the original XML scopes before relocating a URI into the merged packet.
fn iri(node: Node, value: &str, budget: &mut usize) -> Result<String> {
    let reference = IriRef::parse(value).context("Ungültiger RDF-Verweis")?;
    if reference.is_absolute() {
        return Ok(value.to_owned());
    }
    let bases: Vec<_> = node
        .ancestors()
        .filter_map(|n| n.attribute((XML, "base")))
        .collect();
    let mut bases = bases.into_iter().rev();
    let Some(first) = bases.next() else {
        return Ok(value.to_owned());
    };
    let mut base = IriRef::parse(first.to_owned())?;
    for part in bases.chain(std::iter::once(value)) {
        *budget = budget
            .checked_sub(base.as_str().len() + part.len())
            .context("XML-Basisverweise überschreiten das XMP-Größenlimit")?;
        base = base.resolve(&IriRef::parse(part)?)?;
    }
    Ok(base.into_inner())
}

// RDF syntax attributes are handled by their owning element. Reject other control attributes
// rather than shortening a statement (for example a document-scoped blank-node reference).
fn attribute_fields<'a>(
    node: Node<'a, '_>,
    syntax: &[&str],
    budget: &mut usize,
) -> Result<Fields<'a>> {
    let mut fields = Fields::new();
    for attr in node.attributes() {
        match (attr.namespace(), attr.name()) {
            (Some(XML), "base" | "lang" | "space") => {}
            (Some(RDF), name) if syntax.contains(&name) => {}
            (Some(RDF), "type") => {
                fields.insert((RDF, "type"), Value::Uri(iri(node, attr.value(), budget)?));
            }
            (Some(RDF), "value") => {
                fields.insert((RDF, "value"), literal(node, attr.value().into(), budget)?);
            }
            (Some(RDF | XML) | None, name) => bail!("Nicht unterstütztes XMP-Attribut {name}"),
            (Some(ns), name) => {
                fields.insert((ns, name), literal(node, attr.value().into(), budget)?);
            }
        }
    }
    Ok(fields)
}

fn children_only(node: Node) -> Result<()> {
    ensure!(
        node.children()
            .filter(Node::is_text)
            .all(|n| n.text().unwrap().trim().is_empty()),
        "Gemischter Text in einem strukturierten XMP-Wert"
    );
    Ok(())
}

fn properties<'a>(node: Node<'a, '_>, fields: &mut Fields<'a>, budget: &mut usize) -> Result<()> {
    children_only(node)?;
    for child in node.children().filter(Node::is_element) {
        let name = child.tag_name();
        let ns = name
            .namespace()
            .context("XMP-Eigenschaft ohne Namensraum")?;
        let field = value(child, budget)
            .with_context(|| format!("XMP-Eigenschaft {{{ns}}}{}", name.name()))?;
        insert(fields, (ns, name.name()), field, &mut Resolution::default())?;
    }
    Ok(())
}

fn array<'a>(node: Node<'a, '_>, budget: &mut usize) -> Result<Value<'a>> {
    children_only(node)?;
    ensure!(
        attribute_fields(node, &[], budget)?.is_empty(),
        "Unerwartetes XMP-Arrayattribut"
    );
    let mut items = Vec::new();
    for item in node.children().filter(Node::is_element) {
        ensure!(
            item.has_tag_name((RDF, "li")),
            "Ungültiger XMP-Listeneintrag"
        );
        items.push(value(item, budget)?);
    }
    Ok(match node.tag_name().name() {
        "Bag" => {
            let mut counts = BTreeMap::new();
            for item in items {
                *counts.entry(item).or_default() += 1;
            }
            Value::Bag(counts)
        }
        "Seq" => Value::Sequence(items),
        "Alt"
            if !items.is_empty()
                && items
                    .iter()
                    .all(|v| matches!(v, Value::Literal { lang, .. } if !lang.is_empty())) =>
        {
            let mut langs = BTreeMap::new();
            for mut item in items {
                let Value::Literal { lang, .. } = &mut item else {
                    unreachable!()
                };
                // The map key owns the language qualifier in this representation.
                let key = std::mem::take(lang);
                ensure!(
                    langs.insert(key, item).is_none(),
                    "Doppelte Sprache in XMP-Alternativen"
                );
            }
            Value::Languages(langs)
        }
        "Alt" => Value::Alternatives(items),
        _ => unreachable!(),
    })
}

fn value<'a>(node: Node<'a, '_>, budget: &mut usize) -> Result<Value<'a>> {
    let mut fields = attribute_fields(node, &["resource", "parseType", "datatype"], budget)?;
    let mut elements = node.children().filter(Node::is_element);
    let first = elements.next();
    if let Some(parse_type) = node.attribute((RDF, "parseType")) {
        ensure!(
            parse_type == "Resource"
                && !node.has_attribute((RDF, "resource"))
                && !node.has_attribute((RDF, "datatype")),
            "Nicht unterstützter XMP-rdf:parseType"
        );
        properties(node, &mut fields, budget)?;
        return Ok(Value::Record(fields));
    }
    if let Some(resource) = node.attribute((RDF, "resource")) {
        children_only(node)?;
        ensure!(
            first.is_none() && !node.has_attribute((RDF, "datatype")),
            "Mehrdeutiger XMP-Ressourcenwert"
        );
        let uri = Value::Uri(iri(node, resource, budget)?);
        if fields.is_empty() {
            return Ok(uri);
        }
        insert(&mut fields, (RDF, "value"), uri, &mut Resolution::default())?;
        return Ok(Value::Record(fields));
    }
    if let Some(child) = first {
        children_only(node)?;
        ensure!(
            elements.next().is_none()
                && fields.is_empty()
                && !node.has_attribute((RDF, "datatype")),
            "Mehrdeutiger strukturierter XMP-Wert"
        );
        if child.tag_name().namespace() == Some(RDF)
            && matches!(child.tag_name().name(), "Bag" | "Seq" | "Alt")
        {
            return array(child, budget);
        }
        let mut nested = attribute_fields(child, &[], budget)?;
        if !child.has_tag_name((RDF, "Description")) {
            let tag = child.tag_name();
            let ns = tag.namespace().context("XMP-Strukturtyp ohne Namensraum")?;
            ensure!(ns != RDF, "Nicht unterstützter RDF-Strukturtyp");
            *budget = budget
                .checked_sub(ns.len() + tag.name().len())
                .context("XMP-Strukturtypen überschreiten das Größenlimit")?;
            insert(
                &mut nested,
                (RDF, "type"),
                Value::Uri(format!("{ns}{}", tag.name())),
                &mut Resolution::default(),
            )?;
        }
        properties(child, &mut nested, budget)?;
        return Ok(Value::Record(nested));
    }
    if !fields.is_empty() {
        children_only(node)?;
        ensure!(
            !node.has_attribute((RDF, "datatype")),
            "Mehrdeutiger XMP-Datentyp"
        );
        return Ok(Value::Record(fields));
    }
    let text = node
        .children()
        .filter(Node::is_text)
        .filter_map(|n| n.text())
        .collect::<String>();
    if let Some(datatype) = node.attribute((RDF, "datatype")) {
        return Ok(Value::Literal {
            text: text.into(),
            lang: String::new(),
            space: inherited(node, "space"),
            datatype: Some(iri(node, datatype, budget)?),
        });
    }
    literal(node, text.into(), budget)
}

fn subjects<'a>(doc: &'a roxmltree::Document<'_>, budget: &mut usize) -> Result<Subjects<'a>> {
    let mut subjects = Subjects::new();
    ensure!(
        doc.descendants()
            .filter(Node::is_element)
            .all(|n| n.ancestors().nth(64).is_none()),
        "XMP-Struktur zum Zusammenführen zu tief verschachtelt"
    );
    for desc in descriptions(rdf_root(doc)?)? {
        let subject = iri(desc, desc.attribute((RDF, "about")).unwrap_or(""), budget)?;
        let fields = subjects.entry(subject.clone()).or_default();
        let attrs = attribute_fields(desc, &["about"], budget)?;
        merge_fields(fields, attrs, &mut Resolution::default())
            .and_then(|()| properties(desc, fields, budget))
            .with_context(|| format!("RDF-Bildbeschreibung {subject:?}"))?;
    }
    Ok(subjects)
}

pub(super) fn merge(
    native: &str,
    embedded: &str,
    policy: XmpConflict,
) -> Result<(Vec<u8>, Vec<XmpConflictDetail>)> {
    let native = document(native)?;
    let embedded = document(embedded)?;
    let mut budget = 4 * MAX_BYTES;
    // A source preference can resolve disagreements between packets only. Parse and
    // validate repeated properties within each packet before combining the two maps.
    let mut combined = subjects(&native, &mut budget)?;
    let supplement = subjects(&embedded, &mut budget)?;
    let mut resolution = Resolution {
        policy,
        ..Default::default()
    };
    for (subject, fields) in supplement {
        resolution.subject = Some(Arc::from(subject.as_str()));
        merge_fields(
            combined.entry(subject.clone()).or_default(),
            fields,
            &mut resolution,
        )
        .with_context(|| format!("RDF-Bildbeschreibung {subject:?}"))?;
    }
    resolution.check()?;
    Ok((serialize(combined)?, resolution.conflicts))
}

// Allocate each namespace one prefix across both inputs. A prefix reused by a different
// schema in tag 700 must not change the identity of any copied field.
#[derive(Default)]
struct Writer<'a> {
    namespaces: BTreeMap<&'a str, usize>,
    body: String,
}

impl<'a> Writer<'a> {
    fn element(
        &mut self,
        (ns, name): Name<'a>,
        value: &Value<'a>,
        language: Option<&str>,
    ) -> Result<()> {
        let prefix = match ns {
            RDF => "rdf".to_owned(),
            XML => "xml".to_owned(),
            uri => {
                let next = self.namespaces.len();
                format!("p{}", self.namespaces.entry(uri).or_insert(next))
            }
        };
        let tag = format!("{prefix}:{name}");
        write!(self.body, "<{tag}")?;
        match value {
            Value::Literal {
                text,
                lang,
                space,
                datatype,
            } => {
                if let Some(lang) = language.or_else(|| (!lang.is_empty()).then_some(lang.as_str()))
                {
                    write!(self.body, " xml:lang=\"{}\"", escaped(lang))?;
                }
                if !space.is_empty() {
                    write!(self.body, " xml:space=\"{}\"", escaped(space))?;
                }
                if let Some(t) = datatype {
                    write!(self.body, " rdf:datatype=\"{}\"", escaped(t))?;
                }
                write!(
                    self.body,
                    ">{}",
                    text.replace('&', "&amp;")
                        .replace('<', "&lt;")
                        .replace('>', "&gt;")
                        .replace('\r', "&#13;")
                )?;
            }
            Value::Uri(uri) => {
                write!(self.body, " rdf:resource=\"{}\"/>", escaped(uri))?;
                return self.check_size();
            }
            Value::Record(fields) => {
                self.body.push_str(" rdf:parseType=\"Resource\">");
                self.fields(fields)?;
            }
            Value::Bag(counts) => {
                self.body.push_str("><rdf:Bag>");
                for (item, count) in counts {
                    for _ in 0..*count {
                        self.element((RDF, "li"), item, None)?;
                    }
                }
                self.body.push_str("</rdf:Bag>");
            }
            Value::Languages(langs) => {
                self.body.push_str("><rdf:Alt>");
                if let Some(item) = langs.get("x-default") {
                    self.element((RDF, "li"), item, Some("x-default"))?;
                }
                for (lang, item) in langs
                    .iter()
                    .filter(|(lang, _)| lang.as_str() != "x-default")
                {
                    self.element((RDF, "li"), item, Some(lang))?;
                }
                self.body.push_str("</rdf:Alt>");
            }
            Value::Sequence(items) | Value::Alternatives(items) => {
                let kind = if matches!(value, Value::Sequence(_)) {
                    "Seq"
                } else {
                    "Alt"
                };
                write!(self.body, "><rdf:{kind}>")?;
                for item in items {
                    self.element((RDF, "li"), item, None)?;
                }
                write!(self.body, "</rdf:{kind}>")?;
            }
        }
        write!(self.body, "</{tag}>")?;
        self.check_size()
    }

    fn fields(&mut self, fields: &Fields<'a>) -> Result<()> {
        // XMP qualified values put rdf:value before the qualifier fields.
        if let Some(value) = fields.get(&(RDF, "value")) {
            self.element((RDF, "value"), value, None)?;
        }
        for (&name, value) in fields {
            if name != (RDF, "value") {
                self.element(name, value, None)?;
            }
        }
        Ok(())
    }

    fn check_size(&self) -> Result<()> {
        ensure!(
            self.body.len() <= MAX_BYTES,
            "Zusammengeführtes XMP überschreitet 8 MiB"
        );
        Ok(())
    }
}

fn serialize(subjects: BTreeMap<String, Fields>) -> Result<Vec<u8>> {
    let mut writer = Writer::default();
    for (subject, fields) in &subjects {
        write!(
            writer.body,
            "<rdf:Description rdf:about=\"{}\">",
            escaped(subject)
        )?;
        writer.fields(fields)?;
        writer.body.push_str("</rdf:Description>");
        writer.check_size()?;
    }
    let mut xml = format!("<rdf:RDF xmlns:rdf=\"{RDF}\"");
    for (uri, index) in writer.namespaces {
        write!(xml, " xmlns:p{index}=\"{}\"", escaped(uri))?;
    }
    xml.push('>');
    xml.push_str(&writer.body);
    xml.push_str("</rdf:RDF>");
    ensure!(
        xml.len() <= MAX_BYTES,
        "Zusammengeführtes XMP überschreitet 8 MiB"
    );
    Ok(xml.into_bytes())
}
