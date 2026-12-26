//! Generic three-state command responder contract for `ContentHost`.
//!
//! Queries are pure, repeatable, and side-effect-free. A component responder is
//! bound to the exact `mount` identity it was registered against; unmounting or
//! replacing the node retires that binding immediately.

use super::{ComponentId, Content, ContentHost};
use std::collections::HashMap;

/// Three-state command resolution status along the responder chain.
///
/// - [`CommandStatus::Unsupported`]: This scope does not own the command; continue
///   searching enclosing scopes where permitted.
/// - [`CommandStatus::Disabled`]: This scope owns the command and explicitly blocks
///   execution; stop searching immediately and show the item disabled.
/// - [`CommandStatus::Enabled`]: This scope owns the command and may execute it
///   at most once after re-validation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum CommandStatus {
    #[default]
    Unsupported,
    Disabled {
        title: Option<String>,
        reason: Option<String>,
    },
    Enabled {
        title: Option<String>,
        checked: Option<bool>,
    },
}

impl CommandStatus {
    pub fn unsupported() -> Self {
        Self::Unsupported
    }

    pub fn disabled() -> Self {
        Self::Disabled {
            title: None,
            reason: None,
        }
    }

    pub fn disabled_with_reason(reason: impl Into<String>) -> Self {
        Self::Disabled {
            title: None,
            reason: Some(reason.into()),
        }
    }

    pub fn disabled_titled(title: impl Into<String>, reason: Option<String>) -> Self {
        Self::Disabled {
            title: Some(title.into()),
            reason,
        }
    }

    pub fn enabled() -> Self {
        Self::Enabled {
            title: None,
            checked: None,
        }
    }

    pub fn enabled_titled(title: impl Into<String>) -> Self {
        Self::Enabled {
            title: Some(title.into()),
            checked: None,
        }
    }

    pub fn enabled_checked(title: Option<String>, checked: bool) -> Self {
        Self::Enabled {
            title,
            checked: Some(checked),
        }
    }

    pub fn is_enabled(&self) -> bool {
        matches!(self, Self::Enabled { .. })
    }

    pub fn is_disabled(&self) -> bool {
        matches!(self, Self::Disabled { .. })
    }

    pub fn is_unsupported(&self) -> bool {
        matches!(self, Self::Unsupported)
    }

    pub fn title(&self) -> Option<&str> {
        match self {
            Self::Disabled { title, .. } | Self::Enabled { title, .. } => title.as_deref(),
            Self::Unsupported => None,
        }
    }

    pub fn checked(&self) -> Option<bool> {
        match self {
            Self::Enabled { checked, .. } => *checked,
            _ => None,
        }
    }

    pub fn disabled_reason(&self) -> Option<&str> {
        match self {
            Self::Disabled { reason, .. } => reason.as_deref(),
            _ => None,
        }
    }
}

pub(super) type ComponentCommandQuery =
    Box<dyn Fn(&ContentHost, ComponentId, u64) -> CommandStatus>;
pub(super) type ComponentCommandExec =
    Box<dyn FnMut(&mut ContentHost, ComponentId, u64) -> Result<(), String>>;

pub(super) struct ComponentCommandResponder {
    pub(super) token: u64,
    pub(super) mount: u64,
    pub(super) query: ComponentCommandQuery,
    pub(super) execute: ComponentCommandExec,
}

impl std::fmt::Debug for ComponentCommandResponder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ComponentCommandResponder")
            .field("token", &self.token)
            .field("mount", &self.mount)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub(super) struct ParentIndexCache {
    pub(super) tree_generation: u64,
    pub(super) scope_root: ComponentId,
    /// Structural parent/mount map across all mounted nodes in the active scope
    /// (including currently collapsed/hidden retained subtrees). Runtime activity
    /// is verified along the resolved path in O(depth) without rescanning the tree.
    pub(super) entries: HashMap<ComponentId, (Option<ComponentId>, u64)>,
}

impl ParentIndexCache {
    pub(super) fn build(tree_generation: u64, scope: &Content) -> Self {
        let mut entries = HashMap::new();
        fn visit(
            node: &Content,
            parent: Option<ComponentId>,
            entries: &mut HashMap<ComponentId, (Option<ComponentId>, u64)>,
        ) {
            entries.insert(node.id, (parent, node.mount));
            for child in node.component.children() {
                visit(child, Some(node.id), entries);
            }
        }
        visit(scope, None, &mut entries);
        Self {
            tree_generation,
            scope_root: scope.id,
            entries,
        }
    }

    /// Returns the root-to-leaf path from `scope_root` down to `target`, or `None`
    /// if `target` is absent from the cached structural index.
    pub(super) fn root_to_leaf_path(&self, target: ComponentId) -> Option<Vec<(ComponentId, u64)>> {
        let mut rev = Vec::new();
        let mut cursor = Some(target);
        while let Some(id) = cursor {
            let &(parent, mount) = self.entries.get(&id)?;
            rev.push((id, mount));
            if id == self.scope_root {
                rev.reverse();
                return Some(rev);
            }
            cursor = parent;
        }
        None
    }
}
