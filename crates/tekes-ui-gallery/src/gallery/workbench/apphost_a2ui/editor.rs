//! JSON drafts belong to an example, never to a mounted text field or a production session.
use super::{AppHostA2ui, BasicCoreAssembly, SURFACE_ID, live_preview};
use serde_json::Value;
use std::collections::BTreeMap;
use tekes_ui_controls::composition::DataTableContent;
use tekes_ui_dynamic::{NodeKey, SessionId};

#[derive(Debug, Default)]
struct Draft {
    text: String,
    valid: Option<String>,
    error: Option<String>,
}

#[derive(Debug, Default)]
pub(super) struct Editor {
    drafts: BTreeMap<(usize, usize), Draft>,
    original: Option<Box<BasicCoreAssembly>>,
    pub(super) reply_base: Option<Value>,
    read_only: bool,
}

fn picker<'a>(
    assembly: &'a mut BasicCoreAssembly,
    session: &SessionId,
) -> &'a mut DataTableContent {
    let runtime = &mut assembly.runtime;
    let id = runtime
        .node_component_id(session, SURFACE_ID, &NodeKey::from("case_table"))
        .unwrap();
    runtime
        .surface_host_mut(session, SURFACE_ID)
        .unwrap()
        .get_mut(id)
        .unwrap()
        .component_mut::<DataTableContent>()
        .unwrap()
}

impl AppHostA2ui {
    fn swap_preview(&mut self, next: &mut BasicCoreAssembly) {
        // Keep the single local picker (including its sort and selected row)
        // with the visible host. Its seven row wrapper IDs are fixed by case_table.
        let active = self
            .assembly
            .runtime
            .surface_host(&self.session, SURFACE_ID)
            .unwrap()
            .is_window_active();
        next.runtime
            .surface_host_mut(&self.session, SURFACE_ID)
            .unwrap()
            .set_window_active(active);
        std::mem::swap(
            picker(&mut self.assembly, &self.session),
            picker(next, &self.session),
        );
        std::mem::swap(&mut self.assembly, next);
    }

    fn show_preview(&mut self, mut next: BasicCoreAssembly) {
        self.swap_preview(&mut next);
        if self.editor.original.is_none() {
            self.editor.original = Some(Box::new(next));
        }
    }

    pub(super) fn leave_preview(&mut self) {
        if let Some(mut saved) = self.editor.original.take() {
            self.swap_preview(&mut saved);
        }
        self.clear_reply_drafts();
    }

    pub(super) fn enter_case(&mut self) {
        if let Some(source) = self
            .editor
            .drafts
            .get(&(self.active_case, 0))
            .and_then(|d| d.valid.as_deref())
            && let Ok(next) = live_preview::build(&self.session, source, &[])
        {
            self.show_preview(next);
        }
    }

    fn clear_reply_drafts(&mut self) {
        self.editor.reply_base = None;
        let initial = self.initial_messages[self.active_case].len();
        self.editor
            .drafts
            .retain(|&(case, index), _| case != self.active_case || index < initial);
    }

    pub(super) fn start_reply(&mut self) {
        self.clear_reply_drafts();
        // A simulated response applies to the values the user submitted, not
        // necessarily the values in the original createSurface example.
        let mut create = self.initial_messages[self.active_case][0].clone();
        if let Some(valid) = self
            .editor
            .drafts
            .get(&(self.active_case, 0))
            .and_then(|d| d.valid.as_ref())
        {
            create = serde_json::from_str(valid).expect("validated create message");
        }
        let live = self
            .assembly
            .adapter
            .renderer_data_model_json(&self.assembly.runtime, &self.session);
        if let Some(model) = create["createSurface"]["dataModel"].as_object_mut() {
            for (key, value) in model {
                if let Some(current) = live["surfaces"][SURFACE_ID].get(key) {
                    *value = current.clone();
                }
            }
        }
        self.editor.reply_base = Some(create);
        self.message_revision += 1;
    }

    pub(crate) fn read_only(&self) -> bool {
        self.editor.read_only
    }
    pub(crate) fn toggle_read_only(&mut self) {
        self.editor.read_only = !self.editor.read_only;
    }

    pub(crate) fn reset_example(&mut self) {
        self.leave_preview();
        self.editor
            .drafts
            .retain(|&(case, _), _| case != self.active_case);
        self.latest_updates.clear();
        self.message_revision += 1;
    }

    fn original_message(&self, index: usize) -> &Value {
        self.initial_messages[self.active_case]
            .iter()
            .chain(&self.latest_updates)
            .nth(index)
            .expect("registered message")
    }

    pub(crate) fn message_text(&self, index: usize) -> String {
        self.editor
            .drafts
            .get(&(self.active_case, index))
            .map(|d| d.text.clone())
            .unwrap_or_else(|| serde_json::to_string_pretty(self.original_message(index)).unwrap())
    }

    pub(crate) fn message_notice(&self, index: usize) -> String {
        let (title, initial, _) = self.case_messages();
        let hint = match self.editor.drafts.get(&(self.active_case, index)) {
            Some(d) => d.error.as_deref().unwrap_or("已更新预览"),
            None if initial.len() > 1 => "反例，修改后可预览",
            None if index > 0 => "本地模拟回复",
            None => "实时预览",
        };
        format!("{title} · A2UI 1.0 JSON · {hint}")
    }

    pub(crate) fn select_message(&mut self, index: usize) {
        if self.initial_messages[self.active_case].len() == 2 {
            self.leave_preview();
            if let Some(text) = self
                .editor
                .drafts
                .get(&(self.active_case, index))
                .and_then(|d| d.valid.as_deref())
                && let Ok(next) = live_preview::build(&self.session, text, &[])
            {
                self.show_preview(next);
            }
        }
    }

    pub(crate) fn edit_message(&mut self, index: usize, text: &str) {
        let key = (self.active_case, index);
        let initial = self.initial_messages[self.active_case].len();
        let result = if index < initial {
            live_preview::build(&self.session, text, &[])
        } else {
            let updates: Vec<_> = (initial..initial + self.latest_updates.len())
                .map(|i| {
                    if i == index {
                        text.to_owned()
                    } else {
                        self.editor
                            .drafts
                            .get(&(self.active_case, i))
                            .and_then(|d| d.valid.clone())
                            .unwrap_or_else(|| self.original_message(i).to_string())
                    }
                })
                .collect();
            let create = self
                .editor
                .reply_base
                .as_ref()
                .unwrap_or(&self.initial_messages[self.active_case][0])
                .to_string();
            live_preview::build(&self.session, &create, &updates)
        };
        let draft = self.editor.drafts.entry(key).or_default();
        draft.text = text.to_owned();
        match result {
            Ok(next) => {
                if index < initial && !self.latest_updates.is_empty() {
                    // Replay future edits of the response against the edited
                    // definition, never against a stale copy of the form.
                    self.editor.reply_base = Some(serde_json::from_str(text).unwrap());
                }
                draft.error = None;
                draft.valid = Some(text.to_owned());
                self.show_preview(next);
            }
            Err(error) => draft.error = Some(error),
        }
    }
}
