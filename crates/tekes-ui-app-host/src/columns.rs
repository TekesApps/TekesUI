//! Window container assembly. Local views retain their original ContentHost;
//! process containers retain the compiled module registry and isolated transport.
use anyhow::Result;
use tekes_ui_controls::{
    ButtonTextRenderer, ControlMotionContext,
    composition::{
        Component, ComponentId, Content, ContentActionRecord, ContentEvent, ContentHost,
        ContentResponse, Lifecycle, PointerEvent, StackContent,
    },
};
use tekes_ui_scene::{Rect, Scene};
use tekes_ui_tokens::Palette;

/// Resource services for the current window render. `frame` and `clip` are the
/// root allocation, not the measured geometry of a descendant component.
/// Resource owners must scope registrations to `renderer.resource_identity()`.
pub struct ContainerRenderContext<'a> {
    pub renderer: &'a mut tekes_ui_render::Renderer,
    pub frame: Rect,
    pub clip: Rect,
    pub scale: f32,
    pub motion: Option<ControlMotionContext>,
    pub palette: Palette,
}
impl std::fmt::Debug for ContainerRenderContext<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContainerRenderContext")
            .field("frame", &self.frame)
            .field("clip", &self.clip)
            .field("scale", &self.scale)
            .field("motion", &self.motion)
            .field("palette", &self.palette)
            .finish_non_exhaustive()
    }
}

/// Borrow a current original host for one operation. Shared application state
/// can expose its own host without cloning controls or leaking RefCell guards.
pub trait ContainerContent {
    fn with_host(&mut self, visit: &mut dyn FnMut(&mut ContentHost));
    /// Read-only access to the current original host for pure queries (e.g. menu validation).
    fn with_host_ref(&self, _visit: &mut dyn FnMut(&ContentHost)) {}
    /// Pure three-state query for whether this container owns `command`.
    /// Default `Unsupported` allows enclosing scopes to answer.
    fn query_command(&self, _command: u64) -> crate::CommandStatus {
        crate::CommandStatus::Unsupported
    }
    /// Execute a declared command once after re-validation. Return `Ok(false)`
    /// if not handled/enabled; propagate real handler errors directly.
    fn execute_command(&mut self, _command: u64) -> Result<bool> {
        Ok(false)
    }
    /// Publish consumer-owned derived content immediately before normal layout.
    /// Input and native/AX queries do not call this hook. Do not render or advance
    /// another host here; the following render owns layout and painting.
    fn prepare_for_render(&mut self) {}
    /// Prepare renderer-owned resources before the original host lays out and
    /// paints. Do not change the current host, dispatch input or publish native
    /// state here. Ordinary local content needs no resource implementation.
    fn prepare_resources(&mut self, _context: &mut ContainerRenderContext<'_>) -> Result<()> {
        Ok(())
    }
    /// Complete GPU work using geometry recorded by the preceding host layout.
    /// Only resource state may change: do not mutate/re-layout the content tree
    /// or start another frame. The window submits the resulting scene afterward.
    fn finish_resources(&mut self, _context: &mut ContainerRenderContext<'_>) -> Result<()> {
        Ok(())
    }
    /// Optional consumer request into the existing headless navigation service.
    /// Called only while its input gate is open; publications must not push again.
    fn take_navigation_request(&mut self) -> Option<crate::navigation::Entry> {
        None
    }
    /// Start any lazy process backing owned by this container when first shown.
    fn start_process(&mut self, _wake: tekes_ui_platform_macos::WindowWake) -> Result<()> {
        Ok(())
    }
    /// Consume an explicitly activated request once, while ordinary window input
    /// is available. The current native appearance is supplied for new windows.
    fn take_window_open_request(
        &mut self,
        _theme: tekes_ui_tokens::Theme,
    ) -> Result<Option<crate::WindowOpenRequest>> {
        Ok(None)
    }
    /// Publish the container's current local toolbar items after `prepare_for_render`
    /// and before window toolbar synchronization. Return `None` (default) to retain
    /// static declarations registered on `LocalContainer`. Return `Some(items)` to
    /// dynamically update buttons and dropdown menus in place.
    fn toolbar_items(&mut self) -> Option<Vec<crate::LocalToolbarItem>> {
        None
    }
    /// Handle an activated button or dropdown menu selection from this container's
    /// toolbar. Return `Ok(true)` when handled directly; return `Ok(false)` (default)
    /// to delegate to `LocalContainer::on_toolbar_action` or `LocalContainer::on_command`.
    fn on_toolbar_action(&mut self, _action: &crate::LocalToolbarAction) -> Result<bool> {
        Ok(false)
    }
    /// Deliver an active navigation history activation (Restore/Push/Back/Forward).
    fn on_navigation_entry(&mut self, _activation: &crate::NavigationActivation) -> Result<()> {
        Ok(())
    }
    /// Observe scoped navigation recovery/confirmation transitions so products
    /// can gate target-dependent actions until history confirmation succeeds.
    fn on_navigation_status(&mut self, _status: &crate::navigation::NavigationStatus) {}
    /// Consume a request to open/focus a workspace panel or dynamically created container.
    fn take_container_open_request(&mut self) -> Option<crate::ContainerOpenRequest> {
        None
    }
    /// Bind or re-target this dynamically created container to a deduplication key.
    fn on_container_key(&mut self, _dedup_key: &str) {}
}
impl ContainerContent for ContentHost {
    fn with_host(&mut self, visit: &mut dyn FnMut(&mut ContentHost)) {
        visit(self);
    }
    fn with_host_ref(&self, visit: &mut dyn FnMut(&ContentHost)) {
        visit(self);
    }
}
type CommandHandler = Box<dyn FnMut(&mut ContentHost, u64) -> Result<()>>;
type CommandQueryHandler = Box<dyn Fn(&ContentHost, u64) -> crate::CommandStatus>;
type ToolbarActionHandler =
    Box<dyn FnMut(&mut ContentHost, crate::LocalToolbarAction) -> Result<()>>;
type ToolbarProvider = Box<dyn FnMut(&mut ContentHost) -> Vec<crate::LocalToolbarItem>>;
type ExternalHandler = Box<dyn FnMut(&mut ContentHost, Vec<crate::ExternalInput>) -> bool>;
struct ExternalTarget {
    editor: ComponentId,
    handler: ExternalHandler,
}
type ActionHandler = Box<dyn FnMut(&mut ContentHost, Vec<ContentActionRecord>)>;
pub struct LocalContainer {
    id: String,
    source: Box<dyn ContainerContent>,
    active: bool,
    action: Option<ActionHandler>,
    external: Option<ExternalTarget>,
    drop_target: Option<ComponentId>,
    command: Option<CommandHandler>,
    command_query: Option<CommandQueryHandler>,
    command_exec: Option<CommandHandler>,
    pub(crate) document_commands: Vec<u64>,
    toolbar_action: Option<ToolbarActionHandler>,
    toolbar_provider: Option<ToolbarProvider>,
    pub(crate) toolbar: Vec<tekes_ui_app_protocol::ToolbarItem>,
    pub(crate) toolbar_items: Vec<crate::LocalToolbarItem>,
    pub(crate) frame: Rect,
    last_text_key: Option<(u32, u32)>,
    pub(crate) header_id: Option<ComponentId>,
    pub(crate) header_regions: Vec<Rect>,
    pub(crate) header_frames: Option<[Rect; 2]>,
    pub(crate) inherited_surface: Option<&'static str>,
    pub(crate) options: Box<ContainerOptions>,
}
impl std::fmt::Debug for LocalContainer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalContainer")
            .field("id", &self.id)
            .field("active", &self.active)
            .field("toolbar", &self.toolbar)
            .field("toolbar_items", &self.toolbar_items)
            .field("frame", &self.frame)
            .field("options", &self.options)
            .finish_non_exhaustive()
    }
}
impl LocalContainer {
    pub fn new(id: impl Into<String>, content: Content) -> Result<Self> {
        let mut host =
            ContentHost::new(content).map_err(|e| anyhow::anyhow!("Container: {e:?}"))?;
        host.set_action_events(true);
        Ok(Self::from_source(id, host))
    }
    pub fn from_source(id: impl Into<String>, source: impl ContainerContent + 'static) -> Self {
        Self {
            id: id.into(),
            source: Box::new(source),
            active: true,
            action: None,
            external: None,
            drop_target: None,
            command: None,
            command_query: None,
            command_exec: None,
            document_commands: Vec::new(),
            toolbar_action: None,
            toolbar_provider: None,
            toolbar: vec![],
            toolbar_items: vec![],
            frame: Rect::default(),
            last_text_key: None,
            header_id: None,
            header_regions: Vec::new(),
            header_frames: None,
            inherited_surface: None,
            options: Box::default(),
        }
    }
    pub fn options(mut self, options: ContainerOptions) -> Self {
        *self.options = options;
        self
    }
    pub(crate) fn set_inherited_surface(&mut self, surface: &'static str) {
        self.inherited_surface = Some(surface);
    }
    /// Allow a [`crate::WindowHeaderContent`] in the original local tree to
    /// use the free title band when this is the visible presentation focus.
    /// Only interactive descendants claim pointer events above the body.
    pub fn window_header(mut self, wrapper: ComponentId) -> Self {
        self.header_id = Some(wrapper);
        self
    }
    pub(crate) fn header_trailing_padding(&mut self) -> f32 {
        let mut padding = 0.;
        if let Some(id) = self.header_id {
            self.source.with_host(&mut |host| {
                if let Some(header) = host
                    .get(id)
                    .and_then(|n| n.component::<crate::WindowHeaderContent>())
                {
                    padding = header.trailing_padding();
                }
            });
        }
        padding
    }
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.options.title = Some(title.into());
        self
    }
    pub fn toolbar_host(mut self, host: ContainerToolbarHost) -> Self {
        self.options.toolbar_host = host;
        self
    }
    pub fn switcher_icon(mut self, icon: impl Into<String>) -> Self {
        self.options.switcher_icon = Some(icon.into());
        self
    }
    pub fn presentation(mut self, mode: ContainerPresentation) -> Self {
        self.options.list_height = match mode {
            ContainerPresentation::Tab => None,
            ContainerPresentation::List { height } => Some(height),
        };
        self
    }
    /// Compatibility shorthand for selecting List mode with this height.
    pub fn list_height(mut self, height: f32) -> Self {
        self.options.list_height = Some(height);
        self
    }
    /// Register this local editor as the window's Cmd+F search destination.
    /// The ID belongs to this ContentHost; unavailable targets never fall back
    /// to another editor. A window permits one explicit search entry.
    pub fn search_entry(mut self, id: tekes_ui_controls::composition::ComponentId) -> Self {
        self.options.search_entry = Some(id);
        self
    }
    /// Override the window's default outer content padding for this container.
    pub fn content_padding(mut self, padding: f32) -> Self {
        self.options.content_padding = Some(padding);
        self
    }
    /// Route this explicitly declared toolbar command through the window's
    /// current focus/ordinary-Others exchange instead of business dispatch.
    pub fn focus_switch(mut self, command: u64) -> Self {
        self.options.focus_switch_command = Some(command);
        self
    }
    pub fn secondary_commands(mut self, commands: Vec<u64>) -> Self {
        self.options.secondary_commands = commands;
        self
    }
    pub fn retain_button(mut self, command: u64, target: impl Into<String>) -> Self {
        self.options.retained_buttons.push(RetainedButton {
            command,
            target: target.into(),
        });
        self
    }
    pub fn id(&self) -> &str {
        &self.id
    }
    /// Receive native files and images without replacing the editor selection.
    /// Only the focused editor admits paste. Return true to accept a delivered batch.
    pub fn on_external_input(
        mut self,
        target: ComponentId,
        handler: impl FnMut(&mut ContentHost, Vec<crate::ExternalInput>) -> bool + 'static,
    ) -> Self {
        self.external = Some(ExternalTarget {
            editor: target,
            handler: Box::new(handler),
        });
        self
    }

    /// Extend the drop hit region to the visible bounds of an enclosing component.
    /// Without this option only the registered editor accepts drops.
    pub fn external_drop_target(mut self, target: ComponentId) -> Self {
        self.drop_target = Some(target);
        self
    }

    pub(crate) fn accepts_external_input(&self) -> bool {
        self.external.is_some()
    }

    pub(crate) fn external_input(
        &mut self,
        position: Option<tekes_ui_scene::Point>,
        mut items: Vec<crate::ExternalInput>,
    ) -> bool {
        let Some(target) = &mut self.external else {
            return false;
        };
        let mut accepted = false;
        self.source.with_host(&mut |host| {
            host.set_window_active(self.active);
            let Some(editor) = host.text_surface(target.editor) else {
                return;
            };
            if editor.input().is_disabled()
                || editor.input().is_read_only()
                || editor.marked().is_some()
            {
                return;
            }
            if let Some(point) = position {
                if !host
                    .get(self.drop_target.unwrap_or(target.editor))
                    .and_then(|node| node.visible())
                    .is_some_and(|frame| frame.contains(point))
                {
                    return;
                }
            } else if !host.is_window_active()
                || host.focused() != Some(target.editor)
                || editor.visible_frame().is_none()
                || (!items.is_empty() && host.claim_clipboard_input().is_none())
            {
                return;
            }
            accepted = items.is_empty() || (target.handler)(host, std::mem::take(&mut items));
        });
        accepted
    }

    pub fn on_action(
        mut self,
        handler: impl FnMut(&mut ContentHost, Vec<ContentActionRecord>) + 'static,
    ) -> Self {
        self.action = Some(Box::new(handler));
        self
    }
    /// Declare shared toolbar actions; merged into `toolbar_items` if rich items were already set.
    pub fn toolbar(mut self, items: Vec<tekes_ui_app_protocol::ToolbarItem>) -> Self {
        if !self.toolbar_items.is_empty() {
            self.toolbar_items
                .extend(items.into_iter().map(crate::LocalToolbarItem::from));
            self.toolbar = crate::local_toolbar::collect_protocol_buttons(&self.toolbar_items);
        } else {
            self.toolbar = items;
        }
        self
    }
    /// Declare rich local toolbar buttons, dropdown menus, and capsule groups;
    /// preserves any prior `.toolbar(...)` items as button entries.
    pub fn toolbar_items(mut self, items: Vec<crate::LocalToolbarItem>) -> Self {
        if self.toolbar_items.is_empty() && !self.toolbar.is_empty() {
            let mut merged: Vec<crate::LocalToolbarItem> = self
                .toolbar
                .drain(..)
                .map(crate::LocalToolbarItem::from)
                .collect();
            merged.extend(items);
            self.toolbar_items = merged;
        } else {
            self.toolbar_items = items;
        }
        self.toolbar = crate::local_toolbar::collect_protocol_buttons(&self.toolbar_items);
        self
    }
    /// Provide dynamic toolbar items evaluated on each toolbar synchronization pass.
    pub fn dynamic_toolbar(
        mut self,
        provider: impl FnMut(&mut ContentHost) -> Vec<crate::LocalToolbarItem> + 'static,
    ) -> Self {
        self.toolbar_provider = Some(Box::new(provider));
        self
    }
    pub fn on_command(
        mut self,
        handler: impl FnMut(&mut ContentHost, u64) -> Result<()> + 'static,
    ) -> Self {
        self.command = Some(Box::new(handler));
        self
    }
    /// Explicitly register a pure three-state command responder for this container.
    /// Legacy `on_command` handlers are never inferred as capable for `Save` or `Close`.
    pub fn command_responder(
        mut self,
        query: impl Fn(&ContentHost, u64) -> crate::CommandStatus + 'static,
        execute: impl FnMut(&mut ContentHost, u64) -> Result<()> + 'static,
    ) -> Self {
        self.command_query = Some(Box::new(query));
        self.command_exec = Some(Box::new(execute));
        self
    }
    /// Explicitly opt this container into window-level active-document delegation
    /// for the listed commands (e.g. `SAVE_DOCUMENT_COMMAND`), regardless of container ID.
    pub fn document_commands(mut self, commands: impl IntoIterator<Item = u64>) -> Self {
        self.document_commands = commands.into_iter().collect();
        self
    }
    pub fn with_host_ref(&self, visit: &mut dyn FnMut(&ContentHost)) {
        self.source.with_host_ref(visit);
    }
    pub(crate) fn query_command(&self, command: u64) -> crate::CommandStatus {
        if let Some(query) = self.command_query.as_ref() {
            let mut status = crate::CommandStatus::Unsupported;
            let mut visited = false;
            self.source.with_host_ref(&mut |host| {
                visited = true;
                status = query(host, command);
            });
            if visited && !status.is_unsupported() {
                return status;
            }
        }
        self.source.query_command(command)
    }
    pub(crate) fn execute_declared_command(&mut self, command: u64) -> Result<bool> {
        if let Some(query) = self.command_query.as_ref() {
            let mut status = crate::CommandStatus::Unsupported;
            let mut visited = false;
            self.source.with_host_ref(&mut |host| {
                visited = true;
                status = query(host, command);
            });
            if visited && !status.is_unsupported() {
                if !status.is_enabled() {
                    return Ok(false);
                }
                let Some(exec) = self.command_exec.as_mut() else {
                    return Ok(false);
                };
                let mut result = Ok(());
                self.source.with_host(&mut |host| {
                    host.set_window_active(self.active);
                    result = exec(host, command);
                });
                return result.map(|()| true);
            }
        }
        self.source.execute_command(command)
    }
    /// Handle activated buttons and menu selections delivered from this container's toolbar.
    pub fn on_toolbar_action(
        mut self,
        handler: impl FnMut(&mut ContentHost, crate::LocalToolbarAction) -> Result<()> + 'static,
    ) -> Self {
        self.toolbar_action = Some(Box::new(handler));
        self
    }
    pub(crate) fn poll_toolbar_items(&mut self) -> Option<Vec<crate::LocalToolbarItem>> {
        if let Some(items) = self.source.toolbar_items() {
            return Some(items);
        }
        let provider = self.toolbar_provider.as_mut()?;
        let mut items = Vec::new();
        self.source.with_host(&mut |host| {
            host.set_window_active(self.active);
            items = provider(host);
        });
        Some(items)
    }
    pub(crate) fn toolbar_action(&mut self, action: crate::LocalToolbarAction) -> Result<()> {
        if self.source.on_toolbar_action(&action)? {
            return Ok(());
        }
        if let Some(callback) = self.toolbar_action.as_mut() {
            let mut result = Ok(());
            let mut pending = Some(action);
            self.source.with_host(&mut |host| {
                host.set_window_active(self.active);
                result = callback(host, pending.take().expect("toolbar action called once"));
            });
            return result;
        }
        if action.menu_selection().is_none() && self.command.is_some() {
            return self.command(action.id);
        }
        Err(anyhow::anyhow!(
            "column {} has no toolbar action binding",
            self.id
        ))
    }
    pub(crate) fn take_navigation_request(&mut self) -> Option<crate::navigation::Entry> {
        self.source.take_navigation_request()
    }
    pub(crate) fn on_navigation_entry(
        &mut self,
        activation: &crate::NavigationActivation,
    ) -> Result<()> {
        self.source.on_navigation_entry(activation)
    }
    pub(crate) fn on_navigation_status(&mut self, status: &crate::navigation::NavigationStatus) {
        self.source.on_navigation_status(status);
    }
    pub(crate) fn take_container_open_request(&mut self) -> Option<crate::ContainerOpenRequest> {
        self.source.take_container_open_request()
    }
    pub(crate) fn on_container_key(&mut self, dedup_key: &str) {
        self.source.on_container_key(dedup_key);
    }
    pub(crate) fn take_window_open_request(
        &mut self,
        theme: tekes_ui_tokens::Theme,
    ) -> Result<Option<crate::WindowOpenRequest>> {
        if self.active {
            self.source.take_window_open_request(theme)
        } else {
            Ok(None)
        }
    }
    pub fn has_command(&self) -> bool {
        self.command.is_some()
    }
    pub(crate) fn command(&mut self, id: u64) -> Result<()> {
        let callback = self
            .command
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("column {} has no command binding", self.id))?;
        let mut result = Ok(());
        self.source.with_host(&mut |h| {
            h.set_window_active(self.active);
            result = callback(h, id);
        });
        result
    }
    pub(crate) fn dispatch_actions(&mut self) {
        let callback = &mut self.action;
        if let Some(callback) = callback {
            self.source.with_host(&mut |h| {
                h.set_window_active(self.active);
                let records = h.drain_action_records();
                callback(h, records);
            });
        }
    }
    pub(crate) fn cancel(&mut self) {
        self.source.with_host(&mut |h| {
            h.set_window_active(self.active);
            h.cancel();
            h.focus(None, false);
        });
    }
    pub fn with_host(&mut self, visit: &mut dyn FnMut(&mut ContentHost)) {
        self.source.with_host(&mut |host| {
            host.set_window_active(self.active);
            visit(host);
        });
    }
    /// Effective availability: a hidden container is inactive even in a key
    /// window. Project this onto every borrowed host, including newly selected
    /// cached hosts whose own initial activity was true.
    pub(crate) fn set_active(&mut self, active: bool) {
        if self.active != active {
            self.active = active;
            self.with_host(&mut |_| {});
        }
    }
    pub(crate) fn start_process(
        &mut self,
        wake: tekes_ui_platform_macos::WindowWake,
    ) -> Result<()> {
        self.source.start_process(wake)
    }
    pub(crate) fn prepare_render(&mut self) {
        self.source.prepare_for_render();
        // Derived publication may select a different retained host. Its resource
        // owner must observe inactivity before either GPU preparation stage.
        self.with_host(&mut |_| {});
    }
    pub(crate) fn prepare_resources(
        &mut self,
        context: &mut ContainerRenderContext<'_>,
    ) -> Result<()> {
        self.source.prepare_resources(context)
    }
    pub(crate) fn finish_resources(
        &mut self,
        context: &mut ContainerRenderContext<'_>,
    ) -> Result<()> {
        self.source.finish_resources(context)
    }
    /// Publish derived content, then lay out and paint the original host once.
    /// Callers supply their existing text backend and normal frame allocation.
    #[cfg(test)]
    pub(crate) fn render(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        palette: Palette,
    ) -> Result<()> {
        self.prepare_render();
        self.render_prepared(scene, text, frame, clip, palette)
    }
    pub(crate) fn render_prepared(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        palette: Palette,
    ) -> Result<()> {
        let same_frame = self.frame == frame;
        if !same_frame {
            self.source.with_host(&mut |h| {
                h.set_window_active(self.active);
                h.cancel_pointer_capture();
            });
        }
        self.frame = frame;
        let text_key = (
            text.resolved_font_size(tekes_ui_tokens::proposal::TextRole::UiBody)
                .to_bits(),
            text.backing_scale().to_bits(),
        );
        let mut result = Ok(());
        self.source.with_host(&mut |h| {
            h.set_window_active(self.active);
            h.set_help_overlay_deferred(true);
            if let Some(surface) = self.inherited_surface {
                let _ = h.set_inherited_surface(surface);
            }
            if let Some(id) = self.header_id {
                let Some(wrapper) = h
                    .get(id)
                    .and_then(|node| node.component::<crate::WindowHeaderContent>())
                else {
                    result = Err(anyhow::anyhow!("Missing WindowHeaderContent at {id:?}"));
                    return;
                };
                // Edge actions can move without changing the root frame. Only
                // invalidate the layout lease when the child allocation changes.
                if wrapper.frames != self.header_frames {
                    h.get_mut(id)
                        .unwrap()
                        .component_mut::<crate::WindowHeaderContent>()
                        .unwrap()
                        .frames = self.header_frames;
                }
            }
            if same_frame
                && self.last_text_key == Some(text_key)
                && h.can_repaint_current()
                && h.last_layout_allocation() == Some((frame, clip))
                && h.repaint_current(scene, text, frame, clip, palette).is_ok()
            {
                return;
            }
            result = h
                .render(scene, text, frame, clip, palette)
                .map_err(|e| anyhow::anyhow!("Container render: {e:?}"));
            if result.is_ok() {
                self.last_text_key = Some(text_key);
                self.header_regions.clear();
                if let Some([header, _]) = self.header_frames {
                    self.header_regions.extend(
                        h.pointer_regions()
                            .into_iter()
                            .filter_map(|region| region.intersection(&header)),
                    );
                }
            } else {
                self.last_text_key = None;
            }
        });
        result
    }
    pub(crate) fn paint_help_overlay(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        viewport: Rect,
        palette: Palette,
    ) {
        self.source.with_host(&mut |h| {
            h.paint_help_overlay(scene, text, viewport, palette);
        });
    }
    pub(crate) fn window_event(
        &mut self,
        event: &tekes_ui_platform_macos::Event,
        clipboard: &dyn tekes_ui_module_runtime::ContentClipboard,
        text: &mut dyn ButtonTextRenderer,
    ) -> Result<bool> {
        let mut result = Ok(false);
        let callback = &mut self.action;
        self.source.with_host(&mut |host| {
            host.set_window_active(self.active);
            let event_result = tekes_ui_module_runtime::dispatch_content_window_event_with_text(
                host, event, clipboard, text,
            );
            if let Some(callback) = callback {
                let records = host.drain_action_records();
                callback(host, records);
                let _ = host.with_text_input(text, |_| {});
            }
            result = event_result
                .map(|response| match event {
                    tekes_ui_platform_macos::Event::Scroll(_) => {
                        response.is_some() || host.has_visual_changes()
                    }
                    tekes_ui_platform_macos::Event::TextKey(_) => {
                        response.is_some_and(|r| r.changed || r.activated)
                            || host.has_visual_changes()
                    }
                    _ => {
                        response.is_some_and(|r| r.consumed || r.changed)
                            || host.has_visual_changes()
                    }
                })
                .map_err(|e| anyhow::anyhow!("Container input: {e:?}"));
        });
        result
    }
    pub(crate) fn event(
        &mut self,
        event: &ContentEvent,
        text: &mut dyn ButtonTextRenderer,
    ) -> Result<()> {
        self.event_with_response(event, text).map(|_| ())
    }
    pub(crate) fn event_with_response(
        &mut self,
        event: &ContentEvent,
        text: &mut dyn ButtonTextRenderer,
    ) -> Result<ContentResponse> {
        let mut result = Ok(ContentResponse::default());
        let callback = &mut self.action;
        self.source.with_host(&mut |h| {
            h.set_window_active(self.active);
            result = h
                .event_with_text(event, text)
                .map_err(|e| anyhow::anyhow!("Container input: {e:?}"));
            if let Some(callback) = callback {
                let records = h.drain_action_records();
                callback(h, records);
                let _ = h.with_text_input(text, |_| {});
            }
        });
        result
    }
    pub(crate) fn hover_event_needs_redraw(
        &mut self,
        event: &ContentEvent,
        text: &mut dyn ButtonTextRenderer,
    ) -> Result<bool> {
        let mut needs_redraw = false;
        let mut result = Ok(());
        let callback = &mut self.action;
        self.source.with_host(&mut |h| {
            h.set_window_active(self.active);
            let event_result = h.event_with_text(event, text);
            if let Some(callback) = callback {
                let records = h.drain_action_records();
                if !records.is_empty() {
                    callback(h, records);
                    let _ = h.with_text_input(text, |_| {});
                }
            }
            match event_result {
                Ok(response) => {
                    needs_redraw = response.changed || h.has_visual_changes();
                }
                Err(e) => {
                    result = Err(anyhow::anyhow!("Container input: {e:?}"));
                }
            }
        });
        result.map(|()| needs_redraw)
    }
    /// Verify and dispatch against one borrowed original Host. A dynamic source
    /// may choose a different cached Host on its next visit.
    pub(crate) fn captured_pointer_event(
        &mut self,
        pointer: PointerEvent,
        text: &mut dyn ButtonTextRenderer,
    ) -> Result<Option<ContentResponse>> {
        let mut result = Ok(None);
        let callback = &mut self.action;
        self.source.with_host(&mut |host| {
            host.set_window_active(self.active);
            if host.pointer_capture_button() != pointer.button {
                return;
            }
            result = host
                .event_with_text(&ContentEvent::Pointer(pointer), text)
                .map(Some)
                .map_err(|e| anyhow::anyhow!("Container input: {e:?}"));
            if let Some(callback) = callback {
                let records = host.drain_action_records();
                callback(host, records);
            }
        });
        result
    }
}
/// Where one container's business toolbar is presented. Window is the default;
/// applications relying on an internal bar explicitly choose Container.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ContainerToolbarHost {
    #[default]
    Window,
    Container {
        position: ContainerToolbarPosition,
    },
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ContainerToolbarPosition {
    #[default]
    Top,
    Bottom,
    Leading,
    Trailing,
}
/// One Others presentation per container, independent of toolbar mounting.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ContainerPresentation {
    #[default]
    Tab,
    List {
        height: f32,
    },
}
/// Presentation metadata belongs to the container, independently of its backing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ContainerOptions {
    /// Optional local ContentHost editor for the window's Find shortcut.
    /// Process containers cannot declare a local component identity.
    pub search_entry: Option<tekes_ui_controls::composition::ComponentId>,
    pub title: Option<String>,
    /// Canonical icon for this single-instance destination.
    pub switcher_icon: Option<String>,
    pub toolbar_host: ContainerToolbarHost,
    pub focus_switch_command: Option<u64>,
    /// Existing toolbar commands presented only in this owner's More menu.
    pub secondary_commands: Vec<u64>,
    /// Opt in to List with this content allocation (including its Toolbar).
    /// Canonical mode storage: None is Tab; Some(height) is List only.
    pub list_height: Option<f32>,
    /// None retains the existing default; zero lets local Content own padding.
    pub content_padding: Option<f32>,
    /// Explicit destinations; there is no automatic first-visible fallback.
    pub retained_buttons: Vec<RetainedButton>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetainedButton {
    pub command: u64,
    pub target: String,
}
#[derive(Clone, Debug)]
pub(crate) enum ProcessBacking {
    V1(crate::ModuleDefinition),
    V2 {
        definition: crate::ComponentDefinition,
        component_options: Option<crate::ProcessComponentOptions>,
    },
}
/// The factory remains compiled into the consumer; no runtime module discovery.
#[derive(Debug)]
pub struct ProcessContainer {
    pub(crate) backing: ProcessBacking,
    pub(crate) instance_id: String,
    pub(crate) options: ContainerOptions,
}
impl ProcessContainer {
    /// Stable container identity; the compiled worker factory remains unchanged.
    pub fn instance_id(mut self, id: impl Into<String>) -> Self {
        self.instance_id = id.into();
        self
    }
    pub fn new(definition: crate::ModuleDefinition) -> Self {
        Self {
            instance_id: definition.id.into(),
            backing: ProcessBacking::V1(definition),
            options: ContainerOptions::default(),
        }
    }
    /// Converge a V2 `ProcessComponent` container (`tekes_ui_module_runtime::ProcessContainer`)
    /// into AppWindow assembly alongside existing V1 `ModuleDefinition` containers.
    pub fn from_component(definition: crate::ComponentDefinition) -> Self {
        Self {
            instance_id: definition.id.into(),
            backing: ProcessBacking::V2 {
                definition,
                component_options: None,
            },
            options: ContainerOptions::default(),
        }
    }
    /// Supply explicit `ProcessComponentOptions` when backed by a V2 `ComponentDefinition`.
    pub fn component_options(mut self, options: crate::ProcessComponentOptions) -> Self {
        if let ProcessBacking::V2 {
            component_options, ..
        } = &mut self.backing
        {
            *component_options = Some(options);
        }
        self
    }
    pub fn options(mut self, options: ContainerOptions) -> Self {
        self.options = options;
        self
    }
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.options.title = Some(title.into());
        self
    }
    pub fn toolbar_host(mut self, host: ContainerToolbarHost) -> Self {
        self.options.toolbar_host = host;
        self
    }
    pub fn switcher_icon(mut self, icon: impl Into<String>) -> Self {
        self.options.switcher_icon = Some(icon.into());
        self
    }
    pub fn presentation(mut self, mode: ContainerPresentation) -> Self {
        self.options.list_height = match mode {
            ContainerPresentation::Tab => None,
            ContainerPresentation::List { height } => Some(height),
        };
        self
    }
    /// Compatibility shorthand for selecting List mode with this height.
    pub fn list_height(mut self, height: f32) -> Self {
        self.options.list_height = Some(height);
        self
    }
    /// Route this explicitly declared toolbar command through the window's
    /// current focus/ordinary-Others exchange instead of business dispatch.
    pub fn focus_switch(mut self, command: u64) -> Self {
        self.options.focus_switch_command = Some(command);
        self
    }
    pub fn secondary_commands(mut self, commands: Vec<u64>) -> Self {
        self.options.secondary_commands = commands;
        self
    }
    pub fn retain_button(mut self, command: u64, target: impl Into<String>) -> Self {
        self.options.retained_buttons.push(RetainedButton {
            command,
            target: target.into(),
        });
        self
    }
}

struct PendingV2Mount {
    module_id: String,
    instance: u64,
    window_id: u64,
    custom_options: Option<crate::ProcessComponentOptions>,
}

/// Adapts V2 `tekes_ui_module_runtime::ProcessContainer` onto `LocalContainer`'s
/// `ContainerContent` lifecycle so V2 remote components render, resize, handle
/// input, and reap uniformly inside `AppWindow`.
pub(crate) struct V2ProcessContainerContent {
    host: ContentHost,
    pending: Option<PendingV2Mount>,
    mounted: bool,
    last_active: bool,
    last_scale: Option<f32>,
}

impl V2ProcessContainerContent {
    pub(crate) fn new(
        module_id: &str,
        instance: u64,
        window_id: u64,
        custom_options: Option<crate::ProcessComponentOptions>,
    ) -> Self {
        // Defer spawning the OS worker until `Panel::start` runs on visibility.
        let placeholder = Content::new(ComponentId(1), StackContent::vertical(0., Vec::new()));
        let mut host = ContentHost::new(placeholder).expect("V2 placeholder host");
        host.set_action_events(true);
        Self {
            host,
            pending: Some(PendingV2Mount {
                module_id: module_id.to_owned(),
                instance,
                window_id,
                custom_options,
            }),
            mounted: false,
            last_active: true,
            last_scale: None,
        }
    }
}

impl Drop for V2ProcessContainerContent {
    fn drop(&mut self) {
        if self.mounted
            && let Some(container) = self
                .host
                .get_mut(ComponentId(1))
                .and_then(|node| node.component_mut::<tekes_ui_module_runtime::ProcessContainer>())
        {
            Component::lifecycle(container, Lifecycle::Unmounted);
        }
    }
}

impl ContainerContent for V2ProcessContainerContent {
    fn with_host(&mut self, visit: &mut dyn FnMut(&mut ContentHost)) {
        visit(&mut self.host);
    }

    fn with_host_ref(&self, visit: &mut dyn FnMut(&ContentHost)) {
        visit(&self.host);
    }

    fn prepare_for_render(&mut self) {
        if !self.mounted {
            return;
        }
        let active = self.host.is_window_active();
        if self.last_active != active
            && let Some(container) = self
                .host
                .get_mut(ComponentId(1))
                .and_then(|node| node.component_mut::<tekes_ui_module_runtime::ProcessContainer>())
        {
            self.last_active = active;
            container.set_window_active(active);
        }
    }

    fn prepare_resources(&mut self, context: &mut ContainerRenderContext<'_>) -> Result<()> {
        if !self.mounted {
            return Ok(());
        }
        let scale = context.scale.clamp(0.5, 4.);
        let active = self.host.is_window_active();
        if let Some(container) = self
            .host
            .get_mut(ComponentId(1))
            .and_then(|node| node.component_mut::<tekes_ui_module_runtime::ProcessContainer>())
        {
            if self.last_active != active {
                self.last_active = active;
                container.set_window_active(active);
            }
            if self.last_scale != Some(scale) {
                self.last_scale = Some(scale);
                container.set_scale(scale)?;
            }
            container.prepare(context.renderer)?;
        }
        Ok(())
    }

    fn start_process(&mut self, wake: tekes_ui_platform_macos::WindowWake) -> Result<()> {
        let Some(pending) = self.pending.take() else {
            return Ok(());
        };
        let active = self.host.is_window_active();
        let mut options = pending.custom_options.unwrap_or_else(|| {
            crate::ProcessComponentOptions::new(pending.module_id, pending.instance.max(1))
        });
        options.required.services = true;
        options.required.toolbar = true;
        options.required.view = true;
        if options.view.is_none() {
            options = options.with_view(
                pending.window_id.max(1),
                pending.instance.max(1),
                tekes_ui_module_runtime::component::ViewCapabilities::default(),
            );
        }
        let container = tekes_ui_module_runtime::ProcessContainer::new_view(options, move || {
            wake.wake();
        })?;
        let mut host = ContentHost::new(Content::new(ComponentId(1), container))
            .map_err(|e| anyhow::anyhow!("V2 ProcessContainer mount: {e:?}"))?;
        host.set_action_events(true);
        host.set_window_active(active);
        self.host = host;
        self.mounted = true;
        self.last_active = active;
        Ok(())
    }
}
/// A stable window container backed by local Content or a fixed process factory.
#[derive(Debug)]
pub enum Container {
    Local(LocalContainer),
    Process(ProcessContainer),
}
impl Container {
    pub fn id(&self) -> &str {
        match self {
            Self::Local(c) => c.id(),
            Self::Process(p) => &p.instance_id,
        }
    }
    pub fn container_options(&self) -> &ContainerOptions {
        match self {
            Self::Local(c) => &c.options,
            Self::Process(p) => &p.options,
        }
    }
}
impl From<LocalContainer> for Container {
    fn from(value: LocalContainer) -> Self {
        Self::Local(value)
    }
}
impl From<ProcessContainer> for Container {
    fn from(value: ProcessContainer) -> Self {
        Self::Process(value)
    }
}
/// Legacy horizontal assembly descriptor. Converts into the same runtime;
/// new applications use Container and AppWindow::from_containers.
#[derive(Debug)]
pub enum Column {
    Container(LocalContainer),
    ProcessContainer(ProcessContainer),
}
impl Column {
    pub fn id(&self) -> &str {
        match self {
            Self::Container(c) => c.id(),
            Self::ProcessContainer(p) => &p.instance_id,
        }
    }
    pub fn options(&self) -> &ContainerOptions {
        match self {
            Self::Container(c) => &c.options,
            Self::ProcessContainer(p) => &p.options,
        }
    }
}
impl From<LocalContainer> for Column {
    fn from(value: LocalContainer) -> Self {
        Self::Container(value)
    }
}
impl From<ProcessContainer> for Column {
    fn from(value: ProcessContainer) -> Self {
        Self::ProcessContainer(value)
    }
}
impl From<Container> for Column {
    fn from(value: Container) -> Self {
        match value {
            Container::Local(c) => Self::Container(c),
            Container::Process(p) => Self::ProcessContainer(p),
        }
    }
}
impl From<Column> for Container {
    fn from(value: Column) -> Self {
        match value {
            Column::Container(c) => Self::Local(c),
            Column::ProcessContainer(p) => Self::Process(p),
        }
    }
}
pub(crate) fn validate_extension_icons(icons: &[tekes_ui_icons::Glyph]) -> Result<()> {
    use anyhow::Context as _;
    let mut seen = std::collections::HashSet::with_capacity(icons.len());
    let options = resvg::usvg::Options {
        image_href_resolver: resvg::usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..resvg::usvg::Options::default()
    };
    for icon in icons {
        anyhow::ensure!(
            !icon.name.is_empty() && icon.name.trim() == icon.name,
            "invalid extension icon name: {}",
            icon.name
        );
        anyhow::ensure!(
            seen.insert(icon.name),
            "duplicate extension icon: {}",
            icon.name
        );
        resvg::usvg::Tree::from_str(icon.svg, &options)
            .with_context(|| format!("invalid extension icon SVG for {}", icon.name))?;
    }
    Ok(())
}
pub(crate) fn validate_without_icons(columns: &[Column]) -> Result<()> {
    validate_with_icons_opt(columns, None)
}
pub(crate) fn validate_with_icons(
    columns: &[Column],
    extension_icons: &[tekes_ui_icons::Glyph],
) -> Result<()> {
    validate_with_icons_opt(columns, Some(extension_icons))
}
fn validate_with_icons_opt(
    columns: &[Column],
    extension_icons: Option<&[tekes_ui_icons::Glyph]>,
) -> Result<()> {
    anyhow::ensure!(
        (1..=3).contains(&columns.len()),
        "legacy horizontal AppWindow requires one to three columns"
    );
    for column in columns {
        match column {
            Column::Container(local) => {
                crate::local_toolbar::validate_unique_ids(&local.id, &local.toolbar_items)?;
            }
            Column::ProcessContainer(process) => {
                anyhow::ensure!(
                    process.options.search_entry.is_none(),
                    "search entry requires local ContentHost"
                );
            }
        }
    }
    validate_ids_with_icons_opt(
        columns.iter().map(|c| (c.id(), c.options())),
        extension_icons,
    )
}
#[cfg(test)]
pub(crate) fn validate_containers(containers: &[Container]) -> Result<()> {
    validate_containers_with_icons(containers, &[])
}
pub(crate) fn validate_containers_without_icons(containers: &[Container]) -> Result<()> {
    validate_containers_with_icons_opt(containers, None)
}
pub(crate) fn validate_containers_with_icons(
    containers: &[Container],
    extension_icons: &[tekes_ui_icons::Glyph],
) -> Result<()> {
    validate_containers_with_icons_opt(containers, Some(extension_icons))
}
fn validate_containers_with_icons_opt(
    containers: &[Container],
    extension_icons: Option<&[tekes_ui_icons::Glyph]>,
) -> Result<()> {
    for container in containers {
        match container {
            Container::Local(local) => {
                crate::local_toolbar::validate_unique_ids(&local.id, &local.toolbar_items)?;
            }
            Container::Process(process) => {
                anyhow::ensure!(
                    process.options.search_entry.is_none(),
                    "search entry requires local ContentHost"
                );
            }
        }
    }
    validate_ids_with_icons_opt(
        containers.iter().map(|c| (c.id(), c.container_options())),
        extension_icons,
    )
}
pub(crate) fn validate_ids_with_icons<'a>(
    containers: impl IntoIterator<Item = (&'a str, &'a ContainerOptions)>,
    extension_icons: &[tekes_ui_icons::Glyph],
) -> Result<()> {
    validate_ids_with_icons_opt(containers, Some(extension_icons))
}
fn validate_ids_with_icons_opt<'a>(
    containers: impl IntoIterator<Item = (&'a str, &'a ContainerOptions)>,
    extension_icons: Option<&[tekes_ui_icons::Glyph]>,
) -> Result<()> {
    let mut ids = std::collections::HashSet::new();
    let mut destinations = Vec::new();
    let mut search_declared = false;
    for (id, options) in containers {
        anyhow::ensure!(
            !id.is_empty()
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)),
            "invalid container ID"
        );
        anyhow::ensure!(ids.insert(id), "duplicate container ID: {id}");
        if options.search_entry.is_some() {
            anyhow::ensure!(!search_declared, "AppWindow permits one search entry");
            search_declared = true;
        }
        anyhow::ensure!(
            options.list_height.is_none_or(|h| h.is_finite() && h > 0.),
            "invalid List height for {id}"
        );
        anyhow::ensure!(
            options
                .content_padding
                .is_none_or(|p| p.is_finite() && p >= 0.),
            "invalid content padding for {id}"
        );
        if let Some(extension_icons) = extension_icons {
            anyhow::ensure!(
                options.switcher_icon.as_deref().is_none_or(|icon| {
                    tekes_ui_icons::Glyph::resolve_with_extensions(icon, extension_icons).is_some()
                }),
                "unknown switcher icon for {id}"
            );
        }
        let mut secondary = std::collections::HashSet::new();
        for command in &options.secondary_commands {
            anyhow::ensure!(
                secondary.insert(command),
                "duplicate secondary command {command} for {id}"
            );
        }
        let mut commands = std::collections::HashSet::new();
        for button in &options.retained_buttons {
            anyhow::ensure!(
                commands.insert(button.command),
                "duplicate retained command {} for {id}",
                button.command
            );
            destinations.push(button.target.as_str());
        }
    }
    anyhow::ensure!(!ids.is_empty(), "AppWindow requires at least one container");
    for target in destinations {
        anyhow::ensure!(
            ids.contains(target),
            "unknown retained-button target: {target}"
        );
    }
    Ok(())
}

pub(crate) fn text_state(host: &ContentHost) -> Option<tekes_ui_platform_macos::TextInputState> {
    tekes_ui_module_runtime::content_text_input_state(host)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tekes_ui_controls::composition::{ComponentId, TextFieldContent};
    use tekes_ui_tokens::Theme;
    #[test]
    fn window_open_request_retains_inactive_action_and_uses_current_appearance_once() {
        struct Launcher {
            host: ContentHost,
            pending: bool,
        }
        impl ContainerContent for Launcher {
            fn with_host(&mut self, visit: &mut dyn FnMut(&mut ContentHost)) {
                visit(&mut self.host);
            }
            fn take_window_open_request(
                &mut self,
                theme: Theme,
            ) -> Result<Option<crate::WindowOpenRequest>> {
                if !std::mem::take(&mut self.pending) {
                    return Ok(None);
                }
                Ok(Some(crate::WindowOpenRequest {
                    app: crate::AppWindow::from_columns(vec![local("new-window").into()])?
                        .theme(theme),
                    config: Default::default(),
                }))
            }
        }
        let source = Launcher {
            host: ContentHost::new(Content::new(
                ComponentId(1),
                TextFieldContent::new("Launcher", ""),
            ))
            .unwrap(),
            pending: true,
        };
        let mut container = LocalContainer::from_source("launcher", source);
        container.set_active(false);
        assert!(
            container
                .take_window_open_request(Theme::LIGHT)
                .unwrap()
                .is_none()
        );
        container.set_active(true);
        let request = container
            .take_window_open_request(Theme::DARK)
            .unwrap()
            .unwrap();
        assert_eq!(request.app.theme, Theme::DARK);
        assert!(
            container
                .take_window_open_request(Theme::LIGHT)
                .unwrap()
                .is_none()
        );
    }
    fn local(id: &str) -> LocalContainer {
        LocalContainer::new(
            id,
            Content::new(ComponentId(1), TextFieldContent::new("Notes", "hello")),
        )
        .unwrap()
    }
    #[test]
    fn inactive_local_notifies_retained_content_and_newly_selected_host_before_use() {
        use std::{
            cell::{Cell, RefCell},
            rc::Rc,
        };
        use tekes_ui_controls::{composition::Component, layout::MeasuredChild};
        use tekes_ui_scene::Size;
        #[derive(Debug)]
        struct Activity(Rc<RefCell<Vec<bool>>>);
        impl Component for Activity {
            fn measure(&mut self, _: &mut dyn ButtonTextRenderer, _: Size) -> MeasuredChild {
                MeasuredChild::new(Size::new(20., 20.))
            }
            fn window_active_changed(&mut self, active: bool) {
                self.0.borrow_mut().push(active);
            }
        }
        struct Pages {
            hosts: [ContentHost; 2],
            selected: Rc<Cell<usize>>,
        }
        impl ContainerContent for Pages {
            fn with_host(&mut self, visit: &mut dyn FnMut(&mut ContentHost)) {
                visit(&mut self.hosts[self.selected.get()]);
            }
        }
        let observed = [Rc::new(RefCell::new(vec![])), Rc::new(RefCell::new(vec![]))];
        let hosts = std::array::from_fn(|index| {
            ContentHost::new(Content::new(
                ComponentId(1),
                Activity(observed[index].clone()),
            ))
            .unwrap()
        });
        let selected = Rc::new(Cell::new(0));
        let mut local = LocalContainer::from_source(
            "pages",
            Pages {
                hosts,
                selected: selected.clone(),
            },
        )
        .on_command(|host, _| {
            assert!(
                !host.is_window_active(),
                "new cached host must be inactive before command dispatch"
            );
            Ok(())
        });
        for events in &observed {
            events.borrow_mut().clear();
        }
        // Focus loss and hidden presentation both use this same activity edge.
        local.set_active(false);
        assert_eq!(*observed[0].borrow(), [false]);
        selected.set(1);
        local.command(1).unwrap();
        assert_eq!(*observed[1].borrow(), [false]);
        local.with_host(&mut |host| assert!(!host.is_window_active()));
        assert_eq!(
            *observed[1].borrow(),
            [false],
            "unchanged activity is not a new transition"
        );
        local.set_active(true);
        assert_eq!(*observed[1].borrow(), [false, true]);
        assert_eq!(
            *observed[0].borrow(),
            [false],
            "non-current retained page stays inactive"
        );
    }
    #[test]
    fn fixed_column_assembly_validates_count_ids_and_process_registry() {
        assert!(crate::AppWindow::from_columns(vec![]).is_err());
        assert!(
            crate::AppWindow::from_columns(vec![local("same").into(), local("same").into()])
                .is_err()
        );
        assert!(crate::AppWindow::from_columns(vec![local("bad/id").into()]).is_err());
        assert!(
            crate::AppWindow::from_columns(
                (0..4).map(|i| local(&format!("c{i}")).into()).collect()
            )
            .is_err()
        );
        let local_app = crate::AppWindow::from_columns(vec![local("one").into()]).unwrap();
        assert!(local_app.profile.modules.is_empty());
        // This definition is only inspected; an isolated factory is never called in Host.
        let process = crate::ModuleDefinition {
            id: "remote",
            create: || panic!("factory must run in worker"),
        };
        let app = crate::AppWindow::from_columns(vec![
            local("left").into(),
            ProcessContainer::new(process).into(),
            local("right").into(),
        ])
        .unwrap();
        assert_eq!(
            app.profile.modules.iter().map(|m| m.id).collect::<Vec<_>>(),
            ["remote"]
        );
    }
    #[test]
    fn container_assembly_has_no_legacy_three_column_limit_and_keeps_registry() {
        let containers = (0..6)
            .map(|i| Container::from(local(&format!("c{i}"))))
            .collect();
        let app = crate::AppWindow::from_containers(
            containers,
            crate::PresentationOptions::new("c0").others(crate::OthersOptions::new(
                (1..6).map(|i| format!("c{i}")).collect(),
            )),
        )
        .unwrap();
        assert_eq!(app.columns.as_ref().unwrap().len(), 6);
        assert!(app.profile.modules.is_empty());
    }
    #[test]
    fn retained_button_routes_require_known_targets_and_unique_owner_commands() {
        let invalid: Vec<Container> = vec![local("a").retain_button(42, "missing").into()];
        assert!(validate_containers(&invalid).is_err());
        let duplicate: Vec<Container> = vec![
            local("a")
                .retain_button(42, "b")
                .retain_button(42, "a")
                .into(),
            local("b").into(),
        ];
        assert!(validate_containers(&duplicate).is_err());
        let valid: Vec<Container> =
            vec![local("a").retain_button(42, "b").into(), local("b").into()];
        validate_containers(&valid).unwrap();
        assert_eq!(valid[0].container_options().retained_buttons[0].target, "b");
    }
    #[test]
    fn local_derived_publication_runs_only_before_render_not_input_or_native_queries() {
        use std::{
            cell::{Cell, RefCell},
            rc::Rc,
        };
        struct Derived {
            host: ContentHost,
            next: Rc<RefCell<String>>,
            prepares: Rc<Cell<usize>>,
        }
        impl ContainerContent for Derived {
            fn prepare_for_render(&mut self) {
                self.prepares.set(self.prepares.get() + 1);
                let value = self.next.borrow().clone();
                if self.host.text_surface(ComponentId(1)).unwrap().text() != value {
                    self.host
                        .get_mut(ComponentId(1))
                        .unwrap()
                        .component_mut::<TextFieldContent>()
                        .unwrap()
                        .replace_value(
                            &value,
                            tekes_ui_controls::ExternalSelection::Reset,
                            tekes_ui_controls::ExternalUndo::Reset,
                        );
                }
            }
            fn with_host(&mut self, visit: &mut dyn FnMut(&mut ContentHost)) {
                visit(&mut self.host);
            }
        }
        let next = Rc::new(RefCell::new("published".into()));
        let prepares = Rc::new(Cell::new(0));
        let source = Derived {
            host: ContentHost::new(Content::new(
                ComponentId(1),
                TextFieldContent::read_only_content(
                    "Value",
                    "initial",
                    tekes_ui_tokens::proposal::TextRole::UiBody,
                ),
            ))
            .unwrap(),
            next: next.clone(),
            prepares: prepares.clone(),
        };
        let mut container = LocalContainer::from_source("derived", source);
        container.with_host(&mut |host| {
            assert_eq!(host.text_surface(ComponentId(1)).unwrap().text(), "initial")
        });
        assert_eq!(prepares.get(), 0);
        let mut text = crate::text::Text::new();
        let frame = Rect::new(20., 60., 240., 160.);
        container
            .render(
                &mut Scene::new(),
                &mut text,
                frame,
                frame,
                Theme::LIGHT.into(),
            )
            .unwrap();
        assert_eq!(prepares.get(), 1);
        let mut point = frame.center();
        container.with_host(&mut |host| {
            point = host
                .text_surface(ComponentId(1))
                .unwrap()
                .visible_frame()
                .unwrap()
                .center();
            assert!(
                host.get(ComponentId(1))
                    .unwrap()
                    .visible()
                    .unwrap()
                    .contains(point)
            );
        });
        container
            .event(&ContentEvent::PointerDown(point), &mut text)
            .unwrap();
        container
            .event(&ContentEvent::PointerUp(point), &mut text)
            .unwrap();
        *next.borrow_mut() = "next draw".into();
        container
            .event(
                &ContentEvent::TextCommand(tekes_ui_controls::TextEditCommand::SelectAll),
                &mut text,
            )
            .unwrap();
        container.with_host(&mut |host| {
            assert_eq!(host.focused(), Some(ComponentId(1)));
            assert_eq!(text_state(host).unwrap().text, "published");
            assert!(
                host.semantic_text_layout_snapshot(ComponentId(1), None)
                    .is_some()
            );
        });
        assert_eq!(prepares.get(), 1);
        container
            .render(
                &mut Scene::new(),
                &mut text,
                frame,
                frame,
                Theme::LIGHT.into(),
            )
            .unwrap();
        container.with_host(&mut |host| {
            assert_eq!(text_state(host).unwrap().text, "next draw");
            assert!(
                host.semantic_text_layout_snapshot(ComponentId(1), None)
                    .is_some()
            );
        });
        assert_eq!(prepares.get(), 2);
    }
    #[test]
    fn local_original_text_host_accepts_input_and_resize_cancel_without_ipc() {
        let mut c = local("notes");
        let mut text = crate::text::Text::new();
        let frame = Rect::new(20., 60., 240., 160.);
        c.render(
            &mut Scene::new(),
            &mut text,
            frame,
            frame,
            Theme::LIGHT.into(),
        )
        .unwrap();
        c.with_host(&mut |h| {
            h.focus(Some(ComponentId(1)), false);
        });
        c.event(
            &ContentEvent::TextCommand(tekes_ui_controls::TextEditCommand::SelectAll),
            &mut text,
        )
        .unwrap();
        c.event(
            &ContentEvent::Commit {
                text: "本地 mixed".into(),
                replacement: None,
            },
            &mut text,
        )
        .unwrap();
        c.with_host(&mut |h| assert_eq!(h.focused_text().unwrap().text(), "本地 mixed"));
        let next = Rect::new(40., 60., 180., 160.);
        c.render(
            &mut Scene::new(),
            &mut text,
            next,
            next,
            Theme::LIGHT.into(),
        )
        .unwrap();
        c.with_host(&mut |h| {
            assert_eq!(h.get(ComponentId(1)).unwrap().frame(), next);
            assert!(
                tekes_ui_macos_bridge::content_accessibility::content_nodes(h)
                    .iter()
                    .any(|n| n.label == "Notes")
            );
        });
        c.cancel();
        c.with_host(&mut |h| assert!(h.focused().is_none()));
    }
    #[test]
    fn local_toolbar_command_runs_once_and_rejects_missing_binding() {
        use std::{cell::Cell, rc::Rc};
        let count = Rc::new(Cell::new(0));
        let record = count.clone();
        let mut c = local("commands").on_command(move |_, id| {
            assert_eq!(id, 42);
            record.set(record.get() + 1);
            Ok(())
        });
        c.command(42).unwrap();
        assert_eq!(count.get(), 1);
        assert!(local("unbound").command(42).is_err());
    }
    #[test]
    fn local_container_toolbar_and_toolbar_items_preserve_items_in_either_order() {
        use crate::{LocalToolbarButton, LocalToolbarItem};
        use tekes_ui_app_protocol::ToolbarItem;

        let legacy = ToolbarItem {
            id: 1,
            title: "Legacy".into(),
            enabled: true,
            geometry_dependent: false,
        };
        let rich = LocalToolbarItem::Button(LocalToolbarButton::new(2, "Rich"));

        let legacy_then_rich = local("a")
            .toolbar(vec![legacy.clone()])
            .toolbar_items(vec![rich.clone()]);
        assert_eq!(legacy_then_rich.toolbar_items.len(), 2);
        assert_eq!(legacy_then_rich.toolbar_items[0].id(), 1);
        assert_eq!(legacy_then_rich.toolbar_items[1].id(), 2);
        assert_eq!(legacy_then_rich.toolbar.len(), 2);

        let rich_then_legacy = local("b").toolbar_items(vec![rich]).toolbar(vec![legacy]);
        assert_eq!(rich_then_legacy.toolbar_items.len(), 2);
        assert_eq!(rich_then_legacy.toolbar_items[0].id(), 2);
        assert_eq!(rich_then_legacy.toolbar_items[1].id(), 1);
        assert_eq!(rich_then_legacy.toolbar.len(), 2);
    }
}

#[cfg(test)]
mod text_state_tests {
    use super::*;
    use tekes_ui_controls::composition::*;
    use tekes_ui_scene::Size;
    use tekes_ui_tokens::Theme;

    const FIELD: ComponentId = ComponentId(27301);

    fn field() -> Content {
        Content::new(FIELD, TextFieldContent::new("Editor", "A😀B"))
    }

    fn render(host: &mut ContentHost, frame: Rect, clip: Rect) {
        host.render(
            &mut Scene::new(),
            &mut crate::text::Text::new(),
            frame,
            clip,
            Theme::LIGHT.into(),
        )
        .unwrap();
    }

    #[test]
    fn local_shaped_boundaries_and_editing_state_reach_platform_unchanged() {
        let mut host = ContentHost::new(field()).unwrap();
        let frame = Rect::new(0., 0., 300., 80.);
        render(&mut host, frame, frame);
        host.focus(Some(FIELD), true);
        let field = host
            .get_mut(FIELD)
            .unwrap()
            .component_mut::<TextFieldContent>()
            .unwrap();
        field.select(1, false);
        field.select(3, true);
        assert!(field.set_marked_range(Some(1..3)));
        let state = text_state(&host).unwrap();
        assert_eq!(state.text, "A😀B");
        assert_eq!(state.caret_index, 3);
        assert_eq!(state.selection, 1..3);
        assert_eq!(state.marked, Some(1..3));
        assert_eq!(
            state.carets.iter().map(|(i, _, _)| *i).collect::<Vec<_>>(),
            vec![0, 1, 3, 4]
        );
    }

    #[test]
    fn local_clip_withdraws_old_geometry_without_losing_text() {
        let mut host = ContentHost::new(field()).unwrap();
        let frame = Rect::new(0., 0., 300., 80.);
        render(&mut host, frame, frame);
        host.focus(Some(FIELD), true);
        let initial = text_state(&host).unwrap();
        assert!(!initial.carets.is_empty());
        let clip = Rect::new(0., initial.caret_origin.y as f32 + 2., 300., 3.);
        render(&mut host, frame, clip);
        let partial = text_state(&host).unwrap();
        assert!(!partial.carets.is_empty());
        assert_eq!(partial.caret_size.height, 3.);
        assert!(
            partial
                .carets
                .iter()
                .all(|(_, p, s)| p.y >= f64::from(clip.min_y())
                    && p.y + s.height <= f64::from(clip.max_y()))
        );
        render(&mut host, frame, Rect::new(400., 400., 10., 10.));
        let hidden = text_state(&host).unwrap();
        assert_eq!(hidden.text, "A😀B");
        assert_eq!(hidden.caret_size.height, 0.);
        assert!(hidden.carets.is_empty());
    }

    #[test]
    fn disabled_and_inactive_owner_cannot_publish_retained_geometry() {
        let mut host = ContentHost::new(field()).unwrap();
        let frame = Rect::new(0., 0., 300., 80.);
        render(&mut host, frame, frame);
        host.focus(Some(FIELD), true);
        assert!(!text_state(&host).unwrap().carets.is_empty());
        host.get_mut(FIELD)
            .unwrap()
            .component_mut::<TextFieldContent>()
            .unwrap()
            .set_disabled(true);
        assert!(text_state(&host).is_none());
        host.get_mut(FIELD)
            .unwrap()
            .component_mut::<TextFieldContent>()
            .unwrap()
            .set_disabled(false);
        host.set_window_active(false);
        assert!(text_state(&host).is_none());
    }

    #[test]
    fn zero_split_pane_revokes_retained_geometry() {
        let split = SplitViewContent::try_new(SplitViewConstruction {
            config: SplitViewConfig::default(),
            slots: SplitViewSlotIds {
                leading: ComponentId(27302),
                trailing: ComponentId(27303),
                divider: ComponentId(27304),
            },
            leading: field(),
            trailing: Content::new(ComponentId(27305), Button::new("Other")),
            budget: 64 * 1024 * 1024,
        })
        .unwrap();
        let mut host = ContentHost::try_new_prepared(
            Content::new(ComponentId(27300), split),
            64 * 1024 * 1024,
        )
        .unwrap();
        let frame = Rect::new(0., 0., 600., 200.);
        render(&mut host, frame, frame);
        host.focus(Some(FIELD), true);
        assert!(!text_state(&host).unwrap().carets.is_empty());
        render(&mut host, Rect::default(), Rect::default());
        let state = text_state(&host).unwrap();
        assert_eq!(state.text, "A😀B");
        assert_eq!(state.caret_size.height, 0.);
        assert!(state.carets.is_empty());
    }

    #[derive(Debug)]
    struct SnapshotOnly;
    impl Component for SnapshotOnly {
        fn measure(
            &mut self,
            _: &mut dyn ButtonTextRenderer,
            _: Size,
        ) -> tekes_ui_controls::layout::MeasuredChild {
            tekes_ui_controls::layout::MeasuredChild::new(Size::new(100., 60.))
        }
        fn focusable(&self) -> bool {
            true
        }
        fn text_input_snapshot(&self) -> Option<ContentTextInput> {
            Some(ContentTextInput {
                binding: vec![1],
                text: "A😀B".into(),
                caret_index: 3,
                selection: 1..3,
                marked: Some(1..3),
                read_only: true,
                caret: Some(Rect::new(10., 5., 1., 20.)),
                clip: Some(Rect::new(0., 10., 100., 10.)),
                carets: vec![(3, Rect::new(10., 5., 1., 20.))],
            })
        }
    }

    #[test]
    fn delegated_snapshot_without_text_surface_reaches_platform() {
        let mut host = ContentHost::new(Content::new(FIELD, SnapshotOnly)).unwrap();
        host.focus(Some(FIELD), true);
        assert!(host.focused_text().is_none());
        let state = text_state(&host).expect("snapshot-only owner must reach native queries");
        assert_eq!(state.text, "A😀B");
        assert_eq!(state.caret_index, 3);
        assert_eq!(state.selection, 1..3);
        assert_eq!(state.marked, Some(1..3));
        assert!(state.read_only);
        assert_eq!(state.caret_origin.y, 10.);
        assert_eq!(state.caret_size.height, 10.);
        assert_eq!(state.carets.len(), 1);
        assert_eq!(state.carets[0].0, 3);
    }
}
