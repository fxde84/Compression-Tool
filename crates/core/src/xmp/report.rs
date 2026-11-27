use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

/// RDF values are tagged so a URI, literal and ordered list remain distinguishable in JSON.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum XmpValue {
    Literal {
        text: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        lang: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        space: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        datatype: Option<String>,
    },
    Uri(String),
    Record(BTreeMap<String, XmpValue>),
    Bag(Vec<XmpValue>),
    Sequence(Vec<XmpValue>),
    Alternatives(Vec<XmpValue>),
    Languages(BTreeMap<String, XmpValue>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum XmpValueSource {
    Native,
    #[serde(rename = "tag_700")]
    Tag700,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct XmpConflictDetail {
    pub subject: Arc<str>,
    pub path: Vec<Arc<str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    pub native: Arc<XmpValue>,
    pub tag_700: Arc<XmpValue>,
    pub selected_source: Option<XmpValueSource>,
    pub selected_value: Option<Arc<XmpValue>>,
    /// Text written after normalizing a top-level geometry field for this output.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normalized_text: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct XmpOrientationConflict {
    pub native: u8,
    pub tag_700: u8,
}

#[derive(Clone, Debug)]
pub struct XmpConflictError {
    pub(crate) message: String,
    pub destination: PathBuf,
    pub conflicts: Vec<XmpConflictDetail>,
    pub orientation: Option<XmpOrientationConflict>,
}

impl fmt::Display for XmpConflictError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for XmpConflictError {}
