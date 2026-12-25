//! Budgeted JSON decoding before A2UI schema validation.
use std::cell::Cell;
use std::fmt;

use serde::de::{DeserializeSeed, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value, map::Entry};

/// Wire errors never contain input keys or values. Duplicate locations point to
/// the opening quote (one-based line and character column). Syntax locations
/// retain serde_json's line and byte column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum A2uiJsonError {
    TooLarge { bytes: usize, limit: usize },
    DuplicateField { line: usize, column: usize },
    Syntax { line: usize, column: usize },
}

impl fmt::Display for A2uiJsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge { bytes, limit } => {
                write!(f, "envelope size {bytes} bytes exceeds limit {limit}")
            }
            Self::DuplicateField { line, column } => {
                write!(f, "duplicate JSON field at line {line} column {column}")
            }
            Self::Syntax { line, column } => {
                write!(f, "invalid JSON envelope at line {line} column {column}")
            }
        }
    }
}

impl std::error::Error for A2uiJsonError {}

/// Decode exactly one JSON value without losing duplicate fields. This does
/// not validate the A2UI schema or apply the message to a runtime.
pub fn decode_envelope_json(raw: &str, max_bytes: usize) -> Result<Value, A2uiJsonError> {
    if raw.len() > max_bytes {
        return Err(A2uiJsonError::TooLarge {
            bytes: raw.len(),
            limit: max_bytes,
        });
    }
    let duplicate = Cell::new(false);
    let mut de = serde_json::Deserializer::from_str(raw);
    UniqueJson(&duplicate)
        .deserialize(&mut de)
        .and_then(|value| de.end().map(|()| value))
        .map_err(|err| {
            if duplicate.get() {
                duplicate_location(raw, err.line(), err.column())
            } else {
                A2uiJsonError::Syntax {
                    line: err.line(),
                    column: err.column(),
                }
            }
        })
}

// serde_json positions a map visitor error after the key and any whitespace.
// Only on failure, locate the opening quote of that already-decoded token.
fn duplicate_location(raw: &str, line: usize, column: usize) -> A2uiJsonError {
    let offset = raw
        .split_inclusive('\n')
        .take(line.saturating_sub(1))
        .map(str::len)
        .sum::<usize>()
        + column;
    if let Some((key, _)) = raw.get(..offset).and_then(|s| s.rsplit_once('"'))
        && let Some((start, _)) = key.rmatch_indices('"').find(|(i, _)| {
            key[..*i]
                .bytes()
                .rev()
                .take_while(|&b| b == b'\\')
                .count()
                .is_multiple_of(2)
        })
    {
        let prefix = &key[..start];
        return A2uiJsonError::DuplicateField {
            line: prefix.bytes().filter(|&b| b == b'\n').count() + 1,
            column: prefix
                .rsplit('\n')
                .next()
                .unwrap_or_default()
                .chars()
                .count()
                + 1,
        };
    }
    A2uiJsonError::DuplicateField { line, column }
}

// Share the failure kind through nested seeds without matching error strings.
#[derive(Clone, Copy)]
struct UniqueJson<'a>(&'a Cell<bool>);

impl<'de> DeserializeSeed<'de> for UniqueJson<'_> {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, de: D) -> Result<Value, D::Error> {
        de.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for UniqueJson<'_> {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value with unique object fields")
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_bool<E>(self, value: bool) -> Result<Value, E> {
        Ok(Value::Bool(value))
    }

    fn visit_str<E>(self, value: &str) -> Result<Value, E> {
        Ok(Value::from(value))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Value, E> {
        Ok(Value::from(value))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Value, E> {
        Ok(Value::from(value))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Value, E> {
        Ok(Value::from(value))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut values = Vec::new();
        while let Some(value) = seq.next_element_seed(self)? {
            values.push(value);
        }
        Ok(Value::Array(values))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut fields = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            let Entry::Vacant(slot) = fields.entry(key) else {
                self.0.set(true);
                return Err(A::Error::custom("duplicate JSON field"));
            };
            slot.insert(map.next_value_seed(self)?);
        }
        Ok(Value::Object(fields))
    }
}
