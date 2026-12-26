//! Window-native aliases retain the original shared Host target and geometry.
use super::Host;
use anyhow::Result;
use std::collections::HashMap;
use tekes_ui_controls::composition::AccessibilityAction as Action;
use tekes_ui_macos_bridge::content_accessibility::{ContentAccessibilitySnapshot, content_key};
use tekes_ui_platform_macos::{AccessibilityAction, AccessibilityKey, AccessibilityNode};
impl Host {
    pub(super) fn toolbar_accessibility_nodes(&mut self, active: bool) -> Vec<AccessibilityNode> {
        if !active
            || (!self.settings_mgr.is_settings_window
                && self.open_toolbar().is_none()
                && !self.switcher_overlay_active()
                && self.local_overlay_panel().is_some())
        {
            self.toolbar_mgr.toolbar_ax.clear();
            return Vec::new();
        }
        let old = std::mem::take(&mut self.toolbar_mgr.toolbar_ax);
        let mut mapped = Vec::new();
        let mut nodes = Vec::new();
        let modal = self
            .panel_mgr
            .panels
            .iter()
            .position(|panel| panel.mounted_toolbar.modal());
        for (index, panel) in self.panel_mgr.panels.iter().enumerate() {
            if modal.is_some_and(|owner| owner != index) {
                continue;
            }
            let semantics = panel.mounted_toolbar.host.semantics();
            if semantics.is_empty() {
                continue;
            }
            let mut keys = HashMap::with_capacity(semantics.len());
            for node in semantics {
                for (target, part) in std::iter::once((node.target, None)).chain(
                    node.parts
                        .iter()
                        .map(|(target, part)| (*target, Some(part.index))),
                ) {
                    let key = old
                        .iter()
                        .find(|(_, previous_index, previous)| {
                            *previous_index == index && *previous == target
                        })
                        .map(|(key, _, _)| *key)
                        .unwrap_or_else(|| {
                            let key = AccessibilityKey {
                                component: self.toolbar_mgr.toolbar_ax_next,
                                part: None,
                            };
                            self.toolbar_mgr.toolbar_ax_next = self
                                .toolbar_mgr
                                .toolbar_ax_next
                                .checked_add(1)
                                .expect("native toolbar identity exhausted");
                            key
                        });
                    let Some(original) = content_key(
                        panel.mounted_toolbar.host.content_host(),
                        node.node.id,
                        part,
                    ) else {
                        return Vec::new();
                    };
                    keys.insert(original, key);
                    mapped.push((key, index, target));
                }
            }
            let Some(snapshot) =
                ContentAccessibilitySnapshot::from_host(panel.mounted_toolbar.host.content_host())
                    .and_then(|snapshot| snapshot.with_native_keys(&keys))
            else {
                return Vec::new();
            };
            nodes.extend_from_slice(snapshot.nodes());
        }
        self.toolbar_mgr.toolbar_ax = mapped;
        nodes
    }
    pub(super) fn toolbar_accessibility_action(
        &mut self,
        active: bool,
        key: AccessibilityKey,
        action: AccessibilityAction,
    ) -> Result<bool> {
        if !active {
            return Ok(false);
        }
        let Some((index, target)) = self
            .toolbar_mgr
            .toolbar_ax
            .iter()
            .find(|(candidate, _, _)| *candidate == key)
            .map(|(_, index, target)| (*index, *target))
        else {
            return Ok(false);
        };
        self.select_toolbar_container(index);
        let action = match action {
            AccessibilityAction::Focus => Action::Focus,
            AccessibilityAction::Press => Action::Press,
            AccessibilityAction::ShowMenu => Action::ShowMenu,
            AccessibilityAction::Increment => Action::Increment,
            AccessibilityAction::Decrement => Action::Decrement,
            AccessibilityAction::SetValue(value) => Action::SetValue(value),
            AccessibilityAction::SetSelection(range) => Action::SetSelection(range),
            AccessibilityAction::ReplaceSelectedText(value) => Action::ReplaceSelectedText(value),
            AccessibilityAction::SetExpanded(expanded) => Action::SetExpanded(expanded),
        };
        let before = self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .content_host()
            .focused();
        let response = self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .accessibility_action(target, action);
        self.drain_toolbar_commands()?;
        if self.panel_mgr.panels[index]
            .mounted_toolbar
            .host
            .content_host()
            .focused()
            .is_some()
        {
            self.blur_other_toolbars(index);
        }
        self.remember_toolbar_focus(
            (self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .host
                .content_host()
                .focused()
                != before)
                .then_some(true),
        );
        Ok(response.consumed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppWindow, LocalContainer};
    use tekes_ui_controls::ButtonTextRenderer;
    use tekes_ui_controls::composition::{
        Component, ComponentId, Content, ContentResponse, ContentRole, ContentSemantics,
    };
    use tekes_ui_controls::layout::MeasuredChild;
    use tekes_ui_scene::{Rect, Size};
    use tekes_ui_tokens::Theme;

    #[derive(Debug)]
    struct ExpandProbe {
        expanded: bool,
    }
    impl Component for ExpandProbe {
        fn measure(&mut self, _: &mut dyn ButtonTextRenderer, _: Size) -> MeasuredChild {
            MeasuredChild::new(Size::new(60., 24.))
        }
        fn semantics(&self) -> ContentSemantics {
            let mut s = ContentSemantics::new(ContentRole::MenuButton, "Expand Probe");
            s.expanded = Some(self.expanded);
            s
        }
        fn accessibility_action(&mut self, _: Option<usize>, action: &Action) -> ContentResponse {
            if let Action::SetExpanded(value) = action {
                self.expanded = *value;
                return ContentResponse::consumed(true);
            }
            ContentResponse::default()
        }
    }

    #[test]
    fn toolbar_accessibility_action_forwards_set_expanded_to_mounted_toolbar_host() {
        use tekes_ui_controls::composition::{
            ToolbarGroup, ToolbarPlacement, ToolbarRegion, ToolbarRegistration,
        };

        let local = LocalContainer::new(
            "main",
            Content::new(
                ComponentId(1),
                tekes_ui_controls::composition::TextContent::new("Body"),
            ),
        )
        .unwrap();
        let mut host = AppWindow::from_columns(vec![local.into()])
            .unwrap()
            .into_host(false);
        assert!(host.mount_columns());

        let region_id = ComponentId(99100);
        let group_id = ComponentId(99101);
        let probe_id = ComponentId(99102);
        let viewport = Rect::new(0., 0., 400., 48.);
        let window_id = host.panel_mgr.panels[0].mounted_toolbar.window;
        let toolbar_host = &mut host.panel_mgr.panels[0].mounted_toolbar.host;
        toolbar_host
            .set_regions(
                window_id,
                viewport,
                vec![ToolbarRegion::new(region_id, viewport)],
            )
            .unwrap();
        toolbar_host
            .register(ToolbarRegistration {
                region: region_id,
                order: 0,
                group: Content::new(
                    group_id,
                    ToolbarGroup::new(
                        ToolbarPlacement::PrimaryAction,
                        vec![Content::new(probe_id, ExpandProbe { expanded: false })],
                    ),
                ),
                bindings: Vec::new(),
            })
            .unwrap();
        toolbar_host.set_window_active(true);
        toolbar_host
            .render(
                &mut tekes_ui_scene::Scene::new(),
                &mut host.text,
                Theme::LIGHT.into(),
            )
            .unwrap();

        let nodes = host.toolbar_accessibility_nodes(true);
        let key = nodes
            .iter()
            .find(|n| n.label == "Expand Probe")
            .unwrap()
            .key;

        assert!(
            host.toolbar_accessibility_action(true, key, AccessibilityAction::SetExpanded(true))
                .unwrap()
        );
        assert!(
            host.panel_mgr.panels[0]
                .mounted_toolbar
                .host
                .content_host()
                .get(probe_id)
                .unwrap()
                .component::<ExpandProbe>()
                .unwrap()
                .expanded
        );

        assert!(
            host.toolbar_accessibility_action(true, key, AccessibilityAction::SetExpanded(false))
                .unwrap()
        );
        assert!(
            !host.panel_mgr.panels[0]
                .mounted_toolbar
                .host
                .content_host()
                .get(probe_id)
                .unwrap()
                .component::<ExpandProbe>()
                .unwrap()
                .expanded
        );
    }
}
