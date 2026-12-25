//! Atomic RFC 6901 data store keeping explicit `Null` values distinct from deletions.

use std::collections::BTreeMap;

use crate::error::{RuntimeError, RuntimeErrorKind};
use crate::quota::ResourceQuota;
use crate::value::{AbsolutePath, DataOp, DynamicValue};

/// Surface-local normalized data model.
#[derive(Clone, Debug, PartialEq)]
pub struct DataStore {
    root: DynamicValue,
}

impl Default for DataStore {
    fn default() -> Self {
        Self::new()
    }
}

impl DataStore {
    pub fn new() -> Self {
        Self {
            root: DynamicValue::Object(BTreeMap::new()),
        }
    }

    pub fn from_root(root: DynamicValue, quota: &ResourceQuota) -> Result<Self, RuntimeError> {
        validate_value_budget(&root, quota, "/")?;
        Ok(Self { root })
    }

    pub fn root(&self) -> &DynamicValue {
        &self.root
    }

    pub fn contains(&self, path: &AbsolutePath) -> bool {
        self.get(path).is_some()
    }

    pub fn get(&self, path: &AbsolutePath) -> Option<&DynamicValue> {
        let mut cursor = &self.root;
        for segment in path.segments() {
            match cursor {
                DynamicValue::Object(map) => {
                    cursor = map.get(segment)?;
                }
                DynamicValue::Array(items) => {
                    let index: usize = segment.parse().ok()?;
                    cursor = items.get(index)?;
                }
                DynamicValue::Null
                | DynamicValue::Bool(_)
                | DynamicValue::Number(_)
                | DynamicValue::String(_) => return None,
            }
        }
        Some(cursor)
    }

    /// Apply a batch of normalized [`DataOp`]s atomically.
    /// If any operation or quota check fails, the store remains completely unchanged.
    pub fn apply_ops(
        &mut self,
        ops: &[DataOp],
        quota: &ResourceQuota,
    ) -> Result<Vec<AbsolutePath>, RuntimeError> {
        let mut staged = self.root.clone();
        let mut changed = Vec::with_capacity(ops.len());
        for op in ops {
            match op {
                DataOp::Set { path, value } => {
                    let abs = AbsolutePath::parse(path)?;
                    validate_write_depth(&abs, value, quota)?;
                    set_at(&mut staged, &abs, value.clone(), true)?;
                    changed.push(abs);
                }
                DataOp::Delete { path } => {
                    let abs = AbsolutePath::parse(path)?;
                    if delete_at(&mut staged, &abs)? {
                        changed.push(abs);
                    }
                }
            }
        }
        validate_value_budget(&staged, quota, "/")?;
        self.root = staged;
        Ok(changed)
    }

    /// Write a committed local input value at `path`, creating intermediate objects if needed.
    pub fn set_local_input(
        &mut self,
        path: &AbsolutePath,
        value: DynamicValue,
        quota: &ResourceQuota,
    ) -> Result<Vec<AbsolutePath>, RuntimeError> {
        validate_write_depth(path, &value, quota)?;
        let mut staged = self.root.clone();
        set_at(&mut staged, path, value, true)?;
        validate_value_budget(&staged, quota, &path.as_pointer())?;
        self.root = staged;
        Ok(vec![path.clone()])
    }
}

// Check before cloning the value or building intermediate objects. A later
// operation can remove the branch before the final model budget check.
fn validate_write_depth(
    path: &AbsolutePath,
    value: &DynamicValue,
    quota: &ResourceQuota,
) -> Result<(), RuntimeError> {
    let limit = quota.max_data_depth;
    let depth = path.segments().len();
    if depth > limit || value.depth_bounded(limit - depth).is_err() {
        return Err(RuntimeError::new(
            RuntimeErrorKind::RecursionLimitExceeded { limit },
            format!("data model write exceeds nesting depth limit {limit}"),
        )
        .with_path(path.as_pointer()));
    }
    Ok(())
}

fn validate_value_budget(
    value: &DynamicValue,
    quota: &ResourceQuota,
    path: &str,
) -> Result<(), RuntimeError> {
    if let Err(actual) = value.depth_bounded(quota.max_data_depth) {
        return Err(RuntimeError::new(
            RuntimeErrorKind::RecursionLimitExceeded {
                limit: quota.max_data_depth,
            },
            format!(
                "data model nesting depth {actual} exceeds limit {}",
                quota.max_data_depth
            ),
        )
        .with_path(path));
    }
    let bytes = value.estimated_bytes();
    if bytes > quota.max_data_bytes {
        return Err(RuntimeError::new(
            RuntimeErrorKind::QuotaExceeded {
                resource: "data_bytes",
                limit: quota.max_data_bytes,
                actual: bytes,
            },
            format!(
                "data model size {bytes} bytes exceeds limit {}",
                quota.max_data_bytes
            ),
        )
        .with_path(path));
    }
    Ok(())
}

fn parse_array_index(
    segment: &str,
    len: usize,
    path: &AbsolutePath,
) -> Result<usize, RuntimeError> {
    let idx = segment.parse::<usize>().map_err(|_| {
        RuntimeError::new(
            RuntimeErrorKind::DataMutationFailed,
            format!("segment '{segment}' is not a valid array index"),
        )
        .with_path(path.as_pointer())
    })?;
    if idx >= len {
        return Err(RuntimeError::new(
            RuntimeErrorKind::DataMutationFailed,
            format!("array index {idx} out of bounds for length {len}"),
        )
        .with_path(path.as_pointer()));
    }
    Ok(idx)
}

fn set_at(
    root: &mut DynamicValue,
    path: &AbsolutePath,
    value: DynamicValue,
    create_intermediates: bool,
) -> Result<(), RuntimeError> {
    let segments = path.segments();
    if segments.is_empty() {
        *root = value;
        return Ok(());
    }
    let mut cursor = root;
    for segment in &segments[..segments.len() - 1] {
        cursor = match cursor {
            DynamicValue::Object(map) => {
                if !map.contains_key(segment) {
                    if !create_intermediates {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::DataMutationFailed,
                            format!("missing intermediate object '{segment}'"),
                        )
                        .with_path(path.as_pointer()));
                    }
                    map.insert(segment.clone(), DynamicValue::Object(BTreeMap::new()));
                }
                map.get_mut(segment).expect("key was just checked/inserted")
            }
            DynamicValue::Array(items) => {
                let idx = parse_array_index(segment, items.len(), path)?;
                &mut items[idx]
            }
            DynamicValue::Null
            | DynamicValue::Bool(_)
            | DynamicValue::Number(_)
            | DynamicValue::String(_) => {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::DataMutationFailed,
                    format!("cannot traverse through scalar value at '{segment}'"),
                )
                .with_path(path.as_pointer()));
            }
        };
    }
    let leaf = &segments[segments.len() - 1];
    match cursor {
        DynamicValue::Object(map) => {
            map.insert(leaf.clone(), value);
            Ok(())
        }
        DynamicValue::Array(items) => {
            let idx = parse_array_index(leaf, items.len(), path)?;
            items[idx] = value;
            Ok(())
        }
        DynamicValue::Null
        | DynamicValue::Bool(_)
        | DynamicValue::Number(_)
        | DynamicValue::String(_) => Err(RuntimeError::new(
            RuntimeErrorKind::DataMutationFailed,
            format!("cannot set property '{leaf}' on scalar value"),
        )
        .with_path(path.as_pointer())),
    }
}

fn delete_at(root: &mut DynamicValue, path: &AbsolutePath) -> Result<bool, RuntimeError> {
    let segments = path.segments();
    if segments.is_empty() {
        let was_empty_obj = matches!(root, DynamicValue::Object(m) if m.is_empty());
        *root = DynamicValue::Object(BTreeMap::new());
        return Ok(!was_empty_obj);
    }
    let mut cursor = root;
    for segment in &segments[..segments.len() - 1] {
        cursor = match cursor {
            DynamicValue::Object(map) => match map.get_mut(segment) {
                Some(next) => next,
                None => return Ok(false),
            },
            DynamicValue::Array(items) => {
                let Ok(idx) = segment.parse::<usize>() else {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::DataMutationFailed,
                        format!("segment '{segment}' is not a valid array index"),
                    )
                    .with_path(path.as_pointer()));
                };
                match items.get_mut(idx) {
                    Some(next) => next,
                    None => return Ok(false),
                }
            }
            DynamicValue::Null
            | DynamicValue::Bool(_)
            | DynamicValue::Number(_)
            | DynamicValue::String(_) => return Ok(false),
        };
    }
    let leaf = &segments[segments.len() - 1];
    match cursor {
        DynamicValue::Object(map) => Ok(map.remove(leaf).is_some()),
        DynamicValue::Array(items) => {
            let Ok(idx) = leaf.parse::<usize>() else {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::DataMutationFailed,
                    format!("segment '{leaf}' is not a valid array index"),
                )
                .with_path(path.as_pointer()));
            };
            if idx < items.len() {
                items.remove(idx);
                Ok(true)
            } else {
                Ok(false)
            }
        }
        DynamicValue::Null
        | DynamicValue::Bool(_)
        | DynamicValue::Number(_)
        | DynamicValue::String(_) => Ok(false),
    }
}
