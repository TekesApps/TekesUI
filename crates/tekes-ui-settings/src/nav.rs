//! Minimal Settings sidebar, header, and search shell builders reusing existing
//! `tekes-ui-controls` primitives while preserving consumer IDs, focus, scrolling,
//! image slots, and routing.
use tekes_ui_controls::{
    ButtonTextRenderer, Insets, ScrollArea,
    composition::{
        Button, Component, ComponentId, CompositionError, Content, CurveSubtreeCapability,
        Lifecycle, MaxWidthContent, NavigationMetrics, ScrollContent, SearchFieldContent,
        StackContent, SurfaceContent, TextContent, TextSubmitPolicy, TextViewport,
    },
    feedback_view::FieldPresentation,
    layout::MeasuredChild,
};
use tekes_ui_scene::{Rect, Size};
use tekes_ui_tokens::{Spacing, proposal};

/// Vertical spacing rhythm before a sidebar section header.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsNavHeaderGap {
    /// First section header in the sidebar (`4pt`).
    First,
    /// Compact transition inside an expanded group (`6pt`).
    Compact,
    /// Standard gap between peer sections (`14pt`).
    #[default]
    Regular,
}

impl SettingsNavHeaderGap {
    fn points(self) -> f32 {
        match self {
            Self::First => Spacing::Micro.value(),
            Self::Compact => Spacing::Snug.value(),
            Self::Regular => 14.0,
        }
    }
}

fn normalized_scale(text_scale: f32) -> f32 {
    if text_scale.is_finite() && text_scale > 0.0 {
        text_scale.max(1.0)
    } else {
        1.0
    }
}

fn sidebar_row(
    id: ComponentId,
    child: Content,
    height: f32,
    top_inset: f32,
    left_inset: f32,
    scale: f32,
) -> Content {
    Content::new(
        id,
        SurfaceContent::canvas(child)
            .with_padding(Insets::new(top_inset * scale, 0.0, 0.0, left_inset * scale))
            .with_min_height(height * scale),
    )
    .with_surface("sidebar")
    .expect("built-in sidebar surface")
}

/// Scrollable Settings sidebar root wrapping an empty replaceable list container
/// (`list_id`, updated via [`crate::replace_settings_items`]).
pub fn settings_nav_shell(
    root_id: ComponentId,
    scroll_id: ComponentId,
    list_id: ComponentId,
) -> Content {
    let list = Content::new(list_id, StackContent::vertical(0.0, Vec::new()));
    let scroll = Content::new(
        scroll_id,
        ScrollContent::new(ScrollArea::default(), list).navigation_list(),
    );
    let mut root = StackContent::vertical(Spacing::Tight.value(), vec![scroll]);
    root.set_flexible_child(Some(scroll_id));
    Content::new(root_id, root)
}

/// Wrap a destination or Back [`Button`] as a full-width `"sidebar"` surface row
/// (`32pt * text_scale` min height), enabling navigation row and fill-only selection.
pub fn settings_nav_item(
    row_id: ComponentId,
    button_id: ComponentId,
    mut button: Button,
    text_scale: f32,
) -> Content {
    button.set_navigation_row(true);
    button.set_selection_fill_only(true);
    let scale = normalized_scale(text_scale);
    sidebar_row(
        row_id,
        Content::new(button_id, button),
        NavigationMetrics::current().row_height,
        0.0,
        0.0,
        scale,
    )
}

/// Leading visual/icon + title + optional trailing decorative badge for a sidebar
/// button, preserving any caller image slot ID and `NavigationMetrics::icon_gap`.
pub fn settings_nav_label(
    content_id: ComponentId,
    leading: Content,
    title_id: ComponentId,
    title: impl Into<String>,
    trailing_badge: Option<Content>,
) -> Content {
    let gap = NavigationMetrics::current().icon_gap;
    let mut children = Vec::with_capacity(2 + usize::from(trailing_badge.is_some()));
    children.push(leading);
    children.push(Content::new(title_id, TextContent::new(title)));
    if let Some(badge) = trailing_badge {
        children.push(badge);
    }
    Content::new(content_id, StackContent::horizontal(gap, children))
}

/// Sidebar section header row (`28pt * text_scale` min height, `"sidebar"` surface,
/// `NavigationMetrics::row_inset` leading padding).
pub fn settings_nav_header(
    row_id: ComponentId,
    label_id: ComponentId,
    title: impl Into<String>,
    gap: SettingsNavHeaderGap,
    text_scale: f32,
) -> Content {
    let scale = normalized_scale(text_scale);
    let nav = NavigationMetrics::current();
    let caption = Content::new(label_id, TextContent::caption(title));
    sidebar_row(row_id, caption, 28.0, gap.points(), nav.row_inset, scale)
}

/// Sidebar section header row with a trailing icon action slot (e.g. `+` add button).
#[allow(clippy::too_many_arguments)]
pub fn settings_nav_header_with_action(
    row_id: ComponentId,
    header_row_id: ComponentId,
    label_id: ComponentId,
    title: impl Into<String>,
    action_id: ComponentId,
    mut action: Button,
    gap: SettingsNavHeaderGap,
    text_scale: f32,
) -> Content {
    let scale = normalized_scale(text_scale);
    let nav = NavigationMetrics::current();
    action.set_navigation_trailing_slot(Some(nav.section_trailing_slot_height));
    let caption = Content::new(label_id, TextContent::caption(title));
    let header = StackContent::horizontal(
        Spacing::Micro.value(),
        vec![caption, Content::new(action_id, action)],
    )
    .into_content_with_distribution(
        header_row_id,
        proposal::layout::MainAxisDistribution::SpaceBetween,
    );
    sidebar_row(row_id, header, 28.0, gap.points(), nav.row_inset, scale)
}

/// Collapsible sidebar group wrapping [`crate::settings_nav_disclosure`] on the
/// `"sidebar"` surface with standard top spacing (`14pt * text_scale`).
#[allow(clippy::too_many_arguments)]
pub fn settings_nav_group(
    wrapper_id: ComponentId,
    disclosure_id: ComponentId,
    trigger_id: ComponentId,
    title_id: ComponentId,
    title: impl Into<String>,
    body_id: ComponentId,
    rows: Vec<Content>,
    expanded: bool,
    text_scale: f32,
) -> Content {
    let scale = normalized_scale(text_scale);
    let body = Content::new(body_id, StackContent::vertical(0.0, rows));
    let disclosure =
        crate::settings_nav_disclosure(disclosure_id, trigger_id, title_id, title, body, expanded);
    Content::new(
        wrapper_id,
        SurfaceContent::canvas(disclosure).with_padding(Insets::new(14.0 * scale, 0.0, 0.0, 0.0)),
    )
    .with_surface("sidebar")
    .expect("built-in sidebar surface")
}

#[derive(Debug)]
struct ResponsiveSearchSlot {
    children: Vec<Content>,
    arranged_child: Option<(ComponentId, u64)>,
}

impl ResponsiveSearchSlot {
    fn new(child: Content) -> Self {
        Self {
            children: vec![child],
            arranged_child: None,
        }
    }

    fn capped_width(available_width: f32) -> f32 {
        if available_width.is_finite() {
            (available_width * 0.36).clamp(136.0, 240.0)
        } else {
            240.0
        }
    }
}

impl Component for ResponsiveSearchSlot {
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
        let max_w = Self::capped_width(available.width);
        self.children[0].measure(
            text,
            Size::new(available.width.min(max_w), available.height),
        )
    }

    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        let width = frame.size.width.clamp(0.0, 240.0);
        let aligned = Rect::new(
            frame.max_x() - width,
            frame.min_y(),
            width,
            frame.size.height.max(0.0),
        );
        self.children[0].arrange(text, aligned, clip);
        self.arranged_child = self
            .children
            .first()
            .filter(|child| !child.frame().is_empty())
            .map(|child| (child.id(), child.mount_identity()));
    }
}

/// Framed Settings detail header (`"canvas"` surface, `12/16/8/16pt` padding,
/// `SpaceBetween`, flexible breadcrumb capped at `640pt`, optional responsive
/// search slot capping width at `36%` clamped `136..=240pt`).
#[derive(Debug)]
pub struct SettingsHeader {
    padding_id: ComponentId,
    row_id: ComponentId,
    breadcrumb: Option<(ComponentId, Option<Content>, ComponentId, Content)>,
    search: Option<(ComponentId, ComponentId, String)>,
}

impl SettingsHeader {
    pub fn new(header_padding_id: ComponentId, header_row_id: ComponentId) -> Self {
        Self {
            padding_id: header_padding_id,
            row_id: header_row_id,
            breadcrumb: None,
            search: None,
        }
    }

    /// Attach optional leading slot (e.g. workspace exit button placeholder) and
    /// breadcrumb/title `Content`.
    pub fn with_breadcrumb(
        mut self,
        leading_id: ComponentId,
        leading_slot: Option<Content>,
        title_wrap_id: ComponentId,
        breadcrumb: Content,
    ) -> Self {
        self.breadcrumb = Some((leading_id, leading_slot, title_wrap_id, breadcrumb));
        self
    }

    /// Attach a responsive Settings search field (`28pt` height, clear button,
    /// `Enter` submit, `Escape` dismiss, and result navigation).
    pub fn with_search(
        mut self,
        slot_id: ComponentId,
        search_id: ComponentId,
        label: impl Into<String>,
    ) -> Self {
        self.search = Some((slot_id, search_id, label.into()));
        self
    }

    pub fn build(self) -> Content {
        let mut row_children = Vec::with_capacity(2);
        let mut flex_id = None;
        if let Some((leading_id, leading_slot, title_wrap_id, breadcrumb)) = self.breadcrumb {
            let mut items = Vec::with_capacity(2);
            if let Some(slot) = leading_slot {
                items.push(slot);
            }
            items.push(Content::new(
                title_wrap_id,
                MaxWidthContent::new(640.0, breadcrumb),
            ));
            let mut leading = StackContent::horizontal(Spacing::Regular.value(), items);
            leading.set_flexible_child(Some(title_wrap_id));
            row_children.push(Content::new(leading_id, leading));
            flex_id = Some(leading_id);
        }
        if let Some((slot_id, search_id, label)) = self.search {
            let mut field = SearchFieldContent::new(&label, "")
                .clear_button(true)
                .with_placeholder(label)
                .with_presentation(FieldPresentation {
                    slot_height: Some(28.0),
                    ..Default::default()
                })
                .with_viewport(TextViewport::Fixed(28.0))
                .with_max_width(240.0)
                .with_result_navigation(true)
                .with_dismiss_on_escape(true);
            field.set_submit_policy(TextSubmitPolicy::Enter);
            row_children.push(Content::new(
                slot_id,
                ResponsiveSearchSlot::new(Content::new(search_id, field)),
            ));
        }
        let mut header_row = StackContent::horizontal(Spacing::Regular.value(), row_children);
        header_row.set_flexible_child(flex_id);
        let content = header_row.into_content_with_distribution(
            self.row_id,
            proposal::layout::MainAxisDistribution::SpaceBetween,
        );
        Content::new(
            self.padding_id,
            SurfaceContent::canvas(content).with_padding(Insets::new(12.0, 16.0, 8.0, 16.0)),
        )
    }
}

/// Detail body root hosting the replaceable `results_id` container and flexible
/// `content_slot_id` page slot (`Spacing::Tight` gap).
pub fn settings_detail_body(
    root_id: ComponentId,
    results_id: ComponentId,
    content_slot_id: ComponentId,
) -> Content {
    let mut body = StackContent::vertical(
        Spacing::Tight.value(),
        vec![Content::new(
            results_id,
            StackContent::vertical(0.0, Vec::new()),
        )],
    );
    body.set_flexible_child(Some(content_slot_id));
    Content::new(root_id, body)
}
