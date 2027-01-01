//! Original single/multiline editable text component backed by `Field`,
//! `FieldView`, and `TextSurface`.
use super::*;
use crate::feedback_view::FieldView;
use crate::{
    DraftRevision, ExternalSelection, ExternalUndo, ExternalValueResult, Field, ReadingController,
    TextEditBaseline, TextInput, TextSurface, TextSurfaceAlignment, TextSurfacePresentation,
};

#[cfg(feature = "syntax-highlighting")]
mod code;
mod component_impl;
pub(super) use component_impl::PreparedFieldAction;
#[cfg(test)]
mod tests;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextTabPolicy {
    #[default]
    Navigate,
    /// Multiline editors insert a tab; Backtab is consumed without outdenting.
    Insert,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextSubmitPolicy {
    #[default]
    None,
    Enter,
    CommandEnter,
}

/// TextField composes the existing Field metadata/view and TextSurface. All
/// native queries read this same surface; no parallel string/selection state.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum TextViewport {
    /// Existing form slot, including its normal minimum line height.
    #[default]
    Form,
    /// Input viewport height, excluding label/help/error geometry.
    Fixed(f32),
    /// Use the remaining allocated height after label/help/error geometry.
    /// Select this child using the existing StackContent.flexible_child.
    Fill,
    /// Grow with shaped content, bounded by input viewport heights.
    Grow { min: f32, max: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FieldActivationKind {
    Submit,
    Clear,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FieldActivation {
    pub(super) kind: FieldActivationKind,
    pub(super) text: String,
    pub(super) binding: Vec<u8>,
}

#[derive(Debug, PartialEq)]
pub(super) enum PreparedTextFieldEffect {
    Editor(PreparedFieldAction),
    ClearPointer(crate::widgets::ButtonActionDecision),
    ClearAccessibility {
        button: crate::widgets::ButtonActionDecision,
        insert: crate::text_input::PreparedTextInsert,
        activation: FieldActivation,
        activations: usize,
    },
}

#[derive(Debug, PartialEq)]
pub(super) struct PreparedTextFieldAction {
    pub(super) effect: PreparedTextFieldEffect,
    pub(super) response: ContentResponse,
    pub(super) focus: PreparedActionFocus,
    pub(super) focus_rect: Option<Rect>,
}

impl action_preparation::OriginalActionDecision for PreparedTextFieldAction {
    fn focus_rect(&self) -> Option<Rect> {
        self.focus_rect
    }
}

#[derive(Clone, Debug)]
pub(super) struct CachedPlaceholder {
    text: String,
    role: proposal::TextRole,
    width_bits: Option<u32>,
    type_scale_bits: u32,
    paragraph: std::rc::Rc<tekes_ui_text::Paragraph>,
}

#[derive(Debug)]
pub struct TextFieldContent {
    pub(crate) field: Field,
    pub(crate) view: FieldView,
    pub(crate) surface: TextSurface,
    #[cfg(feature = "syntax-highlighting")]
    code: Option<Box<code::CodeHighlight>>,
    field_presentation: crate::feedback_view::FieldPresentation,
    max_width: Option<f32>,
    /// Optional explicit reading intent; ordinary editor instances leave this None.
    pub reading: Option<ReadingController>,
    pub tab_policy: TextTabPolicy,
    pub submit_policy: TextSubmitPolicy,
    pub viewport: TextViewport,
    /// Hide visible form label/help layout for inline controls. Semantic field
    /// metadata and the original TextSurface chrome/editing remain available.
    pub show_metadata: bool,
    pub(super) clear: Button,
    clear_icon: Option<IconImage>,
    pub(super) clear_enabled: bool,
    pub(super) editor_frame: Rect,
    pub(super) clear_frame: Rect,
    pub(super) clear_clip: Option<Rect>,
    pub(super) clear_captured: bool,
    pub(super) clear_baseline: Option<TextEditBaseline>,
    pub(super) editor_captured: bool,
    pub(super) preserve_focus: bool,
    pub(super) placeholder: Option<String>,
    placeholder_cache: Option<CachedPlaceholder>,
    pub(super) ghost_text: Option<String>,
    pub(super) ghost_text_cache: Option<CachedPlaceholder>,
    last_activation: Option<FieldActivation>,
    inline_width_em: Option<f32>,
    text_reveal: Option<crate::TextRevealState>,
    pub(super) focused: bool,
    backing_scale: f32,
    pub(super) last_frame: Option<std::time::Duration>,
}

impl TextFieldContent {
    pub(super) fn field_focus_bounds(&self) -> Option<Rect> {
        (self.surface.presentation == TextSurfacePresentation::Field).then(|| {
            // A Fill viewport may be empty; decoration cannot create input space.
            if self.surface.outer.is_empty() {
                self.surface.outer
            } else {
                crate::extended::ControlFrame::new(self.surface.outer, None)
                    .focus_bounds(self.backing_scale)
            }
        })
    }

    pub(crate) fn has_focus(&self) -> bool {
        self.focused
    }

    pub fn new(label: impl Into<String>, value: &str) -> Self {
        let mut surface = TextSurface::new(value, false, false);
        surface.scroll.set_scrollbar_visibility(false, true);
        Self::from_surface(label, surface)
    }

    /// Multiline editable field backed by the shared `TextFieldContent` and `TextSurface` owner.
    pub fn multiline(label: impl Into<String>, value: &str) -> Self {
        let mut surface = TextSurface::new(value, true, false);
        surface.scroll.set_scrollbar_visibility(false, true);
        Self::from_surface(label, surface)
    }

    /// Construct a `TextFieldContent` owning an initially configured `TextSurface`.
    /// Prefer facade setters and `apply_external_value`/`replace_value` after mount.
    pub fn from_surface(label: impl Into<String>, surface: TextSurface) -> Self {
        let mut content = Self {
            field: Field {
                label: label.into(),
                ..Default::default()
            },
            view: FieldView::default(),
            surface,
            #[cfg(feature = "syntax-highlighting")]
            code: None,
            field_presentation: crate::feedback_view::FieldPresentation::default(),
            max_width: None,
            reading: None,
            tab_policy: TextTabPolicy::Navigate,
            submit_policy: TextSubmitPolicy::None,
            viewport: TextViewport::Form,
            show_metadata: true,
            clear: Button::new("×").with_accessible_name("Clear"),
            clear_icon: None,
            clear_enabled: true,
            editor_frame: Rect::default(),
            clear_frame: Rect::default(),
            clear_clip: None,
            clear_captured: false,
            clear_baseline: None,
            editor_captured: false,
            preserve_focus: false,
            placeholder: None,
            placeholder_cache: None,
            ghost_text: None,
            ghost_text_cache: None,
            last_activation: None,
            inline_width_em: None,
            text_reveal: None,
            focused: false,
            backing_scale: 1.,
            last_frame: None,
        };
        content.sync_clear();
        content
    }

    /// Highlight the existing editable text using a syntax name or extension.
    /// An empty or unknown language, a parser error, or a build without
    /// `syntax-highlighting` keeps the field's ordinary text rendering.
    /// This changes ink only, preserving typography, editing and wrapping.
    pub fn with_code_language(self, language: impl Into<String>) -> Self {
        #[cfg(feature = "syntax-highlighting")]
        {
            let mut field = self;
            field.code = code::CodeHighlight::new(language.into());
            field
        }
        #[cfg(not(feature = "syntax-highlighting"))]
        {
            let _ = language;
            self
        }
    }

    /// Show or hide the horizontal overflow indicator without changing text
    /// scrolling or insertion-point reveal. Vertical visibility is preserved.
    pub fn scrollbar(mut self, visible: bool) -> Self {
        let vertical = self.surface.scroll.scrollbar_requested(true);
        self.surface
            .scroll
            .set_scrollbar_visibility(visible, vertical);
        self
    }

    /// A single-line original editor for compact rows. Width follows body
    /// typography and the receiving allocation; editing/IME stay in TextSurface.
    pub fn inline(name: impl Into<String>, value: &str, width_em: f32) -> Self {
        let mut content = Self::new(name, value);
        content.show_metadata = false;
        content.inline_width_em = Some(if width_em.is_finite() {
            width_em.max(0.)
        } else {
            0.
        });
        content
    }

    /// Set or clear the optional em-based width cap applied to single-line inline fields.
    /// Pass `None` when a responsive parent container (such as `FieldActionRowContent`)
    /// owns the field's horizontal allocation.
    pub fn set_inline_width_em(&mut self, width_em: Option<f32>) {
        self.inline_width_em = width_em.map(|w| if w.is_finite() { w.max(0.) } else { 0. });
    }

    /// Selectable document text without a visible form label, help, input
    /// background or border. The parent supplies decoration and document scroll.
    /// Native text services, controlled updates and selection reuse this field.
    pub fn read_only_content(
        name: impl Into<String>,
        value: &str,
        role: proposal::TextRole,
    ) -> Self {
        let mut content = Self::new(name, value);
        content.surface = TextSurface::new(value, true, true);
        content.surface.presentation = TextSurfacePresentation::Content;
        content.surface.set_role(role);
        content
            .surface
            .scroll
            .set_scroll_policy(crate::ScrollPolicy::Disabled, crate::ScrollPolicy::Disabled);
        content.viewport = TextViewport::Grow {
            min: 0.,
            max: f32::MAX,
        };
        content
    }

    pub fn text(&self) -> &str {
        self.surface.input.text()
    }

    pub fn input(&self) -> &TextInput {
        &self.surface.input
    }

    pub fn surface(&self) -> &TextSurface {
        &self.surface
    }

    pub fn field(&self) -> &Field {
        &self.field
    }

    pub fn view(&self) -> &FieldView {
        &self.view
    }

    pub fn field_presentation(&self) -> crate::feedback_view::FieldPresentation {
        self.field_presentation
    }

    pub fn with_presentation(
        mut self,
        presentation: crate::feedback_view::FieldPresentation,
    ) -> Self {
        self.field_presentation = presentation;
        self
    }

    pub fn set_field_presentation(
        &mut self,
        presentation: crate::feedback_view::FieldPresentation,
    ) {
        self.field_presentation = presentation;
    }

    pub fn max_width(&self) -> Option<f32> {
        self.max_width
    }

    pub fn with_max_width(mut self, max_width: f32) -> Self {
        self.set_max_width(Some(max_width));
        self
    }

    pub fn set_max_width(&mut self, max_width: Option<f32>) {
        self.max_width = max_width.filter(|w| w.is_finite()).map(|w| w.max(0.));
    }

    pub fn surface_presentation(&self) -> TextSurfacePresentation {
        self.surface.presentation
    }

    pub fn with_surface_presentation(mut self, presentation: TextSurfacePresentation) -> Self {
        self.set_surface_presentation(presentation);
        self
    }

    pub fn set_surface_presentation(&mut self, presentation: TextSurfacePresentation) {
        self.surface.set_presentation(presentation);
        self.sync_clear();
    }

    /// Delegate focus ring rendering to an enclosing container (such as `PanelContent`)
    /// when this field uses `TextSurfacePresentation::Content`.
    pub fn with_delegate_focus_ring(mut self, delegate: bool) -> Self {
        self.set_delegate_focus_ring(delegate);
        self
    }

    pub fn set_delegate_focus_ring(&mut self, delegate: bool) {
        self.surface.set_delegate_focus_ring(delegate);
    }

    pub fn delegates_focus_ring(&self) -> bool {
        self.surface.delegates_focus_ring()
    }

    /// Opt in to arrival-based text reveal using a shared, cloneable state handle.
    /// Static text and editable inputs remain off by default. For restored history,
    /// call `state.set_baseline(text)` before rendering.
    pub fn with_text_reveal(mut self, state: crate::TextRevealState) -> Self {
        self.text_reveal = Some(state);
        self
    }

    /// Attach, replace, or disable arrival-based text reveal on this text field.
    pub fn set_text_reveal(&mut self, state: Option<crate::TextRevealState>) {
        self.text_reveal = state;
    }

    /// Read the currently attached arrival-reveal state handle, if any.
    pub fn text_reveal(&self) -> Option<&crate::TextRevealState> {
        self.text_reveal.as_ref()
    }

    /// Set an explicit corner radius for standalone `TextSurfacePresentation::Content` focus rings.
    pub fn with_content_focus_radius(mut self, radius: Option<f32>) -> Self {
        self.surface.set_content_focus_radius(radius);
        self
    }

    pub fn set_content_focus_radius(&mut self, radius: Option<f32>) {
        self.surface.set_content_focus_radius(radius);
    }

    /// Derive a concentric corner radius for standalone `Content` focus from an outer radius and inset.
    pub fn with_concentric_content_focus(mut self, outer_radius: f32, inset: f32) -> Self {
        self.surface
            .set_concentric_content_focus(outer_radius, inset);
        self
    }

    /// Set clearance (logical pt) around standalone `Content` focus rings.
    pub fn with_content_focus_clearance(mut self, clearance: f32) -> Self {
        self.surface.set_content_focus_clearance(clearance);
        self
    }

    pub fn alignment(&self) -> TextSurfaceAlignment {
        self.surface.alignment
    }

    pub fn with_alignment(mut self, alignment: TextSurfaceAlignment) -> Self {
        self.set_alignment(alignment);
        self
    }

    pub fn set_alignment(&mut self, alignment: TextSurfaceAlignment) {
        self.surface.set_alignment(alignment);
    }

    pub fn role(&self) -> proposal::TextRole {
        self.surface.role
    }

    pub fn with_role(mut self, role: proposal::TextRole) -> Self {
        self.set_role(role);
        self
    }

    pub fn set_role(&mut self, role: proposal::TextRole) {
        self.surface.set_role(role);
    }

    pub fn is_multiline(&self) -> bool {
        self.surface.input.multiline
    }

    pub fn is_read_only(&self) -> bool {
        self.surface.input.read_only
    }

    pub fn is_disabled(&self) -> bool {
        self.surface.input.disabled
    }

    pub fn wrap(&self) -> bool {
        self.surface.wrap
    }

    pub fn set_label(&mut self, label: impl Into<String>) {
        self.field.label = label.into();
    }

    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.field.help = help.into();
        self
    }

    pub fn set_help(&mut self, help: impl Into<String>) {
        self.field.help = help.into();
    }

    pub fn with_required(mut self, required: bool) -> Self {
        self.field.required = required;
        self
    }

    pub fn set_required(&mut self, required: bool) {
        self.field.required = required;
    }

    pub fn with_error(mut self, error: Option<String>) -> Self {
        self.set_error(error);
        self
    }

    pub fn with_viewport(mut self, viewport: TextViewport) -> Self {
        self.viewport = viewport;
        self
    }

    pub fn with_show_metadata(mut self, show_metadata: bool) -> Self {
        self.show_metadata = show_metadata;
        self
    }

    pub fn with_read_only(mut self, read_only: bool) -> Self {
        self.set_read_only(read_only);
        self
    }

    pub fn set_read_only(&mut self, read_only: bool) {
        self.surface.input.set_read_only(read_only);
        self.sync_clear();
    }

    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.set_disabled(disabled);
        self
    }

    pub fn set_disabled(&mut self, disabled: bool) {
        self.surface.input.set_disabled(disabled);
        self.sync_clear();
    }

    pub fn with_multiline(mut self, multiline: bool) -> Self {
        self.set_multiline(multiline);
        self
    }

    pub fn set_multiline(&mut self, multiline: bool) {
        self.surface.set_multiline(multiline);
        self.sync_clear();
    }

    pub fn set_wrap(&mut self, wrap: bool) {
        self.surface.set_wrap(wrap);
    }

    pub fn set_scroll_policy(
        &mut self,
        horizontal: crate::ScrollPolicy,
        vertical: crate::ScrollPolicy,
    ) {
        self.surface.scroll.set_scroll_policy(horizontal, vertical);
    }

    pub fn set_scrollbar_visibility(&mut self, horizontal: bool, vertical: bool) {
        self.surface
            .scroll
            .set_scrollbar_visibility(horizontal, vertical);
    }

    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.surface.scroll.set_reduced_motion(reduced);
    }

    pub fn scroll_by(&mut self, dx: f32, dy: f32) -> bool {
        self.surface.scroll.scroll_by(dx, dy)
    }

    pub fn reveal(&mut self) {
        self.surface.reveal();
    }

    pub fn select(&mut self, utf16: usize, extend: bool) {
        self.surface.input.select(utf16, extend);
    }

    pub fn select_all(&mut self) {
        self.surface.input.select_all();
    }

    pub fn select_range(&mut self, range: Range<usize>) -> bool {
        self.surface.input.select_range(range)
    }

    pub fn set_selection(&mut self, anchor: usize, caret: usize) {
        self.surface.input.set_selection(anchor, caret);
    }

    pub fn insert_text(&mut self, text: &str, replacement: Option<Range<usize>>) -> bool {
        let before_text = self.snapshot_ghost_before_edit();
        let changed = self.surface.input.insert(text, replacement);
        self.surface.clauses.clear();
        self.reconcile_ghost_after_edit(before_text);
        self.sync_clear();
        changed
    }

    pub fn append_text(&mut self, suffix: &str) {
        let before_text = self.snapshot_ghost_before_edit();
        self.surface.append_text(suffix);
        self.reconcile_ghost_after_edit(before_text);
        self.sync_clear();
    }

    pub fn undo(&mut self) -> bool {
        let before_text = self.snapshot_ghost_before_edit();
        let changed = self.surface.input.undo();
        self.reconcile_ghost_after_edit(before_text);
        self.sync_clear();
        changed
    }

    pub fn redo(&mut self) -> bool {
        let before_text = self.snapshot_ghost_before_edit();
        let changed = self.surface.input.redo();
        self.reconcile_ghost_after_edit(before_text);
        self.sync_clear();
        changed
    }

    pub fn set_marked_range(&mut self, range: Option<Range<usize>>) -> bool {
        let changed = self.surface.input.set_marked_range(range);
        if self.surface.input.marked.is_some() {
            self.ghost_text = None;
            self.ghost_text_cache = None;
        }
        changed
    }

    pub fn set_composition_preview(
        &mut self,
        text: &str,
        selected: Range<usize>,
        replacement: Option<Range<usize>>,
        clauses: Vec<Range<usize>>,
    ) -> bool {
        let changed = self.surface.input.preedit(text, selected, replacement);
        self.surface.clauses = clauses;
        if self.surface.input.marked.is_some() {
            self.ghost_text = None;
            self.ghost_text_cache = None;
        }
        changed
    }

    pub fn unmark(&mut self) {
        self.surface.input.unmark();
        self.surface.clauses.clear();
    }

    pub fn invalidate_text_layout(&mut self) {
        self.surface.invalidate_text_layout();
    }

    pub fn check_external_value(
        &self,
        expected: &TextEditBaseline,
        value: &DraftRevision,
        selection: ExternalSelection,
        undo: ExternalUndo,
    ) -> ExternalValueResult {
        self.surface
            .check_external_value(expected, value, selection, undo)
    }

    pub fn apply_external_value(
        &mut self,
        expected: &TextEditBaseline,
        value: &DraftRevision,
        selection: ExternalSelection,
        undo: ExternalUndo,
    ) -> ExternalValueResult {
        self.apply_external_and_sync(expected, value, selection, undo)
    }

    /// Synchronously replace this field's value while preserving presentation,
    /// alignment, metadata, and mount identity. Rejects active IME composition.
    pub fn replace_value(
        &mut self,
        value: impl Into<String>,
        selection: ExternalSelection,
        undo: ExternalUndo,
    ) -> ExternalValueResult {
        let baseline = self.surface.input.external_baseline();
        let current = self.surface.input.external_value();
        let identity = current.map_or_else(
            || "tekes-ui:TextFieldContent".into(),
            |current| current.identity.clone(),
        );
        let version = match current {
            Some(current) => match current.version.checked_add(1) {
                Some(version) => version,
                None => {
                    return ExternalValueResult::Conflict(crate::ExternalValueConflict::Revision);
                }
            },
            None => 1,
        };
        let revision = DraftRevision {
            identity,
            version,
            payload: value.into(),
        };
        self.apply_external_and_sync(&baseline, &revision, selection, undo)
    }

    pub fn set_reading_document(
        &mut self,
        key: impl Into<String>,
        revision: u64,
        text: &str,
    ) -> Result<crate::ReadingDocumentVersion, crate::ReadingUpdateError> {
        let reading = self.reading.get_or_insert_with(ReadingController::default);
        reading.set_document(&mut self.surface, key, revision, text)
    }

    pub fn update_reading_document(
        &mut self,
        expected: &crate::ReadingDocumentVersion,
        revision: u64,
        text: &str,
        mappings: &[crate::TextRangeMapping],
    ) -> Result<crate::ReadingUpdate, crate::ReadingUpdateError> {
        let reading = self
            .reading
            .as_mut()
            .ok_or(crate::ReadingUpdateError::WrongDocument)?;
        reading.update_document(&mut self.surface, expected, revision, text, mappings)
    }

    pub fn follow_latest(&mut self) -> bool {
        let Some(reading) = &mut self.reading else {
            return false;
        };
        reading.follow_latest(&mut self.surface);
        true
    }

    pub fn stop_following(&mut self) -> bool {
        let Some(reading) = &mut self.reading else {
            return false;
        };
        reading.stop_following(&mut self.surface);
        true
    }

    pub fn set_submit_policy(&mut self, policy: TextSubmitPolicy) {
        self.submit_policy = policy;
    }

    pub fn set_availability(&mut self, read_only: bool, disabled: bool) {
        self.surface.input.set_read_only(read_only);
        self.surface.input.set_disabled(disabled);
        self.sync_clear();
    }

    pub fn set_error(&mut self, error: Option<String>) {
        self.surface.error = error.is_some();
        self.field.error = error;
    }

    pub fn set_placeholder(&mut self, placeholder: Option<String>) {
        self.placeholder = placeholder;
        self.placeholder_cache = None;
    }

    /// Configure inline ghost-text completion shown after the end caret when focused.
    pub fn with_ghost_text(mut self, suggestion: impl Into<String>) -> Self {
        let suggestion = suggestion.into();
        self.ghost_text = (!suggestion.is_empty()).then_some(suggestion);
        self.ghost_text_cache = None;
        self
    }

    /// Update or clear the inline ghost-text suggestion. Empty strings normalize to `None`.
    pub fn set_ghost_text(&mut self, suggestion: Option<&str>) {
        self.ghost_text = suggestion.filter(|s| !s.is_empty()).map(str::to_owned);
        self.ghost_text_cache = None;
    }

    /// Return the raw configured ghost-text suggestion regardless of focus or caret state.
    pub fn ghost_text(&self) -> Option<&str> {
        self.ghost_text.as_deref()
    }

    /// Return the currently visible ghost-text suggestion when the editor is focused,
    /// editable, not composing IME text, has no selection, and the caret is at the end.
    pub fn active_ghost_text(&self) -> Option<&str> {
        let ghost = self.ghost_text.as_deref()?;
        (!ghost.is_empty()
            && self.focused
            && !self.surface.input.disabled
            && !self.surface.input.read_only
            && self.surface.input.marked.is_none()
            && self.surface.input.selection().is_empty()
            && self.surface.input.caret == self.surface.input.len())
        .then_some(ghost)
    }

    /// Accept the full active ghost-text suggestion into the field's undoable text input.
    pub fn accept_ghost_text(&mut self) -> bool {
        let Some(suggestion) = self.active_ghost_text().map(str::to_owned) else {
            return false;
        };
        let changed = self.surface.input.insert(&suggestion, None);
        self.ghost_text = None;
        self.ghost_text_cache = None;
        self.surface.clauses.clear();
        self.surface.reveal();
        self.sync_clear();
        changed
    }

    /// Accept leading whitespace plus the next word/punctuation run from active ghost text.
    pub fn accept_ghost_word(&mut self) -> bool {
        let Some(suggestion) = self.active_ghost_text().map(str::to_owned) else {
            return false;
        };
        let end = next_ghost_word_end(&suggestion);
        let accepted = &suggestion[..end];
        if accepted.is_empty() {
            return false;
        }
        let changed = self.surface.input.insert(accepted, None);
        let rest = &suggestion[end..];
        self.ghost_text = (!rest.is_empty()).then(|| rest.to_owned());
        self.ghost_text_cache = None;
        self.surface.clauses.clear();
        self.surface.reveal();
        self.sync_clear();
        changed
    }

    /// Dismiss any configured ghost-text suggestion without modifying field text.
    pub fn dismiss_ghost_text(&mut self) -> bool {
        let dismissed = self.ghost_text.take().is_some();
        if dismissed {
            self.ghost_text_cache = None;
        }
        dismissed
    }

    pub(super) fn snapshot_ghost_before_edit(&self) -> Option<String> {
        (self.ghost_text.is_some() && self.surface.input.marked.is_none())
            .then(|| self.text().to_owned())
    }

    pub(super) fn reconcile_ghost_after_edit(&mut self, before_text: Option<String>) {
        if self.surface.input.marked.is_some() {
            self.ghost_text = None;
            self.ghost_text_cache = None;
            return;
        }
        let Some(before_text) = before_text else {
            return;
        };
        let after_text = self.text();
        if after_text == before_text {
            return;
        }
        let next = self.ghost_text.as_deref().and_then(|ghost| {
            let typed = after_text.strip_prefix(&before_text)?;
            let rest = ghost.strip_prefix(typed)?;
            (!rest.is_empty()).then(|| rest.to_owned())
        });
        self.ghost_text = next;
        self.ghost_text_cache = None;
    }

    pub fn set_clear_label(&mut self, label: impl Into<String>) -> Result<(), CompositionError> {
        let label = label.into();
        if label.trim().is_empty() {
            return Err(CompositionError::EmptyAccessibleName);
        }
        self.clear.set_accessible_name(Some(label));
        Ok(())
    }

    /// Enable the built-in trailing Clear action. Enabled by default for
    /// nonempty single-line fields; multiline/document content never show it.
    pub fn clear_button(mut self, enabled: bool) -> Self {
        self.clear_enabled = enabled;
        self
    }

    pub(super) fn apply_external_and_sync(
        &mut self,
        expected: &TextEditBaseline,
        value: &DraftRevision,
        selection: ExternalSelection,
        undo: ExternalUndo,
    ) -> ExternalValueResult {
        let before_text = self.snapshot_ghost_before_edit();
        let result = self
            .surface
            .apply_external_value(expected, value, selection, undo);
        if matches!(result, ExternalValueResult::Applied { .. }) {
            // A newly authorized publication invalidates a clear press over the
            // previous document. Original Surface owns editor/navigation cleanup.
            self.reconcile_ghost_after_edit(before_text);
            self.clear.button.cancel();
            self.clear_captured = false;
            self.sync_clear();
        }
        result
    }

    pub(super) fn editable(&self) -> bool {
        !self.surface.input.read_only
            && !self.surface.input.disabled
            && self.surface.input.marked.is_none()
    }

    fn can_clear(&self) -> bool {
        self.clear_visible() && self.editable()
    }

    fn clear_visible(&self) -> bool {
        self.clear_enabled
            && !self.surface.input.multiline
            && self.surface.presentation == TextSurfacePresentation::Field
            && !self.text().is_empty()
    }

    pub(super) fn clear_hit(&self, point: Point) -> bool {
        self.clear_clip.is_some_and(|clip| clip.contains(point)) && self.clear_visible()
    }

    pub(super) fn recognizes_clear(&self, owned: &action_preparation::OwnedActionRequest) -> bool {
        match owned {
            action_preparation::OwnedActionRequest::Pointer(event) => {
                let routed = event.routing_event();
                match routed.as_ref() {
                    ContentEvent::PointerDown(point) => {
                        !matches!(event, ContentEvent::Pointer(pointer) if !pointer.is_primary())
                            && (self.clear_captured
                                || !self.editor_captured && self.clear_hit(*point))
                    }
                    _ => false,
                }
            }
            action_preparation::OwnedActionRequest::Accessibility(
                Some(0),
                AccessibilityAction::Press,
            ) => self.clear_clip.is_some(),
            _ => false,
        }
    }

    pub(super) fn last_activation(&self) -> Option<&FieldActivation> {
        self.last_activation.as_ref()
    }

    fn sync_clear(&mut self) {
        self.clear.button.state.disabled = !self.can_clear();
        // Public TextField consumers can publish directly through the original
        // Surface while a Clear press is held. That press must not clear the
        // replacement draft on release.
        let replaced = self
            .clear_baseline
            .as_ref()
            .is_some_and(|baseline| *baseline != self.surface.input.external_baseline());
        if self.clear.button.state.disabled || replaced {
            self.clear.button.cancel();
            self.clear_captured = false;
            self.clear_baseline = None;
        }
    }

    pub(super) fn begin_delivery(&mut self) {
        self.last_activation = None;
        self.preserve_focus = false;
        self.sync_clear();
    }

    pub(super) fn accept_activation(&mut self, kind: FieldActivationKind) -> ContentResponse {
        if !self.editable() || (kind == FieldActivationKind::Clear && self.text().is_empty()) {
            return ContentResponse::default();
        }
        let activation = FieldActivation {
            kind,
            text: self.text().to_owned(),
            binding: ContentTextInput::local_binding(&self.surface),
        };
        let changed = if kind == FieldActivationKind::Clear {
            let len = self.input().len();
            let changed = self.surface.input.insert("", Some(0..len));
            self.ghost_text = None;
            self.ghost_text_cache = None;
            self.surface.clauses.clear();
            self.surface.reveal();
            self.sync_clear();
            changed
        } else {
            false
        };
        self.last_activation = Some(activation);
        ContentResponse {
            activated: true,
            ..ContentResponse::consumed(changed)
        }
    }

    pub(super) fn clear_for_dismiss(&mut self) -> bool {
        if self.text().is_empty() {
            return false;
        }
        let len = self.input().len();
        let changed = self.surface.input.insert("", Some(0..len));
        self.ghost_text = None;
        self.ghost_text_cache = None;
        self.surface.clauses.clear();
        self.surface.reveal();
        self.sync_clear();
        changed
    }

    fn finish_editor(&mut self, mut response: ContentResponse) -> ContentResponse {
        if response.activated {
            let accepted = self.accept_activation(FieldActivationKind::Submit);
            response.activated = accepted.activated;
        }
        self.sync_clear();
        response
    }

    fn cancel_gesture(&mut self) -> bool {
        let before = self.clear.button.state;
        self.clear.set_focus(false, false);
        self.clear_captured = false;
        self.clear_baseline = None;
        self.editor_captured = false;
        self.preserve_focus = false;
        self.last_frame = None;
        before != self.clear.button.state
    }

    pub(super) fn advance_scroll_animation(&mut self, t: &mut dyn ButtonTextRenderer) {
        if let Some(m) = t.motion_context() {
            self.surface.scroll.set_reduced_motion(m.reduced_motion);
            if self.surface.scroll.needs_animation()
                && let Some(previous) = self.last_frame
            {
                self.surface
                    .scroll
                    .tick(m.now.saturating_sub(previous).as_secs_f32());
            }
            self.last_frame = self.surface.scroll.needs_animation().then_some(m.now);
            if self.surface.scroll.needs_animation() {
                t.request_animation_frame();
            }
        } else {
            self.last_frame = None;
        }
    }

    pub(super) fn decide_prepared_action(
        &self,
        request: &action_preparation::OwnedActionRequest,
    ) -> Option<PreparedTextFieldAction> {
        match request {
            action_preparation::OwnedActionRequest::Pointer(event) => {
                let routed = event.routing_event();
                let ContentEvent::PointerDown(point) = routed.as_ref() else {
                    return None;
                };
                if matches!(event, ContentEvent::Pointer(pointer) if !pointer.is_primary()) {
                    return None;
                }
                let clear = self.clear_captured || !self.editor_captured && self.clear_hit(*point);
                if clear {
                    if !self.can_clear() {
                        return None;
                    }
                    let button = self.clear.button.prepare_content_down(
                        *point,
                        self.clear.pointer_activation_phase == ButtonActivationPhase::Press,
                    );
                    let response = ContentResponse {
                        consumed: button.consumed,
                        changed: button.consumed,
                        capture_pointer: button.consumed,
                        activated: button.activated,
                        ..Default::default()
                    };
                    Some(PreparedTextFieldAction {
                        effect: PreparedTextFieldEffect::ClearPointer(button),
                        response,
                        focus: PreparedActionFocus::Preserve,
                        focus_rect: None,
                    })
                } else {
                    let decision = self.decide_action(request)?;
                    let response = decision.response;
                    let focus = if response.consumed {
                        PreparedActionFocus::Owner
                    } else {
                        PreparedActionFocus::None
                    };
                    let focus_rect =
                        action_preparation::OriginalActionDecision::focus_rect(&decision);
                    Some(PreparedTextFieldAction {
                        effect: PreparedTextFieldEffect::Editor(decision),
                        response,
                        focus,
                        focus_rect,
                    })
                }
            }
            action_preparation::OwnedActionRequest::Accessibility(
                Some(0),
                AccessibilityAction::Press,
            ) if self.clear_clip.is_some() => {
                if !self.can_clear() || !self.clear.focusable() {
                    return None;
                }
                let button = self.clear.button.prepare_accessibility_press();
                if !button.activated || self.clear.activations.checked_add(1).is_none() {
                    return None;
                }
                let input = &self.surface.input;
                let insert = input.prepare_insert("", Some(0..input.len()))?;
                let activation = FieldActivation {
                    kind: FieldActivationKind::Clear,
                    text: self.text().to_owned(),
                    binding: ContentTextInput::local_binding(&self.surface),
                };
                Some(PreparedTextFieldAction {
                    effect: PreparedTextFieldEffect::ClearAccessibility {
                        button,
                        insert,
                        activation,
                        activations: self.clear.activations,
                    },
                    response: ContentResponse {
                        activated: true,
                        ..ContentResponse::consumed(true)
                    },
                    focus: PreparedActionFocus::Preserve,
                    focus_rect: None,
                })
            }
            action_preparation::OwnedActionRequest::Accessibility(_, _) => {
                let decision = self.decide_action(request)?;
                let response = decision.response;
                let focus = if response.consumed {
                    PreparedActionFocus::Owner
                } else {
                    PreparedActionFocus::None
                };
                let focus_rect = action_preparation::OriginalActionDecision::focus_rect(&decision);
                Some(PreparedTextFieldAction {
                    effect: PreparedTextFieldEffect::Editor(decision),
                    response,
                    focus,
                    focus_rect,
                })
            }
        }
    }

    pub(super) fn apply_prepared_action(&mut self, decision: PreparedTextFieldAction) {
        match decision.effect {
            PreparedTextFieldEffect::Editor(editor) => {
                self.begin_delivery();
                if decision.response.capture_pointer {
                    self.editor_captured = true;
                }
                self.apply_action(editor);
                self.sync_clear();
            }
            PreparedTextFieldEffect::ClearPointer(button) => {
                self.begin_delivery();
                self.preserve_focus = true;
                self.clear.button.apply_content_action(button);
                self.clear_captured = decision.response.capture_pointer;
                self.clear_baseline = self
                    .clear_captured
                    .then(|| self.surface.input.external_baseline());
            }
            PreparedTextFieldEffect::ClearAccessibility {
                button,
                insert,
                activation,
                activations,
            } => {
                debug_assert_eq!(self.clear.activations, activations);
                self.begin_delivery();
                self.clear.button.apply_content_action(button);
                self.clear.activations = activations + 1;
                self.surface.input.apply_insert(insert);
                self.ghost_text = None;
                self.ghost_text_cache = None;
                self.surface.clauses.clear();
                self.surface.reveal();
                self.sync_clear();
                self.last_activation = Some(activation);
            }
        }
    }

    fn viewport_height(
        &self,
        t: &mut dyn ButtonTextRenderer,
        frame: Rect,
        metadata: f32,
        minimum: f32,
    ) -> f32 {
        let sane = |n: f32| if n.is_finite() { n.max(0.) } else { 0. };
        match self.viewport {
            TextViewport::Form => minimum,
            TextViewport::Fixed(height) => sane(height).max(minimum),
            TextViewport::Fill => (sane(frame.size.height) - metadata).max(0.),
            TextViewport::Grow { min, max } => {
                let min = sane(min).max(minimum);
                let max = sane(max).max(min);
                let scale = t.backing_scale();
                let height = if let Some(host) = t.text_surface_host() {
                    let role = self.surface.role;
                    self.surface.measured_outer_height(
                        frame.size.width,
                        scale,
                        host.type_scale(),
                        |s, w| host.shape_surface(s, role, w),
                    )
                } else {
                    minimum
                };
                height.clamp(min, max)
            }
        }
    }

    fn effective_field_presentation(
        &self,
        t: &mut dyn ButtonTextRenderer,
    ) -> crate::feedback_view::FieldPresentation {
        let mut presentation = self.field_presentation;
        if self.surface.input.multiline {
            let type_scale = t.text_surface_host().map_or(1., |host| host.type_scale());
            presentation.slot_min_height = presentation
                .slot_min_height
                .max(self.surface.minimum_outer_height(type_scale));
        }
        presentation
    }

    fn effective_width(&self, t: &mut dyn ButtonTextRenderer, width: f32) -> f32 {
        let mut width = if width.is_finite() { width.max(0.) } else { 0. };
        if let Some(em) = self.inline_width_em {
            width = width.min((t.resolved_font_size(proposal::TextRole::UiBody) * em).max(0.));
        }
        if let Some(max_width) = self.max_width {
            width = width.min(max_width);
        }
        width
    }

    pub(super) fn effective_frame(&self, t: &mut dyn ButtonTextRenderer, f: Rect) -> Rect {
        Rect::new(
            f.origin.x,
            f.origin.y,
            self.effective_width(t, f.size.width),
            f.size.height,
        )
    }

    pub(super) fn field_layout(
        &mut self,
        t: &mut dyn ButtonTextRenderer,
        f: Rect,
        c: Rect,
    ) -> crate::feedback_view::FieldLayout {
        let f = self.effective_frame(t, f);
        if !self.show_metadata || self.surface.presentation == TextSurfacePresentation::Content {
            let type_scale = t.text_surface_host().map_or(1., |host| host.type_scale());
            let minimum = self.surface.minimum_outer_height(type_scale);
            let height = self.viewport_height(t, f, 0., minimum);
            return crate::feedback_view::FieldLayout {
                frame: f,
                slot: Rect::new(f.min_x(), f.min_y(), f.size.width, height),
                visible: f.intersection(&c),
                ..Default::default()
            };
        }
        let mut presentation = self.effective_field_presentation(t);
        if self.viewport != TextViewport::Form {
            let base = FieldView::default().measure_with_presentation(
                &mut TextAdapter(t),
                &self.field,
                f,
                Some(c),
                proposal::TextRole::UiBody,
                presentation,
            );
            let metadata = base.slot.min_y() - f.min_y() + base.message.max_y() - base.slot.max_y();
            let minimum = presentation.slot_min_height.max(base.slot.size.height);
            let height = self.viewport_height(t, f, metadata, minimum);
            presentation.slot_height = Some(height);
        }
        self.view.measure_with_presentation(
            &mut TextAdapter(t),
            &self.field,
            f,
            Some(c),
            proposal::TextRole::UiBody,
            presentation,
        )
    }

    #[cfg(feature = "inspection")]
    pub(super) fn editor_inspection_properties(&self) -> Option<Vec<InspectionProperty>> {
        Some(vec![
            InspectionProperty::new("component", "TextFieldContent"),
            InspectionProperty::new("label", &self.field.label),
            InspectionProperty::new("text", &self.surface.input.text),
            InspectionProperty::new(
                "selection_utf16",
                format!("{:?}", self.surface.input.selection()),
            ),
            InspectionProperty::new("marked_utf16", format!("{:?}", self.surface.input.marked)),
            InspectionProperty::new("read_only", self.surface.input.read_only),
            InspectionProperty::new("disabled", self.surface.input.disabled),
            InspectionProperty::new("focus_visible", self.surface.focus_visible),
            InspectionProperty::new("viewport", format!("{:?}", self.viewport)),
            InspectionProperty::new("show_metadata", self.show_metadata),
        ])
    }

    pub(super) fn editor_key_event(&mut self, key: &ContentKeyEvent) -> ContentResponse {
        self.keyboard(key, true)
    }

    pub(super) fn editor_accessibility_action(
        &mut self,
        part: Option<usize>,
        action: &AccessibilityAction,
    ) -> ContentResponse {
        if part.is_some() || self.surface.input.disabled || self.surface.input.marked.is_some() {
            return ContentResponse::default();
        }
        if matches!(action, AccessibilityAction::SetSelection(_)) {
            let request =
                action_preparation::OwnedActionRequest::Accessibility(part, action.clone());
            let Some(decision) = self.decide_action(&request) else {
                return ContentResponse::default();
            };
            let response = decision.response;
            self.apply_action(decision);
            return response;
        }
        if self.surface.input.read_only {
            return ContentResponse::default();
        }
        if let AccessibilityAction::ReplaceSelectedText(value) = action {
            let before_text = self.snapshot_ghost_before_edit();
            let changed = self.surface.input.insert(value, None);
            self.surface.clauses.clear();
            self.reconcile_ghost_after_edit(before_text);
            if changed {
                self.surface.reveal();
            }
            return ContentResponse::consumed(changed);
        }
        if let AccessibilityAction::SetValue(value) = action {
            let before_text = self.snapshot_ghost_before_edit();
            let len = self.surface.input.len();
            let changed = self.surface.input.insert(value, Some(0..len));
            self.surface.clauses.clear();
            self.reconcile_ghost_after_edit(before_text);
            if changed {
                self.surface.reveal();
            }
            return ContentResponse::consumed(changed);
        }
        ContentResponse::default()
    }

    pub(super) fn editor_requires_text_services(&self) -> bool {
        true
    }

    pub(super) fn editor_text_surface(&self) -> Option<&TextSurface> {
        Some(&self.surface)
    }

    pub(super) fn editor_measure(
        &mut self,
        t: &mut dyn ButtonTextRenderer,
        a: Size,
    ) -> MeasuredChild {
        let width = self.effective_width(t, a.width);
        let l = self.field_layout(
            t,
            Rect::new(0., 0., width, a.height),
            Rect::new(0., 0., width, a.height),
        );
        MeasuredChild::new(Size::new(width, l.slot.max_y().max(l.message.max_y())))
    }

    pub(super) fn editor_arrange(&mut self, t: &mut dyn ButtonTextRenderer, f: Rect, c: Rect) {
        self.advance_scroll_animation(t);
        let l = self.field_layout(t, f, c);
        self.surface.error = self.field.error.is_some();
        self.layout_surface(t, l.slot, c);
    }

    pub(super) fn editor_prepare_text_input(
        &mut self,
        t: &mut dyn ButtonTextRenderer,
        _: Rect,
        clip: Rect,
    ) {
        if !self.surface.outer.is_empty() {
            self.layout_surface(t, self.surface.outer, clip);
        }
    }

    pub(super) fn editor_paint(
        &mut self,
        s: &mut Scene,
        t: &mut dyn ButtonTextRenderer,
        f: Rect,
        c: Rect,
        theme: ContentTheme,
    ) {
        let f = self.effective_frame(t, f);
        // Arrangement owns the exact viewport. Paint must not shape/resize a
        // second time or derive a different slot from an unrelated height.
        if self.show_metadata && self.surface.presentation == TextSurfacePresentation::Field {
            let mut presentation = self.effective_field_presentation(t);
            if self.viewport != TextViewport::Form {
                presentation.slot_height = Some(self.surface.outer.size.height);
            }
            let _ = self.view.set_surface(theme.surface());
            self.view.render_with_presentation(
                s,
                &mut TextAdapter(t),
                &self.field,
                f,
                Some(c),
                theme.palette,
                proposal::TextRole::UiBody,
                presentation,
            );
        }
        let reveal_frame = self.text_reveal.as_ref().map(|state| {
            let frame = state.sync_and_sample(
                self.surface.input.text(),
                t.motion_context(),
                t.animation_frames_allowed(),
            );
            if frame.needs_frame() {
                t.request_animation_frame();
            }
            frame
        });
        let active_reveal = reveal_frame.as_ref().filter(|frame| !frame.is_settled());
        #[cfg(feature = "syntax-highlighting")]
        if let Some(code) = &self.code
            && let Some(mut renderer) =
                code.renderer(t, &self.surface, theme.palette, active_reveal)
        {
            let caret_visible = renderer.caret_visible;
            self.surface.draw(
                &mut renderer,
                s,
                theme.palette,
                self.has_focus(),
                caret_visible,
            );
            return;
        }
        if let Some(host) = t.text_surface_host() {
            let caret_visible = host.caret_visible();
            if let Some(reveal) = active_reveal {
                let mut revealed = text_reveal::RevealSurfaceRenderer::new(host, reveal);
                self.surface.draw(
                    &mut revealed,
                    s,
                    theme.palette,
                    self.has_focus(),
                    caret_visible,
                );
            } else {
                self.surface
                    .draw(host, s, theme.palette, self.has_focus(), caret_visible);
            }
        }
    }

    pub(super) fn editor_focusable(&self) -> bool {
        !self.surface.input.disabled
    }

    pub(super) fn editor_set_focus(&mut self, f: bool, visible: bool) {
        self.surface.focus_visible = f && visible;
        if self.focused && !f {
            self.surface.break_kill_sequence();
            // Blur finalizes the visible draft using the existing TextInput
            // transaction; only explicit cancellation restores preedit text.
            self.surface.input.unmark();
            self.surface.clauses.clear();
        }
        self.focused = f;
        if !f {
            self.surface.cancel_interaction();
        }
    }

    pub(super) fn editor_composing(&self) -> bool {
        self.surface.input.marked.is_some()
    }

    pub(super) fn editor_semantics(&self) -> ContentSemantics {
        let mut s = ContentSemantics::new(ContentRole::TextInput, &self.field.label);
        s.value = Some(self.surface.input.text.clone());
        s.disabled = self.surface.input.disabled;
        s.invalid = self.field.error.is_some();
        s.required = self.field.required;
        let base_description =
            (!self.field.message().is_empty()).then(|| self.field.message().to_owned());
        s.description = match (base_description, self.active_ghost_text()) {
            (Some(help), Some(ghost)) => Some(format!("{help} — Suggestion: {ghost}")),
            (None, Some(ghost)) => Some(format!("Suggestion: {ghost}")),
            (base, None) => base,
        };
        s
    }

    pub(super) fn editor_event(&mut self, e: &ContentEvent) -> ContentResponse {
        self.input_event(e, None)
    }

    pub(super) fn editor_pointer_event(&mut self, pointer: &PointerEvent) -> ContentResponse {
        if !pointer.is_primary() {
            return ContentResponse::default();
        }
        self.input_event(&pointer.routing_event(), Some(pointer))
    }

    fn layout_surface(&mut self, t: &mut dyn ButtonTextRenderer, slot: Rect, c: Rect) {
        self.surface.center_when_shorter = matches!(self.viewport, TextViewport::Grow { .. });
        let scale = t.backing_scale();
        if let Some(host) = t.text_surface_host() {
            let type_scale = host.type_scale();
            let role = self.surface.role;
            // Compare before layout replaces the surface's existing shaped text.
            #[cfg(feature = "syntax-highlighting")]
            let changed = self.code.is_some() && self.surface.shaped() != self.surface.text();
            if let Some(reading) = &mut self.reading {
                reading.layout_with(
                    &mut self.surface,
                    slot,
                    Some(c),
                    scale,
                    type_scale,
                    |s, w| host.shape_surface(s, role, w),
                );
            } else {
                self.surface
                    .layout_with(slot, Some(c), scale, type_scale, |s, w| {
                        host.shape_surface(s, role, w)
                    });
            }
            #[cfg(feature = "syntax-highlighting")]
            if let Some(code) = &mut self.code {
                code.prepare(&self.surface, changed);
            }
            // Keep focus coverage on the same arranged surface and actual scale.
            self.backing_scale = scale;
        }
    }

    fn keyboard(&mut self, key: &ContentKeyEvent, allow_submit: bool) -> ContentResponse {
        if !key.down || self.surface.input.disabled {
            return ContentResponse::default();
        }
        let mut result = ContentResponse::default();
        let modifiers = key.modifiers;
        let plain = !modifiers.command && !modifiers.alt && !modifiers.control;
        if self.active_ghost_text().is_some() {
            match key.key {
                Some(ControlKey::Tab { reverse: false }) if plain && !modifiers.shift => {
                    let changed = self.accept_ghost_text();
                    return ContentResponse::consumed(changed);
                }
                Some(ControlKey::Right) if plain && !modifiers.shift => {
                    let changed = self.accept_ghost_text();
                    return ContentResponse::consumed(changed);
                }
                Some(ControlKey::Right)
                    if modifiers.alt
                        && !modifiers.shift
                        && !modifiers.command
                        && !modifiers.control =>
                {
                    let changed = self.accept_ghost_word();
                    return ContentResponse::consumed(changed);
                }
                Some(ControlKey::Escape) if plain && !modifiers.shift => {
                    let changed = self.dismiss_ghost_text();
                    return ContentResponse::consumed(changed);
                }
                _ => {}
            }
        }
        match key.key {
            Some(ControlKey::Enter) => {
                if self.surface.input.marked.is_some() {
                    // The input method owns an unresolved raw Enter. The host
                    // composition barrier already isolates overlays/navigation.
                    return ContentResponse::default();
                }
                if self.surface.input.read_only {
                    return ContentResponse::consumed(false);
                }
                let submit = allow_submit
                    && !modifiers.shift
                    && !modifiers.alt
                    && !modifiers.control
                    && match self.submit_policy {
                        TextSubmitPolicy::None => false,
                        TextSubmitPolicy::Enter => !modifiers.command,
                        TextSubmitPolicy::CommandEnter => modifiers.command,
                    };
                if submit {
                    return ContentResponse {
                        activated: !key.repeat,
                        ..ContentResponse::consumed(false)
                    };
                }
                let before_text = self.snapshot_ghost_before_edit();
                let changed = plain
                    && self
                        .surface
                        .command(TextEditCommand::InsertNewline)
                        .unwrap_or(false);
                self.reconcile_ghost_after_edit(before_text);
                result = ContentResponse::consumed(changed);
            }
            Some(ControlKey::Tab { reverse })
                if self.tab_policy == TextTabPolicy::Insert
                    && self.surface.input.multiline
                    && plain =>
            {
                let before_text = self.snapshot_ghost_before_edit();
                let changed = !reverse
                    && !self.surface.input.read_only
                    && self.surface.input.marked.is_none()
                    && self.surface.input.insert("\t", None);
                self.reconcile_ghost_after_edit(before_text);
                result = ContentResponse::consumed(changed);
            }
            Some(ControlKey::Left | ControlKey::Right | ControlKey::Up | ControlKey::Down) => {
                if self.surface.input.marked.is_some() {
                    return ContentResponse::default();
                }
                if let Some(reading) = &mut self.reading {
                    reading.stop_following(&mut self.surface);
                }
                if matches!(key.key, Some(ControlKey::Up | ControlKey::Down))
                    && modifiers.alt
                    && !modifiers.command
                    && !modifiers.control
                {
                    let up = matches!(key.key, Some(ControlKey::Up));
                    let changed = if modifiers.shift {
                        let cmd = if up {
                            TextEditCommand::MoveParagraphBackwardAndModifySelection
                        } else {
                            TextEditCommand::MoveParagraphForwardAndModifySelection
                        };
                        self.surface.command(cmd).unwrap_or(false)
                    } else {
                        let step = if up {
                            TextEditCommand::MoveLeft
                        } else {
                            TextEditCommand::MoveRight
                        };
                        let boundary = if up {
                            TextEditCommand::MoveToBeginningOfParagraph
                        } else {
                            TextEditCommand::MoveToEndOfParagraph
                        };
                        let c1 = self.surface.command(step).unwrap_or(false);
                        let c2 = self.surface.command(boundary).unwrap_or(false);
                        c1 || c2
                    };
                    result = ContentResponse::consumed(changed);
                } else {
                    let command = match key.key {
                        Some(ControlKey::Left) if modifiers.command => {
                            TextEditCommand::MoveToBeginningOfLine
                        }
                        Some(ControlKey::Right) if modifiers.command => {
                            TextEditCommand::MoveToEndOfLine
                        }
                        Some(ControlKey::Left) if modifiers.alt => TextEditCommand::MoveWordLeft,
                        Some(ControlKey::Right) if modifiers.alt => TextEditCommand::MoveWordRight,
                        Some(ControlKey::Left) => TextEditCommand::MoveLeft,
                        Some(ControlKey::Right) => TextEditCommand::MoveRight,
                        Some(ControlKey::Up) if modifiers.command => {
                            TextEditCommand::MoveToBeginningOfDocument
                        }
                        Some(ControlKey::Down) if modifiers.command => {
                            TextEditCommand::MoveToEndOfDocument
                        }
                        Some(ControlKey::Up | ControlKey::Down) if modifiers.control => {
                            return ContentResponse::default();
                        }
                        Some(ControlKey::Up) => TextEditCommand::MoveUp,
                        Some(ControlKey::Down) => TextEditCommand::MoveDown,
                        _ => unreachable!(),
                    };
                    let changed = self
                        .surface
                        .command(command.with_extend_selection(modifiers.shift));
                    result = ContentResponse {
                        consumed: changed.is_some(),
                        changed: changed.unwrap_or(false),
                        ..Default::default()
                    };
                }
            }
            Some(ControlKey::Home | ControlKey::End) => {
                if self.surface.input.marked.is_some() {
                    return ContentResponse::default();
                }
                if let Some(reading) = &mut self.reading {
                    reading.stop_following(&mut self.surface);
                }
                let is_home = matches!(key.key, Some(ControlKey::Home));
                let command = if !modifiers.shift
                    && !modifiers.command
                    && !modifiers.alt
                    && !modifiers.control
                {
                    if is_home {
                        TextEditCommand::ScrollToBeginningOfDocument
                    } else {
                        TextEditCommand::ScrollToEndOfDocument
                    }
                } else {
                    let base = if is_home {
                        TextEditCommand::MoveToBeginningOfDocument
                    } else {
                        TextEditCommand::MoveToEndOfDocument
                    };
                    base.with_extend_selection(modifiers.shift)
                };
                let changed = self.surface.command(command);
                result = ContentResponse {
                    consumed: changed.is_some(),
                    changed: changed.unwrap_or(false),
                    ..Default::default()
                };
            }
            Some(ControlKey::Tab { .. }) => {}
            Some(control) => {
                return self.input_event(
                    &ContentEvent::Key {
                        key: control,
                        down: key.down,
                    },
                    None,
                );
            }
            None => {
                if self.surface.input.marked.is_some() {
                    return ContentResponse::default();
                }
                let command = match key.native_code {
                    51 if modifiers.command && !modifiers.alt && !modifiers.control => {
                        Some(TextEditCommand::DeleteToBeginningOfLine)
                    }
                    51 if modifiers.alt && !modifiers.command && !modifiers.control => {
                        Some(TextEditCommand::DeleteWordBackward)
                    }
                    51 if !modifiers.command && !modifiers.control => {
                        Some(TextEditCommand::DeleteBackward)
                    }
                    117 if modifiers.command && !modifiers.alt && !modifiers.control => {
                        Some(TextEditCommand::DeleteToEndOfLine)
                    }
                    117 if modifiers.alt && !modifiers.command && !modifiers.control => {
                        Some(TextEditCommand::DeleteWordForward)
                    }
                    117 if !modifiers.command && !modifiers.control => {
                        Some(TextEditCommand::DeleteForward)
                    }
                    116 if !modifiers.alt && !modifiers.control => {
                        Some(TextEditCommand::PageUp.with_extend_selection(modifiers.shift))
                    }
                    121 if !modifiers.alt && !modifiers.control => {
                        Some(TextEditCommand::PageDown.with_extend_selection(modifiers.shift))
                    }
                    _ if modifiers.control && !modifiers.command && !modifiers.alt => match key
                        .characters_ignoring_modifiers
                        .to_ascii_lowercase()
                        .as_str()
                    {
                        "a" => Some(
                            TextEditCommand::MoveToBeginningOfParagraph
                                .with_extend_selection(modifiers.shift),
                        ),
                        "e" => Some(
                            TextEditCommand::MoveToEndOfParagraph
                                .with_extend_selection(modifiers.shift),
                        ),
                        "b" => {
                            Some(TextEditCommand::MoveLeft.with_extend_selection(modifiers.shift))
                        }
                        "f" => {
                            Some(TextEditCommand::MoveRight.with_extend_selection(modifiers.shift))
                        }
                        "p" => Some(TextEditCommand::MoveUp.with_extend_selection(modifiers.shift)),
                        "n" => {
                            Some(TextEditCommand::MoveDown.with_extend_selection(modifiers.shift))
                        }
                        "h" => Some(TextEditCommand::DeleteBackward),
                        "d" => Some(TextEditCommand::DeleteForward),
                        "k" => Some(TextEditCommand::DeleteToEndOfParagraph),
                        "t" => Some(TextEditCommand::Transpose),
                        "y" => Some(TextEditCommand::Yank),
                        "l" => Some(TextEditCommand::CenterSelectionInVisibleArea),
                        "o" => {
                            let before_text = self.snapshot_ghost_before_edit();
                            let c1 = self
                                .surface
                                .command(TextEditCommand::InsertNewlineIgnoringFieldEditor)
                                .unwrap_or(false);
                            let c2 = if c1 {
                                self.surface
                                    .command(TextEditCommand::MoveLeft)
                                    .unwrap_or(false)
                            } else {
                                false
                            };
                            self.reconcile_ghost_after_edit(before_text);
                            return ContentResponse::consumed(c1 || c2);
                        }
                        "v" => {
                            Some(TextEditCommand::PageDown.with_extend_selection(modifiers.shift))
                        }
                        _ => None,
                    },
                    _ => None,
                };
                if let Some(command) = command {
                    if (command.is_movement()
                        || matches!(
                            command,
                            TextEditCommand::PageUp
                                | TextEditCommand::PageDown
                                | TextEditCommand::ScrollToBeginningOfDocument
                                | TextEditCommand::ScrollToEndOfDocument
                        ))
                        && let Some(reading) = &mut self.reading
                    {
                        reading.stop_following(&mut self.surface);
                    }
                    let before_text = self.snapshot_ghost_before_edit();
                    let changed = self.surface.command(command);
                    self.reconcile_ghost_after_edit(before_text);
                    result = ContentResponse {
                        consumed: changed.is_some(),
                        changed: changed.unwrap_or(false),
                        ..Default::default()
                    };
                    if result.changed
                        && !matches!(
                            command,
                            TextEditCommand::ScrollToBeginningOfDocument
                                | TextEditCommand::ScrollToEndOfDocument
                                | TextEditCommand::CenterSelectionInVisibleArea
                        )
                    {
                        self.surface.reveal();
                    }
                    return result;
                }
            }
        }
        let suppress_reveal = matches!(
            key.key,
            Some(ControlKey::Home | ControlKey::End)
                if !modifiers.shift && !modifiers.command && !modifiers.alt && !modifiers.control
        );
        if result.changed && !suppress_reveal {
            self.surface.reveal();
        }
        result
    }

    pub(super) fn captured_wheel_event(&mut self, e: &ContentEvent) -> ContentResponse {
        self.input_event_with_wheel_capture(e, None, true)
    }

    fn input_event(&mut self, e: &ContentEvent, pointer: Option<&PointerEvent>) -> ContentResponse {
        self.input_event_with_wheel_capture(e, pointer, false)
    }

    fn input_event_with_wheel_capture(
        &mut self,
        e: &ContentEvent,
        pointer: Option<&PointerEvent>,
        captured_wheel: bool,
    ) -> ContentResponse {
        if matches!(e, ContentEvent::PointerDown(_)) {
            let event =
                pointer.map_or_else(|| e.clone(), |pointer| ContentEvent::Pointer(*pointer));
            let Some(decision) =
                self.decide_action(&action_preparation::OwnedActionRequest::Pointer(event))
            else {
                return ContentResponse::default();
            };
            let response = decision.response;
            self.apply_action(decision);
            return response;
        }

        let mut r = ContentResponse::default();
        if self.surface.input.disabled && !matches!(e, ContentEvent::Cancel) {
            return r;
        }
        let before_ghost_text = self.snapshot_ghost_before_edit();
        match e {
            ContentEvent::PointerMove(p) => {
                r.changed = self.surface.pointer_drag(
                    *p,
                    proposal::metric("size", "size-row-height").expect("scrollbar minimum thumb"),
                )
            }
            ContentEvent::PointerUp(_) => {
                self.surface.pointer_up();
                r = ContentResponse::consumed(true);
            }
            ContentEvent::Commit { text, replacement } => {
                r = ContentResponse::consumed(self.surface.input.insert(text, replacement.clone()));
                self.surface.clauses.clear();
            }
            ContentEvent::Preedit {
                text,
                selection,
                clauses,
                replacement,
            } => {
                r = ContentResponse::consumed(self.surface.input.preedit(
                    text,
                    selection.clone(),
                    replacement.clone(),
                ));
                self.surface.clauses = clauses.clone();
            }
            ContentEvent::Unmark => {
                self.surface.input.unmark();
                self.surface.clauses.clear();
                r = ContentResponse::consumed(true);
            }
            ContentEvent::Key {
                key: ControlKey::Enter | ControlKey::Tab { .. },
                ..
            } => {
                let ContentEvent::Key { key, down } = e else {
                    unreachable!()
                };
                return self.keyboard(
                    &ContentKeyEvent {
                        key: Some(*key),
                        down: *down,
                        repeat: false,
                        modifiers: InputModifiers::default(),
                        native_code: 0,
                        characters: String::new(),
                        characters_ignoring_modifiers: String::new(),
                    },
                    false,
                );
            }
            ContentEvent::TextCommand(TextEditCommand::CancelOperation)
                if self.active_ghost_text().is_some() =>
            {
                let changed = self.dismiss_ghost_text();
                return ContentResponse::consumed(changed);
            }
            ContentEvent::TextCommand(TextEditCommand::MoveRight)
                if self.active_ghost_text().is_some() =>
            {
                let changed = self.accept_ghost_text();
                return ContentResponse::consumed(changed);
            }
            ContentEvent::TextCommand(TextEditCommand::MoveWordRight)
                if self.active_ghost_text().is_some() =>
            {
                let changed = self.accept_ghost_word();
                return ContentResponse::consumed(changed);
            }
            ContentEvent::TextCommand(c) => {
                if (c.is_movement() || *c == TextEditCommand::SelectAll)
                    && let Some(reading) = &mut self.reading
                {
                    reading.stop_following(&mut self.surface);
                }
                let changed = self.surface.command(*c);
                r = ContentResponse {
                    consumed: changed.is_some(),
                    changed: changed.unwrap_or(false),
                    ..Default::default()
                };
            }

            ContentEvent::Key {
                key: ControlKey::Escape,
                down: true,
            } if self.surface.input.marked.is_some() => {
                let changed = self.surface.input.cancel_composition();
                self.surface.clauses.clear();
                r = ContentResponse::consumed(changed);
            }
            ContentEvent::Key {
                key: ControlKey::Escape,
                down: true,
            } if self.active_ghost_text().is_some() => {
                let changed = self.dismiss_ghost_text();
                return ContentResponse::consumed(changed);
            }
            ContentEvent::Key {
                key: ControlKey::Right,
                down: true,
            } if self.active_ghost_text().is_some() => {
                let changed = self.accept_ghost_text();
                return ContentResponse::consumed(changed);
            }
            ContentEvent::Key {
                key:
                    key @ (ControlKey::Left | ControlKey::Right | ControlKey::Up | ControlKey::Down),
                down: true,
            } => {
                if let Some(reading) = &mut self.reading {
                    reading.stop_following(&mut self.surface);
                }
                let command = match key {
                    ControlKey::Left => TextEditCommand::MoveLeft,
                    ControlKey::Right => TextEditCommand::MoveRight,
                    ControlKey::Up => TextEditCommand::MoveUp,
                    ControlKey::Down => TextEditCommand::MoveDown,
                    _ => unreachable!(),
                };
                let changed = self.surface.command(command);
                r = ContentResponse {
                    consumed: changed.is_some(),
                    changed: changed.unwrap_or(false),
                    ..Default::default()
                };
            }
            ContentEvent::Scroll {
                position,
                delta,
                precise,
                begin,
                end,
                momentum,
                time,
            } => {
                if self.surface.contains_visible(*position)
                    && let Some(reading) = &mut self.reading
                {
                    reading.observe_scroll(
                        &mut self.surface,
                        Point::new(-delta.x, -delta.y),
                        false,
                    );
                }
                let wheel = if captured_wheel {
                    TextSurface::wheel_captured_at
                } else {
                    TextSurface::wheel_at
                };
                let result = wheel(
                    &mut self.surface,
                    *position,
                    Point::new(-delta.x, -delta.y),
                    *precise,
                    *begin,
                    *end,
                    *momentum,
                    *time,
                    false,
                );
                r.changed = result.unwrap_or(false);
                r.consumed = result.is_some();
            }
            ContentEvent::Cancel => self.surface.cancel_interaction(),
            _ => {}
        }
        self.reconcile_ghost_after_edit(before_ghost_text);
        // Wheel scrolling and pure viewport-scroll commands own the viewport;
        // revealing the old insertion caret here would undo a user's scroll.
        let viewport_scroll_only = matches!(
            e,
            ContentEvent::Scroll { .. }
                | ContentEvent::TextCommand(
                    TextEditCommand::ScrollToBeginningOfDocument
                        | TextEditCommand::ScrollToEndOfDocument
                        | TextEditCommand::CenterSelectionInVisibleArea
                )
        );
        if r.changed && !viewport_scroll_only {
            self.surface.reveal();
        }
        r
    }
}

fn next_ghost_word_end(s: &str) -> usize {
    let mut chars = s.char_indices();
    let mut first_non_ws = None;
    for (_, ch) in chars.by_ref() {
        if !ch.is_whitespace() {
            first_non_ws = Some(ch);
            break;
        }
    }
    let Some(first) = first_non_ws else {
        return s.len();
    };
    let is_word_char = |ch: char| ch.is_alphanumeric() || ch == '_';
    let first_is_word = is_word_char(first);
    for (idx, ch) in chars {
        if ch.is_whitespace() || is_word_char(ch) != first_is_word {
            return idx;
        }
    }
    s.len()
}
