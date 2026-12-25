//! Explicit, one-shot offline IME conflict probe. The caller supplies all input.
//! The probe records no text and makes no attribution to physical hardware.
use super::*;
use tekes_ui_controls::composition::ContentTextInput;

const REMOTE: &str = "离线更新：核对工单摘要";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Armed,
    Pending(u64),
    Resolved,
    Failed,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Probe {
    id: ComponentId,
    stage: Stage,
}

fn open() -> anyhow::Result<A2uiContainerSource> {
    let mut source = A2uiContainerSource::open(SceneKind::FormFocused)?;
    let id = source
        .node_component_id("summary_input")
        .context("missing summary input")?;
    source.ime = Some(Probe {
        id,
        stage: Stage::Armed,
    });
    Ok(source)
}

/// Open the focused ticket form. No scripted keyboard or IME events are sent.
pub fn launch_native_ime(args: &[String]) -> anyhow::Result<()> {
    let app = build_app_window_from_source(SceneKind::FormFocused, Theme::LIGHT, open()?)?;
    eprintln!("{}", json!({"stage":"armed"}));
    app.run_with_args(args)
}

impl Probe {
    // Compare the live input across normal synchronization and patch application.
    // The temporary text query is dropped before returning to AppHost.
    pub(super) fn first_marked(
        self,
        source: &A2uiContainerSource,
    ) -> Option<(ContentTextInput, u64)> {
        if self.stage != Stage::Armed {
            return None;
        }
        let rt = &source.assembly.runtime;
        let host = rt.surface_host(&source.session, &source.surface_id)?;
        if host.focused() != Some(self.id) || !host.is_composing() {
            return None;
        }
        let input = host.text_input_snapshot()?;
        if input.marked.as_ref().is_none_or(|r| r.is_empty()) {
            return None;
        }
        let draft = rt.draft_state(&source.session, &source.surface_id, self.id)?;
        Some((input, draft.journal().current().version))
    }

    pub(super) fn after_sync(
        &mut self,
        source: &mut A2uiContainerSource,
        marked: Option<(ContentTextInput, u64)>,
        quiet: bool,
    ) {
        if marked.is_none() && !matches!(self.stage, Stage::Pending(_)) {
            return;
        }
        self.stage = self.check(source, marked, quiet).unwrap_or_else(|| {
            eprintln!("{}", json!({"stage":"failed","outboundEmpty":quiet}));
            Stage::Failed
        });
    }

    fn check(
        mut self,
        source: &mut A2uiContainerSource,
        marked: Option<(ContentTextInput, u64)>,
        quiet: bool,
    ) -> Option<Stage> {
        let session = &source.session;
        let surface = &source.surface_id;
        let asm = &mut source.assembly;
        let model_matches = |asm: &BasicCoreAssembly, expected: &str| {
            let snapshot = asm.adapter.renderer_data_model_json(&asm.runtime, session);
            snapshot["surfaces"][surface]["ticket"]["summary"].as_str() == Some(expected)
        };
        let mut initial = None;
        if let Some((input, version)) = marked {
            let draft = asm.runtime.draft_state(session, surface, self.id)?;
            let prior = draft.journal().current();
            if !quiet
                || prior.version != version
                || !model_matches(asm, &prior.payload)
                || draft.pending_external().is_some()
            {
                return None;
            }
            let patch = json!({"version":A2UI_PROTOCOL_VERSION,"updateDataModel":{
                "surfaceId":surface,"path":"/ticket/summary","value":REMOTE
            }});
            self.stage = Stage::Pending(version);
            if !asm
                .adapter
                .process_json(&mut asm.runtime, session, &patch.to_string())
                .is_empty()
            {
                return None;
            }
            initial = Some(input);
        }
        let Stage::Pending(version) = self.stage else {
            return None;
        };
        let host = asm.runtime.surface_host(session, surface)?;
        let input = host.semantic_text_input_snapshot(self.id)?;
        let draft = asm.runtime.draft_state(session, surface, self.id)?;
        let current = draft.journal().current();
        if input.marked.is_some() || initial.is_some() {
            let generation = asm.runtime.surface_instance(session, surface)?.generation;
            let pending = draft
                .pending_external()
                .is_some_and(|p| p.payload == REMOTE && p.generation == generation);
            let intact = host.focused() == Some(self.id)
                && input.marked.is_some()
                && initial.as_ref().is_none_or(|old| {
                    old.binding == input.binding
                        && old.marked == input.marked
                        && old.selection == input.selection
                        && old.text == input.text
                });
            let journal_unchanged = version == current.version;
            let snapshot_clean = model_matches(asm, REMOTE);
            let ok = pending && intact && journal_unchanged && snapshot_clean && quiet;
            if initial.is_some() || !ok {
                let stage = if ok { "deferred" } else { "failed" };
                eprintln!(
                    "{}",
                    json!({"stage":stage,"markedIntact":intact,"remotePending":pending,
                    "journalUnchanged":journal_unchanged,"snapshotClean":snapshot_clean,"outboundEmpty":quiet})
                );
            }
            return Some(if ok { self.stage } else { Stage::Failed });
        }
        // A cancelled composition restores the remote value. A local commit
        // instead advances the journal and wins the stale-baseline conflict.
        let remote = input.text == REMOTE;
        let consistent = current.payload == input.text && model_matches(asm, &input.text);
        let drained = draft.pending_external().is_none();
        let advanced = current.version > version;
        let ok = consistent && drained && advanced && quiet;
        let stage = if ok { "resolved" } else { "failed" };
        eprintln!(
            "{}",
            json!({"stage":stage,"remoteValue":remote,"journalAdvanced":advanced,
            "snapshotMatchesEditor":consistent,"pendingCleared":drained,"outboundEmpty":quiet})
        );
        Some(if ok { Stage::Resolved } else { Stage::Failed })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(source: &mut A2uiContainerSource, event: ContentEvent) {
        source.with_host(&mut |host| {
            host.event(&event);
        });
        assert!(source.outbound_log.lock().unwrap().is_empty());
    }
    fn preedit(text: &str) -> ContentEvent {
        let n = text.encode_utf16().count();
        ContentEvent::Preedit {
            text: text.to_owned(),
            selection: n..n,
            clauses: std::iter::once(0..n).collect(),
            replacement: None,
        }
    }
    fn commit(text: &str) -> ContentEvent {
        ContentEvent::Commit {
            text: text.to_owned(),
            replacement: None,
        }
    }
    fn escape() -> ContentEvent {
        ContentEvent::Key {
            key: ControlKey::Escape,
            down: true,
        }
    }
    fn check(source: &A2uiContainerSource, expected: &str, model: &str, pending: bool) {
        let id = source.node_component_id("summary_input").unwrap();
        let asm = &source.assembly;
        let draft = asm
            .runtime
            .draft_state(&source.session, &source.surface_id, id)
            .unwrap();
        assert_eq!(draft.journal().current().payload, expected);
        assert_eq!(
            draft.pending_external().map(|p| p.payload.as_str()),
            pending.then_some(REMOTE)
        );
        let snapshot = asm
            .adapter
            .renderer_data_model_json(&asm.runtime, &source.session);
        assert_eq!(
            snapshot["surfaces"][&source.surface_id]["ticket"]["summary"],
            model
        );
    }

    #[test]
    fn ime_probe_programmatic_cancel_and_second_composition() {
        let mut source = open().unwrap();
        source.with_host(&mut |_| {});
        send(&mut source, commit("已有"));
        assert_eq!(source.ime.unwrap().stage, Stage::Armed);
        check(&source, "已有", "已有", false);
        send(&mut source, preedit("p"));
        let pending = source.ime.unwrap().stage;
        assert!(matches!(pending, Stage::Pending(_)));
        check(&source, "已有", REMOTE, true);
        send(&mut source, preedit("pin"));
        source.with_host(&mut |host| assert!(host.is_composing()));
        assert_eq!(source.ime.unwrap().stage, pending);
        check(&source, "已有", REMOTE, true);
        send(&mut source, escape());
        assert_eq!(source.ime.unwrap().stage, Stage::Resolved);
        check(&source, REMOTE, REMOTE, false);
        send(&mut source, preedit("xin"));
        check(&source, REMOTE, REMOTE, false);
        send(&mut source, escape());
        assert_eq!(source.ime.unwrap().stage, Stage::Resolved);
    }

    #[test]
    fn ime_probe_programmatic_commit_preserves_local_and_does_not_reinject() {
        let mut source = open().unwrap();
        send(&mut source, preedit("zhong"));
        check(&source, "", REMOTE, true);
        send(&mut source, commit("中"));
        assert_eq!(source.ime.unwrap().stage, Stage::Resolved);
        check(&source, "中", "中", false);
        send(&mut source, preedit("wen"));
        check(&source, "中", "中", false);
        send(&mut source, commit("文"));
        check(&source, "中文", "中文", false);
    }

    #[test]
    fn ime_probe_programmatic_normal_form_has_no_patch() {
        let mut source = A2uiContainerSource::open(SceneKind::FormFocused).unwrap();
        send(&mut source, preedit("pin"));
        source.with_host(&mut |host| assert!(host.is_composing()));
        check(&source, "", "", false);
        send(&mut source, escape());
        check(&source, "", "", false);
        assert!(source.ime.is_none());
    }
}
