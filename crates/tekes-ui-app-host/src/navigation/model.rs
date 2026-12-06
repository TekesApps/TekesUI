use anyhow::{Context, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use tekes_ui_module_runtime::component::Session;

pub const MAX_SCOPE_BYTES: usize = 1024;
pub const SUPPORTED_HISTORY_VERSION: u32 = 1;

/// Validated, stable navigation history scope identifier.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct NavigationScope(String);

impl NavigationScope {
    pub fn new(id: impl Into<String>) -> anyhow::Result<Self> {
        let id = id.into();
        ensure!(!id.is_empty(), "navigation scope must not be empty");
        ensure!(
            id.trim() == id,
            "navigation scope must not have leading or trailing whitespace"
        );
        ensure!(
            !id.chars().any(char::is_control),
            "navigation scope must not contain control characters"
        );
        ensure!(
            id.len() <= MAX_SCOPE_BYTES,
            "navigation scope exceeds {MAX_SCOPE_BYTES} bytes"
        );
        Ok(Self(id))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn storage_dir(&self, data_root: &Path) -> anyhow::Result<PathBuf> {
        super::store::scope_directory(data_root, &self.0)
    }

    pub fn history_path(&self, data_root: &Path) -> anyhow::Result<PathBuf> {
        Ok(self.storage_dir(data_root)?.join("nav.json"))
    }

    pub fn pending_path(&self, data_root: &Path) -> anyhow::Result<PathBuf> {
        Ok(self.storage_dir(data_root)?.join("nav.pending.json"))
    }

    pub fn lock_path(&self, data_root: &Path) -> anyhow::Result<PathBuf> {
        Ok(self.storage_dir(data_root)?.join("nav.lock"))
    }
}

impl TryFrom<String> for NavigationScope {
    type Error = anyhow::Error;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<NavigationScope> for String {
    fn from(scope: NavigationScope) -> Self {
        scope.0
    }
}

impl AsRef<str> for NavigationScope {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for NavigationScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NavigationStorageFile {
    History,
    Pending,
    Lock,
    Directory,
}

impl NavigationStorageFile {
    pub fn file_name(self) -> &'static str {
        match self {
            Self::History => "nav.json",
            Self::Pending => "nav.pending.json",
            Self::Lock => "nav.lock",
            Self::Directory => "scope directory",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum NavigationFailureKind {
    ScopeLocked,
    ScopeMismatch { expected: String, found: String },
    UnsupportedFormatVersion { found: u32, supported: u32 },
    IoError { file: NavigationStorageFile },
    UnreadableData { file: NavigationStorageFile },
    PendingReconciliation { navigation_id: Option<String> },
    InvalidScopeOrTarget,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavigationRecoveryFailure {
    pub kind: NavigationFailureKind,
    pub scope: String,
    pub storage_dir: PathBuf,
    pub history_path: PathBuf,
    pub pending_path: PathBuf,
    pub original_files_preserved: bool,
    pub message: String,
}

impl NavigationRecoveryFailure {
    pub fn headline(&self) -> &'static str {
        match &self.kind {
            NavigationFailureKind::ScopeLocked => "Navigation history is in use",
            NavigationFailureKind::ScopeMismatch { .. } => "Navigation history scope mismatch",
            NavigationFailureKind::UnsupportedFormatVersion { .. } => {
                "Unsupported navigation history format"
            }
            NavigationFailureKind::IoError { .. } => "Navigation storage I/O error",
            NavigationFailureKind::UnreadableData { .. } => "Navigation history could not be read",
            NavigationFailureKind::PendingReconciliation { .. } => {
                "Pending navigation needs recovery"
            }
            NavigationFailureKind::InvalidScopeOrTarget => "Invalid navigation configuration",
        }
    }

    pub fn explanation(&self) -> String {
        let preserved = if self.original_files_preserved {
            "Original history files were preserved untouched."
        } else {
            "History state could not be confirmed."
        };
        let detail = match &self.kind {
            NavigationFailureKind::ScopeLocked => format!(
                "Another active writer holds the lock for scope {:?} in {}.",
                self.scope,
                self.storage_dir.display()
            ),
            NavigationFailureKind::ScopeMismatch { expected, found } => format!(
                "Expected history scope {expected:?}, but {} belongs to scope {found:?}.",
                self.history_path.display()
            ),
            NavigationFailureKind::UnsupportedFormatVersion { found, supported } => format!(
                "History file {} uses format version {found}, while this build supports version {supported}.",
                self.history_path.display()
            ),
            NavigationFailureKind::IoError { file } => format!(
                "Failed reading or writing {} ({}): {}",
                file.file_name(),
                self.storage_dir.display(),
                self.message
            ),
            NavigationFailureKind::UnreadableData { file } => format!(
                "Stored {} data in {} is corrupted or invalid: {}",
                file.file_name(),
                self.storage_dir.display(),
                self.message
            ),
            NavigationFailureKind::PendingReconciliation { navigation_id } => match navigation_id {
                Some(id) => format!(
                    "Unfinished navigation transaction {id:?} could not be reconciled cleanly: {}",
                    self.message
                ),
                None => format!(
                    "Unfinished navigation journal in {} could not be reconciled: {}",
                    self.pending_path.display(),
                    self.message
                ),
            },
            NavigationFailureKind::InvalidScopeOrTarget => format!(
                "Navigation setup or target for scope {:?} is invalid: {}",
                self.scope, self.message
            ),
        };
        format!(
            "{detail} {preserved} Target-dependent actions stay disabled until recovery succeeds."
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavigationError {
    pub failure: Box<NavigationRecoveryFailure>,
}

impl NavigationError {
    pub fn new(failure: NavigationRecoveryFailure) -> Self {
        Self {
            failure: Box::new(failure),
        }
    }
}

impl std::fmt::Display for NavigationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.failure.headline(), self.failure.message)
    }
}

impl std::error::Error for NavigationError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NavigationStatus {
    Recovering {
        scope: String,
    },
    Ready {
        scope: String,
        revision: u64,
        current: Option<Entry>,
    },
    Failed(NavigationRecoveryFailure),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub route: String,
    pub params: Value,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct History {
    pub version: u32,
    pub history_id: String,
    pub revision: u64,
    pub last_commit_id: Option<String>,
    pub cursor: Option<usize>,
    pub entries: Vec<Entry>,
}
impl History {
    pub fn current(&self) -> Option<&Entry> {
        self.cursor.and_then(|i| self.entries.get(i))
    }

    pub(super) fn validate_invariants(&self) -> anyhow::Result<()> {
        ensure!(
            if self.entries.is_empty() {
                self.cursor.is_none()
            } else {
                self.cursor.is_some_and(|i| i < self.entries.len())
            },
            "invalid cursor"
        );
        let mut ids = std::collections::HashSet::new();
        for e in &self.entries {
            ensure!(
                !e.id.is_empty()
                    && !e.route.is_empty()
                    && e.params.is_object()
                    && ids.insert(&e.id),
                "invalid/duplicate entry"
            );
        }
        Ok(())
    }

    pub(super) fn validate_for_scope(
        &self,
        expected_scope: &str,
    ) -> Result<(), (NavigationFailureKind, String)> {
        if self.version != SUPPORTED_HISTORY_VERSION {
            return Err((
                NavigationFailureKind::UnsupportedFormatVersion {
                    found: self.version,
                    supported: SUPPORTED_HISTORY_VERSION,
                },
                format!("unsupported history format version {}", self.version),
            ));
        }
        if self.history_id != expected_scope {
            return Err((
                NavigationFailureKind::ScopeMismatch {
                    expected: expected_scope.to_owned(),
                    found: self.history_id.clone(),
                },
                format!(
                    "scope mismatch: expected {:?}, found {:?}",
                    expected_scope, self.history_id
                ),
            ));
        }
        self.validate_invariants().map_err(|error| {
            (
                NavigationFailureKind::UnreadableData {
                    file: NavigationStorageFile::History,
                },
                error.to_string(),
            )
        })
    }

    pub(super) fn validate(&self, namespace: &str) -> anyhow::Result<()> {
        self.validate_for_scope(namespace)
            .map_err(|(_, msg)| anyhow::anyhow!(msg))
            .context("history validation failed")
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", content = "entry")]
pub enum Action {
    Push(Entry),
    Back,
    Forward,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transaction {
    pub navigation_id: String,
    pub session: Session,
    pub base_revision: u64,
    pub history_id: String,
    pub action: Action,
    pub target: Option<Entry>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Applied {
    pub transaction: Transaction,
    pub context: String,
    pub target: Option<Entry>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    pub recovery_id: String,
    pub session: Session,
    pub history: History,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecoveryApplied {
    pub offer: Offer,
    pub context: String,
    pub target: Option<Entry>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", content = "data")]
pub enum Command {
    Open {
        data_root: std::path::PathBuf,
        scope: String,
        window: u64,
    },
    Recover,
    RecoveryApplied(RecoveryApplied),
    Navigate(Action),
    Applied(Applied),
    Failed(Transaction),
    Reconcile(Applied),
    ReconcileFailed(Transaction),
    CommitStatus(Transaction),
    Inspect,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", content = "data")]
pub enum Reply {
    RestoreOffer(Offer),
    RecoveryReady(RecoveryApplied),
    Execute(Transaction),
    NeedReceipt(Transaction),
    HistoryCommitted(History),
    Aborted,
    State {
        history: History,
        pending: Option<Transaction>,
        ready: bool,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Pending {
    pub transaction: Transaction,
    pub applied: Option<Applied>,
    pub candidate: History,
}
