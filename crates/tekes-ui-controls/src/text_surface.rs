//! Shared geometry, paint, clipping, and pointer behavior for text surfaces.
//!
//! Font preparation and glyph rasterization are injected by the host. The
//! component owns the paragraph transform and uses that same transform for
//! drawing, selection, caret reveal, and hit testing.
use std::{cell::RefCell, ops::Range, rc::Rc};

use tekes_ui_scene::{Point, Quad, Rect, Scene, Size};
use tekes_ui_text::Paragraph;
#[cfg(test)]
use tekes_ui_tokens::Theme;
use tekes_ui_tokens::{Spacing, Stroke, proposal};

use crate::{
    ContainerLayout, ControlState, Insets, ScrollArea, ScrollGeometry, ScrollPolicy, TextInput,
};

/// 平台无关的文本编辑命令，供控件与组合组件使用。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextEditCommand {
    MoveLeft,
    MoveLeftAndModifySelection,
    MoveRight,
    MoveRightAndModifySelection,
    MoveWordLeft,
    MoveWordLeftAndModifySelection,
    MoveWordRight,
    MoveWordRightAndModifySelection,
    MoveUp,
    MoveUpAndModifySelection,
    MoveDown,
    MoveDownAndModifySelection,
    MoveToBeginningOfLine,
    MoveToBeginningOfLineAndModifySelection,
    MoveToEndOfLine,
    MoveToEndOfLineAndModifySelection,
    MoveToBeginningOfParagraph,
    MoveToBeginningOfParagraphAndModifySelection,
    MoveToEndOfParagraph,
    MoveToEndOfParagraphAndModifySelection,
    MoveParagraphBackwardAndModifySelection,
    MoveParagraphForwardAndModifySelection,
    MoveToBeginningOfDocument,
    MoveToBeginningOfDocumentAndModifySelection,
    MoveToEndOfDocument,
    MoveToEndOfDocumentAndModifySelection,
    PageUp,
    PageUpAndModifySelection,
    PageDown,
    PageDownAndModifySelection,
    ScrollToBeginningOfDocument,
    ScrollToEndOfDocument,
    CenterSelectionInVisibleArea,
    SelectAll,
    SelectLine,
    SelectParagraph,
    DeleteSelection,
    DeleteBackward,
    DeleteBackwardDecomposing,
    DeleteForward,
    DeleteWordBackward,
    DeleteWordForward,
    DeleteToBeginningOfLine,
    DeleteToEndOfLine,
    DeleteToBeginningOfParagraph,
    DeleteToEndOfParagraph,
    Yank,
    Transpose,
    InsertNewline,
    InsertLineBreak,
    InsertNewlineIgnoringFieldEditor,
    InsertTab,
    InsertBacktab,
    InsertTabIgnoringFieldEditor,
    CancelOperation,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
}

impl TextEditCommand {
    /// Whether this command is a caret/selection movement command.
    pub const fn is_movement(self) -> bool {
        matches!(
            self,
            Self::MoveLeft
                | Self::MoveLeftAndModifySelection
                | Self::MoveRight
                | Self::MoveRightAndModifySelection
                | Self::MoveWordLeft
                | Self::MoveWordLeftAndModifySelection
                | Self::MoveWordRight
                | Self::MoveWordRightAndModifySelection
                | Self::MoveUp
                | Self::MoveUpAndModifySelection
                | Self::MoveDown
                | Self::MoveDownAndModifySelection
                | Self::MoveToBeginningOfLine
                | Self::MoveToBeginningOfLineAndModifySelection
                | Self::MoveToEndOfLine
                | Self::MoveToEndOfLineAndModifySelection
                | Self::MoveToBeginningOfParagraph
                | Self::MoveToBeginningOfParagraphAndModifySelection
                | Self::MoveToEndOfParagraph
                | Self::MoveToEndOfParagraphAndModifySelection
                | Self::MoveParagraphBackwardAndModifySelection
                | Self::MoveParagraphForwardAndModifySelection
                | Self::MoveToBeginningOfDocument
                | Self::MoveToBeginningOfDocumentAndModifySelection
                | Self::MoveToEndOfDocument
                | Self::MoveToEndOfDocumentAndModifySelection
                | Self::PageUpAndModifySelection
                | Self::PageDownAndModifySelection
        )
    }

    /// Whether this command extends the active selection.
    pub const fn extends_selection(self) -> bool {
        matches!(
            self,
            Self::MoveLeftAndModifySelection
                | Self::MoveRightAndModifySelection
                | Self::MoveWordLeftAndModifySelection
                | Self::MoveWordRightAndModifySelection
                | Self::MoveUpAndModifySelection
                | Self::MoveDownAndModifySelection
                | Self::MoveToBeginningOfLineAndModifySelection
                | Self::MoveToEndOfLineAndModifySelection
                | Self::MoveToBeginningOfParagraphAndModifySelection
                | Self::MoveToEndOfParagraphAndModifySelection
                | Self::MoveParagraphBackwardAndModifySelection
                | Self::MoveParagraphForwardAndModifySelection
                | Self::MoveToBeginningOfDocumentAndModifySelection
                | Self::MoveToEndOfDocumentAndModifySelection
                | Self::PageUpAndModifySelection
                | Self::PageDownAndModifySelection
        )
    }

    /// Toggle the selection-extension variant for paired movement commands.
    pub const fn with_extend_selection(self, extend: bool) -> Self {
        match (self, extend) {
            (Self::MoveLeft | Self::MoveLeftAndModifySelection, true) => {
                Self::MoveLeftAndModifySelection
            }
            (Self::MoveLeft | Self::MoveLeftAndModifySelection, false) => Self::MoveLeft,
            (Self::MoveRight | Self::MoveRightAndModifySelection, true) => {
                Self::MoveRightAndModifySelection
            }
            (Self::MoveRight | Self::MoveRightAndModifySelection, false) => Self::MoveRight,
            (Self::MoveWordLeft | Self::MoveWordLeftAndModifySelection, true) => {
                Self::MoveWordLeftAndModifySelection
            }
            (Self::MoveWordLeft | Self::MoveWordLeftAndModifySelection, false) => {
                Self::MoveWordLeft
            }
            (Self::MoveWordRight | Self::MoveWordRightAndModifySelection, true) => {
                Self::MoveWordRightAndModifySelection
            }
            (Self::MoveWordRight | Self::MoveWordRightAndModifySelection, false) => {
                Self::MoveWordRight
            }
            (Self::MoveUp | Self::MoveUpAndModifySelection, true) => Self::MoveUpAndModifySelection,
            (Self::MoveUp | Self::MoveUpAndModifySelection, false) => Self::MoveUp,
            (Self::MoveDown | Self::MoveDownAndModifySelection, true) => {
                Self::MoveDownAndModifySelection
            }
            (Self::MoveDown | Self::MoveDownAndModifySelection, false) => Self::MoveDown,
            (Self::MoveToBeginningOfLine | Self::MoveToBeginningOfLineAndModifySelection, true) => {
                Self::MoveToBeginningOfLineAndModifySelection
            }
            (
                Self::MoveToBeginningOfLine | Self::MoveToBeginningOfLineAndModifySelection,
                false,
            ) => Self::MoveToBeginningOfLine,
            (Self::MoveToEndOfLine | Self::MoveToEndOfLineAndModifySelection, true) => {
                Self::MoveToEndOfLineAndModifySelection
            }
            (Self::MoveToEndOfLine | Self::MoveToEndOfLineAndModifySelection, false) => {
                Self::MoveToEndOfLine
            }
            (
                Self::MoveToBeginningOfParagraph
                | Self::MoveToBeginningOfParagraphAndModifySelection,
                true,
            ) => Self::MoveToBeginningOfParagraphAndModifySelection,
            (
                Self::MoveToBeginningOfParagraph
                | Self::MoveToBeginningOfParagraphAndModifySelection,
                false,
            ) => Self::MoveToBeginningOfParagraph,
            (Self::MoveToEndOfParagraph | Self::MoveToEndOfParagraphAndModifySelection, true) => {
                Self::MoveToEndOfParagraphAndModifySelection
            }
            (Self::MoveToEndOfParagraph | Self::MoveToEndOfParagraphAndModifySelection, false) => {
                Self::MoveToEndOfParagraph
            }
            (
                Self::MoveToBeginningOfDocument | Self::MoveToBeginningOfDocumentAndModifySelection,
                true,
            ) => Self::MoveToBeginningOfDocumentAndModifySelection,
            (
                Self::MoveToBeginningOfDocument | Self::MoveToBeginningOfDocumentAndModifySelection,
                false,
            ) => Self::MoveToBeginningOfDocument,
            (Self::MoveToEndOfDocument | Self::MoveToEndOfDocumentAndModifySelection, true) => {
                Self::MoveToEndOfDocumentAndModifySelection
            }
            (Self::MoveToEndOfDocument | Self::MoveToEndOfDocumentAndModifySelection, false) => {
                Self::MoveToEndOfDocument
            }
            (Self::PageUp | Self::PageUpAndModifySelection, true) => Self::PageUpAndModifySelection,
            (Self::PageUp | Self::PageUpAndModifySelection, false) => Self::PageUp,
            (Self::PageDown | Self::PageDownAndModifySelection, true) => {
                Self::PageDownAndModifySelection
            }
            (Self::PageDown | Self::PageDownAndModifySelection, false) => Self::PageDown,
            _ => self,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KillCommand {
    BeginningOfLine,
    EndOfLine,
    BeginningOfParagraph,
    EndOfParagraph,
}

#[derive(Clone)]
struct KillBuffer {
    text: String,
    owner: u64,
    after_epoch: u64,
    command: Option<KillCommand>,
}
fn with_kill_buffer<T>(f: impl FnOnce(&RefCell<Option<KillBuffer>>) -> T) -> T {
    thread_local! {
        static KILL_BUFFER: RefCell<Option<KillBuffer>> = const { RefCell::new(None) };
    }
    KILL_BUFFER.with(f)
}

/// Gallery or application adapter for shaping paragraphs and placing glyphs.
pub trait TextSurfaceTextRenderer {
    fn push_visible(
        &mut self,
        scene: &mut Scene,
        paragraph: &Paragraph,
        origin: Point,
        color: tekes_ui_tokens::Rgba,
        clip: Rect,
    );
}

/// Optional application text service for composed editable controls. The host
/// retains its font backend; TextSurface retains editing and geometry.
pub trait TextSurfaceHost: TextSurfaceTextRenderer {
    /// Use a second face inside the same wrapped paragraph. Ranges are local
    /// UTF-16 grapheme boundaries. Single-face hosts retain base typography.
    fn shape_styled_runs(
        &mut self,
        text: &str,
        style: &tekes_ui_text::TextStyle,
        _alternate: &tekes_ui_text::TextStyle,
        _spans: &[std::ops::Range<usize>],
        minimum_line_height: f32,
        width: Option<f32>,
    ) -> Option<Rc<tekes_ui_text::Paragraph>> {
        self.shape_styled_surface(text, style, minimum_line_height, width)
    }

    /// Shape a wrapped paragraph with per-span `TextStyle` overrides (local UTF-16
    /// grapheme boundaries). Single-face hosts retain base typography.
    fn shape_styled_span_runs(
        &mut self,
        text: &str,
        style: &tekes_ui_text::TextStyle,
        _spans: &[(std::ops::Range<usize>, tekes_ui_text::TextStyle)],
        minimum_line_height: f32,
        width: Option<f32>,
    ) -> Option<Rc<tekes_ui_text::Paragraph>> {
        self.shape_styled_surface(text, style, minimum_line_height, width)
    }

    /// Shape with explicit final logical point metrics using the host font registry.
    /// Hosts without this capability retain their existing role-based typography.
    fn shape_styled_surface(
        &mut self,
        _text: &str,
        _style: &tekes_ui_text::TextStyle,
        _minimum_line_height: f32,
        _width: Option<f32>,
    ) -> Option<Rc<Paragraph>> {
        None
    }
    /// Optional system-font paragraph at the final logical point size. The caller
    /// has already applied typography scaling; no role minimum or second scale
    /// is added. Glyphs use this host's existing font registry and paint backend.
    fn shape_system_text(
        &mut self,
        _text: &str,
        _final_logical_point_size: f32,
        _width: Option<f32>,
    ) -> Option<Rc<Paragraph>> {
        None
    }
    /// System-font paragraph with an explicit weight and final point size.
    /// Older backends can retain normal-weight support, but must not silently
    /// substitute it for a requested heading or metadata weight.
    fn shape_system_text_with_weight(
        &mut self,
        text: &str,
        final_logical_point_size: f32,
        weight: u16,
        width: Option<f32>,
    ) -> Option<Rc<Paragraph>> {
        if weight == 400 {
            self.shape_system_text(text, final_logical_point_size, width)
        } else {
            None
        }
    }
    /// Supplied by the native text service's blink timer, not a second component clock.
    fn caret_visible(&self) -> bool {
        true
    }
    fn shape_surface(
        &mut self,
        text: &str,
        role: proposal::TextRole,
        width: Option<f32>,
    ) -> Rc<Paragraph>;
    /// Optional read-only label capability using this host's existing font registry.
    /// Returning None rejects explicit label overflow; it must never silently wrap.
    fn shape_label(
        &mut self,
        _text: &str,
        _role: proposal::TextRole,
        _width: f32,
        _options: tekes_ui_text::LabelOptions,
    ) -> Option<Rc<tekes_ui_text::LabelLayout>> {
        None
    }
    /// Optional read-only label capability with opt-in typographic craft options.
    /// Defaults to [`TextSurfaceHost::shape_label`] so existing hosts stay compatible.
    fn shape_label_with_typography(
        &mut self,
        text: &str,
        role: proposal::TextRole,
        width: f32,
        options: tekes_ui_text::LabelOptions,
        typography: tekes_ui_text::TypographyOptions,
    ) -> Option<Rc<tekes_ui_text::LabelLayout>> {
        let _ = typography;
        self.shape_label(text, role, width, options)
    }
    /// Optional attributed readonly-label service. The default keeps old hosts
    /// source compatible and explicitly declines nonempty styled input instead
    /// of silently drawing it monochrome. Editing/TextSurface state is unchanged.
    fn shape_semantic_label(
        &mut self,
        label: &tekes_ui_text::SemanticLabel,
        role: proposal::TextRole,
        width: f32,
        options: tekes_ui_text::LabelOptions,
    ) -> Option<Rc<tekes_ui_text::LabelLayout>> {
        if label.runs().is_empty() {
            self.shape_label(label.text(), role, width, options)
        } else {
            None
        }
    }
    fn type_scale(&self) -> f32 {
        1.0
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ReflowAnchor {
    pub utf16: usize,
    pub within_line: f32,
    pub applied_y: f32,
    pub bottom: bool,
}

/// Derived caret geometry only; editor values/history remain in TextInput.
#[derive(Clone, Copy, Debug)]
struct Navigation {
    revision: (u64, u64),
    anchor: usize,
    caret: usize,
    line: usize,
    preferred_x: f32,
}

/// Presentation of the existing text/selection surface. Content decoration and
/// spacing belong to its parent; editing, shaping and native ranges stay here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextSurfacePresentation {
    #[default]
    Field,
    /// No field chrome or insets. Selection and the shared keyboard-focus
    /// indicator remain visible; a parent supplies decoration and scrolling.
    Content,
}

/// Horizontal placement for single-line text. Multiline paragraphs retain
/// their shaped line layout. All caret/hit/selection queries use this origin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextSurfaceAlignment {
    #[default]
    Leading,
    Center,
    Trailing,
}

/// One intrinsic measurement retained until arrangement. This is derived data;
/// measuring must not publish editing/scroll/IME geometry.
#[derive(Debug)]
struct MeasuredParagraph {
    text: String,
    role: proposal::TextRole,
    width: Option<f32>,
    type_scale: f32,
    paragraph: Rc<Paragraph>,
}

const POINTER_DRAG_DEAD_ZONE_PT: f32 = 3.5;

/// A single- or multi-line text surface using the shared TextInput and
/// ScrollArea state models. Layout receives already-shaped text so controls do
/// not depend on a particular font backend.
#[derive(Debug)]
pub struct TextSurface {
    pub(crate) input: TextInput,
    pub(crate) presentation: TextSurfacePresentation,
    /// Keyboard-origin focus decoration, independent of logical editing focus.
    pub(crate) focus_visible: bool,
    /// Opt-in flag for embedded `Content` editors whose focus ring is delegated to
    /// an enclosing host container (e.g. `PanelContent`) instead of painting a box
    /// around the inner text surface.
    pub(crate) delegate_focus_ring: bool,
    /// Optional explicit corner radius for standalone `Content` focus rings
    /// (e.g. concentric with an enclosing card via `CornerRadius::concentric`).
    pub(crate) content_focus_radius: Option<f32>,
    /// Clearance outset (logical pt) between `self.outer` and a standalone `Content`
    /// focus ring so the focus stroke never collides with glyphs.
    pub(crate) content_focus_clearance: f32,
    pub(crate) alignment: TextSurfaceAlignment,
    /// Vertically center multiline content while shaped paragraph height is
    /// shorter than `inner.size.height` (used by `TextViewport::Grow` so 0–1
    /// line editors align optically with adjacent controls).
    pub(crate) center_when_shorter: bool,
    /// Soft wrapping for multiline text. Single-line editing remains unwrapped.
    /// Scroll axes remain configurable on the original `scroll` model.
    pub(crate) wrap: bool,
    pub(crate) scroll: ScrollArea,
    pub(crate) paragraph: Option<Rc<Paragraph>>,
    pub(crate) shaped: String,
    pub(crate) width: Option<f32>,
    pub(crate) reflow_anchor: Option<ReflowAnchor>,
    pub(crate) outer: Rect,
    pub(crate) inner: Rect,
    /// Space owned by an internal leading icon/action; chrome keeps the full frame.
    pub(crate) leading_action_width: f32,
    /// Space owned by an internal trailing action; chrome keeps the full frame.
    pub(crate) trailing_action_width: f32,
    /// Optional minimum outer height override (e.g., navigation search field = 28pt).
    pub(crate) min_height_override: Option<f32>,
    pub(crate) role: proposal::TextRole,
    shaped_role: Option<proposal::TextRole>,
    measured: RefCell<Option<MeasuredParagraph>>,
    pub(crate) error: bool,
    pub(crate) type_scale: f32,
    pub(crate) clauses: Vec<Range<usize>>,
    ancestor_clip: Option<Rect>,
    pointer_dragging: bool,
    pointer_drag_origin: Option<Point>,
    pointer_drag_crossed_dead_zone: bool,
    pointer_click_count: u32,
    pointer_base_range: Range<usize>,
    scrollbar_pointer_active: bool,
    scrollbar_reveal_suppressed: bool,
    pending_reveal: Option<Point>,
    navigation: Option<Navigation>,
}

/// Identity of the already-shaped paragraph, not a second layout copy.
#[derive(Debug)]
struct ParagraphIdentity(Rc<Paragraph>);
impl PartialEq for ParagraphIdentity {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
#[derive(Debug, PartialEq)]
pub(crate) struct PreparedTextPointer {
    input: crate::text_input::TextActionInputSnapshot,
    geometry: (Rect, Rect, Option<Rect>, Point, Option<ParagraphIdentity>),
    interaction: (bool, bool, bool, Option<Point>),
    point: Point,
    click_count: u32,
    selection: Option<(usize, usize, u64)>,
    scrollbar: Option<crate::scroll_view::ScrollPointerDecision>,
    navigation: Option<(usize, f32)>,
    pub(crate) accepted: bool,
    pub(crate) reveal: bool,
    pub(crate) focus_rect: Option<Rect>,
}

impl TextSurface {
    pub fn new(text: &str, multiline: bool, read_only: bool) -> Self {
        let mut input = TextInput::new(text, multiline);
        input.read_only = read_only;
        let mut scroll = ScrollArea::default();
        scroll.set_scroll_policy(
            if multiline {
                ScrollPolicy::Disabled
            } else {
                ScrollPolicy::Auto
            },
            if multiline {
                ScrollPolicy::Auto
            } else {
                ScrollPolicy::Disabled
            },
        );
        Self {
            input,
            presentation: TextSurfacePresentation::Field,
            focus_visible: false,
            delegate_focus_ring: false,
            content_focus_radius: None,
            content_focus_clearance: proposal::metric("spacing", "space-micro").unwrap_or(2.0),
            alignment: TextSurfaceAlignment::Leading,
            center_when_shorter: false,
            wrap: true,
            scroll,
            paragraph: None,
            shaped: String::new(),
            width: None,
            reflow_anchor: None,
            outer: Rect::default(),
            inner: Rect::default(),
            leading_action_width: 0.,
            trailing_action_width: 0.,
            min_height_override: None,
            role: if multiline {
                proposal::TextRole::MultilineBody
            } else {
                proposal::TextRole::UiBody
            },
            shaped_role: None,
            measured: RefCell::new(None),
            error: false,
            type_scale: 1.0,
            clauses: Vec::new(),
            ancestor_clip: None,
            pointer_dragging: false,
            pointer_drag_origin: None,
            pointer_drag_crossed_dead_zone: false,
            pointer_click_count: 0,
            pointer_base_range: 0..0,
            scrollbar_pointer_active: false,
            scrollbar_reveal_suppressed: false,
            pending_reveal: None,
            navigation: None,
        }
    }

    /// Read-only controlled-update preflight on the original input instance.
    /// Does not shape, reveal, alter scroll/navigation, clear clauses, commit
    /// composition or invalidate layout. Apply rechecks all conditions; callers
    /// must keep preflight and a larger synchronous commit free of event/edit
    /// interleaving. Arbitrary application/tree errors are not rolled back.
    pub fn check_external_value(
        &self,
        expected: &crate::TextEditBaseline,
        value: &crate::DraftRevision,
        selection: crate::ExternalSelection,
        undo: crate::ExternalUndo,
    ) -> crate::ExternalValueResult {
        self.input
            .check_external_value(expected, value, selection, undo)
    }

    /// Select the semantic text style used for shaping this surface.
    /// Direct writes to the public `role` field are also detected on layout.
    /// Controlled values update the original input instance and derived surface
    /// state atomically. No native owner or text backend is replaced.
    pub fn apply_external_value(
        &mut self,
        expected: &crate::TextEditBaseline,
        value: &crate::DraftRevision,
        selection: crate::ExternalSelection,
        undo: crate::ExternalUndo,
    ) -> crate::ExternalValueResult {
        let keep_navigation = self.navigation.is_some_and(|n| self.navigation_valid(n));
        let explicit_selection = !matches!(selection, crate::ExternalSelection::Preserve);
        let result = self
            .input
            .apply_external_value(expected, value, selection, undo);
        if let crate::ExternalValueResult::Applied {
            changed,
            document_changed,
        } = result
            && (changed || document_changed)
        {
            self.clauses.clear();
            self.pending_reveal = None;
            self.navigation = None;
            self.reflow_anchor = None;
            self.cancel_interaction();
            if document_changed {
                self.scroll
                    .scroll_by(-self.scroll.offset.x, -self.scroll.offset.y);
            }
            if explicit_selection || document_changed {
                self.reveal();
            }
        }
        if matches!(
            result,
            crate::ExternalValueResult::Applied {
                changed: false,
                document_changed: false
            }
        ) && keep_navigation
            && let Some(navigation) = &mut self.navigation
        {
            // A newer authority acknowledgement without an editor change must
            // not lose a soft-line caret affinity or a vertical column.
            navigation.revision = self.input.edit_revision();
        }
        result
    }
    /// Invalidate derived shaping after a readonly document changes block styles
    /// without changing its display text. Input/selection, focus and history stay
    /// with this surface; the next normal measure/arrange rebuilds its paragraph.
    pub fn invalidate_text_layout(&mut self) {
        self.paragraph = None;
        *self.measured.get_mut() = None;
        self.navigation = None;
        self.reflow_anchor = None;
    }

    pub fn input(&self) -> &TextInput {
        &self.input
    }
    pub fn input_mut(&mut self) -> &mut TextInput {
        &mut self.input
    }
    pub fn text(&self) -> &str {
        self.input.text()
    }
    pub fn marked(&self) -> Option<Range<usize>> {
        self.input.marked()
    }
    pub fn set_multiline(&mut self, multiline: bool) {
        if self.input.is_multiline() != multiline {
            self.input.set_multiline(multiline);
            self.invalidate_text_layout();
        }
    }
    pub fn append_text(&mut self, suffix: &str) {
        self.input.append_text(suffix);
    }
    pub fn presentation(&self) -> TextSurfacePresentation {
        self.presentation
    }
    pub fn set_presentation(&mut self, presentation: TextSurfacePresentation) {
        self.presentation = presentation;
    }
    pub fn focus_visible(&self) -> bool {
        self.focus_visible
    }
    pub fn set_focus_visible(&mut self, visible: bool) {
        self.focus_visible = visible;
    }
    pub fn delegates_focus_ring(&self) -> bool {
        self.delegate_focus_ring
    }
    pub fn set_delegate_focus_ring(&mut self, delegate: bool) {
        self.delegate_focus_ring = delegate;
    }
    pub fn content_focus_radius(&self) -> Option<f32> {
        self.content_focus_radius
    }
    pub fn set_content_focus_radius(&mut self, radius: Option<f32>) {
        self.content_focus_radius = radius.filter(|r| r.is_finite()).map(|r| r.max(0.0));
    }
    pub fn set_concentric_content_focus(&mut self, outer_radius: f32, inset: f32) {
        self.content_focus_radius = Some(tekes_ui_tokens::CornerRadius::concentric(
            outer_radius,
            inset,
        ));
    }
    pub fn content_focus_clearance(&self) -> f32 {
        self.content_focus_clearance
    }
    pub fn set_content_focus_clearance(&mut self, clearance: f32) {
        self.content_focus_clearance = if clearance.is_finite() {
            clearance.max(0.0)
        } else {
            0.0
        };
    }
    pub fn alignment(&self) -> TextSurfaceAlignment {
        self.alignment
    }
    pub fn set_alignment(&mut self, alignment: TextSurfaceAlignment) {
        self.alignment = alignment;
    }
    pub fn wrap(&self) -> bool {
        self.wrap
    }
    pub fn set_wrap(&mut self, wrap: bool) {
        self.wrap = wrap;
    }
    pub fn scroll(&self) -> &ScrollArea {
        &self.scroll
    }
    pub fn scroll_mut(&mut self) -> &mut ScrollArea {
        &mut self.scroll
    }
    pub fn paragraph(&self) -> Option<&Rc<Paragraph>> {
        self.paragraph.as_ref()
    }
    pub fn shaped(&self) -> &str {
        &self.shaped
    }
    pub fn width(&self) -> Option<f32> {
        self.width
    }
    pub fn reflow_anchor(&self) -> Option<ReflowAnchor> {
        self.reflow_anchor
    }
    pub fn set_reflow_anchor(&mut self, anchor: Option<ReflowAnchor>) {
        self.reflow_anchor = anchor;
    }
    pub fn outer(&self) -> Rect {
        self.outer
    }
    pub fn inner(&self) -> Rect {
        self.inner
    }
    pub fn role(&self) -> proposal::TextRole {
        self.role
    }
    pub fn set_role(&mut self, role: proposal::TextRole) {
        self.role = role;
    }
    pub fn error(&self) -> bool {
        self.error
    }
    pub fn set_error(&mut self, error: bool) {
        self.error = error;
    }
    pub fn type_scale(&self) -> f32 {
        self.type_scale
    }
    pub fn clauses(&self) -> &[Range<usize>] {
        &self.clauses
    }
    pub fn set_clauses(&mut self, clauses: Vec<Range<usize>>) {
        self.clauses = clauses;
    }
    pub fn clear_clauses(&mut self) {
        self.clauses.clear();
    }
    pub fn cache_shaped_paragraph(
        &mut self,
        paragraph: Rc<Paragraph>,
        shaped: String,
        width: Option<f32>,
        type_scale: f32,
    ) {
        self.paragraph = Some(paragraph);
        self.shaped = shaped;
        self.width = width;
        self.type_scale = type_scale;
    }

    fn content_insets(&self) -> Insets {
        if self.presentation == TextSurfacePresentation::Content {
            Insets::ZERO
        } else {
            let x = proposal::SCROLL_CONTENT_PADDING;
            let y = if self.input.multiline {
                x
            } else if self.min_height_override.is_some() {
                tekes_ui_tokens::Spacing::Tight.value()
            } else {
                proposal::SCROLL_SINGLE_LINE_PADDING_Y
            };
            let left = if self.leading_action_width > 0.0 {
                // Navigation search keeps its leading icon at `L1` (`row_inset` inside the field)
                // and text/placeholder locked to `L2` (`row_inset + icon_size + icon_gap = 32pt`).
                crate::composition::NavigationMetrics::current().row_inset
                    + self.leading_action_width
            } else {
                x
            };
            Insets::new(y, x + self.trailing_action_width, y, left)
        }
    }

    /// Layout and shape only when text, type scale, or pixel-snapped wrap width
    /// changes. The closure is the platform text adapter and is not called for
    /// scroll-only or unchanged frames.
    pub fn layout_with(
        &mut self,
        frame: Rect,
        ancestor_clip: Option<Rect>,
        scale: f32,
        type_scale: f32,
        mut shape: impl FnMut(&str, Option<f32>) -> Rc<Paragraph>,
    ) {
        // An edit may request caret reveal before the new paragraph exists.
        // A later user scroll supersedes that request, including direct public
        // ScrollArea updates; ordinary layout never invents a reveal request.
        let reveal_after_layout = self
            .pending_reveal
            .take()
            .is_some_and(|offset| offset == self.scroll.offset);
        let scale_changed = self.type_scale != type_scale;
        let role_changed = self.shaped_role != Some(self.role);
        let insets = self.content_insets();
        let layout = ContainerLayout::new(frame, Insets::ZERO, insets, ancestor_clip);
        // The visible content area is the real editing/scroll viewport. Keeping
        // the larger allocation here makes a clipped caret impossible to reveal
        // and gives shaping, hit testing and IME different viewport bounds.
        let inner =
            if self.presentation == TextSurfacePresentation::Field && self.input.marked.is_some() {
                // Keep an active IME composition's candidate anchor inside a clipped
                // field viewport even on non-scrolling horizontal axes.
                layout.visible_clip().unwrap_or_else(|| layout.content())
            } else {
                // A parent viewport clips ink, not a field's baseline centering or
                // wrap width; scrolling past an edge must not slide or reflow text.
                layout.content()
            };
        let reveal_composition = self.input.marked.is_some()
            && (scale_changed
                || self.inner != inner
                || self.ancestor_clip != layout.ancestor_clip());
        let same_text = self.shaped == self.input.text;
        if !same_text
            || self
                .reflow_anchor
                .is_some_and(|a| (a.applied_y - self.scroll.offset.y).abs() > 0.001)
        {
            self.reflow_anchor = None;
        }
        let anchor = if self.input.multiline
            && same_text
            && (inner.size != self.inner.size
                || scale_changed
                || role_changed
                || self.width != self.wrap_width(inner.size.width, scale))
        {
            self.reflow_anchor.or_else(|| {
                self.paragraph.as_ref().and_then(|p| {
                    let offset = self.scroll.offset.y;
                    let line = p
                        .lines
                        .iter()
                        .rev()
                        .find(|line| line.top as f32 <= offset)?;
                    Some(ReflowAnchor {
                        utf16: line.utf16.start,
                        within_line: offset - line.top as f32,
                        applied_y: offset,
                        bottom: self.scroll.limit().y > 0.0
                            && (offset - self.scroll.limit().y).abs() < 0.5,
                    })
                })
            })
        } else {
            None
        };

        self.outer = layout.frame();
        self.inner = inner;
        self.ancestor_clip = layout.ancestor_clip();
        if self.visible_frame().is_none() || self.input.disabled {
            self.cancel_interaction();
        }
        if scale_changed {
            self.type_scale = type_scale;
        }
        if scale_changed || role_changed {
            self.paragraph = None;
        }
        let scale = if scale.is_finite() {
            scale.max(1.0)
        } else {
            1.0
        };
        let width = self.wrap_width(inner.size.width, scale);
        if self.paragraph.is_none()
            || !same_text
            || self.width != width
            || self.shaped_role != Some(self.role)
        {
            self.navigation = None;
            let measured = self.measured.get_mut().take().filter(|m| {
                m.text == self.input.text
                    && m.role == self.role
                    && m.width == width
                    && m.type_scale == type_scale
            });
            self.paragraph =
                Some(measured.map_or_else(|| shape(&self.input.text, width), |m| m.paragraph));
            self.shaped.clone_from(&self.input.text);
            self.width = width;
            self.shaped_role = Some(self.role);
        }
        let paragraph = self.paragraph.as_ref().expect("layout shapes a paragraph");
        self.scroll.layout(
            inner.size,
            Size::new(
                (paragraph.width as f32 + Stroke::Rule.value()).max(inner.size.width),
                paragraph.height as f32,
            ),
        );
        if let Some(mut anchor) = anchor {
            let target = if anchor.bottom {
                self.scroll.limit().y
            } else {
                paragraph
                    .caret_rect(anchor.utf16, Stroke::Rule.value())
                    .min_y()
                    + anchor.within_line
            };
            self.scroll.scroll_by(0.0, target - self.scroll.offset.y);
            anchor.applied_y = self.scroll.offset.y;
            self.reflow_anchor = Some(anchor);
        }
        if (reveal_after_layout || reveal_composition)
            && !self.input.disabled
            && self.visible_frame().is_some()
        {
            self.reveal_caret_now();
        }
    }

    pub fn visible_frame(&self) -> Option<Rect> {
        match self.ancestor_clip {
            Some(clip) => self.outer.intersection(&clip),
            None if !self.outer.is_empty() => Some(self.outer),
            None => None,
        }
    }
    pub fn ancestor_clip(&self) -> Option<Rect> {
        self.ancestor_clip
    }

    fn navigation_valid(&self, navigation: Navigation) -> bool {
        navigation.revision == self.input.edit_revision()
            && navigation.anchor == self.input.anchor
            && navigation.caret == self.input.caret
            && self.layout_current()
            && self
                .paragraph
                .as_ref()
                .and_then(|p| p.lines.get(navigation.line))
                .is_some_and(|line| {
                    line.utf16.start <= navigation.caret && navigation.caret <= line.utf16.end
                })
    }
    fn layout_current(&self) -> bool {
        self.paragraph.is_some()
            && self.shaped == self.input.text
            && self.shaped_role == Some(self.role)
            && self.width.is_some() == (self.input.multiline && self.wrap)
    }
    fn navigation_line(&self) -> Option<usize> {
        if !self.layout_current() {
            return None;
        }
        if let Some(n) = self.navigation.filter(|n| self.navigation_valid(*n)) {
            return Some(n.line);
        }
        let p = self.paragraph.as_ref()?;
        p.lines
            .iter()
            .position(|line| {
                self.input.caret >= line.utf16.start && self.input.caret < line.utf16.end
            })
            .or_else(|| p.lines.len().checked_sub(1))
    }
    fn visual_line_content_end(&self, line_index: usize) -> Option<usize> {
        let line = self.paragraph.as_ref()?.lines.get(line_index)?;
        if line.has_newline {
            Some(
                self.input
                    .boundaries()
                    .into_iter()
                    .rev()
                    .find(|index| *index >= line.utf16.start && *index < line.utf16.end)
                    .unwrap_or(line.utf16.start),
            )
        } else {
            Some(line.utf16.end)
        }
    }
    fn visual_line_bounds(&self) -> Option<(usize, usize, usize)> {
        let line_index = self.navigation_line()?;
        let line = self.paragraph.as_ref()?.lines.get(line_index)?;
        Some((
            line.utf16.start,
            self.visual_line_content_end(line_index)?,
            line.utf16.end,
        ))
    }
    fn paragraph_backward_target(&self) -> usize {
        let caret = self.input.caret;
        let range = self.input.paragraph_content_range_at(caret);
        if caret > range.start {
            range.start
        } else if range.start == 0 {
            0
        } else {
            self.input.paragraph_content_range_at(range.start - 1).start
        }
    }
    fn rebase_kill_after_ordinary_edit(&self, before: (u64, u64)) {
        let after = self.input.edit_revision();
        if before.0 == after.0 && before.1 != after.1 {
            with_kill_buffer(|buffer| {
                if let Some(buffer) = buffer.borrow_mut().as_mut()
                    && buffer.owner == before.0
                    && buffer.after_epoch == before.1
                {
                    buffer.after_epoch = after.1;
                }
            });
        }
    }
    fn kill_command_range(&mut self, range: Range<usize>, command: KillCommand) -> bool {
        if self.input.read_only || self.input.disabled || self.input.marked.is_some() {
            return false;
        }
        let selection = self.input.selection();
        let range = if selection.is_empty() {
            range
        } else {
            selection
        };
        if range.is_empty() {
            return false;
        }
        let Some(removed) = self.input.text_in_range(range.clone()) else {
            return false;
        };
        let before = self.input.edit_revision();
        let previous = with_kill_buffer(|buffer| buffer.borrow().clone());
        let coalesces = previous.as_ref().is_some_and(|previous| {
            previous.owner == before.0
                && previous.after_epoch == before.1
                && previous.command == Some(command)
        });
        if !self.input.delete_range(range) {
            return false;
        }
        let text = if let Some(previous) = previous.filter(|_| coalesces) {
            match command {
                KillCommand::EndOfLine
                | KillCommand::BeginningOfLine
                | KillCommand::BeginningOfParagraph => removed + &previous.text,
                KillCommand::EndOfParagraph => previous.text + &removed,
            }
        } else {
            removed
        };
        let after = self.input.edit_revision();
        with_kill_buffer(|buffer| {
            *buffer.borrow_mut() = Some(KillBuffer {
                text,
                owner: after.0,
                after_epoch: after.1,
                command: Some(command),
            });
        });
        true
    }
    /// End one editor's consecutive-kill chain without discarding the shared
    /// yank value. The TextField owner calls this only on a real blur edge.
    pub(crate) fn break_kill_sequence(&self) {
        let owner = self.input.edit_revision().0;
        with_kill_buffer(|buffer| {
            if let Some(buffer) = buffer.borrow_mut().as_mut()
                && buffer.owner == owner
            {
                buffer.command = None;
            }
        });
    }
    fn ordinary_delete(&mut self, backward: bool, word: bool) {
        let before = self.input.edit_revision();
        self.input.delete(backward, word);
        self.rebase_kill_after_ordinary_edit(before);
    }
    fn yank(&mut self) -> bool {
        let value = with_kill_buffer(|buffer| {
            buffer
                .borrow()
                .as_ref()
                .map(|buffer| buffer.text.clone())
                .unwrap_or_default()
        });
        self.input.insert_kill_value(&value)
    }
    fn delete_selection(&mut self) {
        if !self.input.selection().is_empty() {
            let before = self.input.edit_revision();
            self.input.delete(true, false);
            self.rebase_kill_after_ordinary_edit(before);
        }
    }
    fn move_visual(&mut self, direction: isize, edge: bool, extend: bool) -> Option<()> {
        if !self.input.multiline && !edge {
            return None;
        }
        if !self.input.multiline {
            self.navigation = None;
            self.input
                .select(if direction < 0 { 0 } else { self.input.len() }, extend);
            return Some(());
        }
        let current = self.navigation_line()?;
        let p = self.paragraph.as_ref()?;
        let line_index = if edge {
            current
        } else {
            current
                .saturating_add_signed(direction)
                .min(p.lines.len() - 1)
        };
        let line = &p.lines[line_index];
        let x = self
            .navigation
            .filter(|n| self.navigation_valid(*n))
            .map_or_else(
                || self.caret_doc(self.input.caret).min_x(),
                |n| n.preferred_x,
            );
        let target = if edge {
            if direction < 0 {
                line.utf16.start
            } else {
                self.visual_line_content_end(line_index)?
            }
        } else {
            p.hit_test(Point::new(x, (line.top + line.height / 2.) as f32))
        };
        let goal_x = if edge {
            line.carets
                .iter()
                .find(|(i, _)| *i == target)
                .map_or(line.width as f32, |(_, x)| *x as f32)
        } else {
            x
        };
        self.input.select(target, extend);
        self.navigation = Some(Navigation {
            revision: self.input.edit_revision(),
            anchor: self.input.anchor,
            caret: self.input.caret,
            line: line_index,
            preferred_x: goal_x,
        });
        Some(())
    }
    fn move_page(&mut self, direction: isize, extend: bool) -> Option<()> {
        if !self.input.multiline {
            self.navigation = None;
            self.input
                .select(if direction < 0 { 0 } else { self.input.len() }, extend);
            return Some(());
        }
        let current = self.navigation_line()?;
        let p = self.paragraph.as_ref()?;
        let x = self
            .navigation
            .filter(|n| self.navigation_valid(*n))
            .map_or_else(
                || self.caret_doc(self.input.caret).min_x(),
                |n| n.preferred_x,
            );
        let page_h = self.inner.size.height.max(1.0) as f64;
        let current_top = p.lines[current].top;
        let target_y = if direction < 0 {
            (current_top - page_h).max(0.0)
        } else {
            current_top + page_h
        };
        let line_index = if direction < 0 {
            p.lines
                .iter()
                .position(|l| l.top + l.height >= target_y)
                .unwrap_or(0)
                .min(current.saturating_sub(1))
        } else {
            p.lines
                .iter()
                .rposition(|l| l.top <= target_y)
                .unwrap_or(p.lines.len() - 1)
                .max((current + 1).min(p.lines.len() - 1))
        };
        let line = &p.lines[line_index];
        let target = p.hit_test(Point::new(x, (line.top + line.height / 2.) as f32));
        self.input.select(target, extend);
        self.navigation = Some(Navigation {
            revision: self.input.edit_revision(),
            anchor: self.input.anchor,
            caret: self.input.caret,
            line: line_index,
            preferred_x: x,
        });
        Some(())
    }
    fn visual_navigation(&self, point: Point, caret: usize) -> Option<(usize, f32)> {
        if !self.layout_current() {
            return None;
        }
        let paragraph = self.paragraph.as_ref()?;
        let y = point.y - self.origin().y;
        let (index, line) = paragraph
            .lines
            .iter()
            .enumerate()
            .find(|(_, line)| f64::from(y) < line.top + line.height)
            .or_else(|| paragraph.lines.iter().enumerate().next_back())?;
        let x = line
            .carets
            .iter()
            .find(|(i, _)| *i == caret)
            .map_or(line.width, |(_, x)| *x);
        Some((index, x as f32))
    }
    fn select_visual_point(&mut self, point: Point, extend: bool) {
        self.input.select(self.hit_drag(point), extend);
        self.navigation =
            self.visual_navigation(point, self.input.caret)
                .map(|(line, preferred_x)| Navigation {
                    revision: self.input.edit_revision(),
                    anchor: self.input.anchor,
                    caret: self.input.caret,
                    line,
                    preferred_x,
                });
    }

    /// Standard editing commands over the original input/paragraph. Some(bool)
    /// means handled, with bool describing a visible/editor change. Unknown or
    /// geometry-stale commands return None without applying a guessed move.
    /// Arrange/refresh text before visual navigation; ContentHost::event_with_text
    /// supplies that barrier using the caller's existing shaping backend.
    /// Marked text remains owned by IME except explicit Cancel/Undo/Redo.
    pub fn command(&mut self, command: TextEditCommand) -> Option<bool> {
        if self.input.disabled
            || (self.input.marked.is_some()
                && !matches!(
                    command,
                    TextEditCommand::CancelOperation
                        | TextEditCommand::Undo
                        | TextEditCommand::Redo
                ))
        {
            return None;
        }
        let before = (
            self.input.text.clone(),
            self.input.anchor,
            self.input.caret,
            self.input.marked.clone(),
        );
        let caret = self.caret();
        let scroll_before = self.scroll.offset;
        let mut suppress_reveal = false;
        let extend = command.extends_selection();
        match command {
            TextEditCommand::MoveToBeginningOfLine
            | TextEditCommand::MoveToBeginningOfLineAndModifySelection => {
                self.move_visual(-1, true, extend)?;
            }
            TextEditCommand::MoveToEndOfLine
            | TextEditCommand::MoveToEndOfLineAndModifySelection => {
                self.move_visual(1, true, extend)?;
            }
            TextEditCommand::MoveToBeginningOfParagraph
            | TextEditCommand::MoveToBeginningOfParagraphAndModifySelection => {
                self.navigation = None;
                let range = self.input.paragraph_content_range_at(self.input.caret);
                self.input.select(range.start, extend);
            }
            TextEditCommand::MoveToEndOfParagraph
            | TextEditCommand::MoveToEndOfParagraphAndModifySelection => {
                self.navigation = None;
                let range = self.input.paragraph_content_range_at(self.input.caret);
                self.input.select(range.end, extend);
            }
            TextEditCommand::MoveParagraphBackwardAndModifySelection => {
                self.navigation = None;
                let target = self.paragraph_backward_target();
                self.input.select(target, extend);
            }
            TextEditCommand::MoveParagraphForwardAndModifySelection => {
                self.navigation = None;
                let target = self.input.paragraph_range_at(self.input.caret).end;
                self.input.select(target, extend);
            }
            TextEditCommand::MoveUp | TextEditCommand::MoveUpAndModifySelection => {
                self.move_visual(-1, false, extend)?;
            }
            TextEditCommand::MoveDown | TextEditCommand::MoveDownAndModifySelection => {
                self.move_visual(1, false, extend)?;
            }
            TextEditCommand::PageUp | TextEditCommand::PageUpAndModifySelection => {
                self.move_page(-1, extend)?;
            }
            TextEditCommand::PageDown | TextEditCommand::PageDownAndModifySelection => {
                self.move_page(1, extend)?;
            }
            TextEditCommand::ScrollToBeginningOfDocument => {
                if self.scroll.limit().y > 0.0 {
                    suppress_reveal = true;
                    let dy = -self.scroll.offset.y;
                    self.scroll.scroll_by(0.0, dy);
                } else {
                    self.navigation = None;
                    self.input.select(0, false);
                }
            }
            TextEditCommand::ScrollToEndOfDocument => {
                let limit_y = self.scroll.limit().y;
                if limit_y > 0.0 {
                    suppress_reveal = true;
                    let dy = limit_y - self.scroll.offset.y;
                    self.scroll.scroll_by(0.0, dy);
                } else {
                    self.navigation = None;
                    self.input.select(self.input.len(), false);
                }
            }
            TextEditCommand::CenterSelectionInVisibleArea => {
                suppress_reveal = true;
                if self.scroll.limit().y > 0.0 {
                    let caret_doc = self.caret_doc(self.input.caret);
                    let target_y = caret_doc.center().y - self.inner.size.height * 0.5;
                    self.scroll.scroll_by(0.0, target_y - self.scroll.offset.y);
                }
            }
            TextEditCommand::SelectAll => {
                self.navigation = None;
                self.input.select_all();
            }
            TextEditCommand::SelectLine => {
                let (start, _, end) = self.visual_line_bounds()?;
                self.navigation = None;
                self.input.select_range(start..end);
            }
            TextEditCommand::SelectParagraph => {
                self.navigation = None;
                let range = self.input.paragraph_range_at(self.input.caret);
                self.input.select_range(range);
            }
            TextEditCommand::MoveToBeginningOfDocument
            | TextEditCommand::MoveToBeginningOfDocumentAndModifySelection => {
                self.navigation = None;
                self.input.select(0, extend);
            }
            TextEditCommand::MoveToEndOfDocument
            | TextEditCommand::MoveToEndOfDocumentAndModifySelection => {
                self.navigation = None;
                self.input.select(self.input.len(), extend);
            }
            TextEditCommand::MoveLeft | TextEditCommand::MoveLeftAndModifySelection => {
                self.navigation = None;
                self.input.move_by(-1, extend, false);
            }
            TextEditCommand::MoveRight | TextEditCommand::MoveRightAndModifySelection => {
                self.navigation = None;
                self.input.move_by(1, extend, false);
            }
            TextEditCommand::MoveWordLeft | TextEditCommand::MoveWordLeftAndModifySelection => {
                self.navigation = None;
                self.input.move_by(-1, extend, true);
            }
            TextEditCommand::MoveWordRight | TextEditCommand::MoveWordRightAndModifySelection => {
                self.navigation = None;
                self.input.move_by(1, extend, true);
            }
            TextEditCommand::DeleteBackward => {
                self.navigation = None;
                self.ordinary_delete(true, false);
            }
            TextEditCommand::DeleteBackwardDecomposing => {
                self.navigation = None;
                let before = self.input.edit_revision();
                self.input.delete_backward_by_decomposing_previous();
                self.rebase_kill_after_ordinary_edit(before);
            }
            TextEditCommand::DeleteForward => {
                self.navigation = None;
                self.ordinary_delete(false, false);
            }
            TextEditCommand::DeleteSelection => {
                self.navigation = None;
                self.delete_selection();
            }
            TextEditCommand::Transpose => {
                self.navigation = None;
                self.input.transpose();
            }
            TextEditCommand::DeleteToBeginningOfLine => {
                if self.input.selection().is_empty() {
                    let (start, _, _) = self.visual_line_bounds()?;
                    self.navigation = None;
                    self.kill_command_range(start..self.input.caret, KillCommand::BeginningOfLine);
                } else {
                    self.navigation = None;
                    self.kill_command_range(0..0, KillCommand::BeginningOfLine);
                }
            }
            TextEditCommand::DeleteToEndOfLine => {
                if self.input.selection().is_empty() {
                    let (_, content_end, native_end) = self.visual_line_bounds()?;
                    let paragraph = self.input.paragraph_range_at(self.input.caret);
                    let paragraph_contents =
                        self.input.paragraph_content_range_at(self.input.caret);
                    let crlf_terminated_hard_line = native_end > content_end
                        && paragraph.end.saturating_sub(paragraph_contents.end) == 2;
                    let end = if self.input.caret == content_end || crlf_terminated_hard_line {
                        native_end
                    } else {
                        content_end
                    };
                    self.navigation = None;
                    self.kill_command_range(self.input.caret..end, KillCommand::EndOfLine);
                } else {
                    self.navigation = None;
                    self.kill_command_range(0..0, KillCommand::EndOfLine);
                }
            }
            TextEditCommand::DeleteToBeginningOfParagraph => {
                let range = self.input.paragraph_content_range_at(self.input.caret);
                self.navigation = None;
                self.kill_command_range(
                    range.start..self.input.caret,
                    KillCommand::BeginningOfParagraph,
                );
            }
            TextEditCommand::DeleteToEndOfParagraph => {
                let contents = self.input.paragraph_content_range_at(self.input.caret);
                let paragraph = self.input.paragraph_range_at(self.input.caret);
                let separator_len = paragraph.end.saturating_sub(contents.end);
                let end = if self.input.caret == contents.end && separator_len == 2 {
                    self.input.caret
                } else if self.input.caret == contents.end {
                    paragraph.end
                } else {
                    contents.end
                };
                self.navigation = None;
                self.kill_command_range(self.input.caret..end, KillCommand::EndOfParagraph);
            }
            TextEditCommand::DeleteWordBackward => {
                self.navigation = None;
                self.ordinary_delete(true, true);
            }
            TextEditCommand::DeleteWordForward => {
                self.navigation = None;
                self.ordinary_delete(false, true);
            }
            TextEditCommand::Undo => {
                self.navigation = None;
                self.input.undo();
            }
            TextEditCommand::Redo => {
                self.navigation = None;
                self.input.redo();
            }
            TextEditCommand::CancelOperation => {
                self.navigation = None;
                self.input.cancel_composition();
            }
            TextEditCommand::InsertNewline
            | TextEditCommand::InsertLineBreak
            | TextEditCommand::InsertNewlineIgnoringFieldEditor => {
                self.navigation = None;
                if self.input.multiline {
                    self.input.insert("\n", None);
                }
            }
            TextEditCommand::InsertTabIgnoringFieldEditor => {
                self.navigation = None;
                if self.input.multiline {
                    self.input.insert("\t", None);
                }
            }
            TextEditCommand::Yank => {
                self.navigation = None;
                self.yank();
            }
            _ => return None,
        }
        if self.input.marked.is_none() {
            self.clauses.clear();
        }
        let changed = before
            != (
                self.input.text.clone(),
                self.input.anchor,
                self.input.caret,
                self.input.marked.clone(),
            )
            || caret != self.caret()
            || scroll_before != self.scroll.offset;
        if changed && !suppress_reveal {
            self.reveal();
        }
        Some(changed)
    }

    /// Minimum frame height for this text role at a chosen global type scale.
    /// Field presentation preserves the token minimum and input insets.
    /// Content presentation uses only the semantic line metric.
    pub fn minimum_outer_height(&self, type_scale: f32) -> f32 {
        let scale = if type_scale.is_finite() {
            type_scale.max(1.0)
        } else {
            1.0
        };
        let insets = self.content_insets();
        let height = self.role.style().line_height * scale + insets.top + insets.bottom;
        if self.presentation == TextSurfacePresentation::Content {
            height
        } else {
            let min_h = self.min_height_override.unwrap_or_else(|| {
                proposal::metric("size", "size-button-md").expect("JSON metric")
            });
            height.max(min_h)
        }
    }

    fn wrap_width(&self, inner_width: f32, scale: f32) -> Option<f32> {
        let scale = if scale.is_finite() { scale.max(1.) } else { 1. };
        (self.input.multiline && self.wrap)
            .then_some(((inner_width * scale).floor() / scale).max(1.))
    }

    /// Intrinsic height using the same text role, padding and snapped wrapping
    /// width as layout. Measurement does not mutate editing, scrolling, reading
    /// anchors or the currently arranged paragraph/geometry.
    pub fn measured_outer_height(
        &self,
        width: f32,
        scale: f32,
        type_scale: f32,
        mut shape: impl FnMut(&str, Option<f32>) -> Rc<Paragraph>,
    ) -> f32 {
        let insets = self.content_insets();
        let width = self.wrap_width((width - insets.left - insets.right).max(0.), scale);
        let arranged = self.paragraph.as_ref().filter(|_| {
            self.shaped == self.input.text
                && self.shaped_role == Some(self.role)
                && self.width == width
                && self.type_scale == type_scale
        });
        let paragraph = if let Some(paragraph) = arranged {
            paragraph.clone()
        } else {
            let cached = self
                .measured
                .borrow()
                .as_ref()
                .filter(|m| {
                    m.text == self.input.text
                        && m.role == self.role
                        && m.width == width
                        && m.type_scale == type_scale
                })
                .map(|m| m.paragraph.clone());
            if let Some(paragraph) = cached {
                paragraph
            } else {
                // No interior borrow held across the application's font callback.
                let paragraph = shape(&self.input.text, width);
                *self.measured.borrow_mut() = Some(MeasuredParagraph {
                    text: self.input.text.clone(),
                    role: self.role,
                    width,
                    type_scale,
                    paragraph: paragraph.clone(),
                });
                paragraph
            }
        };
        (paragraph.height as f32 + insets.top + insets.bottom)
            .max(self.minimum_outer_height(type_scale))
    }

    pub fn contains_visible(&self, point: Point) -> bool {
        self.visible_frame()
            .is_some_and(|frame| frame.contains(point))
    }

    pub fn caret_doc(&self, index: usize) -> Rect {
        if index == self.input.caret
            && let Some(navigation) = self.navigation.filter(|n| self.navigation_valid(*n))
            && let Some(line) = self
                .paragraph
                .as_ref()
                .and_then(|p| p.lines.get(navigation.line))
        {
            let x = line
                .graphemes
                .iter()
                .find(|g| g.start == index)
                .map(|g| g.x_start)
                .or_else(|| {
                    (index == line.utf16.end)
                        .then(|| line.graphemes.last().map(|g| g.x_end))
                        .flatten()
                })
                .or_else(|| {
                    line.carets
                        .iter()
                        .find(|(i, _)| *i == index)
                        .map(|(_, x)| *x)
                })
                .unwrap_or(line.width);
            return Rect::new(
                x as f32,
                line.top as f32,
                Stroke::Rule.value(),
                line.height as f32,
            );
        }
        self.paragraph.as_ref().map_or(Rect::default(), |p| {
            p.caret_rect(index, Stroke::Rule.value())
        })
    }

    pub(crate) fn should_center_vertically(&self, paragraph_height: f32) -> bool {
        !self.input.multiline
            || (self.center_when_shorter
                && paragraph_height.is_finite()
                && paragraph_height < self.inner.size.height)
    }

    pub fn origin(&self) -> Point {
        let base = self.paragraph.as_ref().map_or(self.inner.origin, |p| {
            p.origin_in(self.inner, self.should_center_vertically(p.height as f32))
        });
        let doc_origin = self.geometry().content_origin();
        let alignment = if !self.input.multiline && self.alignment != TextSurfaceAlignment::Leading
        {
            self.paragraph.as_ref().map_or(0., |p| {
                (self.inner.size.width - p.width as f32 - Stroke::Rule.value()).max(0.)
                    * if self.alignment == TextSurfaceAlignment::Center {
                        0.5
                    } else {
                        1.0
                    }
            })
        } else {
            0.
        };
        Point::new(
            base.x + alignment + doc_origin.x - self.inner.origin.x,
            base.y + doc_origin.y - self.inner.origin.y,
        )
    }

    pub fn caret(&self) -> Rect {
        let caret = self.caret_doc(self.input.caret);
        let origin = self.origin();
        caret.offset(origin.x, origin.y)
    }

    /// Hit testing is limited to the effective visible viewport, including all
    /// ancestors and bounce blank space.
    pub fn hit(&self, point: Point) -> Option<usize> {
        if !self
            .visible_content()
            .is_some_and(|clip| clip.contains(point))
        {
            return None;
        }
        let origin = self.origin();
        self.paragraph
            .as_ref()
            .map(|p| p.hit_test(Point::new(point.x - origin.x, point.y - origin.y)))
    }

    /// Selection drags retain pointer capture outside the clip and extend from
    /// the nearest document edge.
    pub fn hit_drag(&self, point: Point) -> usize {
        let origin = self.origin();
        let doc = Point::new(point.x - origin.x, point.y - origin.y);
        self.paragraph.as_ref().map_or(0, |p| p.hit_test(doc))
    }

    pub fn selection_rects(&self, range: Range<usize>) -> Vec<Rect> {
        let Some(paragraph) = &self.paragraph else {
            return Vec::new();
        };
        let origin = self.origin();
        let Some(clip) = self.visible_content() else {
            return Vec::new();
        };
        paragraph
            .selection_rects(range, self.inner.offset(-origin.x, -origin.y))
            .into_iter()
            // Preserve the original typographic baseline. Scene clipping trims
            // visible pixels; pre-trimming could move IME underline baselines.
            .map(|rect| rect.offset(origin.x, origin.y))
            .filter(|rect| rect.intersection(&clip).is_some())
            .collect()
    }

    pub fn track(&self, vertical: bool) -> Rect {
        let thickness = proposal::SCROLLBAR_WIDTH;
        if vertical {
            Rect::new(
                self.outer.max_x() - thickness - proposal::SCROLLBAR_INSET,
                self.inner.min_y(),
                thickness,
                self.inner.size.height,
            )
        } else {
            Rect::new(
                self.inner.min_x(),
                self.outer.max_y() - thickness - proposal::SCROLLBAR_INSET,
                self.inner.size.width,
                thickness,
            )
        }
    }

    /// Whether the existing reveal entry point will scroll the current caret.
    /// Suppression is consumed only by the real effect, never by preparation.
    pub(crate) fn caret_reveal_allowed(&self) -> bool {
        !self.scrollbar_pointer_active
            && self.scroll.dragging_axis().is_none()
            && !self.scrollbar_reveal_suppressed
    }

    fn reveal_caret_now(&mut self) {
        self.scroll.reveal(self.caret_doc(self.input.caret));
        if let Some(vis) = self.visible_content()
            && vis != self.inner
        {
            let caret = self.caret();
            let dx = if caret.max_x() > vis.max_x() {
                caret.max_x() - vis.max_x()
            } else if caret.min_x() < vis.min_x() {
                caret.min_x() - vis.min_x()
            } else {
                0.0
            };
            let dy = if caret.max_y() > vis.max_y() {
                caret.max_y() - vis.max_y()
            } else if caret.min_y() < vis.min_y() {
                caret.min_y() - vis.min_y()
            } else {
                0.0
            };
            if dx != 0.0 || dy != 0.0 {
                self.scroll.scroll_by(dx, dy);
            }
        }
    }

    pub fn reveal(&mut self) {
        // Scrollbar thumb drags and track paging take precedence over the
        // stale insertion caret, including explicit reveals during the gesture.
        if self.scrollbar_pointer_active || self.scroll.dragging_axis().is_some() {
            return;
        }
        if self.scrollbar_reveal_suppressed {
            self.scrollbar_reveal_suppressed = false;
            return;
        }
        self.reveal_caret_now();
        self.pending_reveal = (self.paragraph.is_none() || self.shaped != self.input.text)
            .then_some(self.scroll.offset);
    }

    /// Snapshot of pointer interaction using the existing hit geometry and
    /// selection/scroll capture. `None` means the pointer is not hovering;
    /// capture remains pressed outside the frame until release or cancellation.
    /// Read-only text remains selectable. Disabled text reports neither state.
    ///
    /// Hover/press preserve input paint: feedback comes from the independent
    /// focus, caret, selection and scrollbar, never Button activation/appearance.
    /// Focus remains a host input to `draw`, not owned by this pointer snapshot.
    /// Hosts call `cancel_interaction` on blur, disable, deactivation or unmount.
    pub fn pointer_state(&self, point: Option<Point>) -> ControlState {
        ControlState {
            hovered: !self.input.disabled && point.is_some_and(|p| self.contains_visible(p)),
            pressed: !self.input.disabled && self.pointer_dragging,
            disabled: self.input.disabled,
            error: self.error,
            ..ControlState::default()
        }
    }

    /// Decide on the original input/paragraph without selecting, unmarking,
    /// pausing a reader, scrolling or acquiring capture.
    pub(crate) fn prepare_pointer_down(
        &self,
        point: Point,
        shift: bool,
        click_count: u32,
        minimum_thumb: f32,
    ) -> Option<PreparedTextPointer> {
        let accepted = self.contains_visible(point) && !self.input.disabled;
        let mut selection = None;
        let mut navigation = None;
        let mut scrollbar = None;
        if accepted {
            if !self.input.can_unmark() {
                return None;
            }
            for vertical in [true, false] {
                if let Some(decision) = self.scroll.prepare_pointer_down(
                    point,
                    vertical,
                    self.track(vertical).inset(-Spacing::Micro.value()),
                    minimum_thumb,
                ) {
                    scrollbar = Some(decision);
                    break;
                }
            }
            if scrollbar.is_none() {
                let (mut anchor, mut caret) =
                    self.input.point_selection(self.hit_drag(point), shift);
                let mut steps = 1;
                if click_count >= 3 {
                    let range = self.input.paragraph_range_at(caret);
                    anchor = range.start;
                    caret = range.end;
                    steps += 1;
                } else if click_count == 2 {
                    let range = self.input.word_range_at(self.selection_hit(point, caret));
                    anchor = range.start;
                    caret = range.end;
                    steps += 1;
                } else {
                    navigation = self.visual_navigation(point, caret);
                }
                if !self
                    .input
                    .can_advance_edit_epochs(steps + self.input.unmark_epoch_steps())
                {
                    return None;
                }
                selection = Some((anchor, caret, steps));
            }
        }
        // Selection application clears one-shot suppression; an existing
        // scrollbar gesture still keeps priority over caret reveal.
        let reveal = accepted
            && !self.scrollbar_pointer_active
            && self.scroll.dragging_axis().is_none()
            && scrollbar.is_none();
        let focus_rect = if let Some(decision) = &scrollbar {
            let caret = if self.input.unmark_epoch_steps() > 0 {
                self.decided_selection_focus_rect(self.input.caret, None, false)
            } else {
                self.caret()
            };
            let before = self.scroll.visual_offset();
            let after = decision.visual_offset();
            Some(caret.offset(before.x - after.x, before.y - after.y))
        } else {
            selection
                .map(|(_, caret, _)| self.decided_selection_focus_rect(caret, navigation, reveal))
        };
        Some(PreparedTextPointer {
            input: self.input.action_snapshot(),
            geometry: (
                self.outer,
                self.inner,
                self.ancestor_clip,
                self.scroll.visual_offset(),
                self.paragraph
                    .as_ref()
                    .map(|p| ParagraphIdentity(p.clone())),
            ),
            interaction: (
                self.pointer_dragging,
                self.scrollbar_pointer_active,
                self.scrollbar_reveal_suppressed,
                self.pending_reveal,
            ),
            point,
            click_count,
            selection,
            scrollbar,
            navigation,
            accepted,
            reveal,
            focus_rect,
        })
    }
    pub(crate) fn decided_selection_focus_rect(
        &self,
        caret: usize,
        navigation: Option<(usize, f32)>,
        reveal: bool,
    ) -> Rect {
        let doc = navigation
            .and_then(|(line, _)| self.paragraph.as_ref()?.lines.get(line))
            .map_or_else(
                || {
                    self.paragraph.as_ref().map_or(Rect::default(), |p| {
                        p.caret_rect(caret, Stroke::Rule.value())
                    })
                },
                |line| {
                    Rect::new(
                        line.carets
                            .iter()
                            .find(|(i, _)| *i == caret)
                            .map_or(line.width, |(_, x)| *x) as f32,
                        line.top as f32,
                        Stroke::Rule.value(),
                        line.height as f32,
                    )
                },
            );
        // Reuse the original ScrollView reducer on a value copy for exactly
        // its existing nearest-caret policy, without introducing another plan.
        let mut scroll = self.scroll.clone();
        if reveal {
            scroll.reveal(doc);
        }
        let origin = self.origin();
        doc.offset(
            origin.x + self.scroll.offset.x - scroll.offset.x,
            origin.y + self.scroll.offset.y - scroll.offset.y,
        )
    }
    pub(crate) fn apply_pointer_down(&mut self, decision: PreparedTextPointer) {
        if !decision.accepted {
            return;
        }
        self.scrollbar_reveal_suppressed = false;
        if let Some(scrollbar) = decision.scrollbar {
            self.input.unmark();
            self.scroll.apply_pointer_down(scrollbar);
            self.scrollbar_pointer_active = true;
            self.pointer_drag_origin = None;
            self.pointer_drag_crossed_dead_zone = false;
            self.pointer_click_count = 0;
            self.pointer_base_range = 0..0;
        } else if let Some((anchor, caret, steps)) = decision.selection {
            self.input
                .apply_decided_selection(anchor, caret, steps, true);
            self.navigation = decision.navigation.map(|(line, preferred_x)| Navigation {
                revision: self.input.edit_revision(),
                anchor,
                caret,
                line,
                preferred_x,
            });
            self.scrollbar_pointer_active = false;
            self.pointer_drag_origin = Some(decision.point);
            self.pointer_drag_crossed_dead_zone = false;
            self.pointer_click_count = decision.click_count.max(1);
            self.pointer_base_range = anchor.min(caret)..anchor.max(caret);
        }
        self.pointer_dragging = true;
    }
    pub fn pointer_down(
        &mut self,
        point: Point,
        shift: bool,
        click_count: u32,
        minimum_thumb: f32,
    ) -> Option<bool> {
        let decision = self.prepare_pointer_down(point, shift, click_count, minimum_thumb)?;
        let accepted = decision.accepted;
        self.apply_pointer_down(decision);
        accepted.then_some(true)
    }

    /// Resolve the glyph under the pointer using the existing shaped selection
    /// rectangles. A nearest caret can be the end of the preceding grapheme or
    /// the start of the next one; word selection must not confuse those cases.
    fn selection_hit(&self, point: Point, caret: usize) -> usize {
        let boundaries = self.input.boundaries();
        if let Some(paragraph) = &self.paragraph {
            let origin = self.origin();
            let doc = Point::new(point.x - origin.x, point.y - origin.y);
            for pair in boundaries
                .windows(2)
                .filter(|pair| pair[0] <= caret && caret <= pair[1])
            {
                if paragraph
                    .selection_rects(pair[0]..pair[1], self.inner.offset(-origin.x, -origin.y))
                    .iter()
                    .any(|rect| rect.contains(doc))
                {
                    return pair[0];
                }
            }
        }
        if caret == self.input.len() {
            boundaries.into_iter().rev().nth(1).unwrap_or(0)
        } else {
            caret
        }
    }

    pub fn pointer_drag(&mut self, point: Point, minimum_thumb: f32) -> bool {
        if self.input.disabled {
            self.cancel_interaction();
            return false;
        }
        if !self.pointer_dragging {
            return false;
        }
        if let Some(vertical) = self.scroll.dragging_axis() {
            return self.scroll.pointer_drag(
                point,
                self.track(vertical).inset(-Spacing::Micro.value()),
                minimum_thumb,
            );
        }
        if self.scrollbar_pointer_active {
            // Track paging is a one-shot scroll action, not a text selection
            // gesture after the pointer leaves the track.
            return false;
        }
        if self.pointer_click_count <= 1 && !self.pointer_drag_crossed_dead_zone {
            if let Some(origin) = self.pointer_drag_origin {
                let dx = point.x - origin.x;
                let dy = point.y - origin.y;
                if dx * dx + dy * dy < POINTER_DRAG_DEAD_ZONE_PT * POINTER_DRAG_DEAD_ZONE_PT {
                    return false;
                }
            }
            self.pointer_drag_crossed_dead_zone = true;
        }
        if self.pointer_click_count >= 2 {
            let hit = self.hit_drag(point);
            let target_range = if self.pointer_click_count >= 3 {
                self.input.paragraph_range_at(hit)
            } else {
                self.input.word_range_at(self.selection_hit(point, hit))
            };
            let base = &self.pointer_base_range;
            let (anchor, caret) = if target_range.start < base.start {
                (base.end, target_range.start)
            } else if target_range.end > base.end {
                (base.start, target_range.end)
            } else {
                (base.start, base.end)
            };
            if self.input.anchor != anchor || self.input.caret != caret {
                self.input.apply_decided_selection(anchor, caret, 1, false);
            }
            self.navigation =
                self.visual_navigation(point, self.input.caret)
                    .map(|(line, preferred_x)| Navigation {
                        revision: self.input.edit_revision(),
                        anchor: self.input.anchor,
                        caret: self.input.caret,
                        line,
                        preferred_x,
                    });
        } else {
            self.select_visual_point(point, true);
        }
        self.reveal();
        true
    }

    /// Whether the original text or scrollbar gesture still owns capture.
    pub(crate) fn pointer_active(&self) -> bool {
        self.pointer_dragging
            || self.scrollbar_pointer_active
            || self.scroll.dragging_axis().is_some()
    }

    pub fn pointer_up(&mut self) {
        self.pointer_dragging = false;
        self.pointer_drag_origin = None;
        self.pointer_drag_crossed_dead_zone = false;
        self.pointer_click_count = 0;
        self.pointer_base_range = 0..0;
        self.scrollbar_reveal_suppressed = self.scrollbar_pointer_active;
        self.scrollbar_pointer_active = false;
        self.scroll.pointer_up();
    }

    /// End pointer capture and any in-progress scroll gesture on blur,
    /// deactivation, or disabling. Selection and text contents are preserved.
    pub fn cancel_interaction(&mut self) {
        self.pointer_dragging = false;
        self.pointer_drag_origin = None;
        self.pointer_drag_crossed_dead_zone = false;
        self.pointer_click_count = 0;
        self.pointer_base_range = 0..0;
        self.scrollbar_pointer_active = false;
        self.scrollbar_reveal_suppressed = false;
        self.scroll.cancel();
    }

    /// Apply one translated native wheel event to this surface. A non-precise
    /// wheel at an edge can bubble to an enclosing page; precise gestures keep
    /// their elastic response and remain consumed.
    #[allow(clippy::too_many_arguments)]
    pub fn wheel_at(
        &mut self,
        point: Point,
        delta: Point,
        precise: bool,
        begin: bool,
        end: bool,
        momentum: bool,
        time: f64,
        shift: bool,
    ) -> Option<bool> {
        self.wheel_at_with_capture(
            point, delta, precise, begin, end, momentum, time, shift, false,
        )
    }

    /// Continue a precise scroll gesture that this surface already captured.
    /// Native gesture routing may keep delivering changed, ended, cancelled,
    /// or momentum events after the pointer has moved outside the viewport.
    /// The caller must only use this after routing through its retained gesture
    /// target; an initial hit must use [`Self::wheel_at`].
    #[allow(clippy::too_many_arguments)]
    pub fn wheel_captured_at(
        &mut self,
        point: Point,
        delta: Point,
        precise: bool,
        begin: bool,
        end: bool,
        momentum: bool,
        time: f64,
        shift: bool,
    ) -> Option<bool> {
        self.wheel_at_with_capture(
            point, delta, precise, begin, end, momentum, time, shift, true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn wheel_at_with_capture(
        &mut self,
        point: Point,
        delta: Point,
        precise: bool,
        begin: bool,
        end: bool,
        momentum: bool,
        time: f64,
        shift: bool,
        captured: bool,
    ) -> Option<bool> {
        if self.scroll.scroll_policy() == (ScrollPolicy::Disabled, ScrollPolicy::Disabled) {
            // A non-scrolling text block cannot retain a trackpad gesture that
            // belongs to its parent document viewport.
            return None;
        }
        if !captured && !self.contains_visible(point) {
            return None;
        }
        let step = if precise {
            1.0
        } else {
            proposal::metric("size", "size-row-height").expect("JSON metric")
        };
        let mut x = -delta.x * step;
        let mut y = -delta.y * step;
        if shift {
            x += y;
            y = 0.0;
        }
        let before = self.scroll.offset;
        let changed = self
            .scroll
            .wheel_at(Point::new(x, y), precise, begin, end, momentum, time);
        if !changed && before == self.scroll.offset && !precise {
            None
        } else {
            self.pending_reveal = None;
            Some(changed)
        }
    }

    pub fn draw<R: TextSurfaceTextRenderer + ?Sized>(
        &self,
        renderer: &mut R,
        scene: &mut Scene,
        theme: impl Into<tekes_ui_tokens::Palette>,
        focused: bool,
        caret_on: bool,
    ) {
        let theme = theme.into();
        let container =
            ContainerLayout::new(self.outer, Insets::ZERO, Insets::ZERO, self.ancestor_clip);
        let Some(frame_clip) = container.visible_clip() else {
            return;
        };
        let background_clip = container.background_paint_clip();
        if let Some(background_clip) = background_clip {
            scene.push_clip(background_clip);
        }
        if self.presentation == TextSurfacePresentation::Field {
            // Normal themes render a refined resting border (`input-border`) and
            // step the field's own border to a single 1.5pt neutral stroke
            // (`border-focused`, or `status-failed` on error) when focused.
            // Increased-contrast themes retain >=3:1 resting borders and a 2pt
            // opaque `border-focused` (or `status-failed`) contour. When
            // `palette.focus_ring_visible()` is false, editing focus stays active
            // without altering the resting border.
            let editing_focus = focused && !self.input.disabled && theme.focus_ring_visible();
            let radius = proposal::metric("radius", "radius-input").expect("JSON radius");
            let fill = color(
                if self.input.read_only {
                    "surface-1"
                } else {
                    "input-surface"
                },
                theme,
            );
            let is_increased = theme.theme.contrast == tekes_ui_tokens::Contrast::Increased;
            let boundary = if self.error {
                proposal::control_boundary("error", theme.theme).expect("JSON text error boundary")
            } else if editing_focus {
                "border-focused"
            } else {
                proposal::control_boundary("required-input", theme.theme)
                    .expect("JSON text boundary role")
            };
            let border_width = if editing_focus {
                if is_increased {
                    proposal::metric("stroke", "c-focus-width").expect("input focus width")
                } else {
                    crate::paint::focus_stroke_width()
                }
            } else {
                Stroke::Rule.value()
            };
            if editing_focus && !is_increased && !self.error {
                crate::paint::push_focus_halo(
                    scene,
                    self.outer,
                    tekes_ui_scene::CornerRadii::uniform(radius),
                    0.0,
                    crate::paint::focus_halo_width(),
                    crate::paint::focus_halo_ink(theme),
                );
            }
            scene.push_quad(
                Quad::new(self.outer, fill)
                    .with_corner_radius(radius)
                    .with_border(border_width, color(boundary, theme)),
            );
        } else if focused && self.focus_visible && !self.input.disabled && !self.delegate_focus_ring
        {
            // Standalone Content focus uses concentric/rounded corners and glyph
            // clearance rather than a sharp radius=0 box hugging text bounds.
            let radius = self
                .content_focus_radius
                .unwrap_or_else(|| proposal::metric("radius", "radius-badge").unwrap_or(4.0));
            let clearance = self.content_focus_clearance.max(0.0);
            let focus_rect = if clearance > 0.0 {
                self.outer.inset(-clearance)
            } else {
                self.outer
            };
            crate::paint::focus_ring(scene, focus_rect, theme, radius);
        }
        if background_clip.is_some() {
            scene.pop_clip();
        }

        // Keep children, selection, caret, and scrollbar ink inside the
        // visible frame. Only the frame's own background may paint its AA
        // fringe beyond that frame, bounded by the actual ancestor clip.
        scene.push_clip(frame_clip);
        let Some(content_clip) = self.visible_content() else {
            scene.pop_clip();
            return;
        };
        scene.push_clip(content_clip);
        let selection = self.input.selection();
        for rect in self.selection_rects(selection.clone()) {
            scene.push_quad(Quad::new(rect, color("text-selection", theme)));
        }
        if let Some(paragraph) = &self.paragraph {
            renderer.push_visible(
                scene,
                paragraph,
                self.origin(),
                color(
                    if self.input.disabled {
                        "disabled-text"
                    } else {
                        "primary-text"
                    },
                    theme,
                ),
                content_clip,
            );
            if !selection.is_empty() {
                for rect in self.selection_rects(selection) {
                    scene.push_clip(rect);
                    renderer.push_visible(
                        scene,
                        paragraph,
                        self.origin(),
                        color("selected-text", theme),
                        rect,
                    );
                    scene.pop_clip();
                }
            }
        }
        if let Some(mark) = &self.input.marked {
            let ranges = if self.clauses.is_empty() {
                vec![mark.clone()]
            } else {
                self.clauses
                    .iter()
                    .map(|range| {
                        mark.start.saturating_add(range.start).min(mark.end)
                            ..mark.start.saturating_add(range.end).min(mark.end)
                    })
                    .collect()
            };
            for rect in ranges
                .into_iter()
                .flat_map(|range| self.selection_rects(range))
            {
                scene.push_quad(Quad::new(
                    Rect::new(
                        rect.min_x(),
                        rect.max_y() - Stroke::Rule.value(),
                        rect.size.width,
                        Stroke::Rule.value(),
                    ),
                    color("primary-text", theme),
                ));
            }
        }
        if focused
            && !self.input.disabled
            && !self.input.read_only
            && caret_on
            && self.input.selection().is_empty()
        {
            scene.push_quad(Quad::new(self.caret(), color("primary-text", theme)));
        }
        scene.pop_clip();
        for vertical in [true, false] {
            if self.scroll.scrollbar_visible(vertical) {
                let track = self.track(vertical);
                let thumb = self.scroll.thumb(
                    vertical,
                    track,
                    proposal::metric("size", "size-row-height").expect("JSON metric"),
                );
                if let Some(thumb) = thumb.intersection(&frame_clip) {
                    scene.push_quad(
                        Quad::new(thumb, color("scrollbar-thumb", theme))
                            .with_corner_radius(Spacing::Micro.value()),
                    );
                }
            }
        }
        scene.pop_clip();
    }

    fn geometry(&self) -> ScrollGeometry {
        self.scroll.geometry(self.inner, self.ancestor_clip)
    }

    pub(crate) fn visible_content(&self) -> Option<Rect> {
        self.geometry().visible_viewport_rect()
    }
}

fn color(id: &str, theme: tekes_ui_tokens::Palette) -> tekes_ui_tokens::Rgba {
    theme.color(id).expect("JSON text-surface color")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;
    use tekes_ui_scene::Primitive;

    #[derive(Default)]
    struct RecordingRenderer {
        clips: Vec<Rect>,
    }

    impl TextSurfaceTextRenderer for RecordingRenderer {
        fn push_visible(
            &mut self,
            _scene: &mut Scene,
            _paragraph: &Paragraph,
            _origin: Point,
            _color: tekes_ui_tokens::Rgba,
            clip: Rect,
        ) {
            self.clips.push(clip);
        }
    }

    fn empty_paragraph() -> Paragraph {
        Paragraph {
            lines: Vec::new(),
            height: 20.0,
            width: 0.0,
            default_line_height: 20.0,
            fonts: Vec::new(),
            utf16_len: 0,
        }
    }

    fn draw_surface(
        frame: Rect,
        ancestor: Option<Rect>,
    ) -> (TextSurface, Scene, RecordingRenderer) {
        let mut view = TextSurface::new("", false, false);
        view.layout_with(frame, ancestor, 1.0, 1.0, |_, _| Rc::new(empty_paragraph()));
        let mut scene = Scene::new();
        let mut renderer = RecordingRenderer::default();
        view.draw(&mut renderer, &mut scene, Theme::LIGHT, false, false);
        (view, scene, renderer)
    }

    #[test]
    fn field_focus_is_one_attached_boundary_with_error_disabled_and_clip_preserved() {
        let frame = Rect::new(20.25, 24.5, 200., 44.);
        for theme in Theme::ALL {
            for scale in [1., 2.] {
                for focused in [false, true] {
                    for (read_only, disabled, error) in [
                        (false, false, false),
                        (true, false, false),
                        (false, true, false),
                        (false, false, true),
                    ] {
                        for ancestor in [None, Some(Rect::new(30., 20., 90., 80.))] {
                            let mut surface = TextSurface::new("", false, read_only);
                            surface.input.disabled = disabled;
                            surface.error = error;
                            surface.layout_with(frame, ancestor, scale, 1., |_, _| {
                                Rc::new(empty_paragraph())
                            });
                            let input_before = surface.input.action_snapshot();
                            let mut scene = Scene::new();
                            surface.draw(
                                &mut RecordingRenderer::default(),
                                &mut scene,
                                theme,
                                focused,
                                false,
                            );
                            let quads: Vec<_> = scene
                                .primitives()
                                .iter()
                                .filter_map(|primitive| match primitive {
                                    Primitive::Quad(quad) => Some(quad),
                                    _ => None,
                                })
                                .collect();
                            let editing_focus = focused && !disabled;
                            let is_increased =
                                theme.contrast == tekes_ui_tokens::Contrast::Increased;
                            let expect_halo = editing_focus
                                && !is_increased
                                && !error
                                && crate::paint::focus_halo_width() > 0.0;
                            assert_eq!(
                                quads.len(),
                                if expect_halo { 2 } else { 1 },
                                "normal focused non-error fields emit an outer halo quad only when c-focus-halo-width > 0"
                            );
                            if expect_halo {
                                let halo = quads[0];
                                assert_eq!(halo.fill.a, 0.);
                                assert_eq!(
                                    halo.rect,
                                    frame.inset(-crate::paint::focus_halo_width())
                                );
                                assert_eq!(halo.border_width, crate::paint::focus_halo_width());
                                assert_eq!(
                                    halo.border_color,
                                    crate::paint::focus_halo_ink(theme.into())
                                );
                            }
                            let quad = quads.last().unwrap();
                            assert_eq!(quad.rect, frame);
                            assert_eq!(
                                quad.corner_radii,
                                tekes_ui_scene::CornerRadii::uniform(
                                    proposal::metric("radius", "radius-input").unwrap()
                                )
                            );
                            assert_eq!(
                                quad.border_width,
                                if editing_focus {
                                    if is_increased {
                                        proposal::metric("stroke", "c-focus-width").unwrap()
                                    } else {
                                        crate::paint::FOCUS_STROKE_WIDTH
                                    }
                                } else {
                                    Stroke::Rule.value()
                                }
                            );
                            let input_packet =
                                tekes_ui_tokens::surface_palette::resolve_surface_with_options(
                                    theme.into(),
                                    "canvas",
                                    "input",
                                    "rest",
                                    tekes_ui_tokens::surface_palette::SurfaceOptions {
                                        error,
                                        read_only,
                                    },
                                )
                                .expect("Field input Surface packet");
                            let expected_border = if editing_focus && !error {
                                if !is_increased {
                                    color("border-focused", theme.into())
                                } else {
                                    input_packet.focus.expect("input focus ink")
                                }
                            } else {
                                input_packet.boundary.expect("input boundary ink")
                            };
                            assert_eq!(quad.border_color, expected_border);
                            assert_eq!(
                                quad.fill,
                                color(
                                    if read_only {
                                        "surface-1"
                                    } else {
                                        "input-surface"
                                    },
                                    theme.into()
                                )
                            );
                            if let Some(ancestor) = ancestor {
                                assert!(
                                    matches!(scene.primitives().first(), Some(Primitive::PushClip(clip)) if *clip == ancestor)
                                );
                            }
                            assert_eq!(surface.input.action_snapshot(), input_before);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn prepared_pointer_is_pure_and_commits_marked_text_on_the_original_undo_owner() {
        let mut surface = TextSurface::new("abcdef", false, false);
        surface.outer = Rect::new(0., 0., 100., 40.);
        surface.inner = surface.outer;
        assert!(surface.input.preedit("中", 1..1, None));
        let before = surface.input.action_snapshot();
        let before_scroll = format!("{:?}", surface.scroll);
        let decision = surface
            .prepare_pointer_down(Point::new(10., 10.), false, 1, 24.)
            .unwrap();
        assert!(decision.accepted);
        assert_eq!(surface.input.action_snapshot(), before);
        assert_eq!(format!("{:?}", surface.scroll), before_scroll);
        assert!(!surface.pointer_dragging);
        surface.apply_pointer_down(decision);
        assert!(surface.pointer_dragging);
        assert!(surface.input.marked.is_none());
        assert_eq!(surface.input.text, "中abcdef");
        assert!(surface.input.undo());
        assert_eq!(surface.input.text, "abcdef");

        surface.input.preedit("中", 1..1, None);
        surface.input.test_edit_epoch(u64::MAX);
        let before = surface.input.action_snapshot();
        assert!(
            surface
                .prepare_pointer_down(Point::new(10., 10.), false, 1, 24.)
                .is_none()
        );
        assert_eq!(surface.input.action_snapshot(), before);
        surface.input.test_edit_epoch(0);
    }

    #[test]
    fn prepared_pointer_selection_keeps_shift_word_and_paragraph_epoch_contracts() {
        for (shift, clicks, expected, steps) in
            [(true, 1, 0..4, 1), (false, 2, 0..3, 2), (false, 3, 0..8, 2)]
        {
            let mut surface = TextSurface::new("one two\n三", true, true);
            surface.outer = Rect::new(0., 0., 100., 40.);
            surface.inner = surface.outer;
            surface.input.select(4, false);
            let revision = surface.input.edit_revision();
            let decision = surface
                .prepare_pointer_down(Point::new(10., 10.), shift, clicks, 24.)
                .unwrap();
            assert_eq!(surface.input.selection(), 4..4);
            surface.apply_pointer_down(decision);
            assert_eq!(surface.input.selection(), expected);
            assert_eq!(
                surface.input.edit_revision(),
                (revision.0, revision.1 + steps)
            );
            assert!(
                surface.input.read_only,
                "selection does not grant edit authority"
            );
        }
    }

    #[test]
    fn pointer_active_queries_original_capture_without_mutation_and_clears_on_release() {
        let mut surface = TextSurface::new("body", true, false);
        surface
            .scroll
            .layout(Size::new(100., 100.), Size::new(100., 400.));
        for (selection, scrollbar, expected) in [
            (false, false, false),
            (true, false, true),
            (false, true, true),
            (true, true, true),
        ] {
            surface.pointer_dragging = selection;
            surface.scrollbar_pointer_active = scrollbar;
            let input = surface.input.action_snapshot();
            let scroll = format!("{:?}", surface.scroll);
            assert_eq!(surface.pointer_active(), expected);
            assert_eq!(surface.pointer_active(), expected);
            assert_eq!(surface.input.action_snapshot(), input);
            assert_eq!(format!("{:?}", surface.scroll), scroll);
            assert_eq!(surface.pointer_dragging, selection);
            assert_eq!(surface.scrollbar_pointer_active, scrollbar);
        }
        surface.pointer_up();
        assert!(!surface.pointer_active());
        assert!(surface.scrollbar_reveal_suppressed);
        let track = Rect::new(90., 0., 10., 100.);
        assert!(
            surface
                .scroll
                .pointer_down(Point::new(95., 10.), true, track, 24.)
        );
        assert!(surface.scroll.dragging_axis().is_some());
        assert!(surface.pointer_active());
        surface.cancel_interaction();
        assert!(!surface.pointer_active());
        assert!(surface.scroll.dragging_axis().is_none());
    }

    #[test]
    fn prepared_scrollbar_page_keeps_caret_reveal_suppressed_through_release() {
        let mut surface = TextSurface::new("body", true, false);
        surface.outer = Rect::new(0., 0., 100., 100.);
        surface.inner = surface.outer;
        surface
            .scroll
            .layout(Size::new(100., 100.), Size::new(100., 400.));
        surface.scroll.scroll_by(0., 120.);
        let track = surface.track(true).inset(-Spacing::Micro.value());
        let point = Point::new(track.center().x, surface.outer.max_y() - 1.);
        let before = surface.input.action_snapshot();
        let decision = surface.prepare_pointer_down(point, false, 1, 24.).unwrap();
        assert!(decision.accepted);
        assert!(decision.scrollbar.is_some());
        assert!(!decision.reveal);
        assert_eq!(surface.scroll.offset.y, 120.);
        surface.apply_pointer_down(decision);
        assert!(surface.scrollbar_pointer_active);
        assert_eq!(surface.scroll.offset.y, 210.);
        surface.reveal();
        assert_eq!(surface.scroll.offset.y, 210.);
        surface.pointer_up();
        surface.reveal();
        assert_eq!(surface.scroll.offset.y, 210.);
        assert_eq!(surface.input.action_snapshot(), before);
    }

    #[test]
    fn trailing_single_line_shares_paint_hit_caret_and_overflow_origin() {
        fn paragraph(width: f64) -> Rc<Paragraph> {
            Rc::new(Paragraph {
                lines: vec![tekes_ui_text::Line {
                    index: 0,
                    utf16: 0..2,
                    bytes: 0..2,
                    ascent: 15.,
                    descent: 5.,
                    leading: 0.,
                    height: 20.,
                    top: 0.,
                    baseline_y: 15.,
                    width,
                    width_trimmed: width,
                    runs: vec![],
                    carets: vec![(0, 0.), (1, width / 2.), (2, width)],
                    graphemes: vec![],
                    has_newline: false,
                }],
                width,
                height: 20.,
                default_line_height: 20.,
                fonts: vec![],
                utf16_len: 2,
            })
        }
        let mut surface = TextSurface::new("12", false, false);
        surface.presentation = TextSurfacePresentation::Content;
        surface.alignment = TextSurfaceAlignment::Trailing;
        surface.input.caret = 2;
        let frame = Rect::new(10., 20., 200., 32.);
        surface.layout_with(frame, None, 2., 1., |_, _| paragraph(40.));
        assert!((surface.caret().max_x() - frame.max_x()).abs() < 0.01);
        assert_eq!(
            surface.hit(Point::new(frame.max_x() - 1., frame.center().y)),
            Some(2)
        );
        assert_eq!(
            surface.hit(Point::new(frame.min_x() + 1., frame.center().y)),
            Some(0)
        );
        let rects = surface.selection_rects(0..2);
        assert!(!rects.is_empty());
        assert!(rects.iter().all(|r| r.min_x() >= surface.origin().x));
        surface.paragraph = None;
        surface.layout_with(frame, None, 2., 1., |_, _| paragraph(400.));
        surface.reveal();
        assert!(surface.scroll.offset.x > 0.);
        assert!((surface.caret().max_x() - frame.max_x()).abs() < 0.01);
    }

    #[test]
    fn intrinsic_measurement_reuses_full_paragraph_without_publishing_geometry() {
        use std::cell::Cell;
        let mut surface = TextSurface::new("Chinese / emoji", true, true);
        surface.presentation = TextSurfacePresentation::Content;
        let calls = Cell::new(0);
        let shape = |_: &str, _: Option<f32>| {
            calls.set(calls.get() + 1);
            Rc::new(empty_paragraph())
        };
        let frame = Rect::new(10., 20., 200., 100.);
        surface.measured_outer_height(200., 2., 1., shape);
        surface.measured_outer_height(200., 2., 1., shape);
        assert_eq!(calls.get(), 1);
        assert!(surface.paragraph.is_none());
        assert_eq!(surface.outer, Rect::default());
        surface.layout_with(frame, None, 2., 1., shape);
        assert_eq!(calls.get(), 1);
        let original = surface.paragraph.clone().unwrap();
        surface.measured_outer_height(200., 2., 1., shape);
        assert_eq!(calls.get(), 1);
        // Speculative measurement does not replace the currently published
        // paragraph/selection geometry; arrangement adopts it only on a match.
        surface.measured_outer_height(220., 2., 1., shape);
        assert_eq!(calls.get(), 2);
        assert!(Rc::ptr_eq(surface.paragraph.as_ref().unwrap(), &original));
        surface.layout_with(frame, None, 2., 1., shape);
        assert_eq!(calls.get(), 2);
        surface.input.text.push('!');
        // Same width as the outstanding measurement, but edited text.
        surface.layout_with(Rect::new(10., 20., 220., 100.), None, 2., 1., shape);
        assert_eq!(calls.get(), 3);
        surface.measured_outer_height(200., 2., 1.5, shape);
        surface.layout_with(frame, None, 2., 1.5, shape);
        assert_eq!(calls.get(), 4);
        surface.set_role(proposal::TextRole::UiHeading);
        surface.layout_with(frame, None, 2., 1.5, shape);
        assert_eq!(calls.get(), 5);
        surface.measured_outer_height(220., 2., 1.5, shape);
        // Measured wrap width and the new arranged wrap width differ.
        surface.layout_with(Rect::new(10., 20., 240., 100.), None, 2., 1.5, shape);
        assert_eq!(calls.get(), 7);
        surface.wrap = false;
        surface.layout_with(frame, None, 2., 1.5, shape);
        assert_eq!(calls.get(), 8);
    }

    #[test]
    fn fractional_text_surface_background_uses_ancestor_clip_and_keeps_inner_clip() {
        let parent = Rect::new(10.0, 10.0, 140.0, 80.0);
        let frame = Rect::new(24.1875, 24.3125, 100.0, 44.0);
        let (view, scene, renderer) = draw_surface(frame, Some(parent));
        assert_eq!(view.visible_frame(), Some(frame));
        assert!(view.contains_visible(frame.center()));
        assert!(!view.contains_visible(Point::new(frame.min_x() - 0.01, frame.center().y)));

        let content = view.visible_content().expect("visible text viewport");
        assert_eq!(renderer.clips, [content]);
        let clips: Vec<_> = scene
            .primitives()
            .iter()
            .filter_map(|primitive| match primitive {
                Primitive::PushClip(clip) => Some(*clip),
                _ => None,
            })
            .collect();
        assert_eq!(clips, [parent, frame, content]);
        assert!(matches!(
            scene.primitives().first(),
            Some(Primitive::PushClip(clip)) if *clip == parent
        ));
        assert!(matches!(
            scene.primitives().get(1),
            Some(Primitive::Quad(quad)) if quad.rect == frame
        ));
    }

    #[test]
    fn text_surface_frame_and_content_remain_strictly_clipped_to_parent_viewport() {
        let parent = Rect::new(30.0, 30.0, 60.0, 40.0);
        let frame = Rect::new(24.1875, 24.3125, 100.0, 44.0);
        let (view, scene, renderer) = draw_surface(frame, Some(parent));
        let visible_frame = Rect::new(30.0, 30.0, 60.0, 38.3125);
        assert_eq!(view.visible_frame(), Some(visible_frame));
        assert!(view.contains_visible(visible_frame.center()));
        assert!(!view.contains_visible(Point::new(29.99, visible_frame.center().y)));
        assert!(!view.contains_visible(Point::new(visible_frame.center().x, 68.32)));

        let content = view.visible_content().expect("clipped text viewport");
        assert_eq!(renderer.clips, [content]);
        let clips: Vec<_> = scene
            .primitives()
            .iter()
            .filter_map(|primitive| match primitive {
                Primitive::PushClip(clip) => Some(*clip),
                _ => None,
            })
            .collect();
        assert_eq!(clips, [parent, visible_frame, content]);
        assert!(matches!(
            scene.primitives().first(),
            Some(Primitive::PushClip(clip)) if *clip == parent
        ));
        assert!(matches!(
            scene.primitives().get(1),
            Some(Primitive::Quad(quad)) if quad.rect == frame
        ));
    }

    #[test]
    fn field_partial_parent_clip_keeps_inner_origin_and_wrap_stable_and_reveals_caret() {
        let mut view = TextSurface::new("abcdef", false, false);
        let frame = Rect::new(20., 40., 200., 44.);
        let single_line_para = || {
            Rc::new(Paragraph {
                lines: vec![tekes_ui_text::Line {
                    index: 0,
                    utf16: 0..6,
                    bytes: 0..6,
                    ascent: 15.,
                    descent: 5.,
                    leading: 0.,
                    height: 20.,
                    top: 0.,
                    baseline_y: 15.,
                    width: 60.,
                    width_trimmed: 60.,
                    runs: vec![],
                    carets: vec![(0, 0.), (6, 60.)],
                    graphemes: vec![],
                    has_newline: false,
                }],
                height: 20.,
                width: 60.,
                default_line_height: 20.,
                fonts: vec![],
                utf16_len: 6,
            })
        };
        view.layout_with(frame, Some(frame), 1., 1., |_, _| single_line_para());
        let unclipped_inner = view.inner;
        let unclipped_origin = view.origin();

        // Partially clipping the Field top/left edges via a parent viewport
        // must keep `inner` and baseline origin unchanged when not composing.
        view.layout_with(
            frame,
            Some(Rect::new(40., 62., 180., 22.)),
            1.,
            1.,
            |_, _| single_line_para(),
        );
        assert_eq!(view.inner, unclipped_inner);
        assert_eq!(view.origin(), unclipped_origin);

        // Moving caret to x=60 (within inner=200, outside clipped left=40.. or right=..45)
        // scrolls the wide document so caret becomes visible inside visible_content().
        let mut wide = TextSurface::new("abcdef", false, false);
        let wide_para = || {
            Rc::new(Paragraph {
                lines: vec![tekes_ui_text::Line {
                    index: 0,
                    utf16: 0..6,
                    bytes: 0..6,
                    ascent: 15.,
                    descent: 5.,
                    leading: 0.,
                    height: 20.,
                    top: 0.,
                    baseline_y: 15.,
                    width: 400.,
                    width_trimmed: 400.,
                    runs: vec![],
                    carets: vec![(0, 0.), (3, 200.), (6, 400.)],
                    graphemes: vec![],
                    has_newline: false,
                }],
                height: 20.,
                width: 400.,
                default_line_height: 20.,
                fonts: vec![],
                utf16_len: 6,
            })
        };
        wide.layout_with(
            frame,
            Some(Rect::new(20., 40., 90., 44.)),
            1.,
            1.,
            |_, _| wide_para(),
        );
        let vis_before = wide.visible_content().unwrap();
        assert!(vis_before.max_x() < 200.);
        wide.input.caret = 3;
        wide.input.anchor = 3;
        wide.reveal();
        let caret = wide.caret();
        assert!(
            caret.max_x() <= vis_before.max_x() + 0.01
                && caret.min_x() >= vis_before.min_x() - 0.01,
            "caret {caret:?} should scroll into clipped visible_content {vis_before:?}"
        );
    }

    #[test]
    fn text_edit_command_helpers_and_surface_kill_ring_work_without_selectors() {
        assert!(TextEditCommand::MoveLeft.is_movement());
        assert!(TextEditCommand::MoveParagraphForwardAndModifySelection.is_movement());
        assert!(!TextEditCommand::PageUp.is_movement());
        assert!(!TextEditCommand::SelectAll.is_movement());
        assert!(TextEditCommand::MoveWordRightAndModifySelection.extends_selection());
        assert!(!TextEditCommand::MoveWordRight.extends_selection());
        assert_eq!(
            TextEditCommand::MoveToEndOfLine.with_extend_selection(true),
            TextEditCommand::MoveToEndOfLineAndModifySelection
        );
        assert_eq!(
            TextEditCommand::MoveToEndOfLineAndModifySelection.with_extend_selection(false),
            TextEditCommand::MoveToEndOfLine
        );

        let mut surface = TextSurface::new("hello world", true, false);
        assert_eq!(surface.command(TextEditCommand::InsertTab), None);
        assert_eq!(surface.command(TextEditCommand::SelectAll), Some(true));
        assert_eq!(surface.input.selection(), 0..11);
        assert_eq!(
            surface.command(TextEditCommand::MoveToBeginningOfDocument),
            Some(true)
        );
        assert_eq!(
            surface.command(TextEditCommand::DeleteWordForward),
            Some(true)
        );
        assert_eq!(surface.input.text, " world");
        assert_eq!(
            surface.command(TextEditCommand::DeleteToEndOfParagraph),
            Some(true)
        );
        assert_eq!(surface.input.text, "");
        assert_eq!(surface.command(TextEditCommand::Yank), Some(true));
        assert_eq!(surface.input.text, " world");
    }

    #[test]
    fn editable_field_uses_input_surface_while_honoring_legacy_transcript_input_brand_overrides() {
        fn legacy_override(
            _id: usize,
            role: &str,
            _theme: tekes_ui_tokens::Theme,
        ) -> Option<tekes_ui_tokens::Rgba> {
            (role == "transcript-input").then(|| tekes_ui_tokens::Rgba::rgb8(18, 52, 86))
        }
        let frame = Rect::new(0., 0., 200., 40.);
        for theme in tekes_ui_tokens::Theme::ALL {
            let legacy_palette = tekes_ui_tokens::Palette::from_custom(
                theme,
                tekes_ui_tokens::CustomPaletteSource::new(
                    701,
                    "legacy-transcript-brand",
                    legacy_override,
                ),
            );
            let mut editable = TextSurface::new("edit", false, false);
            editable.layout_with(frame, None, 1., 1., |_, _| Rc::new(empty_paragraph()));
            let mut editable_scene = Scene::new();
            editable.draw(
                &mut RecordingRenderer::default(),
                &mut editable_scene,
                legacy_palette,
                false,
                false,
            );
            let editable_fill = editable_scene
                .primitives()
                .iter()
                .find_map(|p| match p {
                    Primitive::Quad(q) if q.rect == frame => Some(q.fill),
                    _ => None,
                })
                .unwrap();
            assert_eq!(editable_fill, tekes_ui_tokens::Rgba::rgb8(18, 52, 86));

            let mut readonly = TextSurface::new("ro", false, true);
            readonly.layout_with(frame, None, 1., 1., |_, _| Rc::new(empty_paragraph()));
            let mut readonly_scene = Scene::new();
            readonly.draw(
                &mut RecordingRenderer::default(),
                &mut readonly_scene,
                legacy_palette,
                false,
                false,
            );
            let readonly_fill = readonly_scene
                .primitives()
                .iter()
                .find_map(|p| match p {
                    Primitive::Quad(q) if q.rect == frame => Some(q.fill),
                    _ => None,
                })
                .unwrap();
            assert_eq!(
                readonly_fill,
                tekes_ui_tokens::Palette::from(theme)
                    .color("surface-1")
                    .unwrap()
            );
        }
    }

    #[test]
    fn focus_ring_visible_false_keeps_resting_field_border_and_hides_content_ring() {
        let frame = Rect::new(0., 0., 200., 40.);
        for theme in tekes_ui_tokens::Theme::ALL {
            let hidden = tekes_ui_tokens::Palette::from(theme).with_focus_ring(false);
            let mut field = TextSurface::new("edit", false, false);
            field.layout_with(frame, None, 1., 1., |_, _| Rc::new(empty_paragraph()));
            let mut field_scene = Scene::new();
            field.draw(
                &mut RecordingRenderer::default(),
                &mut field_scene,
                hidden,
                true,
                true,
            );
            let field_quads: Vec<_> = field_scene
                .primitives()
                .iter()
                .filter_map(|p| match p {
                    Primitive::Quad(q) if q.rect == frame => Some(q),
                    _ => None,
                })
                .collect();
            assert_eq!(field_quads.len(), 1);
            assert_eq!(field_quads[0].border_width, Stroke::Rule.value());

            let mut content = TextSurface::new("ro", false, true);
            content.set_presentation(TextSurfacePresentation::Content);
            content.focus_visible = true;
            content.layout_with(frame, None, 1., 1., |_, _| Rc::new(empty_paragraph()));
            let mut content_scene = Scene::new();
            content.draw(
                &mut RecordingRenderer::default(),
                &mut content_scene,
                hidden,
                true,
                false,
            );
            assert!(
                !content_scene.primitives().iter().any(
                    |p| matches!(p, Primitive::Quad(q) if q.fill.a == 0. && q.border_width > 0.)
                ),
                "standalone content focus ring must stay hidden when focus_ring_visible is false"
            );
        }
    }
}
