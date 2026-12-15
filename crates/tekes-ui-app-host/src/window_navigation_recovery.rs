//! In-window navigation recovery UI and narrowed target-gating helpers.
use super::*;
use crate::navigation::{NavigationRecoveryFailure, NavigationStatus};
use crate::navigation_window::NavigationWorkspaceSwitch;
use tekes_ui_controls::{
    ButtonVariant, Insets,
    composition::{Button, Content, ContentHost, PanelContent, StackContent, TextContent},
};
use tekes_ui_macos_bridge::content_accessibility::{
    ContentAccessibilityOwner, ContentAccessibilitySnapshot,
};
use tekes_ui_platform_macos::AccessibilityAction;
use tekes_ui_scene::Size;
use tekes_ui_tokens::Spacing;

pub(super) const NAV_RECOVERY_OWNER: u64 = u64::MAX - 3;
const NAV_RECOVERY_ROOT: ComponentId = ComponentId(1_200_000);
const NAV_RECOVERY_STACK: ComponentId = ComponentId(1_200_001);
const NAV_RECOVERY_TITLE: ComponentId = ComponentId(1_200_002);
const NAV_RECOVERY_BODY: ComponentId = ComponentId(1_200_003);
const NAV_RECOVERY_ACTIONS: ComponentId = ComponentId(1_200_004);
const NAV_RECOVERY_RETRY: ComponentId = ComponentId(1_200_010);
const NAV_RECOVERY_SETTINGS: ComponentId = ComponentId(1_200_011);
const NAV_RECOVERY_SWITCH_WORKSPACE: ComponentId = ComponentId(1_200_012);

pub(super) struct NavigationRecoverySurface {
    pub(super) host: ContentHost,
    pub(super) failure: NavigationRecoveryFailure,
    pub(super) can_open_settings: bool,
    pub(super) can_switch_workspace: bool,
    pub(super) frame: Rect,
    pub(super) scrims: Vec<Rect>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RecoveryEventResult {
    Unhandled,
    ConsumedNoDraw,
    Handled,
}

impl NavigationRecoverySurface {
    fn build(
        failure: NavigationRecoveryFailure,
        can_open_settings: bool,
        can_switch_workspace: bool,
    ) -> Result<Self> {
        let mut retry = Button::new("Retry").with_variant(ButtonVariant::Primary);
        retry.set_help(Some(
            "Retry opening and recovering navigation history in place".into(),
        ));
        let mut action_children = vec![Content::new(NAV_RECOVERY_RETRY, retry)];
        if can_open_settings {
            let mut settings = Button::new("Settings").with_variant(ButtonVariant::Secondary);
            settings.set_help(Some("Open Settings".into()));
            action_children.push(Content::new(NAV_RECOVERY_SETTINGS, settings));
        }
        if can_switch_workspace {
            let mut switch = Button::new("Switch Workspace").with_variant(ButtonVariant::Secondary);
            switch.set_help(Some("Switch to another workspace or project".into()));
            action_children.push(Content::new(NAV_RECOVERY_SWITCH_WORKSPACE, switch));
        }

        let stack = StackContent::vertical(
            Spacing::Regular.value(),
            vec![
                Content::new(NAV_RECOVERY_TITLE, TextContent::heading(failure.headline())),
                Content::new(NAV_RECOVERY_BODY, TextContent::new(failure.explanation())),
                Content::new(
                    NAV_RECOVERY_ACTIONS,
                    StackContent::horizontal(Spacing::Regular.value(), action_children),
                ),
            ],
        );
        let pad = Spacing::Loose.value();
        let mut panel = PanelContent::new(Content::new(NAV_RECOVERY_STACK, stack))
            .map_err(|e| anyhow::anyhow!("navigation recovery panel: {e:?}"))?;
        panel
            .set_padding(Some(Insets {
                top: pad,
                right: pad,
                bottom: pad,
                left: pad,
            }))
            .map_err(|e| anyhow::anyhow!("navigation recovery padding: {e:?}"))?;

        let root = Content::new(NAV_RECOVERY_ROOT, panel)
            .with_surface("panel")
            .map_err(|e| anyhow::anyhow!("navigation recovery surface: {e:?}"))?;
        let mut host = ContentHost::new(root)
            .map_err(|e| anyhow::anyhow!("navigation recovery host: {e:?}"))?;
        host.set_action_events(true);
        host.set_focus_wrap(false);

        Ok(Self {
            host,
            failure,
            can_open_settings,
            can_switch_workspace,
            frame: Rect::default(),
            scrims: Vec::new(),
        })
    }

    fn action_ids(&self) -> Vec<ComponentId> {
        let mut ids = vec![NAV_RECOVERY_RETRY];
        if self.can_open_settings {
            ids.push(NAV_RECOVERY_SETTINGS);
        }
        if self.can_switch_workspace {
            ids.push(NAV_RECOVERY_SWITCH_WORKSPACE);
        }
        ids
    }
}

impl Host {
    pub(super) fn panel_body_surface(&self, index: usize) -> &'static str {
        let is_nav = self.layout.presentation.as_ref().is_some_and(|state| {
            state.nav_bar_id() == Some(self.panel_mgr.panels[index].module_id.as_str())
        });
        if is_nav { "sidebar" } else { "canvas" }
    }

    pub(crate) fn navigation_status(&self) -> Option<&NavigationStatus> {
        self.nav_mgr.navigation.as_ref().map(|nav| &nav.status)
    }

    pub(crate) fn rebind_navigation(
        &mut self,
        data_root: Option<std::path::PathBuf>,
        scope: crate::NavigationScope,
        initial_entries: Vec<crate::navigation::Entry>,
    ) -> Result<()> {
        let nav = self
            .nav_mgr
            .navigation
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("window has no initialized navigation"))?;
        nav.rebind_scope(data_root, scope, initial_entries)?;
        self.nav_mgr.navigation_ack = None;
        self.nav_mgr.navigation_order = None;
        self.nav_mgr.navigation_content_seq.clear();
        self.nav_mgr.navigation_title = None;
        self.nav_mgr.recovery_surface = None;
        if let Some(status) = nav.take_status_update() {
            self.broadcast_navigation_status(&status);
        }
        Ok(())
    }

    pub(super) fn navigation_confirmed(&self) -> bool {
        self.nav_mgr.navigation.as_ref().is_none_or(|nav| {
            nav.host.input_open && !nav.busy && nav.error.is_none() && nav.failure.is_none()
        })
    }

    pub(super) fn navigation_in_flight(&self) -> bool {
        self.nav_mgr
            .navigation
            .as_ref()
            .is_some_and(|nav| nav.busy && nav.error.is_none() && nav.failure.is_none())
    }

    pub(super) fn navigation_target_indices(&self) -> Vec<usize> {
        if let Some(state) = &self.layout.presentation {
            let configured: Vec<usize> = state
                .navigation_targets()
                .iter()
                .filter_map(|id| {
                    self.panel_mgr
                        .module_ids
                        .iter()
                        .position(|candidate| candidate == id)
                })
                .collect();
            if configured.is_empty() {
                self.panel_mgr
                    .module_ids
                    .iter()
                    .position(|candidate| candidate == state.focus_id())
                    .into_iter()
                    .collect()
            } else {
                configured
            }
        } else {
            self.layout
                .order
                .get(usize::from(self.panel_mgr.panels.len() >= 2))
                .copied()
                .into_iter()
                .collect()
        }
    }

    pub(super) fn is_navigation_target_panel(&self, index: usize) -> bool {
        self.navigation_target_indices().contains(&index)
    }

    pub(super) fn panel_input_open(&self, index: usize) -> bool {
        if self.nav_mgr.navigation.is_none() {
            return true;
        }
        if self.settings_mgr.is_settings_window {
            return self.navigation_confirmed();
        }
        !self.is_navigation_target_panel(index) || self.navigation_confirmed()
    }

    pub(super) fn broadcast_navigation_status(&mut self, status: &NavigationStatus) {
        for panel in &mut self.panel_mgr.panels {
            if let Some(local) = &mut panel.local {
                local.on_navigation_status(status);
            }
        }
    }

    fn clear_non_recovery_focus(&mut self) {
        for panel in &mut self.panel_mgr.panels {
            if let Some(local) = &mut panel.local {
                local.cancel();
            }
        }
        if let Some(tabs) = &mut self.layout.presentation_tabs {
            tabs.blur();
        }
        if let Some(grid) = &mut self.layout.presentation_creation_grid {
            grid.host.focus(None, false);
        }
        self.set_toolbar_focus(None, false);
    }

    fn independent_panel_has_focus(&mut self) -> bool {
        let len = self.panel_mgr.panels.len();
        for index in 0..len {
            if !self.panel_input_open(index) {
                continue;
            }
            let panel = &mut self.panel_mgr.panels[index];
            if panel.bounds.size.width <= 0. {
                continue;
            }
            if let Some(local) = &mut panel.local {
                let mut focused = false;
                local.with_host(&mut |host| {
                    focused = host.focused().is_some() || host.input_overlay_owner().is_some();
                });
                if focused {
                    return true;
                }
            }
        }
        false
    }

    pub(super) fn focus_navigation_recovery(&mut self, reverse: bool) -> bool {
        let Some(recovery) = &mut self.nav_mgr.recovery_surface else {
            return false;
        };
        let ids = recovery.action_ids();
        let Some(&target) = (if reverse { ids.last() } else { ids.first() }) else {
            return false;
        };
        recovery.host.focus(Some(target), true);
        if recovery.host.focused() == Some(target) {
            self.clear_non_recovery_focus();
            true
        } else {
            false
        }
    }

    pub(super) fn sync_navigation_recovery_surface(
        &mut self,
        whole: Rect,
        content_boundary: f32,
    ) -> Result<()> {
        let Some(failure) = self
            .nav_mgr
            .navigation
            .as_ref()
            .and_then(|nav| nav.failure.clone())
        else {
            self.nav_mgr.recovery_surface = None;
            return Ok(());
        };

        let can_open_settings = self.settings_mgr.settings_owner.is_some()
            || self
                .nav_mgr
                .navigation
                .as_ref()
                .is_some_and(WindowNavigation::has_open_settings);
        let can_switch_workspace = self
            .nav_mgr
            .navigation
            .as_ref()
            .is_some_and(WindowNavigation::has_workspace_switch);

        let needs_rebuild = self
            .nav_mgr
            .recovery_surface
            .as_ref()
            .is_none_or(|surface| {
                surface.failure != failure
                    || surface.can_open_settings != can_open_settings
                    || surface.can_switch_workspace != can_switch_workspace
            });
        if needs_rebuild {
            self.nav_mgr.recovery_surface = Some(NavigationRecoverySurface::build(
                failure,
                can_open_settings,
                can_switch_workspace,
            )?);
        }

        let target_indices = self.navigation_target_indices();
        let mut scrims = Vec::new();
        let mut anchor = None;
        for index in &target_indices {
            let Some(panel) = self.panel_mgr.panels.get(*index) else {
                continue;
            };
            if panel.bounds.size.width <= 0. || panel.bounds.size.height <= 0. {
                continue;
            }
            let content = panel.content_frame();
            let clipped = if self.layout.presentation.is_some() {
                content.intersection(&panel.clip).unwrap_or(content)
            } else {
                content
            };
            if clipped.size.width > 0. && clipped.size.height > 0. {
                scrims.push(clipped);
                if anchor.is_none() {
                    anchor = Some(clipped);
                }
            }
        }

        let anchor = anchor.unwrap_or_else(|| {
            let mut left = whole.min_x();
            if let Some(state) = &self.layout.presentation
                && let Some(nav_id) = state.visible_nav_bar_id()
                && let Some(nav_panel) =
                    self.panel_mgr.panels.iter().find(|p| p.module_id == nav_id)
                && nav_panel.bounds.size.width > 0.
            {
                left = nav_panel.bounds.max_x().min(whole.max_x());
            }
            Rect::new(
                left,
                content_boundary.max(whole.min_y()),
                (whole.max_x() - left).max(1.),
                (whole.max_y() - content_boundary.max(whole.min_y())).max(1.),
            )
        });

        let margin = 16.;
        let avail_w = (anchor.size.width - margin * 2.).max(160.);
        let card_w = avail_w.min(560.).min(anchor.size.width.max(160.));
        let max_h = (anchor.size.height - margin * 2.).max(120.);

        let surface = self.nav_mgr.recovery_surface.as_mut().unwrap();
        let measured_h = surface
            .host
            .get_mut(NAV_RECOVERY_ROOT)
            .map_or(180., |root| {
                root.measure(&mut self.text, Size::new(card_w, max_h))
                    .size
                    .height
            })
            .max(120.)
            .min(max_h);
        let x = anchor.min_x() + ((anchor.size.width - card_w) * 0.5).max(0.);
        let y = anchor.min_y() + ((anchor.size.height - measured_h) * 0.25).clamp(0., margin);
        surface.frame = Rect::new(x, y, card_w, measured_h);
        surface.scrims = scrims;
        Ok(())
    }

    pub(super) fn paint_navigation_recovery(
        &mut self,
        scene: &mut Scene,
        active: bool,
        palette: Palette,
    ) -> Result<()> {
        let Some(surface) = &mut self.nav_mgr.recovery_surface else {
            return Ok(());
        };
        if surface.frame.is_empty() {
            return Ok(());
        }
        let mut scrim = super::surface_ground(palette, "canvas");
        scrim.a = if self.layout.reduce_transparency {
            1.0
        } else {
            0.72
        };
        for rect in &surface.scrims {
            scene.push_quad(Quad::new(*rect, scrim));
        }
        surface.host.set_window_active(active);
        surface
            .host
            .render(scene, &mut self.text, surface.frame, surface.frame, palette)
            .map_err(|e| anyhow::anyhow!("navigation recovery render: {e:?}"))
    }

    pub(super) fn navigation_recovery_publication(
        &self,
    ) -> Option<(ContentAccessibilityOwner, ContentAccessibilitySnapshot)> {
        let surface = self.nav_mgr.recovery_surface.as_ref()?;
        if surface.frame.is_empty() {
            return None;
        }
        let snapshot = ContentAccessibilitySnapshot::from_host(&surface.host)?;
        Some((ContentAccessibilityOwner(NAV_RECOVERY_OWNER), snapshot))
    }

    pub(super) fn navigation_recovery_event<W: super::HostEventWindow>(
        &mut self,
        event: &Event,
        w: &W,
    ) -> Result<RecoveryEventResult> {
        if self.nav_mgr.recovery_surface.is_none()
            || self.settings_mgr.is_settings_window
            || self
                .settings_mgr
                .settings
                .as_ref()
                .is_some_and(|s| s.borrow().open)
            || self.open_toolbar().is_some()
            || self.switcher_overlay_active()
            || (!matches!(event, Event::Accessibility { .. })
                && self.local_overlay_panel().is_some())
        {
            return Ok(RecoveryEventResult::Unhandled);
        }

        if let Event::Accessibility { target, action } = event
            && let Some(publication) = w.accessibility_publication()
            && publication.owner(*target) == Some(ContentAccessibilityOwner(NAV_RECOVERY_OWNER))
        {
            let response = {
                let surface = self.nav_mgr.recovery_surface.as_mut().unwrap();
                publication.dispatch(
                    ContentAccessibilityOwner(NAV_RECOVERY_OWNER),
                    &mut surface.host,
                    *target,
                    action.clone(),
                )
            };
            if response.consumed {
                if matches!(
                    action,
                    AccessibilityAction::Focus | AccessibilityAction::Press
                ) {
                    self.clear_non_recovery_focus();
                }
                self.apply_navigation_recovery_actions(w)?;
                return Ok(RecoveryEventResult::Handled);
            }
            return Ok(RecoveryEventResult::Unhandled);
        }

        if !w.is_active() {
            return Ok(RecoveryEventResult::Unhandled);
        }

        if let Event::Mouse(mouse) = event {
            let point = Point::new(mouse.position.x as f32, mouse.position.y as f32);
            let (captured, inside) = {
                let surface = self.nav_mgr.recovery_surface.as_ref().unwrap();
                (
                    surface.host.pointer_capture().is_some(),
                    surface.frame.contains(point),
                )
            };
            if captured || inside {
                if matches!(
                    mouse.kind,
                    MouseEventKind::Down {
                        button: MouseButton::Left,
                        ..
                    }
                ) {
                    self.clear_non_recovery_focus();
                }
                let content_event = toolbar_pointer(*mouse);
                let (changed, visual) = {
                    let surface = self.nav_mgr.recovery_surface.as_mut().unwrap();
                    surface.host.set_window_active(true);
                    let response = surface
                        .host
                        .event_with_text(&content_event, &mut self.text)
                        .map_err(|e| anyhow::anyhow!("navigation recovery input: {e:?}"))?;
                    (
                        response.changed || response.activated,
                        surface.host.has_visual_changes(),
                    )
                };
                self.apply_navigation_recovery_actions(w)?;
                return Ok(
                    if matches!(
                        mouse.kind,
                        MouseEventKind::Down { .. } | MouseEventKind::Up { .. }
                    ) || changed
                        || visual
                    {
                        RecoveryEventResult::Handled
                    } else {
                        RecoveryEventResult::ConsumedNoDraw
                    },
                );
            }
            if matches!(mouse.kind, MouseEventKind::Moved | MouseEventKind::Exited) {
                let content_event = toolbar_pointer(*mouse);
                let surface = self.nav_mgr.recovery_surface.as_mut().unwrap();
                let _ = surface.host.event_with_text(&content_event, &mut self.text);
            }
            return Ok(RecoveryEventResult::Unhandled);
        }

        if let Event::Key(key) = event {
            let input = toolbar_key(key.clone());
            if input.modifiers.command || input.modifiers.control || input.modifiers.alt {
                return Ok(RecoveryEventResult::Unhandled);
            }
            let has_focus = self
                .nav_mgr
                .recovery_surface
                .as_ref()
                .is_some_and(|s| s.host.focused().is_some());
            if has_focus {
                let (bubbled, consumed) = {
                    let surface = self.nav_mgr.recovery_surface.as_mut().unwrap();
                    surface.host.set_window_active(true);
                    let response = surface
                        .host
                        .event_with_text(&ContentEvent::KeyInput(input.clone()), &mut self.text)
                        .map_err(|e| anyhow::anyhow!("navigation recovery key: {e:?}"))?;
                    (
                        surface.host.event_bubbled(),
                        response.consumed || response.changed,
                    )
                };
                self.apply_navigation_recovery_actions(w)?;
                if bubbled
                    && key.kind == KeyEventKind::Down
                    && matches!(input.key, Some(ControlKey::Tab { .. }))
                {
                    if let Some(surface) = &mut self.nav_mgr.recovery_surface {
                        surface.host.focus(None, false);
                    }
                    return Ok(RecoveryEventResult::Unhandled);
                }
                return Ok(if consumed || !bubbled {
                    RecoveryEventResult::Handled
                } else {
                    RecoveryEventResult::ConsumedNoDraw
                });
            }

            if key.kind == KeyEventKind::Down
                && let Some(ControlKey::Tab { reverse }) = input.key
            {
                let toolbar_or_switcher_focused = self.actual_toolbar_owner().is_some()
                    || self
                        .layout
                        .presentation_tabs
                        .as_ref()
                        .is_some_and(|t| t.content_host().focused().is_some())
                    || self
                        .layout
                        .presentation_creation_grid
                        .as_ref()
                        .is_some_and(|g| g.host.focused().is_some());
                if !toolbar_or_switcher_focused
                    && !self.independent_panel_has_focus()
                    && self.focus_navigation_recovery(reverse)
                {
                    return Ok(RecoveryEventResult::Handled);
                }
            }
        }

        Ok(RecoveryEventResult::Unhandled)
    }

    fn apply_navigation_recovery_actions<W: super::HostEventWindow>(
        &mut self,
        w: &W,
    ) -> Result<()> {
        let actions = {
            let Some(surface) = &mut self.nav_mgr.recovery_surface else {
                return Ok(());
            };
            surface.host.drain_actions()
        };
        for record in actions {
            match record.target {
                NAV_RECOVERY_RETRY => {
                    self.nav_mgr.navigation_ack = None;
                    self.nav_mgr.navigation_order = None;
                    self.nav_mgr.navigation_content_seq.clear();
                    self.nav_mgr.recovery_surface = None;
                    if let Some(nav) = &mut self.nav_mgr.navigation {
                        nav.retry_recovery()?;
                        if let Some(status) = nav.take_status_update() {
                            self.broadcast_navigation_status(&status);
                        }
                    }
                    w.request_redraw();
                    break;
                }
                NAV_RECOVERY_SETTINGS => {
                    let handled_by_callback = if let Some(nav) = &mut self.nav_mgr.navigation
                        && nav.has_open_settings()
                    {
                        nav.invoke_open_settings()?;
                        true
                    } else {
                        false
                    };
                    if !handled_by_callback {
                        w.open_settings_on_host(self)?;
                    }
                    w.request_redraw();
                }
                NAV_RECOVERY_SWITCH_WORKSPACE => {
                    let outcome = if let Some(nav) = &mut self.nav_mgr.navigation {
                        nav.invoke_workspace_switch()?
                    } else {
                        NavigationWorkspaceSwitch::Cancelled
                    };
                    match outcome {
                        NavigationWorkspaceSwitch::Cancelled
                        | NavigationWorkspaceSwitch::Handled => {
                            w.request_redraw();
                        }
                        NavigationWorkspaceSwitch::Rebind {
                            data_root,
                            scope,
                            initial_entries,
                            window_title,
                        } => {
                            self.rebind_navigation(data_root, scope, initial_entries)?;
                            if let Some(title) = window_title {
                                self.window_title = Some(title.clone());
                                w.set_title(&title);
                            }
                            w.request_redraw();
                            break;
                        }
                        NavigationWorkspaceSwitch::OpenWindow(request) => {
                            w.open_app_window(request.app, request.config)?;
                            w.request_redraw();
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::navigation::{NavigationFailureKind, NavigationRecoveryFailure};
    use std::path::PathBuf;
    use tekes_ui_tokens::{Palette, Theme};

    #[test]
    fn recovery_surface_renders_and_publishes_accessible_actions() {
        let failure = NavigationRecoveryFailure {
            kind: NavigationFailureKind::ScopeMismatch {
                expected: "alpha".into(),
                found: "beta".into(),
            },
            scope: "alpha".into(),
            storage_dir: PathBuf::from("/tmp/scope"),
            history_path: PathBuf::from("/tmp/scope/nav.json"),
            pending_path: PathBuf::from("/tmp/scope/nav.pending.json"),
            original_files_preserved: true,
            message: "scope mismatch".into(),
        };
        let mut surface = NavigationRecoverySurface::build(failure, true, true).unwrap();
        let frame = Rect::new(0., 0., 520., 280.);
        surface.frame = frame;
        surface.host.set_window_active(true);
        let mut scene = Scene::new();
        let mut text = Text::new();
        let palette = Palette::new(Theme::LIGHT, 0).unwrap();
        surface
            .host
            .render(&mut scene, &mut text, frame, frame, palette)
            .unwrap();
        let snapshot = ContentAccessibilitySnapshot::from_host(&surface.host);
        assert!(
            snapshot.is_some(),
            "recovery surface snapshot must succeed; semantics={:?}",
            surface.host.semantics().len()
        );
        let pub_res =
            tekes_ui_macos_bridge::content_accessibility::WindowAccessibilityPublication::prepare(
                vec![(
                    ContentAccessibilityOwner(NAV_RECOVERY_OWNER),
                    snapshot.unwrap(),
                )],
            );
        assert!(pub_res.is_some(), "window publication prepare must succeed");
        let labels: Vec<String> = pub_res
            .unwrap()
            .nodes()
            .iter()
            .map(|n| n.label.clone())
            .collect();
        assert!(labels.iter().any(|l| l == "Retry"), "labels={labels:?}");
        assert!(labels.iter().any(|l| l == "Settings"), "labels={labels:?}");
        assert!(
            labels.iter().any(|l| l == "Switch Workspace"),
            "labels={labels:?}"
        );
    }

    #[test]
    fn host_with_presentation_and_failure_publishes_recovery_and_sidebar_ax() {
        use crate::{AppWindow, LocalContainer, PresentationOptions};
        use tekes_ui_controls::ButtonVariant;
        use tekes_ui_tokens::Theme;

        let sidebar_host = ContentHost::new(Content::new(
            ComponentId(10),
            StackContent::vertical(
                8.0,
                vec![
                    Content::new(
                        ComponentId(11),
                        Button::new("Sidebar Ping").with_variant(ButtonVariant::Quiet),
                    ),
                    Content::new(
                        ComponentId(12),
                        tekes_ui_controls::composition::TextFieldContent::new("Search Query", ""),
                    ),
                ],
            ),
        ))
        .unwrap();
        let sidebar = LocalContainer::from_source("sidebar", sidebar_host)
            .title("Sidebar")
            .search_entry(ComponentId(12));
        let detail_host = ContentHost::new(Content::new(
            ComponentId(21),
            Button::new("Target Submit").with_variant(ButtonVariant::Primary),
        ))
        .unwrap();
        let detail = LocalContainer::from_source("detail", detail_host).title("Detail");
        let presentation = PresentationOptions::new("detail")
            .nav_bar("sidebar")
            .navigation_toolbar("sidebar");
        let mut host =
            AppWindow::from_containers(vec![sidebar.into(), detail.into()], presentation)
                .unwrap()
                .into_host(false);
        assert!(host.mount_columns());

        let failure = NavigationRecoveryFailure {
            kind: NavigationFailureKind::ScopeMismatch {
                expected: "alpha".into(),
                found: "beta".into(),
            },
            scope: "alpha".into(),
            storage_dir: PathBuf::from("/tmp/scope"),
            history_path: PathBuf::from("/tmp/scope/nav.json"),
            pending_path: PathBuf::from("/tmp/scope/nav.pending.json"),
            original_files_preserved: true,
            message: "scope mismatch".into(),
        };
        let mut surface = NavigationRecoverySurface::build(failure, true, true).unwrap();
        let recovery_frame = Rect::new(300., 80., 520., 280.);
        surface.frame = recovery_frame;
        surface.host.set_window_active(true);
        surface
            .host
            .render(
                &mut Scene::new(),
                &mut host.text,
                recovery_frame,
                recovery_frame,
                Theme::LIGHT.into(),
            )
            .unwrap();
        host.nav_mgr.recovery_surface = Some(surface);

        let whole = Rect::new(0., 0., 1000., 700.);
        let sidebar_frame = Rect::new(0., 40., 260., 660.);
        {
            let panel = &mut host.panel_mgr.panels[0];
            panel.bounds = sidebar_frame;
            panel.clip = whole;
            panel.geometry.content = sidebar_frame;
            panel.content_padding = 0.;
            let local = panel.local.as_mut().unwrap();
            local.set_active(true);
            local
                .render(
                    &mut Scene::new(),
                    &mut host.text,
                    sidebar_frame,
                    sidebar_frame,
                    Theme::LIGHT.into(),
                )
                .unwrap();
        }
        for (i, panel) in host.panel_mgr.panels.iter_mut().enumerate() {
            let open = i == 0;
            let mut snap = None;
            if open {
                panel
                    .local
                    .as_mut()
                    .unwrap()
                    .with_host(&mut |h| snap = ContentAccessibilitySnapshot::from_host(h));
                assert!(snap.is_some(), "panel {i} snapshot failed");
            }
        }
        assert!(
            host.navigation_recovery_publication().is_some(),
            "recovery publication failed"
        );
        let pub_res = host.content_accessibility_publication(true);
        assert!(
            pub_res.is_some(),
            "content_accessibility_publication returned None"
        );
    }

    #[test]
    fn issue_524_and_525_pane_grounds_and_secondary_recovery_buttons() {
        use crate::{AppWindow, LocalContainer, PresentationOptions};
        let sidebar_host =
            ContentHost::new(Content::new(ComponentId(101), TextContent::new("Sidebar"))).unwrap();
        let detail_host =
            ContentHost::new(Content::new(ComponentId(102), TextContent::new("Detail"))).unwrap();
        let sidebar = LocalContainer::from_source("sidebar", sidebar_host).title("Sidebar");
        let detail = LocalContainer::from_source("detail", detail_host).title("Detail");
        let presentation = PresentationOptions::new("detail")
            .nav_bar("sidebar")
            .navigation_toolbar("sidebar");
        let mut host =
            AppWindow::from_containers(vec![sidebar.into(), detail.into()], presentation)
                .unwrap()
                .into_host(false);
        assert!(host.mount_columns());

        // #524: nav bar preserves "sidebar" (surface-0) while Focus/Others panes use "canvas" (document-canvas).
        assert_eq!(host.panel_body_surface(0), "sidebar");
        assert_eq!(host.panel_body_surface(1), "canvas");
        for theme in Theme::ALL {
            let palette = Palette::from(theme);
            let sidebar_bg = super::surface_ground(palette, "sidebar");
            let canvas_bg = super::surface_ground(palette, "canvas");
            let panel_bg = super::surface_ground(palette, "panel");
            assert_eq!(sidebar_bg, palette.color("surface-0").unwrap());
            assert_eq!(canvas_bg, palette.color("document-canvas").unwrap());
            assert_eq!(panel_bg, palette.color("surface-panel").unwrap());
            assert_ne!(sidebar_bg, canvas_bg, "{theme:?}");
            if theme != Theme::LIGHT_INCREASED {
                assert_ne!(canvas_bg, panel_bg, "{theme:?}");
            }
        }

        // #525: NavigationRecoverySurface uses Primary for Retry and Secondary for Settings/Switch Workspace.
        let failure = NavigationRecoveryFailure {
            kind: NavigationFailureKind::ScopeMismatch {
                expected: "alpha".into(),
                found: "beta".into(),
            },
            scope: "alpha".into(),
            storage_dir: PathBuf::from("/tmp/scope-525"),
            history_path: PathBuf::from("/tmp/scope-525/nav.json"),
            pending_path: PathBuf::from("/tmp/scope-525/nav.pending.json"),
            original_files_preserved: true,
            message: "scope mismatch".into(),
        };
        let mut surface = NavigationRecoverySurface::build(failure, true, true).unwrap();
        assert_eq!(
            surface
                .host
                .get(NAV_RECOVERY_RETRY)
                .unwrap()
                .component::<Button>()
                .unwrap()
                .variant(),
            ButtonVariant::Primary
        );
        assert_eq!(
            surface
                .host
                .get(NAV_RECOVERY_SETTINGS)
                .unwrap()
                .component::<Button>()
                .unwrap()
                .variant(),
            ButtonVariant::Secondary
        );
        assert_eq!(
            surface
                .host
                .get(NAV_RECOVERY_SWITCH_WORKSPACE)
                .unwrap()
                .component::<Button>()
                .unwrap()
                .variant(),
            ButtonVariant::Secondary
        );
        let recovery_frame = Rect::new(0., 0., 560., 280.);
        surface.host.set_window_active(true);
        for theme in Theme::ALL {
            let palette = Palette::from(theme);
            let mut scene = Scene::new();
            surface
                .host
                .render(
                    &mut scene,
                    &mut host.text,
                    recovery_frame,
                    recovery_frame,
                    palette,
                )
                .unwrap();
            let settings_frame = surface.host.get(NAV_RECOVERY_SETTINGS).unwrap().frame();
            let switch_frame = surface
                .host
                .get(NAV_RECOVERY_SWITCH_WORKSPACE)
                .unwrap()
                .frame();
            let expected_bg = palette.color("button-secondary-ground").unwrap();
            let expected_border = palette.color("button-secondary-border").unwrap();
            for (name, frame) in [
                ("Settings", settings_frame),
                ("Switch Workspace", switch_frame),
            ] {
                let quad = scene
                    .primitives()
                    .iter()
                    .find_map(|p| match p {
                        tekes_ui_scene::Primitive::Quad(q) if q.rect == frame => Some(q),
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("{name} button quad missing in {theme:?}"));
                assert_eq!(quad.fill, expected_bg, "{name} fill in {theme:?}");
                assert_eq!(
                    quad.border_color, expected_border,
                    "{name} border in {theme:?}"
                );
                assert!(
                    quad.border_width > 0.0,
                    "{name} hairline border in {theme:?}"
                );
            }
        }
    }
}
