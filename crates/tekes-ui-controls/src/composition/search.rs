//! Shared trailing Clear behavior for the original TextFieldContent editor.
//! SearchFieldContent adds SearchInput semantics and captured Search commands.
use super::text_field::{FieldActivationKind, PreparedTextFieldAction};
use super::*;
use crate::{
    DraftRevision, ExternalSelection, ExternalUndo, ExternalValueResult, TextEditBaseline,
    TextInput, TextSurface,
};

/// Arrow navigation intent intercepted by [`SearchFieldContent`] when paired with a result list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchNavigationKey {
    Previous,
    Next,
}

impl SearchNavigationKey {
    /// Step `current` along `enabled` rows (`true` = selectable, `false` = disabled/unavailable).
    /// When `wrap` is true, navigation wraps past either end; otherwise it clamps at the boundary.
    pub fn step_index(self, current: Option<usize>, enabled: &[bool], wrap: bool) -> Option<usize> {
        let len = enabled.len();
        if len == 0 {
            return None;
        }
        match self {
            Self::Next => {
                if let Some(cur) = current {
                    let start = cur.min(len - 1);
                    for step in 1..=len {
                        let idx = start + step;
                        if idx < len {
                            if enabled[idx] {
                                return Some(idx);
                            }
                        } else if wrap {
                            let wrapped = idx % len;
                            if enabled[wrapped] {
                                return Some(wrapped);
                            }
                        } else {
                            return enabled[start].then_some(start);
                        }
                    }
                    None
                } else {
                    enabled.iter().position(|&ok| ok)
                }
            }
            Self::Previous => {
                if let Some(cur) = current {
                    let start = cur.min(len - 1);
                    for step in 1..=len {
                        if step <= start {
                            let idx = start - step;
                            if enabled[idx] {
                                return Some(idx);
                            }
                        } else if wrap {
                            let wrapped = (start + len - (step % len)) % len;
                            if enabled[wrapped] {
                                return Some(wrapped);
                            }
                        } else {
                            return enabled[start].then_some(start);
                        }
                    }
                    None
                } else {
                    enabled.iter().rposition(|&ok| ok)
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchCommandKind {
    Submit,
    Clear,
}

/// Immutable delivery data; the value is never polled again when draining.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchAction {
    pub kind: SearchCommandKind,
    /// Submitted query, or the query immediately before clear.
    pub query: String,
    binding: Vec<u8>,
}

/// Local, single-use request. Capture grants no authority; execute revalidates.
/// This deliberately has neither Clone nor a wire representation.
#[derive(Debug)]
pub struct SearchCommand {
    target: ComponentId,
    mount: u64,
    binding: Vec<u8>,
    baseline: TextEditBaseline,
    kind: SearchCommandKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchCommandError {
    Unavailable,
    WrongComponent,
    StaleMount,
    StaleEditor,
    StaleBaseline,
    Composition,
    InputInProgress,
    EmptyQuery,
}

/// Search policy over the original clearable TextFieldContent. One native text owner.
#[derive(Debug)]
pub struct SearchFieldContent {
    editor: TextFieldContent,
    navigation_layout: bool,
    leading_icon: Option<IconContent>,
    dismiss_on_escape: bool,
    escape_dismissed: bool,
    result_navigation: bool,
    pending_navigation: Option<SearchNavigationKey>,
}

impl SearchFieldContent {
    pub fn new(name: impl Into<String>, query: &str) -> Self {
        let single_line: String = query.chars().filter(|c| !c.is_control()).collect();
        let mut editor = TextFieldContent::new(name, &single_line);
        editor.show_metadata = false;
        Self {
            editor,
            navigation_layout: false,
            leading_icon: None,
            dismiss_on_escape: false,
            escape_dismissed: false,
            result_navigation: false,
            pending_navigation: None,
        }
    }

    /// Opt-in Up/Down interception for pairing this search field with a selectable result list.
    /// Does not modify `SearchCommandKind` or `ContentActionKind`, and never intercepts during
    /// IME composition (marked text) or modified key chords.
    pub fn with_result_navigation(mut self, enabled: bool) -> Self {
        self.set_result_navigation(enabled);
        self
    }

    pub fn set_result_navigation(&mut self, enabled: bool) {
        self.result_navigation = enabled;
        if !enabled {
            self.pending_navigation = None;
        }
    }

    pub fn result_navigation(&self) -> bool {
        self.result_navigation
    }

    /// Consume a pending Up/Down navigation key captured while the search field had focus.
    pub fn take_navigation_key(&mut self) -> Option<SearchNavigationKey> {
        self.pending_navigation.take()
    }

    fn try_navigation_key(&mut self, key: SearchNavigationKey) -> Option<ContentResponse> {
        if !self.result_navigation
            || !self.editor.editable()
            || self.editor.surface.input.marked.is_some()
        {
            return None;
        }
        self.pending_navigation = Some(key);
        Some(ContentResponse::consumed(true))
    }

    /// Opt-in Escape dismissal for collapsible search bars.
    /// Does not change `ContentActionKind` or `SearchCommandKind`, and leaves
    /// IME preedit, ghost text, and open overlays untouched.
    pub fn with_dismiss_on_escape(mut self, enabled: bool) -> Self {
        self.set_dismiss_on_escape(enabled);
        self
    }

    pub fn set_dismiss_on_escape(&mut self, enabled: bool) {
        self.dismiss_on_escape = enabled;
        if !enabled {
            self.escape_dismissed = false;
        }
    }

    pub fn dismiss_on_escape(&self) -> bool {
        self.dismiss_on_escape
    }

    /// Whether an Escape dismissal is currently pending without mutating host geometry.
    pub fn escape_dismissed(&self) -> bool {
        self.escape_dismissed
    }

    /// Consume a pending Escape dismissal recorded by this field.
    pub fn take_escape_dismissed(&mut self) -> bool {
        std::mem::take(&mut self.escape_dismissed)
    }

    fn try_escape_dismiss(&mut self) -> Option<ContentResponse> {
        if !self.dismiss_on_escape
            || !self.editor.editable()
            || self.editor.surface.input.marked.is_some()
            || self.editor.active_ghost_text().is_some()
        {
            return None;
        }
        let _ = self.editor.clear_for_dismiss();
        self.escape_dismissed = true;
        Some(ContentResponse::consumed(true))
    }

    /// Opt-in navigation search presentation: `28pt` minimum height, leading
    /// `tekes-search` glyph at `L1 = 16pt` (`8pt` inside the field), and text/placeholder
    /// starting at `L2 = 40pt` (`8 + 16 + 8 = 32pt` inside the field).
    pub fn with_navigation_layout(mut self, enabled: bool) -> Self {
        self.set_navigation_layout(enabled);
        self
    }

    /// Toggle opt-in navigation search presentation without replacing the editor.
    pub fn set_navigation_layout(&mut self, enabled: bool) {
        self.navigation_layout = enabled;
        if enabled {
            let m = NavigationMetrics::current();
            self.editor.surface.leading_action_width = m.icon_size + m.icon_gap;
            self.editor.surface.min_height_override = Some(m.search_height);
            if self.leading_icon.is_none() {
                self.leading_icon = IconContent::new("tekes-search").ok();
            }
        } else {
            self.editor.surface.leading_action_width = 0.0;
            self.editor.surface.min_height_override = self
                .editor
                .field_presentation()
                .slot_height
                .filter(|h| h.is_finite() && *h > 0.0);
            self.leading_icon = None;
        }
    }

    pub fn navigation_layout(&self) -> bool {
        self.navigation_layout
    }

    pub fn query(&self) -> &str {
        self.editor.text()
    }

    pub fn input(&self) -> &TextInput {
        self.editor.input()
    }

    pub fn surface(&self) -> &TextSurface {
        &self.editor.surface
    }

    pub fn field(&self) -> &crate::Field {
        &self.editor.field
    }

    pub fn clear_button(mut self, enabled: bool) -> Self {
        self.editor = self.editor.clear_button(enabled);
        self
    }

    pub fn scrollbar(mut self, visible: bool) -> Self {
        self.editor = self.editor.scrollbar(visible);
        self
    }

    pub fn field_presentation(&self) -> crate::feedback_view::FieldPresentation {
        self.editor.field_presentation()
    }

    pub fn viewport(&self) -> TextViewport {
        self.editor.viewport
    }

    pub fn with_presentation(
        mut self,
        presentation: crate::feedback_view::FieldPresentation,
    ) -> Self {
        let min_h = presentation
            .slot_height
            .filter(|h| h.is_finite() && *h > 0.0);
        self.editor = self.editor.with_presentation(presentation);
        if let Some(h) = min_h {
            self.editor.surface.min_height_override = Some(h);
        }
        self
    }

    pub fn with_viewport(mut self, viewport: TextViewport) -> Self {
        self.editor = self.editor.with_viewport(viewport);
        self
    }

    pub fn with_max_width(mut self, max_width: f32) -> Self {
        self.editor = self.editor.with_max_width(max_width);
        self
    }

    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.editor.set_placeholder(Some(placeholder.into()));
        self
    }

    pub fn clear_for_dismiss(&mut self) -> bool {
        self.editor.clear_for_dismiss()
    }

    pub fn replace_value(
        &mut self,
        value: impl Into<String>,
        selection: ExternalSelection,
        undo: ExternalUndo,
    ) -> ExternalValueResult {
        self.editor.replace_value(value, selection, undo)
    }

    pub fn set_submit_policy(&mut self, policy: TextSubmitPolicy) {
        self.editor.set_submit_policy(policy);
    }

    pub fn set_availability(&mut self, read_only: bool, disabled: bool) {
        self.editor.set_availability(read_only, disabled);
    }

    pub fn set_error(&mut self, error: Option<String>) {
        self.editor.set_error(error);
    }

    pub fn set_placeholder(&mut self, placeholder: Option<String>) {
        self.editor.set_placeholder(placeholder);
    }

    pub fn set_clear_label(&mut self, label: impl Into<String>) -> Result<(), CompositionError> {
        self.editor.set_clear_label(label)
    }

    pub fn apply_query(
        &mut self,
        expected: &TextEditBaseline,
        value: &DraftRevision,
        selection: ExternalSelection,
        undo: ExternalUndo,
    ) -> ExternalValueResult {
        self.editor
            .apply_external_and_sync(expected, value, selection, undo)
    }

    pub fn text(&self) -> &str {
        self.editor.text()
    }

    pub fn view(&self) -> &crate::feedback_view::FieldView {
        self.editor.view()
    }

    pub fn is_disabled(&self) -> bool {
        self.editor.is_disabled()
    }

    pub fn set_disabled(&mut self, disabled: bool) {
        self.editor.set_disabled(disabled);
    }

    pub fn select_range(&mut self, range: Range<usize>) -> bool {
        self.editor.select_range(range)
    }
}

impl SearchFieldContent {
    pub(super) fn search_effects_work(&self, n: usize) -> Result<usize, PreparedEffectsError> {
        precheck_dispatch::prepared_effects_work(&self.editor, n)
    }
    pub(super) fn prepare_search_effects(
        &self,
        hooks: &[PreparedHook],
    ) -> Result<PreparedEffects, PreparedEffectsError> {
        precheck_dispatch::prepare_effects(&self.editor, hooks)?;
        Ok(PreparedEffects::local(self, hooks))
    }
    pub(super) fn prepare_search_action(
        &self,
        request: ComponentActionRequest<'_>,
    ) -> ActionPreparation {
        let owned = super::action_preparation::OwnedActionRequest::read(request);
        if self.editor.recognizes_clear(&owned)
            && self.editor.decide_prepared_action(&owned).is_none()
        {
            return super::action_preparation::rejected();
        }
        super::action_preparation::prepare_original(
            self,
            request,
            |owner, request| owner.editor.decide_prepared_action(request),
            |owner, decision| owner.editor.apply_prepared_action(decision),
            |decision: &PreparedTextFieldAction| (decision.response, decision.focus),
        )
    }
}
impl Component for SearchFieldContent {
    #[cfg(feature = "inspection")]
    fn inspection_properties(&self) -> Option<Vec<InspectionProperty>> {
        let mut properties = self.editor.inspection_properties()?;
        properties[0] = InspectionProperty::new("component", "SearchFieldContent");
        Some(properties)
    }

    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        self.editor.curve_subtree_capability()
    }

    fn has_stable_hooks(&self) -> bool {
        self.editor.has_stable_hooks()
    }

    fn supports_prepared_lifecycle(&self) -> bool {
        self.editor.supports_prepared_lifecycle()
    }

    fn validate(&self) -> Result<(), CompositionError> {
        if self.editor.field.label.trim().is_empty() {
            return Err(CompositionError::EmptyAccessibleName);
        }
        self.editor.validate()
    }

    fn requires_text_services(&self) -> bool {
        self.editor.requires_text_services()
    }

    fn requires_icon_services(&self) -> bool {
        self.leading_icon.is_some()
    }

    fn text_surface(&self) -> Option<&TextSurface> {
        self.editor.text_surface()
    }

    fn composing(&self) -> bool {
        self.editor.composing()
    }

    fn focusable(&self) -> bool {
        self.editor.focusable()
    }

    fn set_focus(&mut self, focused: bool, visible: bool) {
        self.editor.set_focus(focused, visible)
    }

    fn lifecycle(&mut self, event: Lifecycle) {
        self.editor.lifecycle(event)
    }

    fn window_active_changed(&mut self, active: bool) {
        self.editor.window_active_changed(active);
    }

    fn presentation_runnable_changed(&mut self, runnable: bool) {
        self.editor.presentation_runnable_changed(runnable);
    }

    fn semantics(&self) -> ContentSemantics {
        let mut semantics = self.editor.semantics();
        // Intentionally requires #101. Never substitute ordinary TextInput.
        semantics.role = ContentRole::SearchInput;
        semantics
    }

    fn semantic_frame(&self, frame: Rect) -> Rect {
        frame
    }

    fn semantic_parts(&self) -> Vec<SemanticPart> {
        self.editor.semantic_parts()
    }

    fn semantic_part_preserves_activation_focus(&self, part: usize) -> bool {
        self.editor.semantic_part_preserves_activation_focus(part)
    }

    fn preserves_activation_focus(&self) -> bool {
        self.editor.preserves_activation_focus()
    }

    fn action_kinds(&self, response: &ContentResponse) -> Vec<ContentActionKind> {
        self.editor.action_kinds(response)
    }

    fn action_payload(&self, _: ContentActionKind) -> Option<ContentActionPayload> {
        self.editor.last_activation().map(|activation| {
            ContentActionPayload::Search(SearchAction {
                kind: match activation.kind {
                    FieldActivationKind::Submit => SearchCommandKind::Submit,
                    FieldActivationKind::Clear => SearchCommandKind::Clear,
                },
                query: activation.text.clone(),
                binding: activation.binding.clone(),
            })
        })
    }

    fn action_payload_current(&self, payload: &ContentActionPayload) -> bool {
        matches!(payload, ContentActionPayload::Search(action)
            if self.editor.editable()
                && action.binding == ContentTextInput::local_binding(&self.editor.surface))
    }

    fn accessibility_action(
        &mut self,
        part: Option<usize>,
        action: &AccessibilityAction,
    ) -> ContentResponse {
        self.editor.accessibility_action(part, action)
    }

    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        self.editor.measure(text, available)
    }

    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        self.editor.arrange(text, frame, clip)
    }

    fn prepare_text_input(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        self.editor.prepare_text_input(text, frame, clip)
    }

    fn paint(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        theme: ContentTheme,
    ) {
        self.editor.paint(scene, text, frame, clip, theme);
        if self.navigation_layout
            && let Some(icon) = &mut self.leading_icon
        {
            let m = NavigationMetrics::current();
            let slot = self.editor.surface.outer;
            if !slot.is_empty() {
                let side = m.icon_size;
                let icon_rect = Rect::new(
                    slot.min_x() + m.row_inset,
                    slot.center().y - side * 0.5,
                    side,
                    side,
                );
                let active_ink = tekes_ui_tokens::surface_palette::resolve_surface(
                    theme.palette,
                    theme.surface(),
                    "selection",
                    "rest",
                )
                .ok()
                .map(|colors| colors.icon)
                .or(theme.icon_foreground());
                let icon_ink = if self.editor.focused {
                    active_ink
                } else {
                    theme.palette.color("tertiary-text").or(active_ink)
                };
                icon.paint(
                    scene,
                    text,
                    icon_rect,
                    slot.intersection(&clip).unwrap_or(clip),
                    ContentTheme {
                        icon_foreground: icon_ink,
                        ..theme
                    },
                );
            }
        }
    }

    fn pointer_event(&mut self, pointer: &PointerEvent) -> ContentResponse {
        self.editor.pointer_event(pointer)
    }

    fn key_event(&mut self, key: &ContentKeyEvent) -> ContentResponse {
        let no_mods = !key.modifiers.command
            && !key.modifiers.control
            && !key.modifiers.alt
            && !key.modifiers.shift;
        if key.down && no_mods {
            match key.key {
                Some(ControlKey::Escape) => {
                    if let Some(resp) = self.try_escape_dismiss() {
                        return resp;
                    }
                }
                Some(ControlKey::Down) => {
                    if let Some(resp) = self.try_navigation_key(SearchNavigationKey::Next) {
                        return resp;
                    }
                }
                Some(ControlKey::Up) => {
                    if let Some(resp) = self.try_navigation_key(SearchNavigationKey::Previous) {
                        return resp;
                    }
                }
                _ => {}
            }
        }
        self.editor.key_event(key)
    }

    fn event(&mut self, event: &ContentEvent) -> ContentResponse {
        match event {
            ContentEvent::Key {
                key: ControlKey::Escape,
                down: true,
            }
            | ContentEvent::TextCommand(TextEditCommand::CancelOperation) => {
                if let Some(resp) = self.try_escape_dismiss() {
                    return resp;
                }
            }
            ContentEvent::Key {
                key: ControlKey::Down,
                down: true,
            }
            | ContentEvent::TextCommand(TextEditCommand::MoveDown) => {
                if let Some(resp) = self.try_navigation_key(SearchNavigationKey::Next) {
                    return resp;
                }
            }
            ContentEvent::Key {
                key: ControlKey::Up,
                down: true,
            }
            | ContentEvent::TextCommand(TextEditCommand::MoveUp) => {
                if let Some(resp) = self.try_navigation_key(SearchNavigationKey::Previous) {
                    return resp;
                }
            }
            _ => {}
        }
        self.editor.event(event)
    }
}

impl ContentHost {
    pub fn capture_search_command(
        &self,
        target: ComponentId,
        kind: SearchCommandKind,
    ) -> Result<SearchCommand, SearchCommandError> {
        let node = self
            .scope()
            .find_active(target)
            .ok_or(SearchCommandError::Unavailable)?;
        let search = node
            .component::<SearchFieldContent>()
            .ok_or(SearchCommandError::WrongComponent)?;
        Ok(SearchCommand {
            target,
            mount: node.mount,
            kind,
            binding: ContentTextInput::local_binding(&search.editor.surface),
            baseline: search.input().external_baseline(),
        })
    }

    pub fn execute_search_command(
        &mut self,
        command: SearchCommand,
    ) -> Result<ContentResponse, SearchCommandError> {
        // Nothing before the mutable lookup below reconciles/cancels/focuses or
        // writes a queue. All rejection paths leave every original owner intact.
        if !self.window_active || self.root.ids(&mut BTreeSet::new()).is_err() {
            return Err(SearchCommandError::Unavailable);
        }
        let node = self
            .scope()
            .find_active(command.target)
            .ok_or(SearchCommandError::Unavailable)?;
        if node.mount != command.mount {
            return Err(SearchCommandError::StaleMount);
        }
        let search = node
            .component::<SearchFieldContent>()
            .ok_or(SearchCommandError::WrongComponent)?;
        if ContentTextInput::local_binding(&search.editor.surface) != command.binding {
            return Err(SearchCommandError::StaleEditor);
        }
        if search.composing() || self.is_composing() {
            return Err(SearchCommandError::Composition);
        }
        if !self.text_keys.is_empty() || self.deferred_text_key.is_some() {
            return Err(SearchCommandError::InputInProgress);
        }
        if search.input().external_baseline() != command.baseline {
            return Err(SearchCommandError::StaleBaseline);
        }
        if !search.editor.editable() {
            return Err(SearchCommandError::Unavailable);
        }
        if command.kind == SearchCommandKind::Clear && search.query().is_empty() {
            return Err(SearchCommandError::EmptyQuery);
        }
        let owner = self
            .root
            .find_mut(command.target)
            .expect("validated original Search owner");
        let search = owner
            .component_mut::<SearchFieldContent>()
            .expect("validated Search type");
        search.editor.begin_delivery();
        let response = search.editor.accept_activation(match command.kind {
            SearchCommandKind::Submit => FieldActivationKind::Submit,
            SearchCommandKind::Clear => FieldActivationKind::Clear,
        });
        owner.record_actions(
            &response,
            ContentActionSource::Programmatic,
            true,
            &mut self.actions,
        );
        self.dirty |= response.changed;
        Ok(response)
    }

    /// Scope's original topmost interactive target, without dispatching a probe
    /// event. The Search-only guard cannot act on a sibling behind an overlay.
    pub(super) fn search_pointer_blocked(&self, event: &ContentEvent) -> bool {
        if !self.is_composing() {
            return false;
        }
        let routed = event.routing_event();
        let point = match routed.as_ref() {
            ContentEvent::PointerDown(p) | ContentEvent::PointerUp(p) => *p,
            _ => return false,
        };
        fn hit(content: &Content, point: Point) -> Option<&Content> {
            if !content.active() {
                return None;
            }
            if !content.component.semantics().role.is_action_owner()
                && let Some(child) = content
                    .component
                    .children()
                    .iter()
                    .rev()
                    .find_map(|c| hit(c, point))
            {
                return Some(child);
            }
            (content.component.interactive()
                && content.visible().is_some_and(|r| r.contains(point)))
            .then_some(content)
        }
        let target = self
            .captured
            .and_then(|id| self.scope().find_active(id))
            .or_else(|| hit(self.scope(), point));
        target.is_some_and(|node| {
            self.focused != Some(node.id)
                && clearable_field(node).is_some_and(|s| s.clear_captured || s.clear_hit(point))
        })
    }

    pub(super) fn search_ax_blocked(
        &self,
        id: ComponentId,
        part: Option<usize>,
        action: &AccessibilityAction,
    ) -> bool {
        part == Some(0)
            && matches!(action, AccessibilityAction::Press)
            && self.is_composing()
            && self.focused != Some(id)
            && self
                .scope()
                .find_active(id)
                .is_some_and(|n| clearable_field(n).is_some())
    }
}

fn clearable_field(node: &Content) -> Option<&TextFieldContent> {
    node.component::<TextFieldContent>()
        .or_else(|| node.component::<SearchFieldContent>().map(|s| &s.editor))
}

#[cfg(test)]
mod p20_tests {
    use super::*;

    #[test]
    fn result_navigation_intercepts_arrows_and_respects_ime_composition() {
        let mut search = SearchFieldContent::new("Search settings", "a")
            .with_result_navigation(true)
            .with_dismiss_on_escape(true);
        let resp = search.event(&ContentEvent::Key {
            key: ControlKey::Down,
            down: true,
        });
        assert!(resp.consumed && resp.changed && !resp.activated);
        assert_eq!(
            search.take_navigation_key(),
            Some(SearchNavigationKey::Next)
        );
        assert_eq!(search.take_navigation_key(), None);

        let resp = search.event(&ContentEvent::Key {
            key: ControlKey::Up,
            down: true,
        });
        assert!(resp.consumed && resp.changed && !resp.activated);
        assert_eq!(
            search.take_navigation_key(),
            Some(SearchNavigationKey::Previous)
        );

        // During IME marked text composition, Up/Down and Escape must NOT be intercepted.
        assert!(search.editor.surface.input.set_marked_range(Some(0..1)));
        let _ = search.event(&ContentEvent::Key {
            key: ControlKey::Down,
            down: true,
        });
        assert_eq!(search.take_navigation_key(), None);
        let _ = search.event(&ContentEvent::Key {
            key: ControlKey::Escape,
            down: true,
        });
        assert!(!search.take_escape_dismissed());
    }

    #[test]
    fn compact_slot_height_propagates_to_search_surface() {
        let search = SearchFieldContent::new("Search settings", "")
            .with_presentation(crate::feedback_view::FieldPresentation {
                slot_height: Some(28.),
                ..Default::default()
            })
            .with_viewport(TextViewport::Fixed(28.));
        assert_eq!(search.field_presentation().slot_height, Some(28.));
        assert_eq!(search.viewport(), TextViewport::Fixed(28.));
        assert!(search.surface().minimum_outer_height(1.0) <= 28.5);
    }

    #[test]
    fn step_index_skips_disabled_and_respects_wrap() {
        let enabled = [true, false, true, false];
        assert_eq!(
            SearchNavigationKey::Next.step_index(None, &enabled, false),
            Some(0)
        );
        assert_eq!(
            SearchNavigationKey::Previous.step_index(None, &enabled, false),
            Some(2)
        );
        assert_eq!(
            SearchNavigationKey::Next.step_index(Some(0), &enabled, false),
            Some(2)
        );
        assert_eq!(
            SearchNavigationKey::Next.step_index(Some(2), &enabled, false),
            Some(2)
        );
        assert_eq!(
            SearchNavigationKey::Next.step_index(Some(2), &enabled, true),
            Some(0)
        );
        assert_eq!(
            SearchNavigationKey::Previous.step_index(Some(0), &enabled, false),
            Some(0)
        );
        assert_eq!(
            SearchNavigationKey::Previous.step_index(Some(0), &enabled, true),
            Some(2)
        );
        assert_eq!(
            SearchNavigationKey::Next.step_index(Some(0), &[false, false], true),
            None
        );
        assert_eq!(SearchNavigationKey::Next.step_index(None, &[], true), None);
    }
}
