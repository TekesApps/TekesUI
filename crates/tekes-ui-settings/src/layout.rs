//! Declarative Settings layout builders producing ordinary `Content` trees
//! directly consumable by existing `ContentHost`s (preserving caller `ComponentId`s,
//! input bindings, focus, IME, and routing).
use crate::{Result, SettingsError};
use tekes_ui_controls::{
    ButtonTextRenderer, ButtonVariant, Insets,
    composition::{
        ActionBannerContent, Button, Component, ComponentId, CompositionError, Content,
        ContentHost, CurveSubtreeCapability, DisclosureContent, FieldActionRowContent,
        FlowRowAlignment, FlowRowContent, GroupedFormRowContent, Lifecycle, RadioGroupContent,
        ScrollContent, StackContent, SurfaceContent, SwitchContent, TextContent,
    },
    extended::NoticeTone,
    layout::MeasuredChild,
};
use tekes_ui_scene::{Rect, Size};
use tekes_ui_tokens::{Spacing, proposal};

/// Compute the shared Settings readable-column width scaled with `UiBody`
/// typography using `c-settings-content-max-width` (`560pt` at 1x, `840pt` at 1.5x).
/// Matches [`crate::SettingsForm::body_rect`].
pub fn settings_content_max_width(text: &mut dyn ButtonTextRenderer) -> f32 {
    let role = proposal::TextRole::UiBody;
    let base =
        proposal::metric("size", "c-settings-content-max-width").expect("Settings content width");
    let scale = text.resolved_font_size(role) / role.style().size;
    if scale.is_finite() && scale > 0.0 {
        base * scale
    } else {
        base
    }
}

/// Internal Settings-only centered column whose max width follows `UiBody`
/// typography scaling without altering global `MaxWidthContent` behavior.
#[derive(Debug)]
struct ReadableColumnContent {
    children: Vec<Content>,
    insets: Insets,
    collapse_when_empty: bool,
    arranged_child: Option<(ComponentId, u64)>,
}

impl ReadableColumnContent {
    fn new(child: Content) -> Self {
        Self {
            children: vec![child],
            insets: Insets::new(0.0, 0.0, 0.0, 0.0),
            collapse_when_empty: false,
            arranged_child: None,
        }
    }

    fn with_insets(mut self, insets: Insets) -> Self {
        self.insets = insets;
        self
    }

    fn with_collapse_when_empty(mut self, collapse: bool) -> Self {
        self.collapse_when_empty = collapse;
        self
    }
}

impl Component for ReadableColumnContent {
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

    fn validate(&self) -> std::result::Result<(), CompositionError> {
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
        let max_width = settings_content_max_width(text);
        let pad_x = self.insets.left + self.insets.right;
        let pad_y = self.insets.top + self.insets.bottom;
        let avail_w = (available.width - pad_x).max(0.0);
        let avail_h = (available.height - pad_y).max(0.0);
        let width = avail_w.min(max_width);
        let measured = self.children[0].measure(text, Size::new(width, avail_h));
        if self.collapse_when_empty && measured.size.height <= 0.0 {
            return MeasuredChild::new(Size::new(available.width, 0.0));
        }
        MeasuredChild::new(Size::new(available.width, measured.size.height + pad_y))
    }

    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        let max_width = settings_content_max_width(text);
        let pad_x = self.insets.left + self.insets.right;
        let pad_y = self.insets.top + self.insets.bottom;
        let avail_w = (frame.size.width - pad_x).max(0.0);
        let avail_h = (frame.size.height - pad_y).max(0.0);
        let width = avail_w.min(max_width);
        let child_h = self.children[0]
            .measure(text, Size::new(width, avail_h))
            .size
            .height;
        if self.collapse_when_empty && child_h <= 0.0 {
            self.children[0].arrange(text, Rect::default(), Rect::default());
            self.arranged_child = None;
            return;
        }
        let height = if child_h.is_finite() {
            child_h.min(avail_h).max(0.0)
        } else {
            avail_h
        };
        let x = frame.min_x() + self.insets.left + (avail_w - width) * 0.5;
        let y = frame.min_y() + self.insets.top;
        self.children[0].arrange(text, Rect::new(x, y, width, height), clip);
        self.arranged_child = self
            .children
            .first()
            .filter(|child| !child.frame().is_empty())
            .map(|child| (child.id(), child.mount_identity()));
    }
}

/// Wrap an existing Settings search-results subtree (keeping its `ScrollContent`
/// and stable IDs intact) on the `"canvas"` surface with standard horizontal
/// document inset (`Spacing::Loose`, 16pt) and the centered typography-scaled
/// readable column.
pub fn settings_results(frame_id: ComponentId, center_id: ComponentId, scroll: Content) -> Content {
    let pad_x = Spacing::Loose.value();
    Content::new(
        frame_id,
        SurfaceContent::canvas(Content::new(center_id, ReadableColumnContent::new(scroll)))
            .with_padding(Insets::new(0.0, pad_x, 0.0, pad_x)),
    )
}

/// Wrap a Settings notice or feedback slot in the centered typography-scaled
/// readable column with standard horizontal document inset (`Spacing::Loose`,
/// 16pt) and top spacing (`Spacing::Regular`, 8pt). Collapses to zero height
/// when the wrapped child measures `<= 0pt` height so hidden notices consume no space.
pub fn settings_notice_slot(slot_id: ComponentId, content: Content) -> Content {
    Content::new(
        slot_id,
        ReadableColumnContent::new(content)
            .with_insets(Insets::new(
                Spacing::Regular.value(),
                Spacing::Loose.value(),
                0.0,
                Spacing::Loose.value(),
            ))
            .with_collapse_when_empty(true),
    )
}

/// Build a Settings page root (`"panel"` surface) with a full-width scrollbar
/// viewport and a centered max-width column (`c-settings-content-max-width`).
#[derive(Debug)]
pub struct SettingsPage {
    root_id: ComponentId,
    scroll_id: ComponentId,
    max_width_id: ComponentId,
    sections_id: ComponentId,
    notices: Vec<Content>,
    blocks: Vec<Content>,
    footer: Option<Content>,
}

impl SettingsPage {
    pub fn new(root_id: ComponentId, scroll_id: ComponentId, sections_id: ComponentId) -> Self {
        Self {
            root_id,
            scroll_id,
            max_width_id: sections_id,
            sections_id,
            notices: Vec::new(),
            blocks: Vec::new(),
            footer: None,
        }
    }

    /// Assign an explicit `ComponentId` to the inner max-width centering wrapper.
    /// Defaults to a synthetic wrapper ID derived only if `with_max_width_id` is unset;
    /// callers managing explicit ID namespaces should pass a dedicated ID here.
    pub fn with_max_width_id(mut self, id: ComponentId) -> Self {
        self.max_width_id = id;
        self
    }

    pub fn with_notice(mut self, notice: Content) -> Self {
        self.notices.push(notice);
        self
    }

    pub fn with_block(mut self, block: Content) -> Self {
        self.blocks.push(block);
        self
    }

    pub fn with_blocks(mut self, blocks: impl IntoIterator<Item = Content>) -> Self {
        self.blocks.extend(blocks);
        self
    }

    pub fn with_footer(mut self, footer: Content) -> Self {
        self.footer = Some(footer);
        self
    }

    pub fn build(self) -> Result<Content> {
        let mut content_blocks = Vec::with_capacity(self.notices.len() + self.blocks.len());
        content_blocks.extend(self.notices);
        content_blocks.extend(self.blocks);

        let sections = StackContent::panel_sections(self.sections_id, content_blocks);
        let centered = if self.max_width_id != self.sections_id {
            Content::new(self.max_width_id, ReadableColumnContent::new(sections))
        } else {
            // Avoid colliding with caller's `sections_id` when no dedicated ID was supplied.
            let wrapper_id = ComponentId(self.sections_id.0.wrapping_add(0x4000_0000_0000_0000));
            Content::new(wrapper_id, ReadableColumnContent::new(sections))
        };
        let scroll = ScrollContent::document(centered);
        let mut root_children = vec![Content::new(self.scroll_id, scroll)];
        if let Some(footer) = self.footer {
            root_children.push(footer);
        }
        let mut root = Content::new(self.root_id, StackContent::vertical(0.0, root_children))
            .with_surface("panel")
            .map_err(|e| SettingsError::Ui(format!("Settings page surface: {e:?}")))?;
        root.component_mut::<StackContent>()
            .expect("SettingsPage root is StackContent")
            .set_flexible_child(Some(self.scroll_id));
        Ok(root)
    }
}

/// Build a grouped Settings section with optional heading, description, inline
/// header actions, rounded card rows, empty state, notice, footer caption, and
/// trailing wrapping actions.
#[derive(Debug)]
pub struct SettingsSection {
    group_id: ComponentId,
    rows_id: ComponentId,
    heading: Option<(ComponentId, String)>,
    heading_badge: Option<(ComponentId, Content)>,
    header_actions: Option<(ComponentId, Vec<Content>)>,
    description: Option<(ComponentId, String)>,
    rows: Vec<Content>,
    body_blocks: Vec<Content>,
    empty_text: Option<(ComponentId, String)>,
    notice: Option<Content>,
    footer: Option<(ComponentId, String)>,
    actions: Option<(ComponentId, Vec<Content>)>,
}

impl SettingsSection {
    pub fn new(group_id: ComponentId, rows_id: ComponentId) -> Self {
        Self {
            group_id,
            rows_id,
            heading: None,
            heading_badge: None,
            header_actions: None,
            description: None,
            rows: Vec::new(),
            body_blocks: Vec::new(),
            empty_text: None,
            notice: None,
            footer: None,
            actions: None,
        }
    }

    pub fn with_heading(mut self, heading_id: ComponentId, title: impl Into<String>) -> Self {
        self.heading = Some((heading_id, title.into()));
        self
    }

    /// Attach a trailing status badge on the section heading row (`SpaceBetween`
    /// with flexible heading so long titles never push the badge past bounds;
    /// cooperates with `with_header_actions` via a wrapping trailing `FlowRowContent`).
    pub fn with_heading_badge(mut self, header_row_id: ComponentId, badge: Content) -> Self {
        self.heading_badge = Some((header_row_id, badge));
        self
    }

    pub fn with_description(
        mut self,
        desc_id: ComponentId,
        description: impl Into<String>,
    ) -> Self {
        self.description = Some((desc_id, description.into()));
        self
    }

    pub fn with_header_actions(mut self, actions_id: ComponentId, actions: Vec<Content>) -> Self {
        if !actions.is_empty() {
            self.header_actions = Some((actions_id, actions));
        }
        self
    }

    pub fn with_row(mut self, row: Content) -> Self {
        self.rows.push(row);
        self
    }

    pub fn with_rows(mut self, rows: impl IntoIterator<Item = Content>) -> Self {
        self.rows.extend(rows);
        self
    }

    /// Append a sub-block (e.g. `settings_group`, `settings_details`,
    /// `settings_notice`, or `settings_items` slot) beneath the section rows
    /// with standard section spacing (`StackContent::SECTION_HEADER_GAP`).
    pub fn with_block(mut self, block: Content) -> Self {
        self.body_blocks.push(block);
        self
    }

    pub fn with_empty_text(mut self, empty_id: ComponentId, text: impl Into<String>) -> Self {
        self.empty_text = Some((empty_id, text.into()));
        self
    }

    pub fn with_notice(mut self, notice: Content) -> Self {
        self.notice = Some(notice);
        self
    }

    pub fn with_footer(mut self, footer_id: ComponentId, text: impl Into<String>) -> Self {
        self.footer = Some((footer_id, text.into()));
        self
    }

    pub fn with_actions(mut self, actions_id: ComponentId, actions: Vec<Content>) -> Self {
        if !actions.is_empty() {
            self.actions = Some((actions_id, actions));
        }
        self
    }

    pub fn build(mut self) -> Content {
        let mut children = Vec::new();
        if let Some((heading_id, title)) = self.heading {
            let heading = Content::new(heading_id, TextContent::section_label(title));
            match (self.heading_badge, self.header_actions) {
                (Some((header_row_id, badge)), Some((actions_id, actions))) => {
                    let mut trailing = Vec::with_capacity(1 + actions.len());
                    trailing.push(badge);
                    trailing.extend(actions);
                    let flow = FlowRowContent::new(trailing)
                        .with_alignment(FlowRowAlignment::Trailing)
                        .with_fill_width(false);
                    let mut bar = StackContent::horizontal(
                        Spacing::Regular.value(),
                        vec![heading, Content::new(actions_id, flow)],
                    );
                    bar.set_flexible_child(Some(heading_id));
                    children.push(bar.into_content_with_distribution(
                        header_row_id,
                        proposal::layout::MainAxisDistribution::SpaceBetween,
                    ));
                }
                (Some((header_row_id, badge)), None) => {
                    let mut bar =
                        StackContent::horizontal(Spacing::Tight.value(), vec![heading, badge]);
                    bar.set_flexible_child(Some(heading_id));
                    children.push(bar.into_content_with_distribution(
                        header_row_id,
                        proposal::layout::MainAxisDistribution::SpaceBetween,
                    ));
                }
                (None, Some((actions_id, actions))) => {
                    let flow_id = ComponentId(actions_id.0.wrapping_add(0x2000_0000_0000_0000));
                    let flow = FlowRowContent::new(actions)
                        .with_alignment(FlowRowAlignment::Trailing)
                        .with_fill_width(false);
                    let mut bar = StackContent::horizontal(
                        Spacing::Regular.value(),
                        vec![heading, Content::new(flow_id, flow)],
                    );
                    bar.set_flexible_child(Some(heading_id));
                    children.push(bar.into_content_with_distribution(
                        actions_id,
                        proposal::layout::MainAxisDistribution::SpaceBetween,
                    ));
                }
                (None, None) => children.push(heading),
            }
        } else if let Some((actions_id, actions)) = self.header_actions {
            let mut trailing = Vec::new();
            if let Some((_, badge)) = self.heading_badge {
                trailing.push(badge);
            }
            trailing.extend(actions);
            children.push(settings_actions(actions_id, trailing));
        } else if let Some((header_row_id, badge)) = self.heading_badge {
            children.push(settings_actions(header_row_id, vec![badge]));
        }

        if let Some((desc_id, description)) = self.description {
            children.push(settings_optional_caption(desc_id, description));
        }

        if self.rows.is_empty()
            && self.body_blocks.is_empty()
            && let Some((empty_id, text)) = self.empty_text
        {
            self.rows.push(SettingsRow::note(
                ComponentId(empty_id.0.wrapping_add(0x1000_0000_0000_0000)),
                empty_id,
                text,
            ));
        }

        apply_group_edges(&mut self.rows);
        if !self.rows.is_empty() {
            children.push(Content::new(
                self.rows_id,
                StackContent::vertical(0.0, self.rows),
            ));
        }

        children.extend(self.body_blocks);

        if let Some(notice) = self.notice {
            children.push(notice);
        }

        if let Some((footer_id, text)) = self.footer {
            children.push(settings_optional_caption(footer_id, text));
        }

        if let Some((actions_id, actions)) = self.actions {
            children.push(settings_actions(actions_id, actions));
        }

        Content::new(
            self.group_id,
            StackContent::vertical(StackContent::SECTION_HEADER_GAP, children),
        )
    }
}

/// Contiguous rounded-card group of [`GroupedFormRowContent`] rows (`0pt` gap,
/// automatic [`apply_group_edges`]). Update dynamically with [`replace_settings_items`].
pub fn settings_group(id: ComponentId, mut rows: Vec<Content>) -> Content {
    apply_group_edges(&mut rows);
    Content::new(id, StackContent::vertical(0.0, rows))
}

/// Optional secondary caption/hint node that collapses to zero geometry, zero
/// stack gap, and no accessibility node when empty or whitespace-only, while
/// keeping a real [`TextContent`] with stable `id` so callers can update it in
/// place via `host.get_mut(id).component_mut::<TextContent>().set_text(...)`.
pub fn settings_optional_caption(id: ComponentId, text: impl Into<String>) -> Content {
    Content::new(
        id,
        TextContent::caption(text).with_collapse_when_blank(true),
    )
    .with_secondary_foreground()
}

/// Replaceable vertical collection of heterogeneous settings items/blocks
/// (dynamic entries with disclosures, confirmation banner slot, or diagnostic
/// metadata lines) using framework-owned section rhythm (`SECTION_HEADER_GAP`).
pub fn settings_items(id: ComponentId, mut items: Vec<Content>) -> Content {
    apply_group_edges(&mut items);
    Content::new(
        id,
        StackContent::vertical(StackContent::SECTION_HEADER_GAP, items),
    )
}

/// Replace direct children inside an existing `settings_group`, `settings_items`,
/// `SettingsSection`'s `rows_id`, or other `StackContent` container while keeping
/// the container's stable `ComponentId`. Automatically calls [`apply_group_edges`]
/// so contiguous `GroupedFormRowContent` corners remain intact.
pub fn replace_settings_items(
    host: &mut ContentHost,
    container_id: ComponentId,
    mut items: Vec<Content>,
) -> Result<()> {
    let existing: Vec<ComponentId> = host
        .get(container_id)
        .and_then(|c| c.component::<StackContent>())
        .ok_or_else(|| {
            SettingsError::Ui(format!(
                "Settings container {container_id:?} not found or not a StackContent"
            ))
        })?
        .children()
        .iter()
        .map(Content::id)
        .collect();
    for id in existing {
        host.remove(id).map_err(|e| {
            SettingsError::Ui(format!(
                "Settings remove child {id:?} from {container_id:?}: {e:?}"
            ))
        })?;
    }
    apply_group_edges(&mut items);
    for item in items {
        host.insert(container_id, item).map_err(|e| {
            SettingsError::Ui(format!("Settings insert into {container_id:?}: {e:?}"))
        })?;
    }
    Ok(())
}

/// Semantic title block with optional inline badge (wraps cleanly via
/// `FlowRowContent` when tight) and secondary caption/detail lines (`4pt` rhythm).
#[derive(Debug)]
pub struct SettingsSummary {
    id: ComponentId,
    title_id: ComponentId,
    title: String,
    heading_title: bool,
    badge: Option<(ComponentId, Content)>,
    details: Vec<(ComponentId, String)>,
    details_slot: Option<(ComponentId, Vec<Content>)>,
}

impl SettingsSummary {
    pub fn new(id: ComponentId, title_id: ComponentId, title: impl Into<String>) -> Self {
        Self {
            id,
            title_id,
            title: title.into(),
            heading_title: false,
            badge: None,
            details: Vec::new(),
            details_slot: None,
        }
    }

    /// Render the title with `TextContent::heading` (e.g. hero cards).
    pub fn with_heading_title(mut self) -> Self {
        self.heading_title = true;
        self
    }

    /// Attach an inline badge next to the title; wraps cleanly beneath the title
    /// on ultra-narrow widths.
    pub fn with_badge(mut self, title_row_id: ComponentId, badge: Content) -> Self {
        self.badge = Some((title_row_id, badge));
        self
    }

    /// Append a secondary caption line beneath the title (repeatable).
    pub fn with_detail(mut self, detail_id: ComponentId, text: impl Into<String>) -> Self {
        self.details.push((detail_id, text.into()));
        self
    }

    /// Attach a replaceable metadata/detail container beneath the detail lines.
    pub fn with_choices(
        self,
        slot_id: ComponentId,
        group_id: ComponentId,
        choices: Vec<Content>,
    ) -> Self {
        self.with_details_slot(
            slot_id,
            vec![Content::new(
                group_id,
                FlowRowContent::new(choices).with_alignment(FlowRowAlignment::Leading),
            )],
        )
    }

    /// Replaceable supporting content beneath the summary.
    pub fn with_details_slot(mut self, slot_id: ComponentId, items: Vec<Content>) -> Self {
        self.details_slot = Some((slot_id, items));
        self
    }

    pub fn build(self) -> Content {
        let title = Content::new(
            self.title_id,
            if self.heading_title {
                TextContent::heading(self.title)
            } else {
                TextContent::new(self.title)
            },
        );
        let mut children =
            Vec::with_capacity(1 + self.details.len() + usize::from(self.details_slot.is_some()));
        if let Some((row_id, badge)) = self.badge {
            children.push(Content::new(
                row_id,
                FlowRowContent::new(vec![title, badge])
                    .with_alignment(FlowRowAlignment::Leading)
                    .with_gaps(Spacing::Tight.value(), Spacing::Micro.value()),
            ));
        } else {
            children.push(title);
        }
        for (detail_id, text) in self.details {
            children.push(settings_optional_caption(detail_id, text));
        }
        if let Some((slot_id, items)) = self.details_slot {
            children.push(settings_items(slot_id, items));
        }
        Content::new(
            self.id,
            StackContent::vertical(Spacing::Micro.value(), children),
        )
    }
}

/// Framed summary header card (`"panel"` surface) combining an optional leading
/// visual, a flexible [`SettingsSummary`], and optional wrapping action buttons.
#[derive(Debug)]
pub struct SettingsHero {
    card_id: ComponentId,
    body_id: ComponentId,
    header_row_id: ComponentId,
    leading: Option<Content>,
    summary: Content,
    actions: Option<(ComponentId, Vec<Content>)>,
}

impl SettingsHero {
    pub fn new(
        card_id: ComponentId,
        body_id: ComponentId,
        header_row_id: ComponentId,
        summary: Content,
    ) -> Self {
        Self {
            card_id,
            body_id,
            header_row_id,
            leading: None,
            summary,
            actions: None,
        }
    }

    /// Optional leading visual (e.g. icon or avatar image).
    pub fn with_leading(mut self, leading: Content) -> Self {
        self.leading = Some(leading);
        self
    }

    /// Optional action buttons placed below the summary (automatically wrapped).
    pub fn with_actions(mut self, actions_id: ComponentId, actions: Vec<Content>) -> Self {
        if !actions.is_empty() {
            self.actions = Some((actions_id, actions));
        }
        self
    }

    pub fn build(self) -> Content {
        let summary_id = self.summary.id();
        let header_row = if let Some(leading) = self.leading {
            let mut row =
                StackContent::horizontal(Spacing::Regular.value(), vec![leading, self.summary]);
            row.set_flexible_child(Some(summary_id));
            Content::new(self.header_row_id, row)
        } else {
            self.summary
        };
        let mut children = vec![header_row];
        if let Some((actions_id, actions)) = self.actions {
            children.push(settings_actions(actions_id, actions));
        }
        Content::new(
            self.card_id,
            SurfaceContent::panel(Content::new(
                self.body_id,
                StackContent::vertical(Spacing::Regular.value(), children),
            )),
        )
    }
}

/// Standalone empty state with secondary body message, optional title, and
/// optional wrapping recovery actions.
#[derive(Debug)]
pub struct SettingsEmptyState {
    id: ComponentId,
    title: Option<(ComponentId, String)>,
    message_id: ComponentId,
    message: String,
    actions: Option<(ComponentId, Vec<Content>)>,
}

impl SettingsEmptyState {
    pub fn new(id: ComponentId, message_id: ComponentId, message: impl Into<String>) -> Self {
        Self {
            id,
            title: None,
            message_id,
            message: message.into(),
            actions: None,
        }
    }

    pub fn with_title(mut self, title_id: ComponentId, title: impl Into<String>) -> Self {
        self.title = Some((title_id, title.into()));
        self
    }

    pub fn with_actions(mut self, actions_id: ComponentId, actions: Vec<Content>) -> Self {
        if !actions.is_empty() {
            self.actions = Some((actions_id, actions));
        }
        self
    }

    pub fn build(self) -> Content {
        let mut children = Vec::with_capacity(3);
        if let Some((title_id, title)) = self.title {
            children.push(Content::new(title_id, TextContent::new(title)));
        }
        children.push(settings_optional_caption(self.message_id, self.message));
        if let Some((actions_id, actions)) = self.actions {
            children.push(settings_actions(actions_id, actions));
        }
        Content::new(
            self.id,
            StackContent::vertical(Spacing::Tight.value(), children),
        )
    }
}

/// Transparent single-row visibility wrapper that preserves a row's stable
/// `ComponentId` and mount identity while letting [`apply_group_edges`] skip
/// hidden rows and unwrap active ones without piercing nested groups.
#[derive(Debug)]
struct ConditionalRowContent {
    visible: bool,
    children: Vec<Content>,
    arranged_child: Option<(ComponentId, u64)>,
}

impl ConditionalRowContent {
    fn new(row: Content, visible: bool) -> Self {
        Self {
            visible,
            children: vec![row],
            arranged_child: None,
        }
    }
}

impl Component for ConditionalRowContent {
    fn lifecycle(&mut self, event: Lifecycle) {
        if event == Lifecycle::Unmounted {
            self.arranged_child = None;
        }
    }

    fn active(&self) -> bool {
        self.visible
    }

    fn semantic_hidden(&self) -> bool {
        !self.visible
    }

    fn host_reveal_passthrough(&self) -> bool {
        self.visible
            && self.children.len() == 1
            && self.arranged_child.is_some_and(|identity| {
                let child = &self.children[0];
                (child.id(), child.mount_identity()) == identity
            })
    }

    fn fixed_slots(&self) -> bool {
        true
    }

    fn validate(&self) -> std::result::Result<(), CompositionError> {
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
        if !self.visible {
            return MeasuredChild::new(Size::default());
        }
        self.children[0].measure(text, available)
    }

    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        if !self.visible {
            self.children[0].arrange(text, Rect::default(), Rect::default());
            self.arranged_child = None;
            return;
        }
        self.children[0].arrange(text, frame, clip);
        self.arranged_child = self
            .children
            .first()
            .filter(|child| !child.frame().is_empty())
            .map(|child| (child.id(), child.mount_identity()));
    }
}

/// Wrap a Settings row so it can be toggled visible/hidden while keeping its
/// stable `ComponentId` and mount identity. [`apply_group_edges`] automatically
/// unwraps visible conditional rows and skips hidden ones (without descending
/// into nested `StackContent` / `settings_group` / `DisclosureContent` blocks).
pub fn settings_conditional_row(id: ComponentId, row: Content, visible: bool) -> Content {
    Content::new(id, ConditionalRowContent::new(row, visible))
}

/// Toggle a [`settings_conditional_row`] inside `container_id` and immediately
/// recompute rounded card corners across `container_id`'s direct rows.
pub fn set_settings_row_visible(
    host: &mut ContentHost,
    container_id: ComponentId,
    row_wrapper_id: ComponentId,
    visible: bool,
) -> Result<()> {
    let gate = host
        .get_mut(row_wrapper_id)
        .and_then(|c| c.component_mut::<ConditionalRowContent>())
        .ok_or_else(|| {
            SettingsError::Ui(format!(
                "Conditional settings row {row_wrapper_id:?} not found"
            ))
        })?;
    gate.visible = visible;
    let stack = host
        .get_mut(container_id)
        .and_then(|c| c.component_mut::<StackContent>())
        .ok_or_else(|| {
            SettingsError::Ui(format!(
                "Settings container {container_id:?} not found or not a StackContent"
            ))
        })?;
    apply_group_edges(stack.children_mut());
    Ok(())
}

fn has_visible_grouped_row(node: &Content) -> bool {
    if node.component::<GroupedFormRowContent>().is_some() {
        return true;
    }
    if let Some(gate) = node.component::<ConditionalRowContent>() {
        return gate.visible && gate.children.first().is_some_and(has_visible_grouped_row);
    }
    false
}

fn visible_grouped_row_mut(node: &mut Content) -> Option<&mut GroupedFormRowContent> {
    if node.component::<GroupedFormRowContent>().is_some() {
        return node.component_mut::<GroupedFormRowContent>();
    }
    if let Some(gate) = node.component_mut::<ConditionalRowContent>() {
        if !gate.visible {
            return None;
        }
        return gate.children.first_mut().and_then(visible_grouped_row_mut);
    }
    None
}

/// Recompute rounded-card `in_group(first, last)` edges on direct
/// [`GroupedFormRowContent`] rows and visible [`settings_conditional_row`]
/// wrappers after dynamic insert/remove/visibility changes. Hidden conditional
/// rows are skipped; nested multi-row groups and disclosures are never touched.
pub fn apply_group_edges(rows: &mut [Content]) {
    let grouped_indices: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter_map(|(idx, node)| has_visible_grouped_row(node).then_some(idx))
        .collect();
    let count = grouped_indices.len();
    for (pos, idx) in grouped_indices.into_iter().enumerate() {
        if let Some(row) = visible_grouped_row_mut(&mut rows[idx]) {
            row.set_group_edges(pos == 0, pos + 1 == count);
        }
    }
}

/// Constructors for adaptive Settings form rows inside [`SettingsSection`].
#[derive(Debug)]
pub struct SettingsRow;

impl SettingsRow {
    /// Standard adaptive 2-column row (`label` left, `value` right; stacks when tight).
    #[allow(clippy::new_ret_no_self)]
    pub fn new(
        row_id: ComponentId,
        label_id: ComponentId,
        title: impl Into<String>,
        value: Content,
    ) -> Content {
        let title = title.into();
        let label = Content::new(label_id, TextContent::new(&title));
        Content::new(row_id, GroupedFormRowContent::new(title, label, value))
    }

    /// Adaptive 2-column row with title and secondary caption description stacked
    /// in the label slot.
    #[allow(clippy::too_many_arguments)]
    pub fn described(
        row_id: ComponentId,
        label_stack_id: ComponentId,
        title_id: ComponentId,
        title: impl Into<String>,
        desc_id: ComponentId,
        description: impl Into<String>,
        value: Content,
    ) -> Content {
        let title = title.into();
        let label = Content::new(
            label_stack_id,
            StackContent::vertical(
                Spacing::Micro.value(),
                vec![
                    Content::new(title_id, TextContent::new(&title)),
                    settings_optional_caption(desc_id, description),
                ],
            ),
        );
        Content::new(row_id, GroupedFormRowContent::new(title, label, value))
    }

    /// Text field + action buttons: inline when wide, actions wrap below
    /// right-aligned when medium, multi-line actions when ultra-narrow.
    /// Automatically hides duplicate field metadata and inherits `title` as the
    /// field's accessible name when the field's own label is empty.
    pub fn field_actions(
        row_id: ComponentId,
        label_id: ComponentId,
        title: impl Into<String>,
        field_row_id: ComponentId,
        mut field: Content,
        actions: Vec<Content>,
    ) -> Content {
        let title = title.into();
        if let Some(input) =
            field.component_mut::<tekes_ui_controls::composition::TextFieldContent>()
        {
            input.show_metadata = false;
            if input.semantics().name.trim().is_empty() {
                input.set_label(&title);
            }
        }
        let value = Content::new(field_row_id, FieldActionRowContent::new(field, actions));
        Self::new(row_id, label_id, title, value)
    }

    /// Same as [`Self::field_actions`], with a leading accessory (e.g. color swatch).
    #[allow(clippy::too_many_arguments)]
    pub fn field_actions_with_leading(
        row_id: ComponentId,
        label_id: ComponentId,
        title: impl Into<String>,
        field_row_id: ComponentId,
        leading: Content,
        mut field: Content,
        actions: Vec<Content>,
    ) -> Content {
        let title = title.into();
        if let Some(input) =
            field.component_mut::<tekes_ui_controls::composition::TextFieldContent>()
        {
            input.show_metadata = false;
            if input.semantics().name.trim().is_empty() {
                input.set_label(&title);
            }
        }
        let value = Content::new(
            field_row_id,
            FieldActionRowContent::new(field, actions).with_leading(leading),
        );
        Self::new(row_id, label_id, title, value)
    }

    /// Compact labeled switch + trailing actions (e.g. Enabled + Restart / Default).
    /// Automatically enables intrinsic width on [`SwitchContent`] so the switch
    /// never fills the entire row width or pushes actions past bounds.
    pub fn toggle_actions(
        row_id: ComponentId,
        label_id: ComponentId,
        title: impl Into<String>,
        actions_id: ComponentId,
        mut toggle: Content,
        actions: Vec<Content>,
    ) -> Content {
        if let Some(switch) = toggle.component_mut::<SwitchContent>() {
            switch.set_intrinsic_width(true);
        }
        let mut items = Vec::with_capacity(1 + actions.len());
        items.push(toggle);
        items.extend(actions);
        let value = settings_actions(actions_id, items);
        Self::new(row_id, label_id, title, value)
    }

    /// Row whose value column is a trailing wrapping group of action buttons.
    pub fn actions(
        row_id: ComponentId,
        label_id: ComponentId,
        title: impl Into<String>,
        actions_id: ComponentId,
        actions: Vec<Content>,
    ) -> Content {
        Self::new(
            row_id,
            label_id,
            title,
            settings_actions(actions_id, actions),
        )
    }

    /// Row whose value column is a summary label plus wrapping action buttons.
    #[allow(clippy::too_many_arguments)]
    pub fn summary_actions(
        row_id: ComponentId,
        label_id: ComponentId,
        title: impl Into<String>,
        group_id: ComponentId,
        summary: Content,
        actions: Vec<Content>,
    ) -> Content {
        let mut items = Vec::with_capacity(1 + actions.len());
        items.push(summary);
        items.extend(actions);
        Self::new(row_id, label_id, title, settings_actions(group_id, items))
    }

    /// Full-width descriptive note row inside a section card.
    pub fn note(row_id: ComponentId, text_id: ComponentId, text: impl Into<String>) -> Content {
        let text = text.into();
        let label = settings_optional_caption(text_id, text.as_str());
        let empty = Content::new(
            ComponentId(text_id.0.wrapping_add(0x3000_0000_0000_0000)),
            TextContent::new("").with_collapse_when_blank(true),
        );
        Content::new(row_id, GroupedFormRowContent::new(text, label, empty))
    }

    /// Adaptive row accepting caller-supplied label and value `Content` subtrees.
    pub fn custom_label(
        row_id: ComponentId,
        accessible_name: impl Into<String>,
        label: Content,
        value: Content,
    ) -> Content {
        Content::new(
            row_id,
            GroupedFormRowContent::new(accessible_name, label, value),
        )
    }
}

/// Settings-detail collapsible heading aligned flush with peer section headings
/// with an always-visible chevron immediately following the title text.
pub fn settings_disclosure(
    disclosure_id: ComponentId,
    trigger_id: ComponentId,
    title_id: ComponentId,
    title: impl Into<String>,
    body: Content,
    expanded: bool,
) -> Content {
    Content::new(
        disclosure_id,
        DisclosureContent::new(
            trigger_id,
            Content::new(title_id, TextContent::section_label(title)),
            body,
            expanded,
        )
        .with_settings_section_header_layout(),
    )
}

/// Collapsible settings detail heading whose body stacks multiple children with
/// standard relaxed spacing (`Spacing::Relaxed`, 12pt).
#[allow(clippy::too_many_arguments)]
pub fn settings_details(
    disclosure_id: ComponentId,
    trigger_id: ComponentId,
    title_id: ComponentId,
    title: impl Into<String>,
    body_id: ComponentId,
    blocks: Vec<Content>,
    expanded: bool,
) -> Content {
    settings_disclosure(
        disclosure_id,
        trigger_id,
        title_id,
        title,
        Content::new(
            body_id,
            StackContent::vertical(Spacing::Relaxed.value(), blocks),
        ),
        expanded,
    )
}

/// Framed `"panel"` surface container for non-form detail/diagnostic blocks
/// (automatic `Spacing::Tight` inner rhythm).
pub fn settings_panel(
    panel_id: ComponentId,
    body_id: ComponentId,
    blocks: Vec<Content>,
) -> Content {
    Content::new(
        panel_id,
        SurfaceContent::panel(Content::new(
            body_id,
            StackContent::vertical(Spacing::Tight.value(), blocks),
        )),
    )
}

/// Collapsible navigation sidebar section header (e.g. `"Advanced"`) with
/// real `ContentRole::Button` + `expanded` accessibility semantics.
pub fn settings_nav_disclosure(
    disclosure_id: ComponentId,
    trigger_id: ComponentId,
    title_id: ComponentId,
    title: impl Into<String>,
    body: Content,
    expanded: bool,
) -> Content {
    Content::new(
        disclosure_id,
        DisclosureContent::new(
            trigger_id,
            Content::new(title_id, TextContent::caption(title)),
            body,
            expanded,
        )
        .with_navigation_section_header_layout(),
    )
}

/// Unified single-surface notice banner with paragraph rhythm and wrapping actions.
pub fn settings_notice(
    _notice_id: ComponentId,
    name: impl Into<String>,
    tone: NoticeTone,
    message: impl Into<String>,
    actions: Vec<Content>,
) -> Result<ActionBannerContent> {
    ActionBannerContent::new(name, tone, message, actions)
        .map_err(|e| SettingsError::Ui(format!("Settings notice: {e:?}")))
}

/// RadioGroupContent preconfigured with trailing content alignment and adaptive
/// orientation (horizontal when all options fit on one line, stacked vertical
/// flush right with a shared leading indicator column when space is tight).
/// Underlying [`RadioGroupContent::set_axis`] remains available for explicit callers.
pub fn settings_radio(
    id: ComponentId,
    name: impl Into<String>,
    labels: Vec<String>,
    selected: Option<usize>,
) -> Content {
    let mut radio = RadioGroupContent::new(name, labels)
        .with_content_alignment(proposal::layout::MainAxisDistribution::End)
        .with_adaptive_axis(true);
    let _ = radio.set_selected(selected);
    Content::new(id, radio)
}

/// Ordinary settings action button reusing the design system's neutral secondary style.
pub fn settings_action(id: ComponentId, label: impl Into<String>) -> Content {
    Content::new(
        id,
        Button::new(label.into()).with_variant(ButtonVariant::Secondary),
    )
}

/// Primary / confirm settings action button (e.g. Save changes, Apply).
pub fn settings_primary_action(id: ComponentId, label: impl Into<String>) -> Content {
    Content::new(
        id,
        Button::new(label.into()).with_variant(ButtonVariant::Primary),
    )
}

/// Destructive / danger settings action button (e.g. Delete, Remove credential).
pub fn settings_destructive_action(id: ComponentId, label: impl Into<String>) -> Content {
    Content::new(
        id,
        Button::new(label.into()).with_variant(ButtonVariant::Destructive),
    )
}

/// Leading-aligned quiet clickable row label (`ButtonVariant::Quiet`,
/// `MainAxisDistribution::Start`), preserving any icon, label, and `selected` state.
pub fn settings_label_action(id: ComponentId, mut button: Button) -> Content {
    button.set_variant(ButtonVariant::Quiet);
    button.set_content_alignment(proposal::layout::MainAxisDistribution::Start);
    Content::new(id, button)
}

/// Labeled SwitchContent sized to its track + gap + label width instead of
/// expanding across the entire proposed column.
pub fn settings_inline_switch(id: ComponentId, label: impl Into<String>, checked: bool) -> Content {
    Content::new(
        id,
        SwitchContent::new(label, checked).with_intrinsic_width(true),
    )
}

/// Trailing-aligned wrapping action group (`gap_x = gap_y = 8pt`).
pub fn settings_actions(id: ComponentId, actions: Vec<Content>) -> Content {
    Content::new(
        id,
        FlowRowContent::new(actions).with_alignment(FlowRowAlignment::Trailing),
    )
}

/// Persistent footer with optional status line and wrapping trailing actions.
pub fn settings_footer(
    footer_id: ComponentId,
    status: Option<Content>,
    actions_id: ComponentId,
    actions: Vec<Content>,
) -> Content {
    let pad = Spacing::Loose.value();
    let mut children = Vec::with_capacity(2);
    if let Some(status) = status {
        children.push(status);
    }
    if !actions.is_empty() {
        children.push(settings_actions(actions_id, actions));
    }
    StackContent::vertical(Spacing::Regular.value(), children).into_content_with_padding(
        footer_id,
        Insets::new(Spacing::Regular.value(), pad, pad, pad),
    )
}
