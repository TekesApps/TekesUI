//! Local column routing uses the original ContentHost; process columns keep IPC.
use super::*;
use crate::RegionFocusTarget;

impl crate::HostedWindow {
    /// Move keyboard ownership in a caller-defined cycle, skipping hidden or disabled
    /// stops. Returns false when there is no destination or an overlay, composition
    /// or transition owns input. No container is opened or switched by this operation.
    pub fn cycle_region_focus(
        &mut self,
        window: &Window,
        route: &[RegionFocusTarget<'_>],
        reverse: bool,
    ) -> Result<bool> {
        self.0.cycle_region_focus(window, route, reverse)
    }
}

impl Host {
    /// Preserve non-primary native gestures for local Content owners. Capture
    /// lives in the original Host, so hiding/unmounting/cancelling that owner
    /// retires it without a second window-level gesture state.
    pub(super) fn local_secondary_pointer(&mut self, event: &Event) -> Result<bool> {
        let Event::Mouse(mouse) = event else {
            return Ok(false);
        };
        let content_event = toolbar_pointer(*mouse);
        let ContentEvent::Pointer(pointer) = &content_event else {
            unreachable!()
        };
        if pointer.button.is_none() || pointer.is_primary() {
            return Ok(false);
        }
        if self.settings_mgr.is_settings_window
            || self.layout.sidebar_motion.needs_frame()
            || self.open_toolbar().is_some()
        {
            return Ok(false);
        }
        let open_panels: Vec<bool> = (0..self.panel_mgr.panels.len())
            .map(|i| self.panel_input_open(i))
            .collect();
        if !self.settings_mgr.is_settings_window
            && let Some(overlay_idx) = self.local_overlay_panel()
        {
            let modal_idx = self.local_modal_panel();
            if matches!(pointer.phase, PointerPhase::Drag | PointerPhase::Up) {
                for (index, panel) in self.panel_mgr.panels.iter_mut().enumerate() {
                    if !open_panels[index] || modal_idx.is_some_and(|m| m != index) {
                        continue;
                    }
                    if let Some(local) = &mut panel.local
                        && self
                            .layout
                            .with_panel_text(local, &mut self.text, |local, text| {
                                local.captured_pointer_event(*pointer, text)
                            })?
                            .is_some()
                    {
                        return Ok(true);
                    }
                }
                return Ok(modal_idx.is_some());
            }
            if pointer.phase == PointerPhase::Down {
                let target_index =
                    self.panel_mgr
                        .panels
                        .iter()
                        .enumerate()
                        .position(|(i, panel)| {
                            open_panels[i]
                                && panel.local.is_some()
                                && panel.content_contains(pointer.position)
                                && (self.layout.presentation.is_none()
                                    || panel.clip.contains(pointer.position))
                                && panel.frame_viewport == panel.viewport
                                && panel.frame_size == panel.content_size()
                        });
                if target_index != Some(overlay_idx) {
                    if modal_idx != Some(overlay_idx)
                        && let Some(local) = &mut self.panel_mgr.panels[overlay_idx].local
                    {
                        local.cancel();
                    }
                    return Ok(true);
                }
            }
        }
        if matches!(pointer.phase, PointerPhase::Drag | PointerPhase::Up) {
            for (index, panel) in self.panel_mgr.panels.iter_mut().enumerate() {
                if !open_panels[index] {
                    continue;
                }
                if let Some(local) = &mut panel.local
                    && self
                        .layout
                        .with_panel_text(local, &mut self.text, |local, text| {
                            local.captured_pointer_event(*pointer, text)
                        })?
                        .is_some()
                {
                    return Ok(true);
                }
            }
            return Ok(false);
        }
        if self
            .nav_mgr
            .recovery_surface
            .as_ref()
            .is_some_and(|surface| surface.frame.contains(pointer.position))
        {
            return Ok(false);
        }
        let index = if pointer.phase == PointerPhase::Down {
            self.panel_mgr
                .panels
                .iter()
                .enumerate()
                .position(|(i, panel)| {
                    open_panels[i]
                        && panel.local.is_some()
                        && panel.content_contains(pointer.position)
                        && (self.layout.presentation.is_none()
                            || panel.clip.contains(pointer.position))
                        && panel.frame_viewport == panel.viewport
                        && panel.frame_size == panel.content_size()
                })
        } else {
            None
        };
        let Some(index) = index else { return Ok(false) };
        let local = self.panel_mgr.panels[index].local.as_mut().unwrap();
        let response = self
            .layout
            .with_panel_text(local, &mut self.text, |local, text| {
                local.event_with_response(&content_event, text)
            })?;
        if response.consumed {
            let mut opened_overlay = false;
            if let Some(local) = &mut self.panel_mgr.panels[index].local {
                local.with_host(&mut |host| opened_overlay = host.input_overlay_owner().is_some());
            }
            if opened_overlay {
                for (other, panel) in self.panel_mgr.panels.iter_mut().enumerate() {
                    if other == index {
                        continue;
                    }
                    if let Some(local) = &mut panel.local {
                        let mut has_overlay = false;
                        local.with_host(&mut |host| {
                            has_overlay = host.input_overlay_owner().is_some();
                        });
                        if has_overlay {
                            local.cancel();
                        }
                    }
                }
            }
        }
        Ok(response.consumed)
    }
    /// Local column currently owning an active overlay (context menu, popover, dialog),
    /// preferring `self.layout.focused` when multiple overlays exist.
    pub(super) fn local_overlay_panel(&mut self) -> Option<usize> {
        let focused = self.layout.focused;
        let len = self.panel_mgr.panels.len();
        for index in std::iter::once(focused).chain((0..len).filter(|&i| i != focused)) {
            let Some(panel) = self.panel_mgr.panels.get_mut(index) else {
                continue;
            };
            if panel.bounds.size.width <= 0. {
                continue;
            }
            let Some(local) = panel.local.as_mut() else {
                continue;
            };
            let mut active = false;
            local.with_host(&mut |host| active = host.input_overlay_owner().is_some());
            if active {
                return Some(index);
            }
        }
        None
    }
    /// Local column currently owning a modal `DialogContent`.
    pub(super) fn local_modal_panel(&mut self) -> Option<usize> {
        let overlay = self.local_overlay_panel()?;
        let panel = self.panel_mgr.panels.get_mut(overlay)?;
        let local = panel.local.as_mut()?;
        let mut is_modal = false;
        local.with_host(&mut |host| {
            is_modal = host.input_overlay_owner().is_some_and(|(id, _)| {
                host.get(id)
                    .and_then(|node| {
                        node.component::<tekes_ui_controls::composition::DialogContent>()
                    })
                    .is_some_and(|dialog| dialog.is_open())
            });
        });
        is_modal.then_some(overlay)
    }
    pub(super) fn switcher_overlay_active(&self) -> bool {
        (self.layout.presentation_layout.tabs.is_some()
            && self
                .layout
                .presentation_tabs
                .as_ref()
                .is_some_and(|tabs| tabs.content_host().input_overlay_owner().is_some()))
            || (self.presentation_creation_frame().is_some()
                && self
                    .layout
                    .presentation_creation_grid
                    .as_ref()
                    .is_some_and(|grid| grid.host.input_overlay_owner().is_some()))
    }
    pub(super) fn local_overlay_yields_chrome_key(&mut self) -> bool {
        !self.settings_mgr.is_settings_window
            && self.open_toolbar().is_none()
            && !self.switcher_overlay_active()
            && self.local_overlay_panel().is_some()
    }
    pub(super) fn is_key_or_text_event(event: &Event) -> bool {
        matches!(
            event,
            Event::Key(_)
                | Event::TextKey(_)
                | Event::TextCommit { .. }
                | Event::TextPreedit { .. }
                | Event::TextUnmark
                | Event::TextCommand(_)
        )
    }
    pub(super) fn is_search_shortcut(event: &Event) -> bool {
        matches!(event, Event::Key(key) if key.kind == KeyEventKind::Down
            && key.modifiers.command && !key.modifiers.control && !key.modifiers.alt && !key.modifiers.shift && !key.modifiers.function
            && key.characters_ignoring_modifiers.eq_ignore_ascii_case("f"))
    }
    fn local_focus_blocked(&mut self) -> bool {
        if self.layout.sidebar_motion.needs_frame()
            || self.open_toolbar().is_some()
            || self.composition_in_progress()
            || self.switcher_overlay_active()
        {
            return true;
        }
        self.panel_mgr.panels.iter_mut().any(|panel| {
            let mut overlay = false;
            if let Some(local) = &mut panel.local {
                local.with_host(&mut |host| overlay = host.input_overlay_owner().is_some());
            }
            overlay
        })
    }

    pub(super) fn route_external_input(
        &mut self,
        active: bool,
        position: Option<tekes_ui_platform_macos::Point>,
        items: Vec<crate::ExternalInput>,
    ) -> bool {
        if self.settings_mgr.is_settings_window
            || !self.navigation_confirmed()
            || self.local_focus_blocked()
        {
            return false;
        }
        let point = position.map(|p| Point::new(p.x as f32, p.y as f32));
        // A Finder drag can begin while Finder is still the active application.
        // It targets the visible card by position, never a retained keyboard owner.
        let index = if let Some(point) = point {
            let Some(index) = self.panel_mgr.panels.iter().position(|panel| {
                !panel.retired
                    && panel.logically_visible
                    && panel.content_frame().contains(point)
                    && (self.layout.presentation.is_none() || panel.clip.contains(point))
            }) else {
                return false;
            };
            index
        } else {
            if !active
                || self.actual_toolbar_owner().is_some()
                || self
                    .layout
                    .presentation_tabs
                    .as_ref()
                    .is_some_and(|tabs| tabs.content_host().focused().is_some())
                || self
                    .layout
                    .presentation_creation_grid
                    .as_ref()
                    .is_some_and(|grid| grid.host.focused().is_some())
            {
                return false;
            }
            self.layout.focused
        };
        self.panel_mgr
            .panels
            .get_mut(index)
            .filter(|panel| !panel.retired && panel.logically_visible && !panel.bounds.is_empty())
            .and_then(|panel| panel.local.as_mut())
            .is_some_and(|local| local.external_input(point, items))
    }

    fn cycle_region_focus(
        &mut self,
        window: &impl HostEventWindow,
        route: &[RegionFocusTarget<'_>],
        reverse: bool,
    ) -> Result<bool> {
        use RegionFocusTarget::*;
        use tekes_ui_controls::composition::KeyedSelectableListContent;

        if !window.is_active()
            || !window.is_key_window()
            || self.settings_mgr.is_settings_window
            || !self.navigation_confirmed()
            || self.local_focus_blocked()
        {
            return Ok(false);
        }
        let mut stops = Vec::new();
        let mut current = None;
        for &target in route {
            let (Component(container, _) | FirstList(container) | First(container)) = target;
            let Some((index, panel)) =
                self.panel_mgr.panels.iter_mut().enumerate().find(|(_, p)| {
                    p.module_id == container
                        && !p.retired
                        && p.logically_visible
                        && !p.bounds.is_empty()
                })
            else {
                continue;
            };
            let Some(local) = &mut panel.local else {
                continue;
            };
            local.with_host(&mut |host| {
                let matches = |id| {
                    host.get(id).is_some_and(|node| {
                        node.visible().is_some_and(|rect| !rect.is_empty())
                            && match target {
                                Component(_, wanted) => id == wanted,
                                FirstList(_) => {
                                    node.component::<KeyedSelectableListContent>().is_some()
                                }
                                First(_) => true,
                            }
                    })
                };
                if let Some((id, _)) = host
                    .focus_targets()
                    .into_iter()
                    .find(|&(id, _)| matches(id))
                {
                    if self.layout.focused == index && host.focused().is_some_and(matches) {
                        current = Some((index, id));
                    }
                    stops.push((index, id));
                }
            });
        }
        if reverse {
            stops.reverse();
        }
        if let Some(pos) = stops.iter().position(|&stop| Some(stop) == current) {
            stops.rotate_left(pos + 1);
            stops.pop();
        }
        for (index, id) in stops {
            if self.focus_local_target(index, id)? {
                window.set_text_input_state(self.local_text_state(true));
                window.request_redraw();
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Resolve the declared destination only while ordinary input may change focus.
    fn available_search_entry(&mut self) -> Option<(usize, ComponentId)> {
        if self.local_focus_blocked() {
            return None;
        }
        let open_panels: Vec<bool> = (0..self.panel_mgr.panels.len())
            .map(|i| self.panel_input_open(i))
            .collect();
        self.panel_mgr
            .panels
            .iter_mut()
            .enumerate()
            .find_map(|(index, panel)| {
                if !open_panels[index] {
                    return None;
                }
                let local = panel.local.as_mut()?;
                let target = local.options.search_entry?;
                let mut enabled = false;
                local.with_host(&mut |host| {
                    enabled = host.text_surface(target).is_some_and(|surface| {
                        !surface.input().is_disabled() && !surface.input().is_read_only()
                    })
                });
                enabled.then_some((index, target))
            })
    }
    /// Use the existing presentation operations before the normal layout pass.
    /// A hidden Nav or Others destination retains its original backing Host.
    pub(super) fn reveal_registered_search(&mut self) -> Result<bool> {
        let Some((index, _)) = self.available_search_entry() else {
            return Ok(false);
        };
        let id = self.panel_mgr.panels[index].module_id.clone();
        if let Some(state) = &mut self.layout.presentation {
            if state.nav_bar_id() == Some(id.as_str()) {
                if !state.nav_bar_visible() {
                    state.toggle_nav_bar()?;
                }
            } else if state.focus_id() == id {
                if state.others_expanded() {
                    state.toggle_others_expanded()?;
                }
            } else {
                state.open(&id)?;
                if !state.others_visible() {
                    state.toggle_others()?;
                }
            }
            self.cancel_toolbar_input();
            self.layout.drag_split = None;
            self.layout.outer_view.cancel(&mut self.layout.outer);
            self.layout.inner_view.cancel(&mut self.layout.inner);
        }
        Ok(true)
    }
    /// Admit focus after layout and publish through the ordinary local text route.
    pub(super) fn focus_registered_search(&mut self) -> Result<bool> {
        let Some((index, target)) = self.available_search_entry() else {
            return Ok(false);
        };
        if self.panel_mgr.panels[index].bounds.is_empty() {
            return Ok(false);
        }
        self.focus_local_target(index, target)
    }
    fn focus_local_target(&mut self, index: usize, target: ComponentId) -> Result<bool> {
        let mut accepted = false;
        self.panel_mgr.panels[index]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |host| {
                host.focus(Some(target), true);
                accepted = host.focused() == Some(target);
            });
        if !accepted {
            return Ok(false);
        }
        self.set_toolbar_focus(None, false);
        if let Some(tabs) = &mut self.layout.presentation_tabs {
            tabs.blur();
        }
        if let Some(grid) = &mut self.layout.presentation_creation_grid {
            grid.host.focus(None, false);
        }
        if let Some(recovery) = &mut self.nav_mgr.recovery_surface {
            recovery.host.focus(None, false);
        }
        for (other, panel) in self.panel_mgr.panels.iter_mut().enumerate() {
            if other != index {
                if let Some(local) = &mut panel.local {
                    local.with_host(&mut |host| {
                        host.focus(None, false);
                    });
                } else {
                    panel.request(InputKind::Cancel, 0., 0.)?;
                }
            }
        }
        self.layout.focused = index;
        Ok(true)
    }
    pub(super) fn content_accessibility_publication(
        &mut self,
        active: bool,
    ) -> Option<tekes_ui_macos_bridge::content_accessibility::WindowAccessibilityPublication> {
        self.content_accessibility_publication_timed(active, false)
            .0
    }

    /// Prepare all original Hosts in actual paint order; toolbar is composited last.
    pub(super) fn content_accessibility_publication_timed(
        &mut self,
        active: bool,
        measure: bool,
    ) -> (
        Option<tekes_ui_macos_bridge::content_accessibility::WindowAccessibilityPublication>,
        super::AccessibilityBuildTiming,
    ) {
        use tekes_ui_macos_bridge::content_accessibility::{
            ContentAccessibilityOwner, ContentAccessibilitySnapshot, WindowAccessibilityPublication,
        };
        let mut timing = super::AccessibilityBuildTiming::default();
        if !active {
            let t0 = measure.then(std::time::Instant::now);
            let pub_val = WindowAccessibilityPublication::prepare(Vec::new());
            if let Some(t0) = t0 {
                timing.prepare_ns = t0.elapsed().as_nanos() as u64;
            }
            return (pub_val, timing);
        }
        let t_map0 = measure.then(std::time::Instant::now);
        self.toolbar_accessibility_nodes(active); // refresh original stamped target map
        let t_map1 = measure.then(std::time::Instant::now);
        let local_overlay = if !self.settings_mgr.is_settings_window
            && self.open_toolbar().is_none()
            && !self.switcher_overlay_active()
        {
            self.local_overlay_panel()
        } else {
            None
        };
        let open_panels: Vec<bool> = (0..self.panel_mgr.panels.len())
            .map(|i| self.panel_input_open(i))
            .collect();
        let mut fragments = Vec::new();
        if self.open_toolbar().is_none() {
            for (i, panel) in self.panel_mgr.panels.iter_mut().enumerate() {
                if local_overlay.is_some_and(|owner| owner != i)
                    || !open_panels[i]
                    || panel.bounds.size.width <= 0.
                    || (self.settings_mgr.is_settings_window
                        && i == 0
                        && (!self.layout.leading_visible
                            || self.layout.sidebar_motion.needs_frame()))
                {
                    continue;
                }
                if let Some(local) = &mut panel.local {
                    let cached = &mut panel.cached_ax_snapshot;
                    let mut snapshot = None;
                    local.with_host(&mut |h| {
                        let stamp = h.ax_publication_stamp();
                        if let Some((cached_stamp, snap)) = cached.as_ref()
                            && *cached_stamp == stamp
                            && snap.is_current()
                        {
                            snapshot = Some(snap.clone());
                            return;
                        }
                        snapshot = ContentAccessibilitySnapshot::from_host(h);
                        *cached = snapshot.as_ref().map(|snap| (stamp, snap.clone()));
                    });
                    let Some(snapshot) = snapshot else {
                        return (None, timing);
                    };
                    fragments.push((ContentAccessibilityOwner(i as u64 + 1), snapshot));
                }
            }
        }
        let t_panels1 = measure.then(std::time::Instant::now);
        let modal = self
            .panel_mgr
            .panels
            .iter()
            .position(|panel| panel.mounted_toolbar.modal());
        for (index, panel) in self.panel_mgr.panels.iter().enumerate() {
            if local_overlay.is_some()
                || modal.is_some_and(|owner| owner != index)
                || panel.mounted_toolbar.host.semantics().is_empty()
            {
                continue;
            }
            let mut keys = std::collections::HashMap::new();
            for node in panel.mounted_toolbar.host.semantics() {
                for (target, part) in std::iter::once((node.target, None)).chain(
                    node.parts
                        .iter()
                        .map(|(target, part)| (*target, Some(part.index))),
                ) {
                    if let Some((key, _, _)) = self
                        .toolbar_mgr
                        .toolbar_ax
                        .iter()
                        .find(|(_, i, t)| *i == index && *t == target)
                    {
                        let Some(ckey) = tekes_ui_macos_bridge::content_accessibility::content_key(
                            panel.mounted_toolbar.host.content_host(),
                            node.node.id,
                            part,
                        ) else {
                            return (None, timing);
                        };
                        keys.insert(ckey, *key);
                    }
                }
            }
            let Some(raw_toolbar) =
                ContentAccessibilitySnapshot::from_host(panel.mounted_toolbar.host.content_host())
            else {
                return (None, timing);
            };
            let Some(toolbar) = raw_toolbar.with_native_keys(&keys) else {
                return (None, timing);
            };
            fragments.push((
                ContentAccessibilityOwner(Self::toolbar_accessibility_owner(index)),
                toolbar,
            ));
        }
        if modal.is_none()
            && local_overlay.is_none()
            && let Some(tabs) = self.presentation_tabs_publication()
        {
            fragments.push(tabs);
        }
        if modal.is_none()
            && local_overlay.is_none()
            && let Some(grid) = self.presentation_creation_grid_publication()
        {
            fragments.push(grid);
        }
        if modal.is_none()
            && local_overlay.is_none()
            && let Some(recovery) = self.navigation_recovery_publication()
        {
            fragments.push(recovery);
        }
        let t_chrome1 = measure.then(std::time::Instant::now);
        let pub_val = WindowAccessibilityPublication::prepare(fragments);
        let t_prep1 = measure.then(std::time::Instant::now);
        if let (Some(a), Some(b), Some(c), Some(d), Some(e)) =
            (t_map0, t_map1, t_panels1, t_chrome1, t_prep1)
        {
            timing.toolbar_map_ns = b.duration_since(a).as_nanos() as u64;
            timing.panels_ns = c.duration_since(b).as_nanos() as u64;
            timing.chrome_ns = d.duration_since(c).as_nanos() as u64;
            timing.prepare_ns = e.duration_since(d).as_nanos() as u64;
            if let Some(p) = &pub_val {
                timing.total_nodes = p.nodes().len();
                timing.total_layouts = p.text_layouts().map_or(0, |m| m.len());
            }
        }
        (pub_val, timing)
    }
    pub(super) fn local_text_state(
        &mut self,
        active: bool,
    ) -> Option<tekes_ui_platform_macos::TextInputState> {
        if !active
            || self.layout.sidebar_motion.needs_frame()
            || self.open_toolbar().is_some()
            || self.switcher_overlay_active()
            || self
                .nav_mgr
                .recovery_surface
                .as_ref()
                .is_some_and(|surface| surface.host.focused().is_some())
        {
            return None;
        }
        if let Some(overlay_index) = self.local_overlay_panel() {
            if !self.panel_input_open(overlay_index) {
                return None;
            }
            let mut state = None;
            self.panel_mgr
                .panels
                .get_mut(overlay_index)?
                .local
                .as_mut()?
                .with_host(&mut |h| state = crate::columns::text_state(h));
            return state;
        }
        if self
            .layout
            .presentation_tabs
            .as_ref()
            .is_some_and(|tabs| tabs.content_host().focused().is_some())
            || self
                .layout
                .presentation_creation_grid
                .as_ref()
                .is_some_and(|grid| grid.host.focused().is_some())
        {
            return None;
        }
        if let Some(state) = crate::columns::text_state(
            self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .host
                .content_host(),
        ) {
            return Some(state);
        }
        if self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .content_host()
            .focused()
            .is_some()
        {
            return None;
        }
        if !self.panel_input_open(self.layout.focused) {
            return None;
        }
        let mut state = None;
        self.panel_mgr
            .panels
            .get_mut(self.layout.focused)?
            .local
            .as_mut()?
            .with_host(&mut |h| state = crate::columns::text_state(h));
        state
    }
    pub(super) fn handle_local_caret_blink(&mut self, active: bool) -> bool {
        if self
            .local_text_state(active)
            .is_some_and(|s| !s.read_only && s.selection.is_empty())
        {
            self.text.0.caret_visible = !self.text.0.caret_visible;
            true
        } else {
            self.text.0.caret_visible = true;
            false
        }
    }
    pub(super) fn local_content_event<W: super::HostEventWindow>(
        &mut self,
        event: &Event,
        w: &W,
    ) -> Result<bool> {
        let switcher_overlay = self.switcher_overlay_active();
        let local_overlay_owns_key = Self::is_key_or_text_event(event)
            && !switcher_overlay
            && self.local_overlay_panel().is_some();
        if !w.is_active()
            || switcher_overlay
            || (!local_overlay_owns_key
                && (self
                    .layout
                    .presentation_tabs
                    .as_ref()
                    .is_some_and(|tabs| tabs.content_host().focused().is_some())
                    || self
                        .layout
                        .presentation_creation_grid
                        .as_ref()
                        .is_some_and(|grid| grid.host.focused().is_some())))
            || self.layout.sidebar_motion.needs_frame()
            || self.open_toolbar().is_some()
            || (Self::is_key_or_text_event(event)
                && self
                    .nav_mgr
                    .recovery_surface
                    .as_ref()
                    .is_some_and(|surface| surface.host.focused().is_some()))
        {
            return Ok(false);
        }
        if matches!(event, Event::CaretBlink) {
            return Ok(self.handle_local_caret_blink(w.is_active()));
        }
        if let Event::Accessibility { target, action } = event {
            let Some(publication) = w.accessibility_publication() else {
                return Ok(false);
            };
            let Some(owner) = publication.owner(*target) else {
                return Ok(false);
            };
            let Some(index) = owner.0.checked_sub(1).and_then(|i| usize::try_from(i).ok()) else {
                return Ok(false);
            };
            if !self.panel_input_open(index) {
                return Ok(false);
            }
            let Some(panel) = self.panel_mgr.panels.get_mut(index) else {
                return Ok(false);
            };
            if panel.bounds.size.width <= 0. {
                return Ok(false);
            }
            let Some(local) = &mut panel.local else {
                return Ok(false);
            };
            let consumed = self
                .layout
                .with_panel_text(local, &mut self.text, |local, text| {
                    let mut consumed = false;
                    local.with_host(&mut |h| {
                        let _ = h.with_text_input(text, |h| {
                            consumed = publication
                                .dispatch(owner, h, *target, action.clone())
                                .consumed;
                        });
                    });
                    if consumed {
                        local.dispatch_actions();
                        local.with_host(&mut |h| {
                            let _ = h.with_text_input(text, |_| {});
                        });
                    }
                    consumed
                });
            if consumed {
                self.layout.focused = index;
                self.set_toolbar_focus(None, false);
            }
            return Ok(consumed);
        }
        self.local_content_input(event, w)
    }
    // Called after window activity, modal/navigation and accessibility routing.
    fn local_content_input(
        &mut self,
        event: &Event,
        w: &dyn tekes_ui_module_runtime::ContentClipboard,
    ) -> Result<bool> {
        let index = if let Event::Scroll(s) = event {
            let point = Point::new(s.position.x as f32, s.position.y as f32);
            let target = self.panel_mgr.panels.iter().position(|p| {
                p.local.is_some()
                    && p.content_contains(point)
                    && (self.layout.presentation.is_none() || p.clip.contains(point))
            });
            if let Some(modal_idx) = self.local_modal_panel()
                && target != Some(modal_idx)
            {
                return Ok(true);
            }
            target
        } else if let Some(overlay_index) = self.local_overlay_panel() {
            Some(overlay_index)
        } else if self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .content_host()
            .focused()
            .is_none()
        {
            Some(self.layout.focused)
        } else {
            None
        };
        let Some(index) = index.filter(|&i| self.panel_input_open(i)) else {
            return Ok(false);
        };
        let Some(local) = self
            .panel_mgr
            .panels
            .get_mut(index)
            .and_then(|p| p.local.as_mut())
        else {
            return Ok(false);
        };
        // Unclaimed application/window shortcuts must retain the outer fallback.
        if let Event::Key(key) = event
            && key.kind == KeyEventKind::Down
            && key.modifiers.command
            && (key.modifiers.control
                || key.modifiers.alt
                || (!matches!(
                    key.key_code,
                    36 | 51 | 76 | 115 | 116 | 117 | 119 | 121 | 123 | 124 | 125 | 126
                ) && !matches!(
                    key.characters_ignoring_modifiers
                        .to_ascii_lowercase()
                        .as_str(),
                    "a" | "z" | "c" | "x" | "v"
                )))
        {
            return Ok(false);
        }
        match event {
            Event::Key(_)
            | Event::TextKey(_)
            | Event::TextCommit { .. }
            | Event::TextPreedit { .. }
            | Event::TextUnmark
            | Event::TextCommand(_) => {}
            Event::Scroll(s) => {
                if std::env::var_os("TEKESUI_APPHOST_BODY_SCROLL_TRACE").is_some() {
                    host_diag!(
                        "APPHOST_BODY_SCROLL owner={} position={:?} delta={:?} precise={} phase={:?} momentum={:?} timestamp={}",
                        local.id(),
                        s.position,
                        s.delta,
                        s.precise,
                        s.phase,
                        s.momentum_phase,
                        s.timestamp
                    );
                }
            }
            _ => return Ok(false),
        }
        self.layout
            .with_panel_text(local, &mut self.text, |local, text| {
                local.window_event(event, w, text)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_color_source_preserves_each_windows_appearance() {
        let source = std::rc::Rc::new(std::cell::Cell::new(tekes_ui_tokens::Theme::LIGHT.into()));
        let make = |theme| {
            crate::AppWindow::new(crate::AppProfile { modules: vec![] })
                .theme(theme)
                .palette_source(source.clone())
                .into_host(false)
        };
        let dark = make(tekes_ui_tokens::Theme::DARK);
        let light = make(tekes_ui_tokens::Theme::LIGHT);
        fn custom_accent(
            _id: usize,
            role: &str,
            _theme: tekes_ui_tokens::Theme,
        ) -> Option<tekes_ui_tokens::Rgba> {
            (role == "action-primary-ground").then(|| tekes_ui_tokens::Rgba::rgb8(18, 52, 86))
        }
        let custom =
            tekes_ui_tokens::CustomPaletteSource::new(9, "window-column-test", custom_accent);
        source.set(Palette::from_custom(
            tekes_ui_tokens::Theme::LIGHT_INCREASED,
            custom,
        ));
        assert_eq!(
            dark.palette(),
            Palette::from_custom(tekes_ui_tokens::Theme::DARK, custom)
        );
        assert_eq!(
            light.palette(),
            Palette::from_custom(tekes_ui_tokens::Theme::LIGHT, custom)
        );
        assert_eq!(
            source.get().theme,
            tekes_ui_tokens::Theme::LIGHT_INCREASED,
            "painting one window cannot rewrite another window's source"
        );
    }
    #[derive(Debug, Default)]
    struct PointerRecorder(Vec<PointerEvent>);
    impl tekes_ui_controls::composition::Component for PointerRecorder {
        fn measure(
            &mut self,
            _: &mut dyn tekes_ui_controls::ButtonTextRenderer,
            size: tekes_ui_scene::Size,
        ) -> tekes_ui_controls::layout::MeasuredChild {
            tekes_ui_controls::layout::MeasuredChild::new(size)
        }
        fn paint(
            &mut self,
            _: &mut Scene,
            _: &mut dyn tekes_ui_controls::ButtonTextRenderer,
            _: Rect,
            _: Rect,
            _: tekes_ui_controls::composition::ContentTheme,
        ) {
        }
        fn interactive(&self) -> bool {
            true
        }
        fn pointer_event(
            &mut self,
            p: &PointerEvent,
        ) -> tekes_ui_controls::composition::ContentResponse {
            self.0.push(*p);
            tekes_ui_controls::composition::ContentResponse {
                capture_pointer: p.phase == PointerPhase::Down,
                ..tekes_ui_controls::composition::ContentResponse::consumed(true)
            }
        }
    }
    #[test]
    fn local_secondary_drag_retains_metadata_across_toolbar_and_other_container() {
        use crate::{AppWindow, LocalContainer};
        use tekes_ui_controls::composition::*;
        let columns = ["first", "second"]
            .into_iter()
            .map(|name| {
                LocalContainer::new(
                    name,
                    Content::new(ComponentId(1), PointerRecorder::default()),
                )
                .unwrap()
                .into()
            })
            .collect();
        let mut window = AppWindow::from_columns(columns).unwrap().into_host(false);
        assert!(window.mount_columns());
        for (i, panel) in window.panel_mgr.panels.iter_mut().enumerate() {
            panel
                .geometry_with_header(Rect::new(i as f32 * 200., 0., 200., 260.), 1., 52., 0.)
                .unwrap();
            panel.frame_viewport = panel.viewport;
            panel.frame_size = panel.content_size();
            let frame = panel.content_frame();
            panel
                .local
                .as_mut()
                .unwrap()
                .render(
                    &mut Scene::new(),
                    &mut window.text,
                    frame,
                    frame,
                    tekes_ui_tokens::Theme::LIGHT.into(),
                )
                .unwrap();
        }
        let mouse = |kind, x, y| {
            Event::Mouse(MouseEvent {
                kind,
                position: tekes_ui_platform_macos::Point { x, y },
                modifiers: tekes_ui_platform_macos::Modifiers {
                    shift: true,
                    ..Default::default()
                },
            })
        };
        let down = mouse(
            MouseEventKind::Down {
                button: MouseButton::Right,
                click_count: 2,
            },
            70.,
            100.,
        );
        assert!(window.local_secondary_pointer(&down).unwrap());
        assert!(
            window
                .local_secondary_pointer(&mouse(
                    MouseEventKind::Dragged {
                        button: MouseButton::Right
                    },
                    300.,
                    20.
                ))
                .unwrap()
        );
        assert!(
            window
                .local_secondary_pointer(&mouse(
                    MouseEventKind::Up {
                        button: MouseButton::Right,
                        click_count: 2
                    },
                    300.,
                    100.
                ))
                .unwrap()
        );
        window.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |host| {
                let events = &host
                    .get(ComponentId(1))
                    .unwrap()
                    .component::<PointerRecorder>()
                    .unwrap()
                    .0;
                assert_eq!(events.len(), 3);
                assert!(
                    events
                        .iter()
                        .all(|e| e.button == Some(PointerButton::Secondary) && e.modifiers.shift)
                );
                assert_eq!(events[1].position, Point::new(300., 20.));
                assert!(host.pointer_capture().is_none());
            });
        window.panel_mgr.panels[1]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |host| {
                assert!(
                    host.get(ComponentId(1))
                        .unwrap()
                        .component::<PointerRecorder>()
                        .unwrap()
                        .0
                        .is_empty()
                )
            });
        assert!(window.local_secondary_pointer(&down).unwrap());
        window.panel_mgr.panels[0].local.as_mut().unwrap().cancel();
        assert!(
            !window
                .local_secondary_pointer(&mouse(
                    MouseEventKind::Up {
                        button: MouseButton::Right,
                        click_count: 1
                    },
                    300.,
                    100.
                ))
                .unwrap()
        );
        window.settings_mgr.is_settings_window = true;
        assert!(!window.local_secondary_pointer(&down).unwrap());
    }

    #[test]
    fn local_content_input_routes_cmd_navigation_and_deletion_keys_to_focused_editor() {
        use crate::{AppWindow, LocalContainer};
        use tekes_ui_controls::composition::*;
        use tekes_ui_platform_macos::{KeyEvent, Modifiers};

        struct DummyClipboard;
        impl tekes_ui_module_runtime::ContentClipboard for DummyClipboard {
            fn clipboard_text(&self) -> Option<String> {
                None
            }
            fn set_clipboard_text(&self, _text: &str) {}
        }

        let container = LocalContainer::new(
            "editor",
            Content::new(
                ComponentId(1),
                TextFieldContent::multiline("Input", "hello world"),
            ),
        )
        .unwrap();
        let mut window = AppWindow::from_containers(
            vec![container.into()],
            crate::PresentationOptions::new("editor"),
        )
        .unwrap()
        .into_host(false);
        assert!(window.mount_columns());
        window.panel_mgr.panels[0]
            .geometry_with_header(Rect::new(0., 0., 260., 180.), 1., 52., 0.)
            .unwrap();
        let frame = window.panel_mgr.panels[0].content_frame();
        window.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .render(
                &mut Scene::new(),
                &mut window.text,
                frame,
                frame,
                tekes_ui_tokens::Theme::LIGHT.into(),
            )
            .unwrap();
        window.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |host| {
                assert!(host.focus(Some(ComponentId(1)), true));
                host.get_mut(ComponentId(1))
                    .unwrap()
                    .component_mut::<TextFieldContent>()
                    .unwrap()
                    .select(5, false);
            });

        let clipboard = DummyClipboard;
        let cmd_key = |key_code: u16, chars: &str| {
            Event::Key(KeyEvent {
                kind: KeyEventKind::Down,
                key_code,
                characters: chars.into(),
                characters_ignoring_modifiers: chars.into(),
                is_repeat: false,
                modifiers: Modifiers {
                    command: true,
                    ..Modifiers::NONE
                },
            })
        };

        assert!(
            !window
                .local_content_input(&cmd_key(13, "w"), &clipboard)
                .unwrap()
        );
        assert!(
            window
                .local_content_input(&cmd_key(123, ""), &clipboard)
                .unwrap()
        );
        window.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |host| {
                assert_eq!(host.text_input_snapshot().unwrap().caret_index, 0);
            });

        assert!(
            window
                .local_content_input(&cmd_key(124, ""), &clipboard)
                .unwrap()
        );
        window.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |host| {
                assert_eq!(host.text_input_snapshot().unwrap().caret_index, 11);
            });

        assert!(
            window
                .local_content_input(&cmd_key(51, ""), &clipboard)
                .unwrap()
        );
        window.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |host| {
                assert_eq!(
                    host.get(ComponentId(1))
                        .unwrap()
                        .component::<TextFieldContent>()
                        .unwrap()
                        .text(),
                    ""
                );
            });
    }
    #[test]
    fn mixed_columns_mount_without_launching_local_workers() {
        use crate::{AppWindow, LocalContainer, ProcessContainer};
        use tekes_ui_controls::composition::{Content, TextFieldContent};
        let local = |id| {
            LocalContainer::new(
                id,
                Content::new(ComponentId(1), TextFieldContent::new("Notes", "local")),
            )
            .unwrap()
        };
        let process = crate::ModuleDefinition {
            id: "remote",
            create: || panic!("not in host"),
        };
        let app = AppWindow::from_columns(vec![
            local("left").into(),
            ProcessContainer::new(process).into(),
            local("right").into(),
        ])
        .unwrap();
        let mut host = app.into_host(false);
        assert!(host.mount_columns());
        assert_eq!(host.panel_mgr.panels.len(), 3);
        assert!(host.panel_mgr.panels[0].local.is_some());
        assert!(host.panel_mgr.panels[1].local.is_none());
        assert!(host.panel_mgr.panels[2].local.is_some());
        assert!(!host.panel_mgr.panels[0].needs_launch());
        assert!(host.panel_mgr.panels[1].needs_launch());
        assert!(host.panel_mgr.panels.iter().all(|p| p.pid.is_none()));
    }
}

#[cfg(test)]
mod window_publication_tests {
    use super::*;
    use crate::window_toolbar::{Contents, Declaration, Source};
    use crate::{AppWindow, LocalContainer};
    use tekes_ui_controls::composition::*;
    use tekes_ui_controls::composition::{
        ToolbarButtonDeclaration as ButtonDecl, ToolbarGroupOverflow as Overflow,
    };
    use tekes_ui_macos_bridge::content_accessibility::ContentAccessibilityOwner;
    use tekes_ui_platform_macos::{AccessibilityAction, AccessibilityRole};
    use tekes_ui_tokens::Theme;
    #[test]
    fn actual_apphost_three_hosts_keep_original_owners_and_open_toolbar_excludes_background() {
        let columns = vec![
            LocalContainer::new(
                "curve",
                Content::new(
                    ComponentId(8100),
                    PanelContent::new(Content::new(
                        ComponentId(8101),
                        TextFieldContent::new("Composer", "draft"),
                    ))
                    .unwrap(),
                ),
            )
            .unwrap()
            .into(),
            LocalContainer::new(
                "plain",
                Content::new(ComponentId(8200), Button::new("Body button")),
            )
            .unwrap()
            .into(),
        ];
        let mut window = AppWindow::from_columns(columns).unwrap().into_host(false);
        assert!(window.mount_columns());
        for (i, panel) in window.panel_mgr.panels.iter_mut().enumerate() {
            panel.bounds = Rect::new(i as f32 * 180., 40., 180., 150.);
            let mut result = None;
            panel.local.as_mut().unwrap().with_host(&mut |h| {
                result = Some(h.render(
                    &mut Scene::new(),
                    &mut window.text,
                    panel.bounds,
                    panel.bounds,
                    Theme::LIGHT.into(),
                ))
            });
            result.unwrap().unwrap();
        }
        let source = Source::Panel {
            instance: window.panel_mgr.panels[0].instance,
            index: 0,
            module: "curve".into(),
            pid: None,
            generation: 0,
        };
        window.panel_mgr.panels[window.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .sync(
                Rect::new(0., 0., 360., 200.),
                vec![ToolbarRegion::new(
                    ComponentId(10),
                    Rect::new(0., 0., 70., 40.),
                )],
                vec![Declaration {
                    id: ComponentId(100),
                    region: ComponentId(10),
                    placement: ToolbarPlacement::Navigation,
                    order: 0,
                    contents: Contents::Commands(
                        vec![ButtonDecl {
                            id: 7,
                            icon: None,
                            text: "Long original command".into(),
                            hint: None,
                            enabled: true,
                        }],
                        Overflow::Together,
                    ),
                    source,
                    preserves_focus: false,
                }],
            )
            .unwrap();
        window.panel_mgr.panels[window.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .render(&mut Scene::new(), &mut window.text, Theme::LIGHT.into())
            .unwrap();
        assert!(
            !window.panel_mgr.panels[window.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .modal()
        );
        let publication = window.content_accessibility_publication(true).unwrap();
        let composer = publication
            .nodes()
            .iter()
            .find(|n| n.label == "Composer")
            .unwrap()
            .key;
        let body = publication
            .nodes()
            .iter()
            .find(|n| n.label == "Body button")
            .unwrap()
            .key;
        assert_eq!(
            publication.owner(composer),
            Some(ContentAccessibilityOwner(1))
        );
        assert_eq!(publication.owner(body), Some(ContentAccessibilityOwner(2)));
        assert!(publication.text_layouts().unwrap().contains_key(&composer));
        let overflow = publication
            .nodes()
            .iter()
            .find(|n| n.role == AccessibilityRole::MenuButton)
            .unwrap()
            .key;
        assert_eq!(
            publication.owner(overflow),
            Some(ContentAccessibilityOwner(
                Host::toolbar_accessibility_owner(window.toolbar_mgr.toolbar_index)
            ))
        );
        assert!(
            window
                .toolbar_accessibility_action(true, overflow, AccessibilityAction::Press)
                .unwrap()
        );
        window.panel_mgr.panels[window.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .render(&mut Scene::new(), &mut window.text, Theme::LIGHT.into())
            .unwrap();
        assert!(
            window.panel_mgr.panels[window.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .modal()
        );
        let modal = window.content_accessibility_publication(true).unwrap();
        assert!(modal.owner(composer).is_none());
        assert!(modal.owner(body).is_none());
        assert!(!modal.nodes().is_empty());
        assert!(modal.nodes().iter().all(|n| modal.owner(n.key)
            == Some(ContentAccessibilityOwner(
                Host::toolbar_accessibility_owner(window.toolbar_mgr.toolbar_index)
            ))));
        assert!(
            window
                .content_accessibility_publication(false)
                .unwrap()
                .nodes()
                .is_empty()
        );
    }
}

#[cfg(test)]
mod local_clipboard_tests {
    use super::*;
    use crate::{AppWindow, LocalContainer};
    use std::cell::RefCell;
    use tekes_ui_controls::composition::{Content, TextFieldContent};
    use tekes_ui_module_runtime::ContentClipboard;
    use tekes_ui_tokens::Theme;

    struct Clipboard {
        text: RefCell<Option<String>>,
        writes: RefCell<Vec<String>>,
    }
    impl Clipboard {
        fn new(text: Option<&str>) -> Self {
            Self {
                text: RefCell::new(text.map(str::to_owned)),
                writes: RefCell::new(vec![]),
            }
        }
    }
    impl ContentClipboard for Clipboard {
        fn clipboard_text(&self) -> Option<String> {
            self.text.borrow().clone()
        }
        fn set_clipboard_text(&self, text: &str) {
            self.writes.borrow_mut().push(text.into());
            *self.text.borrow_mut() = Some(text.into());
        }
    }
    fn host(selection: std::ops::Range<usize>) -> Host {
        let local = LocalContainer::new(
            "editor",
            Content::new(ComponentId(1), TextFieldContent::new("Notes", "abc")),
        )
        .unwrap();
        let mut host = AppWindow::from_columns(vec![local.into()])
            .unwrap()
            .into_host(false);
        assert!(host.mount_columns());
        let local = host.panel_mgr.panels[0].local.as_mut().unwrap();
        let frame = Rect::new(0., 40., 300., 160.);
        local
            .render(
                &mut Scene::new(),
                &mut host.text,
                frame,
                frame,
                Theme::LIGHT.into(),
            )
            .unwrap();
        local.with_host(&mut |h| {
            h.focus(Some(ComponentId(1)), true);
            assert!(
                h.get_mut(ComponentId(1))
                    .unwrap()
                    .component_mut::<TextFieldContent>()
                    .unwrap()
                    .select_range(selection.clone())
            );
        });
        host
    }
    #[test]
    fn registered_search_shortcut_routes_container_scoped_id_and_native_text() {
        use tekes_ui_controls::composition::SearchFieldContent;
        // Both containers deliberately use ID 1; registration must route by
        // container identity, never by a global ComponentId scan.
        let search = LocalContainer::new(
            "navigation",
            Content::new(ComponentId(1), SearchFieldContent::new("Find pages", "")),
        )
        .unwrap()
        .search_entry(ComponentId(1));
        let editor = LocalContainer::new(
            "editor",
            Content::new(ComponentId(1), TextFieldContent::new("Draft", "retained")),
        )
        .unwrap();
        let mut host = AppWindow::from_columns(vec![search.into(), editor.into()])
            .unwrap()
            .into_host(false);
        assert!(host.mount_columns());
        for (index, panel) in host.panel_mgr.panels.iter_mut().enumerate() {
            let frame = Rect::new(index as f32 * 320., 40., 300., 160.);
            panel.bounds = frame;
            panel
                .local
                .as_mut()
                .unwrap()
                .render(
                    &mut Scene::new(),
                    &mut host.text,
                    frame,
                    frame,
                    Theme::LIGHT.into(),
                )
                .unwrap();
        }
        host.layout.focused = 1;
        host.panel_mgr.panels[1]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |host| {
                assert!(host.focus(Some(ComponentId(1)), true));
            });
        assert!(Host::is_search_shortcut(&shortcut("f")));
        assert!(!Host::is_search_shortcut(&shortcut("g")));
        assert!(host.focus_registered_search().unwrap());
        assert_eq!(host.layout.focused, 0);
        host.panel_mgr.panels[1]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |host| assert!(host.focused().is_none()));
        // Match the production redraw before subsequent native text input.
        for panel in &mut host.panel_mgr.panels {
            let frame = panel.bounds;
            panel
                .local
                .as_mut()
                .unwrap()
                .render(
                    &mut Scene::new(),
                    &mut host.text,
                    frame,
                    frame,
                    Theme::LIGHT.into(),
                )
                .unwrap();
        }
        let clipboard = Clipboard::new(None);
        assert!(
            host.local_content_input(
                &Event::TextCommit {
                    text: "query".into(),
                    replacement: None
                },
                &clipboard
            )
            .unwrap()
        );
        let frame = host.panel_mgr.panels[0].bounds;
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .render(
                &mut Scene::new(),
                &mut host.text,
                frame,
                frame,
                Theme::LIGHT.into(),
            )
            .unwrap();
        assert!(host.local_text_state(true).is_some());
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |host| {
                assert_eq!(host.text_surface(ComponentId(1)).unwrap().text(), "query");
                assert!(crate::columns::text_state(host).is_some());
            });
        host.panel_mgr.panels[1]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |host| {
                assert_eq!(
                    host.text_surface(ComponentId(1)).unwrap().text(),
                    "retained"
                )
            });
        // Marked IME text is a real cross-container focus barrier.
        host.local_content_input(
            &Event::TextPreedit {
                text: "中".into(),
                selection: 0..1,
                clauses: vec![],
                replacement: None,
            },
            &clipboard,
        )
        .unwrap();
        assert!(!host.focus_registered_search().unwrap());
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |host| assert!(host.is_composing()));
    }
    #[test]
    fn registered_search_reveals_hidden_navigation_before_focus_and_text_input() {
        use tekes_ui_controls::composition::SearchFieldContent;
        let search = LocalContainer::new(
            "nav",
            Content::new(ComponentId(1), SearchFieldContent::new("Find pages", "")),
        )
        .unwrap()
        .search_entry(ComponentId(1));
        let editor = LocalContainer::new(
            "editor",
            Content::new(ComponentId(1), TextFieldContent::new("Draft", "retained")),
        )
        .unwrap();
        let mut host = AppWindow::from_containers(
            vec![search.into(), editor.into()],
            crate::PresentationOptions::new("editor").nav_bar("nav"),
        )
        .unwrap()
        .into_host(false);
        assert!(host.mount_columns());
        let paint = |host: &mut Host| {
            let layout = host
                .layout
                .presentation
                .as_ref()
                .unwrap()
                .layout(Rect::new(0., 40., 900., 600.));
            let frames = host.apply_presentation_layout(layout).unwrap();
            for (panel, frame) in host.panel_mgr.panels.iter_mut().zip(frames) {
                panel.bounds = frame;
                if !frame.is_empty() {
                    panel
                        .local
                        .as_mut()
                        .unwrap()
                        .render(
                            &mut Scene::new(),
                            &mut host.text,
                            frame,
                            panel.clip,
                            Theme::LIGHT.into(),
                        )
                        .unwrap();
                }
            }
        };
        paint(&mut host);
        host.toggle_visibility(0).unwrap();
        paint(&mut host);
        assert!(!host.layout.presentation.as_ref().unwrap().nav_bar_visible());
        assert!(host.panel_mgr.panels[0].bounds.is_empty());
        assert!(host.reveal_registered_search().unwrap());
        paint(&mut host);
        assert!(host.layout.presentation.as_ref().unwrap().nav_bar_visible());
        assert!(!host.panel_mgr.panels[0].bounds.is_empty());
        assert!(host.focus_registered_search().unwrap());
        paint(&mut host);
        assert_eq!(host.layout.focused, 0);
        assert!(host.local_text_state(true).is_some());
        assert!(
            host.local_content_input(
                &Event::TextCommit {
                    text: "found".into(),
                    replacement: None
                },
                &Clipboard::new(None)
            )
            .unwrap()
        );
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                assert_eq!(h.focused(), Some(ComponentId(1)));
                assert_eq!(h.text_surface(ComponentId(1)).unwrap().text(), "found");
            });
    }
    #[test]
    fn registered_search_rejects_duplicate_missing_and_disabled_targets() {
        use tekes_ui_controls::composition::SearchFieldContent;
        let search = |name| {
            LocalContainer::new(
                name,
                Content::new(ComponentId(1), SearchFieldContent::new("Search", "")),
            )
            .unwrap()
            .search_entry(ComponentId(1))
        };
        assert!(AppWindow::from_columns(vec![search("a").into(), search("b").into()]).is_err());
        let mut host = AppWindow::from_columns(vec![search("a").into()])
            .unwrap()
            .into_host(false);
        host.mount_columns();
        let frame = Rect::new(0., 40., 300., 100.);
        host.panel_mgr.panels[0].bounds = frame;
        let local = host.panel_mgr.panels[0].local.as_mut().unwrap();
        local
            .render(
                &mut Scene::new(),
                &mut host.text,
                frame,
                frame,
                Theme::LIGHT.into(),
            )
            .unwrap();
        local.options.search_entry = Some(ComponentId(99));
        assert!(!host.focus_registered_search().unwrap());
        let local = host.panel_mgr.panels[0].local.as_mut().unwrap();
        local.options.search_entry = Some(ComponentId(1));
        local.with_host(&mut |host| {
            host.get_mut(ComponentId(1))
                .unwrap()
                .component_mut::<SearchFieldContent>()
                .unwrap()
                .set_availability(false, true);
        });
        assert!(!host.focus_registered_search().unwrap());
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |host| assert!(host.focused().is_none()));
    }
    fn value(host: &mut Host) -> String {
        let mut value = String::new();
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                value = h
                    .get(ComponentId(1))
                    .unwrap()
                    .component::<TextFieldContent>()
                    .unwrap()
                    .text()
                    .to_owned();
            });
        value
    }
    #[test]
    fn local_clipboard_edit_menu_selection_and_plain_paste_preserve_clipboard_and_undo() {
        use tekes_ui_platform_macos::TextEditCommand;
        for (selector, selection, expected) in [
            ("delete:", 1..3, "a"),
            ("delete:", 1..1, "abc"),
            ("pasteAsPlainText:", 1..3, "a📝"),
        ] {
            let mut host = host(selection);
            let clipboard = Clipboard::new(Some("📝"));
            let command = TextEditCommand::from_objc_selector(selector).unwrap();
            assert!(
                host.local_content_input(&Event::TextCommand(command), &clipboard)
                    .unwrap()
            );
            assert_eq!(value(&mut host), expected);
            assert_eq!(clipboard.clipboard_text().as_deref(), Some("📝"));
            assert!(clipboard.writes.borrow().is_empty());
            if expected != "abc" {
                host.local_content_input(&Event::TextCommand(TextEditCommand::Undo), &clipboard)
                    .unwrap();
                assert_eq!(value(&mut host), "abc");
            }
        }
    }
    #[test]
    fn local_clipboard_empty_cut_preserves_text_and_clipboard() {
        let mut host = host(3..3);
        let clipboard = Clipboard::new(Some("keep"));
        assert!(
            host.local_content_input(
                &Event::TextCommand(tekes_ui_platform_macos::TextEditCommand::Cut),
                &clipboard,
            )
            .unwrap()
        );
        assert_eq!(value(&mut host), "abc");
        assert_eq!(clipboard.clipboard_text().as_deref(), Some("keep"));
        assert!(clipboard.writes.borrow().is_empty());
    }
    #[test]
    fn local_clipboard_no_text_paste_preserves_selection_and_clipboard() {
        let mut host = host(1..3);
        let clipboard = Clipboard::new(None);
        assert!(
            host.local_content_input(
                &Event::TextCommand(tekes_ui_platform_macos::TextEditCommand::Paste),
                &clipboard,
            )
            .unwrap()
        );
        assert_eq!(value(&mut host), "abc");
        assert_eq!(clipboard.clipboard_text(), None);
        assert!(clipboard.writes.borrow().is_empty());
    }
    fn shortcut(letter: &str) -> Event {
        Event::Key(tekes_ui_platform_macos::KeyEvent {
            kind: KeyEventKind::Down,
            key_code: if letter == "x" { 7 } else { 9 },
            characters: letter.into(),
            characters_ignoring_modifiers: letter.into(),
            modifiers: tekes_ui_platform_macos::Modifiers {
                command: true,
                ..Default::default()
            },
            is_repeat: false,
        })
    }
    #[test]
    fn local_clipboard_raw_empty_cut_and_no_text_paste_are_noops() {
        for (letter, selection) in [("x", 3..3), ("v", 1..3)] {
            let mut host = host(selection.clone());
            let clipboard = Clipboard::new(if letter == "x" { Some("keep") } else { None });
            let before = clipboard.clipboard_text();
            assert!(
                host.local_content_input(&shortcut(letter), &clipboard)
                    .unwrap()
            );
            assert_eq!(value(&mut host), "abc");
            host.panel_mgr.panels[0]
                .local
                .as_mut()
                .unwrap()
                .with_host(&mut |h| {
                    assert_eq!(h.focused_text().unwrap().input().selection(), selection);
                });
            assert_eq!(clipboard.clipboard_text(), before);
            assert!(clipboard.writes.borrow().is_empty());
        }
    }
    #[test]
    fn local_clipboard_unclaimed_command_shortcuts_keep_window_fallback() {
        for (letter, control, alt) in [("q", false, false), ("x", true, false), ("v", false, true)]
        {
            let mut host = host(1..3);
            let clipboard = Clipboard::new(Some("keep"));
            let Event::Key(mut key) = shortcut(letter) else {
                unreachable!()
            };
            key.modifiers.control = control;
            key.modifiers.alt = alt;
            assert!(
                !host
                    .local_content_input(&Event::Key(key), &clipboard)
                    .unwrap()
            );
            assert_eq!(value(&mut host), "abc");
            assert_eq!(clipboard.clipboard_text().as_deref(), Some("keep"));
            assert!(clipboard.writes.borrow().is_empty());
        }
    }
    #[test]
    fn local_rich_link_command_enter_native_span_activates_once() {
        use std::rc::Rc;
        use tekes_ui_controls::composition::{AccessibilityAction, RichContent, RichDocument};
        use tekes_ui_platform_macos::{TextKeyContext, TextKeyDisposition, TextKeyEvent};
        for code in [36, 76] {
            for (control, alt, expected) in [(false, false, 1), (true, false, 0), (false, true, 0)]
            {
                let actions = Rc::new(RefCell::new(Vec::new()));
                let received = actions.clone();
                let local = LocalContainer::new(
                    "reader",
                    Content::new(
                        ComponentId(1),
                        RichContent::new(
                            "manual",
                            1,
                            RichDocument::from_markdown("[Number](number-field.md)"),
                        )
                        .unwrap(),
                    ),
                )
                .unwrap()
                .on_action(move |host, _| {
                    received.borrow_mut().extend(
                        host.get_mut(ComponentId(1))
                            .unwrap()
                            .component_mut::<RichContent>()
                            .unwrap()
                            .drain_link_actions(),
                    );
                });
                let mut host = AppWindow::from_columns(vec![local.into()])
                    .unwrap()
                    .into_host(false);
                assert!(host.mount_columns());
                let local = host.panel_mgr.panels[0].local.as_mut().unwrap();
                let frame = Rect::new(0., 40., 300., 160.);
                local
                    .render(
                        &mut Scene::new(),
                        &mut host.text,
                        frame,
                        frame,
                        Theme::LIGHT.into(),
                    )
                    .unwrap();
                local.with_host(&mut |h| {
                    assert!(h.focus(Some(ComponentId(1)), true));
                    h.accessibility_action(
                        ComponentId(1),
                        None,
                        AccessibilityAction::SetSelection(2..2),
                    );
                });
                let Event::Key(mut key) = shortcut("\r") else {
                    unreachable!()
                };
                key.key_code = code;
                key.modifiers.control = control;
                key.modifiers.alt = alt;
                let context = TextKeyContext {
                    id: 292,
                    key: key.clone(),
                    composing_at_start: false,
                };
                let clipboard = Clipboard::new(Some("keep"));
                for event in [
                    Event::TextKey(TextKeyEvent::Started(context.clone())),
                    Event::Key(key),
                    Event::TextKey(TextKeyEvent::Finished {
                        context,
                        input_context_handled: None,
                        disposition: TextKeyDisposition::NotOffered,
                        text_callbacks: 0,
                        command_callbacks: 0,
                    }),
                ] {
                    host.local_content_input(&event, &clipboard).unwrap();
                }
                let actions = actions.borrow();
                assert_eq!(
                    actions.len(),
                    expected,
                    "code={code} ctrl={control} alt={alt}"
                );
                if expected == 1 {
                    assert_eq!(actions[0].target, "number-field.md");
                }
                assert!(clipboard.writes.borrow().is_empty());
                assert_eq!(clipboard.clipboard_text().as_deref(), Some("keep"));
            }
        }
    }
    #[test]
    fn local_clipboard_native_span_raw_and_selector_edit_once() {
        use tekes_ui_platform_macos::{TextKeyContext, TextKeyDisposition, TextKeyEvent};
        for (letter, command, expected) in [
            ("x", tekes_ui_platform_macos::TextEditCommand::Cut, "a"),
            ("v", tekes_ui_platform_macos::TextEditCommand::Paste, "aNEW"),
        ] {
            let mut host = host(1..3);
            let clipboard = Clipboard::new(Some("NEW"));
            let Event::Key(key) = shortcut(letter) else {
                unreachable!()
            };
            let context = TextKeyContext {
                id: 270,
                key: key.clone(),
                composing_at_start: false,
            };
            for event in [
                Event::TextKey(TextKeyEvent::Started(context.clone())),
                Event::Key(key),
                Event::TextCommand(command),
                Event::TextKey(TextKeyEvent::Finished {
                    context,
                    input_context_handled: None,
                    disposition: TextKeyDisposition::NotOffered,
                    text_callbacks: 0,
                    command_callbacks: 1,
                }),
            ] {
                assert!(host.local_content_input(&event, &clipboard).unwrap());
            }
            assert_eq!(value(&mut host), expected);
            assert_eq!(
                clipboard.writes.borrow().as_slice(),
                if letter == "x" { vec!["bc"] } else { vec![] }
            );
            // One undo restores the complete edit; a second native callback did not edit.
            host.local_content_input(
                &Event::TextCommand(tekes_ui_platform_macos::TextEditCommand::Undo),
                &clipboard,
            )
            .unwrap();
            assert_eq!(value(&mut host), "abc");
        }
    }
    #[test]
    fn local_clipboard_readonly_disabled_and_marked_reject_edits() {
        for mode in ["readonly", "disabled", "marked"] {
            for event in [
                Event::TextCommand(tekes_ui_platform_macos::TextEditCommand::DeleteSelection),
                shortcut("x"),
                shortcut("v"),
                Event::TextCommand(tekes_ui_platform_macos::TextEditCommand::Cut),
                Event::TextCommand(tekes_ui_platform_macos::TextEditCommand::Paste),
            ] {
                let mut host = host(1..3);
                let clipboard = Clipboard::new(Some("keep"));
                host.panel_mgr.panels[0]
                    .local
                    .as_mut()
                    .unwrap()
                    .with_host(&mut |h| {
                        let field = h
                            .get_mut(ComponentId(1))
                            .unwrap()
                            .component_mut::<TextFieldContent>()
                            .unwrap();
                        match mode {
                            "readonly" => field.set_read_only(true),
                            "disabled" => field.set_disabled(true),
                            _ => assert!(field.set_marked_range(Some(1..3))),
                        }
                    });
                assert!(host.local_content_input(&event, &clipboard).unwrap());
                assert_eq!(value(&mut host), "abc", "{mode}");
                assert_eq!(
                    clipboard.clipboard_text().as_deref(),
                    Some("keep"),
                    "{mode}"
                );
                assert!(clipboard.writes.borrow().is_empty(), "{mode}");
            }
        }
    }
    #[test]
    fn local_clipboard_cut_uses_exact_utf16_selection_and_copy_keeps_readonly_text() {
        for command in [
            tekes_ui_platform_macos::TextEditCommand::Cut,
            tekes_ui_platform_macos::TextEditCommand::Copy,
        ] {
            let mut host = host(1..3);
            let clipboard = Clipboard::new(Some("keep"));
            host.panel_mgr.panels[0]
                .local
                .as_mut()
                .unwrap()
                .with_host(&mut |h| {
                    let field = h
                        .get_mut(ComponentId(1))
                        .unwrap()
                        .component_mut::<TextFieldContent>()
                        .unwrap();
                    field.replace_value(
                        "A😀B",
                        tekes_ui_controls::ExternalSelection::Reset,
                        tekes_ui_controls::ExternalUndo::Reset,
                    );
                    field.select_range(1..3);
                    field.set_read_only(command == tekes_ui_platform_macos::TextEditCommand::Copy);
                });
            host.local_content_input(&Event::TextCommand(command), &clipboard)
                .unwrap();
            assert_eq!(
                value(&mut host),
                if command == tekes_ui_platform_macos::TextEditCommand::Cut {
                    "AB"
                } else {
                    "A😀B"
                }
            );
            assert_eq!(clipboard.writes.borrow().as_slice(), ["😀"]);
        }
    }
    #[test]
    fn local_clipboard_keeps_text_service_layout_for_noop_and_edit() {
        let mut host = host(3..3);
        let clipboard = Clipboard::new(Some("keep"));
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                h.get_mut(ComponentId(1))
                    .unwrap()
                    .component_mut::<TextFieldContent>()
                    .unwrap()
                    .invalidate_text_layout();
            });
        host.local_content_input(
            &Event::TextCommand(tekes_ui_platform_macos::TextEditCommand::Cut),
            &clipboard,
        )
        .unwrap();
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                assert!(h.focused_text().unwrap().paragraph().is_some());
                // The same service scope prepares before a platform snapshot/claim,
                // and refreshes again after the dispatch mutates the original field.
                h.get_mut(ComponentId(1))
                    .unwrap()
                    .component_mut::<TextFieldContent>()
                    .unwrap()
                    .invalidate_text_layout();
                h.with_text_input(&mut host.text, |h| {
                    assert!(h.focused_text().unwrap().paragraph().is_some());
                    h.event(&ContentEvent::Commit {
                        text: "!".into(),
                        replacement: None,
                    });
                })
                .unwrap();
                assert!(h.focused_text().unwrap().paragraph().is_some());
                assert_eq!(h.focused_text().unwrap().text(), "abc!");
                assert_eq!(h.focused_text().unwrap().paragraph().unwrap().utf16_len, 4);
            });
    }
}

#[cfg(test)]
mod local_scroll_tests {
    use super::*;
    use crate::{AppWindow, LocalContainer};
    use std::{cell::RefCell, rc::Rc};
    use tekes_ui_controls::{
        ButtonTextRenderer, ScrollArea,
        composition::{Component, Content, ContentResponse, ScrollContent},
        layout::MeasuredChild,
    };
    use tekes_ui_module_runtime::ContentClipboard;
    use tekes_ui_platform_macos::{ScrollEvent, ScrollPhase, Vec2};
    use tekes_ui_scene::Size;
    use tekes_ui_tokens::Theme;

    struct NoClipboard;
    impl ContentClipboard for NoClipboard {
        fn clipboard_text(&self) -> Option<String> {
            None
        }
        fn set_clipboard_text(&self, _: &str) {
            panic!("scroll must not write clipboard")
        }
    }
    #[derive(Debug)]
    struct Document(Rc<RefCell<Vec<ContentEvent>>>);
    impl Component for Document {
        fn measure(&mut self, _: &mut dyn ButtonTextRenderer, _: Size) -> MeasuredChild {
            MeasuredChild::new(Size::new(300., 1200.))
        }
        fn interactive(&self) -> bool {
            true
        }
        fn event(&mut self, event: &ContentEvent) -> ContentResponse {
            if matches!(event, ContentEvent::Scroll { .. }) {
                self.0.borrow_mut().push(event.clone());
            }
            ContentResponse::default() // bubble to the original ScrollContent
        }
    }
    fn host() -> (Host, Rc<RefCell<Vec<ContentEvent>>>) {
        let events = Rc::new(RefCell::new(Vec::new()));
        let local = LocalContainer::new(
            "reader",
            Content::new(
                ComponentId(1),
                ScrollContent::new(
                    ScrollArea::default(),
                    Content::new(ComponentId(2), Document(events.clone())),
                ),
            ),
        )
        .unwrap();
        let mut host = AppWindow::from_columns(vec![local.into()])
            .unwrap()
            .into_host(false);
        assert!(host.mount_columns());
        let frame = Rect::new(0., 40., 300., 160.);
        let panel = &mut host.panel_mgr.panels[0];
        panel.bounds = frame;
        panel.geometry.content = frame;
        panel.content_padding = 0.;
        panel
            .local
            .as_mut()
            .unwrap()
            .render(
                &mut Scene::new(),
                &mut host.text,
                frame,
                frame,
                Theme::LIGHT.into(),
            )
            .unwrap();
        (host, events)
    }
    fn scroll(host: &mut Host, mut visit: impl FnMut(&mut ScrollContent)) {
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                visit(
                    h.get_mut(ComponentId(1))
                        .unwrap()
                        .component_mut::<ScrollContent>()
                        .unwrap(),
                );
            });
    }
    fn native(phase: ScrollPhase, momentum_phase: ScrollPhase, y: f64) -> ScrollEvent {
        ScrollEvent {
            timestamp: 123.5,
            delta: Vec2 { x: 0., y },
            precise: true,
            phase,
            momentum_phase,
            inverted: true,
            position: tekes_ui_platform_macos::Point { x: 100., y: 100. },
            modifiers: tekes_ui_platform_macos::Modifiers::NONE,
        }
    }
    fn send(host: &mut Host, event: ScrollEvent) {
        assert!(
            host.local_content_input(&Event::Scroll(event), &NoClipboard)
                .unwrap()
        );
    }
    #[test]
    fn local_body_area_native_gesture_keeps_owner_inside_same_container() {
        use tekes_ui_controls::composition::{TextFieldContent, TextViewport};
        let field = TextFieldContent::from_surface(
            "Area",
            tekes_ui_controls::TextSurface::new(&"editable line\n".repeat(80), true, false),
        )
        .with_show_metadata(false)
        .with_viewport(TextViewport::Fixed(90.));
        let local = LocalContainer::new("area", Content::new(ComponentId(1), field)).unwrap();
        let mut host = AppWindow::from_columns(vec![local.into()])
            .unwrap()
            .into_host(false);
        assert!(host.mount_columns());
        let frame = Rect::new(0., 40., 300., 160.);
        let panel = &mut host.panel_mgr.panels[0];
        panel.bounds = frame;
        panel.geometry.content = frame;
        panel.content_padding = 0.;
        panel
            .local
            .as_mut()
            .unwrap()
            .render(
                &mut Scene::new(),
                &mut host.text,
                frame,
                frame,
                Theme::LIGHT.into(),
            )
            .unwrap();
        panel.local.as_mut().unwrap().with_host(&mut |h| {
            h.focus(Some(ComponentId(1)), true);
        });
        let offset = |host: &mut Host| {
            let mut y = 0.;
            host.panel_mgr.panels[0]
                .local
                .as_mut()
                .unwrap()
                .with_host(&mut |h| {
                    y = h.text_surface(ComponentId(1)).unwrap().scroll().offset.y;
                });
            y
        };
        send(&mut host, native(ScrollPhase::Began, ScrollPhase::None, 0.));
        assert_eq!(offset(&mut host), 0.);
        let mut event = native(ScrollPhase::Changed, ScrollPhase::None, -20.);
        event.position.y = 145.; // Outside the 90pt editor, inside the same 160pt container.
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                assert!(
                    !h.text_surface(ComponentId(1))
                        .unwrap()
                        .outer()
                        .contains(Point::new(100., 145.))
                );
            });
        assert!(
            host.panel_mgr.panels[0]
                .content_frame()
                .contains(Point::new(100., 145.))
        );
        send(&mut host, event);
        let changed = offset(&mut host);
        assert!(changed > 0.);
        event.phase = ScrollPhase::Ended;
        event.delta.y = 0.;
        send(&mut host, event);
        event.phase = ScrollPhase::None;
        event.momentum_phase = ScrollPhase::Changed;
        event.delta.y = -20.;
        send(&mut host, event);
        assert!(offset(&mut host) > changed);
        event.momentum_phase = ScrollPhase::Ended;
        event.delta.y = 0.;
        send(&mut host, event);
        let ended = offset(&mut host);
        event.momentum_phase = ScrollPhase::Changed;
        event.delta.y = -20.;
        send(&mut host, event);
        assert_eq!(
            offset(&mut host),
            ended,
            "local native tail cannot revive the retired owner"
        );
    }

    #[test]
    fn body_scroll_preserves_native_phases_momentum_time_and_zero_end_packets() {
        let (mut host, events) = host();
        for (phase, momentum, begin, end, delta) in [
            (ScrollPhase::MayBegin, ScrollPhase::None, true, false, 0.),
            (ScrollPhase::Began, ScrollPhase::None, true, false, -3.),
            (ScrollPhase::Changed, ScrollPhase::None, false, false, -4.),
            (ScrollPhase::Ended, ScrollPhase::None, false, true, 0.),
            (ScrollPhase::None, ScrollPhase::Began, false, false, -5.),
            (ScrollPhase::None, ScrollPhase::Changed, false, false, -6.),
            (ScrollPhase::None, ScrollPhase::Ended, false, true, 0.),
            (ScrollPhase::Cancelled, ScrollPhase::None, false, true, 0.),
        ] {
            send(&mut host, native(phase, momentum, delta));
            let seen = events.borrow();
            let ContentEvent::Scroll {
                position,
                delta: mapped,
                precise,
                begin: b,
                end: e,
                momentum: m,
                time,
            } = seen
                .last()
                .expect("body receives even zero-delta terminal packets")
            else {
                panic!("scroll")
            };
            assert_eq!(*position, Point::new(100., 100.));
            assert_eq!(*mapped, Point::new(0., -delta as f32));
            assert!(*precise);
            assert_eq!(
                (*b, *e, *m, *time),
                (begin, end, momentum != ScrollPhase::None, 123.5)
            );
        }
        assert_eq!(events.borrow().len(), 8);
    }
    #[test]
    fn body_scroll_original_owner_ends_gestures_and_applies_line_units_once() {
        for terminal in [ScrollPhase::Ended, ScrollPhase::Cancelled] {
            let (mut host, _) = host();
            send(
                &mut host,
                native(ScrollPhase::Began, ScrollPhase::None, -20.),
            );
            scroll(&mut host, |s| {
                assert!(
                    s.scroll().needs_animation(),
                    "Began establishes the gesture"
                )
            });
            send(&mut host, native(terminal, ScrollPhase::None, 0.));
            scroll(&mut host, |s| {
                assert!(
                    !s.scroll().needs_animation(),
                    "zero-delta terminal ends the gesture"
                )
            });
            let mut wheel = native(ScrollPhase::None, ScrollPhase::None, -2.);
            wheel.precise = false;
            send(&mut host, wheel);
            let line = tekes_ui_tokens::proposal::metric("size", "size-row-height").unwrap();
            scroll(&mut host, |s| assert_eq!(s.offset().y, 20. + 2. * line));
        }
    }
    #[test]
    fn body_scroll_reveal_and_reading_fences_reject_old_momentum_but_allow_new_fingers() {
        for reading in [false, true] {
            let (mut host, _) = host();
            if !reading {
                host.panel_mgr.panels[0]
                    .local
                    .as_mut()
                    .unwrap()
                    .with_host(&mut |h| {
                        let plan = h
                            .plan_host_reveal(
                                ComponentId(2),
                                tekes_ui_controls::ScrollRevealOptions {
                                    placement: tekes_ui_controls::ScrollRevealPlacement::Centered,
                                    animated: true,
                                    ..Default::default()
                                },
                                &[],
                                tekes_ui_controls::composition::HostRevealBudget::default(),
                            )
                            .unwrap();
                        assert!(h.commit_host_reveal(plan).unwrap().animated);
                    });
            }
            if reading {
                host.panel_mgr.panels[0]
                    .local
                    .as_mut()
                    .unwrap()
                    .with_host(&mut |h| {
                        h.set_scroll_reading_document(
                            ComponentId(1),
                            "reader",
                            1,
                            vec![ComponentId(2)],
                            |_| (),
                        )
                        .unwrap();
                    });
                scroll(&mut host, |s| {
                    assert!(s.follow_latest());
                });
            }
            let mut before = Point::default();
            scroll(&mut host, |s| before = s.offset());
            send(
                &mut host,
                native(ScrollPhase::None, ScrollPhase::Changed, 15.),
            );
            scroll(&mut host, |s| {
                assert_eq!(
                    s.offset(),
                    before,
                    "old OS momentum cannot take over navigation"
                );
                if reading {
                    assert!(s.is_following_latest());
                } else {
                    assert!(s.scroll().needs_animation());
                }
            });
            // Zero-delta Began itself releases the fence before a new delta.
            send(&mut host, native(ScrollPhase::Began, ScrollPhase::None, 0.));
            send(
                &mut host,
                native(
                    ScrollPhase::Changed,
                    ScrollPhase::None,
                    if reading { 10. } else { -10. },
                ),
            );
            scroll(&mut host, |s| {
                assert_eq!(s.offset().y, before.y + if reading { -10. } else { 10. });
                if reading {
                    assert!(!s.is_following_latest());
                }
            });
        }
    }
    #[test]
    fn body_scroll_boundary_rebound_respects_original_reduced_motion() {
        for reduced in [false, true] {
            let (mut host, _) = host();
            scroll(&mut host, |s| {
                s.set_reduced_motion(reduced);
            });
            send(
                &mut host,
                native(ScrollPhase::Began, ScrollPhase::None, 60.),
            );
            send(&mut host, native(ScrollPhase::Ended, ScrollPhase::None, 0.));
            scroll(&mut host, |s| {
                assert_eq!(s.offset().y, 0.);
                if reduced {
                    assert_eq!(s.scroll().overscroll.y, 0.);
                } else {
                    assert!(s.scroll().overscroll.y < 0.);
                    assert!(s.scroll().needs_animation());
                    for _ in 0..120 {
                        s.tick(1. / 60.);
                    }
                    assert!(s.scroll().overscroll.y.abs() < 0.01);
                }
            });
        }
    }
}

#[cfg(test)]
mod redraw_efficiency_tests {
    use crate::{AppWindow, LocalContainer};
    use tekes_ui_controls::composition::{
        Button, ComponentId, Content, ContentEvent, PointerEvent, PointerPhase, StackContent,
        TextFieldContent,
    };
    use tekes_ui_module_runtime::ContentClipboard;
    use tekes_ui_platform_macos::{
        Event, KeyEvent, KeyEventKind, Modifiers, TextKeyContext, TextKeyDisposition, TextKeyEvent,
    };
    use tekes_ui_scene::{Point, Rect, Scene};
    use tekes_ui_tokens::Theme;

    struct NoClipboard;
    impl ContentClipboard for NoClipboard {
        fn clipboard_text(&self) -> Option<String> {
            None
        }
        fn set_clipboard_text(&self, _: &str) {}
    }

    fn key_event(key_code: u16, chars: &str) -> KeyEvent {
        KeyEvent {
            key_code,
            kind: KeyEventKind::Down,
            modifiers: Modifiers::default(),
            characters: chars.to_owned(),
            characters_ignoring_modifiers: chars.to_owned(),
            is_repeat: false,
        }
    }

    #[test]
    fn caret_blink_produces_two_real_scene_phases_and_skips_readonly_unfocused_and_selected() {
        let editable = TextFieldContent::new("Edit", "abc");
        let content = Content::new(ComponentId(1), editable);
        let local = LocalContainer::new("edit", content).unwrap();
        let mut host = AppWindow::from_columns(vec![local.into()])
            .unwrap()
            .into_host(false);
        assert!(host.mount_columns());
        let frame = Rect::new(0., 40., 320., 120.);
        {
            let panel = &mut host.panel_mgr.panels[0];
            panel.bounds = frame;
            panel.geometry.content = frame;
            panel.content_padding = 0.;
            panel.local.as_mut().unwrap().with_host(&mut |h| {
                h.focus(Some(ComponentId(1)), false);
            });
            panel
                .local
                .as_mut()
                .unwrap()
                .render(
                    &mut Scene::new(),
                    &mut host.text,
                    frame,
                    frame,
                    Theme::LIGHT.into(),
                )
                .unwrap();
        }
        assert!(!host.handle_local_caret_blink(false));
        assert!(host.text.0.caret_visible);

        // Collapsed selection + editable + active -> alternates visible/hidden phases.
        assert!(host.handle_local_caret_blink(true));
        assert!(!host.text.0.caret_visible);
        let mut scene_hidden = Scene::new();
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .render(
                &mut scene_hidden,
                &mut host.text,
                frame,
                frame,
                Theme::LIGHT.into(),
            )
            .unwrap();

        assert!(host.handle_local_caret_blink(true));
        assert!(host.text.0.caret_visible);
        let mut scene_visible = Scene::new();
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .render(
                &mut scene_visible,
                &mut host.text,
                frame,
                frame,
                Theme::LIGHT.into(),
            )
            .unwrap();

        assert_ne!(
            scene_visible.primitives().len(),
            scene_hidden.primitives().len(),
            "two caret blink phases must emit distinct scene primitives"
        );

        // Non-empty selection must not emit periodic blink redraws.
        let selected = Content::new(ComponentId(1), TextFieldContent::new("Edit", "abc"));
        let sel_local = LocalContainer::new("sel", selected).unwrap();
        let mut sel_host = AppWindow::from_columns(vec![sel_local.into()])
            .unwrap()
            .into_host(false);
        assert!(sel_host.mount_columns());
        sel_host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                h.focus(Some(ComponentId(1)), false);
                h.get_mut(ComponentId(1))
                    .and_then(|n| n.component_mut::<TextFieldContent>())
                    .unwrap()
                    .set_selection(0, 2);
            });
        sel_host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .render(
                &mut Scene::new(),
                &mut sel_host.text,
                frame,
                frame,
                Theme::LIGHT.into(),
            )
            .unwrap();
        assert!(!sel_host.handle_local_caret_blink(true));

        // Read-only focused field must not blink/redraw.
        let ro_field = TextFieldContent::new("RO", "abc").with_read_only(true);
        let ro_local = LocalContainer::new("ro", Content::new(ComponentId(1), ro_field)).unwrap();
        let mut ro_host = AppWindow::from_columns(vec![ro_local.into()])
            .unwrap()
            .into_host(false);
        assert!(ro_host.mount_columns());
        ro_host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                h.focus(Some(ComponentId(1)), false);
            });
        ro_host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .render(
                &mut Scene::new(),
                &mut ro_host.text,
                frame,
                frame,
                Theme::LIGHT.into(),
            )
            .unwrap();
        assert!(!ro_host.handle_local_caret_blink(true));
    }

    #[test]
    fn blank_mouse_move_and_unhandled_key_skip_redraw_while_hover_and_typing_redraw() {
        let content = Content::new(
            ComponentId(10),
            StackContent::vertical(
                16.,
                vec![
                    Content::new(ComponentId(11), Button::new("HoverTarget")),
                    Content::new(ComponentId(12), TextFieldContent::new("Input", "abc")),
                ],
            ),
        );
        let local = LocalContainer::new("main", content).unwrap();
        let mut host = AppWindow::from_columns(vec![local.into()])
            .unwrap()
            .into_host(false);
        assert!(host.mount_columns());
        let frame = Rect::new(0., 40., 360., 280.);
        let mut button_center = None;
        {
            let panel = &mut host.panel_mgr.panels[0];
            panel.bounds = frame;
            panel.geometry.content = frame;
            panel.content_padding = 0.;
            panel
                .local
                .as_mut()
                .unwrap()
                .render(
                    &mut Scene::new(),
                    &mut host.text,
                    frame,
                    frame,
                    Theme::LIGHT.into(),
                )
                .unwrap();
            panel.local.as_mut().unwrap().with_host(&mut |h| {
                button_center = h
                    .semantics()
                    .into_iter()
                    .find(|n| n.id == ComponentId(11))
                    .map(|n| {
                        let b = n.frame;
                        Point::new(
                            b.min_x() + b.size.width / 2.,
                            b.min_y() + b.size.height / 2.,
                        )
                    });
            });
        }
        let button_center = button_center.expect("button bounds");
        let blank_point = Point::new(frame.max_x() - 10., frame.max_y() - 10.);
        // Blank move causes no state/render change and preserves AX publication currency.
        let publication_before_blank = host.content_accessibility_publication(true).unwrap();
        assert!(publication_before_blank.is_current());
        let panel = host.panel_mgr.panels[0].local.as_mut().unwrap();
        let blank_move = ContentEvent::Pointer(PointerEvent {
            position: blank_point,
            phase: PointerPhase::Move,
            button: None,
            click_count: 0,
            modifiers: Default::default(),
        });
        assert!(
            !panel
                .hover_event_needs_redraw(&blank_move, &mut host.text)
                .unwrap()
        );
        assert!(publication_before_blank.is_current());

        // Real hover enter redraws; moving within blank after hover exit redraws once on exit.
        let enter_btn = ContentEvent::Pointer(PointerEvent {
            position: button_center,
            phase: PointerPhase::Move,
            button: None,
            click_count: 0,
            modifiers: Default::default(),
        });
        assert!(
            panel
                .hover_event_needs_redraw(&enter_btn, &mut host.text)
                .unwrap()
        );
        panel
            .render(
                &mut Scene::new(),
                &mut host.text,
                frame,
                frame,
                Theme::LIGHT.into(),
            )
            .unwrap();
        assert!(
            panel
                .hover_event_needs_redraw(&blank_move, &mut host.text)
                .unwrap()
        );
        panel
            .render(
                &mut Scene::new(),
                &mut host.text,
                frame,
                frame,
                Theme::LIGHT.into(),
            )
            .unwrap();
        assert!(
            !panel
                .hover_event_needs_redraw(&blank_move, &mut host.text)
                .unwrap()
        );

        // Unhandled key on button focus must not request redraw and preserves AX currency.
        panel.with_host(&mut |h| {
            h.focus(Some(ComponentId(11)), false);
        });
        panel
            .render(
                &mut Scene::new(),
                &mut host.text,
                frame,
                frame,
                Theme::LIGHT.into(),
            )
            .unwrap();
        let publication_before_key = host.content_accessibility_publication(true).unwrap();
        assert!(publication_before_key.is_current());
        assert!(
            !host.panel_mgr.panels[0]
                .local
                .as_mut()
                .unwrap()
                .window_event(
                    &Event::Key(key_event(105, "")),
                    &NoClipboard,
                    &mut host.text
                )
                .unwrap()
        );
        assert!(publication_before_key.is_current());
        let ctx = TextKeyContext {
            id: 1,
            key: key_event(105, ""),
            composing_at_start: false,
        };
        assert!(
            !host.panel_mgr.panels[0]
                .local
                .as_mut()
                .unwrap()
                .window_event(
                    &Event::TextKey(TextKeyEvent::Started(ctx.clone())),
                    &NoClipboard,
                    &mut host.text,
                )
                .unwrap()
        );
        assert!(
            !host.panel_mgr.panels[0]
                .local
                .as_mut()
                .unwrap()
                .window_event(
                    &Event::TextKey(TextKeyEvent::Finished {
                        context: ctx,
                        input_context_handled: Some(false),
                        disposition: TextKeyDisposition::Unhandled,
                        text_callbacks: 0,
                        command_callbacks: 0,
                    }),
                    &NoClipboard,
                    &mut host.text,
                )
                .unwrap()
        );
        assert!(publication_before_key.is_current());
        let panel = host.panel_mgr.panels[0].local.as_mut().unwrap();

        // Valid text commit on focused TextField requests redraw.
        panel.with_host(&mut |h| {
            h.focus(Some(ComponentId(12)), false);
        });
        assert!(
            panel
                .window_event(
                    &Event::TextCommit {
                        text: "d".into(),
                        replacement: None,
                    },
                    &NoClipboard,
                    &mut host.text,
                )
                .unwrap()
        );
    }

    #[test]
    fn on_action_callback_and_rich_link_drain_drive_redraw_and_ax_currency() {
        use std::cell::Cell;
        use std::rc::Rc;
        use tekes_ui_controls::composition::{
            AccessibilityAction, RichContent, RichDocument, TextContent,
        };
        let handled_links = Rc::new(Cell::new(0usize));
        let handled_links_cb = handled_links.clone();
        let reader_id = ComponentId(701);
        let notice_id = ComponentId(702);
        let btn_id = ComponentId(703);
        let body_id = ComponentId(704);
        let content = Content::new(
            ComponentId(700),
            StackContent::vertical(
                8.,
                vec![
                    Content::new(notice_id, TextContent::new("initial")),
                    Content::new(
                        reader_id,
                        RichContent::new(
                            "manual",
                            1,
                            RichDocument::from_markdown("[Number](number-field.md)"),
                        )
                        .unwrap(),
                    ),
                    Content::new(btn_id, Button::new("Trigger")),
                    Content::new(body_id, TextContent::new("body-initial")),
                ],
            ),
        );
        let local = LocalContainer::new("doc-panel", content)
            .unwrap()
            .on_action(move |host, records| {
                // Case (a)/(b): read-only check before get_mut for RichContent links.
                if host
                    .get(reader_id)
                    .and_then(|c| c.component::<RichContent>())
                    .is_some_and(RichContent::has_link_actions)
                {
                    let links = host
                        .get_mut(reader_id)
                        .unwrap()
                        .component_mut::<RichContent>()
                        .unwrap()
                        .drain_link_actions();
                    handled_links_cb.set(handled_links_cb.get() + links.len());
                    host.get_mut(notice_id)
                        .unwrap()
                        .component_mut::<TextContent>()
                        .unwrap()
                        .set_text("link-handled");
                }
                // Case (c): ordinary action callback mutates body.
                if records.iter().any(|r| r.action.target == btn_id) {
                    host.get_mut(body_id)
                        .unwrap()
                        .component_mut::<TextContent>()
                        .unwrap()
                        .set_text("body-mutated-by-callback");
                }
            });
        let mut host = AppWindow::from_columns(vec![local.into()])
            .unwrap()
            .into_host(false);
        assert!(host.mount_columns());
        let frame = Rect::new(0., 40., 360., 320.);
        {
            let panel = &mut host.panel_mgr.panels[0];
            panel.bounds = frame;
            panel.geometry.content = frame;
            panel.content_padding = 0.;
            panel
                .local
                .as_mut()
                .unwrap()
                .render(
                    &mut Scene::new(),
                    &mut host.text,
                    frame,
                    frame,
                    Theme::LIGHT.into(),
                )
                .unwrap();
        }

        // Case (a): both action and rich link queues empty -> no redraw and AX stays current.
        let pub_a = host.content_accessibility_publication(true).unwrap();
        assert!(pub_a.is_current());
        let blank_move = ContentEvent::Pointer(PointerEvent {
            position: Point::new(frame.max_x() - 4., frame.max_y() - 4.),
            phase: PointerPhase::Move,
            button: None,
            click_count: 0,
            modifiers: Default::default(),
        });
        assert!(
            !host.panel_mgr.panels[0]
                .local
                .as_mut()
                .unwrap()
                .hover_event_needs_redraw(&blank_move, &mut host.text)
                .unwrap()
        );
        assert!(pub_a.is_current());
        assert!(
            !host.panel_mgr.panels[0]
                .local
                .as_mut()
                .unwrap()
                .window_event(
                    &Event::Key(key_event(105, "")),
                    &NoClipboard,
                    &mut host.text,
                )
                .unwrap()
        );
        assert!(pub_a.is_current());
        assert_eq!(handled_links.get(), 0);

        // Case (b): ordinary action queue empty, RichContent link queued -> handled once & redraws.
        {
            let panel = host.panel_mgr.panels[0].local.as_mut().unwrap();
            panel.with_host(&mut |h| {
                assert!(h.focus(Some(reader_id), false));
                h.accessibility_action(reader_id, None, AccessibilityAction::SetSelection(2..2));
            });
            panel
                .render(
                    &mut Scene::new(),
                    &mut host.text,
                    frame,
                    frame,
                    Theme::LIGHT.into(),
                )
                .unwrap();
            let mut enter = key_event(36, "\r");
            enter.modifiers.command = true;
            assert!(
                panel
                    .window_event(&Event::Key(enter), &NoClipboard, &mut host.text)
                    .unwrap()
            );
            assert_eq!(handled_links.get(), 1);
            panel.with_host(&mut |h| {
                assert_eq!(
                    h.get(notice_id)
                        .unwrap()
                        .component::<TextContent>()
                        .unwrap()
                        .text(),
                    "link-handled"
                );
            });
            panel
                .render(
                    &mut Scene::new(),
                    &mut host.text,
                    frame,
                    frame,
                    Theme::LIGHT.into(),
                )
                .unwrap();
            assert!(
                !panel
                    .hover_event_needs_redraw(&blank_move, &mut host.text)
                    .unwrap()
            );
            assert_eq!(handled_links.get(), 1);
        }

        // Case (c): on_action callback mutates body on keyboard Enter press AND on hover callback path -> redraws & publishes new AX.
        let mut btn_center = None;
        {
            let panel = host.panel_mgr.panels[0].local.as_mut().unwrap();
            panel.with_host(&mut |h| {
                btn_center = h
                    .semantics()
                    .into_iter()
                    .find(|n| n.id == btn_id)
                    .map(|n| Point::new(n.frame.min_x() + 4., n.frame.min_y() + 4.));
                assert!(h.focus(Some(btn_id), false));
            });
            panel
                .render(
                    &mut Scene::new(),
                    &mut host.text,
                    frame,
                    frame,
                    Theme::LIGHT.into(),
                )
                .unwrap();
        }
        let pub_before_cb = host.content_accessibility_publication(true).unwrap();
        assert!(pub_before_cb.is_current());
        assert!(
            host.panel_mgr.panels[0]
                .local
                .as_mut()
                .unwrap()
                .window_event(
                    &Event::Key(key_event(36, "\r")),
                    &NoClipboard,
                    &mut host.text,
                )
                .unwrap()
        );
        assert!(!pub_before_cb.is_current());
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .render(
                &mut Scene::new(),
                &mut host.text,
                frame,
                frame,
                Theme::LIGHT.into(),
            )
            .unwrap();
        let pub_after_cb = host.content_accessibility_publication(true).unwrap();
        assert!(pub_after_cb.is_current());
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                assert_eq!(
                    h.get(body_id)
                        .unwrap()
                        .component::<TextContent>()
                        .unwrap()
                        .text(),
                    "body-mutated-by-callback"
                );
            });

        // Verify hover_event_needs_redraw skips on_action when records are empty (#528),
        // keeping AX publication current and avoiding redundant callback/text-input work.
        let hover_cb_calls = Rc::new(Cell::new(0usize));
        let hover_cb_calls_clone = hover_cb_calls.clone();
        let hover_cb_local = LocalContainer::new(
            "hover-cb",
            Content::new(ComponentId(710), TextContent::new("hover-before")),
        )
        .unwrap()
        .on_action(move |h, _| {
            hover_cb_calls_clone.set(hover_cb_calls_clone.get() + 1);
            if h.get(ComponentId(710))
                .unwrap()
                .component::<TextContent>()
                .unwrap()
                .text()
                == "hover-before"
            {
                h.get_mut(ComponentId(710))
                    .unwrap()
                    .component_mut::<TextContent>()
                    .unwrap()
                    .set_text("hover-after");
            }
        });
        let mut hover_host = AppWindow::from_columns(vec![hover_cb_local.into()])
            .unwrap()
            .into_host(false);
        assert!(hover_host.mount_columns());
        {
            let panel = &mut hover_host.panel_mgr.panels[0];
            panel.bounds = frame;
            panel.geometry.content = frame;
            panel.content_padding = 0.;
            panel
                .local
                .as_mut()
                .unwrap()
                .render(
                    &mut Scene::new(),
                    &mut hover_host.text,
                    frame,
                    frame,
                    Theme::LIGHT.into(),
                )
                .unwrap();
        }
        let hover_pub_before = hover_host.content_accessibility_publication(true).unwrap();
        assert!(hover_pub_before.is_current());
        assert!(
            !hover_host.panel_mgr.panels[0]
                .local
                .as_mut()
                .unwrap()
                .hover_event_needs_redraw(&blank_move, &mut hover_host.text)
                .unwrap()
        );
        assert_eq!(
            hover_cb_calls.get(),
            0,
            "passive hover with empty records must not invoke on_action"
        );
        assert!(hover_pub_before.is_current());
        let _ = btn_center;
    }

    #[test]
    fn toolbar_escape_does_not_swallow_unfocused_local_context_menu() {
        use crate::window::toolbar_key;
        use crate::{AppWindow, LocalContainer};
        use tekes_ui_controls::composition::*;

        let sidebar = LocalContainer::new(
            "sidebar",
            Content::new(
                ComponentId(910),
                StackContent::vertical(
                    8.,
                    vec![
                        Content::new(ComponentId(911), Button::new("Acceptance A")),
                        Content::new(
                            ComponentId(912),
                            MenuContent::context_menu(
                                "Thread actions",
                                vec![MenuEntry::item("archive", "Archive")],
                            )
                            .unwrap(),
                        ),
                    ],
                ),
            ),
        )
        .unwrap();
        let main = LocalContainer::new(
            "main",
            Content::new(ComponentId(920), TextFieldContent::new("Composer", "draft")),
        )
        .unwrap();
        let mut host = AppWindow::from_columns(vec![sidebar.into(), main.into()])
            .unwrap()
            .into_host(false);
        assert!(host.mount_columns());
        for (i, panel) in host.panel_mgr.panels.iter_mut().enumerate() {
            let bounds = Rect::new(i as f32 * 240., 40., 240., 300.);
            panel.bounds = bounds;
            panel.geometry_with_header(bounds, 1., 0., 0.).unwrap();
            panel.frame_viewport = panel.viewport;
            panel.frame_size = panel.content_size();
            let frame = panel.content_frame();
            let local = panel.local.as_mut().unwrap();
            if i == 0 {
                local.with_host(&mut |h| {
                    h.bind_context_menu(ComponentId(911), ComponentId(912))
                        .unwrap();
                });
            }
            local.set_active(true);
            local
                .render(
                    &mut Scene::new(),
                    &mut host.text,
                    frame,
                    frame,
                    Theme::LIGHT.into(),
                )
                .unwrap();
        }
        // Main pane blank click clears focus in both panels and points layout.focused at main.
        host.layout.focused = 1;
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                h.focus(None, false);
            });
        host.panel_mgr.panels[1]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                h.focus(None, false);
            });
        // Case A: AXShowMenu on sidebar updates layout.focused = 0, while h.focused() remains None everywhere.
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                assert!(
                    h.accessibility_action(ComponentId(911), None, AccessibilityAction::ShowMenu)
                        .consumed
                );
                assert!(h.input_overlay_owner().is_some());
                assert!(h.focused().is_none());
            });
        host.layout.focused = 0;

        let escape_key = KeyEvent {
            kind: KeyEventKind::Down,
            key_code: 53,
            characters: "\u{1b}".into(),
            characters_ignoring_modifiers: "\u{1b}".into(),
            modifiers: Default::default(),
            is_repeat: false,
        };
        assert!(
            !host
                .toolbar_key_input(toolbar_key(escape_key.clone()))
                .unwrap(),
            "toolbar must not swallow Escape while a local panel owns an open context menu"
        );
        assert!(
            host.local_content_input(&Event::Key(escape_key), &NoClipboard)
                .unwrap()
        );
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                assert!(
                    h.input_overlay_owner().is_none(),
                    "Escape must close the AX-opened sidebar context menu"
                );
            });
    }

    #[test]
    fn right_click_context_menu_escape_routes_to_overlay_panel_preserving_other_column_focus() {
        use crate::window::toolbar_key;
        use crate::{AppWindow, LocalContainer};
        use tekes_ui_controls::composition::*;
        use tekes_ui_platform_macos::{MouseButton, MouseEvent, MouseEventKind};

        let sidebar = LocalContainer::new(
            "sidebar",
            Content::new(
                ComponentId(930),
                StackContent::vertical(
                    8.,
                    vec![
                        Content::new(ComponentId(931), Button::new("Acceptance B")),
                        Content::new(
                            ComponentId(932),
                            MenuContent::context_menu(
                                "Thread actions",
                                vec![MenuEntry::item("archive", "Archive")],
                            )
                            .unwrap(),
                        ),
                    ],
                ),
            ),
        )
        .unwrap();
        let main = LocalContainer::new(
            "main",
            Content::new(ComponentId(940), TextFieldContent::new("Composer", "draft")),
        )
        .unwrap();
        let mut host = AppWindow::from_columns(vec![sidebar.into(), main.into()])
            .unwrap()
            .into_host(false);
        assert!(host.mount_columns());
        for (i, panel) in host.panel_mgr.panels.iter_mut().enumerate() {
            let bounds = Rect::new(i as f32 * 240., 40., 240., 300.);
            panel.bounds = bounds;
            panel.geometry_with_header(bounds, 1., 0., 0.).unwrap();
            panel.frame_viewport = panel.viewport;
            panel.frame_size = panel.content_size();
            let frame = panel.content_frame();
            let local = panel.local.as_mut().unwrap();
            if i == 0 {
                local.with_host(&mut |h| {
                    h.bind_context_menu(ComponentId(931), ComponentId(932))
                        .unwrap();
                });
            }
            local.set_active(true);
            local
                .render(
                    &mut Scene::new(),
                    &mut host.text,
                    frame,
                    frame,
                    Theme::LIGHT.into(),
                )
                .unwrap();
        }
        // Main panel owns keyboard focus and active TextField; layout.focused == 1.
        host.layout.focused = 1;
        host.panel_mgr.panels[1]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                assert!(h.focus(Some(ComponentId(940)), true));
            });
        assert!(host.local_text_state(true).is_some());

        let mut row_center = None;
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                row_center = h
                    .semantics()
                    .into_iter()
                    .find(|n| n.id == ComponentId(931))
                    .map(|n| n.frame.center());
            });
        let row_center = row_center.unwrap();
        let right_down = Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down {
                button: MouseButton::Right,
                click_count: 1,
            },
            position: tekes_ui_platform_macos::Point {
                x: row_center.x as f64,
                y: row_center.y as f64,
            },
            modifiers: Default::default(),
        });
        assert!(host.local_secondary_pointer(&right_down).unwrap());
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                assert!(h.input_overlay_owner().is_some());
            });
        assert_eq!(host.layout.focused, 1);
        assert!(
            host.local_text_state(true).is_none(),
            "active sidebar overlay must pause background Composer text input state while open"
        );

        let escape_key = KeyEvent {
            kind: KeyEventKind::Down,
            key_code: 53,
            characters: "\u{1b}".into(),
            characters_ignoring_modifiers: "\u{1b}".into(),
            modifiers: Default::default(),
            is_repeat: false,
        };
        assert!(
            !host
                .toolbar_key_input(toolbar_key(escape_key.clone()))
                .unwrap()
        );
        assert!(
            host.local_content_input(&Event::Key(escape_key), &NoClipboard)
                .unwrap()
        );
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                assert!(
                    h.input_overlay_owner().is_none(),
                    "Escape must route to the overlay-owning sidebar panel even when layout.focused points at main pane"
                );
            });
        assert_eq!(host.layout.focused, 1);
        host.panel_mgr.panels[1]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                assert_eq!(h.focused(), Some(ComponentId(940)));
                assert_eq!(h.text_surface(ComponentId(940)).unwrap().text(), "draft");
            });
        assert!(
            host.local_text_state(true).is_some(),
            "dismissing sidebar overlay with Escape must restore background Composer text input state"
        );
    }
}

#[cfg(test)]
mod audit_apphost_regression_tests {
    use super::HostEventWindow;
    use super::*;
    use crate::{AppWindow, LocalContainer, LocalToolbarButton, LocalToolbarItem};
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tekes_ui_controls::ButtonTextRenderer;
    use tekes_ui_controls::composition::*;
    use tekes_ui_controls::layout::MeasuredChild;
    use tekes_ui_macos_bridge::content_accessibility::{
        ContentAccessibilityOwner, WindowAccessibilityPublication,
    };
    use tekes_ui_module_runtime::ContentClipboard;
    use tekes_ui_platform_macos::{MouseButton, MouseEvent, MouseEventKind, TextInputState};
    use tekes_ui_scene::Size;

    struct NoopIcons;
    impl tekes_ui_controls::layout_view::IconRenderer for NoopIcons {
        fn draw_icon(&mut self, _: &mut Scene, _: &str, _: Rect, _: tekes_ui_tokens::Rgba) {}
        fn prepare_icon(
            &mut self,
            _: &str,
            _: f32,
            _: f32,
            _: tekes_ui_tokens::Rgba,
        ) -> std::result::Result<IconImage, IconRenderError> {
            Ok(IconImage::new(
                tekes_ui_scene::ImageId(1),
                std::rc::Rc::new(()),
            ))
        }
    }

    struct MockEventWindow {
        control_inset: Option<f32>,
        whole: Rect,
        active: Cell<bool>,
        redraw_requests: Cell<usize>,
        draw_calls: Cell<usize>,
        text_input_state: RefCell<Option<TextInputState>>,
        ax_publication: RefCell<Option<WindowAccessibilityPublication>>,
        clipboard: RefCell<Option<String>>,
        last_scenes: RefCell<Vec<Scene>>,
    }

    impl MockEventWindow {
        fn new(whole: Rect) -> Self {
            Self {
                control_inset: None,
                whole,
                active: Cell::new(true),
                redraw_requests: Cell::new(0),
                draw_calls: Cell::new(0),
                text_input_state: RefCell::new(None),
                ax_publication: RefCell::new(None),
                clipboard: RefCell::new(None),
                last_scenes: RefCell::new(Vec::new()),
            }
        }
    }

    impl ContentClipboard for MockEventWindow {
        fn clipboard_text(&self) -> Option<String> {
            self.clipboard.borrow().clone()
        }
        fn set_clipboard_text(&self, text: &str) {
            *self.clipboard.borrow_mut() = Some(text.to_owned());
        }
    }

    impl HostEventWindow for MockEventWindow {
        fn is_active(&self) -> bool {
            self.active.get()
        }
        fn is_key_window(&self) -> bool {
            self.active.get()
        }
        fn request_redraw(&self) {
            self.redraw_requests.set(self.redraw_requests.get() + 1);
        }
        fn set_text_input_state(&self, state: Option<TextInputState>) {
            *self.text_input_state.borrow_mut() = state;
        }
        fn accessibility_publication(&self) -> Option<WindowAccessibilityPublication> {
            self.ax_publication.borrow().clone()
        }
        fn try_titlebar_double_click(&self) -> bool {
            false
        }
        fn try_begin_titlebar_drag(&self) -> bool {
            false
        }
        fn titlebar_safe_area(&self) -> (f64, f64) {
            (48., 0.)
        }
        fn draw_host(&self, host: &mut Host) -> Result<()> {
            self.draw_calls.set(self.draw_calls.get() + 1);
            host.text.begin_frame(
                host.layout.motion_epoch.elapsed(),
                host.layout.reduced_motion,
            );
            let palette = host.palette();
            let band = super::window_toolbar_mount::ToolbarBand {
                y: 0.,
                height: 48.,
                native_leading: 0.,
            };
            let frames = if host.layout.presentation.is_some() {
                host.presentation_frames_with_safe_area(self.whole, 48., band, 0., 48.)?
            } else {
                let mut frames = Vec::new();
                if host.panel_mgr.panels.len() == 2 {
                    let layout =
                        host.layout
                            .outer_view
                            .arrange(&mut host.layout.outer, self.whole, None);
                    frames.push(layout.leading.frame());
                    frames.push(layout.trailing.frame());
                } else {
                    frames.push(self.whole);
                }
                frames
            };
            let header_owner = host.window_header_owner();
            let mut scenes = Vec::new();
            for (slot, bounds) in frames.iter().enumerate() {
                let index = host.layout.order[slot];
                if bounds.size.width <= 0. {
                    host.panel_mgr.panels[index].bounds = *bounds;
                    continue;
                }
                let geometry = host.container_geometry(index, *bounds, 48.)?;
                host.panel_geometry_layout(index, *bounds, 1., geometry)?;
                if Some(index) == header_owner {
                    continue;
                }
                let panel = &mut host.panel_mgr.panels[index];
                let content = panel.content_frame();
                let clip = if host.layout.presentation.is_some() {
                    content.intersection(&panel.clip).unwrap_or_default()
                } else {
                    content
                };
                let mut scene = Scene::new();
                if let Some(local) = &mut panel.local {
                    local.set_active(self.active.get());
                    local.prepare_render();
                    host.layout
                        .with_panel_text(local, &mut host.text, |local, text| {
                            local.render_prepared(&mut scene, text, content, clip, palette)
                        })?;
                    panel.frame_seq = panel.seq;
                    panel.frame_viewport = panel.viewport;
                    panel.frame_size = panel.content_size();
                }
                scenes.push(scene);
            }
            *self.last_scenes.borrow_mut() = scenes;
            host.sync_toolbar(self, self.whole, &frames, band, String::new())?;
            let mut icons = NoopIcons;
            let mut renderer =
                tekes_ui_controls::composition::WithIconRenderer::new(&mut host.text, &mut icons);
            let mut toolbar = Scene::new();
            let mut overlays = Scene::new();
            for panel in &mut host.panel_mgr.panels {
                panel
                    .mounted_toolbar
                    .host
                    .render_layers(&mut toolbar, &mut overlays, &mut renderer, palette)
                    .map_err(|e| anyhow::anyhow!("toolbar paint: {e:?}"))?;
            }
            if let Some(index) = header_owner {
                let mut scene = Scene::new();
                host.begin_window_header(
                    &mut scene,
                    &mut toolbar,
                    index,
                    band,
                    self.control_inset.map(|inset| (self.whole.max_x(), inset)),
                )?;
                let panel = &mut host.panel_mgr.panels[index];
                let frame = panel.local_frame();
                let clip = frame.intersection(&panel.clip).unwrap_or_default();
                let local = panel.local.as_mut().unwrap();
                local.set_active(self.active.get());
                host.layout
                    .with_panel_text(local, &mut host.text, |local, text| {
                        local.render(&mut scene, text, frame, clip, palette)
                    })?;
                panel.frame_viewport = panel.viewport;
                panel.frame_size = panel.content_size();
                let mut presentation = Scene::new();
                host.paint_presentation(&mut presentation, self.whole, palette)?;
                host.append_toolbar_layers(
                    &mut scene,
                    &toolbar,
                    &presentation,
                    &Scene::new(),
                    &overlays,
                )?;
                self.last_scenes.borrow_mut().push(scene);
            }
            *self.ax_publication.borrow_mut() =
                host.content_accessibility_publication(self.active.get());
            *self.text_input_state.borrow_mut() = host.local_text_state(self.active.get());
            Ok(())
        }
        fn open_settings_on_host(&self, _: &mut Host) -> Result<()> {
            Ok(())
        }
        fn set_title(&self, _: &str) {}
        fn open_app_window(
            &self,
            _: crate::AppWindow,
            _: tekes_ui_platform_macos::WindowConfig,
        ) -> Result<()> {
            Ok(())
        }
    }

    fn ax_center(frame: tekes_ui_platform_macos::Rect) -> Point {
        Point::new(
            (frame.origin.x + frame.size.width * 0.5) as f32,
            (frame.origin.y + frame.size.height * 0.5) as f32,
        )
    }

    fn mouse_event(kind: MouseEventKind, x: f32, y: f32) -> Event {
        Event::Mouse(MouseEvent {
            kind,
            position: tekes_ui_platform_macos::Point {
                x: f64::from(x),
                y: f64::from(y),
            },
            modifiers: Default::default(),
        })
    }

    #[test]
    fn external_input_drops_hit_the_card_and_paste_requires_its_editable_focus() {
        use crate::ExternalInput;
        const CARD: ComponentId = ComponentId(10);
        const FIELD: ComponentId = ComponentId(11);
        const ADD: ComponentId = ComponentId(12);
        let batches = Rc::new(RefCell::new(Vec::new()));
        let received = batches.clone();
        let card = LocalContainer::new(
            "run",
            Content::new(
                CARD,
                StackContent::vertical(
                    4.,
                    vec![
                        Content::new(FIELD, TextFieldContent::new("Draft", "hello")),
                        Content::new(ADD, Button::new("Add")),
                    ],
                ),
            ),
        )
        .unwrap()
        .on_external_input(FIELD, move |_, items| {
            received.borrow_mut().push(items);
            true
        })
        .external_drop_target(CARD);
        let mut host = AppWindow::from_columns(vec![card.into()])
            .unwrap()
            .into_host(false);
        assert!(host.mount_columns());
        let mock = MockEventWindow::new(Rect::new(0., 0., 600., 400.));
        mock.draw_host(&mut host).unwrap();
        let mut hit = None;
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                let p = h.get(ADD).unwrap().visible().unwrap().center();
                hit = Some(tekes_ui_platform_macos::Point {
                    x: p.x.into(),
                    y: p.y.into(),
                });
                assert!(!h.get(FIELD).unwrap().visible().unwrap().contains(p));
            });
        let file = ExternalInput::File("/tmp/File A".into());
        let image = ExternalInput::Image {
            media_type: "image/png".into(),
            bytes: vec![1, 2, 3],
        };
        assert!(host.route_external_input(false, hit, vec![]));
        assert!(batches.borrow().is_empty());
        assert!(host.route_external_input(false, hit, vec![file.clone()]));
        assert!(!host.route_external_input(true, None, vec![image.clone()]));
        assert!(!host.route_external_input(
            true,
            Some(tekes_ui_platform_macos::Point { x: 5., y: 5. }),
            vec![file.clone()]
        ));
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                h.focus(Some(FIELD), true);
                assert!(
                    h.get_mut(FIELD)
                        .unwrap()
                        .component_mut::<TextFieldContent>()
                        .unwrap()
                        .select_range(1..3)
                );
            });
        assert!(!host.route_external_input(false, None, vec![image.clone()]));
        assert!(host.route_external_input(true, None, vec![image.clone()]));
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                let snapshot = h.text_input_snapshot().unwrap();
                assert_eq!(snapshot.text, "hello");
                assert_eq!(snapshot.selection, 1..3);
                assert!(
                    h.get_mut(FIELD)
                        .unwrap()
                        .component_mut::<TextFieldContent>()
                        .unwrap()
                        .set_marked_range(Some(1..3))
                );
            });
        assert!(!host.route_external_input(true, None, vec![image.clone()]));
        assert!(!host.route_external_input(true, hit, vec![file.clone()]));
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                let field = h
                    .get_mut(FIELD)
                    .unwrap()
                    .component_mut::<TextFieldContent>()
                    .unwrap();
                field.set_marked_range(None);
                field.set_read_only(true);
            });
        assert!(!host.route_external_input(true, hit, vec![file.clone()]));
        assert_eq!(*batches.borrow(), vec![vec![file], vec![image]]);
    }

    #[test]
    fn region_focus_transfers_keyboard_and_native_text_without_stealing_preedit() {
        use RegionFocusTarget::*;
        use tekes_ui_controls::extended::{
            KeyedListItem, KeyedListSnapshot, ListBudget, ListDatasetKey, ListItemKey,
        };

        const EDITOR: ComponentId = ComponentId(1);
        const SEND: ComponentId = ComponentId(2);
        const LIST: ComponentId = ComponentId(3);
        let run = LocalContainer::new(
            "run",
            Content::new(
                ComponentId(10),
                StackContent::vertical(
                    4.,
                    vec![
                        Content::new(EDITOR, TextFieldContent::new("Draft", "hello")),
                        Content::new(SEND, Button::new("Send")),
                        Content::new(ComponentId(4), Button::new("Disabled").with_disabled(true)),
                    ],
                ),
            ),
        )
        .unwrap();
        let key = ListItemKey(1);
        let list = SelectableListContent::keyed(
            "Threads",
            &KeyedListSnapshot {
                dataset: ListDatasetKey(1),
                items: vec![KeyedListItem {
                    key,
                    name: "First".into(),
                }],
                display_items: vec![key],
            },
            &mut vec![ListRowDisplay {
                key,
                row_id: ComponentId(5),
                display: ListDisplayUpdate::Keep,
            }],
            ListBudget {
                max_items: 10,
                max_display_items: 10,
                max_utf8_bytes: 1000,
                max_staging_units: 100,
            },
        )
        .unwrap();
        let sidebar = LocalContainer::new(
            "sidebar",
            Content::new(
                ComponentId(10),
                StackContent::vertical(
                    4.,
                    vec![
                        // A sidebar action intentionally shares the composer's container-scoped ID.
                        Content::new(EDITOR, Button::new("Add")),
                        Content::new(LIST, list),
                    ],
                ),
            ),
        )
        .unwrap();
        let mut host = AppWindow::from_columns(vec![run.into(), sidebar.into()])
            .unwrap()
            .into_host(false);
        assert!(host.mount_columns());
        let mock = MockEventWindow::new(Rect::new(0., 0., 800., 500.));
        mock.draw_host(&mut host).unwrap();
        let route = [
            Component("run", EDITOR),
            Component("run", SEND),
            Component("run", ComponentId(4)),
            FirstList("sidebar"),
            First("closed"),
        ];
        let focused = |host: &mut Host, index: usize| {
            let mut id = None;
            host.panel_mgr.panels[index]
                .local
                .as_mut()
                .unwrap()
                .with_host(&mut |h| id = h.focused());
            id
        };
        assert!(host.cycle_region_focus(&mock, &route, false).unwrap());
        assert_eq!(
            mock.text_input_state.borrow().as_ref().unwrap().text,
            "hello"
        );
        assert!(host.cycle_region_focus(&mock, &route, false).unwrap());
        assert_eq!(focused(&mut host, 0), Some(SEND));
        assert!(mock.text_input_state.borrow().is_none());
        assert!(host.cycle_region_focus(&mock, &route, false).unwrap());
        assert_eq!(focused(&mut host, 0), None);
        assert_eq!(focused(&mut host, 1), Some(LIST));
        assert!(host.cycle_region_focus(&mock, &route, true).unwrap());
        assert_eq!(focused(&mut host, 0), Some(SEND));
        assert_eq!(focused(&mut host, 1), None);
        host.panel_mgr.panels[1].logically_visible = false;
        assert!(host.cycle_region_focus(&mock, &route, false).unwrap());
        assert_eq!(focused(&mut host, 0), Some(EDITOR));
        host.handle_non_settings_event(
            Event::TextPreedit {
                text: "ni".into(),
                selection: 2..2,
                clauses: std::iter::once(0..2).collect(),
                replacement: None,
            },
            &mock,
        )
        .unwrap();
        assert!(!host.cycle_region_focus(&mock, &route, false).unwrap());
        assert_eq!(focused(&mut host, 0), Some(EDITOR));
        assert!(
            mock.text_input_state
                .borrow()
                .as_ref()
                .unwrap()
                .marked
                .is_some()
        );
    }

    #[test]
    fn local_modal_dialog_blocks_outside_clicks_and_isolates_accessibility() {
        const DIALOG: ComponentId = ComponentId(5001);
        const DIALOG_FIELD: ComponentId = ComponentId(5002);
        const SIBLING_BTN: ComponentId = ComponentId(5101);

        let sibling_clicks = Arc::new(AtomicUsize::new(0));
        let sibling_clicks_ref = Arc::clone(&sibling_clicks);
        let toolbar_clicks = Arc::new(AtomicUsize::new(0));
        let toolbar_clicks_0 = Arc::clone(&toolbar_clicks);
        let toolbar_clicks_1 = Arc::clone(&toolbar_clicks);

        let dialog = DialogContent::new(
            "Confirm Action",
            Content::new(ComponentId(5003), TextContent::new("Header")),
            Content::new(DIALOG_FIELD, TextFieldContent::new("Dialog Input", "abc")),
            DialogContent::actions_row(
                ComponentId(5004),
                vec![Content::new(ComponentId(5005), Button::new("OK"))],
            ),
        );
        let panel_a = LocalContainer::new(
            "panel-a",
            Content::new(
                ComponentId(5000),
                StackContent::vertical(
                    8.,
                    vec![
                        Content::new(ComponentId(5006), Button::new("Base A")),
                        Content::new(DIALOG, dialog),
                    ],
                ),
            ),
        )
        .unwrap()
        .toolbar_host(crate::ContainerToolbarHost::Container {
            position: crate::ContainerToolbarPosition::Top,
        })
        .toolbar_items(vec![LocalToolbarItem::Button(LocalToolbarButton::new(
            10, "ToolA",
        ))])
        .on_toolbar_action(move |_, _| {
            toolbar_clicks_0.fetch_add(1, Ordering::Relaxed);
            Ok(())
        });

        let panel_b = LocalContainer::new(
            "panel-b",
            Content::new(SIBLING_BTN, Button::new("Sibling Action")),
        )
        .unwrap()
        .toolbar_host(crate::ContainerToolbarHost::Container {
            position: crate::ContainerToolbarPosition::Top,
        })
        .toolbar_items(vec![LocalToolbarItem::Button(LocalToolbarButton::new(
            20, "ToolB",
        ))])
        .on_action(move |_, records| {
            if records.iter().any(|r| r.action.target == SIBLING_BTN) {
                sibling_clicks_ref.fetch_add(1, Ordering::Relaxed);
            }
        })
        .on_toolbar_action(move |_, _| {
            toolbar_clicks_1.fetch_add(1, Ordering::Relaxed);
            Ok(())
        });

        let mut host = AppWindow::from_columns(vec![panel_a.into(), panel_b.into()])
            .unwrap()
            .into_host(false);
        assert!(host.mount_columns());
        let mock = MockEventWindow::new(Rect::new(0., 0., 800., 500.));
        mock.draw_host(&mut host).unwrap();

        // Baseline publication includes panel A, panel B, and toolbars.
        let baseline_ax = host.content_accessibility_publication(true).unwrap();
        assert!(
            baseline_ax
                .nodes()
                .iter()
                .any(|n| n.label == "Sibling Action")
        );
        assert!(baseline_ax.nodes().iter().any(|n| n.label == "ToolA"));
        assert!(baseline_ax.nodes().iter().any(|n| n.label == "ToolB"));

        // Find geometry for Sibling button, ToolA, ToolB, and splitter divider.
        let mut sibling_pt = Point::default();
        host.panel_mgr.panels[1]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                sibling_pt = h
                    .semantics()
                    .into_iter()
                    .find(|n| n.id == SIBLING_BTN)
                    .unwrap()
                    .frame
                    .center();
            });
        let tool_a_pt = ax_center(
            baseline_ax
                .nodes()
                .iter()
                .find(|n| n.label == "ToolA")
                .unwrap()
                .frame,
        );
        let tool_b_pt = ax_center(
            baseline_ax
                .nodes()
                .iter()
                .find(|n| n.label == "ToolB")
                .unwrap()
                .frame,
        );
        let splitter_pt = host.layout.outer_view.layout().divider.frame().center();

        // Open modal DialogContent on panel A and render so dialog focus is admitted.
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                h.show_dialog(DIALOG).unwrap();
            });
        host.layout.focused = 0;
        mock.draw_host(&mut host).unwrap();
        assert_eq!(host.local_modal_panel(), Some(0));
        assert!(
            !host
                .cycle_region_focus(&mock, &[RegionFocusTarget::First("panel-b")], false)
                .unwrap()
        );
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                assert!(h.focused().is_some(), "dialog should own focus");
            });

        // AX publication isolates strictly to modal panel 0 (no sibling panel, no toolbars).
        let modal_ax = host.content_accessibility_publication(true).unwrap();
        assert!(!modal_ax.nodes().is_empty());
        assert!(
            modal_ax
                .nodes()
                .iter()
                .all(|n| modal_ax.owner(n.key) == Some(ContentAccessibilityOwner(1))),
            "modal AX must only publish modal panel 0, got {:?}",
            modal_ax
                .nodes()
                .iter()
                .map(|n| (&n.label, modal_ax.owner(n.key)))
                .collect::<Vec<_>>()
        );
        assert!(modal_ax.nodes().iter().all(|n| n.label != "Sibling Action"));
        assert!(
            modal_ax
                .nodes()
                .iter()
                .all(|n| n.label != "ToolA" && n.label != "ToolB")
        );

        // Clicks on sibling panel, panel A's toolbar, panel B's toolbar, splitter, and right-click on sibling panel are all blocked.
        for pt in [sibling_pt, tool_a_pt, tool_b_pt, splitter_pt] {
            host.handle_non_settings_event(
                mouse_event(
                    MouseEventKind::Down {
                        button: MouseButton::Left,
                        click_count: 1,
                    },
                    pt.x,
                    pt.y,
                ),
                &mock,
            )
            .unwrap();
            host.handle_non_settings_event(
                mouse_event(
                    MouseEventKind::Up {
                        button: MouseButton::Left,
                        click_count: 1,
                    },
                    pt.x,
                    pt.y,
                ),
                &mock,
            )
            .unwrap();
        }
        host.handle_non_settings_event(
            mouse_event(
                MouseEventKind::Down {
                    button: MouseButton::Right,
                    click_count: 1,
                },
                sibling_pt.x,
                sibling_pt.y,
            ),
            &mock,
        )
        .unwrap();

        assert_eq!(sibling_clicks.load(Ordering::Relaxed), 0);
        assert_eq!(toolbar_clicks.load(Ordering::Relaxed), 0);
        assert!(host.layout.drag_split.is_none());
        assert_eq!(host.layout.focused, 0);
        assert_eq!(host.local_modal_panel(), Some(0));
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                assert!(h.input_overlay_owner().is_some());
                assert!(
                    h.focused().is_some(),
                    "modal dialog focus must not be cleared"
                );
            });
    }

    #[test]
    fn local_non_modal_overlay_outside_click_dismisses_without_click_through() {
        const POP_TRIGGER: ComponentId = ComponentId(5201);
        const POP_ID: ComponentId = ComponentId(5202);
        const MENU_TRIGGER: ComponentId = ComponentId(5203);
        const MENU_ID: ComponentId = ComponentId(5204);
        const SIBLING_BTN: ComponentId = ComponentId(5301);

        let sibling_clicks = Arc::new(AtomicUsize::new(0));
        let sibling_clicks_ref = Arc::clone(&sibling_clicks);
        let toolbar_clicks = Arc::new(AtomicUsize::new(0));
        let toolbar_clicks_ref = Arc::clone(&toolbar_clicks);

        let popover = PopoverContent::new(
            "Details",
            Content::new(ComponentId(5205), TextContent::new("Popover Body")),
        );
        let ctx_menu =
            MenuContent::context_menu("Panel Menu", vec![MenuEntry::item("act", "Act")]).unwrap();
        let panel_a = LocalContainer::new(
            "panel-a",
            Content::new(
                ComponentId(5200),
                StackContent::vertical(
                    8.,
                    vec![
                        Content::new(POP_TRIGGER, Button::new("Pop Trigger")),
                        Content::new(POP_ID, popover),
                        Content::new(MENU_TRIGGER, Button::new("Menu Trigger")),
                        Content::new(MENU_ID, ctx_menu),
                    ],
                ),
            ),
        )
        .unwrap();

        let panel_b = LocalContainer::new(
            "panel-b",
            Content::new(SIBLING_BTN, Button::new("Sibling Action")),
        )
        .unwrap()
        .toolbar_host(crate::ContainerToolbarHost::Container {
            position: crate::ContainerToolbarPosition::Top,
        })
        .toolbar_items(vec![LocalToolbarItem::Button(LocalToolbarButton::new(
            21, "ToolB",
        ))])
        .on_action(move |_, records| {
            if records.iter().any(|r| r.action.target == SIBLING_BTN) {
                sibling_clicks_ref.fetch_add(1, Ordering::Relaxed);
            }
        })
        .on_toolbar_action(move |_, _| {
            toolbar_clicks_ref.fetch_add(1, Ordering::Relaxed);
            Ok(())
        });

        let mut host = AppWindow::from_columns(vec![panel_a.into(), panel_b.into()])
            .unwrap()
            .into_host(false);
        assert!(host.mount_columns());
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                h.bind_context_menu(MENU_TRIGGER, MENU_ID).unwrap();
            });
        let mock = MockEventWindow::new(Rect::new(0., 0., 800., 500.));
        mock.draw_host(&mut host).unwrap();
        let baseline_ax = host.content_accessibility_publication(true).unwrap();

        let mut sibling_pt = Point::default();
        host.panel_mgr.panels[1]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                sibling_pt = h
                    .semantics()
                    .into_iter()
                    .find(|n| n.id == SIBLING_BTN)
                    .unwrap()
                    .frame
                    .center();
            });
        let tool_b_pt = ax_center(
            baseline_ax
                .nodes()
                .iter()
                .find(|n| n.label == "ToolB")
                .unwrap()
                .frame,
        );
        let splitter_pt = host.layout.outer_view.layout().divider.frame().center();

        for pt in [sibling_pt, tool_b_pt, splitter_pt] {
            host.panel_mgr.panels[0]
                .local
                .as_mut()
                .unwrap()
                .with_host(&mut |h| {
                    h.show_popover(POP_ID, POP_TRIGGER).unwrap();
                });
            mock.draw_host(&mut host).unwrap();
            assert_eq!(host.local_overlay_panel(), Some(0));
            assert!(host.local_modal_panel().is_none());

            // Non-modal overlay also isolates AX publication to overlay owner.
            let overlay_ax = host.content_accessibility_publication(true).unwrap();
            assert!(
                overlay_ax
                    .nodes()
                    .iter()
                    .all(|n| overlay_ax.owner(n.key) == Some(ContentAccessibilityOwner(1)))
            );

            host.handle_non_settings_event(
                mouse_event(
                    MouseEventKind::Down {
                        button: MouseButton::Left,
                        click_count: 1,
                    },
                    pt.x,
                    pt.y,
                ),
                &mock,
            )
            .unwrap();
            host.handle_non_settings_event(
                mouse_event(
                    MouseEventKind::Up {
                        button: MouseButton::Left,
                        click_count: 1,
                    },
                    pt.x,
                    pt.y,
                ),
                &mock,
            )
            .unwrap();

            assert!(
                host.local_overlay_panel().is_none(),
                "outside click at {pt:?} must dismiss PopoverContent"
            );
            assert_eq!(sibling_clicks.load(Ordering::Relaxed), 0);
            assert_eq!(toolbar_clicks.load(Ordering::Relaxed), 0);
            assert!(host.layout.drag_split.is_none());
        }

        // Verify non-modal MenuContent dismissal without click-through onto sibling panel.
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                assert!(
                    h.accessibility_action(
                        MENU_TRIGGER,
                        None,
                        tekes_ui_controls::composition::AccessibilityAction::ShowMenu,
                    )
                    .consumed
                );
            });
        mock.draw_host(&mut host).unwrap();
        assert_eq!(host.local_overlay_panel(), Some(0));
        host.handle_non_settings_event(
            mouse_event(
                MouseEventKind::Down {
                    button: MouseButton::Left,
                    click_count: 1,
                },
                sibling_pt.x,
                sibling_pt.y,
            ),
            &mock,
        )
        .unwrap();
        assert!(host.local_overlay_panel().is_none());
        assert_eq!(sibling_clicks.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn window_header_scrolled_body_accepts_visible_button_and_field_clicks() {
        use tekes_ui_controls::{ScrollArea, ScrollRevealOptions, ScrollRevealPlacement};
        const NEW: ComponentId = ComponentId(31004);
        const NAME: ComponentId = ComponentId(31011);
        let mut rows = vec![
            Content::new(NEW, Button::new("New Profile")),
            Content::new(NAME, TextFieldContent::new("Profile Name", "")),
        ];
        rows.extend(
            (100..130).map(|id| Content::new(ComponentId(id), TextContent::new("Settings row"))),
        );
        let centered = Content::new(
            ComponentId(8),
            MaxWidthContent::centered(
                770.,
                Content::new(ComponentId(9), StackContent::vertical(16., rows)),
            ),
        );
        let scroll = Content::new(
            ComponentId(7),
            ScrollContent::new(ScrollArea::default(), centered),
        );
        let page = Content::new(
            ComponentId(5),
            StackContent::vertical(
                4.,
                vec![
                    Content::new(ComponentId(6), TextContent::caption("Profiles")),
                    scroll,
                ],
            )
            .with_flexible_child(ComponentId(7)),
        );
        let body = Content::new(
            ComponentId(4),
            StackContent::vertical(4., vec![page]).with_flexible_child(ComponentId(5)),
        );
        let wrapper = Content::new(
            ComponentId(2),
            crate::WindowHeaderContent::new(
                Content::new(ComponentId(3), TextFieldContent::inline("Search", "", 12.)),
                body,
            ),
        );
        // Transparent full-size parent, as used by a managed application shell.
        let shell = Content::new(
            ComponentId(1),
            StackContent::vertical(0., vec![wrapper]).with_flexible_child(ComponentId(2)),
        );
        let activations = Rc::new(Cell::new(0));
        let count = activations.clone();
        let detail = LocalContainer::new("detail", shell)
            .unwrap()
            .window_header(ComponentId(2))
            .content_padding(16.)
            .on_action(move |_, records| {
                if records.iter().any(|record| record.action.target == NEW) {
                    count.set(count.get() + 1);
                }
            });
        let mut host = AppWindow::from_containers(
            vec![detail.into()],
            crate::PresentationOptions::new("detail"),
        )
        .unwrap()
        .into_host(false);
        assert!(host.mount_columns());
        host.set_type_scale(1.1);
        let mock = MockEventWindow::new(Rect::new(0., 0., 959., 800.));
        for target in [NEW, NAME] {
            mock.draw_host(&mut host).unwrap();
            let mut point = Point::default();
            host.panel_mgr.panels[0]
                .local
                .as_mut()
                .unwrap()
                .with_host(&mut |h| {
                    // Start requires clip projection even when a fully visible
                    // target also qualifies for the nearest-placement fast path.
                    h.plan_host_reveal(
                        target,
                        ScrollRevealOptions {
                            placement: ScrollRevealPlacement::Start(Axis::Vertical),
                            ..Default::default()
                        },
                        &[],
                        HostRevealBudget::default(),
                    )
                    .unwrap();
                    point = h
                        .text_surface(target)
                        .and_then(|s| s.visible_frame())
                        .unwrap_or_else(|| h.get(target).unwrap().visible().unwrap())
                        .center();
                });
            host.handle_non_settings_event(
                mouse_event(
                    MouseEventKind::Down {
                        button: MouseButton::Left,
                        click_count: 1,
                    },
                    point.x,
                    point.y,
                ),
                &mock,
            )
            .unwrap();
            host.panel_mgr.panels[0]
                .local
                .as_mut()
                .unwrap()
                .with_host(&mut |h| {
                    assert_eq!(h.pointer_capture().map(|(id, _)| id), Some(target));
                });
            host.handle_non_settings_event(
                mouse_event(
                    MouseEventKind::Up {
                        button: MouseButton::Left,
                        click_count: 1,
                    },
                    point.x,
                    point.y,
                ),
                &mock,
            )
            .unwrap();
        }
        assert_eq!(activations.get(), 1);
        host.handle_non_settings_event(
            Event::TextCommit {
                text: "新配置".into(),
                replacement: None,
            },
            &mock,
        )
        .unwrap();
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                assert_eq!(h.focused(), Some(NAME));
                assert_eq!(h.text_surface(NAME).unwrap().text(), "新配置");
                assert_eq!(h.text_surface(ComponentId(3)).unwrap().text(), "");
            });
    }

    #[test]
    fn projected_settings_search_mirrors_window_controls_without_moving_body() {
        use crate::settings_ui::{SettingsHeader, settings_detail_shell};
        const SEARCH: ComponentId = ComponentId(7);
        const BODY: ComponentId = ComponentId(8);
        let header = SettingsHeader::new(ComponentId(2), ComponentId(3))
            .with_breadcrumb(
                ComponentId(4),
                None,
                ComponentId(5),
                Content::new(ComponentId(6), TextContent::label("General")),
            )
            .with_search(ComponentId(9), SEARCH, "Search settings")
            .build();
        let detail = LocalContainer::new(
            "detail",
            settings_detail_shell(
                ComponentId(1),
                header,
                Content::new(BODY, TextContent::new("Body")),
            ),
        )
        .unwrap()
        .window_header(ComponentId(1))
        .content_padding(16.);
        let mut host = AppWindow::from_containers(
            vec![detail.into()],
            crate::PresentationOptions::new("detail"),
        )
        .unwrap()
        .into_host(false);
        assert!(host.mount_columns());
        host.layout.container_window_boundary = Some(48.);
        let mut mock = MockEventWindow::new(Rect::new(0., 0., 900., 540.));
        for inset in [Some(19.), Some(23.), None] {
            mock.control_inset = inset;
            mock.draw_host(&mut host).unwrap();
            let panel = &mut host.panel_mgr.panels[0];
            let body = panel.content_frame();
            let mut field = Rect::default();
            panel.local.as_mut().unwrap().with_host(&mut |h| {
                field = h.get(SEARCH).unwrap().frame();
                assert_eq!(h.get(BODY).unwrap().frame(), body);
            });
            assert_eq!(body.max_x(), 884.);
            // Fractional search-slot widths can round by one f32 step at the window edge.
            let expected = mock.whole.max_x() - inset.unwrap_or(32.);
            assert!((field.max_x() - expected).abs() <= f32::EPSILON * mock.whole.size.width);
            assert!(
                host.panel_contains_point(0, Point::new(field.max_x() - 2., field.min_y() + 14.))
            );
        }
    }

    #[test]
    fn window_header_preserves_local_search_owner_and_blank_window_drag() {
        const SEARCH: ComponentId = ComponentId(2);
        let commands = Rc::new(RefCell::new(Vec::new()));
        let dispatched = commands.clone();
        let nav = LocalContainer::new(
            "nav",
            Content::new(ComponentId(1), TextContent::new("Pages")),
        )
        .unwrap()
        .toolbar_items(vec![
            LocalToolbarItem::button(10, "Previous"),
            LocalToolbarItem::button(11, "Next"),
        ])
        .retain_button(10, "detail")
        .retain_button(11, "detail")
        .on_toolbar_action(move |_, action| {
            dispatched.borrow_mut().push(action.id);
            Ok(())
        });
        let detail = LocalContainer::new(
            "detail",
            Content::new(
                ComponentId(1),
                crate::WindowHeaderContent::new(
                    Content::new(
                        ComponentId(3),
                        StackContent::horizontal(
                            12.,
                            vec![
                                Content::new(ComponentId(4), TextContent::label("Page")),
                                Content::new(SEARCH, {
                                    let mut field =
                                        TextFieldContent::inline("Find settings", "", 12.);
                                    field.set_placeholder(Some("Search".to_owned()));
                                    field
                                }),
                            ],
                        )
                        .with_flexible_child(SEARCH),
                    ),
                    Content::new(ComponentId(5), TextContent::new("Body")),
                ),
            ),
        )
        .unwrap()
        .window_header(ComponentId(1))
        .search_entry(SEARCH)
        .content_padding(16.);
        let mut host = AppWindow::from_containers(
            vec![nav.into(), detail.into()],
            crate::PresentationOptions::new("detail").nav_bar("nav"),
        )
        .unwrap()
        .into_host(false);
        assert!(host.mount_columns());
        let mock = MockEventWindow::new(Rect::new(0., 0., 660., 540.));
        host.layout.container_window_boundary = Some(48.);
        let mut mount = None;
        for collapsed in [false, true] {
            if collapsed {
                host.toggle_visibility(0).unwrap();
            }
            // The inline placeholder is intentionally hidden during editing.
            host.panel_mgr.panels[1]
                .local
                .as_mut()
                .unwrap()
                .with_host(&mut |h| {
                    h.focus(None, false);
                });
            mock.draw_host(&mut host).unwrap();
            let ax = mock.accessibility_publication().unwrap();
            let fields: Vec<_> = ax
                .nodes()
                .iter()
                .filter(|n| n.label == "Find settings")
                .collect();
            assert_eq!(fields.len(), 1);
            assert_eq!(ax.owner(fields[0].key), Some(ContentAccessibilityOwner(2)));
            let center = ax_center(fields[0].frame);
            assert!(center.y < 48. && host.panel_contains_point(1, center));
            let panel = &mut host.panel_mgr.panels[1];
            let body = panel.content_frame();
            let mut title = Rect::default();
            let mut field = Rect::default();
            panel.local.as_mut().unwrap().with_host(&mut |h| {
                let identity = h.get(SEARCH).unwrap().mount_identity();
                assert_eq!(*mount.get_or_insert(identity), identity);
                title = h.get(ComponentId(4)).unwrap().frame();
                field = h.get(SEARCH).unwrap().frame();
                assert_eq!(h.get(ComponentId(5)).unwrap().frame(), body);
            });
            // AX and input geometry can be correct even if the toolbar's opaque
            // ground later covers both the breadcrumb and the placeholder.
            let scenes = mock.last_scenes.borrow();
            let paint = scenes.last().unwrap().primitives();
            for frame in [title, field] {
                use tekes_ui_scene::Primitive;
                let (index, origin) = paint
                    .iter()
                    .enumerate()
                    .find_map(|(index, op)| {
                        let Primitive::Glyphs(run) = op else {
                            return None;
                        };
                        run.glyphs
                            .iter()
                            .find(|g| frame.contains(g.origin))
                            .map(|g| (index, g.origin))
                    })
                    .expect("header must emit visible text");
                let covers_text = |op: &Primitive| {
                    matches!(op,
                    Primitive::Quad(q) | Primitive::KeyedQuad { quad: q, .. }
                        if q.fill.a == 1. && q.rect.contains(origin))
                };
                assert!(
                    paint[..index].iter().any(covers_text),
                    "missing toolbar ground"
                );
                assert!(
                    !paint[index + 1..].iter().any(covers_text),
                    "header text obscured by a later layer"
                );
            }
            drop(scenes);
            let blank = title.center();
            assert!(!host.panel_contains_point(1, blank));
            assert!(host.toolbar_chrome_at(blank));
            let header = host.panel_mgr.panels[1]
                .local
                .as_ref()
                .unwrap()
                .header_frames
                .unwrap()[0];
            assert!(
                host.panel_mgr
                    .panels
                    .iter()
                    .flat_map(|p| p.mounted_toolbar.occupied_frames())
                    .all(|r| r.intersection(&header).is_none_or(|hit| hit.is_empty()))
            );
            let click = |host: &mut Host, point: Point| {
                for kind in [
                    MouseEventKind::Down {
                        button: MouseButton::Left,
                        click_count: 1,
                    },
                    MouseEventKind::Up {
                        button: MouseButton::Left,
                        click_count: 1,
                    },
                ] {
                    host.handle_non_settings_event(mouse_event(kind, point.x, point.y), &mock)
                        .unwrap();
                }
            };
            if collapsed {
                for name in ["Previous", "Next"] {
                    let publication = mock.accessibility_publication().unwrap();
                    let mut buttons = publication.nodes().iter().filter(|node| node.label == name);
                    let point = ax_center(
                        buttons
                            .next()
                            .expect("missing retained navigation button")
                            .frame,
                    );
                    assert!(buttons.next().is_none(), "duplicated {name}");
                    assert!(!header.contains(point));
                    assert!(
                        point.x < header.min_x(),
                        "retained nav_bar command {name} must stay to the LEFT of WindowHeaderContent ({point:?} vs {header:?})"
                    );
                    assert!(host.toolbar_target_at(point).is_some());
                    click(&mut host, point);
                }
                assert_eq!(commands.borrow().as_slice(), &[10, 11]);
            }
            click(&mut host, center);
            assert_eq!(host.layout.focused, 1);
            assert!(mock.text_input_state.borrow().is_some());
        }
        assert!(host.focus_registered_search().unwrap());
        mock.draw_host(&mut host).unwrap();
        host.handle_non_settings_event(
            Event::TextPreedit {
                text: "ni".into(),
                selection: 2..2,
                clauses: vec![],
                replacement: None,
            },
            &mock,
        )
        .unwrap();
        mock.draw_host(&mut host).unwrap();
        assert_eq!(
            mock.text_input_state.borrow().as_ref().unwrap().marked,
            Some(0..2)
        );
        host.handle_non_settings_event(
            Event::TextCommit {
                text: "你".into(),
                replacement: None,
            },
            &mock,
        )
        .unwrap();
        assert_eq!(mock.text_input_state.borrow().as_ref().unwrap().text, "你");
    }

    #[test]
    fn issue_529_collapsed_navbar_retained_capsule_and_buttons_stay_leading_left_of_window_header()
    {
        use crate::{LocalToolbarButton, LocalToolbarGroup};
        const SEARCH: ComponentId = ComponentId(2);

        for width in [660.0_f32, 460.0_f32] {
            for use_capsule in [false, true] {
                let commands = Rc::new(RefCell::new(Vec::new()));
                let dispatched = commands.clone();
                let mut nav = LocalContainer::new(
                    "nav",
                    Content::new(ComponentId(1), TextContent::new("Sidebar")),
                )
                .unwrap();
                nav = if use_capsule {
                    nav.toolbar_items(vec![LocalToolbarItem::Group(
                        LocalToolbarGroup::new(
                            100,
                            vec![
                                LocalToolbarItem::Button(
                                    LocalToolbarButton::new(10, "<")
                                        .icon("tekes-back")
                                        .tooltip("Back"),
                                ),
                                LocalToolbarItem::Button(
                                    LocalToolbarButton::new(11, ">")
                                        .icon("tekes-forward")
                                        .tooltip("Forward"),
                                ),
                            ],
                        )
                        .divided(true),
                    )])
                    .retain_button(100, "detail")
                } else {
                    nav.toolbar_items(vec![
                        LocalToolbarItem::Button(
                            LocalToolbarButton::new(10, "<")
                                .icon("tekes-back")
                                .tooltip("Back"),
                        ),
                        LocalToolbarItem::Button(
                            LocalToolbarButton::new(11, ">")
                                .icon("tekes-forward")
                                .tooltip("Forward"),
                        ),
                    ])
                    .retain_button(10, "detail")
                    .retain_button(11, "detail")
                }
                .on_toolbar_action(move |_, action| {
                    dispatched.borrow_mut().push(action.id);
                    Ok(())
                });
                let detail = LocalContainer::new(
                    "detail",
                    Content::new(
                        ComponentId(1),
                        crate::WindowHeaderContent::new(
                            Content::new(
                                ComponentId(3),
                                StackContent::horizontal(
                                    12.,
                                    vec![
                                        Content::new(ComponentId(4), TextContent::label("General")),
                                        Content::new(SEARCH, {
                                            let mut field = TextFieldContent::inline(
                                                "Search settings",
                                                "",
                                                12.,
                                            );
                                            field.set_placeholder(Some("Search settings".into()));
                                            field
                                        }),
                                    ],
                                )
                                .with_flexible_child(SEARCH),
                            ),
                            Content::new(ComponentId(5), TextContent::new("Settings Body")),
                        ),
                    ),
                )
                .unwrap()
                .window_header(ComponentId(1))
                .search_entry(SEARCH)
                .content_padding(16.);
                let mut host = AppWindow::from_containers(
                    vec![nav.into(), detail.into()],
                    crate::PresentationOptions::new("detail").nav_bar("nav"),
                )
                .unwrap()
                .into_host(false);
                assert!(host.mount_columns());
                let mock = MockEventWindow::new(Rect::new(0., 0., width, 540.));
                host.layout.container_window_boundary = Some(48.);

                // 1. Expanded: Back & Forward are to the LEFT of detail's WindowHeaderContent.
                mock.draw_host(&mut host).unwrap();
                let expanded_header = host.panel_mgr.panels[1]
                    .local
                    .as_ref()
                    .unwrap()
                    .header_frames
                    .unwrap()[0];
                let expanded_ax = mock.accessibility_publication().unwrap();
                let expanded_back = expanded_ax
                    .nodes()
                    .iter()
                    .find(|n| n.label == "<")
                    .expect("expanded Back button")
                    .frame;
                let expanded_fwd = expanded_ax
                    .nodes()
                    .iter()
                    .find(|n| n.label == ">")
                    .expect("expanded Forward button")
                    .frame;
                assert!(
                    expanded_back.origin.x + expanded_back.size.width
                        <= expanded_header.min_x() as f64 + 1.0
                        && expanded_fwd.origin.x + expanded_fwd.size.width
                            <= expanded_header.min_x() as f64 + 1.0,
                    "expanded nav buttons must sit left of WindowHeaderContent"
                );

                // 2. Collapse sidebar: Back & Forward stay anchored immediately right of Show NavBar,
                // strictly to the LEFT of WindowHeaderContent and Search settings!
                host.toggle_visibility(0).unwrap();
                mock.draw_host(&mut host).unwrap();
                let collapsed_header = host.panel_mgr.panels[1]
                    .local
                    .as_ref()
                    .unwrap()
                    .header_frames
                    .unwrap()[0];
                let collapsed_ax = mock.accessibility_publication().unwrap();
                let toggle = collapsed_ax
                    .nodes()
                    .iter()
                    .find(|n| n.label == "Show NavBar")
                    .expect("Show NavBar toggle")
                    .frame;
                let back = collapsed_ax
                    .nodes()
                    .iter()
                    .find(|n| n.label == "<")
                    .expect("retained Back button")
                    .frame;
                let fwd = collapsed_ax
                    .nodes()
                    .iter()
                    .find(|n| n.label == ">")
                    .expect("retained Forward button")
                    .frame;
                let search = collapsed_ax
                    .nodes()
                    .iter()
                    .find(|n| n.label == "Search settings")
                    .expect("Search settings field")
                    .frame;

                assert!(
                    back.origin.x >= toggle.origin.x + toggle.size.width - 0.5,
                    "retained Back ({back:?}) must sit immediately right of sidebar toggle ({toggle:?})"
                );
                assert!(
                    fwd.origin.x >= back.origin.x + back.size.width - 0.5,
                    "retained Forward ({fwd:?}) must follow Back ({back:?})"
                );
                assert!(
                    fwd.origin.x + fwd.size.width <= collapsed_header.min_x() as f64 + 0.5,
                    "retained Back/Forward ({fwd:?}) must stay LEFT of WindowHeaderContent ({collapsed_header:?}), never at trailing edge (width={width}, capsule={use_capsule})"
                );
                assert!(
                    fwd.origin.x + fwd.size.width <= search.origin.x + 0.5,
                    "retained navigation controls must stay left of Search settings ({search:?})"
                );

                // Verify declarations carry Navigation placement in WINDOW_BUSINESS.
                let decls = host.presentation_toolbar_declarations();
                let nav_decls: Vec<_> = decls[1]
                    .iter()
                    .filter(|d| {
                        matches!(
                            d.source,
                            crate::window_toolbar::Source::Panel { index: 0, .. }
                        )
                    })
                    .collect();
                assert!(!nav_decls.is_empty());
                assert!(
                    nav_decls.iter().all(|d| {
                        d.placement == tekes_ui_controls::composition::ToolbarPlacement::Navigation
                    }),
                    "retained nav_bar declarations must keep ToolbarPlacement::Navigation"
                );

                // Click retained Back & Forward buttons and verify command dispatch.
                for rect in [back, fwd] {
                    let pt = ax_center(rect);
                    for kind in [
                        MouseEventKind::Down {
                            button: MouseButton::Left,
                            click_count: 1,
                        },
                        MouseEventKind::Up {
                            button: MouseButton::Left,
                            click_count: 1,
                        },
                    ] {
                        host.handle_non_settings_event(mouse_event(kind, pt.x, pt.y), &mock)
                            .unwrap();
                    }
                }
                assert_eq!(commands.borrow().as_slice(), &[10, 11]);
            }
        }
    }

    #[test]
    fn content_zoom_scales_both_panel_editors_and_hit_testing_but_not_navigation() {
        const FIELD: ComponentId = ComponentId(5400);
        let editor = |id| {
            LocalContainer::new(
                id,
                Content::new(FIELD, TextFieldContent::new("Editor", "MMMMMM")),
            )
            .unwrap()
            .into()
        };
        let mut host = AppWindow::from_containers(
            vec![editor("nav"), editor("main"), editor("extra")],
            crate::PresentationOptions::new("main")
                .nav_bar("nav")
                .others(crate::OthersOptions::new(vec!["extra".into()])),
        )
        .unwrap()
        .into_host(false);
        assert!(host.mount_columns());
        let mock = MockEventWindow::new(Rect::new(0., 0., 1200., 500.));
        let font_sizes = |host: &mut Host| {
            let mut sizes = Vec::new();
            for panel in &mut host.panel_mgr.panels {
                panel.local.as_mut().unwrap().with_host(&mut |h| {
                    let field = h.text_surface(FIELD).unwrap();
                    sizes.push(field.paragraph().unwrap().fonts[0].size);
                });
            }
            sizes
        };
        host.set_type_scale(1.25);
        mock.draw_host(&mut host).unwrap();
        let base = font_sizes(&mut host);
        assert_eq!(base, vec![base[0]; 3]);
        host.set_content_zoom(2.);
        mock.draw_host(&mut host).unwrap();
        let zoomed = vec![base[0], base[0] * 2., base[0] * 2.];
        assert_eq!(font_sizes(&mut host), zoomed);
        assert_eq!(host.text.type_scale(), 1.25);

        // The third insertion point at double size would hit the end at base size.
        let mut point = Point::default();
        host.panel_mgr.panels[1]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                let field = h.text_surface(FIELD).unwrap();
                let origin = field.origin();
                point = field.caret_doc(3).offset(origin.x, origin.y).center();
            });
        host.handle_non_settings_event(
            mouse_event(
                MouseEventKind::Down {
                    button: MouseButton::Left,
                    click_count: 1,
                },
                point.x,
                point.y,
            ),
            &mock,
        )
        .unwrap();
        assert_eq!(
            mock.text_input_state.borrow().as_ref().unwrap().caret_index,
            3
        );
        host.handle_non_settings_event(
            Event::TextCommit {
                text: "A".into(),
                replacement: None,
            },
            &mock,
        )
        .unwrap();
        assert_eq!(
            mock.text_input_state.borrow().as_ref().unwrap().text,
            "MMMAMMM"
        );
        assert_eq!(font_sizes(&mut host), zoomed);
        host.set_content_zoom(1.);
        mock.draw_host(&mut host).unwrap();
        assert_eq!(font_sizes(&mut host), base);
    }

    #[test]
    fn local_text_preedit_and_mouse_down_publish_text_input_state_synchronously_before_redraw() {
        const FIELD_ID: ComponentId = ComponentId(5401);

        let panel = LocalContainer::new(
            "editor",
            Content::new(FIELD_ID, TextFieldContent::new("Editor", "hello")),
        )
        .unwrap();
        let mut host = AppWindow::from_columns(vec![panel.into()])
            .unwrap()
            .into_host(false);
        assert!(host.mount_columns());
        let mock = MockEventWindow::new(Rect::new(0., 0., 400., 200.));
        mock.draw_host(&mut host).unwrap();
        assert!(mock.text_input_state.borrow().is_none());

        let mut field_center = Point::default();
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                field_center = h
                    .text_surface(FIELD_ID)
                    .unwrap()
                    .visible_frame()
                    .unwrap()
                    .center();
            });
        let draws_before = mock.draw_calls.get();

        // 1. MouseDown focuses the TextField and publishes TextInputState synchronously before Event::Redraw.
        host.handle_non_settings_event(
            mouse_event(
                MouseEventKind::Down {
                    button: MouseButton::Left,
                    click_count: 1,
                },
                field_center.x,
                field_center.y,
            ),
            &mock,
        )
        .unwrap();
        assert_eq!(mock.draw_calls.get(), draws_before);
        assert!(mock.redraw_requests.get() > 0);
        let after_down = mock
            .text_input_state
            .borrow()
            .clone()
            .expect("MouseDown must publish TextInputState before Redraw");
        assert_eq!(after_down.text, "hello");
        assert!(after_down.marked.is_none());
        assert!(!after_down.carets.is_empty());

        // 2. Event::TextPreedit updates text, marked, selection, and caret rects synchronously before Event::Redraw.
        host.handle_non_settings_event(
            Event::TextPreedit {
                text: "nihao".into(),
                selection: 5..5,
                clauses: std::iter::once(0..5).collect(),
                replacement: None,
            },
            &mock,
        )
        .unwrap();
        assert_eq!(mock.draw_calls.get(), draws_before);
        let after_preedit = mock
            .text_input_state
            .borrow()
            .clone()
            .expect("TextPreedit must publish TextInputState before Redraw");
        assert_eq!(after_preedit.text, "hellonihao");
        assert_eq!(after_preedit.marked, Some(5..10));
        assert_eq!(after_preedit.selection, 10..10);
        assert!(after_preedit.caret_origin.x > after_down.caret_origin.x);
        assert!(after_preedit.carets.iter().any(|(i, _, _)| *i == 10));

        // 3. Event::TextCommit updates TextInputState synchronously before Event::Redraw.
        host.handle_non_settings_event(
            Event::TextCommit {
                text: "你好".into(),
                replacement: None,
            },
            &mock,
        )
        .unwrap();
        assert_eq!(mock.draw_calls.get(), draws_before);
        let after_commit = mock
            .text_input_state
            .borrow()
            .clone()
            .expect("TextCommit must publish TextInputState before Redraw");
        assert_eq!(after_commit.text, "hello你好");
        assert!(after_commit.marked.is_none());
        assert_eq!(after_commit.selection, 7..7);
    }

    #[test]
    fn caret_blink_and_clean_redraw_use_repaint_current_without_remeasure_or_coretext_misses() {
        #[derive(Debug)]
        struct CountingProbe {
            measures: Rc<Cell<usize>>,
            arranges: Rc<Cell<usize>>,
            child: Content,
        }
        impl Component for CountingProbe {
            fn children(&self) -> &[Content] {
                std::slice::from_ref(&self.child)
            }
            fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
                None
            }
            fn measure(&mut self, t: &mut dyn ButtonTextRenderer, a: Size) -> MeasuredChild {
                self.measures.set(self.measures.get() + 1);
                self.child.measure(t, a)
            }
            fn arrange(&mut self, t: &mut dyn ButtonTextRenderer, f: Rect, c: Rect) {
                self.arranges.set(self.arranges.get() + 1);
                self.child.arrange(t, f, c);
            }
            fn paint(
                &mut self,
                s: &mut Scene,
                t: &mut dyn ButtonTextRenderer,
                _: Rect,
                _: Rect,
                theme: ContentTheme,
            ) {
                self.child.paint(s, t, theme);
            }
            fn semantics(&self) -> ContentSemantics {
                ContentSemantics::new(ContentRole::Group, "Probe")
            }
        }

        const FIELD_ID: ComponentId = ComponentId(5501);
        let measures = Rc::new(Cell::new(0));
        let arranges = Rc::new(Cell::new(0));
        let panel_a = LocalContainer::new(
            "editor",
            Content::new(FIELD_ID, TextFieldContent::new("Editor", "")),
        )
        .unwrap();
        let panel_b = LocalContainer::new(
            "static",
            Content::new(
                ComponentId(5502),
                CountingProbe {
                    measures: measures.clone(),
                    arranges: arranges.clone(),
                    child: Content::new(ComponentId(5503), TextContent::new("Static panel label")),
                },
            ),
        )
        .unwrap();

        let mut host = AppWindow::from_columns(vec![panel_a.into(), panel_b.into()])
            .unwrap()
            .into_host(false);
        assert!(host.mount_columns());
        host.text.0.paragraph_diagnostic =
            Some(tekes_ui_macos_bridge::coretext_host::ParagraphLayoutDiagnostic::default());

        let mock = MockEventWindow::new(Rect::new(0., 0., 700., 300.));
        mock.draw_host(&mut host).unwrap();
        host.layout.focused = 0;
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                assert!(h.focus(Some(FIELD_ID), true));
            });
        mock.draw_host(&mut host).unwrap();

        let m_after_first = measures.get();
        let a_after_first = arranges.get();
        assert!(m_after_first > 0);
        assert!(a_after_first > 0);
        let scenes_caret_on = mock.last_scenes.borrow().clone();

        // Trigger CaretBlink -> Redraw: must toggle caret_visible, hit repaint_current (0 re-measures/re-arranges),
        // and incur 0 CoreText misses.
        assert!(host.text.0.caret_visible);
        host.handle_non_settings_event(Event::CaretBlink, &mock)
            .unwrap();
        assert!(!host.text.0.caret_visible);
        host.handle_non_settings_event(Event::Redraw, &mock)
            .unwrap();

        assert_eq!(measures.get(), m_after_first);
        assert_eq!(arranges.get(), a_after_first);
        assert_eq!(
            host.text.paragraph_layout_diagnostic().unwrap().misses,
            0,
            "CaretBlink redraw must incur 0 CoreText misses"
        );
        let scenes_caret_off = mock.last_scenes.borrow().clone();
        assert_ne!(
            scenes_caret_on[0], scenes_caret_off[0],
            "caret blink must visually update editor scene"
        );
        assert_eq!(
            scenes_caret_on[1], scenes_caret_off[1],
            "unchanged sibling panel must produce identical scene via repaint_current"
        );

        // Changing body size falls back cleanly to full render() and updates layout.
        let baseline = tekes_ui_tokens::proposal::TextRole::UiBody.style().size;
        assert!(host.text.set_body_size(baseline + 4.));
        host.handle_non_settings_event(Event::Redraw, &mock)
            .unwrap();
        assert!(measures.get() > m_after_first);
        assert!(arranges.get() > a_after_first);
    }

    #[test]
    fn panel_cached_ax_snapshot_reuses_and_invalidates_on_mutations() {
        use crate::{AppWindow, LocalContainer, OthersOptions, PresentationOptions};
        use tekes_ui_controls::composition::{
            ComponentId, Content, DialogContent, StackContent, TextContent, TextFieldContent,
        };
        use tekes_ui_macos_bridge::content_accessibility::ContentAccessibilitySnapshot;

        const TEXT_ID: ComponentId = ComponentId(101);
        const BTN_ID: ComponentId = ComponentId(102);
        const MODAL_ID: ComponentId = ComponentId(104);
        const MODAL_HDR: ComponentId = ComponentId(105);
        const MODAL_BODY: ComponentId = ComponentId(106);
        const MODAL_FTR: ComponentId = ComponentId(107);

        let root = Content::new(
            ComponentId(100),
            StackContent::vertical(
                4.,
                vec![
                    Content::new(TEXT_ID, TextContent::new("Initial")),
                    Content::new(BTN_ID, TextFieldContent::new("Action", "")),
                    Content::new(
                        MODAL_ID,
                        DialogContent::new(
                            "Confirm",
                            Content::new(MODAL_HDR, TextContent::new("Header")),
                            Content::new(MODAL_BODY, TextContent::new("Dialog Body")),
                            Content::new(MODAL_FTR, TextContent::new("OK")),
                        ),
                    ),
                ],
            ),
        );
        let panel = LocalContainer::new("main", root).unwrap();
        let pres = PresentationOptions::new("main").others(OthersOptions::new(Vec::new()));
        let mut h = AppWindow::from_containers(vec![panel.into()], pres)
            .unwrap()
            .into_host(false);
        h.mount_initial_containers();

        let mock = MockEventWindow::new(Rect::new(0., 0., 640., 400.));
        mock.draw_host(&mut h).unwrap();

        let capture_snap = |host: &mut Host| -> ContentAccessibilitySnapshot {
            let _ = host.content_accessibility_publication(true).unwrap();
            host.panel_mgr.panels[0]
                .cached_ax_snapshot
                .as_ref()
                .expect("panel cached_ax_snapshot populated")
                .1
                .clone()
        };

        // 1. Repeated unchanged query reuses the exact same live Arc snapshot.
        let s0 = capture_snap(&mut h);
        assert!(s0.nodes().iter().any(|n| n.label == "Initial"));
        let s1 = capture_snap(&mut h);
        assert!(
            std::ptr::eq(s1.nodes().as_ptr(), s0.nodes().as_ptr()),
            "unchanged AX query must reuse cached snapshot"
        );

        // 2. Content edit invalidates cache and publishes updated text semantics.
        h.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |ch| {
                ch.get_mut(TEXT_ID)
                    .unwrap()
                    .component_mut::<TextContent>()
                    .unwrap()
                    .set_text("Updated");
            });
        mock.draw_host(&mut h).unwrap();
        let s2 = capture_snap(&mut h);
        assert!(!std::ptr::eq(s2.nodes().as_ptr(), s0.nodes().as_ptr()));
        assert!(s2.nodes().iter().any(|n| n.label == "Updated"));
        assert!(!s2.nodes().iter().any(|n| n.label == "Initial"));

        // 3. Viewport resize invalidates cache and updates published node geometry.
        let width_before = s2
            .nodes()
            .iter()
            .find(|n| n.label == "Action")
            .unwrap()
            .frame
            .size
            .width;
        let resized = MockEventWindow::new(Rect::new(0., 0., 800., 500.));
        resized.draw_host(&mut h).unwrap();
        let s3 = capture_snap(&mut h);
        assert!(!std::ptr::eq(s3.nodes().as_ptr(), s2.nodes().as_ptr()));
        let width_after = s3
            .nodes()
            .iter()
            .find(|n| n.label == "Action")
            .unwrap()
            .frame
            .size
            .width;
        assert!(
            width_after > width_before,
            "resize must update published geometry ({width_before} -> {width_after})"
        );

        // 4. Focus change genuinely flips focus and updates published `focused` state.
        let was_focused = s3
            .nodes()
            .iter()
            .find(|n| n.label == "Action")
            .unwrap()
            .focused;
        assert!(!was_focused, "Action field must start unfocused");
        h.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |ch| {
                assert!(ch.focused() != Some(BTN_ID));
                assert!(
                    ch.focus(Some(BTN_ID), true),
                    "focusable field must accept focus"
                );
                assert_eq!(ch.focused(), Some(BTN_ID));
            });
        resized.draw_host(&mut h).unwrap();
        let s4 = capture_snap(&mut h);
        assert!(!std::ptr::eq(s4.nodes().as_ptr(), s3.nodes().as_ptr()));
        assert!(
            s4.nodes()
                .iter()
                .find(|n| n.label == "Action")
                .unwrap()
                .focused,
            "focus change must publish focused=true on Action field"
        );

        // 5. Modal/overlay toggle invalidates cache and isolates modal semantics.
        h.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |ch| {
                ch.show_dialog(MODAL_ID).unwrap();
            });
        resized.draw_host(&mut h).unwrap();
        let s5 = capture_snap(&mut h);
        assert!(!std::ptr::eq(s5.nodes().as_ptr(), s4.nodes().as_ptr()));
        assert!(s5.nodes().iter().any(|n| n.label == "Dialog Body"));
        assert!(!s5.nodes().iter().any(|n| n.label == "Updated"));

        // Keep all snapshots alive through the end so pointer inequality never relies on freed memory.
        drop((s0, s1, s2, s3, s4, s5));
    }
}
