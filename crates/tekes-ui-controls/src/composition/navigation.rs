//! Public navigation components retain their original models and mounted Content.
use super::*;
mod breadcrumb;
mod command;
use crate::layout_view::TabsView;
pub use breadcrumb::BreadcrumbContent;
pub use command::CommandPaletteContent;

/// Shared navigation layout geometry contract (`8pt` main / `4pt` half-step / `2pt` micro-step).
///
/// Consumed by opt-in navigation panes (session sidebar, workspace file tree, settings sidebar)
/// so fixed headers, scrolling lists/trees, and footers lock to the same five vertical axes:
/// - `L0 = pane_inset` (`8pt`) — outer chrome edge (pills, fields, cards, dividers)
/// - `L1 = pane_inset + row_inset` (`16pt`) — section headers, root titles & primary icons
/// - `L2 = L1 + icon_size + icon_gap` (`40pt`) — icon labels & child titles
/// - `R_center = W - pane_inset - trailing_slot_width * 0.5` (`W - 22pt`) — trailing icon axis
/// - `R0 = W - pane_inset` (`W - 8pt`) — outer trailing chrome edge
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NavigationMetrics {
    pub pane_inset: f32,
    pub row_inset: f32,
    pub list_trailing_inset: f32,
    pub icon_size: f32,
    pub prefix_icon_size: f32,
    pub icon_gap: f32,
    pub child_indent: f32,
    pub tree_indent_step: f32,
    pub zone_gap: f32,
    pub group_gap: f32,
    pub action_gap: f32,
    pub row_gap: f32,
    pub primary_action_height: f32,
    pub row_height: f32,
    pub section_header_height: f32,
    pub search_height: f32,
    pub trailing_slot_width: f32,
    pub section_trailing_slot_height: f32,
    pub scroll_top_bleed: f32,
    pub scroll_bottom_bleed: f32,
}

/// A section by itself does not create a parent item.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ListRowLevel {
    #[default]
    Root,
    Child,
}

/// Passive display content for a navigation list. The list owns selection and actions.
#[derive(Debug)]
pub struct NavigationListRow {
    pub level: ListRowLevel,
    pub title: Content,
    /// An optional standard-size icon. It never reserves an empty column at the root.
    pub marker: Option<Content>,
    pub accessories: Vec<Content>,
    pub details: Vec<Content>,
}

impl NavigationMetrics {
    /// Resolve current token-backed navigation geometry defaults.
    pub fn current() -> Self {
        let pane_inset = proposal::metric("spacing", "space-nav-container-inset").unwrap_or(8.0);
        let row_inset = proposal::metric("spacing", "space-nav-row-inset").unwrap_or(8.0);
        let icon_size = proposal::metric("size", "size-icon-standard").unwrap_or(16.0);
        let icon_gap = tekes_ui_tokens::Spacing::Regular.value();
        let row_gap = proposal::metric("spacing", "space-nav-row-gap").unwrap_or(2.0);
        let group_gap = tekes_ui_tokens::Spacing::Regular.value();
        let row_height = proposal::metric("size", "size-nav-row-height").unwrap_or(28.0);
        let section_header_height =
            proposal::metric("size", "size-nav-section-height").unwrap_or(24.0);
        let trailing_slot_width =
            proposal::metric("size", "size-icon-button-compact").unwrap_or(28.0);
        Self {
            pane_inset,
            row_inset,
            list_trailing_inset: (trailing_slot_width - icon_size) * 0.5,
            icon_size,
            prefix_icon_size: 14.0,
            icon_gap,
            child_indent: icon_size + icon_gap,
            tree_indent_step: proposal::metric("spacing", "space-nav-indent-step").unwrap_or(16.0),
            zone_gap: tekes_ui_tokens::Spacing::Regular.value(),
            group_gap,
            action_gap: tekes_ui_tokens::Spacing::Tight.value(),
            row_gap,
            primary_action_height: proposal::metric("size", "size-button-md").unwrap_or(32.0),
            row_height,
            section_header_height,
            search_height: row_height,
            trailing_slot_width,
            section_trailing_slot_height: section_header_height,
            scroll_top_bleed: row_gap,
            scroll_bottom_bleed: tekes_ui_tokens::Spacing::Tight.value(),
        }
    }

    /// Leading content axis (`L1 = 16pt`).
    pub fn leading_axis(self) -> f32 {
        self.pane_inset + self.row_inset
    }

    /// Label / child title axis (`L2 = 40pt`).
    pub fn text_axis(self) -> f32 {
        self.leading_axis() + self.icon_size + self.icon_gap
    }

    /// Width of the shared leading icon slot inside a navigation list row
    /// (`text_axis() - leading_axis() = icon_size + icon_gap = 24pt`).
    pub fn leading_icon_slot_width(self) -> f32 {
        self.icon_size + self.icon_gap
    }

    /// Leading inset and icon-to-title gap for a single-icon navigation row so
    /// the icon sits centered in the leading gutter (`leading_axis + inset + icon_size/2`)
    /// while the title stays locked to `text_axis()` (`inset + icon_size + gap == leading_icon_slot_width()`).
    pub fn leading_icon_slot_insets(self) -> (f32, f32) {
        let half = self.icon_gap * 0.5;
        (half, self.icon_gap - half)
    }

    /// Keep the parent icon and child marker on the same grid when typography scales.
    pub fn leading_icon(self, mut content: Content) -> Content {
        if let Some(icon) = content.component_mut::<IconContent>() {
            icon.slot_side = Some(self.icon_size);
        }
        content
    }

    /// Build a list display inside the existing row insets. Set `child_indent` to the
    /// parent label's offset from the content edge (zero for a text-only parent).
    pub fn list_row(
        self,
        row_id: ComponentId,
        line_id: ComponentId,
        details_id: ComponentId,
        row: NavigationListRow,
    ) -> Content {
        use crate::layout::Insets;
        let indent = match row.level {
            ListRowLevel::Root => 0.0,
            ListRowLevel::Child => self.child_indent,
        };
        let title_id = row.title.id();
        let mut parts = vec![row.title];
        let mut left = indent;
        let mut gap = tekes_ui_tokens::Spacing::Tight.value();
        if let Some(marker) = row.marker {
            if indent >= self.icon_size {
                // Center the marker in the existing gutter, without adding another inset.
                left = (indent - self.icon_size) * 0.5;
                gap = indent - self.icon_size - left;
                parts.insert(0, self.leading_icon(marker));
            } else {
                parts.push(marker);
            }
        }
        parts.extend(row.accessories);
        let line = StackContent::horizontal(gap, parts)
            .with_flexible_child(title_id)
            .into_content_with_distribution(line_id, proposal::layout::MainAxisDistribution::Start);
        let spacing = tekes_ui_tokens::Spacing::Micro.value();
        let mut lines = vec![line];
        if !row.details.is_empty() {
            lines.push(
                StackContent::vertical(spacing, row.details).into_content_with_padding(
                    details_id,
                    Insets::new(0.0, 0.0, 0.0, indent - left),
                ),
            );
        }
        StackContent::vertical(spacing, lines)
            .into_content_with_padding(row_id, Insets::new(0.0, 0.0, 0.0, left))
    }

    /// Trailing icon optical centerline for a pane of width `pane_width` (`W - 22pt`).
    pub fn trailing_center(self, pane_width: f32) -> f32 {
        pane_width - self.pane_inset - self.trailing_slot_width * 0.5
    }

    /// ScrollContent insets matching the navigation gutter (`top=2, bottom=4, h=8`).
    /// Keeps header-to-first-row center distance at exact `28pt`; at scroll top
    /// (`offset.y == 0`), `ScrollContent::content_clip` grants upward focus-halo room
    /// into the section header's empty bottom margin so first-row `+` never clips.
    pub fn scroll_insets(self) -> crate::layout::Insets {
        crate::layout::Insets::new(
            self.scroll_top_bleed,
            self.pane_inset,
            self.scroll_bottom_bleed,
            self.pane_inset,
        )
    }
}

impl Default for NavigationMetrics {
    fn default() -> Self {
        Self::current()
    }
}

pub(super) fn validate_display_slot(content: &Content) -> Result<(), CompositionError> {
    if let Some(child) = content.interactive_id() {
        return Err(CompositionError::NestedInteractive {
            action: content.id(),
            child,
        });
    }
    fn owns_overlay(content: &Content) -> bool {
        content.component.overlay_scope().is_some()
            || content.component.overlay_open()
            || content.component.overlay_presented()
            || content.component.children().iter().any(owns_overlay)
    }
    if owns_overlay(content) {
        Err(CompositionError::InvalidSlotCount)
    } else {
        Ok(())
    }
}

/// A single decorative label and its original, independently mounted panel.
#[derive(Debug)]
pub struct TabItem {
    label: Content,
    panel: Content,
    name: String,
    disabled: bool,
    closable: bool,
}
impl TabItem {
    pub fn new(label: Content, panel: Content) -> Self {
        fn name(content: &Content) -> String {
            let own = content.component.semantics().name;
            if !own.trim().is_empty() {
                own
            } else {
                content
                    .component
                    .children()
                    .iter()
                    .map(name)
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ")
            }
        }
        Self {
            name: name(&label),
            label,
            panel,
            disabled: false,
            closable: false,
        }
    }
    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }
    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Expose a close-request button. The host retains approval and lifecycle.
    pub fn with_closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }
}

/// Original Tabs roving interaction with arbitrary passive Content labels and
/// real retained panel subtrees. Selection cannot hide an ongoing composition.
#[derive(Debug)]
pub struct TabsContent {
    children: Vec<Content>,
    names: Vec<String>,
    disabled_items: Vec<bool>,
    closable_items: Vec<bool>,
    open_items: Vec<bool>,
    view: TabsView,
    compact: bool,
    disabled: bool,
    window_active: bool,
    sizes: Vec<Size>,
    lanes: Vec<f32>,
    header_height: f32,
    last_selection: Option<ContentActionPayload>,
}
impl TabsContent {
    pub fn with_compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }
    pub fn set_compact(&mut self, compact: bool) {
        self.compact = compact;
    }
    pub fn is_compact(&self) -> bool {
        self.compact
    }
    pub fn new(items: Vec<TabItem>, selected: usize) -> Self {
        let count = items.len();
        let mut this = Self {
            children: Vec::with_capacity(count * 2),
            names: Vec::new(),
            disabled_items: Vec::new(),
            closable_items: Vec::new(),
            open_items: vec![true; count],
            view: TabsView::new(count),
            compact: false,
            disabled: false,
            window_active: true,
            sizes: Vec::new(),
            lanes: Vec::new(),
            header_height: 0.,
            last_selection: None,
        };
        for mut item in items {
            item.label.suppress_semantics();
            this.names.push(item.name);
            this.disabled_items.push(item.disabled);
            this.closable_items.push(item.closable);
            this.children.push(item.label);
            this.children.push(item.panel);
        }
        for (i, disabled) in this.disabled_items.iter().copied().enumerate() {
            this.view.set_item_disabled(i, disabled);
            this.view.set_closable(i, this.closable_items[i]);
        }
        let initial = selected.min(count.saturating_sub(1));
        let initial = (!this.disabled_items.get(initial).copied().unwrap_or(true))
            .then_some(initial)
            .or_else(|| this.disabled_items.iter().position(|d| !d));
        if let Some(initial) = initial {
            this.view.select(initial);
        }
        this.sync_panels();
        this
    }
    pub fn selected(&self) -> usize {
        self.view.selected()
    }
    fn sync_panels(&mut self) {
        let selected = self.selected();
        for (index, pair) in self.children.chunks_exact_mut(2).enumerate() {
            pair[0].set_composition_active(self.open_items[index]);
            pair[1].set_composition_active(self.open_items[index] && index == selected);
        }
    }
    pub(super) fn subtree_composing(content: &Content) -> bool {
        content.component.composing()
            || content
                .component
                .text_surface()
                .is_some_and(|s| s.input.marked.is_some())
            || content
                .component
                .children()
                .iter()
                .any(Self::subtree_composing)
    }
    fn may_select(&self, index: usize) -> bool {
        !self.disabled
            && self.window_active
            && index < self.names.len()
            && self.open_items[index]
            && !self.disabled_items[index]
            && (index == self.selected()
                || !Self::subtree_composing(&self.children[self.selected() * 2 + 1]))
    }
    pub fn select(&mut self, index: usize) -> bool {
        if !self.may_select(index) {
            return false;
        }
        let changed = self.view.select(index);
        self.sync_panels();
        changed
    }
    pub fn set_disabled(&mut self, disabled: bool) {
        self.disabled = disabled;
        self.view.set_disabled(disabled);
    }
    pub fn set_window_active(&mut self, active: bool) {
        self.window_active = active;
        self.view.set_window_active(active);
    }
    pub fn set_tab_disabled(&mut self, index: usize, disabled: bool) -> bool {
        let Some(item) = self.disabled_items.get_mut(index) else {
            return false;
        };
        let changed = *item != disabled;
        *item = disabled;
        self.view.set_item_disabled(index, disabled);
        changed
    }
    pub fn is_tab_open(&self, index: usize) -> bool {
        self.open_items.get(index).copied().unwrap_or(false)
    }
    /// Apply a host-approved presentation change without removing Content.
    /// A composing selected panel must finish or cancel before it can close.
    pub fn set_tab_open(&mut self, index: usize, open: bool) -> bool {
        if self
            .open_items
            .get(index)
            .is_none_or(|value| *value == open)
            || (!open
                && index == self.selected()
                && Self::subtree_composing(&self.children[index * 2 + 1]))
        {
            return false;
        }
        self.open_items[index] = open;
        self.view.set_item_visible(index, open);
        self.sync_panels();
        self.sizes.clear();
        true
    }
    fn may_close(&self, index: usize) -> bool {
        !self.disabled
            && self.window_active
            && self.closable_items.get(index).copied().unwrap_or(false)
            && self.open_items[index]
            && !self.disabled_items[index]
            && (index != self.selected() || !Self::subtree_composing(&self.children[index * 2 + 1]))
    }
    /// Reorder complete pairs, preserving Content mounts and selected panel.
    /// An outstanding gesture is revoked; no Content lifecycle is replayed.
    pub fn reorder(&mut self, order: &[usize]) -> bool {
        if order.len() != self.names.len()
            || order.iter().copied().collect::<BTreeSet<_>>() != (0..self.names.len()).collect()
        {
            return false;
        }
        let selected = order
            .iter()
            .position(|i| *i == self.selected())
            .unwrap_or(0);
        let focused = self.view.focused_index().is_some();
        let mut children: Vec<_> = std::mem::take(&mut self.children)
            .into_iter()
            .map(Some)
            .collect();
        let names = std::mem::take(&mut self.names);
        let disabled = std::mem::take(&mut self.disabled_items);
        let closable = std::mem::take(&mut self.closable_items);
        let open = std::mem::take(&mut self.open_items);
        for &index in order {
            self.children.push(children[index * 2].take().unwrap());
            self.children.push(children[index * 2 + 1].take().unwrap());
            self.names.push(names[index].clone());
            self.disabled_items.push(disabled[index]);
            self.closable_items.push(closable[index]);
            self.open_items.push(open[index]);
        }
        self.view = TabsView::new(order.len());
        self.view.select(selected);
        for (i, disabled) in self.disabled_items.iter().copied().enumerate() {
            self.view.set_item_disabled(i, disabled);
            self.view.set_closable(i, self.closable_items[i]);
            self.view.set_item_visible(i, self.open_items[i]);
        }
        self.view.set_disabled(self.disabled);
        self.view.set_window_active(self.window_active);
        if focused {
            self.view.focus(selected, true);
        }
        self.sync_panels();
        self.sizes.clear();
        true
    }
    fn snapshot(&mut self, index: Option<usize>) -> ContentResponse {
        if let Some(index) = self.view.take_close_request() {
            return self.close_snapshot(index);
        }
        self.last_selection = index.map(|index| ContentActionPayload::TabSelection {
            index,
            label: self.children[index * 2].id(),
            panel: self.children[index * 2 + 1].id(),
        });
        self.sync_panels();
        ContentResponse {
            consumed: index.is_some(),
            changed: index.is_some(),
            activated: index.is_some(),
            ..Default::default()
        }
    }
    fn close_snapshot(&mut self, index: usize) -> ContentResponse {
        if !self.may_close(index) {
            return ContentResponse::default();
        }
        self.last_selection = Some(ContentActionPayload::TabCloseRequest {
            index,
            label: self.children[index * 2].id(),
            panel: self.children[index * 2 + 1].id(),
        });
        ContentResponse {
            consumed: true,
            changed: true,
            activated: true,
            ..Default::default()
        }
    }
    fn measure_labels(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) {
        let close_width = TabsView::close_width(text);
        let natural: Vec<_> = self
            .children
            .chunks_exact_mut(2)
            .enumerate()
            .filter(|(index, _)| self.open_items[*index])
            .map(|(index, pair)| {
                let mut size = pair[0].measure_intrinsic(text, available).size;
                if self.closable_items[index] {
                    size.width += close_width;
                }
                size
            })
            .collect();
        let visible_lanes = TabsView::content_lanes(
            text,
            &natural,
            available.width,
            proposal::TextRole::UiBody,
            self.compact,
        );
        let mut next = visible_lanes.into_iter();
        self.lanes = self
            .open_items
            .iter()
            .map(|open| if *open { next.next().unwrap_or(0.) } else { 0. })
            .collect();
        self.sizes = self
            .children
            .chunks_exact_mut(2)
            .zip(&self.lanes)
            .enumerate()
            .map(|(index, (pair, lane))| {
                if !self.open_items[index] {
                    return Size::default();
                }
                let lane = TabsView::content_lane_width(text, *lane);
                let lane = (lane
                    - if self.closable_items[index] {
                        close_width
                    } else {
                        0.
                    })
                .max(0.);
                let insets = crate::ButtonModel::measure_content(
                    text,
                    Size::default(),
                    lane,
                    ButtonSize::Body,
                    proposal::TextRole::UiBody,
                )
                .width;
                pair[0]
                    .measure_intrinsic(text, Size::new((lane - insets).max(0.), available.height))
                    .size
            })
            .collect();
        self.header_height = if self.open_items.iter().any(|open| *open) {
            TabsView::content_height(text, &self.sizes, &self.lanes, self.compact)
        } else {
            0.
        };
    }
}
impl Component for TabsContent {
    fn rectangular_input_geometry(&self) -> bool {
        // TabsView publishes the clipped rectangular header parts used by its original input reducer.
        true
    }
    fn requires_icon_services(&self) -> bool {
        self.closable_items
            .iter()
            .zip(&self.open_items)
            .any(|(closable, open)| *closable && *open)
    }
    fn icon_error(&self) -> Option<IconRenderError> {
        self.view.close_icon_error()
    }
    fn validate(&self) -> Result<(), CompositionError> {
        if self.children.len() != self.names.len() * 2 {
            return Err(CompositionError::InvalidSlotCount);
        }
        for (index, pair) in self.children.chunks_exact(2).enumerate() {
            if self.names[index].trim().is_empty() {
                return Err(CompositionError::EmptyAccessibleName);
            }
            validate_display_slot(&pair[0])?;
        }
        Ok(())
    }
    fn children(&self) -> &[Content] {
        &self.children
    }
    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        Some(&mut self.children)
    }
    fn fixed_slots(&self) -> bool {
        true
    }
    fn paints_children(&self) -> bool {
        true
    }
    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        self.measure_labels(text, available);
        let gap = tekes_ui_tokens::Spacing::Regular.value();
        let panel = self
            .children
            .get_mut(self.view.selected() * 2 + 1)
            .filter(|_| {
                self.open_items
                    .get(self.view.selected())
                    .copied()
                    .unwrap_or(false)
            })
            .map(|panel| {
                panel
                    .measure(
                        text,
                        Size::new(
                            available.width,
                            (available.height - self.header_height - gap).max(0.),
                        ),
                    )
                    .size
                    .height
                    + gap
            })
            .unwrap_or(0.);
        MeasuredChild::new(Size::new(available.width, self.header_height + panel))
    }
    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        self.measure_labels(text, frame.size);
        let gap = tekes_ui_tokens::Spacing::Regular.value();
        let height = self.header_height.min(frame.size.height);
        let panel_y = (frame.min_y() + height + gap).min(frame.max_y());
        let panel_frame = Rect::new(
            frame.min_x(),
            panel_y,
            frame.size.width,
            (frame.max_y() - panel_y).max(0.),
        );
        for pair in self.children.chunks_exact_mut(2) {
            pair[1].arrange(text, panel_frame, clip);
        }
    }
    fn paint(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        theme: ContentTheme,
    ) {
        self.view
            .set_surface(theme.surface())
            .expect("validated Tabs Surface");
        let layout = self.view.render_content(
            scene,
            &mut FrameTextAdapter(text, None, true),
            &self.sizes,
            &self.lanes,
            Rect::new(
                frame.min_x(),
                frame.min_y(),
                frame.size.width,
                self.header_height.min(frame.size.height),
            ),
            Some(clip),
            theme.palette,
            proposal::TextRole::UiBody,
            self.compact,
        );
        for (index, pair) in self.children.chunks_exact_mut(2).enumerate() {
            if let Some(item) = layout.items.get(index) {
                pair[0].arrange(text, item.content, item.visible.unwrap_or_default());
                let mut label_theme = theme;
                if let Some((foreground, icon)) = self.view.content_theme(index, theme.palette) {
                    label_theme.foreground = Some(foreground);
                    label_theme.icon_foreground = Some(icon);
                }
                pair[0].paint(scene, text, label_theme);
            }
            pair[1].paint(scene, text, theme);
        }
    }
    fn paint_overlay(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        _: Rect,
        _: Rect,
        theme: ContentTheme,
    ) {
        for pair in self.children.chunks_exact_mut(2) {
            pair[1].paint_overlays(scene, text, theme);
        }
    }
    // A child may own a nonstandard overlay; forward its original paint without
    // declaring a second input scope on the tab list itself.
    fn overlay_presented(&self) -> bool {
        true
    }
    fn focusable(&self) -> bool {
        !self.disabled
            && self.window_active
            && self
                .disabled_items
                .iter()
                .zip(&self.open_items)
                .any(|(disabled, open)| *open && !disabled)
    }
    fn interactive(&self) -> bool {
        self.focusable()
    }
    fn set_focus(&mut self, focused: bool, visible: bool) {
        if focused {
            if let Some(index) = self.view.close_focused_index()
                && self.may_close(index)
            {
                self.view.focus_close(index, visible);
                return;
            }
            let index = self.view.focused_index().unwrap_or(self.selected());
            let index = if !self.disabled_items.get(index).copied().unwrap_or(true)
                && self.is_tab_open(index)
            {
                Some(index)
            } else {
                self.disabled_items
                    .iter()
                    .zip(&self.open_items)
                    .position(|(disabled, open)| *open && !disabled)
            };
            if let Some(index) = index
                && self.may_select(index)
            {
                self.view.focus(index, visible);
                self.sync_panels();
            }
        } else {
            self.view.clear_focus();
        }
    }
    fn semantics(&self) -> ContentSemantics {
        let mut semantics = ContentSemantics::new(ContentRole::TabList, "Tabs");
        semantics.disabled = self.disabled || !self.window_active;
        semantics
    }
    fn semantic_frame(&self, frame: Rect) -> Rect {
        Rect::new(
            frame.min_x(),
            frame.min_y(),
            frame.size.width,
            self.header_height,
        )
    }
    fn semantic_parts(&self) -> Vec<SemanticPart> {
        let mut parts: Vec<_> = self
            .view
            .placement()
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                let frame = item.visible.filter(|f| !f.is_empty())?;
                let mut semantics = ContentSemantics::new(ContentRole::Tab, self.names.get(index)?);
                semantics.disabled =
                    self.disabled || !self.window_active || self.disabled_items[index];
                semantics.selected = self.selected() == index;
                Some(SemanticPart {
                    index,
                    frame,
                    focused: self.view.focused_index() == Some(index),
                    semantics,
                })
            })
            .collect();
        for (index, layout) in self.view.placement().close_buttons.iter().enumerate() {
            let Some(frame) = layout
                .and_then(|layout| layout.visible)
                .filter(|frame| !frame.is_empty())
            else {
                continue;
            };
            let mut semantics =
                ContentSemantics::new(ContentRole::Button, format!("Close {}", self.names[index]));
            semantics.disabled = !self.may_close(index);
            parts.push(SemanticPart {
                index: self.names.len() + index,
                frame,
                focused: self.view.close_focused_index() == Some(index),
                semantics,
            });
        }
        parts
    }
    fn semantic_part_parent(&self, part: usize) -> Option<usize> {
        part.checked_sub(self.names.len()).filter(|index| {
            self.closable_items.get(*index).copied().unwrap_or(false) && self.is_tab_open(*index)
        })
    }
    fn semantic_part_is_auxiliary_action(&self, part: usize) -> bool {
        self.semantic_part_parent(part).is_some()
    }
    fn semantic_part_preserves_activation_focus(&self, part: usize) -> bool {
        self.semantic_part_parent(part).is_some()
    }
    fn accessibility_action(
        &mut self,
        part: Option<usize>,
        action: &AccessibilityAction,
    ) -> ContentResponse {
        self.last_selection = None;
        if let Some(index) = part.and_then(|part| part.checked_sub(self.names.len())) {
            if !self.may_close(index)
                || !self
                    .view
                    .placement()
                    .close_buttons
                    .get(index)
                    .is_some_and(|layout| {
                        layout.is_some_and(|layout| {
                            layout.visible.is_some_and(|frame| !frame.is_empty())
                        })
                    })
            {
                return ContentResponse::default();
            }
            return match action {
                AccessibilityAction::Press => self.close_snapshot(index),
                AccessibilityAction::Focus => {
                    self.view.focus_close(index, true);
                    ContentResponse::consumed(true)
                }
                _ => ContentResponse::default(),
            };
        }
        let Some(index) = part.filter(|index| {
            self.view
                .placement()
                .items
                .get(*index)
                .is_some_and(|item| item.visible.is_some_and(|f| !f.is_empty()))
        }) else {
            return ContentResponse::default();
        };
        if !self.may_select(index) {
            return ContentResponse::default();
        }
        match action {
            AccessibilityAction::Press => {
                self.view.focus(index, false);
                self.snapshot(Some(index))
            }
            AccessibilityAction::Focus => {
                self.view.focus(index, true);
                self.sync_panels();
                ContentResponse::consumed(true)
            }
            _ => ContentResponse::default(),
        }
    }
    fn pointer_regions(&self, _: Rect, _: Rect) -> Vec<Rect> {
        if !self.focusable() {
            return Vec::new();
        }
        self.view
            .placement()
            .items
            .iter()
            .enumerate()
            .filter(|(i, _)| !self.disabled_items[*i])
            .filter_map(|(_, item)| item.visible)
            .collect()
    }
    fn action_payload(&self, kind: ContentActionKind) -> Option<ContentActionPayload> {
        (kind == ContentActionKind::Activate)
            .then(|| self.last_selection.clone())
            .flatten()
    }
    fn event(&mut self, event: &ContentEvent) -> ContentResponse {
        self.last_selection = None;
        match event {
            ContentEvent::PointerMove(point) => {
                self.view.pointer_move_at(*point);
                ContentResponse {
                    changed: true,
                    ..Default::default()
                }
            }
            ContentEvent::PointerDown(point) => {
                if let Some(index) = self.view.close_target_at(*point) {
                    if !self.may_close(index) {
                        self.view.cancel();
                        return ContentResponse::consumed(false);
                    }
                    let pressed = self.view.pointer_down_at(*point).is_some();
                    return ContentResponse {
                        consumed: pressed,
                        changed: pressed,
                        capture_pointer: pressed,
                        ..Default::default()
                    };
                }
                if self
                    .view
                    .placement()
                    .items
                    .iter()
                    .position(|item| item.hit_test(*point))
                    .is_some_and(|i| !self.may_select(i))
                {
                    return ContentResponse::consumed(false);
                }
                let pressed = self.view.pointer_down_at(*point).is_some();
                ContentResponse {
                    consumed: pressed,
                    changed: pressed,
                    capture_pointer: pressed,
                    ..Default::default()
                }
            }
            ContentEvent::PointerUp(point) => {
                if let Some(index) = self.view.close_press_index() {
                    if !self.may_close(index) {
                        self.view.cancel();
                        return ContentResponse::consumed(false);
                    }
                    self.view.pointer_up_at(*point);
                    return self.snapshot(None);
                }
                if self
                    .view
                    .placement()
                    .items
                    .iter()
                    .position(|item| item.hit_test(*point))
                    .is_some_and(|i| !self.may_select(i))
                {
                    self.view.cancel();
                    return ContentResponse::consumed(false);
                }
                let index = self.view.pointer_up_at(*point);
                self.snapshot(index)
            }
            ContentEvent::Key { key, down } => {
                if let Some(index) = self.view.close_focused_index()
                    && !self.may_close(index)
                {
                    self.view.cancel();
                    return ContentResponse::consumed(false);
                }
                if self
                    .children
                    .get(self.selected() * 2 + 1)
                    .is_some_and(Self::subtree_composing)
                    && matches!(
                        key,
                        ControlKey::Left | ControlKey::Right | ControlKey::Home | ControlKey::End
                    )
                {
                    return ContentResponse::consumed(false);
                }
                if matches!(key, ControlKey::Enter | ControlKey::Space)
                    && self
                        .view
                        .focused_index()
                        .is_some_and(|index| !self.may_select(index))
                {
                    self.view.cancel();
                    return ContentResponse::consumed(false);
                }
                let index = self.view.key(*key, *down);
                self.snapshot(index)
            }
            ContentEvent::Cancel => {
                self.view.cancel();
                ContentResponse::default()
            }
            _ => ContentResponse::default(),
        }
    }
}

#[cfg(test)]
mod tab_layout_tests {
    use super::*;

    #[test]
    fn tabs_separates_header_strip_and_panel_with_regular_gap() {
        struct Text;
        impl ButtonTextRenderer for Text {
            fn measure(&mut self, value: &str, role: proposal::TextRole, width: f32) -> Size {
                Size::new(
                    (value.chars().count() as f32 * 8.).min(width),
                    role.style().line_height,
                )
            }
            fn draw(
                &mut self,
                _: &mut Scene,
                _: &str,
                _: proposal::TextRole,
                _: Rect,
                _: crate::ButtonTextAlign,
                _: Rgba,
            ) {
            }
        }
        let mut tabs = TabsContent::new(
            vec![
                TabItem::new(
                    Content::new(ComponentId(101), TextContent::new("One")),
                    Content::new(ComponentId(102), TextContent::new("Panel one")),
                ),
                TabItem::new(
                    Content::new(ComponentId(103), TextContent::new("Two")),
                    Content::new(ComponentId(104), TextContent::new("Panel two")),
                ),
            ],
            0,
        );
        let mut text = Text;
        let measured = tabs.measure(&mut text, Size::new(320., 400.)).size;
        let header_h = tabs.header_height;
        assert!(
            measured.height >= header_h + tekes_ui_tokens::Spacing::Regular.value(),
            "measured={measured:?}, header_h={header_h}"
        );
        tabs.arrange(
            &mut text,
            Rect::new(0., 0., 320., measured.height),
            Rect::new(0., 0., 320., measured.height),
        );
        let panel_frame = tabs.children[1].frame();
        assert!(
            ((panel_frame.min_y() - header_h) - tekes_ui_tokens::Spacing::Regular.value()).abs()
                <= 0.01,
            "panel_frame={panel_frame:?}, header_h={header_h}"
        );
    }

    #[test]
    fn navigation_leading_icon_slot_locks_title_to_text_axis() {
        let m = NavigationMetrics::current();
        assert_eq!(
            m.leading_axis() + m.leading_icon_slot_width(),
            m.text_axis()
        );
        let (inset, gap) = m.leading_icon_slot_insets();
        assert_eq!(m.leading_axis() + inset + m.icon_size + gap, m.text_axis());
        assert!((m.text_axis() - 40.0).abs() < 0.01);
        assert!((m.leading_axis() + inset + m.icon_size * 0.5 - 28.0).abs() < 0.01);
    }
}
