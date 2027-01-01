use super::*;
use crate::extended::{Axis, Grid, Stack};
use crate::layout::{
    AlignmentOverride, LayoutDirection, MeasuredChild, layout_measured_children_with_direction,
};
use crate::{ButtonTextAlign, ButtonTextRenderer, ScrollArea};
use tekes_ui_scene::{Point, Rect, Scene, Size};
use tekes_ui_tokens::proposal;

#[derive(Debug)]
/// Intrinsic stack: children keep measured main-axis sizes. Like existing
/// layout primitives it does not introduce a viewport; use ScrollContent or
/// the host clip to bound overflow. No implicit flex/shrink or per-child frames.
pub struct StackContent {
    pub(crate) model: Stack,
    pub(crate) children: Vec<Content>,
    /// One child is remeasured in the main-axis space left by fixed siblings.
    /// This expresses e.g. wrapping text beside an intrinsic icon and badge.
    pub(crate) flexible_child: Option<ComponentId>,
    pub(crate) layout_direction: Option<LayoutDirection>,
}
impl StackContent {
    /// Construct a stack with explicit `Stack` layout settings and children.
    pub fn new(model: Stack, children: Vec<Content>) -> Self {
        Self {
            model,
            children,
            flexible_child: None,
            layout_direction: None,
        }
    }

    /// Construct a vertical stack with semantic gap and children.
    pub fn vertical(gap: f32, children: Vec<Content>) -> Self {
        Self::new(
            Stack {
                axis: Axis::Vertical,
                gap,
            },
            children,
        )
    }

    /// Construct a horizontal stack with semantic gap and children.
    pub fn horizontal(gap: f32, children: Vec<Content>) -> Self {
        Self::new(
            Stack {
                axis: Axis::Horizontal,
                gap,
            },
            children,
        )
    }

    /// Designate one child `ComponentId` to measure in the remaining main-axis space.
    pub fn with_flexible_child(mut self, id: ComponentId) -> Self {
        self.flexible_child = Some(id);
        self
    }

    /// Configure an optional flexible child `ComponentId`.
    pub fn with_optional_flexible_child(mut self, id: Option<ComponentId>) -> Self {
        self.flexible_child = id;
        self
    }

    pub fn set_flexible_child(&mut self, id: Option<ComponentId>) {
        self.flexible_child = id;
    }

    pub fn flexible_child(&self) -> Option<ComponentId> {
        self.flexible_child
    }

    pub fn with_layout_direction(mut self, direction: Option<LayoutDirection>) -> Self {
        self.layout_direction = direction;
        self
    }

    pub fn set_layout_direction(&mut self, direction: Option<LayoutDirection>) {
        self.layout_direction = direction;
    }

    pub fn layout_direction(&self) -> Option<LayoutDirection> {
        self.layout_direction
    }

    pub fn model(&self) -> Stack {
        self.model.clone()
    }

    pub fn axis(&self) -> Axis {
        self.model.axis
    }

    pub fn set_axis(&mut self, axis: Axis) {
        self.model.axis = axis;
    }

    pub fn gap(&self) -> f32 {
        self.model.gap
    }

    pub fn set_gap(&mut self, gap: f32) {
        self.model.gap = gap;
    }

    pub fn children(&self) -> &[Content] {
        &self.children
    }

    pub fn children_mut(&mut self) -> &mut Vec<Content> {
        &mut self.children
    }

    pub fn push_child(&mut self, child: Content) {
        self.children.push(child);
    }

    pub fn replace_children(&mut self, children: Vec<Content>) {
        self.children = children;
    }

    /// Canonical inter-section gap in scrolled document pages (`Spacing::Section` = 24 pt).
    pub const DOCUMENT_SECTION_GAP: f32 = tekes_ui_tokens::Spacing::Section.value();
    /// Canonical inter-group gap in side panels and Inspector (`Spacing::Loose` = 16 pt).
    pub const PANEL_SECTION_GAP: f32 = tekes_ui_tokens::Spacing::Loose.value();
    /// Canonical gap between a section heading and its section body (`Spacing::Regular` = 8 pt).
    pub const SECTION_HEADER_GAP: f32 = tekes_ui_tokens::Spacing::Regular.value();
    /// Canonical gap between a specimen caption label and its control (`Spacing::Tight` = 4 pt).
    pub const SPECIMEN_LABEL_GAP: f32 = tekes_ui_tokens::Spacing::Tight.value();

    /// Compose document sections separated by `DOCUMENT_SECTION_GAP` (24 pt).
    pub fn document_sections(id: ComponentId, sections: Vec<Content>) -> Content {
        Content::new(
            id,
            Self {
                model: Stack {
                    axis: Axis::Vertical,
                    gap: Self::DOCUMENT_SECTION_GAP,
                },
                children: sections,
                flexible_child: None,
                layout_direction: None,
            },
        )
    }

    /// Compose panel/Inspector sections separated by `PANEL_SECTION_GAP` (16 pt).
    pub fn panel_sections(id: ComponentId, sections: Vec<Content>) -> Content {
        Content::new(
            id,
            Self {
                model: Stack {
                    axis: Axis::Vertical,
                    gap: Self::PANEL_SECTION_GAP,
                },
                children: sections,
                flexible_child: None,
                layout_direction: None,
            },
        )
    }

    /// Group a `UiHeading` title with its section body using `SECTION_HEADER_GAP` (8 pt).
    pub fn titled_section(
        group_id: ComponentId,
        heading_id: ComponentId,
        title: impl Into<String>,
        body: Content,
    ) -> Content {
        Content::new(
            group_id,
            Self {
                model: Stack {
                    axis: Axis::Vertical,
                    gap: Self::SECTION_HEADER_GAP,
                },
                children: vec![Content::new(heading_id, TextContent::heading(title)), body],
                flexible_child: None,
                layout_direction: None,
            },
        )
    }

    /// Group a `UiCaption` label with its specimen control using `SPECIMEN_LABEL_GAP` (4 pt).
    pub fn labeled_specimen(
        group_id: ComponentId,
        label_id: ComponentId,
        label: impl Into<String>,
        specimen: Content,
    ) -> Content {
        Content::new(
            group_id,
            Self {
                model: Stack {
                    axis: Axis::Vertical,
                    gap: Self::SPECIMEN_LABEL_GAP,
                },
                children: vec![
                    Content::new(label_id, TextContent::caption(label)),
                    specimen,
                ],
                flexible_child: None,
                layout_direction: None,
            },
        )
    }

    /// Inset this Stack's original children without introducing a viewport or
    /// changing their mount identities. Bare StackContent literals keep zero padding.
    pub fn into_content_with_padding(
        self,
        id: ComponentId,
        padding: crate::layout::Insets,
    ) -> Content {
        let mut content = Content::new(id, self);
        content.stack_padding = Some(padding);
        content
    }
    /// Declare a Stack that occupies the available main axis and distributes
    /// its children within it. Intrinsic measurement keeps the natural size.
    /// The original Stack component, children and mount identities are retained.
    pub fn into_content_with_distribution(
        self,
        id: ComponentId,
        distribution: proposal::layout::MainAxisDistribution,
    ) -> Content {
        let mut content = Content::new(id, self);
        content.stack_distribution = Some(distribution);
        content
    }

    fn measured_is_non_empty(measured: &MeasuredChild) -> bool {
        finite(measured.size.width) > 0.0 || finite(measured.size.height) > 0.0
    }

    fn baseline_aligned_horizontal(measured: &[MeasuredChild]) -> bool {
        let mut has_participating = false;
        for m in measured {
            if Self::measured_is_non_empty(m) {
                has_participating = true;
                if m.first_baseline.is_none() {
                    return false;
                }
            }
        }
        has_participating
    }

    pub(super) fn arrange_with_distribution(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        distribution: Option<proposal::layout::MainAxisDistribution>,
    ) {
        let measured = self.measurements(text, frame.size, false);
        let policy = if self.model.axis == Axis::Horizontal {
            if Self::baseline_aligned_horizontal(&measured) {
                proposal::layout::TEXT_ROW
            } else {
                proposal::layout::ROW
            }
        } else {
            proposal::layout::COLUMN
        };
        let direction = self
            .layout_direction
            .unwrap_or_else(|| text.layout_direction());
        let placements = layout_measured_children_with_direction(
            frame,
            self.model.axis,
            &measured,
            self.model.gap,
            policy,
            AlignmentOverride {
                main_axis: distribution,
                ..AlignmentOverride::default()
            },
            direction,
        );
        for (c, p) in self.children.iter_mut().zip(placements) {
            c.arrange(text, p.frame, clip)
        }
    }

    fn measurements(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
        available: Size,
        intrinsic: bool,
    ) -> Vec<MeasuredChild> {
        let flexible = self
            .flexible_child
            .and_then(|id| self.children.iter().position(|c| c.id == id));
        let mut measured = Vec::with_capacity(self.children.len());
        for (i, child) in self.children.iter_mut().enumerate() {
            // Measuring a flexible subtree before its siblings doubles the
            // work at each nesting level. Only its final constraint is useful.
            if Some(i) != flexible {
                measured.push(child.measure_content(text, available, intrinsic));
            }
        }
        if let Some(i) = flexible {
            let horizontal = self.model.axis == Axis::Horizontal;
            let mut fixed = 0_f32;
            let mut fixed_non_empty = 0usize;
            for m in &measured {
                let extent = finite(if horizontal {
                    m.size.width
                } else {
                    m.size.height
                });
                fixed += extent;
                if extent > 0. {
                    fixed_non_empty += 1;
                }
            }
            let left = ((if horizontal {
                available.width
            } else {
                available.height
            }) - fixed
                - finite(self.model.gap) * fixed_non_empty as f32)
                .max(0.);
            let constrained = if horizontal {
                Size::new(left, available.height)
            } else {
                Size::new(available.width, left)
            };
            measured.insert(
                i,
                self.children[i].measure_content(text, constrained, intrinsic),
            );
        }
        measured
    }
    fn measure_content(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
        available: Size,
        intrinsic: bool,
    ) -> MeasuredChild {
        let horizontal = self.model.axis == Axis::Horizontal;
        let measured = self.measurements(text, available, intrinsic);
        let baseline_aligned = horizontal && Self::baseline_aligned_horizontal(&measured);
        let mut main = 0_f32;
        let mut cross = 0_f32;
        let mut max_ascent = 0_f32;
        let mut max_descent = 0_f32;
        let mut non_empty = 0usize;
        for m in &measured {
            let extent = finite(if horizontal {
                m.size.width
            } else {
                m.size.height
            });
            if extent > 0. {
                non_empty += 1;
            }
            main += extent;
            cross = cross.max(if horizontal {
                m.size.height
            } else {
                m.size.width
            });
            if baseline_aligned && let Some(baseline) = m.first_baseline.filter(|b| b.is_finite()) {
                let ascent = baseline.clamp(0.0, m.size.height.max(0.0));
                let descent = (m.size.height - ascent).max(0.0);
                max_ascent = max_ascent.max(ascent);
                max_descent = max_descent.max(descent);
            }
        }
        if baseline_aligned {
            cross = cross.max(max_ascent + max_descent);
        }
        main += finite(self.model.gap) * non_empty.saturating_sub(1) as f32;
        let mut out = MeasuredChild::new(if horizontal {
            Size::new(main, cross)
        } else {
            Size::new(cross, main)
        });
        if baseline_aligned {
            out = out.with_first_baseline(max_ascent);
        } else if !horizontal
            && let Some(first_baseline) = measured
                .iter()
                .find(|m| finite(m.size.height) > 0.0)
                .and_then(|m| m.first_baseline)
        {
            out = out.with_first_baseline(first_baseline);
        }
        out
    }
}
impl Component for StackContent {
    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Recursive
    }
    fn has_stable_hooks(&self) -> bool {
        true
    }
    fn supports_prepared_lifecycle(&self) -> bool {
        true
    }
    fn ignores_pointer_actions(&self) -> bool {
        true
    }
    fn children(&self) -> &[Content] {
        &self.children
    }
    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        Some(&mut self.children)
    }
    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        self.measure_content(text, available, false)
    }
    fn measure_intrinsic(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
        available: Size,
    ) -> MeasuredChild {
        self.measure_content(text, available, true)
    }

    fn min_inline_width(&mut self, text: &mut dyn ButtonTextRenderer) -> f32 {
        match self.model.axis {
            Axis::Vertical => self
                .children
                .iter_mut()
                .map(|child| child.min_inline_width(text))
                .fold(0.0_f32, f32::max),
            Axis::Horizontal => {
                let mut total = 0.0_f32;
                let mut count = 0usize;
                for child in &mut self.children {
                    let w = child.min_inline_width(text);
                    if w > 0.0 {
                        total += w;
                        count += 1;
                    }
                }
                total + finite(self.model.gap) * count.saturating_sub(1) as f32
            }
        }
    }

    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        self.arrange_with_distribution(text, frame, clip, None);
    }
}
#[derive(Debug)]
pub struct GridContent {
    pub(crate) model: Grid,
    pub(crate) children: Vec<Content>,
}
impl GridContent {
    pub fn new(model: Grid, children: Vec<Content>) -> Self {
        Self { model, children }
    }
    pub fn with_columns(columns: usize, gap: f32, children: Vec<Content>) -> Self {
        let mut model = Grid::new(columns);
        model.gap_x = gap;
        model.gap_y = gap;
        Self::new(model, children)
    }
    pub fn model(&self) -> Grid {
        self.model
    }
    pub fn set_columns(&mut self, columns: usize) {
        self.model.columns = columns;
    }
    pub fn set_gaps(&mut self, gap_x: f32, gap_y: f32) {
        self.model.gap_x = gap_x;
        self.model.gap_y = gap_y;
    }
    pub fn children(&self) -> &[Content] {
        &self.children
    }
    pub fn children_mut(&mut self) -> &mut Vec<Content> {
        &mut self.children
    }
}
impl Component for GridContent {
    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Recursive
    }
    fn has_stable_hooks(&self) -> bool {
        true
    }
    fn supports_prepared_lifecycle(&self) -> bool {
        true
    }
    fn ignores_pointer_actions(&self) -> bool {
        true
    }
    fn children(&self) -> &[Content] {
        &self.children
    }
    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        Some(&mut self.children)
    }
    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        let columns = self.model.columns.max(1);
        let cells = self.model.layout(
            Rect::new(0., 0., available.width, available.height),
            self.children.len(),
            0.,
        );
        let mut rows = vec![0_f32; self.children.len().div_ceil(columns)];
        for (i, (c, cell)) in self.children.iter_mut().zip(cells).enumerate() {
            rows[i / columns] = rows[i / columns].max(
                c.measure(text, Size::new(cell.size.width, available.height))
                    .size
                    .height,
            )
        }
        MeasuredChild::new(Size::new(
            available.width,
            rows.iter().sum::<f32>()
                + finite(self.model.gap_y) * rows.len().saturating_sub(1) as f32,
        ))
    }
    fn measure_intrinsic(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
        available: Size,
    ) -> MeasuredChild {
        let columns = self.model.columns.max(1);
        let cells = self.model.layout(
            Rect::new(0., 0., available.width, available.height),
            self.children.len(),
            0.,
        );
        let width = self
            .children
            .iter_mut()
            .zip(cells)
            .map(|(child, cell)| {
                child
                    .measure_intrinsic(text, Size::new(cell.size.width, available.height))
                    .size
                    .width
            })
            .fold(0_f32, f32::max);
        let gap =
            finite(self.model.gap_x).min(available.width / columns.saturating_sub(1).max(1) as f32);
        let width =
            (width * columns as f32 + gap * columns.saturating_sub(1) as f32).min(available.width);
        // Preserve the original equal-column allocation and remeasure its rows
        // at the receiving width. No alternative Grid arrangement is introduced.
        self.measure(text, Size::new(width, available.height))
    }
    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        let columns = self.model.columns.max(1);
        let cells = self.model.layout(frame, self.children.len(), 0.);
        let mut heights = vec![0_f32; self.children.len().div_ceil(columns)];
        for (i, (c, cell)) in self.children.iter_mut().zip(&cells).enumerate() {
            heights[i / columns] = heights[i / columns].max(
                c.measure(text, Size::new(cell.size.width, frame.size.height))
                    .size
                    .height,
            )
        }
        let mut y = frame.min_y();
        for (i, (c, cell)) in self.children.iter_mut().zip(cells).enumerate() {
            if i > 0 && i % columns == 0 {
                y += heights[i / columns - 1] + finite(self.model.gap_y)
            }
            c.arrange(
                text,
                Rect::new(cell.min_x(), y, cell.size.width, heights[i / columns]),
                clip,
            )
        }
    }
}
#[derive(Debug)]
pub struct ScrollContent {
    pub(super) toolbar_tabs: bool,
    pub(super) compact_toolbar_tabs_leading: bool,
    pub(super) horizontal: bool,
    pub(super) reveal_horizontal: Option<Rect>,
    pub(crate) scroll: ScrollArea,
    pub(crate) viewport_height: Option<f32>,
    fit_content_height: bool,
    initial_reveal: Option<ComponentId>,
    pub(super) backing_scale: f32,
    pub(super) children: Vec<Content>,
    pub(super) viewport: Rect,
    pub(super) clip: Rect,
    pub(super) overlay_bounds: Option<Rect>,
    pub(super) scrollbar_pointer: Option<bool>,
    pub(super) pointer_hovered: bool,
    pub(super) content_insets: crate::layout::Insets,
    pub(super) navigation_gutter: Option<crate::layout::Insets>,
    pub(super) last_frame: Option<std::time::Duration>,
    has_motion_context: bool,
    pub(super) reading: Option<content_reading::ContentReadingState>,
    pub(super) reading_mounted: bool,
    scroll_gesture_owned: bool,
    momentum_contained: bool,
    last_vertical_overflow: bool,
    last_overflow_height: f32,
    last_viewport_size: Size,
    pub(super) trailing_slack: f32,
    last_top_inset: f32,
    last_bottom_inset: f32,
    pub(super) last_real_content_height: f32,
    pub(super) last_base_document_height: f32,
}
impl ScrollContent {
    pub(super) fn scroll_effects_work(&self, n: usize) -> Result<usize, PreparedEffectsError> {
        let base = PreparedEffects::local_work(n)?;
        base.checked_add(match &self.reading {
            Some(r) => content_reading::reader_preparation_work(r, n)
                .ok_or(PreparedEffectsError::CounterCapacity)?,
            None => 0,
        })
        .ok_or(PreparedEffectsError::CounterCapacity)
    }
    pub(super) fn prepare_scroll_action(
        &self,
        request: ComponentActionRequest<'_>,
    ) -> ActionPreparation {
        let prepared = action_preparation::prepare_original(
            self,
            request,
            Self::decide_scroll_pointer,
            Self::apply_scroll_pointer,
            |_| {
                (
                    ContentResponse {
                        consumed: true,
                        changed: true,
                        capture_pointer: true,
                        ..Default::default()
                    },
                    PreparedActionFocus::Preserve,
                )
            },
        );
        match prepared {
            ActionPreparation::Unsupported => action_preparation::ignored_pointer(request),
            ready => ready,
        }
    }
    pub fn new(mut scroll: ScrollArea, child: Content) -> Self {
        // Preserve the existing adapter's effective no-bar presentation.
        // The standalone ScrollArea default is unchanged; Lists opt in below.
        scroll.set_scrollbar_visibility(false, false);
        Self {
            scroll,
            horizontal: false,
            toolbar_tabs: false,
            compact_toolbar_tabs_leading: false,
            reveal_horizontal: None,
            viewport_height: None,
            fit_content_height: false,
            initial_reveal: None,
            backing_scale: 1.,
            children: vec![child],
            viewport: Rect::default(),
            clip: Rect::default(),
            overlay_bounds: None,
            scrollbar_pointer: None,
            pointer_hovered: false,
            content_insets: crate::layout::Insets::ZERO,
            navigation_gutter: None,
            last_frame: None,
            has_motion_context: false,
            reading: None,
            reading_mounted: false,
            scroll_gesture_owned: false,
            momentum_contained: false,
            last_vertical_overflow: false,
            last_overflow_height: 0.,
            last_viewport_size: Size::default(),
            trailing_slack: 0.0,
            last_top_inset: 0.0,
            last_bottom_inset: 0.0,
            last_real_content_height: 0.0,
            last_base_document_height: 0.0,
        }
    }
    /// Standard scrollable single-line strip (finite intrinsic cross-axis height
    /// and a bottom horizontal scrollbar) for section/tab navigation bars.
    pub fn horizontal_strip(child: Content) -> Self {
        Self::new(ScrollArea::default(), child)
            .horizontal(true)
            .scrollbar(true)
    }
    /// Standard vertically scrolled document owning a single `Spacing::Loose` (16 pt)
    /// padding contract and a flush edge scrollbar.
    pub fn document(child: Content) -> Self {
        Self::new(ScrollArea::default(), child)
            .scrollbar(true)
            .content_padding(tekes_ui_tokens::Spacing::Loose.value())
    }
    /// Use natural document width and disable the vertical scrolling axis.
    /// The default remains the existing vertically flowing viewport.
    pub fn horizontal(mut self, horizontal: bool) -> Self {
        self.horizontal = horizontal;
        self.scroll.set_scroll_policy(
            crate::ScrollPolicy::Auto,
            if horizontal {
                crate::ScrollPolicy::Disabled
            } else {
                crate::ScrollPolicy::Auto
            },
        );
        self
    }
    /// Shrink a vertical viewport to its document until it needs to scroll.
    /// An explicit viewport height takes precedence.
    pub fn fit_content_height(mut self) -> Self {
        self.fit_content_height = true;
        self
    }
    /// Reveal a preselected row once, without taking focus or overriding later wheel input.
    pub fn with_initial_reveal(mut self, id: Option<ComponentId>) -> Self {
        self.initial_reveal = id;
        self
    }
    /// Reveal a document-local horizontal range on the next layout.
    pub fn reveal_horizontal(&mut self, rect: Rect) {
        self.reveal_horizontal = Some(rect);
    }
    /// Show overflow bars without changing wheel, axis policy or reveal range.
    pub fn scrollbar(mut self, visible: bool) -> Self {
        self.scroll.set_scrollbar_visibility(visible, visible);
        if !visible {
            self.scrollbar_pointer = None;
            self.pointer_hovered = false;
        }
        self
    }
    /// Symmetric document padding; the original focus bleed remains a minimum.
    pub fn content_padding(mut self, padding: f32) -> Self {
        let padding = finite(padding);
        self.content_insets = crate::layout::Insets::new(padding, padding, padding, padding);
        self
    }
    pub fn scroll(&self) -> &ScrollArea {
        &self.scroll
    }
    pub fn offset(&self) -> Point {
        self.scroll.offset
    }
    pub fn max_offset(&self) -> Point {
        self.scroll.limit()
    }
    pub fn viewport_height(&self) -> Option<f32> {
        self.viewport_height
    }
    pub fn with_viewport_height(mut self, height: Option<f32>) -> Self {
        self.viewport_height = height;
        self
    }
    pub fn set_viewport_height(&mut self, height: Option<f32>) {
        self.viewport_height = height;
    }
    pub fn scroll_to(&mut self, x: f32, y: f32) -> bool {
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        self.scroll.cancel_page_animation();
        let before = self.scroll.offset;
        let l = self.scroll.limit();
        self.scroll.offset.x = x.clamp(0., l.x);
        self.scroll.offset.y = y.clamp(0., l.y);
        before != self.scroll.offset
    }
    pub fn scroll_by(&mut self, dx: f32, dy: f32) -> bool {
        self.scroll.scroll_by(dx, dy)
    }
    pub fn scroll_wheel(&mut self, dx: f32, dy: f32, precise: bool) -> bool {
        self.scroll.scroll_wheel(dx, dy, precise)
    }
    pub fn set_scroll_policy(
        &mut self,
        horizontal: crate::ScrollPolicy,
        vertical: crate::ScrollPolicy,
    ) {
        self.scroll.set_scroll_policy(horizontal, vertical);
    }
    pub fn with_scroll_snap(
        mut self,
        horizontal: crate::ScrollSnapAxis,
        vertical: crate::ScrollSnapAxis,
    ) -> Self {
        self.scroll.set_scroll_snap(horizontal, vertical);
        self
    }
    pub fn set_scroll_snap(
        &mut self,
        horizontal: crate::ScrollSnapAxis,
        vertical: crate::ScrollSnapAxis,
    ) {
        self.scroll.set_scroll_snap(horizontal, vertical);
    }
    pub fn scroll_snap(&self) -> (&crate::ScrollSnapAxis, &crate::ScrollSnapAxis) {
        self.scroll.scroll_snap()
    }
    pub fn set_scrollbar_visibility(&mut self, horizontal: bool, vertical: bool) {
        self.scroll.set_scrollbar_visibility(horizontal, vertical);
    }
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.scroll.set_reduced_motion(reduced);
    }
    pub fn tick(&mut self, dt: f32) -> bool {
        self.scroll.tick(dt)
    }
    pub fn end_scroll_gesture(&mut self) {
        self.scroll.end_gesture();
    }
    pub fn cancel_scroll(&mut self) {
        self.scroll.cancel();
    }
    /// Dynamically adjust bottom document inset (for example when a floating
    /// overlay height changes). Returns `true` when the value changed.
    pub fn set_dynamic_bottom_inset(&mut self, bottom: f32) -> bool {
        let next = finite(bottom).max(0.0);
        if (self.content_insets.bottom - next).abs() <= 0.01 {
            return false;
        }
        self.content_insets.bottom = next;
        true
    }
    /// Temporary trailing scroll slack added to the document scrollable limit
    /// without altering real content height. Setting `0.0` immediately clamps
    /// any stale overscroll back within the base document height.
    pub fn set_trailing_slack(&mut self, slack: f32) -> bool {
        let next = finite(slack).max(0.0);
        let changed = (self.trailing_slack - next).abs() > 0.01;
        let needs_clamp = next == 0.0
            && self.scroll.offset.y
                > (self.last_base_document_height - self.viewport.size.height).max(0.0) + 0.01
            && self.last_base_document_height > 0.0;
        if !changed && !needs_clamp {
            return false;
        }
        self.trailing_slack = next;
        if self.last_base_document_height > 0.0 && self.viewport.size.height > 0.0 {
            let doc = Size::new(
                self.scroll.document_size().width,
                self.last_base_document_height + self.trailing_slack,
            );
            self.scroll.layout(self.viewport.size, doc);
        }
        true
    }
    pub fn trailing_slack(&self) -> f32 {
        self.trailing_slack
    }
    /// Hold a specific vertical scroll origin while `following == true`.
    /// Any manual upward scroll or `stop_following()` automatically clears it.
    pub fn set_reading_page_origin(&mut self, origin: Option<f32>) -> bool {
        let Some(state) = &mut self.reading else {
            return false;
        };
        let next = origin.filter(|y| y.is_finite()).map(|y| y.max(0.0));
        let changed = match (state.page_origin, next) {
            (Some(a), Some(b)) => (a - b).abs() > 0.01,
            (None, None) => false,
            _ => true,
        };
        state.page_origin = next;
        self.scroll.cancel_page_animation();
        if state.following
            && let Some(target) = next
        {
            let clamped = target.clamp(0.0, self.scroll.limit().y);
            if (clamped - self.scroll.offset.y).abs() > 0.01 {
                self.scroll.scroll_by(0.0, clamped - self.scroll.offset.y);
            }
        }
        changed
    }
    /// Smoothly transition to `origin` using the existing Design System ease-out
    /// scroll animation (`listExpansion` / `disclosure_reveal`). Default
    /// `ReadingPageMotion::Standard` settles immediately when Reduce Motion is
    /// enabled; use `set_reading_page_origin_with_motion` to opt into a
    /// simplified reduced-motion transition.
    pub fn set_reading_page_origin_animated(&mut self, origin: Option<f32>) -> bool {
        self.set_reading_page_origin_with_motion(
            origin,
            crate::scroll_view::ReadingPageMotion::Standard,
        )
    }
    /// Smoothly transition to `origin` under an explicit `ReadingPageMotion`
    /// policy. Same-target calls never restart an in-flight transition; zero
    /// displacement and `None` settle immediately without residual animation.
    /// Hosts without a motion clock or animation frame permission settle
    /// immediately. Returns `true` when a new in-flight animation was started.
    pub fn set_reading_page_origin_with_motion(
        &mut self,
        origin: Option<f32>,
        motion: crate::scroll_view::ReadingPageMotion,
    ) -> bool {
        let Some(state) = &mut self.reading else {
            return false;
        };
        let next = origin.filter(|y| y.is_finite()).map(|y| y.max(0.0));
        state.page_origin = next;
        match next {
            Some(target) if state.following => {
                let clamped = target.clamp(0.0, self.scroll.limit().y);
                if self.has_motion_context {
                    self.scroll.animate_page_y(clamped, motion)
                } else {
                    self.scroll.cancel_page_animation();
                    if (clamped - self.scroll.offset.y).abs() > 0.01 {
                        self.scroll.scroll_by(0.0, clamped - self.scroll.offset.y);
                    }
                    false
                }
            }
            _ => {
                self.scroll.cancel_page_animation();
                false
            }
        }
    }
    pub fn is_page_animating(&self) -> bool {
        self.scroll.is_page_animating()
    }
    pub fn is_page_animating_to(&self, origin: f32) -> bool {
        origin.is_finite()
            && self
                .scroll
                .is_page_animating_to_y(origin.max(0.0).clamp(0.0, self.scroll.limit().y))
    }
    pub fn reading_page_origin(&self) -> Option<f32> {
        self.reading.as_ref().and_then(|s| s.page_origin)
    }
    /// Snapshot current viewport, insets, real content bottom, and trailing slack.
    pub fn reading_viewport_metrics(&self) -> Option<content_reading::ReadingViewportMetrics> {
        let state = self.reading.as_ref()?;
        if self.viewport.size.height <= 0.0 {
            return None;
        }
        Some(content_reading::ReadingViewportMetrics {
            scroll_y: self.scroll.offset.y,
            viewport_top: self.viewport.min_y(),
            viewport_height: self.viewport.size.height,
            top_inset: self.last_top_inset,
            bottom_inset: self.last_bottom_inset,
            content_height: self.last_real_content_height,
            base_document_height: self.last_base_document_height,
            trailing_slack: self.trailing_slack,
            limit_y: self.scroll.limit().y,
            following: state.following,
            page_origin: state.page_origin,
        })
    }
    /// Find a text line top (in document Y coordinates) that spans `target_doc_y`
    /// and lies strictly after `min_doc_y`, to avoid slicing a line on page advance.
    pub fn aligned_line_top_for_doc_y(&self, target_doc_y: f32, min_doc_y: f32) -> Option<f32> {
        if !target_doc_y.is_finite() || !min_doc_y.is_finite() || self.viewport.size.height <= 0.0 {
            return None;
        }
        fn walk(
            node: &Content,
            viewport_top: f32,
            scroll_y: f32,
            target_doc_y: f32,
            min_doc_y: f32,
            best: &mut Option<f32>,
        ) {
            if !node.active() {
                return;
            }
            if let Some(surface) = node.component.text_surface()
                && let Some(paragraph) = surface.paragraph.as_ref()
            {
                let base_doc_y =
                    surface.inner.min_y() - surface.scroll.visual_offset().y - viewport_top
                        + scroll_y;
                for line in &paragraph.lines {
                    let top = base_doc_y + line.top as f32;
                    let bottom = top + line.height as f32;
                    if top <= target_doc_y + 0.5
                        && bottom > target_doc_y - 0.5
                        && top > min_doc_y + 1.0
                    {
                        *best = Some(match *best {
                            Some(prev) => prev.min(top),
                            None => top,
                        });
                    }
                }
            }
            for child in node.component.children() {
                walk(child, viewport_top, scroll_y, target_doc_y, min_doc_y, best);
            }
        }
        let mut best = None;
        for child in &self.children {
            walk(
                child,
                self.viewport.min_y(),
                self.scroll.offset.y,
                target_doc_y,
                min_doc_y,
                &mut best,
            );
        }
        best
    }
    /// Asymmetric four-edge document insets; the original focus bleed remains a minimum.
    pub fn content_insets(mut self, insets: crate::layout::Insets) -> Self {
        self.content_insets = crate::layout::Insets::new(
            finite(insets.top),
            finite(insets.right),
            finite(insets.bottom),
            finite(insets.left),
        );
        self
    }
    /// Opt in to `space-tight` leading padding (with focus outset protection)
    /// when this scroll container hosts horizontal `toolbar_tabs`.
    pub fn compact_toolbar_tabs_leading(mut self, enabled: bool) -> Self {
        self.compact_toolbar_tabs_leading = enabled;
        self
    }
    /// Standalone navigation list. The first action uses the same top and
    /// side inset as a fixed navigation action above a scrolling region.
    pub fn navigation_list(self) -> Self {
        let inset = NavigationMetrics::current().pane_inset;
        self.navigation_gutter_insets(crate::layout::Insets::new(inset, inset, inset, inset))
    }
    /// Opt-in navigation pane gutter: absorbs horizontal focus bleed (`>= bleed`)
    /// inside `horizontal_inset` (`8pt` default) so fixed headers and scrolling rows
    /// share exact `L0 = 8 / R0 = W - 8` edges with `0.0pt` overflow drift, while
    /// preserving tight `top` (`2pt`) and `bottom` (`4pt`) vertical spacing.
    pub fn navigation_gutter(self, horizontal_inset: f32) -> Self {
        let m = NavigationMetrics::current();
        let h = finite(horizontal_inset).max(0.0);
        self.navigation_gutter_insets(crate::layout::Insets::new(
            m.scroll_top_bleed,
            h,
            m.scroll_bottom_bleed,
            h,
        ))
    }
    /// Opt-in navigation pane gutter with explicit four-edge insets.
    pub fn navigation_gutter_insets(mut self, insets: crate::layout::Insets) -> Self {
        self.navigation_gutter = Some(crate::layout::Insets::new(
            finite(insets.top).max(0.0),
            finite(insets.right).max(0.0),
            finite(insets.bottom).max(0.0),
            finite(insets.left).max(0.0),
        ));
        self
    }
    fn document_gutter(&self, text: &mut dyn ButtonTextRenderer) -> (f32, crate::layout::Insets) {
        let focus = crate::extended::ControlFrame::new(Rect::default(), None)
            .focus_bounds(text.backing_scale());
        let bleed = (-focus.min_x()).max(0.);
        if let Some(nav) = self.navigation_gutter {
            return (
                bleed,
                crate::layout::Insets::new(
                    nav.top,
                    nav.right.max(bleed),
                    nav.bottom,
                    nav.left.max(bleed),
                ),
            );
        }
        let (h_floor, v_floor) = if self.toolbar_tabs {
            let (h_pad, v_pad, _) = crate::toolbar::tab_geometry(text);
            (bleed.max(h_pad), bleed.max(v_pad))
        } else {
            (bleed, bleed)
        };
        let left_floor = if self.toolbar_tabs && self.compact_toolbar_tabs_leading {
            crate::toolbar::tab_leading_inset(text)
        } else {
            h_floor
        };
        (
            bleed,
            crate::layout::Insets::new(
                v_floor.max(self.content_insets.top),
                h_floor.max(self.content_insets.right),
                v_floor.max(self.content_insets.bottom),
                left_floor.max(self.content_insets.left),
            ),
        )
    }
    fn overflow_gutter(&self, bleed: f32, right_gutter: f32) -> f32 {
        if self.navigation_gutter.is_some() {
            return 0.0;
        }
        if self.scroll.scrollbar_requested(true)
            && self.scroll.scroll_policy().1 != crate::ScrollPolicy::Disabled
        {
            let band = proposal::SCROLLBAR_WIDTH
                + proposal::SCROLLBAR_INSET
                + tekes_ui_tokens::Spacing::Micro.value();
            (band + bleed - right_gutter).max(0.)
        } else {
            0.
        }
    }
    /// Outer width needed for a document's minimum content width. The caller
    /// supplies whether that document overflows its allocated vertical extent;
    /// padding, focus bleed and requested scrollbar space remain owner policy.
    pub fn outer_width_for_content(
        &self,
        text: &mut dyn ButtonTextRenderer,
        width: f32,
        vertical_overflow: bool,
    ) -> f32 {
        let (bleed, insets) = self.document_gutter(text);
        finite(width)
            + insets.left
            + insets.right
            + if vertical_overflow {
                self.overflow_gutter(bleed, insets.right)
            } else {
                0.
            }
    }
    pub(super) fn scrollbar_track(&self, vertical: bool) -> Rect {
        if vertical {
            Rect::new(
                self.viewport.max_x() - proposal::SCROLLBAR_WIDTH - proposal::SCROLLBAR_INSET,
                self.viewport.min_y(),
                proposal::SCROLLBAR_WIDTH,
                self.viewport.size.height,
            )
        } else {
            Rect::new(
                self.viewport.min_x(),
                self.viewport.max_y() - proposal::SCROLLBAR_WIDTH - proposal::SCROLLBAR_INSET,
                self.viewport.size.width,
                proposal::SCROLLBAR_WIDTH,
            )
        }
    }
    fn scrollbar_hit_track(&self, vertical: bool) -> Rect {
        self.scrollbar_track(vertical)
            .inset(-tekes_ui_tokens::Spacing::Micro.value())
            .intersection(&self.clip)
            .unwrap_or_default()
    }
    fn scrollbar_presentation_visible(&self, vertical: bool) -> bool {
        self.scroll.scrollbar_visible(vertical)
            && (self.pointer_hovered || self.scrollbar_pointer == Some(vertical))
    }
    fn update_pointer_hover(&mut self, point: Point, in_curve: bool) -> bool {
        let inside = in_curve && self.viewport.contains(point) && self.clip.contains(point);
        let changed = self.pointer_hovered != inside;
        self.pointer_hovered = inside;
        changed
    }
    fn pointer_move(&mut self, point: Point, in_curve: bool) -> ContentResponse {
        let hover_changed = self.update_pointer_hover(point, in_curve);
        if let Some(vertical) = self.scrollbar_pointer {
            let track = self.scrollbar_hit_track(vertical);
            let moved = self
                .scroll
                .pointer_drag(point, track, Self::minimum_thumb());
            ContentResponse {
                consumed: true,
                changed: moved || hover_changed,
                ..Default::default()
            }
        } else {
            ContentResponse {
                changed: hover_changed,
                ..Default::default()
            }
        }
    }
    pub(super) fn minimum_thumb() -> f32 {
        proposal::metric("size", "size-row-height").expect("existing scrollbar minimum")
    }
    fn decide_scroll_pointer(
        &self,
        request: &action_preparation::OwnedActionRequest,
    ) -> Option<PreparedScrollContentPointer> {
        let action_preparation::OwnedActionRequest::Pointer(event) = request else {
            return None;
        };
        let routed = event.routing_event();
        let ContentEvent::PointerDown(point) = routed.as_ref() else {
            return None;
        };
        if !event.is_primary_pointer() || !self.pointer_hovered || !self.clip.contains(*point) {
            return None;
        }
        [true, false].into_iter().find_map(|vertical| {
            self.scroll
                .prepare_pointer_down(
                    *point,
                    vertical,
                    self.scrollbar_hit_track(vertical),
                    Self::minimum_thumb(),
                )
                .map(|scroll| PreparedScrollContentPointer {
                    scroll,
                    vertical,
                    viewport: self.viewport,
                    clip: self.clip,
                })
        })
    }
    fn apply_scroll_pointer(&mut self, decision: PreparedScrollContentPointer) {
        self.scroll.cancel_page_animation();
        self.scroll.apply_pointer_down(decision.scroll);
        self.scrollbar_pointer = Some(decision.vertical);
        if let Some(reading) = &mut self.reading {
            reading.observe_manual_history();
        }
        if self.trailing_slack > 0.0 {
            self.set_trailing_slack(0.0);
        }
    }
    pub(super) fn navigation_top_bleed_bounds(&self) -> Option<(f32, f32)> {
        let nav = self.navigation_gutter?;
        let focus_band = crate::extended::FocusRingMetrics::new(self.backing_scale).reserved_band();
        let top_extra = (focus_band - nav.top).max(0.0);
        let min_allowed = self.overlay_bounds.map_or(0.0, |b| b.min_y());
        Some((top_extra, min_allowed))
    }
    fn content_clip(&self, frame: Rect, clip: Rect) -> Rect {
        let mut child_clip = self
            .scroll
            .geometry(frame, Some(clip))
            .visible_viewport_rect()
            .unwrap_or_default();
        if let Some((top_extra, min_allowed)) = self.navigation_top_bleed_bounds() {
            // At scroll top (no rows scrolled under the fixed header), allow the first
            // row's focus halo (normal 3.5pt / IC 4.0pt + AA guard) to breathe into the
            // header's empty bottom margin without widening header-to-first-row spacing
            // or escaping an outer ancestor clip.
            if self.scroll.offset.y <= 0.01 && top_extra > 0.0 {
                let floor = min_allowed.max(clip.min_y());
                let new_top = (child_clip.origin.y - top_extra)
                    .max(floor)
                    .min(child_clip.origin.y);
                let delta = child_clip.origin.y - new_top;
                child_clip.origin.y = new_top;
                child_clip.size.height += delta;
            }
        } else if self.scroll.scrollbar_visible(true) {
            let edge = self
                .scrollbar_track(true)
                .inset(-tekes_ui_tokens::Spacing::Micro.value())
                .min_x();
            child_clip.size.width = (child_clip.max_x().min(edge) - child_clip.min_x()).max(0.);
        }
        child_clip
    }
    fn arrange_content(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        insets: crate::layout::Insets,
        width: f32,
        heights: &[f32],
    ) -> Rect {
        let origin = self.scroll.geometry(frame, Some(clip)).content_origin();
        let child_clip = self.content_clip(frame, clip);
        let child_overlay = self.overlay_bounds.unwrap_or(clip);
        let mut y = origin.y + insets.top;
        for (c, &h) in self.children.iter_mut().zip(heights) {
            propagate_overlay_bounds(c, Some(child_overlay));
            c.arrange(
                text,
                Rect::new(origin.x + insets.left, y, width, h),
                child_clip,
            );
            y += h;
        }
        child_clip
    }
}
#[derive(Debug, PartialEq)]
struct PreparedScrollContentPointer {
    scroll: crate::scroll_view::ScrollPointerDecision,
    vertical: bool,
    viewport: Rect,
    clip: Rect,
}
impl action_preparation::OriginalActionDecision for PreparedScrollContentPointer {}
impl Component for ScrollContent {
    fn set_overlay_bounds(&mut self, bounds: Option<Rect>) {
        self.overlay_bounds = bounds;
    }
    fn host_reveal_local_clip(&self) -> Option<Rect> {
        // Publish only the local boundary; the planner intersects the moving
        // ancestor clip, just as arrange does. Freezing that ancestor here would
        // prevent an initially clipped nested viewport from being revealed.
        Some(self.content_clip(self.viewport, self.viewport))
    }
    fn pointer_event_in_region(&mut self, event: &ContentEvent, inside: bool) -> ContentResponse {
        if !event.is_primary_pointer() {
            return event.deliver(self);
        }
        match event.routing_event().as_ref() {
            ContentEvent::PointerMove(point) => self.pointer_move(*point, inside),
            ContentEvent::PointerUp(point) => {
                let hover_changed = self.update_pointer_hover(*point, inside);
                let mut response = event.deliver(self);
                response.changed |= hover_changed;
                response
            }
            _ => event.deliver(self),
        }
    }
    fn reading_scroll_source(&self) -> bool {
        true
    }
    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Recursive
    }
    fn has_stable_hooks(&self) -> bool {
        true
    }
    fn supports_prepared_lifecycle(&self) -> bool {
        true
    }
    fn interactive(&self) -> bool {
        true
    }
    fn children(&self) -> &[Content] {
        &self.children
    }
    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        Some(&mut self.children)
    }
    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        // A horizontal document uses its natural width (and natural cross-axis
        // height when vertical scrolling is disabled and no explicit height is pinned).
        let mut child_cross = 0_f32;
        let width = if self.horizontal {
            let (_, insets) = self.document_gutter(text);
            let mut document = 0_f32;
            for child in &mut self.children {
                let measured = child
                    .measure_intrinsic(text, Size::new(1e8, available.height))
                    .size;
                document = document.max(measured.width);
                child_cross += measured.height;
            }
            available.width.min(document + insets.left + insets.right)
        } else {
            available.width
        };
        let height = if let Some(h) = self.viewport_height {
            finite(h).min(available.height)
        } else if self.fit_content_height && !self.horizontal {
            let (_, insets) = self.document_gutter(text);
            let width = (available.width - insets.left - insets.right).max(0.);
            let height: f32 = self
                .children
                .iter_mut()
                .map(|child| child.measure(text, Size::new(width, 1e8)).size.height)
                .sum();
            (insets.top + height + insets.bottom).min(available.height)
        } else if self.horizontal && self.scroll.scroll_policy().1 == crate::ScrollPolicy::Disabled
        {
            let (_, insets) = self.document_gutter(text);
            let scrollbar_band = if self.scroll.scrollbar_requested(false) {
                proposal::SCROLLBAR_WIDTH + proposal::SCROLLBAR_INSET
            } else {
                0.
            };
            (insets.top + insets.bottom + child_cross + scrollbar_band).min(available.height)
        } else {
            available.height
        };
        MeasuredChild::new(Size::new(width, height))
    }
    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        if self.viewport != frame || self.clip != frame.intersection(&clip).unwrap_or_default() {
            self.scroll.pointer_up();
            self.scrollbar_pointer = None;
            self.pointer_hovered = false;
        }
        self.backing_scale = text.backing_scale();
        self.has_motion_context =
            text.motion_context().is_some() && text.animation_frames_allowed();
        if let Some(m) = text.motion_context() {
            self.scroll.set_reduced_motion(m.reduced_motion);
            if let Some(previous) = self.last_frame {
                self.scroll
                    .tick(m.now.saturating_sub(previous).as_secs_f32());
            }
            self.last_frame = Some(m.now);
            if self.scroll.needs_animation() {
                text.request_animation_frame();
            }
        }
        let reading_anchor = self
            .reading
            .as_ref()
            .and_then(|s| s.capture_with_children(&self.scroll, Some(&self.children)));
        self.viewport = frame;
        self.clip = frame.intersection(&clip).unwrap_or_default();
        // Scroll is a viewport: reserve the existing ControlFrame focus bleed
        // in document geometry, rather than relaxing the ancestor clip.
        let (bleed, insets) = self.document_gutter(text);
        let mut width = (frame.size.width - insets.left - insets.right).max(0.0);
        if self.horizontal {
            width = self
                .children
                .iter_mut()
                .map(|child| {
                    child
                        .measure_intrinsic(text, Size::new(1e8, frame.size.height))
                        .size
                        .width
                })
                .fold(width, f32::max);
        }
        let base_width = width;
        let overflow_width = (base_width - self.overflow_gutter(bleed, insets.right)).max(0.);
        let viewport_grew = frame.size.width > self.last_viewport_size.width
            || frame.size.height > self.last_viewport_size.height;
        let try_overflow_first =
            self.last_vertical_overflow && overflow_width < base_width && !viewport_grew;
        let (mut child_heights, mut height): (Vec<f32>, f32);
        if try_overflow_first {
            width = overflow_width;
            let available = Size::new(width, 1e8);
            child_heights = self
                .children
                .iter_mut()
                .map(|c| c.measure(text, available).size.height)
                .collect();
            height = insets.top + insets.bottom + child_heights.iter().sum::<f32>();
            let shrunk_near_viewport =
                height < self.last_overflow_height && height <= frame.size.height * 1.15;
            if height <= frame.size.height || shrunk_near_viewport {
                let wide_available = Size::new(base_width, 1e8);
                let wide_heights: Vec<f32> = self
                    .children
                    .iter_mut()
                    .map(|c| c.measure(text, wide_available).size.height)
                    .collect();
                let wide_height = insets.top + insets.bottom + wide_heights.iter().sum::<f32>();
                if wide_height <= frame.size.height {
                    width = base_width;
                    child_heights = wide_heights;
                    height = wide_height;
                    self.last_vertical_overflow = false;
                    self.last_overflow_height = 0.;
                } else {
                    self.last_vertical_overflow = true;
                    self.last_overflow_height = height;
                }
            } else {
                self.last_vertical_overflow = true;
                self.last_overflow_height = height;
            }
        } else {
            let available = Size::new(base_width, 1e8);
            child_heights = self
                .children
                .iter_mut()
                .map(|c| c.measure(text, available).size.height)
                .collect();
            height = insets.top + insets.bottom + child_heights.iter().sum::<f32>();
            if height > frame.size.height && overflow_width < base_width {
                width = overflow_width;
                let available = Size::new(width, 1e8);
                child_heights = self
                    .children
                    .iter_mut()
                    .map(|child| child.measure(text, available).size.height)
                    .collect();
                height = insets.top + insets.bottom + child_heights.iter().sum::<f32>();
                self.last_vertical_overflow = height > frame.size.height;
                self.last_overflow_height = if self.last_vertical_overflow {
                    height
                } else {
                    0.
                };
            } else {
                self.last_vertical_overflow = false;
                self.last_overflow_height = 0.;
            }
        }
        self.last_viewport_size = frame.size;
        self.last_top_inset = insets.top;
        self.last_bottom_inset = insets.bottom;
        self.last_real_content_height = (height - insets.bottom).max(insets.top);
        self.last_base_document_height = height;
        // Keep temporary paged-output trailing slack atomically consistent with the
        // freshly measured base document height before `scroll.layout()` clamps
        // `offset.y`. Otherwise a transient `bottom_inset` shrink (e.g. a 36pt
        // queued-message strip disappearing) or echo-turn reflow clamps `scroll_y`
        // and shifts the painted frame down until the next post-layout pass.
        if let Some(origin) = self
            .reading
            .as_ref()
            .filter(|r| r.following)
            .and_then(|r| r.page_origin)
        {
            let raw = origin + frame.size.height - height;
            self.trailing_slack = if origin > 0.5 && raw > 0.0 {
                raw + 0.01
            } else {
                0.0
            };
        }
        let document = Size::new(
            if self.horizontal {
                width + insets.left + insets.right
            } else {
                frame.size.width
            },
            height + self.trailing_slack,
        );
        if document != self.scroll.document_size() {
            self.scrollbar_pointer = None;
        }
        self.scroll.layout(frame.size, document);
        if let Some(rect) = self.reveal_horizontal.take() {
            let left = rect.min_x() + if self.toolbar_tabs { 0. } else { insets.left };
            let right = rect.max_x()
                + if self.toolbar_tabs {
                    insets.left + insets.right
                } else {
                    insets.right
                };
            let target = if left < self.scroll.offset.x {
                left
            } else if right > self.scroll.offset.x + frame.size.width {
                right - frame.size.width
            } else {
                self.scroll.offset.x
            };
            self.scroll.scroll_by(target - self.scroll.offset.x, 0.);
        }
        if self
            .scrollbar_pointer
            .is_some_and(|vertical| !self.scroll.scrollbar_visible(vertical))
        {
            self.scroll.pointer_up();
            self.scrollbar_pointer = None;
        }
        if let Some(reading) = &mut self.reading {
            reading.prepare(&mut self.scroll);
        }
        let visible = self.arrange_content(text, frame, clip, insets, width, &child_heights);
        if let Some(id) = self.initial_reveal.take()
            && let Some(row) = self
                .children
                .iter()
                .find_map(|child| child.anchor_frame(id))
            && self.reveal(row) != row
        {
            self.arrange_content(text, frame, clip, insets, width, &child_heights);
        }
        let (restored, collected) = self.reading.as_mut().map_or((false, None), |reading| {
            reading.restore_and_collect(&mut self.scroll, &self.children, visible, reading_anchor)
        });
        if restored {
            self.arrange_content(text, frame, clip, insets, width, &child_heights);
        }
        if let Some(reading) = &mut self.reading {
            reading.record_collected(&self.scroll, &self.children, visible, collected);
        }
    }
    fn paint(
        &mut self,
        scene: &mut Scene,
        _: &mut dyn ButtonTextRenderer,
        _: Rect,
        _: Rect,
        theme: ContentTheme,
    ) {
        for vertical in [true, false] {
            if self.scrollbar_presentation_visible(vertical) {
                let thumb = self.scroll.thumb(
                    vertical,
                    self.scrollbar_track(vertical),
                    Self::minimum_thumb(),
                );
                if let Some(thumb) = thumb.intersection(&self.clip) {
                    scene.push_quad(
                        tekes_ui_scene::Quad::new(
                            thumb,
                            theme
                                .palette
                                .color("scrollbar-thumb")
                                .expect("scrollbar Theme ink"),
                        )
                        .with_corner_radius(proposal::SCROLLBAR_WIDTH * 0.5),
                    );
                }
            }
        }
    }
    fn event(&mut self, event: &ContentEvent) -> ContentResponse {
        match event {
            ContentEvent::PointerDown(_) => {
                if let Some(decision) = self.decide_scroll_pointer(
                    &action_preparation::OwnedActionRequest::Pointer(event.clone()),
                ) {
                    self.apply_scroll_pointer(decision);
                    ContentResponse {
                        consumed: true,
                        changed: true,
                        capture_pointer: true,
                        ..Default::default()
                    }
                } else {
                    ContentResponse::default()
                }
            }
            ContentEvent::PointerMove(point) => self.pointer_move(*point, true),
            ContentEvent::PointerUp(_) if self.scrollbar_pointer.is_some() => {
                self.scroll.pointer_up();
                self.scrollbar_pointer = None;
                ContentResponse::consumed(true)
            }
            ContentEvent::Scroll {
                delta,
                precise,
                begin,
                end,
                momentum,
                time,
                ..
            } => {
                // Match the existing TextSurface wheel contract at this input
                // boundary. ScrollArea itself consumes logical point offsets.
                let step = ScrollArea::wheel_step(*precise);
                let delta = Point::new(delta.x * step, delta.y * step);
                if self
                    .reading
                    .as_mut()
                    .is_some_and(|reading| !reading.observe_scroll(delta, *begin, *momentum))
                {
                    self.scroll_gesture_owned = false;
                    self.momentum_contained = false;
                    return ContentResponse::default();
                }
                if *begin && !*momentum {
                    self.scroll_gesture_owned = false;
                    self.momentum_contained = false;
                }
                let axis_eligible = self.scroll.axis_enabled_for_delta(delta);
                let was_owned = self.scroll_gesture_owned;
                let was_contained = self.momentum_contained;
                let changed = self
                    .scroll
                    .wheel_at(delta, *precise, *begin, *end, *momentum, *time);
                if self.trailing_slack > 0.0 && self.reading.as_ref().is_some_and(|r| !r.following)
                {
                    self.set_trailing_slack(0.0);
                }
                if *begin && !*momentum {
                    self.scroll_gesture_owned = changed
                        || (axis_eligible
                            && (self.scroll.active_wheel_gesture()
                                || self.scroll.overscroll != Point::default()));
                }
                let contained = if *momentum {
                    was_owned
                        || was_contained
                        || axis_eligible
                        || self.scroll.active_wheel_gesture()
                } else {
                    self.scroll_gesture_owned
                };
                if *end {
                    if *momentum {
                        self.scroll_gesture_owned = false;
                        self.momentum_contained = false;
                    } else if self.scroll_gesture_owned {
                        self.scroll_gesture_owned = false;
                        self.momentum_contained = true;
                    }
                }
                ContentResponse {
                    consumed: changed || contained,
                    changed,
                    ..Default::default()
                }
            }
            ContentEvent::Cancel => {
                self.scroll.cancel();
                self.scrollbar_pointer = None;
                self.pointer_hovered = false;
                self.last_frame = None;
                self.scroll_gesture_owned = false;
                self.momentum_contained = false;
                if let Some(reading) = &mut self.reading {
                    reading.fence_momentum();
                }
                ContentResponse::default()
            }
            _ => ContentResponse::default(),
        }
    }
    fn reveal(&mut self, descendant: Rect) -> Rect {
        let g = self.scroll.geometry(self.viewport, None);
        let origin = g.content_origin();
        let old = g.visual_offset();
        self.scroll
            .reveal_focus(descendant.offset(-origin.x, -origin.y), self.backing_scale);
        let new = self.scroll.visual_offset();
        if new != old {
            self.stop_following();
        }
        descendant.offset(old.x - new.x, old.y - new.y)
    }
    fn lifecycle(&mut self, event: Lifecycle) {
        self.reading_mounted = event == Lifecycle::Mounted;
        if event == Lifecycle::Unmounted {
            self.last_frame = None;
            self.scroll_gesture_owned = false;
            self.momentum_contained = false;
            self.reading_unmounted();
        }
    }
}

/// The forwarding value keeps existing sized renderer APIs source-compatible.
pub(crate) struct FrameTextAdapter<'a>(
    pub(crate) &'a mut dyn ButtonTextRenderer,
    pub(crate) Option<&'a mut bool>,
    pub(crate) bool,
);
impl ButtonTextRenderer for FrameTextAdapter<'_> {
    fn icon_renderer(&mut self) -> Option<&mut dyn crate::layout_view::IconRenderer> {
        self.0.icon_renderer()
    }
    fn resolved_font_size(&mut self, role: proposal::TextRole) -> f32 {
        self.0.resolved_font_size(role)
    }
    fn text_surface_host(&mut self) -> Option<&mut dyn crate::TextSurfaceHost> {
        self.0.text_surface_host()
    }
    fn measure(&mut self, t: &str, r: proposal::TextRole, w: f32) -> Size {
        self.0.measure(t, r, w)
    }
    fn draw(
        &mut self,
        s: &mut Scene,
        t: &str,
        r: proposal::TextRole,
        f: Rect,
        a: ButtonTextAlign,
        i: Rgba,
    ) {
        self.0.draw(s, t, r, f, a, i)
    }
    fn motion_context(&self) -> Option<ControlMotionContext> {
        self.0.motion_context()
    }
    fn reduce_transparency(&self) -> bool {
        self.0.reduce_transparency()
    }
    fn layout_direction(&self) -> LayoutDirection {
        self.0.layout_direction()
    }
    fn ui_locale(&self) -> Option<&str> {
        self.0.ui_locale()
    }
    fn animation_frames_allowed(&self) -> bool {
        self.2 && self.0.animation_frames_allowed()
    }
    fn request_animation_frame(&mut self) {
        if !self.animation_frames_allowed() {
            return;
        }
        if let Some(requested) = &mut self.1 {
            **requested = true;
        }
        self.0.request_animation_frame()
    }
    fn backing_scale(&self) -> f32 {
        self.0.backing_scale()
    }
    fn first_line_height(&mut self, t: &str, r: proposal::TextRole, w: f32) -> f32 {
        self.0.first_line_height(t, r, w)
    }
    fn cap_height(&mut self, role: proposal::TextRole) -> Option<f32> {
        self.0.cap_height(role)
    }
    fn first_baseline(&mut self, t: &str, r: proposal::TextRole, w: f32) -> Option<f32> {
        self.0.first_baseline(t, r, w)
    }
    fn measure_tabular(&mut self, t: &str, r: proposal::TextRole, w: f32) -> Size {
        self.0.measure_tabular(t, r, w)
    }
    fn draw_tabular(
        &mut self,
        s: &mut Scene,
        t: &str,
        r: proposal::TextRole,
        f: Rect,
        a: ButtonTextAlign,
        i: Rgba,
    ) {
        self.0.draw_tabular(s, t, r, f, a, i)
    }
}

pub(crate) struct TextAdapter<'a>(pub(crate) &'a mut dyn ButtonTextRenderer);
impl ButtonTextRenderer for TextAdapter<'_> {
    fn icon_renderer(&mut self) -> Option<&mut dyn crate::layout_view::IconRenderer> {
        self.0.icon_renderer()
    }
    fn resolved_font_size(&mut self, role: proposal::TextRole) -> f32 {
        self.0.resolved_font_size(role)
    }
    fn text_surface_host(&mut self) -> Option<&mut dyn crate::TextSurfaceHost> {
        self.0.text_surface_host()
    }
    fn measure(&mut self, t: &str, r: proposal::TextRole, w: f32) -> Size {
        self.0.measure(t, r, w)
    }
    fn draw(
        &mut self,
        s: &mut Scene,
        t: &str,
        r: proposal::TextRole,
        f: Rect,
        a: ButtonTextAlign,
        i: Rgba,
    ) {
        self.0.draw(s, t, r, f, a, i)
    }
    fn motion_context(&self) -> Option<ControlMotionContext> {
        self.0.motion_context()
    }
    fn reduce_transparency(&self) -> bool {
        self.0.reduce_transparency()
    }
    fn layout_direction(&self) -> LayoutDirection {
        self.0.layout_direction()
    }
    fn ui_locale(&self) -> Option<&str> {
        self.0.ui_locale()
    }
    fn animation_frames_allowed(&self) -> bool {
        self.0.animation_frames_allowed()
    }
    fn request_animation_frame(&mut self) {
        self.0.request_animation_frame()
    }
    fn backing_scale(&self) -> f32 {
        self.0.backing_scale()
    }
    fn first_line_height(&mut self, t: &str, r: proposal::TextRole, w: f32) -> f32 {
        self.0.first_line_height(t, r, w)
    }
    fn cap_height(&mut self, role: proposal::TextRole) -> Option<f32> {
        self.0.cap_height(role)
    }
    fn first_baseline(&mut self, t: &str, r: proposal::TextRole, w: f32) -> Option<f32> {
        self.0.first_baseline(t, r, w)
    }
    fn measure_tabular(&mut self, t: &str, r: proposal::TextRole, w: f32) -> Size {
        self.0.measure_tabular(t, r, w)
    }
    fn draw_tabular(
        &mut self,
        s: &mut Scene,
        t: &str,
        r: proposal::TextRole,
        f: Rect,
        a: ButtonTextAlign,
        i: Rgba,
    ) {
        self.0.draw_tabular(s, t, r, f, a, i)
    }
}

pub(crate) struct DirectionTextAdapter<'a>(
    pub(crate) &'a mut dyn ButtonTextRenderer,
    pub(crate) LayoutDirection,
);
impl ButtonTextRenderer for DirectionTextAdapter<'_> {
    fn icon_renderer(&mut self) -> Option<&mut dyn crate::layout_view::IconRenderer> {
        self.0.icon_renderer()
    }
    fn resolved_font_size(&mut self, role: proposal::TextRole) -> f32 {
        self.0.resolved_font_size(role)
    }
    fn text_surface_host(&mut self) -> Option<&mut dyn crate::TextSurfaceHost> {
        self.0.text_surface_host()
    }
    fn measure(&mut self, t: &str, r: proposal::TextRole, w: f32) -> Size {
        self.0.measure(t, r, w)
    }
    fn draw(
        &mut self,
        s: &mut Scene,
        t: &str,
        r: proposal::TextRole,
        f: Rect,
        a: ButtonTextAlign,
        i: Rgba,
    ) {
        self.0.draw(s, t, r, f, a, i)
    }
    fn motion_context(&self) -> Option<ControlMotionContext> {
        self.0.motion_context()
    }
    fn reduce_transparency(&self) -> bool {
        self.0.reduce_transparency()
    }
    fn layout_direction(&self) -> LayoutDirection {
        if self.1.is_rtl() {
            LayoutDirection::Rtl
        } else {
            self.0.layout_direction()
        }
    }
    fn ui_locale(&self) -> Option<&str> {
        self.0.ui_locale()
    }
    fn animation_frames_allowed(&self) -> bool {
        self.0.animation_frames_allowed()
    }
    fn request_animation_frame(&mut self) {
        self.0.request_animation_frame()
    }
    fn backing_scale(&self) -> f32 {
        self.0.backing_scale()
    }
    fn first_line_height(&mut self, t: &str, r: proposal::TextRole, w: f32) -> f32 {
        self.0.first_line_height(t, r, w)
    }
    fn cap_height(&mut self, role: proposal::TextRole) -> Option<f32> {
        self.0.cap_height(role)
    }
    fn first_baseline(&mut self, t: &str, r: proposal::TextRole, w: f32) -> Option<f32> {
        self.0.first_baseline(t, r, w)
    }
    fn measure_tabular(&mut self, t: &str, r: proposal::TextRole, w: f32) -> Size {
        self.0.measure_tabular(t, r, w)
    }
    fn draw_tabular(
        &mut self,
        s: &mut Scene,
        t: &str,
        r: proposal::TextRole,
        f: Rect,
        a: ButtonTextAlign,
        i: Rgba,
    ) {
        self.0.draw_tabular(s, t, r, f, a, i)
    }
}
#[derive(Debug)]
struct CachedRevealParagraph {
    text: String,
    role: proposal::TextRole,
    width_bits: Option<u32>,
    type_scale_bits: u32,
    paragraph: std::rc::Rc<tekes_ui_text::Paragraph>,
}

#[derive(Debug)]
pub struct TextContent {
    secondary_ink: bool,
    collapse_when_blank: bool,
    text_reveal: Option<crate::TextRevealState>,
    reveal_paragraph: Option<CachedRevealParagraph>,
    pub(crate) text: String,
    pub(crate) role: proposal::TextRole,
}
impl TextContent {
    /// Retain body metrics while using the surface's secondary label ink.
    pub fn section_label(text: impl Into<String>) -> Self {
        Self {
            secondary_ink: true,
            ..Self::new(text)
        }
    }
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            secondary_ink: false,
            collapse_when_blank: false,
            text_reveal: None,
            reveal_paragraph: None,
            text: text.into(),
            role: proposal::TextRole::UiBody,
        }
    }
    /// Opt in to arrival-based text reveal using a shared, cloneable state handle.
    /// Static text remains off by default.
    pub fn with_text_reveal(mut self, state: crate::TextRevealState) -> Self {
        self.text_reveal = Some(state);
        self
    }
    /// Attach, replace, or disable arrival-based text reveal on this text node.
    pub fn set_text_reveal(&mut self, state: Option<crate::TextRevealState>) {
        self.text_reveal = state;
        if self.text_reveal.is_none() {
            self.reveal_paragraph = None;
        }
    }
    /// Read the currently attached arrival-reveal state handle, if any.
    pub fn text_reveal(&self) -> Option<&crate::TextRevealState> {
        self.text_reveal.as_ref()
    }
    /// Opt in to collapsing to zero geometry, zero baseline, skipped paint,
    /// and hidden accessibility semantics when the text is empty or contains
    /// only whitespace. Defaults to `false`.
    pub fn with_collapse_when_blank(mut self, collapse: bool) -> Self {
        self.collapse_when_blank = collapse;
        self
    }
    /// Toggle blank/whitespace collapsing on this text node.
    pub fn set_collapse_when_blank(&mut self, collapse: bool) {
        self.collapse_when_blank = collapse;
    }
    /// Whether this text node collapses when empty or whitespace-only.
    pub fn collapse_when_blank(&self) -> bool {
        self.collapse_when_blank
    }
    fn is_collapsed(&self) -> bool {
        self.collapse_when_blank && self.text.trim().is_empty()
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn set_text(&mut self, text: impl Into<String>) {
        let next = text.into();
        if self.text != next {
            self.text = next;
            self.reveal_paragraph = None;
        }
    }
    pub fn role(&self) -> proposal::TextRole {
        self.role
    }
    pub fn set_role(&mut self, role: proposal::TextRole) {
        if self.role != role {
            self.role = role;
            self.reveal_paragraph = None;
        }
    }
    /// Override the typographic role on this text node.
    pub fn with_role(mut self, role: proposal::TextRole) -> Self {
        self.set_role(role);
        self
    }
    fn resolve_ink(&self, theme: ContentTheme) -> Rgba {
        theme.foreground.unwrap_or_else(|| {
            let usage = match self.role {
                _ if self.secondary_ink => "data-category-label",
                proposal::TextRole::UiSecondary | proposal::TextRole::UiCaption => {
                    "data-category-label"
                }
                _ => "content",
            };
            tekes_ui_tokens::surface_palette::resolve_surface(
                theme.palette,
                theme.surface(),
                usage,
                "rest",
            )
            .expect("validated TextContent Surface packet")
            .text
        })
    }
    fn cached_reveal_paragraph(
        &mut self,
        host: &mut dyn crate::TextSurfaceHost,
        width: f32,
    ) -> std::rc::Rc<tekes_ui_text::Paragraph> {
        let wrap_width = width.is_finite().then_some(width.max(1.0));
        let width_bits = wrap_width.map(f32::to_bits);
        let type_scale_bits = host.type_scale().to_bits();
        if let Some(cached) = self.reveal_paragraph.as_ref().filter(|c| {
            c.text == self.text
                && c.role == self.role
                && c.type_scale_bits == type_scale_bits
                && (c.width_bits == width_bits
                    || (c.paragraph.lines.len() <= 1
                        && (c.paragraph.width as f32) <= width + 0.5
                        && c.width_bits
                            .is_none_or(|w| f32::from_bits(w) >= width - 0.5)))
        }) {
            return cached.paragraph.clone();
        }
        let paragraph = host.shape_surface(&self.text, self.role, wrap_width);
        self.reveal_paragraph = Some(CachedRevealParagraph {
            text: self.text.clone(),
            role: self.role,
            width_bits,
            type_scale_bits,
            paragraph: paragraph.clone(),
        });
        paragraph
    }
    pub(super) fn measure_with_label(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
        available: Size,
    ) -> MeasuredChild {
        if self.is_collapsed() {
            return MeasuredChild::new(Size::default());
        }
        let mut child = MeasuredChild::new(text.measure(&self.text, self.role, available.width));
        if let Some(baseline) = text.first_baseline(&self.text, self.role, available.width) {
            child = child.with_first_baseline(baseline);
        }
        child
    }
    pub(super) fn paint_with_label(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        theme: ContentTheme,
    ) {
        if self.is_collapsed() {
            return;
        }
        let ink = self.resolve_ink(theme);
        text.draw(
            scene,
            &self.text,
            self.role,
            frame,
            ButtonTextAlign::Leading,
            ink,
        );
    }
    /// Construct heading text (`TextRole::UiHeading`).
    pub fn heading(text: impl Into<String>) -> Self {
        Self::new(text).with_role(proposal::TextRole::UiHeading)
    }
    /// Construct label text (`TextRole::UiLabel`).
    pub fn label(text: impl Into<String>) -> Self {
        Self::new(text).with_role(proposal::TextRole::UiLabel)
    }
    /// Construct secondary explanatory text (`TextRole::UiSecondary`).
    pub fn secondary(text: impl Into<String>) -> Self {
        Self::new(text).with_role(proposal::TextRole::UiSecondary)
    }
    /// Construct caption/helper text (`TextRole::UiCaption`).
    pub fn caption(text: impl Into<String>) -> Self {
        Self::new(text).with_role(proposal::TextRole::UiCaption)
    }
    pub(super) fn text_effects_work(&self, n: usize) -> Result<usize, PreparedEffectsError> {
        PreparedEffects::local_work(n)?
            .checked_add(
                self.text
                    .len()
                    .checked_mul(n.max(1))
                    .ok_or(PreparedEffectsError::CounterCapacity)?,
            )
            .ok_or(PreparedEffectsError::CounterCapacity)
    }
}
impl Component for TextContent {
    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Local
    }
    fn has_stable_hooks(&self) -> bool {
        true
    }
    fn supports_prepared_lifecycle(&self) -> bool {
        true
    }
    fn semantic_hidden(&self) -> bool {
        self.is_collapsed()
    }
    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        if self.is_collapsed() {
            return MeasuredChild::new(Size::default());
        }
        if self.text_reveal.is_some()
            && let Some(host) = text.text_surface_host()
        {
            let paragraph = self.cached_reveal_paragraph(host, available.width);
            let measured_width = ((paragraph.width * 64.0).ceil() / 64.0) as f32;
            let mut child = MeasuredChild::new(Size::new(
                measured_width.min(available.width),
                paragraph.height as f32,
            ));
            if let Some(baseline) = paragraph
                .lines
                .first()
                .map(|line| line.baseline_y as f32)
                .filter(|v| v.is_finite())
            {
                child = child.with_first_baseline(baseline);
            }
            return child;
        }
        self.measure_with_label(text, available)
    }
    fn paint(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        theme: ContentTheme,
    ) {
        if self.is_collapsed() {
            return;
        }
        let ink = self.resolve_ink(theme);
        let Some(reveal_state) = self.text_reveal.clone() else {
            text.draw(
                scene,
                &self.text,
                self.role,
                frame,
                ButtonTextAlign::Leading,
                ink,
            );
            return;
        };
        let reveal_frame = reveal_state.sync_and_sample(
            &self.text,
            text.motion_context(),
            text.animation_frames_allowed(),
        );
        if reveal_frame.needs_frame() {
            text.request_animation_frame();
        }
        if let Some(host) = text.text_surface_host() {
            let paragraph = self.cached_reveal_paragraph(host, frame.size.width);
            let y = if !frame.size.height.is_finite() {
                frame.min_y()
            } else {
                frame.min_y() + (frame.size.height - paragraph.height as f32) * 0.5
            };
            let origin = Point::new(frame.min_x().round(), y.round());
            let finite_clip = frame.size.width.is_finite() && frame.size.height.is_finite();
            let draw_clip = if finite_clip {
                let Some(visible) = frame.intersection(&clip) else {
                    return;
                };
                scene.push_clip(visible);
                visible
            } else {
                clip
            };
            text_reveal::push_paragraph_revealed(
                host,
                scene,
                &paragraph,
                origin,
                ink,
                draw_clip,
                &reveal_frame,
            );
            if finite_clip {
                scene.pop_clip();
            }
        } else {
            let alpha = reveal_frame.fallback_alpha();
            text.draw(
                scene,
                &self.text,
                self.role,
                frame,
                ButtonTextAlign::Leading,
                ink.with_alpha((ink.a * alpha).clamp(0.0, 1.0)),
            );
        }
    }
    fn semantics(&self) -> ContentSemantics {
        ContentSemantics::new(ContentRole::Text, &self.text)
    }
}

#[cfg(test)]
mod section_and_insets_tests {
    use super::*;

    struct Text;
    impl ButtonTextRenderer for Text {
        fn measure(&mut self, value: &str, role: proposal::TextRole, width: f32) -> Size {
            Size::new(
                (value.chars().count() as f32 * 7.).min(width),
                role.style().line_height,
            )
        }
        fn draw(
            &mut self,
            _: &mut Scene,
            _: &str,
            _: proposal::TextRole,
            _: Rect,
            _: ButtonTextAlign,
            _: Rgba,
        ) {
        }
    }

    #[derive(Default)]
    struct LabelMetrics(Vec<f32>);
    impl ButtonTextRenderer for LabelMetrics {
        fn measure(&mut self, value: &str, _: proposal::TextRole, width: f32) -> Size {
            if value == "label" {
                self.0.push(width);
                Size::new(width, if width < 200. { 48. } else { 24. })
            } else {
                Size::new(40., 24.)
            }
        }
        fn draw(
            &mut self,
            _: &mut Scene,
            _: &str,
            _: proposal::TextRole,
            _: Rect,
            _: ButtonTextAlign,
            _: Rgba,
        ) {
        }
    }

    #[test]
    fn nested_flexible_labels_measure_once_at_remaining_width() {
        let mut label = Content::new(ComponentId(1), TextContent::new("label"));
        for i in 1..=5 {
            let fixed = Content::new(ComponentId(i * 2), TextContent::new("fixed"));
            let row = StackContent::horizontal(4., vec![label, fixed])
                .with_flexible_child(ComponentId(i * 2 - 1));
            label = Content::new(ComponentId(i * 2 + 1), row);
        }
        for intrinsic in [false, true] {
            let mut text = LabelMetrics::default();
            let measured = label.measure_content(&mut text, Size::new(400., 100.), intrinsic);
            eprintln!(
                "intrinsic={intrinsic} label measures={} size={:?}",
                text.0.len(),
                measured.size
            );
            assert_eq!(measured.size, Size::new(400., 48.));
            assert_eq!(text.0, [180.]);
        }
    }

    #[test]
    fn scrolling_settings_rows_remeasure_only_when_scrollbar_reduces_width() {
        for padding in [16., 0.] {
            let rows = (1..=100)
                .map(|i| Content::new(ComponentId(i), TextContent::new("label")))
                .collect();
            let mut scroll = ScrollContent::document(Content::new(
                ComponentId(101),
                StackContent::vertical(0., rows),
            ))
            .content_padding(padding);
            let frame = Rect::new(0., 0., 210., 100.);
            let mut text = LabelMetrics::default();
            scroll.arrange(&mut text, frame, frame);
            assert_eq!(text.0.len(), if padding == 16. { 200 } else { 300 });
            assert!(scroll.scroll_by(0., 60.));
            text.0.clear();
            scroll.arrange(&mut text, frame, frame);
            eprintln!(
                "padding={padding} label measures={} widths={:?} offset={:?} limit={:?}",
                text.0.len(),
                text.0.iter().step_by(100).collect::<Vec<_>>(),
                scroll.offset(),
                scroll.max_offset()
            );
            assert_eq!(scroll.offset().y, 60.);
            assert!(scroll.max_offset().y >= 4700.);
            // Steady-state overflowing scroll measures directly at overflow_width (1 pass + 1 arrange = 200)
            // even when padding == 0., eliminating the redundant 2nd full-tree measurement.
            assert_eq!(text.0.len(), 200);
        }
    }

    #[test]
    fn scroll_content_insets_and_flush_scrollbar_preserve_four_edge_geometry() {
        let mut scroll = ScrollContent::new(
            ScrollArea::default(),
            Content::new(ComponentId(2), TextContent::new("Line\n\n\n\n\n\nBottom")),
        )
        .scrollbar(true)
        .content_insets(crate::layout::Insets::new(8., 16., 16., 16.));
        let viewport = Rect::new(10., 20., 300., 80.);
        scroll.arrange(&mut Text, viewport, viewport);
        let child = scroll.children()[0].frame();
        assert_eq!(child.min_x() - viewport.min_x(), 16.);
        assert_eq!(viewport.max_x() - child.max_x(), 16.);
        assert_eq!(child.min_y() - viewport.min_y(), 8.);
        let track = scroll.scrollbar_track(true);
        assert_eq!(track.max_x(), viewport.max_x() - proposal::SCROLLBAR_INSET);
        assert_eq!(track.min_y(), viewport.min_y());
    }

    #[test]
    fn stack_gestalt_sections_and_labeled_specimens_preserve_hierarchy() {
        const {
            assert!(StackContent::DOCUMENT_SECTION_GAP > StackContent::PANEL_SECTION_GAP);
            assert!(StackContent::PANEL_SECTION_GAP > StackContent::SECTION_HEADER_GAP);
            assert!(StackContent::SECTION_HEADER_GAP > StackContent::SPECIMEN_LABEL_GAP);
        }
        let mut host = ContentHost::new(StackContent::document_sections(
            ComponentId(1),
            vec![
                StackContent::titled_section(
                    ComponentId(2),
                    ComponentId(3),
                    "First",
                    StackContent::labeled_specimen(
                        ComponentId(4),
                        ComponentId(5),
                        "rest",
                        Content::new(ComponentId(6), TextContent::new("Sample 1")),
                    ),
                ),
                StackContent::titled_section(
                    ComponentId(7),
                    ComponentId(8),
                    "Second",
                    Content::new(ComponentId(9), TextContent::new("Sample 2")),
                ),
            ],
        ))
        .unwrap();
        let frame = Rect::new(0., 0., 400., 300.);
        host.render(
            &mut Scene::new(),
            &mut Text,
            frame,
            frame,
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
        .unwrap();
        let h1 = host.get(ComponentId(3)).unwrap().frame();
        let label = host.get(ComponentId(5)).unwrap().frame();
        let sample1 = host.get(ComponentId(6)).unwrap().frame();
        let h2 = host.get(ComponentId(8)).unwrap().frame();
        assert_eq!(label.min_y() - h1.max_y(), StackContent::SECTION_HEADER_GAP);
        assert_eq!(
            sample1.min_y() - label.max_y(),
            StackContent::SPECIMEN_LABEL_GAP
        );
        assert_eq!(
            h2.min_y() - sample1.max_y(),
            StackContent::DOCUMENT_SECTION_GAP
        );
        assert_eq!(
            host.get(ComponentId(3))
                .unwrap()
                .component::<TextContent>()
                .unwrap()
                .role,
            proposal::TextRole::UiHeading
        );
        assert_eq!(
            host.get(ComponentId(5))
                .unwrap()
                .component::<TextContent>()
                .unwrap()
                .role,
            proposal::TextRole::UiCaption
        );
    }

    #[test]
    fn horizontal_strip_measures_finite_cross_axis_height() {
        use tekes_ui_tokens::Spacing;
        let row = Content::new(
            ComponentId(20),
            StackContent {
                model: Stack {
                    axis: Axis::Horizontal,
                    gap: Spacing::Regular.value(),
                },
                flexible_child: None,
                layout_direction: None,
                children: vec![
                    Content::new(ComponentId(21), Button::new("Docs")),
                    Content::new(ComponentId(22), Button::new("Playground")),
                    Content::new(ComponentId(23), Button::new("Reset")),
                ],
            },
        );
        let mut host = ContentHost::new(Content::new(
            ComponentId(19),
            StackContent {
                model: Stack {
                    axis: Axis::Vertical,
                    gap: Spacing::Regular.value(),
                },
                flexible_child: None,
                layout_direction: None,
                children: vec![
                    Content::new(ComponentId(24), ScrollContent::horizontal_strip(row)),
                    Content::new(ComponentId(25), TextContent::new("Below strip")),
                ],
            },
        ))
        .unwrap();
        let viewport = Rect::new(0., 0., 220., 600.);
        host.render(
            &mut Scene::new(),
            &mut Text,
            viewport,
            viewport,
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
        .unwrap();
        let strip = host.get(ComponentId(24)).unwrap().frame();
        let below = host.get(ComponentId(25)).unwrap().frame();
        assert!(strip.size.height > 0. && strip.size.height < 100.);
        assert_eq!(below.min_y() - strip.max_y(), Spacing::Regular.value());
        assert_eq!(
            host.get(ComponentId(21)).unwrap().frame().min_y(),
            host.get(ComponentId(23)).unwrap().frame().min_y()
        );
    }

    #[test]
    fn centered_column_tracks_wide_and_narrow_scrolled_viewports() {
        let column = Content::new(
            ComponentId(2),
            MaxWidthContent::centered(240., Content::new(ComponentId(3), TextContent::new("Row"))),
        );
        let mut host = ContentHost::new(Content::new(
            ComponentId(1),
            ScrollContent::document(column),
        ))
        .unwrap();
        for width in [500., 200.] {
            let frame = Rect::new(80., 12., width, 180.);
            host.render(
                &mut Scene::new(),
                &mut Text,
                frame,
                frame,
                tekes_ui_tokens::Theme::LIGHT.into(),
            )
            .unwrap();
            let row = host.get(ComponentId(3)).unwrap().frame();
            assert_eq!(row.center().x, frame.center().x);
            assert_eq!(row.size.width, (width - 32.).min(240.));
        }
    }

    #[test]
    fn responsive_grid_max_width_and_theme_scope_behave_as_containers() {
        let mut grid = ResponsiveGridContent::new(
            1,
            8.,
            12.,
            vec![
                Content::new(ComponentId(31), TextContent::new("A")),
                Content::new(ComponentId(32), TextContent::new("B")),
                Content::new(ComponentId(33), TextContent::new("C")),
                Content::new(ComponentId(34), TextContent::new("D")),
            ],
        )
        .with_breakpoints(vec![(600., 4), (260., 2)]);
        grid.measure(&mut Text, Size::new(700., 400.));
        assert_eq!(grid.columns(), 4);
        grid.measure(&mut Text, Size::new(300., 400.));
        assert_eq!(grid.columns(), 2);
        grid.measure(&mut Text, Size::new(200., 400.));
        assert_eq!(grid.columns(), 1);

        let scoped = Content::new(
            ComponentId(40),
            MaxWidthContent::new(
                240.,
                Content::new(
                    ComponentId(41),
                    ThemeScopeContent::new(
                        tekes_ui_tokens::Theme::DARK.into(),
                        Content::new(ComponentId(42), Button::new("Scoped")),
                    ),
                ),
            ),
        );
        let mut host = ContentHost::new(scoped).unwrap();
        let viewport = Rect::new(0., 0., 500., 300.);
        let mut scene = Scene::new();
        host.render(
            &mut scene,
            &mut Text,
            viewport,
            viewport,
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
        .unwrap();
        assert_eq!(host.get(ComponentId(41)).unwrap().frame().size.width, 240.);
        assert!(host.get(ComponentId(41)).unwrap().frame().size.height < 300.);
        assert!(
            host.get(ComponentId(40))
                .unwrap()
                .component::<MaxWidthContent>()
                .unwrap()
                .host_reveal_passthrough()
        );
        assert!(
            host.get(ComponentId(41))
                .unwrap()
                .component::<ThemeScopeContent>()
                .unwrap()
                .host_reveal_passthrough()
        );
    }
}

/// Breakpoint-driven responsive wrapper over [`GridContent`].
///
/// Updates the underlying `Grid` column count from `available.width` using descending
/// `(min_width, columns)` breakpoints, preserving container invariants and focus-reveal passthrough.
#[derive(Debug)]
pub struct ResponsiveGridContent {
    grid: GridContent,
    default_columns: usize,
    breakpoints: Vec<(f32, usize)>,
    arranged: bool,
}

impl ResponsiveGridContent {
    pub fn new(default_columns: usize, gap_x: f32, gap_y: f32, children: Vec<Content>) -> Self {
        let default_columns = default_columns.max(1);
        let mut model = Grid::new(default_columns);
        model.gap_x = finite(gap_x);
        model.gap_y = finite(gap_y);
        Self {
            grid: GridContent { model, children },
            default_columns,
            breakpoints: Vec::new(),
            arranged: false,
        }
    }

    /// Configure `(min_width, columns)` breakpoints evaluated from highest `min_width` down.
    pub fn with_breakpoints(mut self, breakpoints: Vec<(f32, usize)>) -> Self {
        self.breakpoints = breakpoints
            .into_iter()
            .map(|(min_width, cols)| (finite(min_width), cols.max(1)))
            .collect();
        self.breakpoints.sort_by(|a, b| b.0.total_cmp(&a.0));
        self
    }

    pub fn columns(&self) -> usize {
        self.grid.model.columns
    }

    pub fn model(&self) -> &Grid {
        &self.grid.model
    }

    fn resolve_columns(&self, width: f32) -> usize {
        self.breakpoints
            .iter()
            .find(|(min_width, _)| width >= *min_width)
            .map_or(self.default_columns, |(_, cols)| *cols)
            .max(1)
    }
}

impl Component for ResponsiveGridContent {
    fn host_reveal_passthrough(&self) -> bool {
        self.arranged
    }

    fn lifecycle(&mut self, event: Lifecycle) {
        if event == Lifecycle::Unmounted {
            self.arranged = false;
        }
    }

    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Recursive
    }

    fn has_stable_hooks(&self) -> bool {
        true
    }

    fn supports_prepared_lifecycle(&self) -> bool {
        true
    }

    fn ignores_pointer_actions(&self) -> bool {
        true
    }

    fn children(&self) -> &[Content] {
        &self.grid.children
    }

    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        Some(&mut self.grid.children)
    }

    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        self.arranged = false;
        self.grid.model.columns = self.resolve_columns(available.width);
        self.grid.measure(text, available)
    }

    fn measure_intrinsic(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
        available: Size,
    ) -> MeasuredChild {
        self.arranged = false;
        self.grid.model.columns = self.resolve_columns(available.width);
        self.grid.measure_intrinsic(text, available)
    }

    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        self.grid.model.columns = self.resolve_columns(frame.size.width);
        self.grid.arrange(text, frame, clip);
        self.arranged = frame.size.width > 0. && frame.size.height > 0.;
    }
}

/// Single-child container capping measured and arranged width to `max_width`.
#[derive(Debug)]
pub struct MaxWidthContent {
    centered: bool,
    max_width: f32,
    children: Vec<Content>,
    arranged_child: Option<(ComponentId, u64)>,
}

impl MaxWidthContent {
    pub fn new(max_width: f32, child: Content) -> Self {
        Self {
            centered: false,
            max_width: finite(max_width),
            children: vec![child],
            arranged_child: None,
        }
    }

    /// Fill available width and center the capped child inside that allocation.
    pub fn centered(max_width: f32, child: Content) -> Self {
        Self {
            centered: true,
            ..Self::new(max_width, child)
        }
    }

    pub fn max_width(&self) -> f32 {
        self.max_width
    }
}

impl Component for MaxWidthContent {
    fn lifecycle(&mut self, event: Lifecycle) {
        if event == Lifecycle::Unmounted {
            self.arranged_child = None;
        }
    }

    fn host_reveal_passthrough(&self) -> bool {
        self.children.len() == 1
            && self.arranged_child.is_some_and(|identity| {
                let child = &self.children[0];
                (child.id(), child.mount_identity()) == identity
            })
    }

    fn fixed_slots(&self) -> bool {
        true
    }

    fn validate(&self) -> Result<(), CompositionError> {
        if self.children.len() != 1 {
            Err(CompositionError::InvalidSlotCount)
        } else {
            Ok(())
        }
    }

    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Recursive
    }

    fn has_stable_hooks(&self) -> bool {
        true
    }

    fn supports_prepared_lifecycle(&self) -> bool {
        true
    }

    fn ignores_pointer_actions(&self) -> bool {
        true
    }

    fn children(&self) -> &[Content] {
        &self.children
    }

    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        Some(&mut self.children)
    }

    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        self.arranged_child = None;
        let mut measured = self.children[0].measure(
            text,
            Size::new(available.width.min(self.max_width), available.height),
        );
        if self.centered {
            measured.size.width = available.width;
        }
        measured
    }

    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        let width = frame.size.width.min(self.max_width);
        let measured_height = self.children[0]
            .measure(text, Size::new(width, frame.size.height))
            .size
            .height;
        let height = if measured_height.is_finite() {
            measured_height.min(frame.size.height).max(0.)
        } else {
            frame.size.height
        };
        let x = if self.centered {
            frame.min_x() + (frame.size.width - width) / 2.
        } else {
            frame.min_x()
        };
        let capped = Rect::new(x, frame.min_y(), width, height);
        self.children[0].arrange(text, capped, clip);
        self.arranged_child = self
            .children
            .first()
            .filter(|child| !child.frame().is_empty())
            .map(|child| (child.id(), child.mount_identity()));
    }
}

enum PaletteScopeResolver {
    Fixed(Palette),
    Dynamic(Box<dyn Fn(Palette) -> Palette>),
}

impl std::fmt::Debug for PaletteScopeResolver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Fixed(palette) => f.debug_tuple("Fixed").field(palette).finish(),
            Self::Dynamic(_) => f.write_str("Dynamic(..)"),
        }
    }
}

impl PaletteScopeResolver {
    fn apply(&self, inherited: Palette) -> Palette {
        match self {
            Self::Fixed(palette) => *palette,
            Self::Dynamic(resolve) => resolve(inherited),
        }
    }
}

/// Single-child container projecting an explicit or derived `Palette` onto its subtree
/// while inheriting host layout and surface declarations.
#[derive(Debug)]
pub struct ThemeScopeContent {
    children: Vec<Content>,
    resolver: PaletteScopeResolver,
    arranged: bool,
}

impl ThemeScopeContent {
    pub fn new(palette: Palette, child: Content) -> Self {
        Self {
            children: vec![child],
            resolver: PaletteScopeResolver::Fixed(palette),
            arranged: false,
        }
    }

    pub fn with_resolver(resolve: impl Fn(Palette) -> Palette + 'static, child: Content) -> Self {
        Self {
            children: vec![child],
            resolver: PaletteScopeResolver::Dynamic(Box::new(resolve)),
            arranged: false,
        }
    }

    pub fn set_palette(&mut self, palette: Palette) {
        self.resolver = PaletteScopeResolver::Fixed(palette);
    }
}

impl Component for ThemeScopeContent {
    fn lifecycle(&mut self, event: Lifecycle) {
        if event == Lifecycle::Unmounted {
            self.arranged = false;
        }
    }

    fn host_reveal_passthrough(&self) -> bool {
        self.arranged
    }

    fn fixed_slots(&self) -> bool {
        true
    }

    fn validate(&self) -> Result<(), CompositionError> {
        if self.children.len() != 1 {
            Err(CompositionError::InvalidSlotCount)
        } else {
            Ok(())
        }
    }

    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Recursive
    }

    fn has_stable_hooks(&self) -> bool {
        true
    }

    fn supports_prepared_lifecycle(&self) -> bool {
        true
    }

    fn ignores_pointer_actions(&self) -> bool {
        true
    }

    fn children(&self) -> &[Content] {
        &self.children
    }

    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        Some(&mut self.children)
    }

    fn child_theme(&self, theme: ContentTheme) -> ContentTheme {
        let palette = self.resolver.apply(theme.palette);
        theme.with_palette(palette)
    }

    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        self.arranged = false;
        self.children[0].measure(text, available)
    }

    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        self.children[0].arrange(text, frame, clip);
        self.arranged = frame.size.width > 0. && frame.size.height > 0.;
    }
}
