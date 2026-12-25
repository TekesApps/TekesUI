//! A single keyboard focus group with an accessible part per visible choice.
//! Button owns chrome, sizing, focus, hover, press and release. The flow owns
//! wrapping and the selection contract, which a linear RadioGroup cannot express.
use super::*;
use tekes_ui_controls::ControlKey;

#[derive(Debug)]
struct Chip {
    button: Button,
    label: String,
    value: String,
    token: usize,
    frame: Rect,
    hit: Option<Rect>,
    shown: bool,
}

impl Chip {
    fn new(label: &str, value: &str) -> Self {
        let name = if label.trim().is_empty() {
            value
        } else {
            label
        };
        Self {
            button: Button::new(name)
                .with_variant(ButtonVariant::Secondary)
                .with_circular(true),
            label: name.to_owned(),
            value: value.to_owned(),
            token: alloc_internal_id().0 as usize,
            frame: Rect::default(),
            hit: None,
            shown: true,
        }
    }

    fn select(&mut self, selected: bool) {
        if self.button.is_selected() != selected {
            self.button.set_selected(selected);
            self.button.set_label(if selected {
                format!("✓ {}", self.label)
            } else {
                self.label.clone()
            });
        }
    }

    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> Size {
        // Reserve the check mark even when unselected so activation never
        // moves the next chip to a different line under the pointer.
        if self.button.is_selected() {
            return self.button.measure(text, available).size;
        }
        self.button.set_label(format!("✓ {}", self.label));
        let size = self.button.measure(text, available).size;
        self.button.set_label(&self.label);
        size
    }
}

#[derive(Debug)]
pub(super) struct ChipFlow {
    label: String,
    multiple: bool,
    items: Vec<Chip>,
    cursor: Option<usize>,
    focused: bool,
    show_focus: bool,
    pressed: Option<usize>,
}

impl ChipFlow {
    pub(super) fn new(
        label: &str,
        multiple: bool,
        options: &[(String, String)],
        selected: &[String],
    ) -> Self {
        let mut flow = Self {
            label: label.to_owned(),
            multiple,
            items: Vec::new(),
            cursor: None,
            focused: false,
            show_focus: false,
            pressed: None,
        };
        flow.replace_options(options, "", selected);
        flow
    }

    pub(super) fn replace_options(
        &mut self,
        options: &[(String, String)],
        query: &str,
        selected: &[String],
    ) {
        let previous = self.cursor.map(|i| self.items[i].value.clone());
        self.pressed = None;
        self.items = options
            .iter()
            .map(|(label, value)| Chip::new(label, value))
            .collect();
        self.cursor =
            previous.and_then(|value| self.items.iter().position(|item| item.value == value));
        self.apply_selected(selected);
        self.filter(query);
    }

    pub(super) fn apply_selected(&mut self, selected: &[String]) {
        let values: BTreeSet<&str> = selected.iter().map(String::as_str).collect();
        let mut found = false;
        for item in &mut self.items {
            let checked = if self.multiple {
                values.contains(item.value.as_str())
            } else {
                !found && selected.first() == Some(&item.value)
            };
            item.select(checked);
            found |= checked;
        }
    }

    pub(super) fn selected_values(&self) -> Vec<DynamicValue> {
        let mut seen = BTreeSet::new();
        self.items
            .iter()
            .filter(|c| c.button.is_selected() && seen.insert(&c.value))
            .map(|c| DynamicValue::String(c.value.clone()))
            .collect()
    }

    pub(super) fn filter(&mut self, query: &str) {
        for item in &mut self.items {
            item.shown = query.is_empty() || item.label.to_lowercase().contains(query);
            if !item.shown {
                item.hit = None;
                item.button.cancel();
            }
        }
        self.pressed = self.pressed.filter(|&i| self.items[i].shown);
        self.cursor = self
            .cursor
            .filter(|&i| self.items[i].shown)
            .or_else(|| {
                self.items
                    .iter()
                    .position(|c| c.shown && c.button.is_selected())
            })
            .or_else(|| self.items.iter().position(|c| c.shown));
        self.sync_focus();
    }

    fn sync_focus(&mut self) {
        for (i, item) in self.items.iter_mut().enumerate() {
            let focused = self.focused && self.cursor == Some(i);
            if item.button.is_focused() != focused
                || (focused && item.button.focus_visible() != self.show_focus)
            {
                item.button.set_focus(focused, self.show_focus);
            }
        }
    }

    fn activate(&mut self, index: usize) {
        if self.multiple {
            let value = self.items[index].value.clone();
            let selected = !self.items[index].button.is_selected();
            for item in &mut self.items {
                if item.value == value {
                    item.select(selected);
                }
            }
        } else {
            for (i, item) in self.items.iter_mut().enumerate() {
                item.select(i == index);
            }
        }
    }

    fn layout(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
        available: Size,
        placement: Option<(Rect, Rect)>,
    ) -> f32 {
        let gap = Spacing::Regular.value();
        let mut x = 0.0;
        let mut y = 0.0;
        let mut line_height = 0.0_f32;
        for item in self.items.iter_mut().filter(|item| item.shown) {
            let size = item.measure(text, available);
            if x > 0. && x + size.width > available.width {
                y += line_height + gap;
                line_height = 0.;
                x = 0.;
            }
            if let Some((frame, clip)) = placement {
                item.frame = Rect::new(
                    frame.min_x() + x,
                    frame.min_y() + y,
                    size.width,
                    size.height,
                );
                item.hit = item
                    .frame
                    .intersection(&frame)
                    .and_then(|r| r.intersection(&clip))
                    .filter(|r| !r.is_empty());
                item.button.arrange(text, item.frame, clip);
            }
            x += size.width + gap;
            line_height = line_height.max(size.height);
        }
        y + line_height
    }

    fn navigate(&mut self, key: ControlKey) -> ContentResponse {
        let Some(current) = self.cursor else {
            return ContentResponse::default();
        };
        let visible = |c: &Chip| c.hit.is_some();
        let next = match key {
            ControlKey::Home => self.items.iter().position(visible),
            ControlKey::End => self.items.iter().rposition(visible),
            ControlKey::Left | ControlKey::Up => self.items[..current].iter().rposition(visible),
            ControlKey::Right | ControlKey::Down => self.items[current + 1..]
                .iter()
                .position(visible)
                .map(|i| i + current + 1),
            _ => return ContentResponse::default(),
        };
        if let Some(index) = next {
            self.cursor = Some(index);
            self.show_focus = true;
            self.sync_focus();
            if !self.multiple {
                self.activate(index);
            }
        }
        ContentResponse::consumed(next.is_some())
    }
}

impl Component for ChipFlow {
    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Local
    }
    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        MeasuredChild::new(Size::new(
            available.width,
            self.layout(text, available, None),
        ))
    }
    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        self.layout(text, frame.size, Some((frame, clip)));
    }
    fn paint(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        _frame: Rect,
        clip: Rect,
        theme: ContentTheme,
    ) {
        for item in self.items.iter_mut().filter(|c| c.hit.is_some()) {
            item.button.paint(scene, text, item.frame, clip, theme);
        }
    }
    fn rectangular_input_geometry(&self) -> bool {
        true
    }
    fn set_clip_region(&mut self, region: Option<tekes_ui_scene::ClipRegion>) {
        for item in &mut self.items {
            item.button.set_clip_region(region.clone());
        }
    }
    fn focusable(&self) -> bool {
        self.cursor.is_some()
    }
    fn set_focus(&mut self, focused: bool, visible: bool) {
        self.focused = focused;
        self.show_focus = visible;
        if !focused {
            self.pressed = None;
        }
        self.sync_focus();
    }
    fn pointer_regions(&self, _frame: Rect, _clip: Rect) -> Vec<Rect> {
        self.items.iter().filter_map(|c| c.hit).collect()
    }
    fn event(&mut self, event: &ContentEvent) -> ContentResponse {
        let index = match event {
            ContentEvent::PointerDown(p) => {
                let Some(i) = self
                    .items
                    .iter()
                    .position(|c| c.hit.is_some_and(|r| r.contains(*p)))
                else {
                    return ContentResponse::default();
                };
                self.cursor = Some(i);
                self.show_focus = false;
                self.sync_focus();
                self.pressed = Some(i);
                Some(i)
            }
            ContentEvent::PointerUp(_) => self.pressed.take(),
            ContentEvent::PointerMove(_) | ContentEvent::Cancel => {
                if matches!(event, ContentEvent::Cancel) {
                    self.pressed = None;
                }
                let mut result = ContentResponse::default();
                for item in self.items.iter_mut().filter(|c| c.shown) {
                    result.changed |= item.button.event(event).changed;
                }
                return result;
            }
            ContentEvent::Key {
                key:
                    key @ (ControlKey::Left
                    | ControlKey::Right
                    | ControlKey::Up
                    | ControlKey::Down
                    | ControlKey::Home
                    | ControlKey::End),
                down: true,
            } => return self.navigate(*key),
            ContentEvent::Key { .. } | ContentEvent::TextCommand(_) => self.cursor,
            _ => None,
        };
        let Some(i) = index else {
            return ContentResponse::default();
        };
        let mut response = self.items[i].button.event(event);
        if response.activated {
            self.activate(i);
            response.changed = true;
            response.activated = false;
        }
        response
    }
    fn semantics(&self) -> ContentSemantics {
        ContentSemantics::new(
            if self.multiple {
                ContentRole::Group
            } else {
                ContentRole::RadioGroup
            },
            &self.label,
        )
    }
    fn semantic_parts(&self) -> Vec<SemanticPart> {
        self.items
            .iter()
            .enumerate()
            .filter_map(|(i, c)| {
                let frame = c.hit?;
                let mut semantics = ContentSemantics::new(
                    if self.multiple {
                        ContentRole::Checkbox
                    } else {
                        ContentRole::RadioButton
                    },
                    &c.label,
                );
                semantics.selected = c.button.is_selected();
                if self.multiple {
                    semantics.value =
                        Some(if semantics.selected { "on" } else { "off" }.to_owned());
                }
                Some(SemanticPart {
                    index: c.token,
                    frame,
                    focused: self.focused && self.cursor == Some(i),
                    semantics,
                })
            })
            .collect()
    }
    fn accessibility_focus_requested(&self) -> bool {
        true
    }
    fn accessibility_action(
        &mut self,
        part: Option<usize>,
        action: &AccessibilityAction,
    ) -> ContentResponse {
        let Some(i) = self
            .items
            .iter()
            .position(|c| Some(c.token) == part && c.hit.is_some())
        else {
            return ContentResponse::default();
        };
        if !matches!(
            action,
            AccessibilityAction::Focus | AccessibilityAction::Press
        ) {
            return ContentResponse::default();
        }
        self.cursor = Some(i);
        self.show_focus = true;
        self.sync_focus();
        if *action == AccessibilityAction::Press {
            self.activate(i);
        }
        ContentResponse::consumed(true)
    }
}

// Keep the caption mounted when validation changes while an option or search
// field is focused. An empty caption contributes neither height nor semantics.
#[derive(Debug)]
pub(super) struct ValidationCaption(pub(super) TextContent);
impl Component for ValidationCaption {
    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Local
    }
    fn active(&self) -> bool {
        !self.0.text().is_empty()
    }
    fn semantic_hidden(&self) -> bool {
        !self.active()
    }
    fn semantics(&self) -> ContentSemantics {
        self.0.semantics()
    }
    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        if self.active() {
            self.0.measure(text, available)
        } else {
            MeasuredChild::new(Size::default())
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
        self.0.paint(scene, text, frame, clip, theme);
    }
}
