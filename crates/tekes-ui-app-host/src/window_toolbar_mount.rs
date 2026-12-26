//! Native-window adapter: declaration data in, original invocations out.
use super::*;
use crate::window_toolbar::{Contents, Declaration, Source};
use tekes_ui_controls::composition::{
    ToolbarButtonDeclaration as ButtonDecl, ToolbarGroupOverflow as Overflow,
    ToolbarPlacement as Placement, ToolbarRegion,
};
#[derive(Clone, Copy, Debug)]
pub(super) struct ToolbarBand {
    pub y: f32,
    pub height: f32,
    pub native_leading: f32,
}
pub(super) struct ToolbarMountState {
    pub(super) toolbar_index: usize,
    pub(super) toolbar_hover_index: Option<usize>,
    pub(super) toolbar_ax: Vec<(
        tekes_ui_platform_macos::AccessibilityKey,
        usize,
        tekes_ui_controls::composition::ToolbarAccessibilityTarget,
    )>,
    pub(super) toolbar_ax_next: u64,
    pub(super) toolbar_focus: Option<ToolbarTarget>,
    pub(super) toolbar_focus_control: Option<ComponentId>,
    pub(super) toolbar_focus_visible: bool,
    pub(super) toolbar_focus_lease: Option<(u64, crate::window_toolbar::Source)>,
    pub(super) presentation_sync_cache: Option<u64>,
    pub(super) presentation_measure_count: u64,
    #[cfg(test)]
    pub(super) toolbar_miss_event_count: u64,
}
impl ToolbarMountState {
    pub(super) fn new() -> Self {
        Self {
            toolbar_index: 0,
            toolbar_hover_index: None,
            toolbar_ax: Vec::new(),
            toolbar_ax_next: 1 << 63,
            toolbar_focus: None,
            toolbar_focus_control: None,
            toolbar_focus_visible: false,
            toolbar_focus_lease: None,
            presentation_sync_cache: None,
            presentation_measure_count: 0,
            #[cfg(test)]
            toolbar_miss_event_count: 0,
        }
    }
}
impl Host {
    pub(super) fn sync_toolbar<W: super::HostEventWindow>(
        &mut self,
        w: &W,
        whole: Rect,
        frames: &[Rect],
        band: ToolbarBand,
        title: String,
    ) -> Result<()> {
        if self.layout.presentation.is_some() {
            return self.sync_container_toolbars(
                w.is_active(),
                whole,
                band,
                w.titlebar_safe_area().0 as f32,
            );
        }
        self.sync_local_toolbars()?;
        let include_icons = self.renderer.is_some();
        let ToolbarBand {
            y,
            height: row,
            native_leading: safe,
        } = band;
        let center_slot = usize::from(frames.len() >= 2);
        let center = self.layout.order[center_slot];
        let mut declarations = vec![];
        let mut add = |id, region: ComponentId, placement, order, contents, source| {
            declarations.push(Declaration {
                id: ComponentId(id),
                region,
                placement,
                order,
                contents,
                source,
                preserves_focus: false,
            })
        };
        for (side, on, slot, icon, collapsed, label) in [
            (
                0,
                self.layout.leading_visible,
                ComponentId(91020),
                "tekes-side-bar",
                "tekes-side-bar-collapsed",
                "leading",
            ),
            (
                1,
                self.layout.trailing_visible,
                ComponentId(91021),
                "tekes-side-panel",
                "tekes-side-panel-collapsed",
                "trailing",
            ),
        ]
        .into_iter()
        .take(if frames.len() == 3 {
            2
        } else if frames.len() == 2 {
            1
        } else {
            0
        }) {
            let icon = if on { icon } else { collapsed };
            let hint = format!("{} {label} panel", if on { "Hide" } else { "Show" });
            add(
                92000 + side as u64 * 10,
                slot,
                if side == 0 {
                    Placement::Navigation
                } else {
                    Placement::PrimaryAction
                },
                0,
                Contents::TemplateCommands(
                    vec![ButtonDecl {
                        id: 0x5601 + side as u64,
                        icon: None,
                        text: hint.clone(),
                        hint: Some(hint),
                        enabled: true,
                    }],
                    Overflow::Together,
                    vec![(0x5601 + side as u64, icon.to_owned())],
                ),
                Source::Visibility(side),
            );
        }
        let open = self.navigation_confirmed();
        if let Some(nav) = &self.nav_mgr.navigation
            && let Some(source) = nav.toolbar_source()
        {
            let mut buttons = vec![];
            let mut templates = vec![];
            for action in &nav.actions {
                if let Some(name) = &action.icon {
                    templates.push((action.command.id, name.clone()));
                }
                buttons.push(ButtonDecl {
                    id: action.command.id,
                    icon: None,
                    text: action
                        .accessible_name
                        .clone()
                        .unwrap_or_else(|| action.command.title.clone()),
                    hint: action.tooltip.clone(),
                    enabled: open && action.command.enabled,
                });
            }
            add(
                92100,
                ComponentId(91020),
                Placement::Navigation,
                10,
                Contents::TemplateCommands(buttons, Overflow::Together, templates),
                Source::Navigation(source),
            );
        }
        // TextContent remains an original single-line toolbar descendant.
        add(
            92200,
            ComponentId(91000 + center as u64),
            Placement::Navigation,
            20,
            Contents::Title(title),
            Source::Title,
        );
        if let Some(state) = &self.settings_mgr.settings {
            let state = state.borrow();
            if let Some(source) = &state.toolbar_source {
                let mut buttons = vec![];
                let mut templates = vec![];
                for action in state.toolbar_actions() {
                    if let Some(name) = &action.icon {
                        templates.push((action.command.id, name.clone()));
                    }
                    buttons.push(ButtonDecl {
                        id: action.command.id,
                        icon: None,
                        text: action.accessible_name.unwrap_or(action.command.title),
                        hint: action.tooltip,
                        enabled: action.command.enabled,
                    });
                }
                add(
                    92300,
                    ComponentId(91000 + center as u64),
                    Placement::SecondaryAction,
                    0,
                    Contents::TemplateCommands(buttons, Overflow::Together, templates),
                    Source::Undo(source.clone()),
                );
            }
        }
        for (slot, frame) in frames.iter().enumerate().take(self.layout.order.len()) {
            let index = self.layout.order[slot];
            if frame.size.width <= 0. || !self.panel_mgr.panels[index].has_toolbar_items() {
                continue;
            }
            if self.panel_mgr.panels[index].local.is_some()
                && !self.panel_mgr.panels[index].local_toolbar.is_empty()
            {
                let budget = match self.panel_mgr.panels[index].options.toolbar_host {
                    crate::ContainerToolbarHost::Window => Some((whole.size.width - safe).max(0.)),
                    crate::ContainerToolbarHost::Container { .. } => self.panel_mgr.panels[index]
                        .geometry
                        .toolbar
                        .map(|frame| frame.size.width),
                };
                self.emit_legacy_local_panel_declarations(
                    index,
                    slot,
                    self.panel_input_open(index),
                    include_icons,
                    budget,
                    &mut declarations,
                );
                continue;
            }
            let panel_open = self.panel_input_open(index);
            let p = &self.panel_mgr.panels[index];
            for secondary in [false, true] {
                let buttons: Vec<_> = p
                    .toolbar
                    .iter()
                    .filter(|a| p.options.secondary_commands.contains(&a.id) == secondary)
                    .map(|a| ButtonDecl {
                        id: a.id,
                        icon: None,
                        text: a.title.clone(),
                        hint: Some(a.title.clone()),
                        enabled: panel_open
                            && !self.layout.sidebar_motion.needs_frame()
                            && p.failed.is_none()
                            && a.enabled
                            && (!a.geometry_dependent || p.frame_viewport == p.viewport),
                    })
                    .collect();
                if buttons.is_empty() {
                    continue;
                }
                let preserves_focus = p
                    .options
                    .focus_switch_command
                    .is_some_and(|cmd| buttons.iter().any(|b| b.id == cmd));
                declarations.push(Declaration {
                    id: ComponentId(
                        92400 + index as u64 * 10 + if secondary { 8_000_000 } else { 0 },
                    ),
                    region: ComponentId(91000 + slot as u64),
                    placement: if secondary {
                        Placement::SecondaryAction
                    } else {
                        Placement::PrimaryAction
                    },
                    order: 10,
                    contents: Contents::Commands(
                        buttons,
                        if secondary {
                            Overflow::Menu
                        } else {
                            Overflow::Split
                        },
                    ),
                    source: Source::Panel {
                        instance: p.instance,
                        index,
                        module: p.module_id.clone(),
                        pid: p.pid,
                        generation: p.toolbar_generation,
                    },
                    preserves_focus,
                });
            }
        }
        self.remember_toolbar_focus(None);
        // Containers own the shared Toolbar instances. Window contributes only
        // placement and authenticated command sources to the selected container.
        let visible = |index: usize| {
            self.layout
                .order
                .iter()
                .position(|&i| i == index)
                .is_some_and(|slot| frames[slot].size.width > 0.)
        };
        let mut owned = vec![Vec::new(); self.panel_mgr.panels.len()];
        for mut declaration in declarations {
            let (owner, region) = match &declaration.source {
                Source::Panel { index, .. } | Source::PanelOverflow { index, .. }
                    if visible(*index) =>
                {
                    match self.panel_mgr.panels[*index].options.toolbar_host {
                        crate::ContainerToolbarHost::Window => (center, ComponentId(u64::MAX - 18)),
                        crate::ContainerToolbarHost::Container { .. } => {
                            (*index, ComponentId(91000 + *index as u64))
                        }
                    }
                }
                Source::Panel { .. } | Source::PanelOverflow { .. } => continue,
                _ => (center, ComponentId(u64::MAX - 18)),
            };
            declaration.region = region;
            owned[owner].push(declaration);
        }
        for (index, panel) in self.panel_mgr.panels.iter_mut().enumerate() {
            let mut regions = Vec::new();
            // Settings syncs its native-top toolbar before publishing panel
            // bounds. The current allocation, not last draw's bounds, owns it.
            let frame = self
                .layout
                .order
                .iter()
                .position(|&owner| owner == index)
                .map(|slot| frames[slot])
                .unwrap_or_default();
            if frame.size.width > 0. {
                if let Some(frame) = panel.geometry.toolbar {
                    let mut region = ToolbarRegion::new(ComponentId(91000 + index as u64), frame);
                    if matches!(
                        panel.options.toolbar_host,
                        crate::ContainerToolbarHost::Container {
                            position: crate::ContainerToolbarPosition::Leading
                                | crate::ContainerToolbarPosition::Trailing
                        }
                    ) {
                        region.axis = Axis::Vertical;
                    }
                    regions.push(region);
                }
                if index == center {
                    let mut region = ToolbarRegion::new(
                        ComponentId(u64::MAX - 18),
                        Rect::new(whole.min_x(), y, whole.size.width, row),
                    );
                    region.native_safe_area.left = safe;
                    regions.push(region);
                }
            }
            panel
                .mounted_toolbar
                .sync(whole, regions, std::mem::take(&mut owned[index]))?;
            panel.mounted_toolbar.host.set_window_active(w.is_active());
        }
        Ok(())
    }
    fn dispatch_panel_toolbar_action(
        &mut self,
        index: usize,
        action: crate::LocalToolbarAction,
    ) -> Result<()> {
        let mut focus_before = None;
        if let Some(local) = &mut self.panel_mgr.panels[index].local {
            local.with_host(&mut |h| focus_before = h.focused());
        }
        self.panel_mgr.panels[index].toolbar_action(action)?;
        let mut focus_after = None;
        if let Some(local) = &mut self.panel_mgr.panels[index].local {
            local.with_host(&mut |h| focus_after = h.focused());
        }
        if focus_after.is_some() && focus_after != focus_before {
            self.layout.focused = index;
            for (other, panel) in self.panel_mgr.panels.iter_mut().enumerate() {
                if other != index
                    && let Some(local) = &mut panel.local
                {
                    local.cancel();
                }
            }
            self.set_toolbar_focus(None, false);
        }
        Ok(())
    }
    pub(super) fn drain_toolbar_commands(&mut self) -> Result<()> {
        for invocation in self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .drain_commands()
        {
            if invocation.window
                != self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                    .mounted_toolbar
                    .window
            {
                continue;
            }
            host_diag!(
                "TOOLBAR_INVOCATION window={} command={} input={:?} source={:?}",
                invocation.window,
                invocation.command,
                invocation.input,
                invocation.source
            );
            let mut exchanged = false;
            let result = match invocation.source {
                Source::Visibility(side) => self.toggle_visibility(side),
                Source::Views => {
                    if let Some(tekes_ui_controls::composition::ContentActionPayload::MenuSelection(selection)) = invocation.payload
                        && let Some([value]) = selection.value_path()
                        && self.layout.views_menu.as_ref().is_some_and(|menu| menu.entries.iter().any(|entry| {
                            matches!(entry, tekes_ui_controls::composition::MenuEntry::Item { value: id, disabled: false, .. } if id == value)
                        }))
                    {
                        self.layout.views_command = Some(tekes_ui_platform_macos::CommandId(value.parse()?));
                    }
                    Ok(())
                }
                Source::Navigation(source) => {
                    if self.prepare_settings_item_navigation() {
                        self.nav_mgr
                            .navigation
                            .as_mut()
                            .map_or(Ok(()), |nav| nav.invoke(&source, invocation.command))
                    } else {
                        Ok(())
                    }
                }
                Source::WorkspaceSwitch { focus, other } => self
                    .switch_workspace_focus(focus, other)
                    .map(|changed| exchanged = changed),
                Source::Title => Err(anyhow::anyhow!("title has no command binding")),
                Source::Expand {
                    container,
                    expanded,
                } => self
                    .toggle_others_expansion(&container, expanded)
                    .map(|changed| exchanged = changed),
                Source::Undo(source) => self.settings_mgr.settings.as_ref().map_or(Ok(()), |s| {
                    s.borrow_mut().undo_action(invocation.command, &source)
                }),
                Source::Panel {
                    instance,
                    index,
                    module,
                    pid,
                    generation,
                } => {
                    if !self.panel_input_open(index) {
                        Ok(())
                    } else if let Some(p) = self.panel_mgr.panels.get(index)
                        && p.instance == instance
                        && p.module_id == module
                        && p.pid == pid
                        && p.toolbar_generation == generation
                    {
                        if self.layout.presentation.is_some()
                            && p.options.focus_switch_command == Some(invocation.command)
                            && !matches!(
                                invocation.payload,
                                Some(
                                    tekes_ui_controls::composition::ContentActionPayload::MenuSelection(
                                        _
                                    )
                                )
                            )
                        {
                            self.switch_container_focus(index)
                                .map(|changed| exchanged = changed)
                        } else {
                            self.dispatch_panel_toolbar_action(
                                index,
                                crate::LocalToolbarAction {
                                    id: invocation.command,
                                    source: invocation.input,
                                    payload: Some(invocation.payload.unwrap_or(
                                        tekes_ui_controls::composition::ContentActionPayload::ToolbarCommand(
                                            invocation.command,
                                        ),
                                    )),
                                },
                            )
                        }
                    } else {
                        Ok(())
                    }
                }
                Source::PanelOverflow {
                    instance,
                    index,
                    module,
                    pid,
                    generation,
                } => {
                    if !self.panel_input_open(index) {
                        Ok(())
                    } else if let Some(p) = self.panel_mgr.panels.get(index)
                        && p.instance == instance
                        && p.module_id == module
                        && p.pid == pid
                        && p.toolbar_generation == generation
                    {
                        if let Some(
                            tekes_ui_controls::composition::ContentActionPayload::MenuSelection(
                                selection,
                            ),
                        ) = invocation.payload
                            && let Some(tag) = selection
                                .value_path()
                                .and_then(|path| path.first())
                                .map(String::as_str)
                        {
                            let (selection, tag) = if tag.starts_with("group:")
                                && let Some(unwrapped) = selection.strip_value_prefix(tag)
                                && let Some(inner_tag) = unwrapped
                                    .value_path()
                                    .and_then(|path| path.first())
                                    .map(String::as_str)
                            {
                                let inner_tag = inner_tag.to_owned();
                                (unwrapped, inner_tag)
                            } else {
                                (selection.clone(), tag.to_owned())
                            };
                            let tag = tag.as_str();
                            if let Some(raw) = tag.strip_prefix("cmd:")
                                && let Ok(id) = raw.parse::<u64>()
                            {
                                if self.layout.presentation.is_some()
                                    && p.options.focus_switch_command == Some(id)
                                {
                                    self.switch_container_focus(index)
                                        .map(|changed| exchanged = changed)
                                } else {
                                    self.dispatch_panel_toolbar_action(
                                        index,
                                        crate::LocalToolbarAction {
                                            id,
                                            source: invocation.input,
                                            payload: Some(
                                                tekes_ui_controls::composition::ContentActionPayload::ToolbarCommand(id),
                                            ),
                                        },
                                    )
                                }
                            } else if let Some(raw) = tag.strip_prefix("menu:")
                                && let Ok(id) = raw.parse::<u64>()
                                && let Some(stripped) = selection.strip_value_prefix(tag)
                            {
                                self.dispatch_panel_toolbar_action(
                                    index,
                                    crate::LocalToolbarAction {
                                        id,
                                        source: invocation.input,
                                        payload: Some(
                                            tekes_ui_controls::composition::ContentActionPayload::MenuSelection(stripped),
                                        ),
                                    },
                                )
                            } else {
                                Ok(())
                            }
                        } else {
                            Ok(())
                        }
                    } else {
                        Ok(())
                    }
                }
            };
            if let Err(error) = result {
                host_diag!("TOOLBAR_COMMAND_REJECTED {error:#}");
            }
            // A completed presentation change revokes remaining old-position
            // actions already drained in this input batch, as well as capture.
            if exchanged {
                break;
            }
        }
        Ok(())
    }
    /// Single shared event entry before any body fallback. Existing body/splitter
    /// captures keep their original owner, including when crossing toolbar chrome.
    pub(super) fn route_toolbar_event<W: super::HostEventWindow>(
        &mut self,
        event: &Event,
        w: &W,
    ) -> Result<bool> {
        if matches!(event, Event::Focus(false) | Event::CloseRequested) {
            self.clear_toolbar_hover();
        }
        if self.panel_mgr.panels.is_empty() {
            return Ok(false);
        }
        if matches!(
            event,
            Event::Key(_)
                | Event::TextKey(_)
                | Event::TextCommit { .. }
                | Event::TextPreedit { .. }
                | Event::TextUnmark
                | Event::TextCommand(_)
        ) && let Some(index) = self
            .panel_mgr
            .panels
            .iter()
            .position(|p| p.mounted_toolbar.host.content_host().focused().is_some())
        {
            self.toolbar_mgr.toolbar_index = index;
        }
        if let Event::Key(key) = event {
            let input = toolbar_key(key.clone());
            if matches!(input.key, Some(ControlKey::Tab { .. }))
                && (input.modifiers.command || input.modifiers.control || input.modifiers.alt)
            {
                return Ok(false);
            }
        }
        if let Event::Accessibility { target, action } = event {
            if w.accessibility_publication()
                .and_then(|p| p.owner(*target))
                .is_none_or(|owner| {
                    owner.0 < Self::toolbar_accessibility_owner(0)
                        || owner.0 >= Self::toolbar_accessibility_owner(self.panel_mgr.panels.len())
                })
            {
                return Ok(false);
            }
            let before = self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .host
                .content_host()
                .focused();
            let handled =
                self.toolbar_accessibility_action(w.is_active(), *target, action.clone())?;
            if handled
                && self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                    .mounted_toolbar
                    .host
                    .content_host()
                    .focused()
                    != before
                && self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                    .mounted_toolbar
                    .host
                    .content_host()
                    .focused()
                    .is_some()
            {
                for p in &mut self.panel_mgr.panels {
                    if let Some(local) = &mut p.local {
                        local.with_host(&mut |h| h.cancel());
                    }
                }
            }
            return Ok(handled
                || self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                    .mounted_toolbar
                    .modal()
                || self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                    .mounted_toolbar
                    .host
                    .semantics()
                    .is_empty());
        }
        if !self.settings_mgr.is_settings_window
            && self.open_toolbar().is_none()
            && !self.switcher_overlay_active()
            && self.local_overlay_panel().is_some()
            && matches!(
                event,
                Event::Mouse(_)
                    | Event::Scroll(_)
                    | Event::Key(_)
                    | Event::TextKey(_)
                    | Event::TextCommit { .. }
                    | Event::TextPreedit { .. }
                    | Event::TextUnmark
                    | Event::TextCommand(_)
            )
        {
            return Ok(false);
        }
        let body_capture = self.layout.drag_split.is_some()
            || self.layout.pressed.is_some()
            || self.settings_mgr.settings_pointer.is_some();
        if body_capture
            && matches!(event,Event::Mouse(m) if matches!(m.kind,MouseEventKind::Dragged{..}|MouseEventKind::Up{..}))
        {
            return Ok(false);
        }
        // An original body control owns its complete key/IME sequence, even
        // when it is not a text editor (for example a Settings MenuButton).
        // Settings plain Tab first visits its existing cross-scope coordinator.
        let settings_tab = self.settings_mgr.is_settings_window
            && matches!(event, Event::Key(key)
                if key.kind == KeyEventKind::Down && key.key_code == 48
                    && !key.modifiers.command && !key.modifiers.control
                    && !key.modifiers.alt);
        if Self::is_key_or_text_event(event) && self.local_overlay_yields_chrome_key() {
            return Ok(false);
        }
        if self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .content_host()
            .focused()
            .is_none()
            && !self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .modal()
            && !settings_tab
            && Self::is_key_or_text_event(event)
        {
            let mut body_focus = false;
            for panel in &mut self.panel_mgr.panels {
                if let Some(local) = &mut panel.local {
                    local.with_host(&mut |h| {
                        body_focus |= h.focused().is_some() || h.input_overlay_owner().is_some();
                    });
                }
            }
            if body_focus {
                return Ok(false);
            }
        }
        let Some(input) = native_toolbar_event(event) else {
            return Ok(false);
        };
        let previous_focus = self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .content_host()
            .focused();
        let blocked = if let Event::Key(key) = event {
            self.toolbar_key_input(toolbar_key(key.clone()))?
        } else if let Some(owner) = self.open_toolbar().or_else(|| {
            if let Event::Mouse(mouse) = event {
                self.toolbar_target_at(Point::new(mouse.position.x as f32, mouse.position.y as f32))
            } else {
                self.actual_toolbar_owner()
            }
        }) {
            !self.dispatch_toolbar(owner, &input)?
        } else {
            self.update_toolbar_hover(None, &input)?;
            let passive_hover = matches!(
                event,
                Event::Mouse(mouse)
                    if matches!(
                        mouse.kind,
                        MouseEventKind::Moved | MouseEventKind::Entered | MouseEventKind::Exited
                    )
            );
            let toolbar_host = self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .host
                .content_host();
            let skip_unhit_toolbar = passive_hover
                && toolbar_host.pointer_capture().is_none()
                && !toolbar_host.has_hovered_pointer()
                && !toolbar_host.has_visual_changes()
                && toolbar_host.input_overlay_owner().is_none();
            if skip_unhit_toolbar {
                false
            } else {
                #[cfg(test)]
                if passive_hover {
                    self.toolbar_mgr.toolbar_miss_event_count += 1;
                }
                self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                    .mounted_toolbar
                    .host
                    .event_with_text(&input, &mut self.text)
                    .map_err(|e| anyhow::anyhow!("toolbar input: {e:?}"))?;
                self.drain_toolbar_commands()?;
                !self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                    .mounted_toolbar
                    .host
                    .event_bubbled()
            }
        };
        if self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .content_host()
            .focused()
            .is_some()
        {
            self.blur_other_toolbars(self.toolbar_mgr.toolbar_index);
        }
        if blocked
            && self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .host
                .content_host()
                .focused()
                .is_some()
            && self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .host
                .content_host()
                .focused()
                != previous_focus
        {
            for p in &mut self.panel_mgr.panels {
                if let Some(local) = &mut p.local {
                    local.with_host(&mut |host| {
                        host.cancel();
                    });
                }
            }
        }
        if !blocked && matches!(event,Event::Mouse(m) if matches!(m.kind,MouseEventKind::Down{..}))
        {
            self.set_toolbar_focus(None, false);
        }
        let focus_changed = self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .content_host()
            .focused()
            != previous_focus;
        let pointer_down = matches!(event, Event::Mouse(mouse) if matches!(mouse.kind, MouseEventKind::Down { .. }));
        self.remember_toolbar_focus(if blocked && pointer_down {
            Some(false)
        } else if focus_changed {
            Some(true)
        } else {
            None
        });
        Ok(blocked)
    }
}
pub(super) fn native_toolbar_event(event: &Event) -> Option<ContentEvent> {
    Some(match event {
        Event::Mouse(m) => toolbar_pointer(*m),
        Event::Scroll(s) => ContentEvent::Scroll {
            position: Point::new(s.position.x as f32, s.position.y as f32),
            delta: Point::new(-s.delta.x as f32, -s.delta.y as f32),
            precise: s.precise,
            begin: matches!(s.phase, tekes_ui_platform_macos::ScrollPhase::Began),
            end: matches!(
                s.phase,
                tekes_ui_platform_macos::ScrollPhase::Ended
                    | tekes_ui_platform_macos::ScrollPhase::Cancelled
            ),
            momentum: s.momentum_phase != tekes_ui_platform_macos::ScrollPhase::None,
            time: s.timestamp,
        },
        Event::Key(k) => ContentEvent::KeyInput(toolbar_key(k.clone())),
        Event::TextCommit { text, replacement } => ContentEvent::Commit {
            text: text.clone(),
            replacement: replacement.clone(),
        },
        Event::TextPreedit {
            text,
            selection,
            clauses,
            replacement,
        } => ContentEvent::Preedit {
            text: text.clone(),
            selection: selection.clone(),
            clauses: clauses.clone(),
            replacement: replacement.clone(),
        },
        Event::TextKey(marker) => match marker.clone() {
            tekes_ui_platform_macos::TextKeyEvent::Started(context) => ContentEvent::TextKeyStart {
                id: context.id,
                key: toolbar_key(context.key),
                composing: context.composing_at_start,
            },
            tekes_ui_platform_macos::TextKeyEvent::Finished {
                context,
                disposition,
                ..
            } => ContentEvent::TextKeyEnd {
                id: context.id,
                input_context_consumed: disposition
                    == tekes_ui_platform_macos::TextKeyDisposition::InputContextConsumed,
            },
        },
        Event::TextUnmark => ContentEvent::Unmark,
        Event::TextCommand(command) => {
            ContentEvent::TextCommand(tekes_ui_macos_bridge::translate_text_command(*command))
        }
        _ => return None,
    })
}

impl Host {
    pub(super) fn toolbar_group(target: ToolbarTarget) -> ComponentId {
        ComponentId(match target {
            ToolbarTarget::Visibility(side) => 92000 + side as u64 * 10,
            ToolbarTarget::Navigation => 92100,
            ToolbarTarget::Contribution { group, .. } => return group,
            ToolbarTarget::Panel(index) | ToolbarTarget::Retained { owner: index, .. } => {
                92400 + index as u64 * 10
            }
        })
    }
    pub(super) fn toolbar_control(target: ToolbarTarget) -> ComponentId {
        ComponentId(Self::toolbar_group(target).0 + 1)
    }
    pub(super) fn toolbar_accessibility_owner(index: usize) -> u64 {
        (1 << 32) + index as u64
    }
    pub(super) fn toolbar_container(&self, target: ToolbarTarget) -> Option<usize> {
        let group = Self::toolbar_group(target);
        if let ToolbarTarget::Retained { presenter, .. }
        | ToolbarTarget::Contribution { presenter, .. } = target
        {
            return self
                .panel_mgr
                .panels
                .get(presenter)
                .filter(|panel| panel.mounted_toolbar.source(group).is_some())
                .map(|_| presenter);
        }
        self.panel_mgr
            .panels
            .iter()
            .position(|p| p.mounted_toolbar.source(group).is_some())
    }
    pub(super) fn select_toolbar_container(&mut self, index: usize) {
        self.toolbar_mgr.toolbar_index = index;
    }
    pub(super) fn blur_other_toolbars(&mut self, index: usize) {
        for (other, panel) in self.panel_mgr.panels.iter_mut().enumerate() {
            if other != index
                && panel
                    .mounted_toolbar
                    .host
                    .content_host()
                    .focused()
                    .is_some()
            {
                panel.mounted_toolbar.host.blur();
            }
        }
    }
    pub(super) fn toolbar_groups(&self) -> Vec<ToolbarTarget> {
        if self.layout.presentation.is_some() {
            let mut groups = Vec::new();
            for (presenter, panel) in self.panel_mgr.panels.iter().enumerate() {
                for (group, source) in panel.mounted_toolbar.contributions() {
                    let target = match source {
                        Source::Panel { index, .. }
                            if group != Self::toolbar_group(ToolbarTarget::Panel(*index)) =>
                        {
                            Some(ToolbarTarget::Contribution { presenter, group })
                        }
                        Source::Panel { index, .. } if *index == presenter => {
                            Some(ToolbarTarget::Panel(*index))
                        }
                        Source::Panel { index, .. } => Some(ToolbarTarget::Retained {
                            owner: *index,
                            presenter,
                        }),
                        Source::PanelOverflow { .. }
                        | Source::Views
                        | Source::Expand { .. }
                        | Source::WorkspaceSwitch { .. } => {
                            Some(ToolbarTarget::Contribution { presenter, group })
                        }
                        Source::Navigation(_) => Some(ToolbarTarget::Navigation),
                        Source::Visibility(side) => Some(ToolbarTarget::Visibility(*side)),
                        _ => None,
                    };
                    if let Some(target) = target
                        && !groups.contains(&target)
                    {
                        groups.push(target);
                    }
                }
            }
            groups.sort_by(|a, b| {
                let position = |target: ToolbarTarget| {
                    self.toolbar_container(target)
                        .and_then(|index| {
                            self.panel_mgr.panels[index]
                                .mounted_toolbar
                                .host
                                .content_host()
                                .get(Self::toolbar_group(target))
                        })
                        .map_or(Point::default(), |content| content.frame().origin)
                };
                let a = position(*a);
                let b = position(*b);
                a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x))
            });
            return groups;
        }
        let mut groups = Vec::new();
        if self.layout.presentation.is_none() && self.panel_mgr.panels.len() >= 2 {
            groups.push(ToolbarTarget::Visibility(0));
        }
        if self.nav_mgr.navigation.is_some() {
            groups.push(ToolbarTarget::Navigation);
        }
        groups.extend(
            self.layout
                .order
                .iter()
                .filter(|&&i| i < self.panel_mgr.panels.len())
                .map(|&i| ToolbarTarget::Panel(i)),
        );
        for (presenter, panel) in self.panel_mgr.panels.iter().enumerate() {
            for (group, source) in panel.mounted_toolbar.contributions() {
                match source {
                    Source::Panel { index, .. }
                        if group != Self::toolbar_group(ToolbarTarget::Panel(*index)) =>
                    {
                        groups.push(ToolbarTarget::Contribution { presenter, group });
                    }
                    Source::PanelOverflow { .. } => {
                        groups.push(ToolbarTarget::Contribution { presenter, group });
                    }
                    _ => {}
                }
            }
        }
        if self.layout.presentation.is_none() && self.panel_mgr.panels.len() == 3 {
            groups.push(ToolbarTarget::Visibility(1));
        }
        groups
    }
    fn toolbar_group_focusable_controls(
        &self,
        presenter: usize,
        group: ComponentId,
    ) -> Vec<ComponentId> {
        let Some(host) = self
            .panel_mgr
            .panels
            .get(presenter)
            .map(|panel| panel.mounted_toolbar.host.content_host())
        else {
            return Vec::new();
        };
        let Some(group_node) = host.get(group) else {
            return Vec::new();
        };
        let Some(children) = group_node
            .component::<tekes_ui_controls::composition::ToolbarGroup>()
            .map(|group| group.children.as_slice())
        else {
            return Vec::new();
        };
        children
            .iter()
            .filter(|child| {
                child
                    .component::<ToolbarControl>()
                    .is_some_and(tekes_ui_controls::composition::Component::focusable)
                    || child
                        .component::<tekes_ui_controls::composition::MenuContent>()
                        .is_some_and(tekes_ui_controls::composition::Component::focusable)
                    || child
                        .component::<tekes_ui_controls::composition::Button>()
                        .is_some_and(tekes_ui_controls::composition::Component::focusable)
            })
            .map(|child| child.id())
            .collect()
    }
    pub(super) fn actual_toolbar_owner(&self) -> Option<ToolbarTarget> {
        let panel = self.panel_mgr.panels.get(self.toolbar_mgr.toolbar_index)?;
        let focused = panel.mounted_toolbar.host.content_host().focused()?;
        let group = panel
            .mounted_toolbar
            .group_for_descendant(focused)
            .unwrap_or_else(|| ComponentId(focused.0.saturating_sub(1)));
        self.toolbar_groups().into_iter().find(|&owner| {
            self.toolbar_container(owner) == Some(self.toolbar_mgr.toolbar_index)
                && Self::toolbar_group(owner) == group
        })
    }
    pub(super) fn remember_toolbar_focus(&mut self, visible: Option<bool>) {
        let Some(owner) = self.actual_toolbar_owner() else {
            if self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .host
                .content_host()
                .focused()
                .is_some()
            {
                // Another actual shared group (e.g. config Undo) now owns focus.
                // Old Panel return intent must not steal it on the next draw.
                self.toolbar_mgr.toolbar_focus = None;
                self.toolbar_mgr.toolbar_focus_control = None;
                self.toolbar_mgr.toolbar_focus_lease = None;
            }
            return;
        };
        let host = self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .content_host();
        let focused = host
            .focused()
            .unwrap_or_else(|| Self::toolbar_control(owner));
        let Some(mount) = host.semantic_mount(focused) else {
            return;
        };
        let Some(source) = self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .source(Self::toolbar_group(owner))
            .cloned()
        else {
            return;
        };
        self.toolbar_mgr.toolbar_focus = Some(owner);
        self.toolbar_mgr.toolbar_focus_control = Some(focused);
        self.toolbar_mgr.toolbar_focus_lease = Some((mount, source));
        if let Some(visible) = visible {
            self.toolbar_mgr.toolbar_focus_visible = visible;
        }
    }
    fn original_panel_binding(&self, target: ToolbarTarget) -> Option<(usize, usize)> {
        let presenter = self.toolbar_container(target)?;
        let index = self.panel_mgr.panels[presenter]
            .mounted_toolbar
            .source(Self::toolbar_group(target))?
            .panel_index()?;
        Some((index, presenter))
    }
    fn toolbar_control_visible(&self, target: ToolbarTarget) -> bool {
        self.toolbar_container(target)
            .and_then(|index| {
                self.panel_mgr.panels[index]
                    .mounted_toolbar
                    .host
                    .content_host()
                    .get(Self::toolbar_group(target))
            })
            .is_some_and(|group| {
                group
                    .component::<tekes_ui_controls::composition::ToolbarGroup>()
                    .is_some_and(|group| {
                        group.children.iter().any(|node| {
                            node.frame().size.width > 0.
                                && node.frame().size.height > 0.
                                && node.visible().is_some_and(|clip| {
                                    clip.size.width > 0. && clip.size.height > 0.
                                })
                        })
                    })
            })
    }
    pub(super) fn toolbar_available(&self, target: ToolbarTarget) -> bool {
        if self.layout.presentation.is_some()
            || matches!(target, ToolbarTarget::Contribution { .. })
        {
            if let Some((owner, _)) = self.original_panel_binding(target) {
                return self.panel_mgr.panels[owner].failed.is_none()
                    && self.toolbar_control_visible(target)
                    && self.panel_input_open(owner);
            }
            return match target {
                ToolbarTarget::Contribution { presenter, group } => {
                    self.panel_mgr.panels.get(presenter).is_some_and(|panel| {
                        panel.mounted_toolbar.source(group).is_some()
                            && self.toolbar_control_visible(target)
                    })
                }
                ToolbarTarget::Navigation => self.navigation_confirmed(),
                ToolbarTarget::Visibility(side) => {
                    self.layout.presentation.as_ref().is_some_and(|state| {
                        if side == 0 {
                            state.nav_bar_id().is_some()
                        } else {
                            state.others().is_some()
                        }
                    }) && !self.navigation_in_flight()
                }
                _ => false,
            };
        }
        match target {
            ToolbarTarget::Contribution { .. } => false,
            ToolbarTarget::Visibility(side) => {
                self.panel_mgr.panels.len() == 3 || self.panel_mgr.panels.len() == 2 && side == 0
            }
            ToolbarTarget::Navigation => self.navigation_confirmed(),
            ToolbarTarget::Panel(i) | ToolbarTarget::Retained { owner: i, .. } => {
                self.panel_mgr.panels.get(i).is_some_and(|p| {
                    p.bounds.size.width > 0.
                        && !self.layout.sidebar_motion.needs_frame()
                        && (self.panel_mgr.panels.len() < 2
                            || (i != self.layout.order[0] || self.layout.leading_visible)
                                && (self.panel_mgr.panels.len() != 3
                                    || i != self.layout.order[2]
                                    || self.layout.trailing_visible))
                        && self.panel_input_open(i)
                })
            }
        }
    }
    pub(super) fn toolbar_temporarily_blocked(&self, target: ToolbarTarget) -> bool {
        let navigating = self.navigation_in_flight();
        if self.layout.presentation.is_some()
            || matches!(target, ToolbarTarget::Contribution { .. })
        {
            return self
                .original_panel_binding(target)
                .is_some_and(|(owner, _)| {
                    let panel = &self.panel_mgr.panels[owner];
                    panel.failed.is_none()
                        && self.toolbar_control_visible(target)
                        && ((navigating && self.is_navigation_target_panel(owner))
                            || panel.frame_viewport != panel.viewport)
                });
        }
        match target {
            ToolbarTarget::Navigation => navigating,
            ToolbarTarget::Panel(i) | ToolbarTarget::Retained { owner: i, .. } => {
                self.panel_mgr.panels.get(i).is_some_and(|p| {
                    ((navigating && self.is_navigation_target_panel(i))
                        || self.layout.sidebar_motion.needs_frame()
                        || p.frame_viewport != p.viewport)
                        && p.failed.is_none()
                        && p.bounds.size.width > 0.
                        && (self.panel_mgr.panels.len() < 2
                            || (i != self.layout.order[0] || self.layout.leading_visible)
                                && (self.panel_mgr.panels.len() != 3
                                    || i != self.layout.order[2]
                                    || self.layout.trailing_visible))
                })
            }
            ToolbarTarget::Visibility(_) | ToolbarTarget::Contribution { .. } => false,
        }
    }
    pub(super) fn toolbar_focus_targets(&self) -> Vec<ToolbarTarget> {
        self.toolbar_groups()
            .into_iter()
            .filter(|&owner| {
                self.toolbar_available(owner)
                    && self.toolbar_container(owner).is_some_and(|index| {
                        !self
                            .toolbar_group_focusable_controls(index, Self::toolbar_group(owner))
                            .is_empty()
                    })
            })
            .collect()
    }
    pub(super) fn set_toolbar_focus(&mut self, target: Option<ToolbarTarget>, visible: bool) {
        self.set_toolbar_focus_at(target, None, visible);
    }
    fn set_toolbar_focus_at(
        &mut self,
        target: Option<ToolbarTarget>,
        control: Option<ComponentId>,
        visible: bool,
    ) {
        let target = target.filter(|t| self.toolbar_focus_targets().contains(t));
        let Some(owner) = target else {
            for panel in &mut self.panel_mgr.panels {
                panel.mounted_toolbar.host.blur();
            }
            self.toolbar_mgr.toolbar_focus = None;
            self.toolbar_mgr.toolbar_focus_control = None;
            self.toolbar_mgr.toolbar_focus_lease = None;
            self.toolbar_mgr.toolbar_focus_visible = false;
            return;
        };
        let Some(index) = self.toolbar_container(owner) else {
            return;
        };
        let controls = self.toolbar_group_focusable_controls(index, Self::toolbar_group(owner));
        let Some(control_id) = control
            .filter(|id| controls.contains(id))
            .or_else(|| controls.first().copied())
        else {
            return;
        };
        self.blur_other_toolbars(index);
        if let Some(tabs) = &mut self.layout.presentation_tabs {
            tabs.blur();
        }
        if let Some(grid) = &mut self.layout.presentation_creation_grid {
            grid.host.focus(None, false);
        }
        self.select_toolbar_container(index);
        let Some(target) = self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .semantics()
            .into_iter()
            .find(|n| n.node.id == control_id)
            .map(|n| n.target)
        else {
            return;
        };
        if self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .restore_focus(target, visible)
        {
            self.remember_toolbar_focus(Some(visible));
            if let Some((original, _)) = self.original_panel_binding(owner) {
                self.layout.focused = original;
            }
        }
    }
    pub(super) fn reconcile_toolbar_focus(&mut self, active: bool) {
        if !active {
            self.cancel_toolbar_input();
            return;
        }
        let Some(owner) = self.toolbar_mgr.toolbar_focus else {
            return;
        };
        let Some((mount, source)) = self.toolbar_mgr.toolbar_focus_lease.as_ref() else {
            return;
        };
        let control = self
            .toolbar_mgr
            .toolbar_focus_control
            .unwrap_or_else(|| Self::toolbar_control(owner));
        // Never renew a lease from a reused numeric ID or a replaced source.
        let same = self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .content_host()
            .semantic_mount(control)
            == Some(*mount)
            && self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .source(Self::toolbar_group(owner))
                == Some(source);
        if !same
            || (!self.toolbar_focus_targets().contains(&owner)
                && !self.toolbar_temporarily_blocked(owner))
        {
            self.set_toolbar_focus(None, false);
            return;
        }
        if !self.toolbar_focus_targets().contains(&owner) {
            self.cancel_toolbar_input();
            return;
        }
        if self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .content_host()
            .focused()
            .is_none()
        {
            self.set_toolbar_focus_at(
                Some(owner),
                Some(control),
                self.toolbar_mgr.toolbar_focus_visible,
            );
        }
    }
    pub(super) fn open_toolbar(&self) -> Option<ToolbarTarget> {
        self.panel_mgr
            .panels
            .iter()
            .enumerate()
            .find_map(|(index, panel)| {
                let owner = panel
                    .mounted_toolbar
                    .host
                    .content_host()
                    .input_overlay_owner()?
                    .0;
                let group = panel
                    .mounted_toolbar
                    .group_for_descendant(owner)
                    .or_else(|| owner.0.checked_sub(1).map(ComponentId))?;
                self.toolbar_groups()
                    .into_iter()
                    .find(|&target| {
                        self.toolbar_container(target) == Some(index)
                            && Self::toolbar_group(target) == group
                    })
                    .or_else(|| {
                        panel
                            .mounted_toolbar
                            .source(group)
                            .map(|_| ToolbarTarget::Contribution {
                                presenter: index,
                                group,
                            })
                    })
            })
    }
    fn clear_toolbar_hover(&mut self) {
        if let Some(index) = self.toolbar_mgr.toolbar_hover_index.take() {
            // A hover exit does not revoke the original keyboard focus owner.
            self.panel_mgr.panels[index]
                .mounted_toolbar
                .host
                .event(&ContentEvent::PointerMove(Point::new(f32::MIN, f32::MIN)));
        }
    }
    fn update_toolbar_hover(&mut self, target: Option<usize>, event: &ContentEvent) -> Result<()> {
        let hover = matches!(event, ContentEvent::Pointer(pointer)
            if pointer.button.is_none()
                && matches!(pointer.phase, PointerPhase::Move | PointerPhase::Enter | PointerPhase::Exit))
            || matches!(event, ContentEvent::PointerMove(_));
        if !hover
            || self.open_toolbar().is_some()
            || self.layout.pressed.is_some()
            || self.layout.drag_split.is_some()
            || self.settings_mgr.settings_pointer.is_some()
            || self.panel_mgr.panels.iter().any(|panel| {
                panel
                    .mounted_toolbar
                    .host
                    .content_host()
                    .pointer_capture()
                    .is_some()
            })
        {
            return Ok(());
        }
        if self.toolbar_mgr.toolbar_hover_index != target {
            if let Some(index) = self.toolbar_mgr.toolbar_hover_index.take() {
                // Container and keyboard routes are independent. Deliver the
                // real outside point only to the previous hover owner.
                self.panel_mgr.panels[index]
                    .mounted_toolbar
                    .host
                    .event_with_text(event, &mut self.text)
                    .map_err(|error| anyhow::anyhow!("toolbar hover leave: {error:?}"))?;
            }
            self.toolbar_mgr.toolbar_hover_index = target;
        }
        Ok(())
    }
    pub(super) fn cancel_toolbar_input(&mut self) {
        self.clear_toolbar_hover();
        self.remember_toolbar_focus(None);
        self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .event(&ContentEvent::Cancel);
    }
    pub(super) fn dispatch_toolbar(
        &mut self,
        owner: ToolbarTarget,
        event: &ContentEvent,
    ) -> Result<bool> {
        let available = self.toolbar_available(owner);
        let target = self.toolbar_container(owner).filter(|_| available);
        self.update_toolbar_hover(target, event)?;
        let Some(index) = target else {
            return Ok(true);
        };
        self.select_toolbar_container(index);
        let before = self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .content_host()
            .focused();
        self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .event_with_text(event, &mut self.text)
            .map_err(|e| anyhow::anyhow!("toolbar input: {e:?}"))?;
        let bubbles = self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .event_bubbled();
        self.drain_toolbar_commands()?;
        if self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .content_host()
            .focused()
            != before
        {
            self.remember_toolbar_focus(Some(!matches!(
                event,
                ContentEvent::Pointer(_)
                    | ContentEvent::PointerDown(_)
                    | ContentEvent::PointerUp(_)
            )));
        }
        Ok(bubbles)
    }
    pub(super) fn toolbar_key_input(&mut self, key: ContentKeyEvent) -> Result<bool> {
        if matches!(key.key, Some(ControlKey::Tab { .. }))
            && (key.modifiers.command || key.modifiers.control || key.modifiers.alt)
        {
            return Ok(false);
        }
        if let Some(consumed) = self.settings_tab_input(&key)? {
            return Ok(consumed);
        }
        if self.local_overlay_yields_chrome_key() {
            return Ok(false);
        }
        let header_focused = self
            .layout
            .presentation_tabs
            .as_ref()
            .is_some_and(|header| header.content_host().focused().is_some());
        let grid_focused = self
            .layout
            .presentation_creation_grid
            .as_ref()
            .is_some_and(|grid| grid.host.focused().is_some());
        if key.down
            && let Some(ControlKey::Tab { reverse }) = key.key
            && self.open_toolbar().is_none()
        {
            let targets = self.toolbar_focus_targets();
            if grid_focused {
                if self.presentation_creation_grid_input(&ContentEvent::KeyInput(key.clone()))? {
                    return Ok(true);
                }
                if let Some(grid) = &mut self.layout.presentation_creation_grid {
                    grid.host.focus(None, false);
                }
            }
            if header_focused {
                if self.presentation_tab_input(&ContentEvent::KeyInput(key.clone()))? {
                    return Ok(true);
                }
                // The header uses non-wrapping original ContentHost traversal.
                // Its boundary resumes the window's existing toolbar scope.
                if targets.is_empty() {
                    self.layout.presentation_tabs.as_mut().unwrap().blur();
                    return Ok(self.focus_navigation_recovery(reverse));
                }
                self.layout.presentation_tabs.as_mut().unwrap().blur();
                self.set_toolbar_focus(
                    if reverse {
                        targets.last()
                    } else {
                        targets.first()
                    }
                    .copied(),
                    true,
                );
                return Ok(self.actual_toolbar_owner().is_some());
            }
            let groups = self.toolbar_groups();
            let current = self
                .actual_toolbar_owner()
                .or(self.toolbar_mgr.toolbar_focus);
            let focused_control = self
                .panel_mgr
                .panels
                .get(self.toolbar_mgr.toolbar_index)
                .and_then(|panel| panel.mounted_toolbar.host.content_host().focused())
                .or(self.toolbar_mgr.toolbar_focus_control);
            if let Some(current_owner) = current
                && let Some(index) = self.toolbar_container(current_owner)
                && let controls =
                    self.toolbar_group_focusable_controls(index, Self::toolbar_group(current_owner))
                && controls.len() > 1
                && let Some(pos) =
                    focused_control.and_then(|id| controls.iter().position(|c| *c == id))
            {
                let sibling = if reverse {
                    pos.checked_sub(1)
                } else {
                    (pos + 1 < controls.len()).then_some(pos + 1)
                };
                if let Some(next_pos) = sibling {
                    self.set_toolbar_focus_at(Some(current_owner), Some(controls[next_pos]), true);
                    return Ok(self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                        .mounted_toolbar
                        .host
                        .content_host()
                        .focused()
                        == Some(controls[next_pos]));
                }
            }
            let crosses_header = self.layout.presentation_layout.tabs.is_some()
                && (if reverse {
                    current.is_none() || current == targets.first().copied()
                } else {
                    current.is_some() && current == targets.last().copied()
                });
            if crosses_header {
                self.set_toolbar_focus(None, false);
                if self.presentation_tab_input(&ContentEvent::KeyInput(key.clone()))? {
                    return Ok(true);
                }
            }
            let crosses_recovery = self.nav_mgr.recovery_surface.is_some()
                && (targets.is_empty()
                    || if reverse {
                        current.is_some() && current == targets.first().copied()
                    } else {
                        current.is_some() && current == targets.last().copied()
                    });
            if crosses_recovery {
                self.set_toolbar_focus(None, false);
                if self.focus_navigation_recovery(reverse) {
                    return Ok(true);
                }
            }
            let next = current
                .and_then(|current| groups.iter().position(|&target| target == current))
                .and_then(|index| {
                    (1..=groups.len())
                        .map(|step| {
                            groups[if reverse {
                                (index + groups.len() - step) % groups.len()
                            } else {
                                (index + step) % groups.len()
                            }]
                        })
                        .find(|target| targets.contains(target))
                })
                .or_else(|| {
                    if reverse {
                        targets.last().copied()
                    } else {
                        targets.first().copied()
                    }
                });
            let next_control = next.and_then(|owner| {
                let index = self.toolbar_container(owner)?;
                let controls =
                    self.toolbar_group_focusable_controls(index, Self::toolbar_group(owner));
                if reverse {
                    controls.last().copied()
                } else {
                    controls.first().copied()
                }
            });
            self.set_toolbar_focus_at(next, next_control, true);
            return Ok(next.is_some()
                && self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                    .mounted_toolbar
                    .host
                    .content_host()
                    .focused()
                    .is_some());
        }
        if grid_focused {
            return self.presentation_creation_grid_input(&ContentEvent::KeyInput(key));
        }
        if header_focused {
            return self.presentation_tab_input(&ContentEvent::KeyInput(key));
        }
        if key.down
            && matches!(key.key, Some(ControlKey::Left | ControlKey::Right))
            && self.open_toolbar().is_none()
            && let Some(owner) = self.actual_toolbar_owner()
            && let Some(index) = self.toolbar_container(owner)
            && let controls =
                self.toolbar_group_focusable_controls(index, Self::toolbar_group(owner))
            && controls.len() > 1
            && let Some(focused) = self.panel_mgr.panels[index]
                .mounted_toolbar
                .host
                .content_host()
                .focused()
            && let Some(pos) = controls.iter().position(|c| *c == focused)
        {
            let next_pos = if key.key == Some(ControlKey::Left) {
                (pos + controls.len() - 1) % controls.len()
            } else {
                (pos + 1) % controls.len()
            };
            self.set_toolbar_focus_at(Some(owner), Some(controls[next_pos]), true);
            return Ok(true);
        }
        if key.down
            && key.key == Some(ControlKey::Escape)
            && !self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .modal()
        {
            self.cancel_toolbar_input();
            self.reconcile_toolbar_focus(true);
            return Ok(!self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .host
                .event_bubbled());
        }
        let previous = self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .content_host()
            .focused();
        let traversal = key.down && matches!(key.key, Some(ControlKey::Tab { .. }));
        self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .event_with_text(&ContentEvent::KeyInput(key), &mut self.text)
            .map_err(|e| anyhow::anyhow!("toolbar key: {e:?}"))?;
        self.drain_toolbar_commands()?;
        self.remember_toolbar_focus(
            (traversal
                || self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                    .mounted_toolbar
                    .host
                    .content_host()
                    .focused()
                    != previous)
                .then_some(true),
        );
        Ok(!self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .event_bubbled())
    }
    pub(super) fn toolbar_target_at(&self, point: Point) -> Option<ToolbarTarget> {
        if let Some(owner) = self.open_toolbar() {
            return Some(owner);
        }
        self.toolbar_groups()
            .into_iter()
            .find(|&owner| {
                self.toolbar_available(owner)
                    && self.toolbar_container(owner).is_some_and(|index| {
                        self.panel_mgr.panels[index]
                            .mounted_toolbar
                            .host
                            .content_host()
                            .get(Self::toolbar_group(owner))
                            .is_some_and(|group| {
                                group
                                    .component::<tekes_ui_controls::composition::ToolbarGroup>()
                                    .is_some_and(|group| {
                                        group.children.iter().any(|n| {
                                            n.frame().contains(point)
                                                && n.visible()
                                                    .is_some_and(|clip| clip.contains(point))
                                        })
                                    })
                            })
                    })
            })
            .or_else(|| {
                // Service/configuration contributions belong to their actual mounted
                // container too; hit-test cached laid-out group child frames directly
                // instead of cloning host.semantics() on every miss.
                self.panel_mgr
                    .panels
                    .iter()
                    .enumerate()
                    .find_map(|(presenter, panel)| {
                        let content_host = panel.mounted_toolbar.host.content_host();
                        panel
                            .mounted_toolbar
                            .contributions()
                            .find_map(|(group, _)| {
                                let target = ToolbarTarget::Contribution { presenter, group };
                                if !self.toolbar_available(target) {
                                    return None;
                                }
                                let hit = content_host
                                    .get(group)
                                    .and_then(|node| {
                                        node.component::<tekes_ui_controls::composition::ToolbarGroup>()
                                    })
                                    .is_some_and(|group| {
                                        group.children.iter().any(|n| {
                                            n.frame().contains(point)
                                                && n.visible()
                                                    .is_some_and(|clip| clip.contains(point))
                                        })
                                    });
                                hit.then_some(target)
                            })
                    })
            })
    }
    #[cfg(test)]
    pub(super) fn panel_geometry(
        &mut self,
        index: usize,
        bounds: Rect,
        scale: f32,
        toolbar_height: f32,
        header_extra: f32,
    ) -> Result<()> {
        let geometry = window_container_geometry::ContainerGeometry::legacy(
            bounds,
            toolbar_height + header_extra,
        );
        self.panel_geometry_layout(index, bounds, scale, geometry)
    }
    pub(super) fn panel_geometry_layout(
        &mut self,
        index: usize,
        bounds: Rect,
        scale: f32,
        geometry: window_container_geometry::ContainerGeometry,
    ) -> Result<()> {
        let toolbar_index = self
            .toolbar_container(ToolbarTarget::Panel(index))
            .unwrap_or(index);
        let previous = self.panel_mgr.panels[index].viewport;
        self.panel_mgr.panels[index].geometry_with_layout(bounds, scale, geometry)?;
        if self.panel_mgr.panels[index].viewport != previous {
            let owner = ToolbarTarget::Panel(index);
            if self.panel_mgr.panels[toolbar_index]
                .mounted_toolbar
                .host
                .content_host()
                .get(Self::toolbar_control(owner))
                .and_then(|n| n.component::<ToolbarControl>())
                .is_some()
            {
                self.panel_mgr.panels[toolbar_index]
                    .mounted_toolbar
                    .host
                    .update_component::<ToolbarControl>(
                        Self::toolbar_group(owner),
                        Self::toolbar_control(owner),
                        |_| {},
                    )
                    .map_err(|e| anyhow::anyhow!("panel toolbar geometry revoke: {e:?}"))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use crate::{AppWindow, LocalContainer, toolbar_source::ComponentSource};
    use tekes_ui_controls::composition::{Content, TextContent, ToolbarPlacement, ToolbarRegion};
    fn mounted_contribution_fixture(
        service: bool,
    ) -> (Host, Declaration, std::rc::Rc<std::cell::Cell<usize>>) {
        let count = std::rc::Rc::new(std::cell::Cell::new(0));
        let original = count.clone();
        let owner = LocalContainer::new(
            "owner",
            Content::new(ComponentId(1), TextContent::new("Owner")),
        )
        .unwrap()
        .toolbar_host(crate::ContainerToolbarHost::Container {
            position: crate::ContainerToolbarPosition::Top,
        })
        .toolbar(vec![ToolbarItem {
            id: 7,
            title: "Undo".into(),
            enabled: true,
            geometry_dependent: false,
        }])
        .on_command(move |_, command| {
            assert_eq!(command, 7);
            original.set(original.get() + 1);
            Ok(())
        });
        let presenter = LocalContainer::new(
            "presenter",
            Content::new(ComponentId(1), TextContent::new("Presenter")),
        )
        .unwrap();
        let mut host = AppWindow::from_columns(vec![owner.into(), presenter.into()])
            .unwrap()
            .into_host(false);
        host.mount_initial_containers();
        host.panel_mgr.panels[0].bounds = Rect::new(0., 0., 280., 180.);
        host.panel_mgr.panels[1].bounds = Rect::new(300., 0., 640., 180.);
        let source = if service {
            Source::Undo(ComponentSource {
                session: tekes_ui_module_runtime::component::Session {
                    module: crate::settings_undo::MODULE_ID.into(),
                    instance: 61,
                    host_epoch: 1,
                },
                registration: 4,
                window: host.panel_mgr.panels[0].mounted_toolbar.window,
            })
        } else {
            Source::Panel {
                instance: host.panel_mgr.panels[0].instance,
                index: 0,
                module: "owner".into(),
                pid: None,
                generation: 0,
            }
        };
        let declaration = Declaration {
            id: ComponentId(92300),
            region: ComponentId(93000),
            placement: Placement::SecondaryAction,
            order: 0,
            contents: Contents::Commands(
                vec![ButtonDecl {
                    id: 7,
                    icon: None,
                    text: "Undo".into(),
                    hint: None,
                    enabled: true,
                }],
                Overflow::Together,
            ),
            source,
            preserves_focus: false,
        };
        mount_actual_contribution(&mut host, declaration.clone());
        (host, declaration, count)
    }
    fn mount_actual_contribution(host: &mut Host, declaration: Declaration) {
        host.panel_mgr.panels[1]
            .mounted_toolbar
            .sync(
                Rect::new(0., 0., 1000., 200.),
                vec![ToolbarRegion::new(
                    ComponentId(93000),
                    Rect::new(300., 0., 640., 48.),
                )],
                vec![declaration],
            )
            .unwrap();
        host.panel_mgr.panels[1]
            .mounted_toolbar
            .host
            .render(&mut Scene::new(), &mut host.text, Theme::LIGHT.into())
            .unwrap();
    }
    fn contribution_button_point(host: &Host) -> Point {
        host.panel_mgr.panels[1]
            .mounted_toolbar
            .host
            .semantics()
            .into_iter()
            .flat_map(|node| node.parts)
            .find(|(_, part)| part.semantics.name == "Undo")
            .unwrap()
            .1
            .frame
            .center()
    }
    fn crossing_container_hover_case(keyboard_interleave: bool) {
        use tekes_ui_scene::Primitive;
        for theme in Theme::ALL {
            let (mut host, declaration, calls) = mounted_contribution_fixture(false);
            host = host.with_theme(theme);
            host.panel_mgr.panels[0]
                .mounted_toolbar
                .sync(
                    Rect::new(0., 0., 1000., 200.),
                    vec![ToolbarRegion::new(
                        ComponentId(93001),
                        Rect::new(0., 0., 280., 48.),
                    )],
                    vec![Declaration {
                        id: Host::toolbar_group(ToolbarTarget::Panel(0)),
                        region: ComponentId(93001),
                        placement: Placement::PrimaryAction,
                        order: 0,
                        contents: Contents::Commands(
                            vec![ButtonDecl {
                                id: 7,
                                icon: None,
                                text: "Owner A".into(),
                                hint: None,
                                enabled: true,
                            }],
                            Overflow::Together,
                        ),
                        source: declaration.source,
                        preserves_focus: false,
                    }],
                )
                .unwrap();
            let palette = host.palette();
            let paint = |host: &mut Host| {
                std::array::from_fn::<_, 2, _>(|index| {
                    let mut scene = Scene::new();
                    host.panel_mgr.panels[index]
                        .mounted_toolbar
                        .host
                        .render(&mut scene, &mut host.text, palette)
                        .unwrap();
                    scene
                })
            };
            paint(&mut host);
            let frame = |host: &Host, index: usize, name: &str| {
                host.panel_mgr.panels[index]
                    .mounted_toolbar
                    .host
                    .semantics()
                    .into_iter()
                    .flat_map(|node| node.parts)
                    .find(|(_, part)| part.semantics.name == name)
                    .unwrap()
                    .1
                    .frame
            };
            let a = frame(&host, 0, "Owner A");
            let b = frame(&host, 1, "Undo");
            let hover = |point| {
                ContentEvent::Pointer(PointerEvent {
                    position: point,
                    phase: PointerPhase::Move,
                    button: None,
                    modifiers: Default::default(),
                    click_count: 0,
                })
            };
            let colors = |state| {
                tekes_ui_tokens::surface_palette::resolve_surface(
                    palette,
                    "toolbar",
                    "action-quiet",
                    state,
                )
                .unwrap()
                .background
            };
            let has_fill = |scene: &Scene, frame, fill| {
                scene.primitives().iter().any(|primitive| {
                    matches!(primitive,
                        Primitive::Quad(quad) if quad.rect == frame && quad.fill == fill
                    )
                })
            };
            if keyboard_interleave {
                let target = host.panel_mgr.panels[1]
                    .mounted_toolbar
                    .host
                    .semantics()
                    .into_iter()
                    .find(|node| {
                        node.parts
                            .iter()
                            .any(|(_, part)| part.semantics.name == "Undo")
                    })
                    .unwrap()
                    .target;
                assert!(
                    host.panel_mgr.panels[1]
                        .mounted_toolbar
                        .host
                        .restore_focus(target, true)
                );
            }
            let focus_before: Vec<_> = host
                .panel_mgr
                .panels
                .iter()
                .map(|panel| panel.mounted_toolbar.host.content_host().focused())
                .collect();
            let owner_a = host.toolbar_target_at(a.center()).unwrap();
            host.dispatch_toolbar(owner_a, &hover(a.center())).unwrap();
            let scenes = paint(&mut host);
            assert!(has_fill(&scenes[0], a, colors("hover")));
            assert!(has_fill(&scenes[1], b, colors("rest")));

            if keyboard_interleave {
                // The native key route chooses the actual focused ToolbarHost
                // before calling this original key dispatcher. Pointer hover
                // must retain its own owner through that keyboard selection.
                let focused = host
                    .panel_mgr
                    .panels
                    .iter()
                    .position(|panel| {
                        panel
                            .mounted_toolbar
                            .host
                            .content_host()
                            .focused()
                            .is_some()
                    })
                    .unwrap();
                host.select_toolbar_container(focused);
                host.toolbar_key_input(ContentKeyEvent {
                    key: Some(ControlKey::Left),
                    down: true,
                    repeat: false,
                    modifiers: Default::default(),
                    native_code: 123,
                    characters: String::new(),
                    characters_ignoring_modifiers: String::new(),
                })
                .unwrap();
                assert_eq!(host.toolbar_mgr.toolbar_index, 1);
            }
            let owner_b = host.toolbar_target_at(b.center()).unwrap();
            host.dispatch_toolbar(owner_b, &hover(b.center())).unwrap();
            let scenes = paint(&mut host);
            assert!(
                has_fill(&scenes[0], a, colors("rest")),
                "moving directly to another container must clear the old Toolbar hover"
            );
            assert!(has_fill(&scenes[1], b, colors("hover")));
            assert_eq!(
                host.panel_mgr
                    .panels
                    .iter()
                    .map(|panel| { panel.mounted_toolbar.host.content_host().focused() })
                    .collect::<Vec<_>>(),
                focus_before
            );
            assert_eq!(calls.get(), 0);

            // This is route_toolbar_event's no-target body fallback: deliver
            // the real outside point to the last container, without Cancel.
            let outside = hover(Point::new(500., 150.));
            assert!(host.toolbar_target_at(Point::new(500., 150.)).is_none());
            host.panel_mgr.panels[host.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .host
                .event_with_text(&outside, &mut host.text)
                .unwrap();
            let scenes = paint(&mut host);
            assert!(has_fill(&scenes[1], b, colors("rest")));
            host.dispatch_toolbar(owner_a, &hover(a.center())).unwrap();
            host.select_toolbar_container(1);
            host.clear_toolbar_hover();
            let scenes = paint(&mut host);
            assert!(has_fill(&scenes[0], a, colors("rest")));
            assert_eq!(
                host.panel_mgr
                    .panels
                    .iter()
                    .map(|panel| { panel.mounted_toolbar.host.content_host().focused() })
                    .collect::<Vec<_>>(),
                focus_before,
                "hover-only cleanup must not blur the keyboard owner"
            );
            assert_eq!(host.toolbar_mgr.toolbar_hover_index, None);
            // Whole-input cancellation retains its existing ContentHost
            // contract: unlike a pointer-only exit, it also clears focus.
            host.cancel_toolbar_input();
            assert_eq!(
                host.panel_mgr.panels[1]
                    .mounted_toolbar
                    .host
                    .content_host()
                    .focused(),
                None
            );
            host.dispatch_toolbar(owner_b, &ContentEvent::PointerDown(b.center()))
                .unwrap();
            host.dispatch_toolbar(owner_b, &ContentEvent::PointerUp(b.center()))
                .unwrap();
            assert_eq!(
                calls.get(),
                1,
                "the original source still receives one activation"
            );
        }
    }
    #[test]
    fn pointer_crossing_container_toolbars_clears_previous_hover_without_changing_focus() {
        crossing_container_hover_case(false);
    }
    #[test]
    fn pointer_crossing_container_toolbars_after_keyboard_route_clears_actual_hover_owner() {
        crossing_container_hover_case(true);
    }
    #[test]
    fn mounted_undo_pointer_routes_to_its_actual_container_from_leading_route() {
        let (mut host, _, _) = mounted_contribution_fixture(true);
        assert_eq!(host.toolbar_mgr.toolbar_index, 0);
        let point = contribution_button_point(&host);
        let owner = host
            .toolbar_target_at(point)
            .expect("the actual mounted center Undo must be discoverable from leading input route");
        assert_eq!(
            owner,
            ToolbarTarget::Contribution {
                presenter: 1,
                group: ComponentId(92300)
            }
        );
        // Shared pointer entry and Source dispatch are the production methods.
        // Native save/Undo worker completion remains a separate GUI receipt.
        assert!(
            !host
                .dispatch_toolbar(owner, &ContentEvent::PointerDown(point))
                .unwrap()
        );
        assert_eq!(host.toolbar_mgr.toolbar_index, 1);
        assert_eq!(
            host.panel_mgr.panels[1]
                .mounted_toolbar
                .host
                .content_host()
                .focused(),
            Some(ComponentId(92301))
        );
        assert!(
            host.panel_mgr.panels[0]
                .mounted_toolbar
                .host
                .content_host()
                .focused()
                .is_none()
        );
        assert!(
            !host
                .dispatch_toolbar(owner, &ContentEvent::PointerUp(point))
                .unwrap()
        );
        assert!(
            host.panel_mgr.panels[1]
                .mounted_toolbar
                .host
                .drain_commands()
                .is_empty()
        );
    }
    #[test]
    fn contribution_pointer_keeps_original_owner_and_rejects_disabled_or_replaced_source() {
        let (mut host, mut declaration, count) = mounted_contribution_fixture(false);
        let point = contribution_button_point(&host);
        let owner = host
            .toolbar_target_at(point)
            .expect("actual mounted contribution target");
        host.dispatch_toolbar(owner, &ContentEvent::PointerDown(point))
            .unwrap();
        host.dispatch_toolbar(owner, &ContentEvent::PointerUp(point))
            .unwrap();
        assert_eq!(
            count.get(),
            1,
            "presenter must not replace original business owner"
        );
        if let Contents::Commands(buttons, _) = &mut declaration.contents {
            buttons[0].enabled = false;
        }
        mount_actual_contribution(&mut host, declaration.clone());
        let owner = host.toolbar_target_at(point).unwrap();
        host.dispatch_toolbar(owner, &ContentEvent::PointerDown(point))
            .unwrap();
        host.dispatch_toolbar(owner, &ContentEvent::PointerUp(point))
            .unwrap();
        assert_eq!(count.get(), 1);
        if let Contents::Commands(buttons, _) = &mut declaration.contents {
            buttons[0].enabled = true;
        }
        mount_actual_contribution(&mut host, declaration.clone());
        host.dispatch_toolbar(owner, &ContentEvent::PointerDown(point))
            .unwrap();
        if let Source::Panel { generation, .. } = &mut declaration.source {
            *generation += 1;
        }
        mount_actual_contribution(&mut host, declaration);
        host.dispatch_toolbar(owner, &ContentEvent::PointerUp(point))
            .unwrap();
        host.dispatch_toolbar(owner, &ContentEvent::PointerDown(point))
            .unwrap();
        host.dispatch_toolbar(owner, &ContentEvent::PointerUp(point))
            .unwrap();
        assert_eq!(
            count.get(),
            1,
            "retired source and its old pointer arm cannot execute"
        );
    }
    #[test]
    fn real_appwindow_ax_projection_routes_original_column_once_and_rejects_old_generation() {
        let counts = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
        let columns = (0..2)
            .map(|i| {
                let counts = counts.clone();
                LocalContainer::new(
                    format!("owner-{i}"),
                    Content::new(ComponentId(1), TextContent::new("Body")),
                )
                .unwrap()
                .toolbar_host(crate::ContainerToolbarHost::Container {
                    position: crate::ContainerToolbarPosition::Top,
                })
                .toolbar(vec![ToolbarItem {
                    id: 7,
                    title: "Do work".into(),
                    enabled: true,
                    geometry_dependent: false,
                }])
                .on_command(move |_, command| {
                    counts.borrow_mut().push((i, command));
                    Ok(())
                })
                .into()
            })
            .collect();
        let mut window = AppWindow::from_columns(columns).unwrap().into_host(false);
        assert!(window.mount_columns());
        let viewport = Rect::new(0., 0., 500., 200.);
        let source = Source::Panel {
            instance: window.panel_mgr.panels[0].instance,
            index: 0,
            module: "owner-0".into(),
            pid: None,
            generation: 0,
        };
        let declaration = Declaration {
            id: ComponentId(100),
            region: ComponentId(10),
            placement: ToolbarPlacement::Navigation,
            order: 0,
            contents: Contents::Commands(
                vec![ButtonDecl {
                    id: 7,
                    icon: None,
                    text: "Do work".into(),
                    hint: Some("Original owner".into()),
                    enabled: true,
                }],
                Overflow::Together,
            ),
            source,
            preserves_focus: false,
        };
        window.panel_mgr.panels[window.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .sync(
                viewport,
                vec![ToolbarRegion::new(
                    ComponentId(10),
                    Rect::new(0., 0., 500., 40.),
                )],
                vec![declaration],
            )
            .unwrap();
        window.panel_mgr.panels[window.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .render(&mut Scene::new(), &mut window.text, Theme::LIGHT.into())
            .unwrap();
        let key = window
            .toolbar_accessibility_nodes(true)
            .iter()
            .find(|n| n.label == "Do work")
            .unwrap()
            .key;
        window.layout.order.swap(0, 1); // presentation and current selection are not command sources
        window.layout.focused = 1;
        assert!(
            window
                .toolbar_accessibility_action(
                    true,
                    key,
                    tekes_ui_platform_macos::AccessibilityAction::Press
                )
                .unwrap()
        );
        window.drain_toolbar_commands().unwrap();
        assert_eq!(&*counts.borrow(), &[(0, 7)]);
        window.panel_mgr.panels[0].toolbar_generation += 1;
        assert!(
            window
                .toolbar_accessibility_action(
                    true,
                    key,
                    tekes_ui_platform_macos::AccessibilityAction::Press
                )
                .unwrap()
        );
        assert_eq!(
            &*counts.borrow(),
            &[(0, 7)],
            "retired generation was executed"
        );
        window.panel_mgr.panels[window.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .set_window_active(false);
        assert!(
            !window
                .toolbar_accessibility_action(
                    true,
                    key,
                    tekes_ui_platform_macos::AccessibilityAction::Press
                )
                .unwrap()
        );
        assert!(window.toolbar_accessibility_nodes(false).is_empty());
    }

    #[test]
    fn toolbar_action_focusing_container_text_field_transfers_window_focus_and_text_state() {
        use tekes_ui_controls::composition::{Content, TextFieldContent};

        let field_id = ComponentId(77);
        let nav = LocalContainer::new(
            "nav",
            Content::new(field_id, TextFieldContent::new("Search", "")),
        )
        .unwrap()
        .toolbar_items(vec![crate::LocalToolbarItem::Button(
            crate::LocalToolbarButton::new(42, "").tooltip("Open search"),
        )])
        .on_toolbar_action(move |host, action| {
            if action.id == 42 {
                let _ = host.focus(Some(field_id), true);
            }
            Ok(())
        });
        let focus = LocalContainer::new(
            "focus",
            Content::new(ComponentId(88), TextFieldContent::new("Composer", "")),
        )
        .unwrap();
        let mut window = AppWindow::from_columns(vec![nav.into(), focus.into()])
            .unwrap()
            .into_host(false);
        assert!(window.mount_columns());
        window.layout.focused = 1;
        window.panel_mgr.panels[1]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                h.set_window_active(true);
                let _ = h.focus(Some(ComponentId(88)), true);
            });

        let viewport = Rect::new(0., 0., 500., 200.);
        let source = Source::Panel {
            instance: window.panel_mgr.panels[0].instance,
            index: 0,
            module: "nav".into(),
            pid: None,
            generation: 0,
        };
        let declaration = Declaration {
            id: ComponentId(100),
            region: ComponentId(10),
            placement: ToolbarPlacement::Navigation,
            order: 0,
            contents: Contents::Commands(
                vec![ButtonDecl {
                    id: 42,
                    icon: None,
                    text: "Open search".into(),
                    hint: Some("Open search".into()),
                    enabled: true,
                }],
                Overflow::Together,
            ),
            source,
            preserves_focus: false,
        };
        window.panel_mgr.panels[window.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .sync(
                viewport,
                vec![ToolbarRegion::new(
                    ComponentId(10),
                    Rect::new(0., 0., 500., 40.),
                )],
                vec![declaration],
            )
            .unwrap();
        window.panel_mgr.panels[window.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .render(&mut Scene::new(), &mut window.text, Theme::LIGHT.into())
            .unwrap();
        window.panel_mgr.panels[0].bounds = Rect::new(0., 40., 240., 160.);
        window.panel_mgr.panels[0].frame_viewport = window.panel_mgr.panels[0].viewport;
        window.panel_mgr.panels[0].frame_size = window.panel_mgr.panels[0].content_size();
        window.panel_mgr.panels[1].bounds = Rect::new(240., 40., 260., 160.);
        window.panel_mgr.panels[1].frame_viewport = window.panel_mgr.panels[1].viewport;
        window.panel_mgr.panels[1].frame_size = window.panel_mgr.panels[1].content_size();
        window.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| h.set_window_active(true));

        let key = window
            .toolbar_accessibility_nodes(true)
            .iter()
            .find(|n| n.label == "Open search")
            .unwrap()
            .key;
        assert!(
            window
                .toolbar_accessibility_action(
                    true,
                    key,
                    tekes_ui_platform_macos::AccessibilityAction::Press,
                )
                .unwrap()
        );
        window.drain_toolbar_commands().unwrap();

        assert_eq!(window.layout.focused, 0);
        assert!(
            window.panel_mgr.panels[window.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .host
                .content_host()
                .focused()
                .is_none(),
            "toolbar button must yield focus when action focuses inner control"
        );
        let state = window.local_text_state(true);
        assert!(
            state.is_some(),
            "local_text_state must expose newly focused inner text field"
        );

        let mut prev_focus_field = None;
        window.panel_mgr.panels[1]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| prev_focus_field = h.focused());
        assert!(
            prev_focus_field.is_none(),
            "previous focus panel must be canceled on focus handoff"
        );

        // Verify a subsequent TextCommit reaches the newly focused field in panel 0.
        struct ActiveTestWindow;
        impl tekes_ui_module_runtime::ContentClipboard for ActiveTestWindow {
            fn clipboard_text(&self) -> Option<String> {
                None
            }
            fn set_clipboard_text(&self, _: &str) {}
        }
        impl crate::window::HostEventWindow for ActiveTestWindow {
            fn is_active(&self) -> bool {
                true
            }
            fn is_key_window(&self) -> bool {
                true
            }
            fn request_redraw(&self) {}
            fn set_text_input_state(&self, _: Option<tekes_ui_platform_macos::TextInputState>) {}
            fn accessibility_publication(
                &self,
            ) -> Option<tekes_ui_macos_bridge::content_accessibility::WindowAccessibilityPublication>
            {
                None
            }
            fn try_titlebar_double_click(&self) -> bool {
                false
            }
            fn try_begin_titlebar_drag(&self) -> bool {
                false
            }
            fn titlebar_safe_area(&self) -> (f64, f64) {
                (0., 0.)
            }
            fn draw_host(&self, _: &mut crate::window::Host) -> Result<()> {
                Ok(())
            }
            fn open_settings_on_host(&self, _: &mut crate::window::Host) -> Result<()> {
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

        let _ = window
            .local_content_event(
                &Event::TextCommit {
                    text: "hello".into(),
                    replacement: None,
                },
                &ActiveTestWindow,
            )
            .unwrap();
        let mut field_text = String::new();
        window.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                field_text = h
                    .get(field_id)
                    .unwrap()
                    .component::<TextFieldContent>()
                    .unwrap()
                    .text()
                    .to_owned();
            });
        assert_eq!(field_text, "hello");
    }
}
