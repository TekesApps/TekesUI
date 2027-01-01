use super::*;
use crate::ButtonTextRenderer;
use crate::extended::Axis;
use std::{any::Any, collections::BTreeSet};
use tekes_ui_scene::{Point, Rect, Scene, Size};
use tekes_ui_tokens::proposal;

const PAINT_FLAG_SUBTREE_VISIBLE: u8 = 1 << 0;
const PAINT_FLAG_RAISED_FOCUS: u8 = 1 << 1;
const PAINT_FLAG_FOCUS_BOUNDARY: u8 = 1 << 2;
const PAINT_FLAG_VALID: u8 = 1 << 3;
const PAINT_FLAG_HAS_LABEL: u8 = 1 << 4;

fn rect_union(a: Option<Rect>, b: Option<Rect>) -> Option<Rect> {
    match (a, b) {
        (None, other) | (other, None) => other,
        (Some(a), Some(b)) => {
            let min_x = a.min_x().min(b.min_x());
            let min_y = a.min_y().min(b.min_y());
            let max_x = a.max_x().max(b.max_x());
            let max_y = a.max_y().max(b.max_y());
            Some(Rect::new(
                min_x,
                min_y,
                (max_x - min_x).max(0.),
                (max_y - min_y).max(0.),
            ))
        }
    }
}

#[derive(Debug)]
pub struct Content {
    pub(super) id: ComponentId,
    pub(super) component: Box<dyn Component>,
    pub(super) frame: Rect,
    pub(super) clip: Rect,
    pub(super) paint_flags: u8,
    pub(super) subtree_hit_bounds: Option<Rect>,
    pub(super) pointer_hovered_subtree: bool,
    pub(super) curve_geometry: Option<panel::NodeGeometry>,
    pub(super) mount: u64,
    pub(super) preserve_activation_focus: bool,
    pub(super) bubble_handled_events: Option<bool>,
    pub(super) padding_focus: Option<PaddingFocusBinding>,
    pub(super) label: Option<label::LabelState>,
    pub(super) live_region: Option<ContentLiveRegion>,
    pub(super) help: Option<String>,
    pub(super) help_revision: u64,
    pub(super) surface: Option<&'static str>,
    pub(super) secondary_foreground: bool,
    pub(super) error_foreground: bool,
    // Cached value last notified to this owner; notice and ordinary owner
    // notification semantics differ. This is not a generic activity fact.
    pub(super) activity_effective: bool,
    pub(super) activity_parent: bool,
    pub(super) composition_active: bool,
    pub(super) retained_body_paint: bool,
    pub(super) semantic_suppressed: bool,
    pub(super) stack_distribution: Option<proposal::layout::MainAxisDistribution>,
    pub(super) stack_padding: Option<crate::layout::Insets>,
    #[cfg(feature = "inspection")]
    pub(super) inspection_enabled: bool,
    #[cfg(feature = "inspection")]
    pub(super) inspection_paint: Option<InspectionPaint>,
}
impl Content {
    pub(super) fn active(&self) -> bool {
        self.composition_active
            && self.component.active()
            && (self.component.overlay_scope().is_none()
                || self.component.overlay_open() && !self.component.semantics().disabled)
    }
    pub fn new(id: ComponentId, component: impl Component) -> Self {
        Self::new_with_mount(id, component, actions::next_mount())
    }
    pub(super) fn new_with_mount(id: ComponentId, component: impl Component, mount: u64) -> Self {
        Self {
            id,
            component: Box::new(component),
            frame: Rect::default(),
            clip: Rect::default(),
            paint_flags: PAINT_FLAG_SUBTREE_VISIBLE,
            subtree_hit_bounds: None,
            pointer_hovered_subtree: false,
            curve_geometry: None,
            mount,
            preserve_activation_focus: false,
            bubble_handled_events: None,
            padding_focus: None,
            label: None,
            live_region: None,
            help: None,
            help_revision: 0,
            surface: None,
            secondary_foreground: false,
            error_foreground: false,
            activity_effective: true,
            activity_parent: true,
            composition_active: true,
            retained_body_paint: false,
            semantic_suppressed: false,
            stack_distribution: None,
            stack_padding: None,
            #[cfg(feature = "inspection")]
            inspection_enabled: false,
            #[cfg(feature = "inspection")]
            inspection_paint: None,
        }
    }
    /// Set the priority queried through [`SemanticScope::live_region`].
    /// Passing None removes the declaration without changing component state.
    pub fn set_live_region(&mut self, live: Option<ContentLiveRegion>) {
        self.live_region = live;
    }

    /// Hide a decorative slot from AX while preserving mount, layout and paint.
    pub(super) fn suppress_semantics(&mut self) {
        self.semantic_suppressed = true;
    }
    // The retained body stays mounted. Only ordinary paint may outlive activity.
    pub(super) fn set_composition_active(&mut self, active: bool) {
        if self.composition_active == active {
            return;
        }
        if !active {
            empty_state::hide_subtree(self);
            notice::hide_subtree(self);
        }
        self.composition_active = active;
        if !active {
            self.notify_presentation_runnable(false);
        }
        self.refresh_activity(self.activity_parent);
    }
    pub(super) fn retain_body_paint(&mut self, retained: bool) {
        self.retained_body_paint = retained;
    }
    pub(super) fn paint_available(&self) -> bool {
        self.active() || self.retained_body_paint && self.component.active()
    }
    pub(super) fn paint_services_available(&self) -> bool {
        self.paint_available()
            || self.composition_active
                && self.component.paints_children()
                && self.component.overlay_presented()
    }
    pub fn with_surface(
        mut self,
        name: &str,
    ) -> Result<Self, tekes_ui_tokens::surface_palette::SurfaceError> {
        self.set_surface(Some(name))?;
        Ok(self)
    }
    pub fn set_surface(
        &mut self,
        name: Option<&str>,
    ) -> Result<bool, tekes_ui_tokens::surface_palette::SurfaceError> {
        let next = name
            .map(tekes_ui_tokens::surface_palette::canonical_surface)
            .transpose()?;
        let changed = self.surface != next;
        self.surface = next;
        Ok(changed)
    }
    pub fn surface(&self) -> Option<&'static str> {
        self.surface
    }
    /// Style this text node with the canonical secondary foreground on its resolved Surface.
    pub fn with_secondary_foreground(mut self) -> Self {
        self.secondary_foreground = true;
        self.error_foreground = false;
        self
    }
    /// Style this text node with the canonical error helper foreground on its resolved Surface.
    pub fn with_error_foreground(mut self) -> Self {
        self.error_foreground = true;
        self.secondary_foreground = false;
        self
    }
    pub(super) fn resolved_theme(&self, theme: ContentTheme) -> ContentTheme {
        let surface = self
            .surface
            .or_else(|| self.component.default_surface())
            .map(|name| {
                tekes_ui_tokens::surface_palette::canonical_surface(name)
                    .expect("component Surface validated before host paint")
            });
        let mut resolved = surface.map_or(theme, |surface| ContentTheme {
            surface,
            surface_declared: true,
            foreground: None,
            icon_foreground: None,
            ..theme
        });
        if self.error_foreground {
            resolved.foreground = Some(
                tekes_ui_tokens::surface_palette::resolve_surface_with_options(
                    resolved.palette,
                    resolved.surface(),
                    "input",
                    "rest",
                    tekes_ui_tokens::surface_palette::SurfaceOptions {
                        error: true,
                        read_only: false,
                    },
                )
                .expect("error text Surface packet")
                .helper
                .expect("error text helper ink"),
            );
        } else if self.secondary_foreground {
            resolved.foreground = Some(
                tekes_ui_tokens::surface_palette::resolve_surface(
                    resolved.palette,
                    resolved.surface(),
                    "data-category-label",
                    "rest",
                )
                .expect("secondary label Surface packet")
                .text,
            );
        }
        resolved
    }
    pub(super) fn child_theme(&self, theme: ContentTheme) -> ContentTheme {
        let mut child = self.component.child_theme(theme);
        if let Some(surface) = self.surface {
            child.surface = tekes_ui_tokens::surface_palette::canonical_surface(surface)
                .expect("Content Surface validated before host paint");
            child.surface_declared = true;
        }
        child
    }
    pub(super) fn theme_for(&self, id: ComponentId, theme: ContentTheme) -> Option<ContentTheme> {
        let theme = self.resolved_theme(theme);
        if self.id == id {
            return Some(theme);
        }
        let child_theme = self.child_theme(theme);
        self.component
            .children()
            .iter()
            .find_map(|child| child.theme_for(id, child_theme))
    }
    /// Opt in for this TextContent or Button label. Original component,
    /// source, accessible name and interaction state remain owned by this node.
    /// For a custom Button, apply this to its decorative TextContent slot.
    pub fn with_label_layout(
        mut self,
        options: tekes_ui_text::LabelOptions,
    ) -> Result<Self, CompositionError> {
        if self.component::<TextContent>().is_none()
            && !self
                .component::<Button>()
                .is_some_and(Button::supports_label_layout)
        {
            return Err(CompositionError::UnsupportedLabelLayout(self.id));
        }
        self.label = Some(label::LabelState::new(options));
        Ok(self)
    }
    /// Opt in to single-line tail ellipsis (`…`) layout while preserving the full
    /// source text and accessible name. Uses native `LabelLayout` shaping whenever
    /// available and degrades gracefully to single-line clipped layout in minimal
    /// headless hosts without `shape_label`.
    pub fn with_single_line_ellipsis(mut self) -> Self {
        self = self
            .with_label_layout(tekes_ui_text::LabelOptions::single_line(
                tekes_ui_text::LabelOverflow::TailEllipsis,
            ))
            .expect("with_single_line_ellipsis requires TextContent or LabelLayout-capable Button");
        if let Some(label) = &mut self.label {
            label.set_graceful_fallback(true);
        }
        self
    }
    /// Explicitly opt in or out of hover-driven ping-pong marquee for truncated
    /// single-line list titles.
    pub fn with_hover_marquee(mut self, enabled: bool) -> Self {
        if self.label.is_none() {
            self = self.with_single_line_ellipsis();
        }
        if let Some(label) = &mut self.label {
            label.set_hover_marquee(Some(enabled));
        }
        self
    }
    /// Read-only marquee state snapshot for this label node, if it uses label layout.
    pub fn single_line_marquee_snapshot(&self) -> Option<label::SingleLineMarqueeSnapshot> {
        self.label.as_ref().map(label::LabelState::marquee_snapshot)
    }
    pub(crate) fn reset_marquee_subtree(&mut self) {
        if let Some(label) = &mut self.label {
            label.reset_marquee();
        }
        if let Some(children) = self.component.children_mut() {
            for child in children {
                child.reset_marquee_subtree();
            }
        }
    }
    pub(crate) fn has_truncated_marquee_label(&self) -> bool {
        if self
            .label
            .as_ref()
            .is_some_and(label::LabelState::is_truncated_marquee_candidate)
            && self.component::<TextContent>().is_some()
        {
            return true;
        }
        self.component
            .children()
            .iter()
            .any(Content::has_truncated_marquee_label)
    }
    /// Opt in to typographic craft options for this TextContent or Button label.
    /// Reuses existing label layout options if present, or initializes defaults.
    pub fn with_typography(
        mut self,
        typography: tekes_ui_text::TypographyOptions,
    ) -> Result<Self, CompositionError> {
        if self.component::<TextContent>().is_none()
            && !self
                .component::<Button>()
                .is_some_and(Button::supports_label_layout)
        {
            return Err(CompositionError::UnsupportedLabelLayout(self.id));
        }
        let state = self
            .label
            .get_or_insert_with(|| label::LabelState::new(tekes_ui_text::LabelOptions::default()));
        state.set_typography(typography);
        Ok(self)
    }
    /// Prepare toolbar single-line and embedded layout flags before standalone width measurement.
    pub fn prepare_toolbar_presentation(&mut self) {
        self.toolbar_label_layouts();
    }
    // Toolbar owns a single-line presentation policy, while every descendant
    // retains its source, semantics, mount identity and interaction state.
    pub(super) fn toolbar_label_layouts(&mut self) {
        if let Some(strip) = self.component_mut::<TabStripContent>() {
            strip.set_toolbar_presentation(true);
        }
        if let Some(scroll) = self.component_mut::<ScrollContent>() {
            scroll.toolbar_tabs = scroll.horizontal
                && scroll
                    .children
                    .iter()
                    .any(|c| c.component::<TabStripContent>().is_some());
        }
        if let Some(button) = self.component_mut::<Button>() {
            button.set_toolbar_presentation(true);
        }
        if let Some(menu) = self.component_mut::<MenuContent>() {
            menu.trigger.set_toolbar_presentation(true);
        }
        if let Some(toolbar) = self.component_mut::<crate::ToolbarControl>() {
            toolbar.set_embedded(true);
        }
        if self.component::<TextContent>().is_some()
            || self
                .component::<Button>()
                .is_some_and(Button::supports_label_layout)
        {
            let state = self.label.get_or_insert_with(|| {
                label::LabelState::new(tekes_ui_text::LabelOptions::single_line(
                    tekes_ui_text::LabelOverflow::TailEllipsis,
                ))
            });
            state.toolbar();
        }
        if let Some(children) = self.component.children_mut() {
            for child in children {
                child.toolbar_label_layouts();
            }
        }
    }
    pub(super) fn verify_cached_label_capabilities(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
    ) -> bool {
        let mut checked = 0u8;
        self.verify_cached_label_capabilities_inner(text, &mut checked)
    }
    fn verify_cached_label_capabilities_inner(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
        checked: &mut u8,
    ) -> bool {
        if !self.active() || *checked == 0b111 {
            return true;
        }
        if (self.paint_flags & PAINT_FLAG_VALID) != 0
            && (self.paint_flags & PAINT_FLAG_HAS_LABEL) == 0
        {
            return true;
        }
        if let Some(label) = &mut self.label
            && label.has_cached()
        {
            let bit = label.capability_kind();
            if (*checked & bit) == 0 {
                *checked |= bit;
                if !label.verify_cached_capability(text) {
                    return false;
                }
            }
        }
        if let Some(children) = self.component.children_mut() {
            for child in children {
                if !child.verify_cached_label_capabilities_inner(text, checked) {
                    return false;
                }
                if *checked == 0b111 {
                    break;
                }
            }
        }
        true
    }
    pub(super) fn reset_label_layouts(&mut self) {
        if let Some(strip) = self.component_mut::<TabStripContent>() {
            strip.set_toolbar_presentation(false);
        }
        if let Some(scroll) = self.component_mut::<ScrollContent>() {
            scroll.toolbar_tabs = false;
        }
        if let Some(button) = self.component_mut::<Button>() {
            button.set_toolbar_presentation(false);
        }
        if let Some(menu) = self.component_mut::<MenuContent>() {
            menu.trigger.set_toolbar_presentation(false);
        }
        if let Some(toolbar) = self.component_mut::<crate::ToolbarControl>() {
            toolbar.set_embedded(false);
        }
        // Slot containers may only measure descendants during arrange. A new
        // host frame must not inspect a previous frame's failed capability or
        // replay a paragraph from a replaced font registry before that arrange.
        if let Some(label) = &mut self.label {
            label.reset();
        }
        if let Some(children) = self.component.children_mut() {
            for child in children {
                child.reset_label_layouts();
            }
        }
    }
    pub(super) fn label_failure(&self) -> Option<ComponentId> {
        if !self.paint_services_available() {
            return None;
        }
        if self.label.as_ref().is_some_and(|label| label.failed) {
            return Some(self.id);
        }
        self.component
            .children()
            .iter()
            .find_map(Content::label_failure)
    }
    pub fn id(&self) -> ComponentId {
        self.id
    }
    pub fn frame(&self) -> Rect {
        self.frame
    }
    /// Current layout bounds of a mounted, active anchor in this subtree.
    /// Query after arranging the subtree, before arranging a sibling overlay.
    pub fn anchor_frame(&self, id: ComponentId) -> Option<Rect> {
        self.find_active(id)
            .map(Self::frame)
            .filter(|r| !r.is_empty())
    }
    pub fn visible(&self) -> Option<Rect> {
        self.frame.intersection(&self.clip)
    }
    pub(super) fn routes_pointer_children(&self) -> bool {
        !self.component.semantics().role.is_action_owner()
    }
    pub(super) fn pointer_target_at(&self, point: Point) -> bool {
        self.component.interactive()
            && self.curve_contains(point)
            && self
                .visible()
                .is_some_and(|visible| visible.contains(point))
    }
    /// Keep the current keyboard/IME owner on pointer or accessibility Press.
    /// This instance remains eligible for Tab and explicit accessibility Focus.
    /// Intended for auxiliary actions such as Return to latest; original
    /// component input/paint/state remains unchanged.
    pub fn preserving_focus(mut self) -> Self {
        self.preserve_activation_focus = true;
        self
    }
    /// Opt this instance into bubbling handled ordinary events to its ancestors.
    /// Does not alter action recording, focus ownership or pointer capture.
    /// For per-event policy, override Component::bubble_handled_event instead.
    pub fn bubbling_handled_events(mut self, enabled: bool) -> Self {
        self.bubble_handled_events = Some(enabled);
        self
    }
    pub(super) fn bubbles(&self, event: &ContentEvent, response: &ContentResponse) -> bool {
        !self.component.blocks_event_bubbling(event)
            && (!response.consumed
                || self
                    .bubble_handled_events
                    .unwrap_or_else(|| self.component.bubble_handled_event(event)))
    }
    pub fn mount_identity(&self) -> u64 {
        self.mount
    }
    pub fn component<T: Component>(&self) -> Option<&T> {
        (self.component.as_ref() as &dyn Any).downcast_ref()
    }
    pub fn component_mut<T: Component>(&mut self) -> Option<&mut T> {
        (self.component.as_mut() as &mut dyn Any).downcast_mut()
    }
    /// Update an explicitly declared Stack distribution without replacing its
    /// mounted content. Ordinary components and undeclared Stacks return None.
    pub fn stack_distribution_mut(
        &mut self,
    ) -> Option<&mut proposal::layout::MainAxisDistribution> {
        self.stack_distribution.as_mut()
    }
    pub fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        self.measure_content(text, available, false)
    }
    /// Same label and finite-geometry service as measure, for decorative slots.
    pub fn measure_intrinsic(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
        available: Size,
    ) -> MeasuredChild {
        self.measure_content(text, available, true)
    }
    pub fn min_inline_width(&mut self, text: &mut dyn ButtonTextRenderer) -> f32 {
        let measured = if let Some(label) = &mut self.label {
            label.clear_failure();
            let mut text = label::LabelRenderer::new(text, label, self.clip);
            self.component.min_inline_width(&mut text)
        } else {
            self.component.min_inline_width(text)
        };
        if measured.is_finite() {
            measured.max(0.)
        } else {
            0.
        }
    }
    pub(super) fn measure_content(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
        available: Size,
        intrinsic: bool,
    ) -> MeasuredChild {
        let outer_available = clean_size(available);
        let padding_layout = self.stack_padding.map(|padding| {
            crate::layout::ContainerLayout::new(
                Rect::new(0., 0., outer_available.width, outer_available.height),
                crate::layout::Insets::ZERO,
                padding,
                None,
            )
        });
        let available = padding_layout.map_or(outer_available, |layout| layout.content().size);
        let mut measured = if let Some(label) = &mut self.label {
            label.clear_failure();
            let mut text = label::LabelRenderer::new(text, label, self.clip);
            if let Some(text_node) =
                (self.component.as_mut() as &mut dyn Any).downcast_mut::<TextContent>()
            {
                text_node.measure_with_label(&mut text, clean_size(available))
            } else if intrinsic {
                self.component
                    .measure_intrinsic(&mut text, clean_size(available))
            } else {
                self.component.measure(&mut text, clean_size(available))
            }
        } else if intrinsic {
            self.component
                .measure_intrinsic(text, clean_size(available))
        } else {
            self.component.measure(text, clean_size(available))
        };
        measured.size = clean_size(measured.size);
        if !intrinsic && self.stack_distribution.is_some() {
            let available = clean_size(available);
            match self
                .component::<StackContent>()
                .expect("distribution is declared by StackContent")
                .model
                .axis
            {
                Axis::Horizontal => measured.size.width = measured.size.width.max(available.width),
                Axis::Vertical => measured.size.height = measured.size.height.max(available.height),
            }
        }
        if let Some(layout) = padding_layout {
            measured.size.width += outer_available.width - available.width;
            measured.size.height += outer_available.height - available.height;
            measured.first_baseline = measured
                .first_baseline
                .map(|baseline| baseline + layout.content().min_y());
        }
        measured.first_baseline = measured.first_baseline.filter(|v| v.is_finite());
        measured
    }
    pub fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        self.frame = clean_rect(frame);
        self.clip = clean_rect(clip);
        if self.stack_distribution.is_some() || self.stack_padding.is_some() {
            let distribution = self.stack_distribution;
            let frame = self.stack_padding.map_or(self.frame, |padding| {
                crate::layout::ContainerLayout::new(
                    self.frame,
                    crate::layout::Insets::ZERO,
                    padding,
                    Some(self.clip),
                )
                .content()
            });
            let clip = self.clip;
            self.component_mut::<StackContent>()
                .expect("distribution is declared by StackContent")
                .arrange_with_distribution(text, frame, clip, distribution);
        } else if let Some(label) = &mut self.label {
            let mut renderer = label::LabelRenderer::new(text, label, self.clip);
            if let Some(text_node) =
                (self.component.as_mut() as &mut dyn Any).downcast_mut::<TextContent>()
            {
                text_node.measure_with_label(&mut renderer, self.frame.size);
            } else {
                self.component.measure(&mut renderer, self.frame.size);
            }
            self.component.arrange(&mut renderer, self.frame, self.clip);
        } else {
            self.component.arrange(text, self.frame, self.clip);
        }
        self.update_arrange_flags();
    }
    pub(super) fn update_arrange_flags(&mut self) {
        let active = self.active();
        let self_vis = self.visible();
        let self_paint_vis = self_vis.is_some()
            || (!self.frame.is_empty()
                && !self.clip.is_empty()
                && self.frame.inset(-12.0).intersection(&self.clip).is_some());
        let mut subtree_visible = self_paint_vis;
        let mut raised_focus = active && self.component.focus_decoration_above_siblings();
        let mut focus_boundary = active && self.component.delegates_focus_boundary_to_panel();
        let mut has_label = self.label.is_some();
        let mut hit_bounds = active.then_some(self_vis).flatten();
        for child in self.component.children() {
            if (child.paint_flags & PAINT_FLAG_SUBTREE_VISIBLE) != 0 {
                subtree_visible = true;
            }
            if (child.paint_flags & PAINT_FLAG_HAS_LABEL) != 0 || child.label.is_some() {
                has_label = true;
            }
            if active {
                if child.has_raised_focus_decoration() {
                    raised_focus = true;
                }
                if child.has_focus_boundary() {
                    focus_boundary = true;
                }
                let child_hit = if (child.paint_flags & PAINT_FLAG_VALID) != 0 {
                    child.subtree_hit_bounds
                } else {
                    child.active().then(|| child.visible()).flatten()
                };
                hit_bounds = rect_union(hit_bounds, child_hit);
            }
        }
        let mut flags = PAINT_FLAG_VALID;
        if subtree_visible {
            flags |= PAINT_FLAG_SUBTREE_VISIBLE;
        }
        if raised_focus {
            flags |= PAINT_FLAG_RAISED_FOCUS;
        }
        if focus_boundary {
            flags |= PAINT_FLAG_FOCUS_BOUNDARY;
        }
        if has_label {
            flags |= PAINT_FLAG_HAS_LABEL;
        }
        self.paint_flags = flags;
        self.subtree_hit_bounds = hit_bounds;
    }
    pub(super) fn refresh_focus_flags(&mut self) {
        let active = self.active();
        let mut raised_focus = active && self.component.focus_decoration_above_siblings();
        let mut focus_boundary = active && self.component.delegates_focus_boundary_to_panel();
        if let Some(children) = self.component.children_mut() {
            for child in children {
                child.refresh_focus_flags();
                if active {
                    if (child.paint_flags & PAINT_FLAG_RAISED_FOCUS) != 0 {
                        raised_focus = true;
                    }
                    if (child.paint_flags & PAINT_FLAG_FOCUS_BOUNDARY) != 0 {
                        focus_boundary = true;
                    }
                }
            }
        } else if active {
            for child in self.component.children() {
                if child.has_raised_focus_decoration() {
                    raised_focus = true;
                }
                if child.has_focus_boundary() {
                    focus_boundary = true;
                }
            }
        }
        self.paint_flags = (self.paint_flags
            & (PAINT_FLAG_SUBTREE_VISIBLE | PAINT_FLAG_VALID | PAINT_FLAG_HAS_LABEL))
            | PAINT_FLAG_VALID
            | if raised_focus {
                PAINT_FLAG_RAISED_FOCUS
            } else {
                0
            }
            | if focus_boundary {
                PAINT_FLAG_FOCUS_BOUNDARY
            } else {
                0
            };
    }
    pub(super) fn paint_component(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        theme: ContentTheme,
    ) {
        if let Some(label) = &mut self.label {
            if let Some(text_node) =
                (self.component.as_mut() as &mut dyn Any).downcast_mut::<TextContent>()
            {
                let reveal = text_node.text_reveal().cloned();
                let mut renderer = label::LabelRenderer::new(text, label, self.clip)
                    .with_theme(theme)
                    .with_text_content(true)
                    .with_text_reveal(reveal);
                text_node.paint_with_label(scene, &mut renderer, self.frame, theme);
            } else {
                self.component.paint(
                    scene,
                    &mut label::LabelRenderer::new(text, label, self.clip)
                        .with_theme(theme)
                        .with_text_content(false),
                    self.frame,
                    self.clip,
                    theme,
                );
            }
        } else {
            self.component
                .paint(scene, text, self.frame, self.clip, theme);
        }
    }
    pub fn paint(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        theme: ContentTheme,
    ) {
        self.paint_except(scene, text, theme, None, None);
    }
    pub(super) fn contains_focused(&self, focused: Option<ComponentId>) -> bool {
        let Some(target) = focused else {
            return false;
        };
        if self.id == target {
            return true;
        }
        self.component
            .children()
            .iter()
            .any(|child| child.contains_focused(Some(target)))
    }
    pub(super) fn paint_except(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        theme: ContentTheme,
        skip: Option<ComponentId>,
        focused: Option<ComponentId>,
    ) {
        if skip == Some(self.id) {
            return;
        }
        if !self.paint_available() {
            return;
        }
        if (self.paint_flags & PAINT_FLAG_VALID) != 0
            && (self.paint_flags & PAINT_FLAG_SUBTREE_VISIBLE) == 0
        {
            return;
        }
        let curve_scope = self.push_curve_scope(scene);
        let theme = self.resolved_theme(theme);
        // Offscreen ancestors may contain visible overflowing children. Walk
        // children even when their parent frame itself is outside the viewport.
        if self.visible().is_some() {
            scene.push_clip(self.clip);
            #[cfg(feature = "inspection")]
            if self.inspection_enabled {
                let start = scene.primitives().len();
                let (_, tokens) = tekes_ui_tokens::audit::capture_resolved(|| {
                    self.paint_component(scene, text, theme);
                });
                let quads = scene.primitives()[start..]
                    .iter()
                    .filter_map(|primitive| match primitive {
                        tekes_ui_scene::Primitive::Quad(quad)
                        | tekes_ui_scene::Primitive::KeyedQuad { quad, .. } => Some(*quad),
                        _ => None,
                    })
                    .collect();
                self.inspection_paint = Some(InspectionPaint {
                    theme,
                    tokens,
                    quads,
                    includes_owned_children: self.component.paints_children(),
                });
            } else {
                self.paint_component(scene, text, theme);
            }
            #[cfg(not(feature = "inspection"))]
            self.paint_component(scene, text, theme);
            scene.pop_clip();
        }
        if self.component.paints_children() {
            for _ in 0..curve_scope {
                scene.pop_clip();
            }
            return;
        }
        let child_theme = self.child_theme(theme);
        let has_raised_focus = self.has_raised_focus_decoration();
        let child_paint_allowed: Vec<bool> = self
            .component
            .children()
            .iter()
            .enumerate()
            .map(|(idx, child)| self.component.paints_child(idx) || child.contains_focused(focused))
            .collect();
        if let Some(children) = self.component.children_mut() {
            // Exact compact actions can be adjacent with no gap. Keep their
            // existing outsetting keyboard ring above sibling chrome by drawing
            // the focused branch last in this same ordinary paint traversal.
            // Layout, hit order, semantics and overlay ordering stay unchanged.
            if has_raised_focus {
                for focused_layer in [false, true] {
                    for (idx, child) in children.iter_mut().enumerate() {
                        if child_paint_allowed[idx]
                            && child.has_raised_focus_decoration() == focused_layer
                        {
                            child.paint_except(scene, text, child_theme, skip, focused);
                        }
                    }
                }
            } else {
                for (idx, child) in children.iter_mut().enumerate() {
                    if child_paint_allowed[idx] {
                        child.paint_except(scene, text, child_theme, skip, focused);
                    }
                }
            }
        }
        let panel_clip = self.clip;
        if self.component::<PanelContent>().is_some() {
            let descendant_focus = self
                .component
                .children()
                .iter()
                .any(Content::has_focus_boundary);
            if let Some(panel) = self.component_mut::<PanelContent>() {
                scene.push_clip(panel_clip);
                panel.paint_boundary(scene, theme, descendant_focus);
                scene.pop_clip();
            }
        }
        if self.visible().is_some()
            && let Some(group) = self.component::<ToolbarGroup>()
        {
            group.paint_boundary(scene, text, panel_clip, theme);
        }
        for _ in 0..curve_scope {
            scene.pop_clip();
        }
    }
    pub(super) fn has_focus_boundary(&self) -> bool {
        if (self.paint_flags & PAINT_FLAG_VALID) != 0 {
            return self.active() && (self.paint_flags & PAINT_FLAG_FOCUS_BOUNDARY) != 0;
        }
        self.active()
            && (self.component.delegates_focus_boundary_to_panel()
                || self
                    .component
                    .children()
                    .iter()
                    .any(Content::has_focus_boundary))
    }
    pub(super) fn has_raised_focus_decoration(&self) -> bool {
        if (self.paint_flags & PAINT_FLAG_VALID) != 0 {
            return self.active() && (self.paint_flags & PAINT_FLAG_RAISED_FOCUS) != 0;
        }
        if !self.active() {
            return false;
        }
        self.component.focus_decoration_above_siblings()
            || self
                .component
                .children()
                .iter()
                .any(Content::has_raised_focus_decoration)
    }
    /// Paint overlays belonging to this same mounted subtree. A component that
    /// opts into `paints_children` calls this at its desired compositing point.
    /// An inactive owner may finish retained overlay paint, but stays absent
    /// from the host's input, focus and semantic traversal.
    pub fn paint_overlays(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        theme: ContentTheme,
    ) {
        // Registered Popovers have one host-owned overlay pass in opening order.
        if !self.composition_active || self.component::<PopoverContent>().is_some() {
            return;
        }
        let owned = self.component.paints_children();
        if !(self.active() || owned && self.component.overlay_presented()) {
            return;
        }
        let theme = self.resolved_theme(theme);
        let child_theme = self.child_theme(theme);
        if !owned && let Some(children) = self.component.children_mut() {
            for child in children {
                child.paint_overlays(scene, text, child_theme);
            }
        }
        if self.component.overlay_presented() {
            let count = self.push_curve_scope(scene);
            self.component
                .paint_overlay(scene, text, self.frame, self.clip, theme);
            for _ in 0..count {
                scene.pop_clip();
            }
        }
    }
    pub(super) fn overlay_id(&self) -> Option<ComponentId> {
        if !self.active() {
            return None;
        }
        self.component
            .children()
            .iter()
            .rev()
            .find_map(Content::overlay_id)
            .or_else(|| self.component.overlay_open().then_some(self.id))
    }
    /// Open interactive overlays that take priority over non-modal floating
    /// popovers (modal popovers, menus, selects, combo boxes).
    pub(super) fn blocking_overlay_id(&self) -> Option<ComponentId> {
        if !self.active() {
            return None;
        }
        let non_modal_popover = self
            .component::<PopoverContent>()
            .is_some_and(PopoverContent::is_non_modal);
        self.component
            .children()
            .iter()
            .rev()
            .find_map(Content::blocking_overlay_id)
            .or_else(|| (!non_modal_popover && self.component.overlay_open()).then_some(self.id))
    }
    pub(super) fn needs_icons(&self) -> Option<ComponentId> {
        if !self.paint_services_available() {
            return None;
        }
        if self.component.requires_icon_services() {
            Some(self.id)
        } else {
            self.component
                .children()
                .iter()
                .find_map(Content::needs_icons)
        }
    }
    pub(super) fn icon_failure(&self) -> Option<(ComponentId, IconRenderError)> {
        if !self.paint_services_available() {
            return None;
        }
        self.component
            .icon_error()
            .map(|error| (self.id, error))
            .or_else(|| {
                self.component
                    .children()
                    .iter()
                    .find_map(Content::icon_failure)
            })
    }
    pub(super) fn needs_text(&self) -> Option<ComponentId> {
        if !self.paint_services_available() {
            return None;
        }
        if self.component.requires_text_services() {
            Some(self.id)
        } else {
            self.component
                .children()
                .iter()
                .find_map(Content::needs_text)
        }
    }
    pub(super) fn find_active(&self, id: ComponentId) -> Option<&Content> {
        self.find_in_active_ancestors(id)
            .filter(|node| node.active())
    }
    // Exit presentation may retain an inactive Dialog owner, but never bypass
    // an inactive ancestor such as a collapsed or replaced content panel.
    pub(super) fn find_in_active_ancestors(&self, id: ComponentId) -> Option<&Content> {
        if self.id == id {
            return Some(self);
        }
        if !self.active() {
            return None;
        }
        self.component
            .children()
            .iter()
            .find_map(|c| c.find_in_active_ancestors(id))
    }
    pub(super) fn find(&self, id: ComponentId) -> Option<&Content> {
        if self.id == id {
            Some(self)
        } else {
            self.component.children().iter().find_map(|c| c.find(id))
        }
    }
    pub(super) fn find_mut(&mut self, id: ComponentId) -> Option<&mut Content> {
        if self.id == id {
            return Some(self);
        }
        self.component
            .children_mut()?
            .iter_mut()
            .find_map(|c| c.find_mut(id))
    }
    pub(super) fn notify_presentation_runnable(&mut self, ancestor_active: bool) {
        let active = ancestor_active && self.active();
        self.component
            .presentation_runnable_changed(active && self.visible().is_some());
        if let Some(children) = self.component.children_mut() {
            for child in children {
                child.notify_presentation_runnable(active);
            }
        }
    }
    // Withdraw only. Successful layout is the sole publisher of true.
    pub(super) fn reconcile_presentation_runnable(&mut self, ancestor_active: bool) {
        let active = ancestor_active && self.active();
        if !active || self.visible().is_none() {
            self.component.presentation_runnable_changed(false);
        }
        if let Some(children) = self.component.children_mut() {
            for child in children {
                child.reconcile_presentation_runnable(active);
            }
        }
    }
    pub(super) fn refresh_activity(&mut self, parent_active: bool) {
        self.activity_parent = parent_active;
        let active = parent_active && self.active();
        // Notice visibility owns its runnable lifecycle. Its window authority
        // follows ancestry so a completed Dismiss can still drain once.
        let notification_active = if self.component::<ToastContent>().is_some()
            || self.component::<BannerContent>().is_some()
        {
            parent_active
        } else {
            active
        };
        if self.activity_effective != notification_active {
            self.activity_effective = notification_active;
            self.component.window_active_changed(notification_active);
        }
        // Visit retained descendants even when this owner is inactive.
        if let Some(children) = self.component.children_mut() {
            for child in children {
                child.refresh_activity(active);
            }
        }
    }
    pub(super) fn notification_activity(&self, parent: bool) -> bool {
        if self.component::<ToastContent>().is_some() || self.component::<BannerContent>().is_some()
        {
            parent
        } else {
            parent && self.active()
        }
    }
    pub(super) fn window_active_state(&mut self, parent: bool) -> (bool, bool) {
        self.activity_parent = parent;
        let effective = self.notification_activity(parent);
        let changed = self.activity_effective != effective;
        self.activity_effective = effective;
        (effective, changed)
    }
    pub(super) fn lifecycle(&mut self, event: Lifecycle) {
        self.lifecycle_with(event, &mut actions::next_mount);
    }
    pub(super) fn lifecycle_reserved(&mut self, event: Lifecycle, range: &mut actions::MountRange) {
        self.lifecycle_with(event, &mut || range.take());
    }
    pub(super) fn lifecycle_start(&mut self, event: Lifecycle, mount: u64) {
        self.curve_geometry = None;
        self.component.set_clip_region(None);
        self.component.set_curve_geometry_context(None);
        self.mount = mount;
        if event == Lifecycle::Unmounted {
            self.set_help(None);
        }
    }
    pub(super) fn lifecycle_with(&mut self, event: Lifecycle, next: &mut impl FnMut() -> u64) {
        let split_was_intact = self
            .component::<SplitViewContent>()
            .is_some_and(|s| s.validate().is_ok());
        self.lifecycle_start(event, next());
        if event == Lifecycle::Unmounted {
            self.component.event(&ContentEvent::Cancel);
            self.component.set_focus(false, false);
        }
        self.component.lifecycle(event);
        if let Some(children) = self.component.children_mut() {
            for c in children {
                c.lifecycle_with(event, next)
            }
        }
        if split_was_intact {
            split_view::refresh_local(self);
        }
    }
    pub(super) fn interactive_id(&self) -> Option<ComponentId> {
        if self.component.interactive() {
            return Some(self.id);
        }
        self.component
            .children()
            .iter()
            .find_map(Content::interactive_id)
    }
    pub(super) fn action_ancestor(&self, target: ComponentId) -> Option<ComponentId> {
        self.find(target)?;
        if self.component.semantics().role.is_action_owner() {
            return Some(self.id);
        }
        self.component
            .children()
            .iter()
            .find_map(|c| c.action_ancestor(target))
    }
    pub(super) fn ids(&self, ids: &mut BTreeSet<ComponentId>) -> Result<(), CompositionError> {
        self.component.validate()?;
        if self
            .component
            .default_surface()
            .is_some_and(|name| tekes_ui_tokens::surface_palette::canonical_surface(name).is_err())
        {
            return Err(CompositionError::InvalidSurface);
        }
        if !ids.insert(self.id) {
            return Err(CompositionError::DuplicateId(self.id));
        }
        if self.component.semantics().role.is_action_owner()
            && let Some(child) = self
                .component
                .children()
                .iter()
                .find_map(Content::interactive_id)
        {
            return Err(CompositionError::NestedInteractive {
                action: self.id,
                child,
            });
        }
        for c in self.component.children() {
            c.ids(ids)?;
        }
        Ok(())
    }
    pub(super) fn focus_ids(&self, ids: &mut Vec<ComponentId>) {
        if !self.component.participates_in_focus_traversal() || !self.active() {
            return;
        }
        if let Some(toolbar) = self
            .component::<ToolbarContent>()
            .filter(|toolbar| toolbar.roving_focus())
        {
            let mut sub = Vec::new();
            for c in self.component.children() {
                c.focus_ids(&mut sub);
            }
            if let Some(selected) = toolbar
                .active_focus()
                .filter(|id| sub.contains(id))
                .or_else(|| sub.first().copied())
            {
                ids.push(selected);
            }
            return;
        }
        if self.component.focusable()
            && !self.frame.is_empty()
            && !self.component.semantics().disabled
        {
            ids.push(self.id)
        }
        for c in self.component.children() {
            c.focus_ids(ids)
        }
    }
    pub(super) fn enclosing_toolbar_focus_ids(
        &self,
        target: ComponentId,
    ) -> Option<(ComponentId, Axis, Vec<ComponentId>)> {
        if !self.component.participates_in_focus_traversal() || !self.active() {
            return None;
        }
        for c in self.component.children() {
            if let Some(found) = c.enclosing_toolbar_focus_ids(target) {
                return Some(found);
            }
        }
        if let Some(toolbar) = self.component::<ToolbarContent>() {
            let mut sub = Vec::new();
            for c in self.component.children() {
                c.focus_ids(&mut sub);
            }
            if sub.contains(&target) {
                return Some((self.id, toolbar.axis(), sub));
            }
        }
        None
    }
    pub(super) fn sync_enclosing_toolbar_focus(&mut self, target: ComponentId) -> bool {
        let Some((toolbar_id, _, _)) = self.enclosing_toolbar_focus_ids(target) else {
            return false;
        };
        self.set_toolbar_active_focus_by_path(toolbar_id, target)
    }
    fn set_toolbar_active_focus_by_path(
        &mut self,
        toolbar_id: ComponentId,
        target: ComponentId,
    ) -> bool {
        if self.id == toolbar_id {
            if let Some(toolbar) = self.component_mut::<ToolbarContent>() {
                toolbar.set_active_focus(target);
                return true;
            }
            return false;
        }
        let child_index = self
            .component
            .children()
            .iter()
            .position(|child| child.find(toolbar_id).is_some());
        if let Some(index) = child_index
            && let Some(children) = self.component.children_mut()
            && let Some(child) = children.get_mut(index)
        {
            return child.set_toolbar_active_focus_by_path(toolbar_id, target);
        }
        false
    }
    // A route follows the topmost real target and its ancestors, never siblings
    // behind an unhandled target. Keep processing and propagation independent.
    pub(super) fn route(
        &mut self,
        event: &ContentEvent,
        position: Point,
        actions: &mut Option<Vec<actions::PendingAction>>,
    ) -> Option<(ComponentId, ContentResponse, bool)> {
        if !self.active() || !self.curve_contains(position) {
            return None;
        }
        let action = self.component.semantics().role.is_action_owner();
        let forward_scroll = matches!(event.routing_event().as_ref(), ContentEvent::Scroll { .. })
            && self.component.forwards_unhandled_scroll_to_siblings();
        let child = if !action && let Some(children) = self.component.children_mut() {
            if forward_scroll {
                children.iter_mut().rev().find_map(|c| {
                    c.route(event, position, actions)
                        .filter(|(_, response, _)| response.consumed)
                })
            } else {
                children
                    .iter_mut()
                    .rev()
                    .find_map(|c| c.route(event, position, actions))
            }
        } else {
            None
        };
        if let Some((id, mut response, false)) = child {
            self.pointer_hovered_subtree = true;
            response.changed |= self.observe_nested_reading(event, id, &response);
            return Some((id, response, false));
        }
        if child.is_some()
            || self.component.interactive() && self.visible().is_some_and(|r| r.contains(position))
        {
            self.pointer_hovered_subtree = true;
            let response = self.deliver_actions(event, false, actions);
            return Some(self.finish_bubble(event, child, response));
        }
        None
    }
    pub(super) fn finish_bubble(
        &self,
        event: &ContentEvent,
        child: Option<(ComponentId, ContentResponse, bool)>,
        response: ContentResponse,
    ) -> (ComponentId, ContentResponse, bool) {
        let bubbles = self.bubbles(event, &response);
        let Some((id, previous, _)) = child else {
            return (self.id, response, bubbles);
        };
        // A parent cannot take capture/focus from the original handled target.
        let owner = if previous.consumed || previous.capture_pointer {
            id
        } else {
            self.id
        };
        (
            owner,
            ContentResponse {
                consumed: previous.consumed || response.consumed,
                changed: previous.changed || response.changed,
                capture_pointer: previous.capture_pointer
                    || !previous.consumed && response.capture_pointer,
                activated: previous.activated || response.activated,
                text_key: previous.text_key.or(response.text_key),
            },
            bubbles,
        )
    }
    pub(super) fn route_from(
        &mut self,
        id: ComponentId,
        event: &ContentEvent,
        actions: &mut Option<Vec<actions::PendingAction>>,
    ) -> Option<(ComponentId, ContentResponse, bool)> {
        if !self.active() {
            return None;
        }
        if self.id == id {
            if matches!(
                event.routing_event().as_ref(),
                ContentEvent::PointerDown(_)
                    | ContentEvent::PointerMove(_)
                    | ContentEvent::PointerUp(_)
            ) {
                self.pointer_hovered_subtree = true;
            }
            let response = self.deliver_actions(event, false, actions);
            return Some((id, response, self.bubbles(event, &response)));
        }
        let child = self
            .component
            .children_mut()?
            .iter_mut()
            .find_map(|c| c.route_from(id, event, actions))?;
        if matches!(
            event.routing_event().as_ref(),
            ContentEvent::PointerDown(_)
                | ContentEvent::PointerMove(_)
                | ContentEvent::PointerUp(_)
        ) {
            self.pointer_hovered_subtree = true;
        }
        if !child.2 {
            return Some(child);
        }
        let response = self.deliver_actions(event, false, actions);
        Some(self.finish_bubble(event, Some(child), response))
    }
    pub(super) fn text_wheel_path(&self, target: ComponentId) -> Option<Vec<(ComponentId, u64)>> {
        if !self.active() {
            return None;
        }
        if self.id == target {
            return Some(vec![(self.id, self.mount)]);
        }
        let mut path = self
            .component
            .children()
            .iter()
            .find_map(|child| child.text_wheel_path(target))?;
        path.insert(0, (self.id, self.mount));
        Some(path)
    }
    pub(super) fn route_text_wheel_from(
        &mut self,
        id: ComponentId,
        event: &ContentEvent,
        actions: &mut Option<Vec<actions::PendingAction>>,
    ) -> Option<(ComponentId, ContentResponse, bool)> {
        if !self.active() {
            return None;
        }
        if self.id == id {
            let field = self.component_mut::<TextFieldContent>()?;
            let response = field.captured_wheel_event(event);
            let allowed = actions.is_some() && !self.component.semantics().disabled;
            self.record_actions(&response, event.action_source(), allowed, actions);
            return Some((id, response, self.bubbles(event, &response)));
        }
        let child = self
            .component
            .children_mut()?
            .iter_mut()
            .find_map(|child| child.route_text_wheel_from(id, event, actions))?;
        if !child.2 {
            return Some(child);
        }
        let response = self.deliver_actions(event, false, actions);
        Some(self.finish_bubble(event, Some(child), response))
    }
    // Hit classification is independent of event consumption: even a disabled
    // or currently unhandled real control shields its bounds from a parent's
    // decorative focus area. No coordinates are forwarded to the editor.
    pub(super) fn padding_focus_at(&self, position: Point) -> PaddingFocusHit {
        if !self.active() {
            return PaddingFocusHit::None;
        }
        if !self.component.semantics().disabled {
            for child in self.component.children().iter().rev() {
                match child.padding_focus_at(position) {
                    PaddingFocusHit::None => {}
                    hit => return hit,
                }
            }
        }
        if !self.visible().is_some_and(|r| r.contains(position)) {
            return PaddingFocusHit::None;
        }
        if self.component.interactive() || self.component.semantics().disabled {
            return PaddingFocusHit::Blocked;
        }
        if let Some(binding) = self.padding_focus {
            return self
                .padding_text(binding.target, binding.allow_read_only)
                .filter(|target| {
                    target.mount == binding.mount
                        && target
                            .component
                            .semantic_frame(target.frame)
                            .intersection(&target.clip)
                            .is_some()
                })
                .map_or(PaddingFocusHit::Blocked, |_| {
                    PaddingFocusHit::Focus(binding.target)
                });
        }
        PaddingFocusHit::None
    }
    pub(super) fn padding_text(&self, id: ComponentId, allow_read_only: bool) -> Option<&Content> {
        if !self.active() || self.component.semantics().disabled {
            return None;
        }
        if self.id == id {
            return (self.component.focusable()
                && self.component.text_surface().is_some_and(|s| {
                    !s.input.disabled && (allow_read_only || !s.input.read_only)
                }))
            .then_some(self);
        }
        self.component
            .children()
            .iter()
            .find_map(|c| c.padding_text(id, allow_read_only))
    }
    pub(super) fn move_pointer(
        &mut self,
        event: &ContentEvent,
        position: Point,
        actions: &mut Option<Vec<actions::PendingAction>>,
    ) -> (Option<(ComponentId, ContentResponse, bool)>, bool) {
        if !self.active() {
            let hover_changed = self.component.passive_hover_changed(false);
            self.pointer_hovered_subtree = false;
            return (None, hover_changed);
        }
        let bounds_valid = (self.paint_flags & PAINT_FLAG_VALID) != 0;
        let within_subtree = !bounds_valid
            || self
                .subtree_hit_bounds
                .is_some_and(|bounds| bounds.contains(position));
        if !within_subtree && !self.pointer_hovered_subtree {
            return (None, false);
        }
        let mut hit = None;
        let mut changed = false;
        let mut any_child_hovered = false;
        if let Some(children) = self.component.children_mut() {
            for child in children.iter_mut() {
                let (result, redraw) = child.move_pointer(event, position, actions);
                changed |= redraw;
                any_child_hovered |= child.pointer_hovered_subtree;
                if result.is_some() {
                    hit = result;
                }
            }
        }
        let inside =
            self.visible().is_some_and(|r| r.contains(position)) && self.curve_contains(position);
        let mut self_delivered = false;
        if self.component.interactive() || hit.is_some_and(|(_, _, bubbles)| bubbles) {
            // Outside delivery clears old hover but cannot consume another
            // branch's event. Stopped ancestors still receive an exit update.
            let stopped = hit.is_some_and(|(_, _, bubbles)| !bubbles);
            if !stopped || !inside {
                // Preserve the original captured point. Region-aware owners
                // receive the Host-derived inside bit through deliver_actions;
                // ordinary owners keep their existing Move semantics.
                let response = self.deliver_actions(event, false, actions);
                self_delivered = true;
                changed |= response.changed;
                if !stopped && (hit.is_some() || inside) {
                    hit = Some(self.finish_bubble(event, hit, response));
                }
            }
        }
        if self.component.observes_passive_hover() {
            let passive_hovered = inside || any_child_hovered;
            changed |= self.component.passive_hover_changed(passive_hovered);
        }
        self.pointer_hovered_subtree = any_child_hovered
            || (inside && (self_delivered || self.component.observes_passive_hover()))
            || hit.is_some();
        (hit, changed)
    }
    pub(super) fn reveal(&mut self, id: ComponentId, frame: Rect) -> Option<Rect> {
        if self.id == id {
            return Some(frame);
        }
        if let Some(children) = self.component.children_mut() {
            for c in children {
                if let Some(frame) = c.reveal(id, frame) {
                    return Some(self.component.reveal(frame));
                }
            }
        }
        None
    }
    pub(super) fn semantic_nodes(
        &self,
        parent: Option<ComponentId>,
        focused: Option<ComponentId>,
        out: &mut Vec<SemanticNode>,
    ) {
        if !self.active() || self.semantic_suppressed || self.component.semantic_subtree_hidden() {
            return;
        }
        let hidden = self.component.semantic_hidden();
        if !hidden {
            out.push(SemanticNode {
                id: self.id,
                parent,
                frame: self.component.semantic_frame(self.frame),
                visible: self
                    .curve_bounds(self.component.semantic_frame(self.frame))
                    .ok()
                    .flatten(),
                focused: focused == Some(self.id),
                semantics: self.help_semantics(),
                parts: self.component.semantic_parts(),
            });
        }
        // Ordinary action content is decorative to assistive technology;
        // the action supplies one explicit accessible name and one focus.
        if !self.component.semantics().role.is_action_owner() {
            for c in self.component.children() {
                c.semantic_nodes(if hidden { parent } else { Some(self.id) }, focused, out)
            }
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompositionError {
    MountExhausted,
    InvalidEmptyState(ComponentId),
    InvalidNotice(ComponentId),
    MissingNoticeClock(ComponentId),
    NoticeClockWentBackwards(ComponentId),
    SceneFragment(tekes_ui_scene::FragmentError),
    CurveGeometry(tekes_ui_scene::ClipError),
    CurvePointerRegionsUnsupported,
    UnsupportedCurveChild(ComponentId),
    InvalidPanelPadding,
    InvalidSurface,
    DuplicateId(ComponentId),
    MissingId(ComponentId),
    NotContainer(ComponentId),
    InvalidOrder,
    EmptyAccessibleName,
    InvalidSlotCount,
    MissingTextServices(ComponentId),
    MissingIconServices(ComponentId),
    IconResource {
        owner: ComponentId,
        reason: IconRenderError,
    },
    MissingLabelServices(ComponentId),
    UnsupportedLabelLayout(ComponentId),
    InvalidPaddingFocus {
        owner: ComponentId,
        target: ComponentId,
    },
    NotDialog(ComponentId),
    NotPopover(ComponentId),
    PopoverUnavailable(ComponentId),
    InvalidPopoverAnchor {
        owner: ComponentId,
        anchor: ComponentId,
    },
    ModalAlreadyOpen,
    NestedInteractive {
        action: ComponentId,
        child: ComponentId,
    },
    ReadingTransactionInProgress,
}
/// Owner-local identity for the exact arranged focus evidence.
#[derive(Clone, Debug)]
pub(crate) struct RequiredFocusEvidence(std::sync::Arc<()>);
impl RequiredFocusEvidence {
    pub(crate) fn new() -> Self {
        Self(std::sync::Arc::new(()))
    }
    pub(crate) fn from_owner(token: std::sync::Arc<()>) -> Self {
        Self(token)
    }
}
impl Default for RequiredFocusEvidence {
    fn default() -> Self {
        Self::new()
    }
}
impl PartialEq for RequiredFocusEvidence {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}
/// Read-only finite evidence for the original required-focus region.
#[derive(Clone, Debug, PartialEq)]
pub enum RequiredFocusSpace {
    Legacy,
    NotRequired,
    Unmeasured,
    Insufficient,
    Sufficient { witness: Rect },
}
#[derive(Clone, Debug, PartialEq)]
pub enum RequiredFocusResult {
    NotRequired,
    Unmeasured,
    Insufficient,
    Clipped { witness: Rect },
    Visible { witness: Rect },
}
#[derive(Clone, Copy, Debug)]
pub(super) struct PaddingFocusBinding {
    pub(super) target: ComponentId,
    pub(super) mount: u64,
    pub(super) allow_read_only: bool,
}

pub(super) enum PaddingFocusHit {
    None,
    Blocked,
    Focus(ComponentId),
}
/// Local native wheel facts. Unlike ContentEvent's compatibility booleans,
/// these distinguish an independent precise packet from a gesture continuation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ContentWheelPhase {
    #[default]
    None,
    MayBegin,
    Began,
    Changed,
    Ended,
    Cancelled,
}
#[derive(Clone, Copy, Debug)]
pub struct ContentWheelEvent {
    pub position: Point,
    /// Logical document direction, in points for precise packets and lines otherwise.
    pub delta: Point,
    pub precise: bool,
    pub phase: ContentWheelPhase,
    pub momentum_phase: ContentWheelPhase,
    pub time: f64,
}
#[derive(Debug)]
pub(super) struct TextWheelLease {
    pub(super) target: ComponentId,
    pub(super) path: Vec<(ComponentId, u64)>,
    pub(super) focus_epoch: u64,
    pub(super) awaiting_momentum: bool,
}
#[derive(Clone, Copy, Debug)]
pub(super) enum TextWheelDispatch {
    Start,
    Continue,
}

impl std::fmt::Display for CompositionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "composition contract violation: {self:?}")
    }
}
impl std::error::Error for CompositionError {}
