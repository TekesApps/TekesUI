//! Protocol-agnostic values, RFC 6901 JSON Pointer paths, evaluation scopes, and data operations.

use std::collections::BTreeMap;
use std::fmt;

use crate::error::{RuntimeError, RuntimeErrorKind};

/// Opaque component metadata. Integers retain their full range without
/// passing through the expression engine's floating-point representation.
#[derive(Clone, Debug, PartialEq)]
pub enum MetadataValue {
    Null,
    Bool(bool),
    I64(i64),
    U64(u64),
    F64(f64),
    String(String),
    Array(Vec<MetadataValue>),
    Object(BTreeMap<String, MetadataValue>),
}

/// Normalized JSON-like value stored inside the runtime data model.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum DynamicValue {
    #[default]
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<DynamicValue>),
    Object(BTreeMap<String, DynamicValue>),
}

impl DynamicValue {
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(v) => Some(v.as_str()),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[DynamicValue]> {
        match self {
            Self::Array(v) => Some(v.as_slice()),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&BTreeMap<String, DynamicValue>> {
        match self {
            Self::Object(v) => Some(v),
            _ => None,
        }
    }

    /// Maximum container nesting depth. Scalar values have depth `0`.
    pub fn depth(&self) -> usize {
        self.depth_bounded(usize::MAX).unwrap_or(usize::MAX)
    }

    /// Check nesting depth without risking unbounded stack growth on deep inputs.
    pub fn depth_bounded(&self, limit: usize) -> Result<usize, usize> {
        let mut stack = vec![(self, 0usize)];
        let mut max_depth = 0usize;
        while let Some((value, depth)) = stack.pop() {
            if depth > limit {
                return Err(depth);
            }
            if depth > max_depth {
                max_depth = depth;
            }
            match value {
                Self::Array(items) => {
                    for item in items {
                        stack.push((item, depth.saturating_add(1)));
                    }
                }
                Self::Object(map) => {
                    for item in map.values() {
                        stack.push((item, depth.saturating_add(1)));
                    }
                }
                Self::Null | Self::Bool(_) | Self::Number(_) | Self::String(_) => {}
            }
        }
        Ok(max_depth)
    }

    /// Deterministic UTF-8 byte-budget estimate for quota enforcement.
    pub fn estimated_bytes(&self) -> usize {
        let mut stack = vec![self];
        let mut total = 0usize;
        while let Some(value) = stack.pop() {
            total = total.saturating_add(match value {
                Self::Null => 4,
                Self::Bool(true) => 4,
                Self::Bool(false) => 5,
                Self::Number(_) => 16,
                Self::String(s) => s.len().saturating_add(2),
                Self::Array(items) => {
                    for item in items {
                        stack.push(item);
                    }
                    items.len().saturating_add(2)
                }
                Self::Object(map) => {
                    let mut overhead = 2usize;
                    for (k, v) in map {
                        overhead = overhead.saturating_add(k.len().saturating_add(4));
                        stack.push(v);
                    }
                    overhead
                }
            });
        }
        total
    }
}

impl From<bool> for DynamicValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<f64> for DynamicValue {
    fn from(value: f64) -> Self {
        Self::Number(value)
    }
}

impl From<i64> for DynamicValue {
    fn from(value: i64) -> Self {
        Self::Number(value as f64)
    }
}

impl From<&str> for DynamicValue {
    fn from(value: &str) -> Self {
        Self::String(value.to_owned())
    }
}

impl From<String> for DynamicValue {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

impl<T: Into<DynamicValue>> From<Vec<T>> for DynamicValue {
    fn from(value: Vec<T>) -> Self {
        Self::Array(value.into_iter().map(Into::into).collect())
    }
}

impl From<BTreeMap<String, DynamicValue>> for DynamicValue {
    fn from(value: BTreeMap<String, DynamicValue>) -> Self {
        Self::Object(value)
    }
}

fn unescape_token(raw: &str, full_path: &str) -> Result<String, RuntimeError> {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch == '~' {
            match chars.next() {
                Some('0') => out.push('~'),
                Some('1') => out.push('/'),
                _ => {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::InvalidDataPath,
                        format!("invalid RFC 6901 escape in pointer token '{raw}'"),
                    )
                    .with_path(full_path));
                }
            }
        } else {
            out.push(ch);
        }
    }
    Ok(out)
}

fn escape_token(segment: &str) -> String {
    segment.replace('~', "~0").replace('/', "~1")
}

/// Normalized absolute RFC 6901 JSON Pointer path.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AbsolutePath {
    segments: Vec<String>,
}

impl AbsolutePath {
    pub fn root() -> Self {
        Self {
            segments: Vec::new(),
        }
    }

    pub fn parse(raw: &str) -> Result<Self, RuntimeError> {
        match DataPath::parse(raw)? {
            DataPath::Absolute(segments) => Ok(Self { segments }),
            DataPath::Relative(_) => Err(RuntimeError::new(
                RuntimeErrorKind::InvalidDataPath,
                format!("expected absolute data path starting with '/', got '{raw}'"),
            )
            .with_path(raw)),
        }
    }

    pub fn from_segments(segments: Vec<String>) -> Self {
        Self { segments }
    }

    pub fn is_root(&self) -> bool {
        self.segments.is_empty()
    }

    pub fn segments(&self) -> &[String] {
        &self.segments
    }

    pub fn join(&self, relative: &[String]) -> Self {
        let mut segments = Vec::with_capacity(self.segments.len() + relative.len());
        segments.extend(self.segments.iter().cloned());
        segments.extend(relative.iter().cloned());
        Self { segments }
    }

    pub fn join_segment(&self, segment: impl Into<String>) -> Self {
        let mut segments = Vec::with_capacity(self.segments.len() + 1);
        segments.extend(self.segments.iter().cloned());
        segments.push(segment.into());
        Self { segments }
    }

    pub fn as_pointer(&self) -> String {
        if self.segments.is_empty() {
            return "/".to_owned();
        }
        let mut out = String::new();
        for seg in &self.segments {
            out.push('/');
            out.push_str(&escape_token(seg));
        }
        out
    }

    /// Returns `true` if either path is an ancestor (or equal) of the other.
    pub fn affects(&self, other: &Self) -> bool {
        let min_len = self.segments.len().min(other.segments.len());
        self.segments[..min_len] == other.segments[..min_len]
    }
}

impl fmt::Display for AbsolutePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.as_pointer())
    }
}

/// Normalized data path that may be absolute (`/a/b`) or relative to an [`EvalScope`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DataPath {
    Absolute(Vec<String>),
    Relative(Vec<String>),
}

impl DataPath {
    /// Parse and normalize an RFC 6901-style path:
    /// - consecutive slashes are collapsed (`//a//b` -> `/a/b`)
    /// - trailing slashes on non-root paths are stripped (`/a/` -> `/a`)
    /// - `""` and `"."` denote the current scope
    /// - `~1` unescapes to `/`, `~0` unescapes to `~`; other `~` sequences fail
    pub fn parse(raw: &str) -> Result<Self, RuntimeError> {
        if raw.is_empty() || raw == "." {
            return Ok(Self::Relative(Vec::new()));
        }
        if let Some(rest) = raw.strip_prefix('/') {
            let mut segments = Vec::new();
            for part in rest.split('/') {
                if part.is_empty() {
                    continue;
                }
                segments.push(unescape_token(part, raw)?);
            }
            return Ok(Self::Absolute(segments));
        }
        let mut segments = Vec::new();
        for part in raw.split('/') {
            if part.is_empty() || part == "." {
                continue;
            }
            segments.push(unescape_token(part, raw)?);
        }
        Ok(Self::Relative(segments))
    }

    pub fn resolve_in(&self, scope: &EvalScope) -> Result<AbsolutePath, RuntimeError> {
        match (self, scope) {
            (Self::Absolute(segments), _) => Ok(AbsolutePath::from_segments(segments.clone())),
            (Self::Relative(segments), EvalScope::Root) => {
                Ok(AbsolutePath::from_segments(segments.clone()))
            }
            (Self::Relative(segments), EvalScope::Collection { base_path, .. }) => {
                Ok(base_path.join(segments))
            }
        }
    }
}

/// Normalized evaluation scope (protocol-agnostic; no wire directive syntax).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum EvalScope {
    #[default]
    Root,
    Collection {
        base_path: AbsolutePath,
        item_index: usize,
    },
}

impl EvalScope {
    pub fn item_index(&self) -> Option<usize> {
        match self {
            Self::Root => None,
            Self::Collection { item_index, .. } => Some(*item_index),
        }
    }
}

/// Normalized data mutation operation with explicit distinction between
/// setting a key to `DynamicValue::Null` and deleting the key.
#[derive(Clone, Debug, PartialEq)]
pub enum DataOp {
    /// Upsert `value` at `path`. `DynamicValue::Null` is stored as a present null value.
    Set { path: String, value: DynamicValue },
    /// Explicitly remove the key or array element at `path`. Missing keys are a no-op.
    Delete { path: String },
}
