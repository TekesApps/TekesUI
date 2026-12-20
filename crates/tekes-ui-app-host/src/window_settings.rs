use super::*;
use tekes_ui_controls::composition::{Component, ContentResponse, TextKeyDisposition};
use tekes_ui_macos_bridge::WindowContentAccessibilityExt;
use tekes_ui_settings::FormIntent;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsClipboardCommand {
    Copy,
    Cut,
    Paste,
}

fn settings_clipboard_command(event: &Event) -> Option<SettingsClipboardCommand> {
    match event {
        Event::TextCommand(tekes_ui_platform_macos::TextEditCommand::Copy) => {
            Some(SettingsClipboardCommand::Copy)
        }
        Event::TextCommand(tekes_ui_platform_macos::TextEditCommand::Cut) => {
            Some(SettingsClipboardCommand::Cut)
        }
        Event::TextCommand(tekes_ui_platform_macos::TextEditCommand::Paste) => {
            Some(SettingsClipboardCommand::Paste)
        }
        Event::Key(key)
            if key.kind == KeyEventKind::Down
                && key.modifiers.command
                && !key.modifiers.control
                && !key.modifiers.alt =>
        {
            match key
                .characters_ignoring_modifiers
                .to_ascii_lowercase()
                .as_str()
            {
                "c" => Some(SettingsClipboardCommand::Copy),
                "x" => Some(SettingsClipboardCommand::Cut),
                "v" => Some(SettingsClipboardCommand::Paste),
                _ => None,
            }
        }
        _ => None,
    }
}
/// The ticket and receiver have the same requesting-Host lifetime. The worker
/// never owns the ticket, so closing that Host releases the owner's load gate.
pub(super) struct SettingsLoad {
    pub(super) _ticket: std::rc::Rc<()>,
    pub(super) receiver: Receiver<Result<tekes_ui_settings::Snapshot, String>>,
}
pub(super) struct SettingsHostState {
    pub(super) settings: Option<std::rc::Rc<std::cell::RefCell<crate::settings::SettingsSurface>>>,
    pub(super) settings_back: bool,
    pub(super) settings_options: Option<crate::settings::SettingsOptions>,
    #[cfg(feature = "window-acceptance")]
    pub(super) settings_child: Option<tekes_ui_platform_macos::WindowHandle>,
    pub(super) is_settings_window: bool,
    pub(super) settings_frames: Vec<Rect>,
    pub(super) settings_top: f32,
    pub(super) settings_pointer: Option<bool>,
    pub(super) settings_owner: Option<crate::settings::SettingsOwner>,
    pub(super) settings_display: Option<SettingsDisplayBinding>,
    pub(super) settings_loading: Option<SettingsLoad>,
    pub(super) last_cursor_clips: Option<(Rect, Option<Rect>, bool, bool)>,
}
impl SettingsHostState {
    pub(super) fn new() -> Self {
        Self {
            settings: None,
            settings_back: false,
            settings_options: None,
            #[cfg(feature = "window-acceptance")]
            settings_child: None,
            is_settings_window: false,
            settings_frames: Vec::new(),
            settings_top: 0.,
            settings_pointer: None,
            settings_owner: None,
            settings_display: None,
            settings_loading: None,
            last_cursor_clips: None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SettingsFocusScope {
    Toolbar(ToolbarTarget),
    Sidebar,
    Form,
}
fn settings_content_inset(
    bounds: Rect,
    window: Rect,
    measured: f32,
    row_y: f32,
    row_height: f32,
    controls_floor: f32,
    leading: f32,
) -> f32 {
    let native_row = bounds.min_y() == window.min_y();
    let intersects_controls =
        bounds.min_y() < controls_floor && bounds.min_x() < window.min_x() + leading;
    presentation_content_inset(
        measured,
        (row_y + row_height).max(controls_floor),
        (controls_floor - bounds.min_y()).max(0.),
        native_row,
        intersects_controls,
    )
}
pub(super) struct SettingsDisplayBinding {
    owner: std::rc::Weak<std::cell::RefCell<crate::settings::SettingsOwnerState>>,
    display: std::rc::Rc<std::cell::RefCell<crate::settings::SettingsDisplayState>>,
    wake: Option<std::rc::Rc<WindowWake>>,
    loading: Option<Receiver<Result<tekes_ui_settings::Snapshot, String>>>,
    applied: Option<(Theme, f32)>,
    pub(super) system_theme: Theme,
}
impl SettingsDisplayBinding {
    pub(super) fn new(owner: &crate::SettingsOwner, system_theme: Theme) -> Option<Self> {
        let display = owner.0.borrow().display.clone()?;
        Some(Self {
            display,
            owner: std::rc::Rc::downgrade(&owner.0),
            wake: None,
            loading: None,
            applied: None,
            system_theme,
        })
    }
    fn poll(&mut self, w: &Window) -> Result<()> {
        if self.wake.is_none() {
            let wake = std::rc::Rc::new(w.wake_proxy());
            let mut state = self.display.borrow_mut();
            state.wakes.retain(|wake| wake.strong_count() > 0);
            state.wakes.push(std::rc::Rc::downgrade(&wake));
            // Each newly attached window can finish its own startup read even
            // if another opener closes. Reads share the original provider.
            if state.preferences.is_none()
                && let Some(owner) = self.owner.upgrade()
            {
                let (provider, schema) = {
                    let owner = owner.borrow();
                    (owner.provider.clone(), owner.options.schema.clone())
                };
                let (sender, receiver) = mpsc::channel();
                let read_wake = (*wake).clone();
                std::thread::spawn(move || {
                    let _ = sender.send(
                        provider
                            .load_validated(&schema)
                            .map_err(|error| format!("{error:#}")),
                    );
                    read_wake.wake();
                });
                self.loading = Some(receiver);
            }
            self.wake = Some(wake);
        }
        if let Some(result) = self
            .loading
            .as_ref()
            .and_then(|receiver| match receiver.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("Settings display load worker disconnected".into()))
                }
            })
        {
            self.loading = None;
            let snapshot = result.map_err(anyhow::Error::msg)?;
            crate::settings::SettingsDisplayState::publish(&self.display, &snapshot)?;
        }
        Ok(())
    }
    fn apply(&mut self, theme: &mut Theme, text: &mut crate::text::Text) -> bool {
        let Some(preferences) = self.display.borrow().preferences else {
            return false;
        };
        let Some((next_theme, percent)) = self.resolve(preferences) else {
            return false;
        };
        *theme = next_theme;
        text.set_body_size(
            tekes_ui_tokens::proposal::TextRole::UiBody.style().size * percent / 100.,
        );
        true
    }
    fn resolve(
        &mut self,
        preferences: crate::settings::DisplayPreferences,
    ) -> Option<(Theme, f32)> {
        let desired = (
            Theme {
                appearance: preferences
                    .appearance
                    .unwrap_or(self.system_theme.appearance),
                contrast: self.system_theme.contrast,
            },
            preferences.text_size_percent,
        );
        if self.applied == Some(desired) {
            return None;
        }
        self.applied = Some(desired);
        Some(desired)
    }
}
struct SettingsColumn {
    state: std::rc::Rc<std::cell::RefCell<crate::settings::SettingsSurface>>,
    sidebar: bool,
}
impl crate::ContainerContent for SettingsColumn {
    fn with_host(&mut self, visit: &mut dyn FnMut(&mut ContentHost)) {
        let mut state = self.state.borrow_mut();
        if self.sidebar {
            state.sidebar.with_host_mut(visit);
        } else {
            state.form.with_host_mut(visit);
        }
    }
}
// Keep the mounted original host (input, AX and scrolling) while sharing the
// public form's body allocation after AppHost's pane/titlebar-safe insets.
#[cfg(test)]
fn render_settings_body(
    container: &mut crate::LocalContainer,
    scene: &mut Scene,
    text: &mut dyn tekes_ui_controls::ButtonTextRenderer,
    allocation: Rect,
    palette: Palette,
) -> Result<()> {
    let body = tekes_ui_settings::SettingsForm::body_rect(text, allocation);
    container.render(scene, text, body, allocation, palette)
}
fn settings_columns(
    surface: &std::rc::Rc<std::cell::RefCell<crate::settings::SettingsSurface>>,
) -> Vec<crate::Column> {
    vec![
        crate::Column::from(crate::LocalContainer::from_source(
            "settings-leading",
            SettingsColumn {
                state: surface.clone(),
                sidebar: true,
            },
        )),
        crate::Column::from(crate::LocalContainer::from_source(
            "settings-center",
            SettingsColumn {
                state: surface.clone(),
                sidebar: false,
            },
        )),
    ]
}
impl Host {
    pub(super) fn sync_settings_cursor_regions(&self, w: &Window) {
        let Some((form_content, sidebar_content_rect, input_open, transitioning)) =
            self.settings_mgr.last_cursor_clips
        else {
            return;
        };
        let Some(shared_settings) = &self.settings_mgr.settings else {
            return;
        };
        let active = w.is_active();
        let mut cursor_regions = Vec::new();
        let push = |out: &mut Vec<tekes_ui_platform_macos::CursorRegion>,
                    r: Rect,
                    icon: tekes_ui_platform_macos::CursorIcon| {
            out.push(tekes_ui_platform_macos::CursorRegion {
                origin: tekes_ui_platform_macos::Point {
                    x: r.min_x().into(),
                    y: r.min_y().into(),
                },
                size: WindowSize {
                    width: r.size.width.into(),
                    height: r.size.height.into(),
                },
                icon,
            });
        };
        if active && input_open {
            if let Some(target) = self.open_toolbar()
                && let Some(index) = self.toolbar_container(target)
            {
                let host = self.panel_mgr.panels[index]
                    .mounted_toolbar
                    .host
                    .content_host();
                for r in host.text_cursor_regions() {
                    push(
                        &mut cursor_regions,
                        r,
                        tekes_ui_platform_macos::CursorIcon::IBeam,
                    );
                }
                for r in host.pointer_hand_cursor_regions() {
                    push(
                        &mut cursor_regions,
                        r,
                        tekes_ui_platform_macos::CursorIcon::PointingHand,
                    );
                }
            } else {
                let state = shared_settings.borrow();
                for r in state
                    .form
                    .host()
                    .text_cursor_regions()
                    .into_iter()
                    .filter_map(|r| r.intersection(&form_content))
                {
                    push(
                        &mut cursor_regions,
                        r,
                        tekes_ui_platform_macos::CursorIcon::IBeam,
                    );
                }
                if let Some(sidebar_rect) = sidebar_content_rect {
                    for r in state
                        .sidebar
                        .host()
                        .text_cursor_regions()
                        .into_iter()
                        .filter_map(|r| r.intersection(&sidebar_rect))
                    {
                        push(
                            &mut cursor_regions,
                            r,
                            tekes_ui_platform_macos::CursorIcon::IBeam,
                        );
                    }
                }
                for r in state
                    .form
                    .host()
                    .pointer_hand_cursor_regions()
                    .into_iter()
                    .filter_map(|r| r.intersection(&form_content))
                {
                    push(
                        &mut cursor_regions,
                        r,
                        tekes_ui_platform_macos::CursorIcon::PointingHand,
                    );
                }
                if let Some(sidebar_rect) = sidebar_content_rect {
                    for r in state
                        .sidebar
                        .host()
                        .pointer_hand_cursor_regions()
                        .into_iter()
                        .filter_map(|r| r.intersection(&sidebar_rect))
                    {
                        push(
                            &mut cursor_regions,
                            r,
                            tekes_ui_platform_macos::CursorIcon::PointingHand,
                        );
                    }
                }
            }
        }
        let resize_regions = if self.layout.leading_visible && !transitioning {
            self.layout.outer_view.resize_regions(&self.layout.outer)
        } else {
            vec![]
        };
        for (r, _) in resize_regions {
            push(
                &mut cursor_regions,
                r,
                tekes_ui_platform_macos::CursorIcon::ResizeHorizontal,
            );
        }
        w.set_cursor_regions(cursor_regions);
    }

    pub(super) fn sync_settings_display(&mut self, w: &Window) -> Result<()> {
        if let Some(binding) = &mut self.settings_mgr.settings_display {
            binding.poll(w)?;
            if binding.apply(&mut self.theme, &mut self.text) {
                w.request_redraw();
            }
        }
        Ok(())
    }
    // Original form input boundary, kept separate from native Window access so
    // ownership regressions exercise the same mounted Host path as production.
    fn settings_form_input(
        &mut self,
        event: &ContentEvent,
    ) -> Result<(Vec<FormIntent>, ContentResponse)> {
        // Opt-in diagnosis of the observed native menu click. Do not log text
        // input or settings values; pointer delivery and overlay ownership are
        // sufficient to distinguish routing from menu activation.
        let trace_pointer = matches!(
            event,
            ContentEvent::Pointer(_) | ContentEvent::PointerDown(_) | ContentEvent::PointerUp(_)
        ) && std::env::var_os("TEKESUI_SETTINGS_INPUT_TRACE").is_some();
        if trace_pointer {
            eprintln!("SETTINGS_FORM_POINTER before event={event:?}");
        }
        let response = self.panel_mgr.panels[1]
            .local
            .as_mut()
            .unwrap()
            .event_with_response(event, &mut self.text)?;
        let shared = self.settings_mgr.settings.as_ref().unwrap().clone();
        let mut state = shared.borrow_mut();
        let settings = &mut *state;
        let intents = settings
            .form
            .collect(&settings.view_schema, &mut settings.draft);
        let form_focused = settings.form.host().focused().is_some();
        if trace_pointer {
            eprintln!(
                "SETTINGS_FORM_POINTER after focus={:?} overlay={:?} bubbled={}",
                settings.form.host().focused(),
                settings.form.host().input_overlay_owner(),
                settings.form.host().event_bubbled()
            );
        }
        if form_focused {
            settings.sidebar.focus(None, false);
        }
        drop(state);
        if form_focused {
            self.set_toolbar_focus(None, false);
            self.layout.focused = 1;
        }
        Ok((intents, response))
    }
    /// Settings embeds the original keyboard scopes in window order. Other
    /// AppHosts retain their original toolbar traversal contract.
    pub(super) fn settings_tab_input(&mut self, key: &ContentKeyEvent) -> Result<Option<bool>> {
        let Some(ControlKey::Tab { reverse }) = key.key else {
            return Ok(None);
        };
        if !self.settings_mgr.is_settings_window
            || !key.down
            || key.modifiers.command
            || key.modifiers.control
            || key.modifiers.alt
            || self.open_toolbar().is_some()
        {
            return Ok(None);
        }
        self.settings_scope_tab(reverse, &ContentEvent::KeyInput(key.clone()))?;
        Ok(Some(true))
    }
    fn settings_scope_tab(&mut self, reverse: bool, event: &ContentEvent) -> Result<()> {
        let shared = self.settings_mgr.settings.as_ref().unwrap().clone();
        let completing = matches!(event, ContentEvent::TextKeyEnd { .. });
        if self
            .nav_mgr
            .navigation
            .as_ref()
            .is_some_and(|nav| nav.busy || !nav.host.input_open)
            || shared.borrow().restoring()
        {
            return Ok(());
        }
        {
            let mut state = shared.borrow_mut();
            // Selection/navigation can replace a form Host. Configure the
            // current original hosts, rather than relying on an old mount.
            state.sidebar.set_focus_wrap(false);
            state.form.set_focus_wrap(false);
            if !completing
                && (state.sidebar.host().is_composing() || state.form.host().is_composing())
            {
                return Ok(());
            }
        }
        let mut scopes: Vec<_> = self
            .toolbar_focus_targets()
            .into_iter()
            .map(SettingsFocusScope::Toolbar)
            .collect();
        if self.layout.leading_visible {
            scopes.push(SettingsFocusScope::Sidebar);
        }
        scopes.push(SettingsFocusScope::Form);
        let current = self
            .actual_toolbar_owner()
            .map(SettingsFocusScope::Toolbar)
            .or_else(|| {
                let state = shared.borrow();
                if self.layout.leading_visible && state.sidebar.host().focused().is_some() {
                    Some(SettingsFocusScope::Sidebar)
                } else if state.form.host().focused().is_some() {
                    Some(SettingsFocusScope::Form)
                } else {
                    None
                }
            });
        if completing
            && !matches!(
                current,
                Some(SettingsFocusScope::Sidebar | SettingsFocusScope::Form)
            )
        {
            return Ok(());
        }
        if let Some(scope @ (SettingsFocusScope::Sidebar | SettingsFocusScope::Form)) = current {
            let response = if scope == SettingsFocusScope::Sidebar {
                self.panel_mgr.panels[0]
                    .local
                    .as_mut()
                    .unwrap()
                    .event_with_response(event, &mut self.text)?
            } else {
                // Plain autosave-form Tab changes focus/edits, not Apply/Cancel.
                self.settings_form_input(event)?.1
            };
            let mut state = shared.borrow_mut();
            let bubbles = if scope == SettingsFocusScope::Sidebar {
                state.sidebar.host().event_bubbled()
            } else {
                state.form.host().event_bubbled()
            };
            state.edited();
            // Only the original editor can authorize continuation of a native
            // Tab. A duplicate finish has no acknowledgement; consumed IME or
            // invalid-number completions must retain their existing owner.
            if let ContentEvent::TextKeyEnd { id, .. } = event
                && !response.text_key.is_some_and(|outcome| {
                    outcome.id == *id && outcome.disposition == TextKeyDisposition::Unhandled
                })
            {
                return Ok(());
            }
            if !bubbles {
                return Ok(());
            }
            if scope == SettingsFocusScope::Form && !state.prepare_item_navigation() {
                return Ok(());
            }
        }
        let start =
            current.and_then(|scope| scopes.iter().position(|candidate| *candidate == scope));
        for step in 1..=scopes.len() {
            let index = match start {
                Some(index) if reverse => (index + scopes.len() - step) % scopes.len(),
                Some(index) => (index + step) % scopes.len(),
                None if reverse => scopes.len() - step,
                None => step - 1,
            };
            let target = scopes[index];
            let accepted = match target {
                SettingsFocusScope::Toolbar(target) => {
                    self.set_toolbar_focus(Some(target), true);
                    self.actual_toolbar_owner() == Some(target)
                }
                SettingsFocusScope::Sidebar => shared.borrow_mut().sidebar.enter_focus(reverse),
                SettingsFocusScope::Form => shared.borrow_mut().form.enter_focus(reverse),
            };
            if !accepted {
                continue;
            }
            let mut state = shared.borrow_mut();
            if target != SettingsFocusScope::Sidebar {
                state.sidebar.focus(None, false);
            }
            if target != SettingsFocusScope::Form {
                state.form.focus(None, false);
            }
            drop(state);
            if !matches!(target, SettingsFocusScope::Toolbar(_)) {
                self.set_toolbar_focus(None, false);
                self.layout.focused = usize::from(target == SettingsFocusScope::Form);
            }
            return Ok(());
        }
        Ok(())
    }
    pub(super) fn prepare_settings_item_navigation(&mut self) -> bool {
        let allowed = self
            .settings_mgr
            .settings
            .as_ref()
            .is_none_or(|state| state.borrow_mut().prepare_item_navigation());
        if !allowed {
            // Reject before a request or cross-Host focus cancellation. No
            // history/input gate is changed, and the actual form keeps its IME.
            self.set_toolbar_focus(None, false);
        }
        allowed
    }
    fn sidebar_navigation_point(&self, point: Point) -> bool {
        self.settings_mgr.settings.as_ref().is_some_and(|state| {
            let state = state.borrow();
            state.sidebar.host().semantics().iter().any(|node| {
                state
                    .sidebar
                    .host()
                    .get(node.id)
                    .and_then(|n| {
                        n.component::<tekes_ui_controls::composition::KeyedSelectableListContent>()
                    })
                    .is_some_and(|list| {
                        list.semantic_parts()
                            .iter()
                            .any(|row| row.frame.contains(point))
                    })
            })
        })
    }
    pub(super) fn settings_navigation_focus_guard(
        &mut self,
        event: &Event,
        publication: Option<
            &tekes_ui_macos_bridge::content_accessibility::WindowAccessibilityPublication,
        >,
    ) -> bool {
        let Some(state) = &self.settings_mgr.settings else {
            return false;
        };
        if self
            .nav_mgr
            .navigation
            .as_ref()
            .is_some_and(|nav| nav.busy || !nav.host.input_open)
            || state.borrow().restoring()
        {
            return false;
        }
        let navigation_toolbar = self
            .toolbar_container(ToolbarTarget::Navigation)
            .unwrap_or(self.toolbar_mgr.toolbar_index);
        let mut back = false;
        let target = match event {
            Event::Mouse(mouse)
                if matches!(
                    mouse.kind,
                    MouseEventKind::Down {
                        button: MouseButton::Left,
                        ..
                    }
                ) =>
            {
                let point = Point::new(mouse.position.x as f32, mouse.position.y as f32);
                back = self.layout.leading_visible && state.borrow().sidebar.is_back_point(point);
                (self.panel_mgr.panels[navigation_toolbar]
                    .mounted_toolbar
                    .host
                    .content_host()
                    .get(Self::toolbar_control(ToolbarTarget::Navigation))
                    .is_some_and(|node| node.frame().contains(point))
                    || self.panel_mgr.panels[navigation_toolbar]
                        .mounted_toolbar
                        .host
                        .content_host()
                        .input_overlay_owner()
                        .is_some_and(|(id, _)| {
                            id == Self::toolbar_control(ToolbarTarget::Navigation)
                        }))
                    || (self.layout.leading_visible && self.sidebar_navigation_point(point))
                    || back
            }
            Event::Key(key) if key.kind == KeyEventKind::Down => {
                let key = toolbar_key(key.clone()).key;
                let sidebar = state.borrow();
                let focused_list = sidebar
                    .sidebar
                    .host()
                    .focused()
                    .and_then(|id| sidebar.sidebar.host().get(id))
                    .is_some_and(|node| {
                        node.component::<tekes_ui_controls::composition::KeyedSelectableListContent>()
                            .is_some()
                    });
                back = self.layout.leading_visible
                    && sidebar.sidebar.is_back_focused()
                    && matches!(key, Some(ControlKey::Enter | ControlKey::Space));
                (focused_list
                    && matches!(
                        key,
                        Some(
                            ControlKey::Up
                                | ControlKey::Down
                                | ControlKey::Home
                                | ControlKey::End
                                | ControlKey::Enter
                        )
                    ))
                    || (self.panel_mgr.panels[navigation_toolbar]
                        .mounted_toolbar
                        .host
                        .content_host()
                        .focused()
                        == Some(Self::toolbar_control(ToolbarTarget::Navigation))
                        && matches!(key, Some(ControlKey::Enter | ControlKey::Space)))
                    || back
            }
            Event::Accessibility {
                target,
                action:
                    tekes_ui_platform_macos::AccessibilityAction::Focus
                    | tekes_ui_platform_macos::AccessibilityAction::Press,
            } => {
                let owner = publication.and_then(|p| p.owner(*target));
                if owner.is_some_and(|owner| {
                    owner.0 >= Self::toolbar_accessibility_owner(0)
                        && owner.0 < Self::toolbar_accessibility_owner(self.panel_mgr.panels.len())
                }) {
                    let opaque = self
                        .toolbar_mgr
                        .toolbar_ax
                        .iter()
                        .find(|(key, _, _)| key == target)
                        .map(|(_, index, target)| (*index, *target));
                    let index = opaque.map_or(self.toolbar_mgr.toolbar_index, |(index, _)| index);
                    self.panel_mgr.panels[index]
                        .mounted_toolbar
                        .host
                        .semantics()
                        .iter()
                        .any(|node| {
                            node.node.id == Self::toolbar_control(ToolbarTarget::Navigation)
                                && opaque.is_some_and(|(_, target)| {
                                    node.target == target
                                        || node.parts.iter().any(|(part, _)| *part == target)
                                })
                        })
                } else if self.layout.leading_visible
                    && owner
                        == Some(
                            tekes_ui_macos_bridge::content_accessibility::ContentAccessibilityOwner(
                                1,
                            ),
                        )
                {
                    let state = state.borrow();
                    back = state.sidebar.is_back_semantic_mount(target.component);
                    back || state.sidebar.host().semantics().iter().any(|node| state.sidebar.host().semantic_mount(node.id) == Some(target.component)
                        && state.sidebar.host().get(node.id).is_some_and(|n| n.component::<tekes_ui_controls::composition::KeyedSelectableListContent>().is_some()))
                } else {
                    false
                }
            }
            _ => false,
        };
        let ready = state.borrow().navigation_input_ready();
        // Successful preflight is pure: this same native publication is still
        // needed by the actual action. Rejected input may update its feedback.
        if !target || ready {
            return false;
        }
        if back {
            let allowed = state.borrow_mut().prepare_back_focus();
            if !allowed {
                self.set_toolbar_focus(None, false);
            }
            !allowed
        } else {
            !self.prepare_settings_item_navigation()
        }
    }
    pub(super) fn settings_sidebar_input(
        &mut self,
        event: &ContentEvent,
    ) -> Result<Option<crate::navigation::Entry>> {
        self.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .event(event, &mut self.text)?;
        self.settings_mgr
            .settings
            .as_ref()
            .unwrap()
            .borrow_mut()
            .take_item_navigation()
    }
    pub(super) fn open_settings(&mut self, w: &Window) -> Result<()> {
        let Some(owner) = self.settings_mgr.settings_owner.clone() else {
            return Ok(());
        };
        // Never retain a RefCell borrow across native presentation (which can
        // synchronously deliver focus events).
        let child = owner.0.borrow().child.clone();
        if let Some(child) = child.filter(|child| !child.is_closed()) {
            let mode = owner.0.borrow().options.display_mode;
            if mode == crate::SettingsDisplayMode::Exclusive {
                w.present_exclusive(&child);
            } else {
                child.show();
            }
            return Ok(());
        }
        let retired = owner.0.borrow_mut().child.take();
        drop(retired);
        let Some(ticket) = owner.begin_load() else {
            return Ok(());
        };
        let (provider, schema) = {
            let owner = owner.0.borrow();
            (owner.provider.clone(), owner.options.schema.clone())
        };
        let (tx, rx) = mpsc::channel();
        let wake = w.wake_proxy();
        std::thread::spawn(move || {
            let _ = tx.send(
                provider
                    .load_validated(&schema)
                    .map_err(|e| format!("{e:#}")),
            );
            wake.wake();
        });
        self.settings_mgr.settings_loading = Some(SettingsLoad {
            _ticket: ticket,
            receiver: rx,
        });
        Ok(())
    }
    /// Complete the cold child assembly before native Window creation. Both
    /// display modes use this same original-container/service binding path.
    fn create_settings_host(
        &self,
        surface: std::rc::Rc<std::cell::RefCell<crate::settings::SettingsSurface>>,
    ) -> Result<Self> {
        let columns = settings_columns(&surface);
        let app = crate::AppWindow::from_columns(columns)?
            .theme(self.theme)
            .navigation(surface.borrow().navigation_options());
        let mut host = app
            .into_host(false)
            .with_default_palette_source(self.default_palette_source)
            .with_palette_source(self.palette_source.clone());
        host.set_system_accent_seed(self.system_accent_seed());
        host.mount_initial_containers();
        host.settings_mgr.is_settings_window = true;
        host.settings_mgr.settings_display =
            self.settings_mgr.settings_owner.as_ref().and_then(|owner| {
                SettingsDisplayBinding::new(
                    owner,
                    self.settings_mgr
                        .settings_display
                        .as_ref()
                        .map_or(self.theme, |binding| binding.system_theme),
                )
            });
        #[cfg(feature = "window-acceptance")]
        {
            host.diagnostics.acceptance_shared = self.diagnostics.acceptance_shared.clone();
            if self.diagnostics.acceptance_shared.is_some() {
                host.settings_mgr.settings_options = self.settings_mgr.settings_options.clone();
            }
        }
        host.layout.leading_visible = true;
        host.layout.trailing_visible = false;
        host.layout.sidebar_motion = crate::sidebar_motion::SidebarMotion::new(true, false);
        host.layout.outer.set_ratio(0.25);
        host.settings_mgr.settings_back = surface.borrow().exclusive;
        surface.borrow_mut().toolbar_window = host.panel_mgr.panels[host.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .window;
        host.settings_mgr.settings = Some(surface);
        Ok(host)
    }
    pub(super) fn poll_settings_open(&mut self, w: &Window) -> Result<()> {
        let Some(result) = self
            .settings_mgr
            .settings_loading
            .as_ref()
            .and_then(|load| match load.receiver.try_recv() {
                Ok(value) => Some(value),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("Settings load worker disconnected".into()))
                }
            })
        else {
            return Ok(());
        };
        // Keep the strong ticket until native launch and owner publication finish.
        let _loading = self.settings_mgr.settings_loading.take();
        let snapshot = match result {
            Ok(snapshot) => snapshot,
            Err(e) => {
                w.set_title(&format!("Settings unavailable: {e}"));
                return Ok(());
            }
        };
        let owner = self.settings_mgr.settings_owner.as_ref().unwrap().clone();
        let (options, provider) = {
            let state = owner.0.borrow();
            (state.options.clone(), state.provider.clone())
        };
        let mode = options.display_mode;
        let mut surface = crate::settings::SettingsSurface::new(options, provider, snapshot)?;
        owner.publish_display(&surface.draft.base)?;
        surface.display = owner.0.borrow().display.clone();
        surface.show();
        let surface = std::rc::Rc::new(std::cell::RefCell::new(surface));
        let host = self.create_settings_host(surface)?;
        let config = WindowConfig {
            title: "Settings".into(),
            unified_titlebar: true,
            size: if mode == crate::SettingsDisplayMode::Exclusive {
                w.size()
            } else {
                WindowSize {
                    width: 900.,
                    height: 640.,
                }
            },
            min_size: Some(WindowSize {
                width: 600.,
                height: 360.,
            }),
            ..Default::default()
        };
        let child = if mode == crate::SettingsDisplayMode::Exclusive {
            w.open_exclusive_window(config, host)
        } else {
            w.open_window(config, host)
        };
        owner.0.borrow_mut().child = Some(child.clone());
        // Only the original finite acceptance harness needs a parent-local
        // observation handle; the shared owner is the runtime authority.
        #[cfg(feature = "window-acceptance")]
        if self.diagnostics.acceptance_shared.is_some() {
            self.settings_mgr.settings_child = Some(child);
        }
        Ok(())
    }
    /// Observe the enabled control on its actual container, authenticated by the
    /// original Settings service contribution rather than the last input route.
    #[cfg(any(test, feature = "window-acceptance"))]
    fn acceptance_settings_undo_target(&self) -> Option<(usize, Rect)> {
        let original = self
            .settings_mgr
            .settings
            .as_ref()?
            .borrow()
            .toolbar_source
            .clone()?;
        self.panel_mgr
            .panels
            .iter()
            .enumerate()
            .find_map(|(index, panel)| {
                if panel.mounted_toolbar.source(ComponentId(92300))
                    != Some(&crate::window_toolbar::Source::Undo(original.clone()))
                {
                    return None;
                }
                panel
                    .mounted_toolbar
                    .host
                    .semantics()
                    .into_iter()
                    .find(|node| node.node.id == ComponentId(92301))
                    .into_iter()
                    .flat_map(|node| node.parts)
                    .find(|(_, part)| part.semantics.name == "Undo" && !part.semantics.disabled)
                    .map(|(_, part)| (index, part.frame))
            })
    }
    #[cfg(feature = "window-acceptance")]
    pub(super) fn drive_settings_acceptance(&mut self, w: &mut Window) -> Result<()> {
        let Some(shared) = self.diagnostics.acceptance_shared.clone() else {
            return Ok(());
        };
        let stage = shared.stage();
        if matches!(
            stage,
            window_acceptance::Stage::Done | window_acceptance::Stage::Main
        ) {
            return Ok(());
        }
        if shared
            .0
            .lock()
            .is_ok_and(|s| s.phase_started.elapsed() > std::time::Duration::from_secs(10))
        {
            if stage == window_acceptance::Stage::AwaitingShown {
                let nav = self.nav_mgr.navigation.as_ref();
                let publication = w.content_accessibility_publication();
                let text_size_targets: Vec<String> = publication
                    .as_ref()
                    .map(|p| {
                        p.nodes()
                            .iter()
                            .filter(|n| n.label == "文字大小")
                            .map(|n| {
                                format!(
                                    "label={:?},role={:?},enabled={},owner={:?}",
                                    n.label,
                                    n.role,
                                    n.enabled,
                                    p.owner(n.key).map(|owner| owner.0)
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let text_field_count = publication.as_ref().map_or(0, |p| {
                    p.nodes()
                        .iter()
                        .filter(|n| n.role == tekes_ui_platform_macos::AccessibilityRole::TextField)
                        .count()
                });
                let text_fields: Vec<String> = publication
                    .as_ref()
                    .map(|p| {
                        p.nodes()
                            .iter()
                            .filter(|n| {
                                n.role == tekes_ui_platform_macos::AccessibilityRole::TextField
                            })
                            .take(12)
                            .map(|n| {
                                format!(
                                    "label={:?},role={:?},enabled={},owner={:?}",
                                    n.label,
                                    n.role,
                                    n.enabled,
                                    p.owner(n.key).map(|owner| owner.0)
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                eprintln!(
                    "SETTINGS_ACCEPTANCE_WAIT_TIMEOUT phase=AwaitingShown nav_present={} nav_busy={} nav_input_open={} nav_error={:?} active={} key={} occluded={} publication_present={} publication_current={} publication_valid={} publication_nodes={} text_size_targets={:?} text_field_count={} text_fields_first12={:?}",
                    nav.is_some(),
                    nav.is_some_and(|n| n.busy),
                    nav.is_some_and(|n| n.host.input_open),
                    nav.and_then(|n| n.error.as_deref()),
                    w.is_active(),
                    w.is_key_window(),
                    w.is_occluded(),
                    publication.is_some(),
                    publication.as_ref().is_some_and(|p| p.is_current()),
                    publication.as_ref().is_some_and(|p| p.is_valid()),
                    publication.as_ref().map_or(0, |p| p.nodes().len()),
                    text_size_targets,
                    text_field_count,
                    text_fields
                );
            }
            if stage == window_acceptance::Stage::Saving {
                let state = self.settings_mgr.settings.as_ref().unwrap().borrow();
                eprintln!(
                    "SETTINGS_ACCEPTANCE_WAIT_TIMEOUT phase=Saving input_route={} dirty={} blocked={} original_source={:?} undo_target={:?}",
                    self.toolbar_mgr.toolbar_index,
                    state.draft.dirty(),
                    state.blocked(),
                    state.toolbar_source,
                    self.acceptance_settings_undo_target()
                );
            }
            shared.fail(format!("10s timeout in {stage:?}"));
            w.close();
            if let Ok(s) = shared.0.lock()
                && let Some(wake) = &s.parent_wake
            {
                let _ = wake.wake();
            }
            return Ok(());
        }
        if stage == window_acceptance::Stage::Failed {
            w.close();
            if let Ok(s) = shared.0.lock()
                && let Some(wake) = &s.parent_wake
            {
                let _ = wake.wake();
            }
            return Ok(());
        }
        if shared
            .0
            .lock()
            .is_ok_and(|s| s.started.elapsed() > std::time::Duration::from_secs(30))
        {
            shared.fail("30s total acceptance timeout");
            w.close();
            return Ok(());
        }
        if let Ok(mut result) = shared.0.lock() {
            result.child_wake = Some(w.wake_proxy());
        }
        let publication = w.content_accessibility_publication();
        match stage {
            window_acceptance::Stage::AwaitingShown => {
                let options = self
                    .settings_mgr
                    .settings_options
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("acceptance settings options absent"))?;
                let field = options
                    .schema
                    .settings
                    .iter()
                    .find(|f| f.label == "文字大小")
                    .ok_or_else(|| {
                        anyhow::anyhow!("acceptance requires demo text-size field `文字大小`")
                    })?;
                let nav_ready = self
                    .nav_mgr
                    .navigation
                    .as_ref()
                    .is_some_and(|nav| nav.host.input_open && !nav.busy && nav.error.is_none());
                if !w.is_active() || !w.is_key_window() || w.is_occluded() || !nav_ready {
                    w.request_redraw();
                    return Ok(());
                }
                let Some(publication) = publication else {
                    w.request_redraw();
                    return Ok(());
                };
                if !publication.is_current() || !publication.is_valid() {
                    w.request_redraw();
                    return Ok(());
                }
                let owner =
                    tekes_ui_macos_bridge::content_accessibility::ContentAccessibilityOwner(2);
                let Some(node) = publication.nodes().iter().find(|n| {
                    n.label == field.label
                        && n.enabled
                        && n.role == tekes_ui_platform_macos::AccessibilityRole::TextField
                        && publication.owner(n.key) == Some(owner)
                }) else {
                    w.request_redraw();
                    return Ok(());
                };
                let original = self
                    .settings_mgr
                    .settings
                    .as_ref()
                    .unwrap()
                    .borrow()
                    .draft
                    .display(field);
                let current: i64 = original.parse().map_err(|_| {
                    anyhow::anyhow!("text-size AX value is not integer: {original}")
                })?;
                let edited = if current + 10 <= 300 {
                    current + 10
                } else {
                    current - 10
                };
                {
                    let mut result = shared
                        .0
                        .lock()
                        .map_err(|e| anyhow::anyhow!("acceptance lock: {e}"))?;
                    result.child_window = Some(w.native_window_number());
                    result.mode = Some(options.display_mode);
                    result.field_path = field.path.clone();
                    result.original = Some(original);
                    result.edited = Some(edited.to_string());
                    result.stage = window_acceptance::Stage::Shown;
                    result.phase_started = std::time::Instant::now();
                }
                eprintln!(
                    "SETTINGS_ACCEPTANCE_SHOWN parent_window={} child_window={} active={} key={} occluded={} ax_nodes={} mode={:?} physical_input=false",
                    shared.0.lock().unwrap().parent_window,
                    w.native_window_number(),
                    w.is_active(),
                    w.is_key_window(),
                    w.is_occluded(),
                    publication.nodes().len(),
                    options.display_mode
                );
                self.event(
                    Event::Accessibility {
                        target: node.key,
                        action: tekes_ui_platform_macos::AccessibilityAction::Focus,
                    },
                    w,
                )?;
                w.request_redraw();
            }
            window_acceptance::Stage::Shown => {
                let Some(publication) = publication else {
                    return Ok(());
                };
                let node = publication
                    .nodes()
                    .iter()
                    .find(|n| {
                        n.label == "文字大小"
                            && n.enabled
                            && n.role == tekes_ui_platform_macos::AccessibilityRole::TextField
                    })
                    .ok_or_else(|| anyhow::anyhow!("Settings AX field disappeared after Focus"))?;
                self.event(
                    Event::Accessibility {
                        target: node.key,
                        action: tekes_ui_platform_macos::AccessibilityAction::Focus,
                    },
                    w,
                )?;
                self.event(
                    Event::TextCommand(tekes_ui_platform_macos::TextEditCommand::SelectAll),
                    w,
                )?;
                shared.transition(window_acceptance::Stage::Editing);
                w.request_redraw();
            }
            window_acceptance::Stage::Editing => {
                let value = shared
                    .0
                    .lock()
                    .unwrap()
                    .edited
                    .clone()
                    .ok_or_else(|| anyhow::anyhow!("acceptance edited value missing"))?;
                self.event(
                    Event::TextCommit {
                        text: value,
                        replacement: None,
                    },
                    w,
                )?;
                self.event(
                    Event::TextCommand(tekes_ui_platform_macos::TextEditCommand::InsertNewline),
                    w,
                )?;
                shared.transition(window_acceptance::Stage::Saving);
                w.request_redraw();
            }
            window_acceptance::Stage::Saving => {
                let options = self
                    .settings_mgr
                    .settings_options
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("acceptance settings options absent"))?;
                let (field_path, edited) = {
                    let s = shared.0.lock().unwrap();
                    (s.field_path.clone(), s.edited.clone().unwrap())
                };
                let source = match std::fs::read_to_string(&options.file) {
                    Ok(source) => source,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        w.request_redraw();
                        return Ok(());
                    }
                    Err(e) => return Err(anyhow::anyhow!("read settings file: {e}")),
                };
                let saved = window_acceptance::read_integer_override(&source, &field_path)
                    .map_err(anyhow::Error::msg)?;
                let clean = self
                    .settings_mgr
                    .settings
                    .as_ref()
                    .is_some_and(|s| !s.borrow().draft.dirty() && !s.borrow().blocked());
                if saved.as_deref() == Some(edited.as_str())
                    && clean
                    && let Some((presenter, undo)) = self.acceptance_settings_undo_target()
                {
                    eprintln!(
                        "SETTINGS_ACCEPTANCE_SAVED path={} value={} draft_clean=true undo_enabled=true undo_presenter={} input_route={} original_source={:?}",
                        options.file.display(),
                        edited,
                        presenter,
                        self.toolbar_mgr.toolbar_index,
                        self.settings_mgr
                            .settings
                            .as_ref()
                            .unwrap()
                            .borrow()
                            .toolbar_source
                    );
                    shared.transition(window_acceptance::Stage::Undoing);
                    let point = tekes_ui_platform_macos::Point {
                        x: undo.center().x as f64,
                        y: undo.center().y as f64,
                    };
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
                        self.event(
                            Event::Mouse(tekes_ui_platform_macos::MouseEvent {
                                kind,
                                position: point,
                                modifiers: tekes_ui_platform_macos::Modifiers::default(),
                            }),
                            w,
                        )?;
                    }
                    shared.transition(window_acceptance::Stage::Restoring);
                } else {
                    // Observe the current post-save toolbar projection on the
                    // next actual paint, without relying on unrelated animation.
                    w.request_redraw();
                }
            }
            window_acceptance::Stage::Undoing => {
                w.request_redraw();
            }
            window_acceptance::Stage::Restoring => {
                let options = self
                    .settings_mgr
                    .settings_options
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("acceptance settings options absent"))?;
                let s = shared.0.lock().unwrap();
                let original = s
                    .original
                    .clone()
                    .ok_or_else(|| anyhow::anyhow!("acceptance original value missing"))?;
                let source = match std::fs::read_to_string(&options.file) {
                    Ok(source) => source,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
                    Err(e) => return Err(e.into()),
                };
                let field = options
                    .schema
                    .settings
                    .iter()
                    .find(|f| f.label == "文字大小")
                    .ok_or_else(|| anyhow::anyhow!("text-size field disappeared"))?;
                let saved = window_acceptance::read_integer_override(&source, &s.field_path)
                    .map_err(anyhow::Error::msg)?
                    .unwrap_or_else(|| field.display(&field.default));
                let (form_value, edit, clean) = {
                    let settings = self.settings_mgr.settings.as_ref().unwrap().borrow();
                    let edit = settings.form.host().semantics().iter().find_map(|node| {
                        if node.semantics.name != field.label { return None; }
                        settings.form.host().get(node.id)
                            .and_then(|n| n.component::<tekes_ui_controls::composition::NumberFieldContent>())
                            .map(|number| number.edit_state())
                    }).ok_or_else(|| anyhow::anyhow!("actual Settings NumberField absent"))?;
                    (
                        settings.draft.display(field),
                        edit,
                        !settings.draft.dirty() && !settings.blocked(),
                    )
                };
                drop(s);
                if saved == original
                    && form_value == original
                    && edit.text == format!("{original}{}", field.suffix)
                    && !edit.dirty
                    && !edit.composing
                    && clean
                {
                    eprintln!(
                        "SETTINGS_ACCEPTANCE_UNDO_RESTORED path={} value={} form_value={} field_text={:?} draft_clean=true",
                        options.file.display(),
                        saved,
                        form_value,
                        edit.text
                    );
                    let mode = shared.0.lock().unwrap().mode.unwrap();
                    if mode == crate::SettingsDisplayMode::Exclusive {
                        let back = publication
                            .as_ref()
                            .and_then(|p| {
                                p.nodes()
                                    .iter()
                                    .find(|n| n.label == "Back" || n.label == "返回")
                            })
                            .ok_or_else(|| {
                                anyhow::anyhow!("published original Settings Back action absent")
                            })?;
                        shared.transition(window_acceptance::Stage::Closing);
                        self.event(
                            Event::Accessibility {
                                target: back.key,
                                action: tekes_ui_platform_macos::AccessibilityAction::Press,
                            },
                            w,
                        )?;
                    } else {
                        shared.transition(window_acceptance::Stage::Closing);
                        self.event(Event::CloseRequested, w)?;
                    }
                    if let Some(wake) = shared.0.lock().unwrap().parent_wake.clone() {
                        let _ = wake.wake();
                    }
                } else {
                    w.request_redraw();
                }
            }
            window_acceptance::Stage::Closing => {}
            _ => {}
        }
        Ok(())
    }

    pub(super) fn draw_settings(&mut self, w: &Window) -> Result<()> {
        let redraw_generation = w.redraw_generation();
        let progress = self.layout.sidebar_motion.sample(
            self.layout.motion_epoch.elapsed(),
            self.layout.reduced_motion,
            w.is_active(),
        )?;
        let transitioning = self.layout.sidebar_motion.needs_frame();
        let shared_settings = self.settings_mgr.settings.as_ref().unwrap().clone();
        let mut state = shared_settings.borrow_mut();
        let settings = &mut *state;
        settings.poll(w.wake_proxy())?;
        settings.sidebar.sync_search()?;
        self.sync_settings_display(w)?;
        if !settings.open {
            w.close();
            return Ok(());
        }
        let palette = self.palette();
        let navigation = self.nav_mgr.navigation.as_mut().unwrap();
        if self
            .nav_mgr
            .navigation_ack
            .as_ref()
            .is_some_and(|ack| ack.try_recv().is_ok())
        {
            self.nav_mgr.navigation_ack = None;
            self.nav_mgr.navigation_order = None;
            navigation.published()?;
        }
        if let Err(error) = navigation.poll() {
            host_diag!("SETTINGS_NAV_ERROR {error:#}");
        }
        if self.nav_mgr.navigation_order.is_none()
            && let Some(publication) = &navigation.publication
        {
            if let Some(target) = publication.target() {
                ensure!(
                    target.route == "settings-item",
                    "route not installed in Settings"
                );
                let item = target
                    .params
                    .get("item_id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| anyhow::anyhow!("missing Settings item"))?;
                settings.select(item)?;
            }
            self.nav_mgr.navigation_order = Some(vec![]);
        }
        self.text.scale = w.scale() as f32;
        let size = w.size();
        let whole = Rect::new(0., 0., size.width as f32, size.height as f32);
        let mut scene = Scene::new();
        let mut toolbar_scene = Scene::new();
        scene.push_quad(Quad::new(whole, super::surface_ground(palette, "canvas")));
        self.layout.outer.min_pane = 160.;
        // Arrange now; paint only after current toolbar hit regions are known.
        let layout = self
            .layout
            .outer_view
            .arrange(&mut self.layout.outer, whole, None);
        let frames = presented_frames(
            &[layout.leading.frame(), layout.trailing.frame()],
            whole,
            progress,
            w.scale() as f32,
        );
        self.settings_mgr.settings_frames = frames.clone();
        let renderer = self.renderer.as_mut().unwrap();

        let measured = ToolbarControl::window().row_height(&mut self.text);
        let native_center = w.set_toolbar_row_height(f64::from(measured));
        let (native, leading) = w.titlebar_safe_area();
        let (top, row_y, paint) = window_toolbar_geometry(
            native as f32,
            measured,
            native_center.map(|y| y as f32),
            w.scale() as f32,
        );
        self.settings_mgr.settings_top = top;
        let controls_floor = native_center.map_or(0., |center| 2. * center as f32);
        if self.settings_mgr.settings_back {
            settings.sidebar.set_back_template_icon("tekes-back")?;
        }
        let breadcrumb = settings.breadcrumb();
        let _ = navigation;
        let _ = renderer;
        let form_content = content_geometry(
            frames[1],
            settings_content_inset(
                frames[1],
                whole,
                measured,
                row_y,
                paint,
                controls_floor,
                leading as f32,
            ),
        );
        let _ = settings;
        drop(state);
        self.sync_toolbar(
            w,
            whole,
            &frames,
            window_toolbar_mount::ToolbarBand {
                y: row_y,
                height: paint,
                native_leading: leading as f32,
            },
            breadcrumb,
        )?;
        for panel in &mut self.panel_mgr.panels {
            with_content_icons(
                self.renderer.as_mut().unwrap(),
                &mut panel.mounted_toolbar.icons,
                &mut self.text,
                |text| {
                    panel
                        .mounted_toolbar
                        .host
                        .render(&mut toolbar_scene, text, palette)
                        .map_err(|e| anyhow::anyhow!("settings container toolbar: {e:?}"))
                },
            )?;
        }
        // Activity on intervening input/focus events must use this same layout,
        // including the sidebar's existing 32pt drawable threshold.
        self.panel_mgr.panels[0].bounds = frames[0];
        self.panel_mgr.panels[0].logically_visible = frames[0].size.width > 32.;
        self.panel_mgr.panels[1].bounds = frames[1];
        let panel = &mut self.panel_mgr.panels[1];
        let local = panel.local.as_mut().unwrap();
        local.set_active(w.is_active());
        local.set_inherited_surface("canvas");
        let context = crate::ContainerRenderContext {
            renderer: self.renderer.as_mut().unwrap(),
            frame: tekes_ui_settings::SettingsForm::body_rect(&mut self.text, form_content),
            clip: form_content,
            scale: self.text.scale,
            motion: tekes_ui_controls::ButtonTextRenderer::motion_context(&self.text),
            palette,
        };
        scene.push_quad(Quad::new(
            frames[1],
            super::surface_ground(palette, "canvas"),
        ));
        render_local_content(
            local,
            &mut panel.content_icons,
            &mut self.text,
            &mut scene,
            context,
        )?;
        let mut sidebar_content_rect = None;
        if frames[0].size.width > 32. {
            // The sidebar owns its fixed header and scrolling List padding,
            // just like Gallery navigation. Do not inset its List a second time.
            let rect = content_geometry(
                frames[0],
                settings_content_inset(
                    frames[0],
                    whole,
                    measured,
                    row_y,
                    paint,
                    controls_floor,
                    leading as f32,
                ),
            );
            sidebar_content_rect = Some(rect);
            scene.push_quad(Quad::new(
                frames[0],
                super::surface_ground(palette, "sidebar"),
            ));
            self.panel_mgr.panels[0].bounds = frames[0];
            let panel = &mut self.panel_mgr.panels[0];
            let local = panel.local.as_mut().unwrap();
            local.set_active(w.is_active());
            local.set_inherited_surface("sidebar");
            let context = crate::ContainerRenderContext {
                renderer: self.renderer.as_mut().unwrap(),
                frame: rect,
                clip: rect,
                scale: self.text.scale,
                motion: tekes_ui_controls::ButtonTextRenderer::motion_context(&self.text),
                palette,
            };
            render_local_content(
                local,
                &mut panel.content_icons,
                &mut self.text,
                &mut scene,
                context,
            )?;
        } else if let Some(local) = &mut self.panel_mgr.panels[0].local {
            local.set_active(false);
        }
        for panel in &mut self.panel_mgr.panels {
            if panel.bounds.size.width > 0.
                && let Some(local) = &mut panel.local
            {
                local.paint_help_overlay(&mut scene, &mut self.text, whole, palette);
            }
        }
        let row = Rect::new(whole.min_x(), row_y, whole.size.width, paint);
        let mut toolbar_controls = self
            .panel_mgr
            .panels
            .iter()
            .flat_map(|p| p.mounted_toolbar.host.content_host().pointer_regions())
            .collect::<Vec<_>>();
        if leading > 0. {
            toolbar_controls.push(Rect::new(0., row_y, leading as f32, paint));
        }
        self.layout
            .outer_view
            .set_toolbar_region(Some(row), &toolbar_controls, &mut self.text);
        if self.layout.leading_visible && !transitioning {
            self.layout.outer_view.paint_presented_divider(
                &mut scene,
                &self.layout.outer,
                toolbar_divider_frame(layout.divider.frame(), row_y),
                palette,
                w.scale() as f32,
            );
        }
        // The shared ToolbarHost render includes help and all original overlays.
        // Composite that complete toolbar layer above ordinary content.
        for primitive in toolbar_scene.primitives() {
            scene.push(primitive.clone());
        }

        let renderer = self.renderer.as_mut().unwrap();
        renderer.resize(w.drawable_size(), w.scale() as f32);
        renderer.render(
            &scene,
            &mut self.text.atlas,
            super::surface_ground(palette, "canvas"),
        )?;
        w.satisfy_pending_redraw(redraw_generation);
        if self.nav_mgr.navigation_order.is_some() && self.nav_mgr.navigation_ack.is_none() {
            let (tx, rx) = mpsc::sync_channel(1);
            self.completion
                .as_ref()
                .unwrap()
                .try_send(tx)
                .map_err(|_| anyhow::anyhow!("Settings GPU completion queue full"))?;
            self.nav_mgr.navigation_ack = Some(rx);
        }
        let input_open = self
            .nav_mgr
            .navigation
            .as_ref()
            .is_some_and(|n| n.host.input_open && !n.busy)
            && !shared_settings.borrow().restoring();
        let active = w.is_active();
        w.set_content_accessibility_publication(
            self.content_accessibility_publication(active && input_open),
        );
        w.set_text_input_state(if active && input_open {
            crate::columns::text_state(
                self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                    .mounted_toolbar
                    .host
                    .content_host(),
            )
            .or_else(|| {
                (!self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                    .mounted_toolbar
                    .modal()
                    && self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                        .mounted_toolbar
                        .host
                        .content_host()
                        .focused()
                        .is_none())
                .then(|| {
                    self.settings_mgr
                        .settings
                        .as_ref()
                        .unwrap()
                        .borrow()
                        .text_state()
                })
                .flatten()
            })
        } else {
            None
        });
        self.settings_mgr.last_cursor_clips = Some((
            form_content,
            sidebar_content_rect,
            input_open,
            transitioning,
        ));
        if !w.is_scrolling() {
            self.sync_settings_cursor_regions(w);
        }
        let acceptance_animating = {
            #[cfg(feature = "window-acceptance")]
            {
                self.diagnostics
                    .acceptance_shared
                    .as_ref()
                    .is_some_and(|s| {
                        !matches!(
                            s.stage(),
                            window_acceptance::Stage::Done | window_acceptance::Stage::Failed
                        )
                    })
            }
            #[cfg(not(feature = "window-acceptance"))]
            {
                false
            }
        };
        let animate = (acceptance_animating
            || self.layout.sidebar_motion.needs_frame()
            || self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .host
                .needs_render()
            || self.text.animation_requested()
            || self
                .settings_mgr
                .settings
                .as_ref()
                .unwrap()
                .borrow()
                .needs_frame())
            && active;
        if !w.set_animating(animate) && animate {
            w.request_redraw();
        }
        Ok(())
    }

    fn settings_shell_event(&mut self, event: &Event, w: &Window) -> Result<bool> {
        let Event::Mouse(mouse) = event else {
            return Ok(false);
        };
        if !w.is_active() {
            return Ok(true);
        }
        let p = Point::new(mouse.position.x as f32, mouse.position.y as f32);
        let handled = match mouse.kind {
            MouseEventKind::Down {
                button: MouseButton::Left,
                click_count,
            } => {
                if self.layout.leading_visible
                    && !self.layout.sidebar_motion.needs_frame()
                    && self
                        .layout
                        .outer_view
                        .pointer_down(p, &mut self.layout.outer)
                {
                    self.layout.drag_split = Some(0);
                    true
                } else if p.y < self.settings_mgr.settings_top {
                    if click_count == 2 {
                        w.try_titlebar_double_click();
                    } else {
                        w.try_begin_titlebar_drag();
                    }
                    true
                } else {
                    false
                }
            }
            MouseEventKind::Up {
                button: MouseButton::Left,
                ..
            } if self.layout.drag_split.take().is_some() => {
                self.layout.outer_view.pointer_up(&mut self.layout.outer);
                true
            }
            MouseEventKind::Dragged {
                button: MouseButton::Left,
            } if self.layout.drag_split == Some(0) => {
                self.layout
                    .outer_view
                    .pointer_move(p, &mut self.layout.outer);
                true
            }
            _ => false,
        };
        if handled {
            w.request_redraw();
        }
        Ok(handled)
    }

    fn is_settings_gated_event(event: &Event) -> bool {
        matches!(
            event,
            Event::Mouse(_)
                | Event::Key(_)
                | Event::Accessibility { .. }
                | Event::TextKey(_)
                | Event::TextCommit { .. }
                | Event::TextPreedit { .. }
                | Event::TextUnmark
                | Event::TextCommand(_)
        )
    }

    fn settings_restoring_blocks(&self, event: &Event) -> bool {
        self.settings_mgr
            .settings
            .as_ref()
            .is_some_and(|s| s.borrow().restoring())
            && Self::is_settings_gated_event(event)
    }

    fn settings_nav_blocks_flag(nav_blocked: bool, event: &Event) -> bool {
        nav_blocked && Self::is_settings_gated_event(event)
    }

    fn settings_nav_blocks(&self, event: &Event) -> bool {
        let nav_blocked = self
            .nav_mgr
            .navigation
            .as_ref()
            .is_some_and(|n| n.busy || !n.host.input_open);
        Self::settings_nav_blocks_flag(nav_blocked, event)
    }

    fn settings_form_clipboard_event(
        &mut self,
        command: SettingsClipboardCommand,
        settings: &mut crate::settings::SettingsSurface,
        clipboard: &dyn tekes_ui_module_runtime::ContentClipboard,
    ) -> Option<ContentEvent> {
        let snapshot = settings
            .form
            .with_host_mut(|host| {
                host.with_text_input(&mut self.text, |h| h.claim_clipboard_input())
            })
            .ok()
            .flatten()?;
        let utf16: Vec<u16> = snapshot.text.encode_utf16().collect();
        if snapshot.selection.start > snapshot.selection.end || snapshot.selection.end > utf16.len()
        {
            return None;
        }
        let selected = String::from_utf16(&utf16[snapshot.selection.clone()]).ok()?;
        match command {
            SettingsClipboardCommand::Paste => {
                if snapshot.read_only {
                    return None;
                }
                clipboard.clipboard_text().map(|text| ContentEvent::Commit {
                    text,
                    replacement: None,
                })
            }
            SettingsClipboardCommand::Copy => {
                if !snapshot.selection.is_empty() {
                    clipboard.set_clipboard_text(&selected);
                }
                None
            }
            SettingsClipboardCommand::Cut => {
                if snapshot.read_only || snapshot.selection.is_empty() {
                    return None;
                }
                clipboard.set_clipboard_text(&selected);
                Some(ContentEvent::Commit {
                    text: String::new(),
                    replacement: Some(snapshot.selection),
                })
            }
        }
    }

    pub(super) fn settings_event(&mut self, event: &Event, w: &mut Window) -> Result<bool> {
        if self.settings_restoring_blocks(event) {
            return Ok(true);
        }
        if self.settings_shell_event(event, w)? {
            return Ok(true);
        }
        if self.settings_nav_blocks(event) {
            return Ok(true);
        }
        if let Event::TextKey(tekes_ui_platform_macos::TextKeyEvent::Finished { context, .. }) =
            event
            && let Some(ControlKey::Tab { reverse }) = toolbar_key(context.key.clone()).key
            && !context.key.modifiers.command
            && !context.key.modifiers.control
            && !context.key.modifiers.alt
            && self.open_toolbar().is_none()
        {
            let event = window_toolbar_mount::native_toolbar_event(event).unwrap();
            self.settings_scope_tab(reverse, &event)?;
            w.set_text_input_state(
                self.settings_mgr
                    .settings
                    .as_ref()
                    .unwrap()
                    .borrow()
                    .text_state(),
            );
            w.request_redraw();
            return Ok(true);
        }
        if let Event::TextCommand(command) = event
            && matches!(
                command,
                tekes_ui_platform_macos::TextEditCommand::InsertTab
                    | tekes_ui_platform_macos::TextEditCommand::InsertBacktab
            )
            && self.open_toolbar().is_none()
        {
            self.settings_scope_tab(
                *command == tekes_ui_platform_macos::TextEditCommand::InsertBacktab,
                &ContentEvent::TextCommand(tekes_ui_macos_bridge::translate_text_command(*command)),
            )?;
            w.set_text_input_state(
                self.settings_mgr
                    .settings
                    .as_ref()
                    .unwrap()
                    .borrow()
                    .text_state(),
            );
            w.request_redraw();
            return Ok(true);
        }
        let cancel_search = matches!(event, Event::Key(key)
            if key.kind == KeyEventKind::Down && key.key_code == 53)
            || matches!(
                event,
                Event::TextCommand(tekes_ui_platform_macos::TextEditCommand::CancelOperation)
            );
        if cancel_search
            && self
                .settings_mgr
                .settings
                .as_ref()
                .is_some_and(|state| state.borrow().sidebar.host().focused().is_some())
            && self
                .settings_mgr
                .settings
                .as_ref()
                .unwrap()
                .borrow_mut()
                .sidebar
                .cancel_search()?
        {
            w.set_text_input_state(None);
            w.request_redraw();
            return Ok(true);
        }
        // Header search is an original local editor, using the same text/IME
        // and clipboard adapter as every ordinary Container, not the form draft.
        let sidebar_editor = self
            .settings_mgr
            .settings
            .as_ref()
            .is_some_and(|s| s.borrow().sidebar.host().focused_text().is_some());
        if sidebar_editor
            && matches!(
                event,
                Event::Key(_)
                    | Event::TextKey(_)
                    | Event::TextCommit { .. }
                    | Event::TextPreedit { .. }
                    | Event::TextUnmark
                    | Event::TextCommand(_)
            )
        {
            self.layout.focused = 0;
            if self.local_content_event(event, w)? {
                self.settings_mgr
                    .settings
                    .as_ref()
                    .unwrap()
                    .borrow_mut()
                    .sidebar
                    .sync_search()?;
                self.draw(w)?;
                return Ok(true);
            }
        }
        let shared_settings = self.settings_mgr.settings.as_ref().unwrap().clone();
        let mut state = shared_settings.borrow_mut();
        let settings = &mut *state;
        let mut intents = vec![];
        let mut routed = None;
        let mut sidebar_routed = None;
        match event {
            Event::Mouse(m) if w.is_active() => {
                let p = Point::new(m.position.x as f32, m.position.y as f32);
                if matches!(m.kind, MouseEventKind::Down { .. }) {
                    let sidebar = self.layout.leading_visible
                        && self
                            .settings_mgr
                            .settings_frames
                            .first()
                            .is_some_and(|r| r.contains(p));
                    self.settings_mgr.settings_pointer = Some(sidebar);
                    if sidebar {
                        settings.form.focus(None, false);
                    } else {
                        settings.sidebar.focus(None, false);
                    }
                }
                if self.settings_mgr.settings_pointer == Some(true) {
                    sidebar_routed = Some(toolbar_pointer(*m));
                } else {
                    routed = Some(toolbar_pointer(*m));
                }
                if matches!(m.kind, MouseEventKind::Up { .. }) {
                    self.settings_mgr.settings_pointer = None;
                }
            }
            Event::Scroll(s) if w.is_active() => {
                let scroll = ContentEvent::Scroll {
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
                    time: if s.timestamp > 0.0 {
                        s.timestamp
                    } else {
                        self.layout.motion_epoch.elapsed().as_secs_f64()
                    },
                };
                if self.layout.leading_visible
                    && self.settings_mgr.settings_frames.first().is_some_and(|r| {
                        r.contains(Point::new(s.position.x as f32, s.position.y as f32))
                    })
                {
                    sidebar_routed = Some(scroll);
                } else {
                    routed = Some(scroll);
                }
            }
            Event::Key(key)
                if w.is_active()
                    && settings.sidebar.host().focused().is_some()
                    && !key.modifiers.command
                    && key.key_code != 53 =>
            {
                sidebar_routed = Some(ContentEvent::KeyInput(toolbar_key(key.clone())));
            }
            Event::Key(key) if w.is_active() => {
                let composing = settings
                    .form
                    .host()
                    .focused_text()
                    .is_some_and(|s| s.marked().is_some());
                if key.kind == KeyEventKind::Down && key.modifiers.command {
                    let shortcut = key.characters_ignoring_modifiers.to_ascii_lowercase();
                    if settings.form.host().focused_text().is_some() {
                        match shortcut.as_str() {
                            "a" => {
                                routed = Some(ContentEvent::TextCommand(
                                    tekes_ui_controls::TextEditCommand::SelectAll,
                                ));
                            }
                            "z" => {
                                routed = Some(ContentEvent::TextCommand(if key.modifiers.shift {
                                    tekes_ui_controls::TextEditCommand::Redo
                                } else {
                                    tekes_ui_controls::TextEditCommand::Undo
                                }));
                            }
                            "c" | "x" | "v" => {
                                if let Some(cmd) = settings_clipboard_command(event) {
                                    routed = self.settings_form_clipboard_event(cmd, settings, w);
                                }
                            }
                            _ => {
                                routed = Some(ContentEvent::KeyInput(toolbar_key(key.clone())));
                            }
                        }
                    } else if shortcut == "z" {
                        if let Some(source) = settings.toolbar_source.clone() {
                            settings.undo_action(
                                if key.modifiers.shift {
                                    crate::settings_undo::REDO
                                } else {
                                    crate::settings_undo::UNDO
                                },
                                &source,
                            )?;
                        }
                    } else {
                        routed = Some(ContentEvent::KeyInput(toolbar_key(key.clone())));
                    }
                } else if key.kind == KeyEventKind::Down
                    && key.key_code == 53
                    && !composing
                    && !settings.form.has_open_menu()
                    && !settings.form.number_editing()
                {
                    intents.push(FormIntent::Cancel);
                } else {
                    routed = Some(ContentEvent::KeyInput(toolbar_key(key.clone())));
                }
            }
            Event::TextKey(marker) => {
                routed = window_toolbar_mount::native_toolbar_event(&Event::TextKey(marker.clone()))
            }
            Event::TextCommit { text, replacement } => {
                routed = Some(ContentEvent::Commit {
                    text: text.clone(),
                    replacement: replacement.clone(),
                })
            }
            Event::TextPreedit {
                text,
                selection,
                clauses,
                replacement,
            } => {
                routed = Some(ContentEvent::Preedit {
                    text: text.clone(),
                    selection: selection.clone(),
                    clauses: clauses.clone(),
                    replacement: replacement.clone(),
                })
            }
            Event::TextUnmark => routed = Some(ContentEvent::Unmark),
            Event::TextCommand(tekes_ui_platform_macos::TextEditCommand::CancelOperation)
                if !settings.form.number_editing()
                    && !settings.form.has_open_menu()
                    && settings
                        .form
                        .host()
                        .focused_text()
                        .is_none_or(|s| s.marked().is_none()) =>
            {
                intents.push(FormIntent::Cancel)
            }
            Event::TextCommand(command) => match command {
                tekes_ui_platform_macos::TextEditCommand::Copy
                | tekes_ui_platform_macos::TextEditCommand::Cut
                | tekes_ui_platform_macos::TextEditCommand::Paste => {
                    if let Some(cmd) = settings_clipboard_command(event) {
                        routed = self.settings_form_clipboard_event(cmd, settings, w);
                    }
                }
                _ => {
                    routed = Some(ContentEvent::TextCommand(
                        tekes_ui_macos_bridge::translate_text_command(*command),
                    ));
                }
            },
            Event::Accessibility { target, action } => {
                let Some(publication) = w.content_accessibility_publication() else {
                    return Ok(false);
                };
                let Some(owner) = publication.owner(*target) else {
                    return Ok(false);
                };
                if !settings.accessibility_input(
                    &publication,
                    owner,
                    *target,
                    action.clone(),
                    self.layout.leading_visible,
                ) {
                    return Ok(true);
                }
                // Do not revoke any participating Host until publication.dispatch
                // has delivered successfully to its stamped original owner.
                if matches!(
                    action,
                    tekes_ui_platform_macos::AccessibilityAction::Focus
                        | tekes_ui_platform_macos::AccessibilityAction::Press
                ) {
                    self.set_toolbar_focus(None, false);
                    self.layout.focused = if owner.0 == 1 { 0 } else { 1 };
                }
                if owner.0 == 1 {
                    if let Some(entry) = settings.take_item_navigation()? {
                        if self
                            .nav_mgr
                            .navigation
                            .as_ref()
                            .is_some_and(|n| n.host.input_open && !n.busy)
                        {
                            self.nav_mgr.navigation.as_mut().unwrap().send(
                                crate::navigation::Command::Navigate(
                                    crate::navigation::Action::Push(entry),
                                ),
                            )?;
                        }
                    } else if settings.sidebar.take_back() {
                        settings.close_requested();
                    }
                } else {
                    intents.extend(
                        settings
                            .form
                            .collect(&settings.view_schema, &mut settings.draft),
                    );
                }
            }
            Event::Focus(false) => {
                settings.form.cancel_host();
                settings.flush(w.wake_proxy())?;
                w.set_content_accessibility_publication(None);
                w.set_text_input_state(None);
                return Ok(false);
            }
            Event::QuitRequested => {
                if settings.close_requested() {
                    w.close();
                } else {
                    settings.intents(vec![], w.wake_proxy())?;
                }
                w.request_redraw();
                return Ok(true);
            }
            Event::CloseRequested => {
                if settings.close_requested() {
                    w.close();
                } else {
                    settings.intents(vec![], w.wake_proxy())?;
                }
                w.request_redraw();
                return Ok(true);
            }
            Event::CaretBlink => {
                if w.is_active()
                    && settings
                        .text_state()
                        .is_some_and(|s| !s.read_only && s.selection.is_empty())
                {
                    drop(state);
                    self.text.0.caret_visible = !self.text.0.caret_visible;
                    w.request_redraw();
                } else {
                    drop(state);
                    self.text.0.caret_visible = true;
                }
                return Ok(true);
            }
            Event::Created
            | Event::Redraw
            | Event::Resized { .. }
            | Event::Wake
            | Event::AnimationFrame(_)
            | Event::Focus(true)
            | Event::SystemMotionChanged(_)
            | Event::SystemReduceTransparencyChanged(_)
            | Event::SystemFontScaleChanged(_)
            | Event::SystemAccentColorChanged(_) => return Ok(false),
            // No input or toolbar AX action may leak behind the Settings surface.
            _ => return Ok(true),
        }
        if let Some(event) = sidebar_routed {
            let _ = settings;
            drop(state);
            let entry = self.settings_sidebar_input(&event)?;
            state = shared_settings.borrow_mut();
            if let Some(entry) = entry {
                self.nav_mgr.navigation.as_mut().unwrap().send(
                    crate::navigation::Command::Navigate(crate::navigation::Action::Push(entry)),
                )?;
            }
        }
        if state.sidebar.take_back() {
            state.close_requested();
        }
        if let Some(event) = routed {
            drop(state);
            intents.extend(self.settings_form_input(&event)?.0);
            state = shared_settings.borrow_mut();
        }
        let settings = &mut *state;
        settings.edited();
        settings.intents(intents, w.wake_proxy())?;
        if !settings.open {
            w.close();
        }
        w.set_text_input_state(if settings.open {
            settings.text_state()
        } else {
            None
        });
        w.request_redraw();
        Ok(true)
    }
}

#[cfg(test)]
mod settings_geometry_tests {
    use super::*;

    #[test]
    fn settings_columns_start_after_visible_toolbar_and_native_control_floor() {
        let window = Rect::new(0., 0., 900., 640.);
        let (allocation, row_y, row_height) = window_toolbar_geometry(66., 42., Some(24.), 2.);
        let controls_floor = 48.;
        let sidebar = Rect::new(0., 0., 220., 640.);
        let form = Rect::new(220., 0., 680., 640.);

        assert_eq!(allocation, 66.);
        assert_eq!(
            settings_content_inset(
                sidebar,
                window,
                row_height,
                row_y,
                row_height,
                controls_floor,
                80.,
            ),
            controls_floor,
            "the sidebar clears native titlebar controls"
        );
        assert_eq!(
            settings_content_inset(
                form,
                window,
                row_height,
                row_y,
                row_height,
                controls_floor,
                80.,
            ),
            controls_floor,
            "both columns share the main AppHost control-safe boundary"
        );
    }
}

#[cfg(test)]
mod settings_theme_radio_width_tests {
    use super::*;
    use tekes_ui_controls::{TextSurfaceHost, composition::RadioGroupContent};

    #[test]
    fn direct_and_mounted_forms_share_scaled_geometry_focus_ax_and_footer() {
        use crate::settings::{SettingsSurface, SettingsWindow};
        use tekes_ui_controls::composition::ScrollContent;
        use tekes_ui_settings::{Draft, FileProvider, SettingsForm, Snapshot};
        let definition = include_str!("test_fixtures/layout.schema.toml");
        // Only the provider's lock file is created; no settings are loaded/saved.
        let directory = std::env::temp_dir().join(format!(
            "settings-body-contract-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        let path = directory.join("settings.toml");
        let options = SettingsWindow::from_toml(definition, path.clone()).unwrap();
        let provider = FileProvider::open(path, options.schema.namespace.clone()).unwrap();
        let mut surface = SettingsSurface::new(options, provider, Snapshot::default()).unwrap();
        let mut schema = surface.view_schema.clone();
        // A long label and enough original rows to require wrapping and scrolling.
        let field = schema.settings[0].clone();
        schema.settings = (0..12)
            .map(|i| {
                let mut field = field.clone();
                field.id = format!("body-field-{i}");
                field.path = vec![format!("body-field-{i}")];
                field.label =
                    "A longer settings label that wraps within a narrow allocation".into();
                field
            })
            .collect();
        let draft = Draft::new(Snapshot::default());
        surface.form = SettingsForm::new(&schema, &draft).unwrap();
        let state = std::rc::Rc::new(std::cell::RefCell::new(surface));
        let mut mounted = crate::LocalContainer::from_source(
            "settings-center",
            SettingsColumn {
                state: state.clone(),
                sidebar: false,
            },
        );
        let mut direct = SettingsForm::new(&schema, &draft).unwrap();
        let mut text = crate::text::Text::new();
        for scale in [1., 1.5] {
            text.set_body_size(tekes_ui_tokens::proposal::TextRole::UiBody.style().size * scale);
            for width in [320., 1200.] {
                let allocation = Rect::new(240., 72., width, 260.);
                let mount = state.borrow().form.host().semantic_mount(ComponentId(100));
                for scrolled in [false, true] {
                    direct
                        .render(
                            &mut Scene::new(),
                            &mut text,
                            allocation,
                            Theme::LIGHT.into(),
                        )
                        .unwrap();
                    render_settings_body(
                        &mut mounted,
                        &mut Scene::new(),
                        &mut text,
                        allocation,
                        Theme::LIGHT.into(),
                    )
                    .unwrap();
                    let mut state = state.borrow_mut();
                    state.form.with_host_mut(|host| {
                        let body = host.get(ComponentId(1)).unwrap().frame();
                        assert_eq!(body.size.width, width.min(560. * scale));
                        assert_eq!(
                            body.min_x(),
                            allocation.min_x() + (width - body.size.width) / 2.
                        );
                        // Includes wrapped label/row heights, controls, clips and AX bounds.
                        assert_eq!(host.semantics(), direct.host().semantics());
                        assert_eq!(host.focus_targets(), direct.host().focus_targets());
                        assert_eq!(host.semantic_mount(ComponentId(100)), mount);
                        let footer = host.get(ComponentId(12)).unwrap().frame();
                        assert!(footer.max_y() <= allocation.max_y());
                        let scroll = host.get(ComponentId(11)).unwrap().frame();
                        assert!(scroll.max_y() <= footer.min_y());
                        if !scrolled {
                            host.focus(Some(ComponentId(5)), true);
                            direct.focus(Some(ComponentId(5)), true);
                            let scroll_by = |h: &mut ContentHost| {
                                assert!(
                                    h.get_mut(ComponentId(11))
                                        .unwrap()
                                        .component_mut::<ScrollContent>()
                                        .unwrap()
                                        .scroll_by(0., 80.)
                                );
                            };
                            scroll_by(host);
                            direct.with_host_mut(scroll_by);
                        } else {
                            assert_eq!(host.focused(), Some(ComponentId(5)));
                            assert!(
                                host.get(ComponentId(11))
                                    .unwrap()
                                    .component::<ScrollContent>()
                                    .unwrap()
                                    .offset()
                                    .y
                                    > 0.
                            );
                        }
                    });
                }
            }
        }
        drop(mounted);
        drop(state);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn actual_core_text_theme_words_fit_the_shared_scaled_body() {
        let schema =
            tekes_ui_settings::Schema::parse(include_str!("test_fixtures/apphost.settings.toml"))
                .unwrap()
                .for_item("general/appearance")
                .unwrap();
        let field = schema
            .settings
            .iter()
            .find(|field| field.presentation == tekes_ui_settings::FieldPresentation::Radio)
            .unwrap();

        for scale in [1.0, 1.5, 3.0] {
            let mut text = crate::text::Text::new();
            text.set_body_size(tekes_ui_tokens::proposal::TextRole::UiBody.style().size * scale);
            let mut form = tekes_ui_settings::SettingsForm::new(
                &schema,
                &tekes_ui_settings::Draft::new(tekes_ui_settings::Snapshot::default()),
            )
            .unwrap();
            let frame = Rect::new(0., 0., 560. * scale, 500.);
            form.render(&mut Scene::new(), &mut text, frame, Theme::LIGHT.into())
                .unwrap();

            let radio = form
                .host()
                .get(ComponentId(100))
                .unwrap()
                .component::<RadioGroupContent>()
                .unwrap();
            let layout = radio.view().layout();
            assert_eq!(layout.labels.len(), field.options.len());
            assert!(
                layout
                    .labels
                    .iter()
                    .all(|label| label.min_y() == layout.labels[0].min_y()),
                "horizontal options retain a single aligned row"
            );
            assert!(layout.labels.last().unwrap().max_x() <= frame.max_x());
            for (index, option) in field.options.iter().enumerate() {
                let natural = text
                    .shape_label(
                        &option.label,
                        tekes_ui_tokens::proposal::TextRole::UiBody,
                        frame.size.width,
                        Default::default(),
                    )
                    .unwrap()
                    .paragraph()
                    .lines
                    .iter()
                    .map(|line| line.width_trimmed as f32)
                    .fold(0., f32::max);
                assert!(
                    layout.labels[index].size.width + 1. / 64. >= natural,
                    "at {:.0}% type scale, option {:?} needs {natural:.2}pt but its label slot is {:.2}pt",
                    scale * 100.,
                    option.label,
                    layout.labels[index].size.width
                );
            }
        }
    }
}

#[cfg(test)]
mod pinned_header_tests {
    use super::*;
    use tekes_ui_controls::composition::{ListContent, TextContent};

    // Same original Text + prepared IconImage lease adapter used by the
    // AppHost text/toolbar tests. Production supplies SvgIconCache's GPU service
    // through with_content_icons; this headless fixture validates catalog names.
    pub(super) struct HeaderIcons;
    impl tekes_ui_controls::layout_view::IconRenderer for HeaderIcons {
        fn leading_ink_inset(
            &mut self,
            name: &str,
        ) -> std::result::Result<f32, tekes_ui_controls::composition::IconRenderError> {
            let glyph = tekes_ui_icons::Glyph::named(name).unwrap();
            let tree =
                resvg::usvg::Tree::from_str(glyph.svg, &resvg::usvg::Options::default()).unwrap();
            Ok(tree.root().abs_stroke_bounding_box().left() / tree.size().width())
        }
        fn prepare_icon(
            &mut self,
            name: &str,
            _: f32,
            _: f32,
            _: Rgba,
        ) -> std::result::Result<
            tekes_ui_controls::composition::IconImage,
            tekes_ui_controls::composition::IconRenderError,
        > {
            assert!(tekes_ui_icons::Glyph::named(name).is_some());
            Ok(tekes_ui_controls::composition::IconImage::new(
                ImageId(99),
                std::rc::Rc::new(()),
            ))
        }
        fn draw_icon(&mut self, _: &mut Scene, _: &str, _: Rect, _: Rgba) {
            panic!("original Settings icons must retain their prepared image lease");
        }
    }
    pub(super) fn render_header(
        sidebar: &mut tekes_ui_settings::SettingsSidebar,
        text: &mut crate::text::Text,
        frame: Rect,
    ) -> Scene {
        let mut scene = Scene::new();
        sidebar
            .render(
                &mut scene,
                &mut tekes_ui_controls::composition::WithIconRenderer::new(text, &mut HeaderIcons),
                frame,
                Theme::LIGHT.into(),
            )
            .unwrap();
        scene
    }
    #[test]
    fn header_search_expands_in_place_and_keeps_original_editor_with_scrolling_list() {
        let schema = tekes_ui_settings::Schema::parse(include_str!(
            "test_fixtures/app-host-demo.settings.schema.toml"
        ))
        .unwrap();
        let mut sidebar = tekes_ui_settings::SettingsSidebar::new_with_back(&schema).unwrap();
        sidebar.set_back_icon(tekes_ui_scene::ImageId(777));
        let mut text = crate::text::Text::new();
        let frame = Rect::new(0., 0., 260., 180.);
        let draw = |s: &mut tekes_ui_settings::SettingsSidebar, t: &mut crate::text::Text| {
            render_header(s, t, frame);
        };
        draw(&mut sidebar, &mut text);
        let back = sidebar.back_button_frame().unwrap();
        assert!(sidebar.host().get(ComponentId(6)).is_none());
        let chip = sidebar.host().get(ComponentId(10)).unwrap().frame();
        let scroll = sidebar.host().get(ComponentId(1)).unwrap().frame();
        assert_eq!(
            back.min_x(),
            scroll.min_x() + tekes_ui_tokens::Spacing::Loose.value()
        );
        assert_eq!(back.center().y, chip.center().y);
        sidebar.event(&ContentEvent::PointerDown(chip.center()));
        sidebar.event(&ContentEvent::PointerUp(chip.center()));
        render_header(&mut sidebar, &mut text, Rect::new(12., 16., 760., 180.));
        let wide_editor = sidebar.host().get(ComponentId(6)).unwrap().frame();
        assert_eq!(
            wide_editor,
            sidebar.host().get(ComponentId(5)).unwrap().frame()
        );
        assert!(!sidebar.has_back_button());
        draw(&mut sidebar, &mut text);
        let search = sidebar.host().get(ComponentId(6)).unwrap().frame();
        let scroll = sidebar.host().get(ComponentId(1)).unwrap().frame();
        assert_eq!(sidebar.host().focused(), Some(ComponentId(6)));
        assert!(sidebar.host().get(ComponentId(10)).is_none());
        assert!(!sidebar.has_back_button());
        assert_eq!(search, sidebar.host().get(ComponentId(5)).unwrap().frame());
        assert!(search.max_y() < scroll.min_y());
        assert!(
            sidebar
                .host()
                .get(ComponentId(2))
                .unwrap()
                .component::<ListContent>()
                .is_some()
        );
        let list = sidebar
            .host()
            .get(ComponentId(101))
            .unwrap()
            .component::<tekes_ui_controls::composition::KeyedSelectableListContent>()
            .unwrap();
        let items = list.semantic_parts();
        assert!(!items.is_empty());
        assert_eq!(
            items[0].frame.size.height,
            tekes_ui_tokens::proposal::metric("size", "size-nav-row-height").unwrap()
        );
        if items.len() > 1 {
            assert_eq!(
                items[1].frame.min_y() - items[0].frame.max_y(),
                tekes_ui_tokens::proposal::metric("spacing", "space-nav-row-gap").unwrap()
            );
        }
        sidebar.with_host_mut(|host| {
            host.event_with_text(&ContentEvent::PointerDown(search.center()), &mut text)
                .unwrap();
            host.event_with_text(&ContentEvent::PointerUp(search.center()), &mut text)
                .unwrap();
            host.event_with_text(
                &ContentEvent::Commit {
                    text: "文字大小".into(),
                    replacement: None,
                },
                &mut text,
            )
            .unwrap();
            host.event_with_text(
                &ContentEvent::Scroll {
                    position: scroll.center(),
                    delta: Point::new(0., 100.),
                    precise: true,
                    begin: true,
                    end: false,
                    momentum: false,
                    time: 0.,
                },
                &mut text,
            )
            .unwrap();
        });
        draw(&mut sidebar, &mut text);
        assert_eq!(sidebar.host().get(ComponentId(6)).unwrap().frame(), search);
        assert_eq!(
            sidebar
                .host()
                .get(ComponentId(6))
                .unwrap()
                .component::<tekes_ui_controls::composition::SearchFieldContent>()
                .unwrap()
                .query(),
            "文字大小"
        );
        assert!(sidebar.cancel_search().unwrap());
        draw(&mut sidebar, &mut text);
        let back = sidebar.back_button_frame().unwrap();
        assert!(sidebar.back_button().unwrap().label().is_empty());
        sidebar.event(&ContentEvent::PointerDown(back.center()));
        sidebar.event(&ContentEvent::PointerUp(back.center()));
        assert!(sidebar.take_back());
        assert!(!sidebar.take_back());
    }

    #[test]
    fn search_matches_field_routes_and_escape_restores_rows_without_losing_selection() {
        let schema =
            tekes_ui_settings::Schema::parse(include_str!("test_fixtures/layout.schema.toml"))
                .unwrap();
        let mut sidebar = tekes_ui_settings::SettingsSidebar::new_with_back(&schema).unwrap();
        sidebar.set_back_template_icon("tekes-back").unwrap();
        sidebar.select("reading/text");
        let mut text = crate::text::Text::new();
        let frame = Rect::new(0., 0., 260., 600.);
        let draw = |s: &mut tekes_ui_settings::SettingsSidebar, t: &mut crate::text::Text| {
            render_header(s, t, frame);
        };
        draw(&mut sidebar, &mut text);
        let back = sidebar.back_button_frame().unwrap();
        let back_button = sidebar.back_button().unwrap();
        let back_icon = back_button.icon().expect("embedded Back template icon");
        let arrow = back_icon.layout().frame;
        let scroll = sidebar.host().get(ComponentId(1)).unwrap().frame();
        let list = sidebar.host().get(ComponentId(101)).unwrap().frame();
        assert_eq!(
            list.min_x(),
            scroll.min_x() + tekes_ui_tokens::Spacing::Loose.value()
        );
        assert_eq!(back.min_x(), list.min_x());
        assert_eq!(
            arrow.min_x(),
            list.min_x() + tekes_ui_tokens::Spacing::Relaxed.value()
        );
        let artwork = back_icon.layout().artboard;
        let outline_inset = tekes_ui_controls::layout_view::IconRenderer::leading_ink_inset(
            &mut HeaderIcons,
            "tekes-back",
        )
        .unwrap();
        assert!(
            (artwork.min_x() + outline_inset * artwork.size.width - arrow.min_x()).abs() < 0.001,
            "Back painted outline, not its transparent artboard, shares item content leading"
        );
        assert_eq!(arrow.center().y, back.center().y);
        assert!(
            back.size.height
                >= tekes_ui_tokens::proposal::metric("size", "size-action-button").unwrap()
        );
        let chip = sidebar
            .host()
            .get(ComponentId(10))
            .unwrap()
            .frame()
            .center();
        sidebar.event(&ContentEvent::PointerDown(chip));
        sidebar.event(&ContentEvent::PointerUp(chip));
        draw(&mut sidebar, &mut text);
        sidebar.with_host_mut(|host| {
            host.event_with_text(
                &ContentEvent::Commit {
                    text: "行距倍数".into(),
                    replacement: None,
                },
                &mut text,
            )
            .unwrap();
        });
        draw(&mut sidebar, &mut text);
        let reading = sidebar
            .host()
            .get(ComponentId(103))
            .unwrap()
            .component::<tekes_ui_controls::composition::KeyedSelectableListContent>()
            .unwrap();
        assert_eq!(
            reading
                .semantic_parts()
                .iter()
                .map(|part| part.semantics.name.as_str())
                .collect::<Vec<_>>(),
            ["高级排版"]
        );
        assert_eq!(reading.selected_key(), None);
        let target = reading.semantic_parts()[0].frame.center();
        assert_eq!(
            sidebar.event(&ContentEvent::PointerDown(target)),
            Some("reading/advanced".into())
        );
        sidebar.event(&ContentEvent::PointerUp(target));
        // The original List emits selection on pointer down, and its visible
        // index must map to advanced rather than the unfiltered text route.
        sidebar.focus(Some(ComponentId(103)), true);
        assert_eq!(
            sidebar.event(&ContentEvent::Key {
                key: ControlKey::Enter,
                down: true,
            }),
            Some("reading/advanced".into())
        );
        // Escape while the original editor owns focus restores keyboard focus.
        sidebar.focus(Some(ComponentId(6)), true);
        assert!(sidebar.cancel_search().unwrap());
        let collapsed = render_header(&mut sidebar, &mut text, frame);
        let chip = sidebar.host().get(ComponentId(10)).unwrap();
        let button = chip.component::<tekes_ui_controls::Button>().unwrap();
        assert!(
            button.is_focused() && button.focus_visible(),
            "search keeps logical and keyboard focus after Escape"
        );
        let back = sidebar.back_button_frame().unwrap();
        let arrow = sidebar
            .back_button()
            .unwrap()
            .icon()
            .unwrap()
            .layout()
            .frame;
        assert_eq!(chip.frame().center().y, back.center().y);
        assert_eq!(
            arrow.min_x(),
            sidebar
                .host()
                .get(ComponentId(101))
                .unwrap()
                .frame()
                .min_x()
                + tekes_ui_tokens::Spacing::Relaxed.value()
        );
        let focus_ink = Palette::from(Theme::LIGHT).color("border-focused").unwrap();
        assert!(
            !collapsed
                .primitives()
                .iter()
                .any(|primitive| matches!(primitive,
                tekes_ui_scene::Primitive::Quad(quad)
                    if quad.border_width > 0. && quad.border_color == focus_ink)),
            "the restored search icon must not paint a clipped focus border"
        );
        let reading = sidebar
            .host()
            .get(ComponentId(103))
            .unwrap()
            .component::<tekes_ui_controls::composition::KeyedSelectableListContent>()
            .unwrap();
        assert_eq!(
            reading
                .semantic_parts()
                .iter()
                .map(|part| part.semantics.name.as_str())
                .collect::<Vec<_>>(),
            ["文本与语言", "高级排版"]
        );
        assert_eq!(
            reading.selected_key(),
            Some(tekes_ui_controls::extended::ListItemKey(2))
        );
        assert!(sidebar.host().get(ComponentId(6)).is_none());
        assert_eq!(sidebar.host().focused(), Some(ComponentId(10)));
        assert!(!sidebar.take_back());
        let chip = sidebar
            .host()
            .get(ComponentId(10))
            .unwrap()
            .frame()
            .center();
        sidebar.event(&ContentEvent::PointerDown(chip));
        sidebar.event(&ContentEvent::PointerUp(chip));
        draw(&mut sidebar, &mut text);
        sidebar.with_host_mut(|host| {
            host.event_with_text(
                &ContentEvent::Preedit {
                    text: "没有这样的设置".into(),
                    selection: 0..0,
                    clauses: vec![],
                    replacement: None,
                },
                &mut text,
            )
            .unwrap();
        });
        assert!(
            !sidebar.cancel_search().unwrap(),
            "IME owns cancellation while marked"
        );
        sidebar.sync_search().unwrap();
        assert_eq!(
            sidebar
                .host()
                .get(ComponentId(103))
                .unwrap()
                .component::<tekes_ui_controls::composition::KeyedSelectableListContent>()
                .unwrap()
                .model()
                .display_indices()
                .len(),
            2
        );
        sidebar
            .with_host_mut(|host| host.event_with_text(&ContentEvent::Unmark, &mut text))
            .unwrap();
        draw(&mut sidebar, &mut text);
        assert_eq!(
            sidebar
                .host()
                .get(ComponentId(103))
                .unwrap()
                .component::<tekes_ui_controls::composition::KeyedSelectableListContent>()
                .unwrap()
                .model()
                .display_indices()
                .len(),
            0
        );
        assert!(sidebar.cancel_search().unwrap());
        draw(&mut sidebar, &mut text);
        assert_eq!(
            sidebar
                .host()
                .get(ComponentId(103))
                .unwrap()
                .component::<tekes_ui_controls::composition::KeyedSelectableListContent>()
                .unwrap()
                .model()
                .display_indices()
                .len(),
            2
        );
    }

    #[test]
    fn nonempty_search_blur_preserves_result_action_selection_and_focus() {
        let schema =
            tekes_ui_settings::Schema::parse(include_str!("test_fixtures/layout.schema.toml"))
                .unwrap();
        let mut sidebar = tekes_ui_settings::SettingsSidebar::new_with_back(&schema).unwrap();
        sidebar.select("reading/text");
        let mut text = crate::text::Text::new();
        let frame = Rect::new(0., 0., 260., 600.);
        render_header(&mut sidebar, &mut text, frame);
        let chip = sidebar
            .host()
            .get(ComponentId(10))
            .unwrap()
            .frame()
            .center();
        sidebar.event(&ContentEvent::PointerDown(chip));
        sidebar.event(&ContentEvent::PointerUp(chip));
        sidebar
            .event_with_text(
                &ContentEvent::Commit {
                    text: "行距倍数".into(),
                    replacement: None,
                },
                &mut text,
            )
            .unwrap();
        render_header(&mut sidebar, &mut text, frame);
        let result = sidebar
            .host()
            .get(ComponentId(103))
            .unwrap()
            .component::<tekes_ui_controls::composition::KeyedSelectableListContent>()
            .unwrap()
            .semantic_parts()[0]
            .frame
            .center();
        let route = sidebar.event(&ContentEvent::PointerDown(result)).unwrap();
        assert_eq!(route, "reading/advanced");
        sidebar.select(&route);
        render_header(&mut sidebar, &mut text, frame);
        sidebar.event(&ContentEvent::PointerUp(result));
        assert!(sidebar.host().get(ComponentId(6)).is_some());
        assert_eq!(sidebar.host().focused(), Some(ComponentId(103)));
        {
            let list = sidebar
                .host()
                .get(ComponentId(103))
                .unwrap()
                .component::<tekes_ui_controls::composition::KeyedSelectableListContent>()
                .unwrap();
            assert_eq!(list.semantic_parts().len(), 1);
            assert_eq!(
                list.selected_key(),
                Some(tekes_ui_controls::extended::ListItemKey(3))
            );
        }
        assert!(sidebar.cancel_search().unwrap());
        render_header(&mut sidebar, &mut text, frame);
        assert!(sidebar.host().get(ComponentId(6)).is_none());
        assert!(sidebar.has_back_button());
        assert!(sidebar.host().get(ComponentId(10)).is_some());
        assert_eq!(sidebar.host().focused(), Some(ComponentId(103)));
        let list = sidebar
            .host()
            .get(ComponentId(103))
            .unwrap()
            .component::<tekes_ui_controls::composition::KeyedSelectableListContent>()
            .unwrap();
        assert_eq!(list.semantic_parts().len(), 2);
        assert_eq!(
            list.selected_key(),
            Some(tekes_ui_controls::extended::ListItemKey(3))
        );
    }

    #[test]
    fn group_headers_match_gallery_caption_and_spacing_hierarchy() {
        let schema =
            tekes_ui_settings::Schema::parse(include_str!("test_fixtures/layout.schema.toml"))
                .unwrap();
        let mut sidebar = tekes_ui_settings::SettingsSidebar::new(&schema).unwrap();
        sidebar
            .render(
                &mut Scene::new(),
                &mut crate::text::Text::new(),
                Rect::new(0., 0., 260., 500.),
                Theme::LIGHT.into(),
            )
            .unwrap();

        let first_heading = sidebar.host().get(ComponentId(100)).unwrap();
        let first_list = sidebar.host().get(ComponentId(101)).unwrap();
        let second_heading = sidebar.host().get(ComponentId(102)).unwrap();
        let second_list = sidebar.host().get(ComponentId(103)).unwrap();
        assert_eq!(
            first_heading.component::<TextContent>().unwrap().role(),
            tekes_ui_tokens::proposal::TextRole::UiCaption
        );
        assert_eq!(
            second_heading.component::<TextContent>().unwrap().role(),
            tekes_ui_tokens::proposal::TextRole::UiCaption
        );
        assert_eq!(
            first_list.frame().min_y() - first_heading.frame().max_y(),
            tekes_ui_tokens::Spacing::Regular.value()
        );
        let above_second = second_heading.frame().min_y() - first_list.frame().max_y();
        let below_second = second_list.frame().min_y() - second_heading.frame().max_y();
        assert_eq!(
            above_second,
            tekes_ui_controls::composition::ListContent::SECTION_GAP
        );
        assert_eq!(
            below_second,
            tekes_ui_controls::composition::ListContent::SECTION_GAP
        );
        assert_eq!(above_second, below_second);
        assert!(
            second_list
                .component::<tekes_ui_controls::composition::KeyedSelectableListContent>()
                .is_some()
        );
    }
}

#[cfg(test)]
mod navigation_input_tests {
    use super::*;
    use crate::settings::{SettingsDisplayMode, SettingsSurface, SettingsWindow};
    use crate::toolbar_source::ComponentSource;
    use crate::window_toolbar::{Contents, Declaration, Source};
    use tekes_ui_controls::composition::KeyedSelectableListContent;
    use tekes_ui_controls::composition::{
        AccessibilityAction as ContentAction, ToolbarButtonDeclaration, ToolbarGroupOverflow,
        ToolbarPlacement, ToolbarRegion,
    };
    use tekes_ui_macos_bridge::content_accessibility::ContentAccessibilityOwner;
    use tekes_ui_platform_macos::{AccessibilityAction, Modifiers};
    use tekes_ui_settings::{FileProvider, Snapshot};
    fn fixture(marked: bool) -> (Host, std::path::PathBuf) {
        fixture_mode(marked, SettingsDisplayMode::Independent)
    }
    fn fixture_mode(marked: bool, mode: SettingsDisplayMode) -> (Host, std::path::PathBuf) {
        static NEXT_FIXTURE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let path = std::env::temp_dir()
            .join(format!(
                "settings-nav-input-{}-{}-{}",
                std::process::id(),
                NEXT_FIXTURE.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ))
            .join("settings.toml");
        let schema=include_str!("test_fixtures/layout.schema.toml").replace("min = 10\nmax = 32","min = 10\nmax = 32\nstep = 1")
            .replace("[[groups.items]]\nid = \"advanced\"", "[[groups.items.fields]]\nid = \"extra-number\"\npath = [\"reading\", \"extra_number\"]\nlabel = \"Extra number\"\ntype = \"integer\"\ndefault = 14\nmin = 10\nmax = 32\nstep = 1\n\n[[groups.items]]\nid = \"advanced\"");
        let options = SettingsWindow::from_toml(&schema, path.clone())
            .unwrap()
            .display_mode(mode);
        let provider = FileProvider::open(path.clone(), options.schema.namespace.clone()).unwrap();
        let mut surface = SettingsSurface::new(options, provider, Snapshot::default()).unwrap();
        if !marked {
            assert!(surface.prepare_item_navigation());
            surface.select("reading/text").unwrap();
        }
        surface.show();
        let state = std::rc::Rc::new(std::cell::RefCell::new(surface));
        let mut host = crate::AppWindow::from_columns(settings_columns(&state))
            .unwrap()
            .into_host(false);
        host.settings_mgr.settings = Some(state);
        host.settings_mgr.is_settings_window = true;
        host.layout.leading_visible = true;
        assert!(host.mount_columns());
        let source = ComponentSource {
            session: tekes_ui_module_runtime::component::Session {
                module: crate::navigation::MODULE_ID.into(),
                instance: 1,
                host_epoch: 1,
            },
            registration: 1,
            window: host.panel_mgr.panels[host.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .window,
        };
        host.panel_mgr.panels[host.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .sync(
                Rect::new(0., 0., 940., 600.),
                vec![ToolbarRegion::new(
                    ComponentId(10),
                    Rect::new(0., 0., 280., 52.),
                )],
                vec![Declaration {
                    id: ComponentId(92100),
                    region: ComponentId(10),
                    placement: ToolbarPlacement::Navigation,
                    order: 0,
                    contents: Contents::Commands(
                        vec![
                            ToolbarButtonDeclaration {
                                id: crate::navigation::BACK,
                                icon: None,
                                text: "Back".into(),
                                hint: None,
                                enabled: true,
                            },
                            ToolbarButtonDeclaration {
                                id: crate::navigation::FORWARD,
                                icon: None,
                                text: "Forward".into(),
                                hint: None,
                                enabled: true,
                            },
                        ],
                        ToolbarGroupOverflow::Split,
                    ),
                    source: Source::Navigation(source),
                    preserves_focus: false,
                }],
            )
            .unwrap();
        render(&mut host);
        {
            let mut s = host.settings_mgr.settings.as_ref().unwrap().borrow_mut();
            let id = ComponentId(if marked { 100 } else { 101 });
            assert!(s.form.focus(Some(id), true));
            s.form.with_host_mut(|h| {
                if marked {
                    h.event(&ContentEvent::Preedit {
                        text: "中文".into(),
                        selection: 0..2,
                        clauses: std::iter::once(0..2).collect(),
                        replacement: None,
                    });
                } else {
                    h.event(&ContentEvent::TextCommand(
                        tekes_ui_controls::TextEditCommand::SelectAll,
                    ));
                    h.event(&ContentEvent::Commit {
                        text: "99".into(),
                        replacement: None,
                    });
                }
            });
        }
        render(&mut host);
        (host, path)
    }
    fn render(host: &mut Host) {
        for (i, frame) in [
            Rect::new(16., 60., 260., 500.),
            Rect::new(300., 60., 620., 500.),
        ]
        .into_iter()
        .enumerate()
        {
            host.panel_mgr.panels[i].bounds = frame;
            let frame = if i == 1 {
                tekes_ui_settings::SettingsForm::body_rect(&mut host.text, frame)
            } else {
                frame
            };
            host.panel_mgr.panels[i]
                .local
                .as_mut()
                .unwrap()
                .render(
                    &mut Scene::new(),
                    &mut tekes_ui_controls::composition::WithIconRenderer::new(
                        &mut host.text,
                        &mut super::pinned_header_tests::HeaderIcons,
                    ),
                    frame,
                    frame,
                    Theme::LIGHT.into(),
                )
                .unwrap();
        }
        host.panel_mgr.panels[host.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .render(&mut Scene::new(), &mut host.text, Theme::LIGHT.into())
            .unwrap();
    }
    fn correct(host: &mut Host, marked: bool) {
        let mut s = host.settings_mgr.settings.as_ref().unwrap().borrow_mut();
        s.form.with_host_mut(|h| {
            if marked {
                h.event(&ContentEvent::Unmark);
            } else {
                h.event(&ContentEvent::TextCommand(
                    tekes_ui_controls::TextEditCommand::SelectAll,
                ));
                h.event(&ContentEvent::Commit {
                    text: "18".into(),
                    replacement: None,
                });
            }
        });
        let state = &mut *s;
        state.form.collect(&state.view_schema, &mut state.draft);
        state.edited();
        drop(s);
        render(host);
    }
    fn row(host: &Host, marked: bool) -> (ComponentId, Point, String) {
        let label = if marked {
            "文本与语言"
        } else {
            "高级排版"
        };
        let state = host.settings_mgr.settings.as_ref().unwrap().borrow();
        for node in state.sidebar.host().semantics() {
            if let Some(list) = state
                .sidebar
                .host()
                .get(node.id)
                .and_then(|n| n.component::<KeyedSelectableListContent>())
                && let Some(part) = list
                    .semantic_parts()
                    .into_iter()
                    .find(|part| part.semantics.name == label)
            {
                let point = part.frame.center();
                return (node.id, point, label.into());
            }
        }
        panic!("original sidebar route missing");
    }
    fn key(code: u16) -> Event {
        Event::Key(KeyEvent {
            kind: KeyEventKind::Down,
            key_code: code,
            characters: String::new(),
            characters_ignoring_modifiers: String::new(),
            modifiers: Modifiers::NONE,
            is_repeat: false,
        })
    }
    fn assert_retained(
        host: &Host,
        selected: &str,
        text: &str,
        marked: Option<std::ops::Range<usize>>,
    ) {
        let state = host.settings_mgr.settings.as_ref().unwrap().borrow();
        assert_eq!(state.selected, selected);
        assert_eq!(state.form.host().focused_text().unwrap().text(), text);
        assert_eq!(state.form.host().focused_text().unwrap().marked(), marked);
        assert!(state.form.has_number_draft() || state.form.host().is_composing());
    }
    #[test]
    fn actual_sidebar_pointer_keyboard_and_ax_refuse_then_accept_corrected_input() {
        for marked in [false, true] {
            for channel in ["pointer", "key", "ax"] {
                let (mut host, path) = fixture(marked);
                let (list, point, label) = row(&host, marked);
                if channel == "key" {
                    assert!(
                        host.settings_mgr
                            .settings
                            .as_ref()
                            .unwrap()
                            .borrow_mut()
                            .sidebar
                            .focus(Some(list), true)
                    );
                    render(&mut host);
                }
                let publication = host.content_accessibility_publication(true).unwrap();
                let target = publication
                    .nodes()
                    .iter()
                    .find(|n| n.label == label)
                    .unwrap()
                    .key;
                let event = match channel {
                    "pointer" => Event::Mouse(MouseEvent {
                        kind: MouseEventKind::Down {
                            button: MouseButton::Left,
                            click_count: 1,
                        },
                        position: tekes_ui_platform_macos::Point {
                            x: point.x as f64,
                            y: point.y as f64,
                        },
                        modifiers: Modifiers::NONE,
                    }),
                    "key" => key(if marked { 36 } else { 125 }),
                    _ => Event::Accessibility {
                        target,
                        action: AccessibilityAction::Press,
                    },
                };
                let (selected, text, composition) = {
                    let s = host.settings_mgr.settings.as_ref().unwrap().borrow();
                    (
                        s.selected.clone(),
                        s.form.host().focused_text().unwrap().text().to_owned(),
                        s.form.host().focused_text().unwrap().marked(),
                    )
                };
                assert!(
                    host.settings_navigation_focus_guard(&event, Some(&publication)),
                    "{channel} must refuse before focus/unmark"
                );
                assert_retained(&host, &selected, &text, composition.clone());
                if channel == "ax" {
                    let mut state = host.settings_mgr.settings.as_ref().unwrap().borrow_mut();
                    let focused = state.sidebar.host().focused();
                    assert!(
                        !state.accessibility_input(
                            &publication,
                            ContentAccessibilityOwner(1),
                            target,
                            AccessibilityAction::Press,
                            true
                        ),
                        "stale/refused publication cannot dispatch"
                    );
                    assert_eq!(
                        state.sidebar.host().focused(),
                        focused,
                        "refusal must not transfer keyboard ownership"
                    );
                }
                assert_retained(&host, &selected, &text, composition);
                assert!(
                    host.settings_mgr
                        .settings
                        .as_ref()
                        .unwrap()
                        .borrow_mut()
                        .take_item_navigation()
                        .unwrap()
                        .is_none()
                );
                correct(&mut host, marked);
                let publication = host.content_accessibility_publication(true).unwrap();
                assert!(publication.is_current());
                assert!(
                    !host.settings_navigation_focus_guard(&event, Some(&publication)),
                    "corrected {channel} must remain usable"
                );
                assert!(
                    publication.is_current(),
                    "allowed preflight must preserve the same multi-Host AX publication"
                );
                let entry=match &event {
                Event::Accessibility{target,action}=>{let mut state=host.settings_mgr.settings.as_ref().unwrap().borrow_mut();assert!(state.accessibility_input(&publication,ContentAccessibilityOwner(1),*target,action.clone(),true));assert_eq!(state.sidebar.host().focused(),Some(list),"successful List Press keeps original keyboard owner");assert_eq!(state.form.host().focused(),None,"old form focus retires only after successful AX delivery");state.take_item_navigation().unwrap()},
                _=>host.settings_sidebar_input(&crate::window::window_toolbar_mount::native_toolbar_event(&event).unwrap()).unwrap(),
            }.unwrap_or_else(|| panic!("original sidebar must produce its real settings-item Entry: marked={marked} channel={channel}"));
                let expected = if marked {
                    "reading/text"
                } else {
                    "reading/advanced"
                };
                assert_eq!(entry.route, "settings-item");
                assert_eq!(entry.params["item_id"], expected);
                host.settings_mgr
                    .settings
                    .as_ref()
                    .unwrap()
                    .borrow_mut()
                    .select(expected)
                    .unwrap();
                assert_eq!(
                    host.settings_mgr
                        .settings
                        .as_ref()
                        .unwrap()
                        .borrow()
                        .selected,
                    expected
                );
                assert!(
                    host.settings_mgr
                        .settings
                        .as_ref()
                        .unwrap()
                        .borrow()
                        .draft
                        .dirty(),
                    "corrected edits survive item publication"
                );
                assert!(!path.exists());
                drop(host);
                std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
            }
        }
    }
    #[test]
    fn navigation_preflight_uses_actual_toolbar_after_another_container_owned_input() {
        for marked in [false, true] {
            let (mut host, path) = fixture(marked);
            let publication = host.content_accessibility_publication(true).unwrap();
            let node = publication
                .nodes()
                .iter()
                .find(|node| node.label == "Back")
                .unwrap();
            let point = node.frame.origin;
            let event = Event::Mouse(MouseEvent {
                kind: MouseEventKind::Down {
                    button: MouseButton::Left,
                    click_count: 1,
                },
                position: point,
                modifiers: Modifiers::NONE,
            });
            let (selected, text, composition) = {
                let state = host.settings_mgr.settings.as_ref().unwrap().borrow();
                (
                    state.selected.clone(),
                    state.form.host().focused_text().unwrap().text().to_owned(),
                    state.form.host().focused_text().unwrap().marked(),
                )
            };
            host.toolbar_mgr.toolbar_index = 1;
            assert!(host.settings_navigation_focus_guard(&event, Some(&publication)));
            assert_eq!(
                host.toolbar_mgr.toolbar_index, 1,
                "refusal precedes route/focus transfer"
            );
            assert_retained(&host, &selected, &text, composition);
            correct(&mut host, marked);
            assert!(!host.settings_navigation_focus_guard(&event, None));
            drop(host);
            std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
        }
    }
    #[test]
    fn saving_driver_observes_the_original_enabled_undo_in_center_while_input_route_is_leading() {
        let (mut host, path) = fixture(false);
        let source = ComponentSource {
            session: tekes_ui_module_runtime::component::Session {
                module: crate::settings_undo::MODULE_ID.into(),
                instance: 40,
                host_epoch: 2,
            },
            registration: 5,
            window: host.panel_mgr.panels[0].mounted_toolbar.window,
        };
        host.settings_mgr
            .settings
            .as_ref()
            .unwrap()
            .borrow_mut()
            .toolbar_source = Some(source.clone());
        let mut declaration = Declaration {
            id: ComponentId(92300),
            region: ComponentId(93000),
            placement: ToolbarPlacement::SecondaryAction,
            order: 0,
            contents: Contents::Commands(
                vec![ToolbarButtonDeclaration {
                    id: crate::settings_undo::UNDO,
                    icon: None,
                    text: "Undo".into(),
                    hint: None,
                    enabled: true,
                }],
                ToolbarGroupOverflow::Together,
            ),
            source: Source::Undo(source.clone()),
            preserves_focus: false,
        };
        let mount = |host: &mut Host, declaration: Declaration| {
            host.panel_mgr.panels[1]
                .mounted_toolbar
                .sync(
                    Rect::new(0., 0., 1000., 600.),
                    vec![ToolbarRegion::new(
                        ComponentId(93000),
                        Rect::new(300., 0., 620., 48.),
                    )],
                    vec![declaration],
                )
                .unwrap();
            host.panel_mgr.panels[1]
                .mounted_toolbar
                .host
                .render(&mut Scene::new(), &mut host.text, Theme::LIGHT.into())
                .unwrap();
        };
        mount(&mut host, declaration.clone());
        host.toolbar_mgr.toolbar_index = 0;
        let (presenter, frame) = host
            .acceptance_settings_undo_target()
            .expect("original center Undo is independent of the input-route index");
        assert_eq!(presenter, 1);
        assert!(frame.min_x() >= 300.);
        assert_eq!(host.toolbar_mgr.toolbar_index, 0);
        let old = host.panel_mgr.panels[1]
            .mounted_toolbar
            .host
            .semantics()
            .into_iter()
            .flat_map(|node| node.parts)
            .find(|(_, part)| part.semantics.name == "Undo")
            .unwrap()
            .0;
        if let Contents::Commands(buttons, _) = &mut declaration.contents {
            buttons[0].enabled = false;
        }
        mount(&mut host, declaration.clone());
        assert!(host.acceptance_settings_undo_target().is_none());
        assert!(
            !host.panel_mgr.panels[1]
                .mounted_toolbar
                .host
                .accessibility_action(old, ContentAction::Press)
                .consumed
        );
        if let Contents::Commands(buttons, _) = &mut declaration.contents {
            buttons[0].enabled = true;
        }
        let mut replacement = source.clone();
        replacement.registration += 1;
        declaration.source = Source::Undo(replacement.clone());
        mount(&mut host, declaration);
        assert!(
            host.acceptance_settings_undo_target().is_none(),
            "another source cannot satisfy the original Settings locator"
        );
        host.settings_mgr
            .settings
            .as_ref()
            .unwrap()
            .borrow_mut()
            .toolbar_source = Some(replacement);
        assert_eq!(host.acceptance_settings_undo_target().unwrap().0, 1);
        drop(host);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
    #[test]
    fn original_back_forward_producers_preserve_invalid_or_marked_then_allow_corrected_commands() {
        for marked in [false, true] {
            for name in ["Back", "Forward"] {
                let (mut host, path) = fixture(marked);
                let publication = host.content_accessibility_publication(true).unwrap();
                let key = publication
                    .nodes()
                    .iter()
                    .find(|n| n.label == name)
                    .unwrap()
                    .key;
                let event = Event::Accessibility {
                    target: key,
                    action: AccessibilityAction::Press,
                };
                let (selected, text, composition) = {
                    let s = host.settings_mgr.settings.as_ref().unwrap().borrow();
                    (
                        s.selected.clone(),
                        s.form.host().focused_text().unwrap().text().to_owned(),
                        s.form.host().focused_text().unwrap().marked(),
                    )
                };
                assert!(host.settings_navigation_focus_guard(&event, Some(&publication)));
                assert_retained(&host, &selected, &text, composition);
                assert!(
                    host.panel_mgr.panels[host.toolbar_mgr.toolbar_index]
                        .mounted_toolbar
                        .host
                        .drain_commands()
                        .is_empty(),
                    "refusal creates no transport request payload"
                );
                correct(&mut host, marked);
                let publication = host.content_accessibility_publication(true).unwrap();
                assert!(publication.is_current());
                assert!(!host.settings_navigation_focus_guard(&event, Some(&publication)));
                assert!(
                    publication.is_current(),
                    "allowed toolbar AX preflight must not revoke form geometry"
                );
                let target = host
                    .toolbar_mgr
                    .toolbar_ax
                    .iter()
                    .find(|(k, _, _)| *k == key)
                    .unwrap()
                    .2;
                assert!(
                    host.panel_mgr.panels[host.toolbar_mgr.toolbar_index]
                        .mounted_toolbar
                        .host
                        .accessibility_action(target, ContentAction::Press)
                        .consumed
                );
                let invocations = host.panel_mgr.panels[host.toolbar_mgr.toolbar_index]
                    .mounted_toolbar
                    .host
                    .drain_commands();
                assert_eq!(invocations.len(), 1);
                assert_eq!(
                    invocations[0].command,
                    if name == "Back" {
                        crate::navigation::BACK
                    } else {
                        crate::navigation::FORWARD
                    }
                );
                assert!(matches!(&invocations[0].source, Source::Navigation(_)));
                assert!(
                    host.prepare_settings_item_navigation(),
                    "same production pre-RPC admission accepts corrected input"
                );
                assert!(
                    host.settings_mgr
                        .settings
                        .as_ref()
                        .unwrap()
                        .borrow()
                        .draft
                        .dirty()
                );
                assert!(!path.exists());
                drop(host);
                std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
            }
        }
    }
    #[test]
    fn refused_navigation_keeps_other_committed_fields_scheduled_with_visible_feedback() {
        let (mut host, path) = fixture(false);
        {
            let mut state = host.settings_mgr.settings.as_ref().unwrap().borrow_mut();
            assert!(state.form.focus(Some(ComponentId(102)), true));
            state.form.with_host_mut(|h| {
                h.event(&ContentEvent::TextCommand(
                    tekes_ui_controls::TextEditCommand::SelectAll,
                ));
                h.event(&ContentEvent::Commit {
                    text: "18".into(),
                    replacement: None,
                });
            });
            assert!(!state.draft.dirty());
        }
        assert!(!host.prepare_settings_item_navigation());
        {
            let state = host.settings_mgr.settings.as_ref().unwrap().borrow();
            let field = state
                .schema
                .settings
                .iter()
                .find(|f| f.id.ends_with("/extra-number"))
                .unwrap();
            assert_eq!(state.draft.display(field), "18");
            assert!(state.draft.dirty());
            assert!(
                state.needs_frame(),
                "valid partial commits keep original autosave scheduling"
            );
            assert!(
                state
                    .form
                    .host()
                    .get(ComponentId(2))
                    .unwrap()
                    .component::<tekes_ui_controls::composition::TextContent>()
                    .unwrap()
                    .text()
                    .contains("修正数值")
            );
        }
        assert!(!path.exists());
        drop(host);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
    #[test]
    fn original_back_rejects_before_focus_then_activates_original_close_barrier() {
        for marked in [false, true] {
            for channel in ["pointer", "key", "ax-focus", "ax-press"] {
                let (mut host, path) = fixture_mode(marked, SettingsDisplayMode::Exclusive);
                if channel == "key" {
                    assert!(
                        host.settings_mgr
                            .settings
                            .as_ref()
                            .unwrap()
                            .borrow_mut()
                            .sidebar
                            .focus_back(true)
                    );
                    render(&mut host);
                }
                let (point, mount) = {
                    let s = host.settings_mgr.settings.as_ref().unwrap().borrow();
                    (
                        s.sidebar.back_button_frame().unwrap().center(),
                        s.sidebar.back_button_mount().unwrap(),
                    )
                };
                let publication = host.content_accessibility_publication(true).unwrap();
                let target = publication
                    .nodes()
                    .iter()
                    .find(|n| n.key.component == mount && n.key.part.is_none())
                    .unwrap()
                    .key;
                let event = match channel {
                    "pointer" => Event::Mouse(MouseEvent {
                        kind: MouseEventKind::Down {
                            button: MouseButton::Left,
                            click_count: 1,
                        },
                        position: tekes_ui_platform_macos::Point {
                            x: point.x as f64,
                            y: point.y as f64,
                        },
                        modifiers: Modifiers::NONE,
                    }),
                    "key" => key(49),
                    _ => Event::Accessibility {
                        target,
                        action: if channel == "ax-focus" {
                            AccessibilityAction::Focus
                        } else {
                            AccessibilityAction::Press
                        },
                    },
                };
                let (selected, text, composition) = {
                    let s = host.settings_mgr.settings.as_ref().unwrap().borrow();
                    (
                        s.selected.clone(),
                        s.form.host().focused_text().unwrap().text().to_owned(),
                        s.form.host().focused_text().unwrap().marked(),
                    )
                };
                assert!(
                    host.settings_navigation_focus_guard(&event, Some(&publication)),
                    "Back {channel} must preserve invalid/marked input before focus"
                );
                assert_retained(&host, &selected, &text, composition);
                {
                    let mut s = host.settings_mgr.settings.as_ref().unwrap().borrow_mut();
                    assert!(s.open);
                    assert!(!s.sidebar.take_back());
                }
                correct(&mut host, marked);
                let publication = host.content_accessibility_publication(true).unwrap();
                assert!(!host.settings_navigation_focus_guard(&event, Some(&publication)));
                assert!(
                    publication.is_current(),
                    "accepted Back focus preflight is read-only"
                );
                match &event {
                    Event::Accessibility { target, action } => {
                        {
                            let mut s = host.settings_mgr.settings.as_ref().unwrap().borrow_mut();
                            assert!(s.accessibility_input(
                                &publication,
                                ContentAccessibilityOwner(1),
                                *target,
                                action.clone(),
                                true
                            ));
                            assert!(
                                s.take_item_navigation().unwrap().is_none(),
                                "Back AX uses the original action consumption boundary without an item request"
                            );
                            assert!(s.open);
                            if channel == "ax-focus" {
                                assert!(!s.sidebar.take_back(), "AX Focus does not activate Back");
                            }
                        }
                        if channel == "ax-focus" {
                            // A completed focus is a real input change; the next native
                            // Press uses the subsequent ordinary rendered publication.
                            render(&mut host);
                            let next = host.content_accessibility_publication(true).unwrap();
                            let press = Event::Accessibility {
                                target: *target,
                                action: AccessibilityAction::Press,
                            };
                            assert!(!host.settings_navigation_focus_guard(&press, Some(&next)));
                            assert!(next.is_current());
                            assert!(
                                host.settings_mgr
                                    .settings
                                    .as_ref()
                                    .unwrap()
                                    .borrow_mut()
                                    .accessibility_input(
                                        &next,
                                        ContentAccessibilityOwner(1),
                                        *target,
                                        AccessibilityAction::Press,
                                        true
                                    )
                            );
                            assert!(
                                host.settings_mgr
                                    .settings
                                    .as_ref()
                                    .unwrap()
                                    .borrow_mut()
                                    .take_item_navigation()
                                    .unwrap()
                                    .is_none()
                            );
                        }
                    }
                    _ => {
                        assert!(
                            host.settings_sidebar_input(
                                &crate::window::window_toolbar_mount::native_toolbar_event(&event)
                                    .unwrap()
                            )
                            .unwrap()
                            .is_none(),
                            "Back never creates an item request"
                        );
                        {
                            let mut s = host.settings_mgr.settings.as_ref().unwrap().borrow_mut();
                            assert!(s.open);
                            assert!(!s.sidebar.take_back(), "down does not activate or close");
                        }
                        let up = if channel == "pointer" {
                            Event::Mouse(MouseEvent {
                                kind: MouseEventKind::Up {
                                    button: MouseButton::Left,
                                    click_count: 1,
                                },
                                position: tekes_ui_platform_macos::Point {
                                    x: point.x as f64,
                                    y: point.y as f64,
                                },
                                modifiers: Modifiers::NONE,
                            })
                        } else {
                            let Event::Key(mut k) = key(49) else {
                                unreachable!()
                            };
                            k.kind = KeyEventKind::Up;
                            Event::Key(k)
                        };
                        assert!(
                            host.settings_sidebar_input(
                                &crate::window::window_toolbar_mount::native_toolbar_event(&up)
                                    .unwrap()
                            )
                            .unwrap()
                            .is_none()
                        );
                    }
                }
                {
                    let mut s = host.settings_mgr.settings.as_ref().unwrap().borrow_mut();
                    assert!(
                        s.open,
                        "activation leaves close policy to original consumer"
                    );
                    assert!(
                        s.sidebar.take_back(),
                        "original Back producer activates: marked={marked} channel={channel}"
                    );
                    assert!(
                        !s.close_requested(),
                        "corrected edits await actual persistence, not an early focus-close"
                    );
                    assert!(s.open);
                    assert!(s.draft.dirty());
                }
                assert!(!path.exists());
                drop(host);
                std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
            }
        }
    }
}

#[cfg(test)]
mod cold_settings_host_tests {
    use super::*;
    use crate::{SettingsDisplayMode, SettingsWindow, settings::SettingsSurface};
    use std::{cell::RefCell, rc::Rc};
    use tekes_ui_settings::{FileProvider, Snapshot};
    #[test]
    fn production_cold_settings_assembly_binds_original_containers_once_in_both_display_modes() {
        for mode in [
            SettingsDisplayMode::Exclusive,
            SettingsDisplayMode::Independent,
        ] {
            let path = std::env::temp_dir()
                .join(format!(
                    "settings-cold-host-{}-{}",
                    std::process::id(),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap()
                        .as_nanos()
                ))
                .join("settings.toml");
            let options = SettingsWindow::from_toml(
                include_str!("test_fixtures/layout.schema.toml"),
                path.clone(),
            )
            .unwrap()
            .display_mode(mode);
            let provider =
                FileProvider::open(path.clone(), options.schema.namespace.clone()).unwrap();
            let mut surface = SettingsSurface::new(options, provider, Snapshot::default()).unwrap();
            surface.show();
            let surface = Rc::new(RefCell::new(surface));
            let original = {
                let state = surface.borrow();
                [
                    state.sidebar.host() as *const ContentHost as usize,
                    state.form.host() as *const ContentHost as usize,
                ]
            };
            let parent =
                Host::new(vec!["parent".into()], false, None).with_theme(Theme::DARK_INCREASED);
            // This is the exact production helper called by poll_settings_open;
            // no test-side mount or native/GPU initialization masks cold state.
            let mut child = parent.create_settings_host(surface.clone()).unwrap();
            assert_eq!(
                child.palette(),
                parent.palette(),
                "Settings inherits the selected Theme"
            );
            assert!(child.settings_mgr.is_settings_window);
            assert_eq!(
                child.settings_mgr.settings_back,
                mode == SettingsDisplayMode::Exclusive
            );
            assert!(Rc::ptr_eq(
                child.settings_mgr.settings.as_ref().unwrap(),
                &surface
            ));
            assert_eq!(child.panel_mgr.panels.len(), 2);
            assert!(child.panel_mgr.column_definitions.is_none());
            assert!(child.renderer.is_none());
            assert!(child.nav_mgr.navigation.is_none());
            assert!(child.nav_mgr.navigation_options.is_some());
            let identities: Vec<_> = child
                .panel_mgr
                .panels
                .iter()
                .map(|panel| (panel.instance, panel.mounted_toolbar.window))
                .collect();
            let binding = surface.borrow().toolbar_window;
            assert_eq!(binding, identities[0].1);
            child.mount_initial_containers();
            assert_eq!(
                child
                    .panel_mgr
                    .panels
                    .iter()
                    .map(|panel| (panel.instance, panel.mounted_toolbar.window))
                    .collect::<Vec<_>>(),
                identities
            );
            assert_eq!(surface.borrow().toolbar_window, binding);
            for (index, panel) in child.panel_mgr.panels.iter_mut().enumerate() {
                assert!(panel.pid.is_none());
                assert!(!panel.needs_launch());
                panel.local.as_mut().unwrap().with_host(&mut |host| {
                    assert_eq!(host as *mut ContentHost as usize, original[index])
                });
            }
            drop(child);
            drop(parent);
            drop(surface);
            if path.parent().unwrap().exists() {
                std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
            }
        }
    }
    #[test]
    fn cold_fixed_process_profile_mount_does_not_start_or_replace_its_original_instances() {
        let mut host = Host::new(vec!["first".into(), "second".into()], false, None);
        host.mount_initial_containers();
        let identities: Vec<_> = host
            .panel_mgr
            .panels
            .iter()
            .map(|panel| (panel.instance, panel.mounted_toolbar.window))
            .collect();
        host.mount_initial_containers();
        assert_eq!(
            host.panel_mgr
                .panels
                .iter()
                .map(|panel| (panel.instance, panel.mounted_toolbar.window))
                .collect::<Vec<_>>(),
            identities
        );
        assert!(
            host.panel_mgr
                .panels
                .iter()
                .all(|panel| panel.local.is_none() && panel.needs_launch() && panel.pid.is_none())
        );
    }
}

#[cfg(test)]
mod display_preferences_tests {
    use super::*;
    use crate::{SettingsOwner, SettingsWindow, settings::SettingsConfiguration};
    use std::rc::Rc;
    use tekes_ui_settings::{Draft, Snapshot, Submission};

    #[test]
    fn loaded_saved_and_undo_snapshots_update_original_hosts_and_independent_settings() {
        let path = std::env::temp_dir()
            .join(format!(
                "settings-display-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ))
            .join("settings.toml");
        let owner = SettingsOwner::new(
            SettingsWindow::from_toml(
                include_str!("test_fixtures/apphost.settings.toml"),
                path.clone(),
            )
            .unwrap(),
        )
        .unwrap()
        .with_display_preferences(
            "general/appearance/appearance",
            "general/appearance/text-size",
        )
        .unwrap();
        let provider = owner.0.borrow().provider.clone();
        let schema = owner.0.borrow().options.schema.clone();
        let initial = provider.load().unwrap();
        let mut draft = Draft::new(initial.clone());
        draft.edit(&schema.settings[0], "dark".into());
        draft.edit(&schema.settings[1], "120".into());
        let saved = provider
            .commit(&draft.submit(&schema, "display-save".into()).unwrap())
            .unwrap();
        let editor = crate::LocalContainer::new(
            "editor",
            tekes_ui_controls::composition::Content::new(
                ComponentId(1),
                tekes_ui_controls::composition::TextFieldContent::new("Title", "Unsubmitted text"),
            ),
        )
        .unwrap();
        let mut first =
            Host::from_columns(vec![editor.into()], false, None).with_theme(Theme::LIGHT_INCREASED);
        first.mount_initial_containers();
        let mut input_before = None;
        first.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |host| {
                assert!(host.focus(Some(ComponentId(1)), true));
                host.event(&ContentEvent::Preedit {
                    text: "中文".into(),
                    selection: 0..2,
                    clauses: std::iter::once(0..2).collect(),
                    replacement: None,
                });
                let input = host.focused_text().unwrap().input();
                input_before = Some((input.text().to_owned(), input.marked()));
            });
        let mut second = Host::new(vec![], false, None).with_theme(Theme::LIGHT);
        first
            .configure_settings(Some(SettingsConfiguration::Shared(owner.clone())))
            .unwrap();
        second
            .configure_settings(Some(SettingsConfiguration::Shared(owner.clone())))
            .unwrap();
        // Same admission called by the startup worker completion, before any
        // Settings window opens. These are actual on-disk effective values.
        owner.publish_display(&provider.load().unwrap()).unwrap();
        assert!(
            first
                .settings_mgr
                .settings_display
                .as_mut()
                .unwrap()
                .apply(&mut first.theme, &mut first.text)
        );
        assert!(
            second
                .settings_mgr
                .settings_display
                .as_mut()
                .unwrap()
                .apply(&mut second.theme, &mut second.text)
        );
        first.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |host| {
                assert_eq!(host.focused(), Some(ComponentId(1)));
                assert!(
                    host.is_composing(),
                    "style changes preserve original composition"
                );
                let input = host.focused_text().unwrap().input();
                assert_eq!(
                    (input.text().to_owned(), input.marked()),
                    input_before.clone().unwrap()
                );
            });
        assert_eq!(first.theme, Theme::DARK_INCREASED);
        assert_eq!(second.theme, Theme::DARK);
        assert!((first.text.type_scale() - 1.2).abs() < 1e-6);
        assert!((second.text.type_scale() - 1.2).abs() < 1e-6);
        owner.publish_display(&initial).unwrap(); // Real late-startup-read scenario.
        assert!(
            !first
                .settings_mgr
                .settings_display
                .as_mut()
                .unwrap()
                .apply(&mut first.theme, &mut first.text)
        );

        let mut surface = crate::settings::SettingsSurface::new(
            owner.0.borrow().options.clone(),
            provider.clone(),
            saved.clone(),
        )
        .unwrap();
        surface.display = owner.0.borrow().display.clone();
        let shared = Rc::new(std::cell::RefCell::new(surface));
        let mut child = first.create_settings_host(shared.clone()).unwrap();
        assert!(child.settings_mgr.settings_owner.is_none());
        child
            .settings_mgr
            .settings_display
            .as_mut()
            .unwrap()
            .apply(&mut child.theme, &mut child.text);
        assert_eq!(child.theme, Theme::DARK_INCREASED);
        // Undo's provider receipt advances revision and restores effective defaults.
        let target = Snapshot {
            revision: saved.revision + 1,
            last_commit_id: "display-undo".into(),
            overrides: initial.overrides,
        };
        let undone = provider
            .commit(&Submission::replacement(&saved, &target).unwrap())
            .unwrap();
        crate::settings::SettingsDisplayState::publish(
            shared.borrow().display.as_ref().unwrap(),
            &undone,
        )
        .unwrap();
        first
            .settings_mgr
            .settings_display
            .as_mut()
            .unwrap()
            .system_theme = Theme::LIGHT_INCREASED;
        second
            .settings_mgr
            .settings_display
            .as_mut()
            .unwrap()
            .system_theme = Theme::DARK;
        child
            .settings_mgr
            .settings_display
            .as_mut()
            .unwrap()
            .system_theme = Theme::DARK_INCREASED;
        first
            .settings_mgr
            .settings_display
            .as_mut()
            .unwrap()
            .apply(&mut first.theme, &mut first.text);
        second
            .settings_mgr
            .settings_display
            .as_mut()
            .unwrap()
            .apply(&mut second.theme, &mut second.text);
        child
            .settings_mgr
            .settings_display
            .as_mut()
            .unwrap()
            .apply(&mut child.theme, &mut child.text);
        assert_eq!(first.theme, Theme::LIGHT_INCREASED);
        assert_eq!(second.theme, Theme::DARK);
        assert_eq!(child.theme, Theme::DARK_INCREASED);
        assert_eq!(first.text.type_scale(), 1.);
        assert_eq!(child.text.type_scale(), 1.);
        drop(first);
        drop(second);
        drop(owner);
        // Independent Settings retains display values, not its original owner.
        assert!(
            child
                .settings_mgr
                .settings_display
                .as_ref()
                .unwrap()
                .owner
                .upgrade()
                .is_none()
        );
        let redo = Snapshot {
            revision: undone.revision + 1,
            last_commit_id: "display-redo".into(),
            overrides: saved.overrides,
        };
        let redone = provider
            .commit(&Submission::replacement(&undone, &redo).unwrap())
            .unwrap();
        crate::settings::SettingsDisplayState::publish(
            shared.borrow().display.as_ref().unwrap(),
            &redone,
        )
        .unwrap();
        assert!(
            child
                .settings_mgr
                .settings_display
                .as_mut()
                .unwrap()
                .apply(&mut child.theme, &mut child.text)
        );
        assert!((child.text.type_scale() - 1.2).abs() < 1e-6);
        drop(child);
        drop(shared);
        drop(provider);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn display_binding_rejects_unrelated_fields_and_invalid_loaded_values() {
        let path = std::env::temp_dir()
            .join(format!(
                "settings-display-invalid-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ))
            .join("settings.toml");
        let options = SettingsWindow::from_toml(
            include_str!("test_fixtures/apphost.settings.toml"),
            path.clone(),
        )
        .unwrap();
        let field = options
            .schema
            .settings
            .iter()
            .find(|f| f.id == "general/appearance/appearance")
            .unwrap();
        assert_eq!(
            field.presentation,
            tekes_ui_settings::FieldPresentation::Radio
        );
        let form_schema = options.schema.for_item("general/appearance").unwrap();
        let form = tekes_ui_settings::SettingsForm::new(
            &form_schema,
            &tekes_ui_settings::Draft::new(Snapshot::default()),
        )
        .unwrap();
        assert!(
            form.host()
                .get(ComponentId(100))
                .unwrap()
                .component::<tekes_ui_controls::composition::RadioGroupContent>()
                .is_some()
        );
        let owner = SettingsOwner::new(options).unwrap();
        let wrong_kind = owner
            .clone()
            .with_display_preferences(
                "general/appearance/text-size",
                "general/appearance/appearance",
            )
            .unwrap_err();
        assert!(
            wrong_kind
                .to_string()
                .contains("appearance preference requires system/light/dark enum values")
        );
        let short_id = owner
            .clone()
            .with_display_preferences("appearance", "text-size")
            .unwrap_err();
        assert!(
            short_id
                .to_string()
                .contains("unknown display preference appearance")
        );
        let owner = owner
            .with_display_preferences(
                "general/appearance/appearance",
                "general/appearance/text-size",
            )
            .unwrap();
        let mut invalid = Snapshot::default();
        let mut values = tekes_ui_settings::Value::Table(Default::default());
        values.as_table_mut().unwrap().insert(
            "appearance".into(),
            tekes_ui_settings::Value::String("unknown".into()),
        );
        invalid.overrides.insert("general".into(), values);
        assert!(owner.publish_display(&invalid).is_err());
        assert!(
            owner
                .0
                .borrow()
                .display
                .as_ref()
                .unwrap()
                .borrow()
                .preferences
                .is_none()
        );
        drop(owner);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}

#[cfg(test)]
mod form_keyboard_owner_tests {
    use super::*;
    use crate::window_toolbar::{Contents, Declaration, Source};
    use crate::{SettingsDisplayMode, SettingsWindow, settings::SettingsSurface};
    use std::{cell::RefCell, rc::Rc};
    use tekes_ui_controls::composition::{
        RadioGroupContent, ToolbarButtonDeclaration, ToolbarGroupOverflow, ToolbarPlacement,
        ToolbarRegion,
    };
    use tekes_ui_platform_macos::Modifiers;
    use tekes_ui_settings::{FileProvider, Snapshot};

    fn key(code: u16, down: bool) -> ContentKeyEvent {
        toolbar_key(KeyEvent {
            kind: if down {
                KeyEventKind::Down
            } else {
                KeyEventKind::Up
            },
            key_code: code,
            modifiers: Modifiers::NONE,
            is_repeat: false,
            characters: if code == 48 { "\t" } else { " " }.into(),
            characters_ignoring_modifiers: if code == 48 { "\t" } else { " " }.into(),
        })
    }

    fn fixture() -> (Host, Rc<RefCell<SettingsSurface>>, std::path::PathBuf) {
        fixture_source(include_str!("test_fixtures/apphost.settings.toml"))
    }
    fn fixture_source(source: &str) -> (Host, Rc<RefCell<SettingsSurface>>, std::path::PathBuf) {
        static NEXT_FIXTURE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let fixture_id = NEXT_FIXTURE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir()
            .join(format!(
                "settings-keyboard-owner-{}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                fixture_id
            ))
            .join("settings.toml");
        let options = SettingsWindow::from_toml(source, path.clone())
            .unwrap()
            .display_mode(SettingsDisplayMode::Independent);
        let provider = FileProvider::open(path.clone(), options.schema.namespace.clone()).unwrap();
        let mut surface = SettingsSurface::new(options, provider, Snapshot::default()).unwrap();
        surface.show();
        let surface = Rc::new(RefCell::new(surface));
        let parent = Host::new(vec![], false, None);
        let mut host = parent.create_settings_host(surface.clone()).unwrap();
        let frames = [
            Rect::new(0., 42., 225., 598.),
            Rect::new(225., 42., 675., 598.),
        ];
        for (i, (panel, frame)) in host.panel_mgr.panels.iter_mut().zip(frames).enumerate() {
            panel.bounds = frame;
            let frame = if i == 1 {
                tekes_ui_settings::SettingsForm::body_rect(&mut host.text, frame)
            } else {
                frame
            };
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
        // Mount the real visibility contribution used by production Settings.
        // Focus is acquired by the original Tab producer, never assigned here.
        host.panel_mgr.panels[0]
            .mounted_toolbar
            .sync(
                Rect::new(0., 0., 900., 640.),
                vec![ToolbarRegion::new(
                    ComponentId(91020),
                    Rect::new(0., 0., 225., 42.),
                )],
                vec![Declaration {
                    id: Host::toolbar_group(ToolbarTarget::Visibility(0)),
                    region: ComponentId(91020),
                    placement: ToolbarPlacement::Navigation,
                    order: 0,
                    contents: Contents::Commands(
                        vec![ToolbarButtonDeclaration {
                            id: 0x5601,
                            icon: None,
                            text: "Hide leading panel".into(),
                            hint: None,
                            enabled: true,
                        }],
                        ToolbarGroupOverflow::Together,
                    ),
                    source: Source::Visibility(0),
                    preserves_focus: false,
                }],
            )
            .unwrap();
        host.panel_mgr.panels[0]
            .mounted_toolbar
            .host
            .render(&mut Scene::new(), &mut host.text, Theme::LIGHT.into())
            .unwrap();
        (host, surface, path)
    }

    fn render_original_panels(host: &mut Host) {
        for (i, panel) in host.panel_mgr.panels.iter_mut().enumerate() {
            let frame = if i == 1 {
                tekes_ui_settings::SettingsForm::body_rect(&mut host.text, panel.bounds)
            } else {
                panel.bounds
            };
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
    }

    #[test]
    fn search_blur_to_original_form_keeps_clicked_editor_and_draft() {
        let (mut host, surface, path) =
            fixture_source(include_str!("test_fixtures/layout.schema.toml"));
        // Independent fixture supplies the real mounted form; install the
        // Exclusive header declaration used by this interaction.
        {
            let mut state = surface.borrow_mut();
            state.sidebar =
                tekes_ui_settings::SettingsSidebar::new_with_back(&state.schema).unwrap();
            let selected = state.selected.clone();
            state.sidebar.select(&selected);
        }
        let draw_header = |host: &mut Host| {
            pinned_header_tests::render_header(
                &mut surface.borrow_mut().sidebar,
                &mut host.text,
                host.panel_mgr.panels[0].bounds,
            );
        };
        draw_header(&mut host);
        let field = surface
            .borrow()
            .form
            .host()
            .get(ComponentId(100))
            .unwrap()
            .frame()
            .center();
        host.settings_form_input(&ContentEvent::PointerDown(field))
            .unwrap();
        host.settings_form_input(&ContentEvent::PointerUp(field))
            .unwrap();
        host.settings_form_input(&ContentEvent::TextCommand(
            tekes_ui_controls::TextEditCommand::SelectAll,
        ))
        .unwrap();
        host.settings_form_input(&ContentEvent::Commit {
            text: "Retained draft".into(),
            replacement: None,
        })
        .unwrap();
        let chip = surface
            .borrow()
            .sidebar
            .host()
            .get(ComponentId(10))
            .unwrap()
            .frame()
            .center();
        host.settings_sidebar_input(&ContentEvent::PointerDown(chip))
            .unwrap();
        host.settings_sidebar_input(&ContentEvent::PointerUp(chip))
            .unwrap();
        draw_header(&mut host);
        host.settings_sidebar_input(&ContentEvent::Commit {
            text: "行距倍数".into(),
            replacement: None,
        })
        .unwrap();
        surface.borrow_mut().sidebar.sync_search().unwrap();
        draw_header(&mut host);
        host.settings_form_input(&ContentEvent::PointerDown(field))
            .unwrap();
        surface.borrow_mut().sidebar.sync_search().unwrap();
        draw_header(&mut host);
        host.settings_form_input(&ContentEvent::PointerUp(field))
            .unwrap();
        let state = surface.borrow();
        assert_eq!(state.selected, "workspace/general");
        assert_eq!(state.form.host().focused(), Some(ComponentId(100)));
        assert_eq!(
            state.form.host().focused_text().unwrap().text(),
            "Retained draft"
        );
        assert_eq!(state.sidebar.host().focused(), None);
        assert!(state.sidebar.host().get(ComponentId(6)).is_some());
        drop(state);
        assert!(surface.borrow_mut().sidebar.cancel_search().unwrap());
        let state = surface.borrow();
        assert!(state.sidebar.host().get(ComponentId(6)).is_none());
        assert!(state.sidebar.has_back_button());
        assert!(state.sidebar.host().get(ComponentId(10)).is_some());
        assert_eq!(state.form.host().focused(), Some(ComponentId(100)));
        drop(state);
        drop(host);
        drop(surface);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn original_settings_keyboard_route_traverses_scopes_and_space_selects_form_radio() {
        let (mut host, surface, path) = fixture();
        // This same key entry point is called by the actual native toolbar
        // route; no test injects Tab directly into the form helper.
        assert!(host.toolbar_key_input(key(48, true)).unwrap());
        assert_eq!(
            host.actual_toolbar_owner(),
            Some(ToolbarTarget::Visibility(0))
        );
        assert!(host.toolbar_key_input(key(48, true)).unwrap());
        assert!(surface.borrow().sidebar.host().focused().is_some());
        assert!(surface.borrow().form.host().focused().is_none());
        assert!(host.actual_toolbar_owner().is_none());
        assert!(host.toolbar_key_input(key(48, true)).unwrap());
        assert_eq!(
            surface.borrow().form.host().focused(),
            Some(ComponentId(100))
        );
        assert!(surface.borrow().sidebar.host().focused().is_none());
        assert!(host.actual_toolbar_owner().is_none());
        assert!(host.toolbar_mgr.toolbar_focus_lease.is_none());
        let mut modified = key(48, true);
        modified.modifiers.command = true;
        assert!(!host.toolbar_key_input(modified).unwrap());
        assert_eq!(
            surface.borrow().form.host().focused(),
            Some(ComponentId(100))
        );
        for down in [true, false] {
            assert!(!host.toolbar_key_input(key(49, down)).unwrap());
            host.settings_form_input(&ContentEvent::KeyInput(key(49, down)))
                .unwrap();
        }
        assert!(!surface.borrow().form.has_open_menu());
        assert!(host.layout.leading_visible);
        render_original_panels(&mut host);
        assert!(host.toolbar_key_input(key(48, true)).unwrap());
        assert_eq!(
            surface.borrow().form.host().focused(),
            Some(ComponentId(101))
        );
        assert!(host.actual_toolbar_owner().is_none());
        assert!(surface.borrow().sidebar.host().focused().is_none());
        drop(host);
        drop(surface);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn original_settings_keyboard_route_reverses_scopes_and_wraps_the_window() {
        let (mut host, surface, path) = fixture();
        for _ in 0..3 {
            assert!(host.toolbar_key_input(key(48, true)).unwrap());
            // Native input requests a redraw; the next native key is routed
            // against geometry from the resulting original panel render.
            render_original_panels(&mut host);
        }
        assert_eq!(
            surface.borrow().form.host().focused(),
            Some(ComponentId(100))
        );
        let mut reverse = key(48, true);
        reverse.key = Some(ControlKey::Tab { reverse: true });
        reverse.modifiers.shift = true;
        assert!(host.toolbar_key_input(reverse.clone()).unwrap());
        render_original_panels(&mut host);
        assert!(surface.borrow().sidebar.host().focused().is_some());
        assert!(surface.borrow().form.host().focused().is_none());
        assert!(host.toolbar_key_input(reverse.clone()).unwrap());
        render_original_panels(&mut host);
        assert_eq!(
            host.actual_toolbar_owner(),
            Some(ToolbarTarget::Visibility(0))
        );
        assert!(host.toolbar_key_input(reverse).unwrap());
        render_original_panels(&mut host);
        assert!(surface.borrow().form.host().focused().is_some());
        assert!(host.actual_toolbar_owner().is_none());
        assert!(host.layout.leading_visible);
        drop(host);
        drop(surface);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn native_text_key_tab_leaves_last_valid_settings_number() {
        use tekes_ui_platform_macos::{TextKeyContext, TextKeyDisposition, TextKeyEvent};

        let (mut host, surface, path) = fixture();
        for _ in 0..4 {
            host.toolbar_key_input(key(48, true)).unwrap();
            render_original_panels(&mut host);
        }
        assert_eq!(
            surface.borrow().form.host().focused(),
            Some(ComponentId(101))
        );
        let context = TextKeyContext {
            id: 1,
            key: KeyEvent {
                kind: KeyEventKind::Down,
                key_code: 48,
                modifiers: Modifiers::NONE,
                is_repeat: false,
                characters: "\t".into(),
                characters_ignoring_modifiers: "\t".into(),
            },
            composing_at_start: false,
        };
        // Mirror settings_event's native adapter and routing boundaries. The
        // command arrives inside the text-key span, before completion commits
        // the original editor's deferred Tab.
        let started = window_toolbar_mount::native_toolbar_event(&Event::TextKey(
            TextKeyEvent::Started(context.clone()),
        ))
        .unwrap();
        host.settings_form_input(&started).unwrap();
        host.settings_scope_tab(
            false,
            &ContentEvent::TextCommand(tekes_ui_controls::TextEditCommand::InsertTab),
        )
        .unwrap();
        assert_eq!(
            surface.borrow().form.host().focused(),
            Some(ComponentId(101))
        );
        assert!(host.actual_toolbar_owner().is_none());
        let finished =
            window_toolbar_mount::native_toolbar_event(&Event::TextKey(TextKeyEvent::Finished {
                context,
                input_context_handled: Some(true),
                disposition: TextKeyDisposition::CommandDispatched,
                text_callbacks: 0,
                command_callbacks: 1,
            }))
            .unwrap();
        host.settings_scope_tab(false, &finished).unwrap();
        assert_eq!(
            host.actual_toolbar_owner(),
            Some(ToolbarTarget::Visibility(0)),
            "completed Tab at the last valid field must advance to the next window scope"
        );
        assert!(surface.borrow().form.host().focused().is_none());
        host.settings_scope_tab(false, &finished).unwrap();
        assert_eq!(
            host.actual_toolbar_owner(),
            Some(ToolbarTarget::Visibility(0)),
            "duplicate completion must not advance another scope"
        );
        drop(host);
        drop(surface);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn native_text_key_tab_retains_invalid_composing_and_input_consumed_number() {
        for case in ["invalid", "composing", "input-consumed"] {
            let (mut host, surface, path) = fixture();
            for _ in 0..4 {
                host.toolbar_key_input(key(48, true)).unwrap();
                render_original_panels(&mut host);
            }
            assert_eq!(
                surface.borrow().form.host().focused(),
                Some(ComponentId(101))
            );
            if case == "invalid" {
                host.settings_form_input(&ContentEvent::TextCommand(
                    tekes_ui_controls::TextEditCommand::SelectAll,
                ))
                .unwrap();
                host.settings_form_input(&ContentEvent::Commit {
                    text: "999".into(),
                    replacement: None,
                })
                .unwrap();
            } else if case == "composing" {
                host.settings_form_input(&ContentEvent::Preedit {
                    text: "1".into(),
                    selection: 0..1,
                    clauses: std::iter::once(0..1).collect(),
                    replacement: None,
                })
                .unwrap();
            }
            let (text, marked) = {
                let state = surface.borrow();
                let input = state.form.host().focused_text().unwrap().input();
                (input.text().to_owned(), input.marked())
            };
            host.settings_form_input(&ContentEvent::TextKeyStart {
                id: 1,
                key: key(48, true),
                composing: case == "composing",
            })
            .unwrap();
            // InputContextConsumed means the input context supplied no callbacks.
            if case != "input-consumed" {
                host.settings_scope_tab(
                    false,
                    &ContentEvent::TextCommand(tekes_ui_controls::TextEditCommand::InsertTab),
                )
                .unwrap();
            }
            let finished = ContentEvent::TextKeyEnd {
                id: 1,
                input_context_consumed: case == "input-consumed",
            };
            for _ in 0..2 {
                host.settings_scope_tab(false, &finished).unwrap();
                let state = surface.borrow();
                assert_eq!(
                    state.form.host().focused(),
                    Some(ComponentId(101)),
                    "{case}"
                );
                let input = state.form.host().focused_text().unwrap().input();
                assert_eq!(input.text(), text, "{case}");
                assert_eq!(input.marked(), marked, "{case}");
                assert!(state.sidebar.host().focused().is_none(), "{case}");
                assert!(host.actual_toolbar_owner().is_none(), "{case}");
            }
            drop(host);
            drop(surface);
            std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
        }
    }

    #[test]
    fn native_text_key_backtab_moves_number_to_radio_once() {
        let (mut host, surface, path) = fixture();
        for _ in 0..4 {
            host.toolbar_key_input(key(48, true)).unwrap();
            render_original_panels(&mut host);
        }
        assert_eq!(
            surface.borrow().form.host().focused(),
            Some(ComponentId(101))
        );
        let mut reverse = key(48, true);
        reverse.key = Some(ControlKey::Tab { reverse: true });
        reverse.modifiers.shift = true;
        host.settings_form_input(&ContentEvent::TextKeyStart {
            id: 1,
            key: reverse,
            composing: false,
        })
        .unwrap();
        host.settings_scope_tab(
            true,
            &ContentEvent::TextCommand(tekes_ui_controls::TextEditCommand::InsertBacktab),
        )
        .unwrap();
        assert_eq!(
            surface.borrow().form.host().focused(),
            Some(ComponentId(101))
        );
        let finished = ContentEvent::TextKeyEnd {
            id: 1,
            input_context_consumed: false,
        };
        for _ in 0..2 {
            host.settings_scope_tab(true, &finished).unwrap();
            assert_eq!(
                surface.borrow().form.host().focused(),
                Some(ComponentId(100))
            );
            assert!(surface.borrow().sidebar.host().focused().is_none());
            assert!(host.actual_toolbar_owner().is_none());
        }
        drop(host);
        drop(surface);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn original_settings_scope_tab_keeps_invalid_number_and_composition_in_their_owner() {
        let (mut host, surface, path) = fixture();
        for _ in 0..4 {
            assert!(host.toolbar_key_input(key(48, true)).unwrap());
        }
        assert_eq!(
            surface.borrow().form.host().focused(),
            Some(ComponentId(101))
        );
        host.settings_form_input(&ContentEvent::TextCommand(
            tekes_ui_controls::TextEditCommand::SelectAll,
        ))
        .unwrap();
        host.settings_form_input(&ContentEvent::Commit {
            text: "999".into(),
            replacement: None,
        })
        .unwrap();
        assert!(surface.borrow().form.has_number_draft());
        let invalid = surface
            .borrow()
            .form
            .host()
            .focused_text()
            .unwrap()
            .text()
            .to_owned();
        assert!(host.toolbar_key_input(key(48, true)).unwrap());
        assert_eq!(
            surface.borrow().form.host().focused(),
            Some(ComponentId(101))
        );
        assert!(host.actual_toolbar_owner().is_none());
        assert_eq!(
            surface.borrow().form.host().focused_text().unwrap().text(),
            invalid
        );
        // Correct/discard through the original editor, not a focus reset.
        host.settings_form_input(&ContentEvent::Key {
            key: ControlKey::Escape,
            down: true,
        })
        .unwrap();
        host.settings_form_input(&ContentEvent::Preedit {
            text: "1".into(),
            selection: 0..1,
            clauses: std::iter::once(0..1).collect(),
            replacement: None,
        })
        .unwrap();
        assert!(surface.borrow().form.host().is_composing());
        let marked = surface
            .borrow()
            .form
            .host()
            .focused_text()
            .unwrap()
            .marked();
        assert!(host.toolbar_key_input(key(48, true)).unwrap());
        assert_eq!(
            surface.borrow().form.host().focused(),
            Some(ComponentId(101))
        );
        assert_eq!(
            surface
                .borrow()
                .form
                .host()
                .focused_text()
                .unwrap()
                .marked(),
            marked
        );
        assert!(surface.borrow().sidebar.host().focused().is_none());
        assert!(host.actual_toolbar_owner().is_none());
        assert!(host.layout.leading_visible);
        drop(host);
        drop(surface);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn original_settings_form_tab_retires_toolbar_owner_before_space_selects_theme_radio() {
        let (mut host, surface, path) = fixture();
        host.toolbar_key_input(key(48, true)).unwrap();
        assert_eq!(
            host.actual_toolbar_owner(),
            Some(ToolbarTarget::Visibility(0))
        );
        assert!(host.layout.leading_visible);
        // This is the original mounted form-input boundary when a Tab reaches
        // form navigation; the outer toolbar consumed decision has its own test.
        host.settings_form_input(&ContentEvent::KeyInput(key(48, true)))
            .unwrap();
        assert_eq!(
            surface.borrow().form.host().focused(),
            Some(ComponentId(100))
        );
        assert!(
            host.panel_mgr.panels.iter().all(|panel| panel
                .mounted_toolbar
                .host
                .content_host()
                .focused()
                .is_none()),
            "form Tab must retire every toolbar keyboard owner"
        );
        assert!(host.toolbar_mgr.toolbar_focus.is_none());
        assert!(host.toolbar_mgr.toolbar_focus_lease.is_none());
        for down in [true, false] {
            let consumed = host.toolbar_key_input(key(49, down)).unwrap();
            assert!(
                !consumed,
                "an unfocused toolbar must let Space reach the form"
            );
            host.settings_form_input(&ContentEvent::KeyInput(key(49, down)))
                .unwrap();
        }
        assert_eq!(
            surface
                .borrow()
                .form
                .host()
                .get(ComponentId(100))
                .unwrap()
                .component::<RadioGroupContent>()
                .unwrap()
                .model()
                .selected,
            Some(0),
            "Space stays with the original selected Theme radio option"
        );
        assert!(surface.borrow().form.host().input_overlay_owner().is_none());
        assert!(
            host.layout.leading_visible,
            "Space must not invoke the old toolbar visibility command"
        );
        drop(host);
        drop(surface);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
    #[test]
    fn actual_general_radio_raw_pointer_selection_updates_draft_without_remount() {
        let (mut host, surface, path) = fixture();
        render_original_panels(&mut host);
        let id = ComponentId(100);
        let (mount, point, selected, radio_layout, radio_frame, row_frame) = {
            let state = surface.borrow();
            let radio = state
                .form
                .host()
                .get(id)
                .unwrap()
                .component::<RadioGroupContent>()
                .unwrap();
            (
                state.form.host().semantic_mount(id),
                radio.view().layout().rows[2].frame().center(),
                radio.model().selected,
                radio.view().layout().clone(),
                state.form.host().get(id).unwrap().frame(),
                state
                    .form
                    .host()
                    .get(ComponentId(1_u64 << 32))
                    .unwrap()
                    .frame(),
            )
        };
        assert_eq!(radio_layout.rows.len(), 3);
        assert!(
            radio_layout
                .rows
                .iter()
                .all(|row| row.frame().center().y == radio_layout.rows[0].frame().center().y)
        );
        assert!(
            radio_layout
                .rows
                .windows(2)
                .all(|rows| { rows[0].frame().min_x() < rows[1].frame().min_x() })
        );
        assert_eq!(
            radio_frame.max_x(),
            row_frame.max_x()
                - tekes_ui_tokens::proposal::metric("spacing", "space-grouped-form-row-inline")
                    .unwrap()
        );
        assert_eq!(selected, Some(0));
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            host.settings_form_input(&ContentEvent::Pointer(PointerEvent {
                position: point,
                phase,
                button: Some(PointerButton::Secondary),
                modifiers: PointerModifiers::default(),
                click_count: 1,
            }))
            .unwrap();
        }
        assert_eq!(
            surface
                .borrow()
                .draft
                .display(&surface.borrow().view_schema.settings[0]),
            "system",
            "secondary clicks must not select a radio option"
        );
        // Collection mutably visits the original field nodes. Republish layout
        // as the native render loop does before the next independent gesture.
        render_original_panels(&mut host);
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            host.settings_form_input(&ContentEvent::Pointer(PointerEvent {
                position: point,
                phase,
                button: Some(PointerButton::Primary),
                modifiers: PointerModifiers::default(),
                click_count: 1,
            }))
            .unwrap();
            if phase == PointerPhase::Down {
                assert!(
                    !surface.borrow().form.host().event_bubbled(),
                    "native Primary PointerDown on an exposed radio row is handled"
                );
            }
        }
        {
            let state = surface.borrow();
            assert_eq!(state.draft.display(&state.view_schema.settings[0]), "dark");
        }
        assert_eq!(
            surface
                .borrow()
                .form
                .host()
                .get(id)
                .unwrap()
                .component::<RadioGroupContent>()
                .unwrap()
                .model()
                .selected,
            Some(2)
        );
        assert!(
            surface.borrow().form.host().input_overlay_owner().is_none(),
            "radio choice never creates a popup"
        );
        {
            let mut state = surface.borrow_mut();
            let schema = state.view_schema.clone();
            state.draft.edit(&schema.settings[0], "light".into());
            let draft = state.draft.clone();
            state.form.replace_values(&schema, &draft);
        }
        assert_eq!(surface.borrow().form.host().semantic_mount(id), mount);
        assert_eq!(
            surface
                .borrow()
                .form
                .host()
                .get(id)
                .unwrap()
                .component::<RadioGroupContent>()
                .unwrap()
                .model()
                .selected,
            Some(1)
        );
        drop(host);
        drop(surface);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
    #[test]
    fn default_enum_menu_tab_stays_in_the_form_scope() {
        let source = include_str!("test_fixtures/apphost.settings.toml")
            .replace("presentation = \"radio\"\n", "");
        let (mut host, surface, path) = fixture_source(&source);
        for _ in 0..3 {
            assert!(host.toolbar_key_input(key(48, true)).unwrap());
            render_original_panels(&mut host);
        }
        for down in [true, false] {
            assert!(!host.toolbar_key_input(key(49, down)).unwrap());
            host.settings_form_input(&ContentEvent::KeyInput(key(49, down)))
                .unwrap();
        }
        assert!(surface.borrow().form.has_open_menu());
        render_original_panels(&mut host);
        assert!(host.toolbar_key_input(key(48, true)).unwrap());
        // The original Menu closes and advances once within the form. The
        // same Tab must not also escape to sidebar/toolbar scope navigation.
        assert!(!surface.borrow().form.has_open_menu());
        assert_eq!(
            surface.borrow().form.host().focused(),
            Some(ComponentId(101))
        );
        assert!(host.actual_toolbar_owner().is_none());
        assert!(surface.borrow().sidebar.host().focused().is_none());
        drop(host);
        drop(surface);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn settings_clipboard_respects_marked_read_only_and_cuts_full_selection() {
        use std::cell::RefCell;
        use tekes_ui_controls::composition::TextFieldContent;
        use tekes_ui_module_runtime::ContentClipboard;
        use tekes_ui_platform_macos::{Modifiers, TextEditCommand as NativeCmd};

        struct MockClipboard {
            text: RefCell<Option<String>>,
            writes: RefCell<Vec<String>>,
        }
        impl ContentClipboard for MockClipboard {
            fn clipboard_text(&self) -> Option<String> {
                self.text.borrow().clone()
            }
            fn set_clipboard_text(&self, text: &str) {
                *self.text.borrow_mut() = Some(text.to_owned());
                self.writes.borrow_mut().push(text.to_owned());
            }
        }

        let source = r#"
schema_version = 1
namespace = "tekes-clipboard-test"
provider = "clipboard.settings"

[[pages]]
id = "general"
label = "General"

[[groups]]
id = "editing"
page = "general"
label = "Editing"

[[groups.items]]
id = "text"
label = "Text"

[[groups.items.fields]]
id = "title"
path = ["editing", "title"]
label = "Title"
type = "string"
default = "Hello world"

[[groups.items.fields]]
id = "locked"
path = ["editing", "locked"]
label = "Locked"
type = "string"
default = "ReadOnlyVal"
"#;
        let (mut host, surface, path) = fixture_source(source);
        let shared = host.settings_mgr.settings.as_ref().unwrap().clone();
        let clipboard = MockClipboard {
            text: RefCell::new(Some("CLIP".into())),
            writes: RefCell::new(Vec::new()),
        };
        let cmd_key = |ch: &str| {
            Event::Key(KeyEvent {
                kind: KeyEventKind::Down,
                key_code: 0,
                characters: ch.into(),
                characters_ignoring_modifiers: ch.into(),
                modifiers: Modifiers {
                    command: true,
                    ..Modifiers::NONE
                },
                is_repeat: false,
            })
        };

        // Focus "title" (ComponentId(100)), collapse selection to end, and enter IME preedit.
        {
            let mut s = shared.borrow_mut();
            assert!(s.form.focus(Some(ComponentId(100)), true));
            s.form.with_host_mut(|host| {
                host.get_mut(ComponentId(100))
                    .unwrap()
                    .component_mut::<TextFieldContent>()
                    .unwrap()
                    .select_range(11..11);
            });
        }
        render_original_panels(&mut host);
        host.settings_form_input(&ContentEvent::Preedit {
            text: "ni".into(),
            selection: 2..2,
            clauses: std::iter::once(0..2).collect(),
            replacement: None,
        })
        .unwrap();
        {
            let mut s = shared.borrow_mut();
            assert!(s.form.host().focused_text().unwrap().marked().is_some());
            for ev in [
                cmd_key("v"),
                cmd_key("x"),
                Event::TextCommand(NativeCmd::Paste),
                Event::TextCommand(NativeCmd::Cut),
            ] {
                let cmd = settings_clipboard_command(&ev).unwrap();
                assert!(
                    host.settings_form_clipboard_event(cmd, &mut s, &clipboard)
                        .is_none()
                );
            }
            let surf = s.form.host().focused_text().unwrap();
            assert_eq!(surf.text(), "Hello worldni");
            assert_eq!(surf.marked(), Some(11..13));
            assert!(clipboard.writes.borrow().is_empty());
        }

        // Unmark and verify Cmd+X / TextCommand::Cut copy and delete the full selection.
        host.settings_form_input(&ContentEvent::Unmark).unwrap();
        {
            let mut s = shared.borrow_mut();
            s.form.with_host_mut(|host| {
                host.get_mut(ComponentId(100))
                    .unwrap()
                    .component_mut::<TextFieldContent>()
                    .unwrap()
                    .select_range(6..13);
            });
        }
        {
            let cmd = settings_clipboard_command(&cmd_key("x")).unwrap();
            let routed = {
                let mut s = shared.borrow_mut();
                host.settings_form_clipboard_event(cmd, &mut s, &clipboard)
                    .unwrap()
            };
            host.settings_form_input(&routed).unwrap();
            assert_eq!(clipboard.clipboard_text().as_deref(), Some("worldni"));
            let s = shared.borrow();
            assert_eq!(s.form.host().focused_text().unwrap().text(), "Hello ");
        }

        // Test TextCommand::Cut on multi-char selection "ell" (1..4).
        {
            let mut s = shared.borrow_mut();
            s.form.with_host_mut(|host| {
                host.get_mut(ComponentId(100))
                    .unwrap()
                    .component_mut::<TextFieldContent>()
                    .unwrap()
                    .select_range(1..4);
            });
        }
        {
            let cmd = settings_clipboard_command(&Event::TextCommand(NativeCmd::Cut)).unwrap();
            let routed = {
                let mut s = shared.borrow_mut();
                host.settings_form_clipboard_event(cmd, &mut s, &clipboard)
                    .unwrap()
            };
            host.settings_form_input(&routed).unwrap();
            assert_eq!(clipboard.clipboard_text().as_deref(), Some("ell"));
            let s = shared.borrow();
            assert_eq!(s.form.host().focused_text().unwrap().text(), "Ho ");
        }

        // Verify Paste replaces selection and Copy copies selection when unmarked & editable.
        {
            let mut s = shared.borrow_mut();
            s.form.with_host_mut(|host| {
                host.get_mut(ComponentId(100))
                    .unwrap()
                    .component_mut::<TextFieldContent>()
                    .unwrap()
                    .select_range(1..3);
            });
        }
        {
            let cmd = settings_clipboard_command(&cmd_key("c")).unwrap();
            let mut s = shared.borrow_mut();
            assert!(
                host.settings_form_clipboard_event(cmd, &mut s, &clipboard)
                    .is_none()
            );
            assert_eq!(clipboard.clipboard_text().as_deref(), Some("o "));
        }
        *clipboard.text.borrow_mut() = Some("i!".into());
        {
            let cmd = settings_clipboard_command(&Event::TextCommand(NativeCmd::Paste)).unwrap();
            let routed = {
                let mut s = shared.borrow_mut();
                host.settings_form_clipboard_event(cmd, &mut s, &clipboard)
                    .unwrap()
            };
            host.settings_form_input(&routed).unwrap();
            let s = shared.borrow();
            assert_eq!(s.form.host().focused_text().unwrap().text(), "Hi!");
        }

        // Focus read_only field (ComponentId(101)), select "Read", and verify Cut/Paste are blocked.
        render_original_panels(&mut host);
        {
            let mut s = shared.borrow_mut();
            assert!(s.form.focus(Some(ComponentId(101)), true));
            s.form.with_host_mut(|host| {
                let field = host
                    .get_mut(ComponentId(101))
                    .unwrap()
                    .component_mut::<TextFieldContent>()
                    .unwrap();
                field.set_read_only(true);
                field.select_range(0..4);
            });
        }
        render_original_panels(&mut host);
        clipboard.writes.borrow_mut().clear();
        {
            let mut s = shared.borrow_mut();
            for ev in [
                cmd_key("v"),
                cmd_key("x"),
                Event::TextCommand(NativeCmd::Paste),
                Event::TextCommand(NativeCmd::Cut),
            ] {
                let cmd = settings_clipboard_command(&ev).unwrap();
                assert!(
                    host.settings_form_clipboard_event(cmd, &mut s, &clipboard)
                        .is_none()
                );
            }
            assert_eq!(s.form.host().focused_text().unwrap().text(), "ReadOnlyVal");
            assert!(clipboard.writes.borrow().is_empty());
        }

        drop(host);
        drop(surface);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn settings_restoring_and_nav_busy_gates_block_text_key_and_text_unmark() {
        use tekes_ui_platform_macos::{
            KeyEvent, KeyEventKind, Modifiers, TextKeyContext, TextKeyDisposition, TextKeyEvent,
        };

        let source = include_str!("test_fixtures/apphost.settings.toml");
        let (host, surface, path) = fixture_source(source);
        let text_key_ev = Event::TextKey(TextKeyEvent::Finished {
            context: TextKeyContext {
                id: 1,
                key: KeyEvent {
                    kind: KeyEventKind::Down,
                    key_code: 48,
                    characters: "\t".into(),
                    characters_ignoring_modifiers: "\t".into(),
                    modifiers: Modifiers::NONE,
                    is_repeat: false,
                },
                composing_at_start: false,
            },
            input_context_handled: Some(false),
            disposition: TextKeyDisposition::Unhandled,
            text_callbacks: 0,
            command_callbacks: 0,
        });
        let unmark_ev = Event::TextUnmark;

        assert!(!host.settings_restoring_blocks(&text_key_ev));
        assert!(!host.settings_restoring_blocks(&unmark_ev));
        assert!(!Host::settings_nav_blocks_flag(false, &text_key_ev));
        assert!(!Host::settings_nav_blocks_flag(false, &unmark_ev));

        surface.borrow_mut().set_restoring_for_test(true);
        assert!(surface.borrow().restoring());
        assert!(host.settings_restoring_blocks(&text_key_ev));
        assert!(host.settings_restoring_blocks(&unmark_ev));
        surface.borrow_mut().set_restoring_for_test(false);

        assert!(Host::settings_nav_blocks_flag(true, &text_key_ev));
        assert!(Host::settings_nav_blocks_flag(true, &unmark_ev));

        drop(host);
        drop(surface);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
