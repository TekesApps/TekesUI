//! Compatibility adapter for the original string-backed single-selection list.
use super::*;

/// Composition adapter for the production single-selection List and ListView.
/// All selection ink and interaction remain owned by the standard control.
#[derive(Debug)]
pub struct SelectableListContent {
    pub model: crate::extended::List,
    pub view: crate::collections_view::ListView,
    pub labels: Vec<String>,
    pub name: String,
}
impl SelectableListContent {
    pub fn new(name: impl Into<String>, labels: Vec<String>) -> Self {
        Self {
            model: crate::extended::List::new(labels.len()),
            view: crate::collections_view::ListView::new(),
            labels,
            name: name.into(),
        }
    }
    pub fn with_compact(mut self, compact: bool) -> Self {
        self.view.set_compact(compact);
        self
    }
    pub fn set_compact(&mut self, compact: bool) {
        self.view.set_compact(compact);
    }
    pub fn compact(&self) -> bool {
        self.view.compact()
    }
}
impl Component for SelectableListContent {
    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Local
    }

    // Interaction ownership is independent of the current empty state.
    fn interactive(&self) -> bool {
        true
    }
    fn rectangular_input_geometry(&self) -> bool {
        true
    }
    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        MeasuredChild::new(self.view.measure_rows(
            &mut TextAdapter(text),
            &self.labels,
            available.width,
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
        self.view.render(
            scene,
            &mut TextAdapter(text),
            &self.model,
            &self.labels,
            frame,
            Some(clip),
            theme.palette,
        );
    }
    fn focusable(&self) -> bool {
        self.model.count > 0
    }
    fn set_focus(&mut self, focused: bool, visible: bool) {
        self.view.legacy_focus_requested = false;
        if focused {
            let target = self
                .view
                .legacy_focused_row
                .filter(|&i| i < self.model.count)
                .or(self.model.selected)
                .unwrap_or(0);
            self.view.focus(target, visible);
            self.view.legacy_focused_row = (target < self.model.count).then_some(target);
        } else {
            self.view.blur();
            self.view.legacy_focused_row = None;
        }
    }
    fn accessibility_focus_requested(&self) -> bool {
        self.view.legacy_focus_requested
    }
    fn semantics(&self) -> ContentSemantics {
        ContentSemantics::new(ContentRole::List, &self.name)
    }
    fn semantic_parts(&self) -> Vec<SemanticPart> {
        self.view
            .layout()
            .items
            .iter()
            .filter_map(|row| {
                let label = self.labels.get(row.id)?;
                let mut semantics = ContentSemantics::new(ContentRole::ListItem, label);
                semantics.selected = self.model.selected == Some(row.id);
                Some(SemanticPart {
                    index: row.id,
                    frame: row.frame,
                    focused: self.view.legacy_focused_row == Some(row.id)
                        && row.id < self.model.count,
                    semantics,
                })
            })
            .collect()
    }
    fn accessibility_action(
        &mut self,
        part: Option<usize>,
        action: &AccessibilityAction,
    ) -> ContentResponse {
        self.view.legacy_focus_requested = false;
        let Some(index) = part.filter(|&index| index < self.model.count) else {
            return ContentResponse::default();
        };
        match action {
            AccessibilityAction::Press => {
                let changed = self.model.select(index);
                self.view.focus(index, false);
                self.view.legacy_focused_row = Some(index);
                self.view.legacy_focus_requested = true;
                ContentResponse {
                    consumed: true,
                    changed,
                    activated: true,
                    ..Default::default()
                }
            }
            AccessibilityAction::Focus => {
                if !self.view.layout().items.iter().any(|row| row.id == index) {
                    return ContentResponse::default();
                }
                let changed = self.view.legacy_focused_row != Some(index);
                self.view.focus(index, true);
                self.view.legacy_focused_row = Some(index);
                self.view.legacy_focus_requested = true;
                ContentResponse::consumed(changed)
            }
            _ => ContentResponse::default(),
        }
    }
    fn event(&mut self, event: &ContentEvent) -> ContentResponse {
        self.view.legacy_focus_requested = false;
        use crate::collections_view::CollectionEvent;
        let mut response = ContentResponse::default();
        let result = match event {
            ContentEvent::PointerMove(point) => {
                response.changed = self.view.pointer_move(*point);
                return response;
            }
            ContentEvent::PointerDown(point) => {
                let result = self.view.pointer_down(*point, &mut self.model);
                if result != CollectionEvent::Ignored {
                    self.view.legacy_focused_row = self.model.selected;
                }
                response.capture_pointer = result != CollectionEvent::Ignored;
                result
            }
            ContentEvent::PointerUp(point) => self.view.pointer_up(*point, &mut self.model),
            ContentEvent::Key { key, down } => {
                let result = self.view.key(*key, *down, &mut self.model);
                if *down
                    && result != CollectionEvent::Ignored
                    && matches!(
                        key,
                        ControlKey::Up | ControlKey::Down | ControlKey::Home | ControlKey::End
                    )
                {
                    self.view.legacy_focused_row = self.model.selected;
                }
                result
            }
            ContentEvent::Cancel => {
                self.view.cancel();
                return ContentResponse::consumed(true);
            }
            _ => return response,
        };
        response.consumed = result != CollectionEvent::Ignored;
        response.changed = matches!(
            result,
            CollectionEvent::Changed | CollectionEvent::Activated(_)
        );
        response.activated = response.changed;
        response
    }
}
