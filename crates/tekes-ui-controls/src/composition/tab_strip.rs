//! Header-only Tabs adapter. The host owns destination content and commits intents.
use super::*;
use crate::ButtonSize;
use crate::layout_view::TabsView;

/// Maximum natural title width; close chrome and control insets are additional.
pub const TAB_TITLE_MAX_WIDTH: f32 = 160.;
/// Minimum compressed title width for inactive tabs before horizontal scroll overflow.
pub const TAB_INACTIVE_MIN_TITLE_WIDTH: f32 = 48.;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabStripIntent {
    pub key: ComponentId,
    pub close: bool,
}
#[derive(Debug)]
pub struct TabStripItem {
    pub label: Content,
    pub name: String,
    pub closable: bool,
}
#[derive(Debug)]
pub struct TabStripContent {
    children: Vec<Content>,
    names: Vec<String>,
    closable: Vec<bool>,
    view: TabsView,
    sizes: Vec<Size>,
    lanes: Vec<f32>,
    height: f32,
    toolbar: bool,
    compact: bool,
    gap: f32,
    intent: Option<TabStripIntent>,
    title_max_width: f32,
    compression_budget: Option<f32>,
}
impl TabStripContent {
    pub fn with_compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }
    pub fn set_compact(&mut self, compact: bool) {
        self.compact = compact;
    }
    pub fn compact(&self) -> bool {
        self.compact
    }
    pub fn with_title_max_width(mut self, width: f32) -> Self {
        self.set_title_max_width(width);
        self
    }
    pub fn set_title_max_width(&mut self, width: f32) {
        self.title_max_width = if width.is_finite() && width >= 0. {
            width
        } else {
            TAB_TITLE_MAX_WIDTH
        };
    }
    pub fn title_max_width(&self) -> f32 {
        self.title_max_width
    }
    /// Optional total strip width budget used to gracefully compress inactive
    /// tab titles (with ellipsis) before resorting to horizontal scroll clipping.
    pub fn with_compression_budget(mut self, budget: Option<f32>) -> Self {
        self.set_compression_budget(budget);
        self
    }
    pub fn set_compression_budget(&mut self, budget: Option<f32>) {
        self.compression_budget = budget.filter(|width| width.is_finite() && *width >= 0.);
    }
    pub fn compression_budget(&self) -> Option<f32> {
        self.compression_budget
    }
    pub fn new(items: Vec<TabStripItem>, selected: usize) -> Self {
        let mut view = TabsView::new(items.len());
        let mut children = Vec::new();
        let mut names = Vec::new();
        let mut closable = Vec::new();
        for (index, mut item) in items.into_iter().enumerate() {
            view.set_closable(index, item.closable);
            item.label.suppress_semantics();
            item.label.toolbar_label_layouts();
            children.push(item.label);
            names.push(item.name);
            closable.push(item.closable);
        }
        view.select(selected);
        Self {
            children,
            names,
            closable,
            view,
            sizes: vec![],
            lanes: vec![],
            height: 0.,
            toolbar: false,
            compact: false,
            gap: 0.,
            intent: None,
            title_max_width: TAB_TITLE_MAX_WIDTH,
            compression_budget: None,
        }
    }
    /// Use the shared Toolbar row and outer-spacing contract.
    /// ToolbarHost also propagates this presentation through mounted content.
    pub fn set_toolbar_presentation(&mut self, toolbar: bool) {
        self.toolbar = toolbar;
        self.view.set_toolbar_presentation(toolbar);
    }
    pub fn select(&mut self, index: usize) {
        self.view.select(index);
    }
    pub fn selected(&self) -> usize {
        self.view.selected()
    }
    /// Document-local target, usable by an enclosing horizontal viewport.
    pub fn selected_rect(&self) -> Rect {
        let index = self.selected();
        Rect::new(
            self.lanes.iter().take(index).sum(),
            0.,
            (self.lanes.get(index).copied().unwrap_or(0.) - self.gap).max(0.),
            self.height,
        )
    }
    fn measure_labels(&mut self, text: &mut dyn ButtonTextRenderer) {
        let gap = if self.toolbar {
            crate::toolbar::tab_geometry(text).0
        } else {
            TabsView::lane_gap()
        };
        self.gap = gap;
        let mut sizes: Vec<Size> = self
            .children
            .iter_mut()
            .map(|child| {
                child
                    .measure_intrinsic(text, Size::new(self.title_max_width, 1e8))
                    .size
            })
            .collect();
        let close = TabsView::close_width_for(text, self.toolbar)
            + TabsView::close_gap_for(text, self.toolbar);
        let lane_for = |text: &mut dyn ButtonTextRenderer, size: Size, closable: bool| {
            crate::ButtonModel::measure_content(
                text,
                size,
                f32::MAX,
                ButtonSize::Body,
                proposal::TextRole::UiBody,
            )
            .width
                + gap
                + if closable { close } else { 0. }
        };
        let mut lanes: Vec<f32> = sizes
            .iter()
            .zip(&self.closable)
            .map(|(size, closable)| lane_for(text, *size, *closable))
            .collect();
        if let Some(budget) = self.compression_budget
            && !lanes.is_empty()
        {
            let total = lanes.iter().sum::<f32>() - gap;
            let excess = total - budget;
            if excess > 0. {
                let selected = self.view.selected();
                let body = proposal::TextRole::UiBody;
                let scale = (text.resolved_font_size(body) / body.style().size).max(0.5);
                let min_title = TAB_INACTIVE_MIN_TITLE_WIDTH * scale;
                let slacks: Vec<f32> = sizes
                    .iter()
                    .enumerate()
                    .map(|(index, size)| {
                        if index == selected {
                            0.
                        } else {
                            let floor = size.width.min(min_title);
                            (size.width - floor).max(0.)
                        }
                    })
                    .collect();
                let total_slack: f32 = slacks.iter().sum();
                if total_slack > 0. {
                    let ratio = (excess / total_slack).min(1.);
                    for (index, slack) in slacks.into_iter().enumerate() {
                        if slack > 0. {
                            sizes[index].width = (sizes[index].width - slack * ratio).max(0.);
                            lanes[index] = lane_for(text, sizes[index], self.closable[index]);
                        }
                    }
                }
            }
        }
        self.sizes = sizes;
        self.lanes = lanes;
        self.height = if self.toolbar {
            crate::toolbar::tab_geometry(text).1
        } else {
            TabsView::content_height(text, &self.sizes, &self.lanes, self.compact)
        };
    }
    fn snapshot(&mut self, selected: Option<usize>) -> ContentResponse {
        let close = self.view.take_close_request();
        self.intent = close.or(selected).map(|index| TabStripIntent {
            key: self.children[index].id(),
            close: close.is_some(),
        });
        ContentResponse {
            consumed: self.intent.is_some(),
            changed: self.intent.is_some(),
            activated: self.intent.is_some(),
            ..Default::default()
        }
    }
}
impl Component for TabStripContent {
    fn rectangular_input_geometry(&self) -> bool {
        !self.view.placement().items.is_empty()
    }

    fn requires_icon_services(&self) -> bool {
        self.closable.iter().any(|v| *v)
    }
    fn icon_error(&self) -> Option<IconRenderError> {
        self.view.close_icon_error()
    }
    fn validate(&self) -> Result<(), CompositionError> {
        for (child, name) in self.children.iter().zip(&self.names) {
            if name.trim().is_empty() {
                return Err(CompositionError::EmptyAccessibleName);
            }
            super::navigation::validate_display_slot(child)?;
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
    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, _: Size) -> MeasuredChild {
        self.measure_labels(text);
        let trailing_gap = if !self.lanes.is_empty() { self.gap } else { 0. };
        MeasuredChild::new(Size::new(
            self.lanes.iter().sum::<f32>() - trailing_gap,
            self.height,
        ))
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
            frame,
            Some(clip),
            theme.palette,
            proposal::TextRole::UiBody,
            self.compact,
        );
        for (index, child) in self.children.iter_mut().enumerate() {
            if let Some(item) = layout.items.get(index) {
                child.arrange(text, item.content, item.visible.unwrap_or_default());
                let mut label_theme = theme;
                if let Some((foreground, icon)) = self.view.content_theme(index, theme.palette) {
                    label_theme.foreground = Some(foreground);
                    label_theme.icon_foreground = Some(icon);
                }
                child.paint(scene, text, label_theme);
            }
        }
    }
    fn focusable(&self) -> bool {
        !self.children.is_empty()
    }
    fn interactive(&self) -> bool {
        self.focusable()
    }
    fn set_focus(&mut self, focused: bool, visible: bool) {
        if focused {
            // PointerDown already focused the pressed title without selecting
            // it. Restoring the old selected (possibly offscreen) tab here
            // makes the next paint clear focus and cancel the live press.
            if self.view.pointer_press_index().is_some() {
                return;
            }
            if let Some(index) = self.view.close_focused_index() {
                self.view.focus_close(index, visible);
            } else {
                self.view.focus(self.selected(), visible);
            }
        } else {
            self.view.clear_focus();
        }
    }
    fn set_focus_from_traversal(&mut self, reverse: bool) {
        let selected = self.selected();
        if !reverse || !self.view.focus_close(selected, true) {
            self.view.focus(selected, true);
        }
    }
    fn focus_boundary(&mut self, reverse: bool) -> ContentResponse {
        let changed = if reverse {
            self.view
                .close_focused_index()
                .is_some_and(|index| self.view.focus(index, true))
        } else {
            self.view
                .focused_index()
                .is_some_and(|index| self.view.focus_close(index, true))
        };
        ContentResponse {
            consumed: changed,
            changed,
            ..Default::default()
        }
    }
    fn semantics(&self) -> ContentSemantics {
        ContentSemantics::new(ContentRole::TabList, "Tabs")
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
                let mut semantics = ContentSemantics::new(ContentRole::Tab, &self.names[index]);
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
            if let Some(frame) = layout
                .and_then(|layout| layout.visible)
                .filter(|frame| !frame.is_empty())
            {
                parts.push(SemanticPart {
                    index: self.names.len() + index,
                    frame,
                    focused: self.view.close_focused_index() == Some(index),
                    semantics: ContentSemantics::new(
                        ContentRole::Button,
                        format!("Close {}", self.names[index]),
                    ),
                });
            }
        }
        parts
    }
    fn semantic_part_parent(&self, part: usize) -> Option<usize> {
        part.checked_sub(self.names.len())
            .filter(|index| self.closable.get(*index).copied().unwrap_or(false))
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
        self.intent = None;
        let Some(part) = part.filter(|part| self.semantic_parts().iter().any(|p| p.index == *part))
        else {
            return ContentResponse::default();
        };
        if let Some(index) = self.semantic_part_parent(part) {
            return match action {
                AccessibilityAction::Press => {
                    self.intent = Some(TabStripIntent {
                        key: self.children[index].id(),
                        close: true,
                    });
                    ContentResponse {
                        consumed: true,
                        changed: true,
                        activated: true,
                        ..Default::default()
                    }
                }
                AccessibilityAction::Focus => {
                    self.view.focus_close(index, true);
                    ContentResponse::consumed(true)
                }
                _ => ContentResponse::default(),
            };
        }
        match action {
            AccessibilityAction::Press => {
                self.view.focus(part, false);
                self.snapshot(Some(part))
            }
            AccessibilityAction::Focus => {
                self.view.focus(part, true);
                self.snapshot(Some(part))
            }
            _ => ContentResponse::default(),
        }
    }
    fn pointer_regions(&self, _: Rect, _: Rect) -> Vec<Rect> {
        self.view
            .placement()
            .items
            .iter()
            .filter_map(|item| item.visible)
            .collect()
    }
    fn action_payload(&self, kind: ContentActionKind) -> Option<ContentActionPayload> {
        (kind == ContentActionKind::Activate)
            .then(|| self.intent.clone().map(ContentActionPayload::TabStrip))
            .flatten()
    }
    fn event(&mut self, event: &ContentEvent) -> ContentResponse {
        self.intent = None;
        match event {
            ContentEvent::PointerMove(point) => {
                self.view.pointer_move_at(*point);
                ContentResponse {
                    changed: true,
                    ..Default::default()
                }
            }
            ContentEvent::PointerDown(point) => {
                let pressed = self.view.pointer_down_at(*point).is_some();
                ContentResponse {
                    consumed: pressed,
                    changed: pressed,
                    capture_pointer: pressed,
                    ..Default::default()
                }
            }
            ContentEvent::PointerUp(point) => {
                let selected = self.view.pointer_up_at(*point);
                self.snapshot(selected)
            }
            ContentEvent::Key { key, down } => {
                let selected = self.view.key(*key, *down);
                let mut response = self.snapshot(selected);
                if matches!(key, ControlKey::Space | ControlKey::Enter)
                    && (self.view.focused_index().is_some()
                        || self.view.close_focused_index().is_some())
                {
                    response.consumed = true;
                    response.changed = true;
                }
                response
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
mod tests {
    use super::*;
    use crate::{
        ButtonTextAlign,
        extended::{Disclosure, SegmentedControl},
        layout_view::{DisclosureView, SegmentedControlView},
    };
    use tekes_ui_tokens::{Rgba, Theme};

    struct TestText {
        draws: Vec<ButtonTextAlign>,
    }
    impl TestText {
        fn new() -> Self {
            Self { draws: Vec::new() }
        }
    }
    impl ButtonTextRenderer for TestText {
        fn measure(&mut self, s: &str, role: proposal::TextRole, max_width: f32) -> Size {
            Size::new(
                (s.chars().count() as f32 * 7.).min(max_width.max(0.)),
                role.style().line_height,
            )
        }
        fn draw(
            &mut self,
            _: &mut Scene,
            _: &str,
            _: proposal::TextRole,
            _: Rect,
            align: ButtonTextAlign,
            _: Rgba,
        ) {
            self.draws.push(align);
        }
    }

    #[test]
    fn tab_strip_compact_heights_disclosure_parity_and_segmented_centering() {
        let mut text = TestText::new();
        let make_strip = |compact: bool| {
            TabStripContent::new(
                vec![
                    TabStripItem {
                        label: Content::new(ComponentId(1), TextContent::new("One")),
                        name: "One".into(),
                        closable: false,
                    },
                    TabStripItem {
                        label: Content::new(ComponentId(2), TextContent::new("Two")),
                        name: "Two".into(),
                        closable: false,
                    },
                ],
                0,
            )
            .with_compact(compact)
        };
        let mut normal = make_strip(false);
        let mut compact = make_strip(true);
        let n_size = normal.measure(&mut text, Size::new(400., 100.)).size;
        let c_size = compact.measure(&mut text, Size::new(400., 100.)).size;
        assert_eq!(n_size.height, 32.0);
        assert_eq!(c_size.height, 28.0);
        assert_eq!(n_size.width, normal.lanes.iter().sum::<f32>() - 6.0);

        let insets = DisclosureView::content_insets(&mut text);
        assert_eq!(insets.icon_side, 16.0);
        assert_eq!(insets.icon_gap, 6.0);
        assert_eq!(insets.row_height, 28.0);
        let mut d_view = DisclosureView::default();
        let d_model = Disclosure::default();
        let d_layout = d_view.render(
            &mut Scene::new(),
            &mut text,
            &d_model,
            "Section",
            Rect::new(0., 0., 200., 0.),
            None,
            Theme::LIGHT.into(),
            proposal::TextRole::UiBody,
        );
        assert_eq!(d_layout.frame.size.height, 28.0);

        let mut seg_view = SegmentedControlView::new(2);
        let mut seg_model = SegmentedControl::new(2);
        text.draws.clear();
        seg_view.render(
            &mut Scene::new(),
            &mut text,
            &mut seg_model,
            &["First", "Second"],
            Rect::new(0., 0., 200., 32.),
            None,
            Theme::LIGHT.into(),
            proposal::TextRole::UiBody,
            false,
        );
        assert_eq!(
            text.draws,
            vec![ButtonTextAlign::Center, ButtonTextAlign::Center]
        );
    }
}
