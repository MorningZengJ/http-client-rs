use std::path::Path;

use reqwest::header::{HeaderName as HeaderNameCheck, HeaderValue as HeaderValueCheck};
use serde::Deserialize as DeserializeDerive;
use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};

use crate::error::{HttpcError, Result};

/// A headers map collected as ordered `(name, value)` pairs. Hand-rolled
/// deserialization (instead of `#[serde(flatten)]`, which none of the
/// three format crates support reliably and which conflicts with
/// `deny_unknown_fields`): streams every key — catching duplicate keys
/// even in JSON, where `serde_json::Value` would keep the last silently.
#[derive(Debug, Default)]
pub(crate) struct RawHeaders {
    pub(crate) entries: Vec<(String, Scalar)>,
}

impl<'de> DeserializeDerive<'de> for RawHeaders {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct HeadersVisitor;

        impl<'de> Visitor<'de> for HeadersVisitor {
            type Value = RawHeaders;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a map of header names to values")
            }

            fn visit_map<A: MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                let mut entries: Vec<(String, Scalar)> = Vec::new();
                while let Some(key) = map.next_key::<String>()? {
                    if entries.iter().any(|(known, _)| *known == key) {
                        return Err(de::Error::custom(format!("duplicate header {key:?}")));
                    }
                    let value = map.next_value::<Scalar>()?;
                    entries.push((key, value));
                }
                Ok(RawHeaders { entries })
            }
        }

        // Non-map inputs (string, list, …) fall through to the visitor's
        // default "invalid type" errors, naming the actual kind.
        deserializer.deserialize_map(HeadersVisitor)
    }
}

impl RawHeaders {
    /// Validate names/values and produce ordered pairs.
    pub(crate) fn into_pairs(self, path: &Path, where_: &str) -> Result<Vec<(String, String)>> {
        let mut seen: Vec<String> = Vec::new();
        let mut pairs = Vec::with_capacity(self.entries.len());
        for (name, value) in self.entries {
            let name = name.trim().to_string();
            if name.is_empty() {
                return Err(headers_error(path, format!("{where_}: empty header name")));
            }
            if HeaderNameCheck::from_bytes(name.as_bytes()).is_err() {
                return Err(headers_error(
                    path,
                    format!("{where_}: invalid header name {name:?}"),
                ));
            }
            let lower = name.to_ascii_lowercase();
            if seen.contains(&lower) {
                return Err(headers_error(
                    path,
                    format!("{where_}: duplicate header {name:?}"),
                ));
            }
            seen.push(lower);
            let value = value.into_string(path, where_, &name)?;
            if HeaderValueCheck::from_str(&value).is_err() {
                return Err(headers_error(
                    path,
                    format!("{where_}: invalid value for header {name:?}"),
                ));
            }
            pairs.push((name, value));
        }
        Ok(pairs)
    }
}

/// One `rules` entry. `method` accepts a single string or a list;
/// `url` is a regex pattern compiled at load time; both are optional
/// and AND-ed. Values are coerced like environment files: numbers and
/// booleans become text, `null` becomes the empty string.
#[derive(Debug, DeserializeDerive)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawRule {
    #[serde(default)]
    pub(crate) method: Option<MethodMatcher>,
    #[serde(default)]
    pub(crate) url: Option<String>,
    #[serde(default, rename = "override")]
    pub(crate) force_override: bool,
    #[serde(default)]
    pub(crate) headers: RawHeaders,
}

/// `method: POST` or `method: [POST, PUT]`.
#[derive(Debug, DeserializeDerive)]
#[serde(untagged)]
pub(crate) enum MethodMatcher {
    One(String),
    Many(Vec<String>),
}

/// String, number, boolean or null — coerced to text like environment
/// files (`json_scalar_to_string`). Mappings and sequences are captured
/// as [`Scalar::Structured`] and rejected in `into_pairs`, where the
/// header name is known. Hand-rolled via `deserialize_any` so all three
/// format crates behave identically.
#[derive(Debug)]
pub(crate) enum Scalar {
    Text(String),
    Number(String),
    Flag(bool),
    Nothing,
    /// A mapping or sequence where a scalar was expected. The error is
    /// raised later so it can name the offending header.
    Structured(StructuredKind),
}

/// The kind of structured value, kept solely for the error message.
#[derive(Debug, Clone, Copy)]
pub(crate) enum StructuredKind {
    Mapping,
    Sequence,
}

impl StructuredKind {
    fn describe(self) -> &'static str {
        match self {
            Self::Mapping => "a mapping",
            Self::Sequence => "a list",
        }
    }
}

impl<'de> DeserializeDerive<'de> for Scalar {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct ScalarVisitor;

        impl<'de> Visitor<'de> for ScalarVisitor {
            type Value = Scalar;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a string, number, boolean or null")
            }

            fn visit_str<E: de::Error>(self, text: &str) -> std::result::Result<Scalar, E> {
                Ok(Scalar::Text(text.to_string()))
            }

            fn visit_string<E: de::Error>(self, text: String) -> std::result::Result<Scalar, E> {
                Ok(Scalar::Text(text))
            }

            fn visit_u64<E: de::Error>(self, n: u64) -> std::result::Result<Scalar, E> {
                Ok(Scalar::Number(n.to_string()))
            }

            fn visit_i64<E: de::Error>(self, n: i64) -> std::result::Result<Scalar, E> {
                Ok(Scalar::Number(n.to_string()))
            }

            fn visit_u128<E: de::Error>(self, n: u128) -> std::result::Result<Scalar, E> {
                Ok(Scalar::Number(n.to_string()))
            }

            fn visit_i128<E: de::Error>(self, n: i128) -> std::result::Result<Scalar, E> {
                Ok(Scalar::Number(n.to_string()))
            }

            fn visit_f64<E: de::Error>(self, n: f64) -> std::result::Result<Scalar, E> {
                // serde_json's Number gives the shortest round-trip
                // text; NaN/∞ (JSON-illegal but possible from other
                // formats) fall back to plain Display.
                let text = match serde_json::Number::from_f64(n) {
                    Some(number) => number.to_string(),
                    None => n.to_string(),
                };
                Ok(Scalar::Number(text))
            }

            fn visit_bool<E: de::Error>(self, flag: bool) -> std::result::Result<Scalar, E> {
                Ok(Scalar::Flag(flag))
            }

            fn visit_unit<E: de::Error>(self) -> std::result::Result<Scalar, E> {
                Ok(Scalar::Nothing)
            }

            fn visit_none<E: de::Error>(self) -> std::result::Result<Scalar, E> {
                Ok(Scalar::Nothing)
            }

            /// Consume the mapping and report it later with the header
            /// name attached (a YAML value like `{{var}}` lands here).
            fn visit_map<A: MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                while map
                    .next_entry::<de::IgnoredAny, de::IgnoredAny>()?
                    .is_some()
                {}
                Ok(Scalar::Structured(StructuredKind::Mapping))
            }

            /// Consume the sequence and report it later with the header
            /// name attached.
            fn visit_seq<A: SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                while seq.next_element::<de::IgnoredAny>()?.is_some() {}
                Ok(Scalar::Structured(StructuredKind::Sequence))
            }

            fn visit_some<D: Deserializer<'de>>(
                self,
                deserializer: D,
            ) -> std::result::Result<Scalar, D::Error> {
                deserializer.deserialize_any(ScalarVisitor)
            }
        }

        deserializer.deserialize_any(ScalarVisitor)
    }
}

impl Scalar {
    pub(crate) fn into_string(self, path: &Path, where_: &str, name: &str) -> Result<String> {
        let text = match self {
            Scalar::Text(text) => text,
            Scalar::Number(text) => text,
            Scalar::Flag(flag) => flag.to_string(),
            Scalar::Nothing => String::new(),
            Scalar::Structured(kind) => {
                return Err(headers_error(
                    path,
                    format!(
                        "{where_}: header {name:?} is {}, not a string; \
                         header values must be plain strings - quote template \
                         values, e.g. '{{{{token}}}}'",
                        kind.describe()
                    ),
                ));
            }
        };
        if !text.contains('\n') {
            return Ok(text);
        }
        // Multi-line values are almost always a quoting mistake and
        // would fail HeaderValue validation anyway — reject with a
        // message that names the location.
        Err(headers_error(
            path,
            format!("{where_}: header values must be single-line"),
        ))
    }
}

/// The whole file: top-level headers plus conditional rules.
#[derive(Debug, DeserializeDerive)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawFile {
    #[serde(default)]
    pub(crate) headers: RawHeaders,
    #[serde(default)]
    pub(crate) rules: Vec<RawRule>,
}

/// Build a [`HttpcError::HeadersFile`] with the file's canonical spelling.
pub(crate) fn headers_error(path: &Path, message: impl Into<String>) -> HttpcError {
    HttpcError::HeadersFile {
        path: path.to_path_buf(),
        message: message.into(),
    }
}
