//! IME composition, draft revision, and stale-generation protection over `tekes-ui-controls`.

use std::io;

use tekes_ui_controls::composition::TextFieldContent;
use tekes_ui_controls::{
    DraftJournal, DraftRevision, ExternalSelection, ExternalUndo, ExternalValueConflict,
    ExternalValueResult, TextEditBaseline,
};

use crate::ir::SurfaceGeneration;

/// A remote text patch deferred while the focused editor holds an active IME preedit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingExternalPatch {
    pub generation: SurfaceGeneration,
    pub payload: String,
}

/// Result of attempting to apply or flush a remote text update against a live editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteTextOutcome {
    Applied { changed: bool },
    Unchanged,
    DeferredComposition,
    PreservedLocalDraft,
    StaleGenerationDropped,
}

/// Per-field draft journal and baseline fence tied to a live `TextFieldContent`.
#[derive(Clone, Debug)]
pub struct DraftSyncState {
    journal: DraftJournal,
    last_baseline: TextEditBaseline,
    pending_external: Option<PendingExternalPatch>,
    next_external_version: u64,
}

impl DraftSyncState {
    pub fn new(
        identity: impl Into<String>,
        initial_payload: impl Into<String>,
        baseline: TextEditBaseline,
    ) -> io::Result<Self> {
        let journal = DraftJournal::new(identity, initial_payload)?;
        Ok(Self {
            journal,
            last_baseline: baseline,
            pending_external: None,
            next_external_version: 2,
        })
    }

    pub fn journal(&self) -> &DraftJournal {
        &self.journal
    }

    pub fn journal_mut(&mut self) -> &mut DraftJournal {
        &mut self.journal
    }

    pub fn last_baseline(&self) -> &TextEditBaseline {
        &self.last_baseline
    }

    pub fn pending_external(&self) -> Option<&PendingExternalPatch> {
        self.pending_external.as_ref()
    }

    /// Pull committed text from `field` into the draft journal.
    ///
    /// Returns `Ok(None)` while IME preedit is active so uncommitted marked text
    /// never leaks into the draft journal, data model, or outbound snapshots.
    pub fn sync_from_editor(
        &mut self,
        field: &TextFieldContent,
        save: impl FnOnce(&DraftJournal) -> io::Result<()>,
    ) -> io::Result<Option<String>> {
        if field.input().marked().is_some() {
            return Ok(None);
        }
        let text = field.text().to_owned();
        let changed = self.journal.edit(text.clone(), save)?;
        if changed {
            self.last_baseline = field.input().external_baseline();
            Ok(Some(text))
        } else {
            Ok(None)
        }
    }

    /// Apply a remote text value using `TextFieldContent::apply_external_value`.
    ///
    /// Active IME composition defers the patch without disturbing marked text.
    /// A locally modified editor (`StaleBaseline`) preserves the user's draft.
    pub fn apply_remote_value(
        &mut self,
        field: &mut TextFieldContent,
        active_generation: SurfaceGeneration,
        payload: String,
    ) -> RemoteTextOutcome {
        if field.input().marked().is_some() {
            self.pending_external = Some(PendingExternalPatch {
                generation: active_generation,
                payload,
            });
            return RemoteTextOutcome::DeferredComposition;
        }
        let revision = DraftRevision {
            identity: self.journal.current().identity.clone(),
            version: self.next_external_version,
            payload: payload.clone(),
        };
        let result = field.apply_external_value(
            &self.last_baseline,
            &revision,
            ExternalSelection::Preserve,
            ExternalUndo::Preserve,
        );
        match result {
            ExternalValueResult::Applied { changed, .. } => {
                self.next_external_version = self.next_external_version.saturating_add(1);
                self.pending_external = None;
                let _ = self.journal.edit(field.text().to_owned(), |_| Ok(()));
                self.last_baseline = field.input().external_baseline();
                RemoteTextOutcome::Applied { changed }
            }
            ExternalValueResult::Unchanged => {
                self.pending_external = None;
                self.last_baseline = field.input().external_baseline();
                RemoteTextOutcome::Unchanged
            }
            ExternalValueResult::Conflict(ExternalValueConflict::Composition) => {
                self.pending_external = Some(PendingExternalPatch {
                    generation: active_generation,
                    payload,
                });
                RemoteTextOutcome::DeferredComposition
            }
            ExternalValueResult::Conflict(ExternalValueConflict::StaleBaseline)
            | ExternalValueResult::Conflict(ExternalValueConflict::Revision)
            | ExternalValueResult::Conflict(ExternalValueConflict::DocumentResetRequired)
            | ExternalValueResult::Conflict(ExternalValueConflict::ForeignEditor)
            | ExternalValueResult::Conflict(ExternalValueConflict::InvalidIdentity)
            | ExternalValueResult::Conflict(ExternalValueConflict::Selection) => {
                self.pending_external = None;
                RemoteTextOutcome::PreservedLocalDraft
            }
        }
    }

    /// Flush a deferred remote patch once IME preedit has completed or been cancelled.
    ///
    /// Patches originating from an older `SurfaceGeneration` are dropped immediately.
    pub fn flush_pending(
        &mut self,
        field: &mut TextFieldContent,
        active_generation: SurfaceGeneration,
    ) -> Option<RemoteTextOutcome> {
        if field.input().marked().is_some() {
            return None;
        }
        let patch = self.pending_external.take()?;
        if patch.generation != active_generation {
            return Some(RemoteTextOutcome::StaleGenerationDropped);
        }
        Some(self.apply_remote_value(field, active_generation, patch.payload))
    }

    /// Re-sync baseline from an immutable snapshot when an aborted IME composition
    /// leaves text unchanged and no deferred remote patch is pending (avoids `&mut`
    /// host invalidation).
    pub fn resync_baseline_if_unchanged(&mut self, current_text: &str, baseline: TextEditBaseline) {
        if self.pending_external.is_none() && current_text == self.journal.current().payload {
            self.last_baseline = baseline;
        }
    }

    /// Re-sync baseline after an aborted IME composition restored the
    /// pre-composition text without committing any local edit, then flush
    /// any deferred remote patch if still on the active generation.
    pub fn flush_after_composition_cancel(
        &mut self,
        field: &mut TextFieldContent,
        active_generation: SurfaceGeneration,
    ) -> Option<RemoteTextOutcome> {
        if field.input().marked().is_some() {
            return None;
        }
        if field.text() == self.journal.current().payload {
            self.last_baseline = field.input().external_baseline();
        }
        self.flush_pending(field, active_generation)
    }
}
