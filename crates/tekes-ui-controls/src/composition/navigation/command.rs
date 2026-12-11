//! Command palette composition over the original command, text, and menu owners.
use super::*;
use crate::extended::CommandPalette;
use crate::layout_view::CommandPaletteView;

/// A command palette whose query remains an original `TextFieldContent`.
///
/// The trigger Content is decorative: the existing CommandPaletteView owns its
/// action and presentation. The query remains mounted while closed, preserving
/// its TextSurface and native text identity, but is excluded from layout input,
/// focus, painting, and semantics until the palette opens.
#[derive(Debug)]
pub struct CommandPaletteContent {
    pub model: CommandPalette,
    pub view: CommandPaletteView,
    children: Vec<Content>,
    trigger_height: f32,
    trigger_content_size: Size,
    query_size: Size,
    trigger_frame: Rect,
    query_frame: Rect,
    query_clip: Rect,
    trigger_layout: Option<crate::ButtonLayout>,
    compact: bool,
    trigger_focused: bool,
    focus_requested: bool,
    overlay_bounds: Option<Rect>,
    last_frame: Option<std::time::Duration>,
    last_selection: Option<usize>,
    fuzzy_matching: bool,
}

impl CommandPaletteContent {
    /// `trigger` is display-only content. `query` must be the original editable
    /// TextFieldContent so text services, selection, and IME keep one owner.
    pub fn new(trigger: Content, query: Content, model: CommandPalette) -> Self {
        let mut trigger = trigger;
        trigger.suppress_semantics();
        let mut query = query;
        query.set_composition_active(false);
        Self {
            model,
            view: CommandPaletteView::default(),
            children: vec![trigger, query],
            trigger_height: 0.,
            trigger_content_size: Size::default(),
            query_size: Size::default(),
            trigger_frame: Rect::default(),
            query_frame: Rect::default(),
            query_clip: Rect::default(),
            trigger_layout: None,
            compact: false,
            trigger_focused: false,
            focus_requested: false,
            overlay_bounds: None,
            last_frame: None,
            last_selection: None,
            fuzzy_matching: true,
        }
    }

    pub fn with_fuzzy_matching(mut self, enabled: bool) -> Self {
        self.fuzzy_matching = enabled;
        self
    }

    pub fn with_empty_label(mut self, label: impl Into<String>) -> Self {
        self.view.options.set_empty_label(Some(label.into()));
        self
    }

    pub fn set_empty_label(&mut self, label: Option<String>) {
        self.view.options.set_empty_label(label);
    }

    pub fn empty_label(&self) -> Option<&str> {
        self.view.options.empty_label()
    }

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

    pub fn is_open(&self) -> bool {
        self.model.combo.open
    }

    pub fn options(&self) -> &crate::layout_view::FilteredMenuView {
        &self.view.options
    }

    fn query_content(&self) -> &Content {
        &self.children[1]
    }

    fn query_text(&self) -> Option<&TextFieldContent> {
        self.children
            .get(1)
            .and_then(|child| child.component::<TextFieldContent>())
    }

    fn query_text_mut(&mut self) -> Option<&mut TextFieldContent> {
        self.children
            .get_mut(1)
            .and_then(|child| child.component_mut::<TextFieldContent>())
    }

    fn sync_model_query(&mut self) {
        let Some(field) = self.query_text() else {
            return;
        };
        let query = field.surface.input.text.clone();
        if self.model.combo.query != query {
            self.model.combo.query = query;
            if self.model.combo.open {
                self.model.combo.active = self
                    .model
                    .combo
                    .filtered_with_fuzzy(self.fuzzy_matching)
                    .first()
                    .copied();
            }
        }
    }

    fn sync_query_text(&mut self) {
        let value = self.model.combo.query.clone();
        let Some(field) = self.query_text_mut() else {
            return;
        };
        if field.surface.input.text != value {
            let len = field.surface.input.len();
            field.surface.input.insert(&value, Some(0..len));
            field.surface.clauses.clear();
            field.surface.reveal();
        }
    }

    pub fn open(&mut self) -> bool {
        if self.model.combo.disabled
            || self.model.combo.open
            || self.query_text().is_none_or(TextFieldContent::composing)
        {
            return false;
        }
        self.last_selection = None;
        self.trigger_focused = false;
        self.focus_requested = false;
        self.view.open(&mut self.model);
        self.sync_query_text();
        self.sync_child_activation();
        true
    }

    pub fn close(&mut self) -> bool {
        if !self.model.combo.open || self.query_text().is_some_and(TextFieldContent::composing) {
            return false;
        }
        self.last_selection = None;
        self.model.combo.open = false;
        self.view.options.dismiss();
        self.view.cancel_pointer_arm();
        self.sync_child_activation();
        true
    }

    fn sync_child_activation(&mut self) {
        self.children[1].set_composition_active(self.model.combo.open);
    }

    fn sync_live_state(&mut self) {
        if self.model.combo.disabled {
            self.trigger_focused = false;
            self.focus_requested = false;
            self.view.cancel(&mut self.model);
        }
        self.sync_child_activation();
    }

    fn popup_contains(&self, position: Point) -> bool {
        self.view.options.layout().is_some_and(|layout| {
            layout.popup.contains(position) && !self.query_frame.contains(position)
        })
    }

    fn query_contains(&self, position: Point) -> bool {
        self.query_frame.contains(position)
    }

    fn accept_selection(&mut self, selected: Option<usize>) -> ContentResponse {
        if let Some(index) = selected {
            self.last_selection = Some(index);
            self.sync_query_text();
            self.sync_child_activation();
            ContentResponse {
                consumed: true,
                changed: true,
                activated: true,
                ..Default::default()
            }
        } else {
            self.last_selection = None;
            self.sync_child_activation();
            ContentResponse::default()
        }
    }

    fn popup_pointer(&mut self, phase: PointerPhase, position: Point) -> ContentResponse {
        match phase {
            PointerPhase::Down if self.popup_contains(position) => {
                self.last_selection = None;
                let _ = self.view.pointer_down(position);
                ContentResponse {
                    consumed: true,
                    capture_pointer: true,
                    ..Default::default()
                }
            }
            PointerPhase::Up => {
                if self.query_text().is_some_and(TextFieldContent::composing) {
                    return ContentResponse::default();
                }
                let selected = self.view.pointer_up(position, &mut self.model);
                self.accept_selection(selected)
            }
            PointerPhase::Move | PointerPhase::Drag => {
                if self.popup_contains(position) {
                    self.view.pointer_move(position, &mut self.model);
                    ContentResponse::consumed(false)
                } else {
                    ContentResponse::default()
                }
            }
            _ => ContentResponse::default(),
        }
    }

    fn command_label(&self) -> String {
        let name = self.children[0].component.semantics().name;
        if name.trim().is_empty() {
            "Commands".into()
        } else {
            name
        }
    }

    fn render_trigger(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        theme: ContentTheme,
    ) {
        self.view
            .set_surface(theme.surface())
            .expect("validated inherited trigger Surface");
        let mut text = FrameTextAdapter(text, None, true);
        self.trigger_layout = Some(
            self.view.render_trigger_content(
                scene,
                &mut text,
                &mut self.model,
                self.trigger_content_size,
                (
                    self.trigger_frame,
                    Some(
                        self.trigger_frame
                            .intersection(&self.query_clip)
                            .unwrap_or_default(),
                    ),
                ),
                theme.palette,
            ),
        );
    }
}

impl Component for CommandPaletteContent {
    fn set_overlay_bounds(&mut self, bounds: Option<Rect>) {
        self.overlay_bounds = bounds;
    }
    fn rectangular_input_geometry(&self) -> bool {
        true
    }
    fn validate(&self) -> Result<(), CompositionError> {
        if self.children.len() != 2 {
            return Err(CompositionError::InvalidSlotCount);
        }
        validate_display_slot(&self.children[0])?;
        let Some(query) = self.children[1].component::<TextFieldContent>() else {
            return Err(CompositionError::InvalidSlotCount);
        };
        if query.surface.input.disabled || query.surface.input.read_only {
            return Err(CompositionError::InvalidSlotCount);
        }
        Ok(())
    }

    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        self.sync_live_state();
        let trigger = self.children[0].measure_intrinsic(text, available);
        self.trigger_content_size = trigger.size;
        let trigger = crate::ButtonModel::measure_content(
            text,
            trigger.size,
            available.width,
            crate::ButtonSize::Body,
            proposal::TextRole::UiBody,
        );
        self.trigger_height = trigger.height.max(0.);
        MeasuredChild::new(Size::new(
            trigger.width.min(available.width),
            self.trigger_height.min(available.height),
        ))
    }

    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        self.measure(text, frame.size);
        let trigger_height = self.trigger_height.min(frame.size.height);
        self.trigger_frame = Rect::new(
            frame.min_x(),
            frame.min_y(),
            frame.size.width,
            trigger_height,
        );
        // The query belongs to the floating menu allocation, not the narrow
        // ordinary trigger slot. Both layout and painting use MenuRuntime's
        // shared header geometry and the existing viewport placement rules.
        self.sync_model_query();
        let overlay_clip = self.overlay_bounds.unwrap_or(clip);
        let width = crate::feedback_view::MenuView::command_header_content_width(
            &mut FrameTextAdapter(text, None, true),
            overlay_clip.size.width,
        );
        self.query_size = self.children[1]
            .measure(text, Size::new(width, overlay_clip.size.height))
            .size;
        self.query_frame = self.view.header_frame(
            &mut FrameTextAdapter(text, None, true),
            &self.model,
            self.query_size,
            self.trigger_frame,
            overlay_clip,
            self.compact,
        );
        self.query_clip = clip;
        let layout = self.view.trigger_content_layout(
            text,
            &mut self.model,
            self.trigger_content_size,
            self.trigger_frame,
            clip,
        );
        self.trigger_layout = Some(layout);
        if self.model.combo.open && layout.visible.is_none_or(|r| r.is_empty()) {
            self.last_selection = None;
            self.view.cancel(&mut self.model);
            self.sync_child_activation();
        }
        self.children[0].arrange(
            text,
            layout.content,
            layout.content.intersection(&clip).unwrap_or_default(),
        );
        // Retain the overlay bounds so the floating query and its focus decoration
        // render and accept input outside narrow ScrollContent viewports.
        self.children[1].arrange(text, self.query_frame, overlay_clip);
    }

    fn paint(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        _frame: Rect,
        _clip: Rect,
        theme: ContentTheme,
    ) {
        self.render_trigger(scene, text, theme);
        let (foreground, icon_foreground) = self
            .view
            .trigger_content_ink(theme.palette, theme.surface());
        self.children[0].paint(
            scene,
            text,
            ContentTheme {
                foreground: Some(foreground),
                icon_foreground: Some(icon_foreground),
                ..theme
            },
        );
    }

    fn paint_overlay(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        theme: ContentTheme,
    ) {
        if frame.intersection(&clip).is_none_or(|r| r.is_empty()) {
            self.last_selection = None;
            self.view.cancel(&mut self.model);
            self.sync_child_activation();
            return;
        }
        if !self.model.combo.open && !self.view.options.is_presented() {
            return;
        }
        if self.model.combo.open {
            self.sync_model_query();
        }
        if let Some(context) = text.motion_context() {
            let dt = self
                .last_frame
                .replace(context.now)
                .map(|previous| context.now.saturating_sub(previous).as_secs_f32());
            self.view.options.set_reduced_motion(context.reduced_motion);
            if let Some(dt) = dt {
                self.view.options.tick(dt);
            }
        }
        let query = &mut self.children[1];
        let open = self.model.combo.open;
        let popup_theme = theme.with_surface("popover").expect("valid popup Surface");
        let mut paint_query =
            |scene: &mut Scene, text: &mut dyn ButtonTextRenderer, frame: Rect| {
                debug_assert_eq!(frame, query.frame());
                if open {
                    query.paint(scene, text, popup_theme);
                    query.paint_overlays(scene, text, popup_theme);
                } else {
                    // Retained exit belongs to this original menu Presence. The
                    // closed query stays absent from routing/AX; only fresh paint
                    // of its original field is submitted, never an active subtree.
                    let resolved = query.resolved_theme(popup_theme);
                    query
                        .component
                        .paint(scene, text, frame, query.clip, resolved);
                }
            };
        let overlay_clip = self.overlay_bounds.unwrap_or(clip);
        let _ = self.view.render_with_header(
            crate::composite::MenuRenderContext {
                scene,
                text: &mut FrameTextAdapter(text, None, true),
                anchor: self.trigger_frame,
                visible: overlay_clip,
                clip: Some(overlay_clip),
                palette: theme.palette,
                role: proposal::TextRole::UiBody,
                compact: self.compact,
            },
            &mut self.model,
            (self.query_size, &mut paint_query),
        );
        if self.view.options.needs_animation() {
            text.request_animation_frame();
        }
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

    fn requires_text_services(&self) -> bool {
        // Exit presentation still rebuilds this original field's glyphs;
        // inactivity removes input authority, not its paint capability need.
        self.overlay_presented()
            && self
                .query_text()
                .is_some_and(Component::requires_text_services)
    }

    fn paints_children(&self) -> bool {
        true
    }

    fn semantics(&self) -> ContentSemantics {
        let mut semantics = ContentSemantics::new(ContentRole::Group, self.command_label());
        semantics.disabled = self.model.combo.disabled;
        semantics.expanded = Some(self.model.combo.open);
        semantics
    }

    fn semantic_parts(&self) -> Vec<SemanticPart> {
        let mut parts = Vec::new();
        if !self.model.combo.open
            && let Some(layout) = self.trigger_layout
        {
            let mut semantics =
                ContentSemantics::new(ContentRole::MenuButton, self.command_label());
            semantics.disabled = self.model.combo.disabled;
            semantics.expanded = Some(self.model.combo.open);
            parts.push(SemanticPart {
                index: usize::MAX,
                frame: layout.frame,
                focused: self.trigger_focused,
                semantics,
            });
        }
        if self.view.options.is_current(&self.model.combo)
            && let Some(layout) = self.view.options.layout()
        {
            for (filtered, button) in layout.items.iter().enumerate() {
                if button.visible.is_none_or(|visible| visible.is_empty()) {
                    continue;
                }
                let Some(index) = self.view.options.original_index(filtered) else {
                    continue;
                };
                let Some(label) = self.model.combo.items.get(index) else {
                    continue;
                };
                let mut semantics = ContentSemantics::new(ContentRole::MenuItem, label);
                semantics.selected = self.model.combo.active == Some(index);
                parts.push(SemanticPart {
                    index,
                    frame: button.frame,
                    focused: self.model.combo.active == Some(index),
                    semantics,
                });
            }
        }
        parts
    }

    fn accessibility_focus_requested(&self) -> bool {
        self.focus_requested
    }

    fn accessibility_action(
        &mut self,
        part: Option<usize>,
        action: &AccessibilityAction,
    ) -> ContentResponse {
        self.last_selection = None;
        self.focus_requested = false;
        if part.is_some_and(|index| !self.semantic_parts().iter().any(|part| part.index == index)) {
            return ContentResponse::default();
        }
        match (part, action) {
            (Some(usize::MAX), AccessibilityAction::Press) if !self.model.combo.open => {
                let changed = self.open();
                ContentResponse {
                    consumed: changed,
                    changed,
                    activated: changed,
                    ..Default::default()
                }
            }
            (Some(usize::MAX) | None, AccessibilityAction::Focus)
                if !self.model.combo.disabled && !self.model.combo.open =>
            {
                let changed = !self.trigger_focused;
                self.trigger_focused = true;
                self.focus_requested = true;
                self.view.focus_trigger(true);
                ContentResponse::consumed(changed)
            }
            (Some(index), AccessibilityAction::Focus) if index != usize::MAX => {
                let changed = self.view.focus_option(index, &mut self.model);
                ContentResponse::consumed(changed)
            }
            (Some(index), AccessibilityAction::Press) if index != usize::MAX => {
                if self.query_text().is_some_and(TextFieldContent::composing) {
                    return ContentResponse::default();
                }
                let selected = self.view.activate_option(index, &mut self.model);
                self.accept_selection(selected)
            }
            (None, AccessibilityAction::Press) if !self.model.combo.open => {
                let changed = self.open();
                ContentResponse {
                    consumed: changed,
                    changed,
                    activated: changed,
                    ..Default::default()
                }
            }
            _ => ContentResponse::default(),
        }
    }

    fn focusable(&self) -> bool {
        !self.model.combo.disabled && !self.model.combo.open
    }

    fn set_focus(&mut self, focused: bool, visible: bool) {
        self.focus_requested = false;
        self.trigger_focused = focused && !self.model.combo.disabled && !self.model.combo.open;
        if focused {
            self.view.focus_trigger(visible);
        } else {
            self.view.blur_trigger();
        }
    }

    fn overlay_open(&self) -> bool {
        self.model.combo.open && !self.model.combo.disabled
    }

    fn overlay_scope(&self) -> Option<OverlayScope> {
        (self.model.combo.open && !self.model.combo.disabled).then_some(OverlayScope {
            initial_focus: Some(self.query_content().id()),
        })
    }

    fn overlay_presented(&self) -> bool {
        self.model.combo.open || self.view.options.is_presented()
    }

    fn action_kinds(&self, result: &ContentResponse) -> Vec<ContentActionKind> {
        if result.activated && self.last_selection.is_some() {
            vec![ContentActionKind::Activate]
        } else {
            Vec::new()
        }
    }

    fn action_payload(&self, kind: ContentActionKind) -> Option<ContentActionPayload> {
        if kind != ContentActionKind::Activate {
            return None;
        }
        let index = self.last_selection?;
        Some(ContentActionPayload::CommandSelection {
            index,
            label: self.model.combo.items.get(index)?.clone(),
        })
    }

    fn cancel_pointer(&mut self) -> ContentResponse {
        self.last_selection = None;
        self.view.cancel_pointer_arm();
        ContentResponse::consumed(true)
    }

    fn overlay_event(&mut self, event: &ContentEvent) -> ContentResponse {
        self.last_selection = None;
        self.sync_model_query();
        if self.query_text().is_some_and(TextFieldContent::composing)
            && matches!(
                event,
                ContentEvent::Key { .. }
                    | ContentEvent::Pointer(_)
                    | ContentEvent::PointerDown(_)
                    | ContentEvent::PointerUp(_)
                    | ContentEvent::PointerMove(_)
            )
        {
            return ContentResponse::default();
        }
        match event {
            ContentEvent::Key { key, down } => {
                let result = self.view.key_event(*key, *down, &mut self.model);
                let selected = (*down
                    && *key == ControlKey::Enter
                    && result.changed
                    && !self.model.combo.open)
                    .then_some(self.model.combo.selected)
                    .flatten();
                if !self.model.combo.open && result.changed {
                    self.sync_query_text();
                }
                self.sync_child_activation();
                let response = ContentResponse {
                    consumed: result.consumed,
                    changed: result.changed,
                    activated: selected.is_some(),
                    ..Default::default()
                };
                if selected.is_some() {
                    self.last_selection = selected;
                }
                response
            }
            ContentEvent::Scroll {
                position,
                delta,
                precise,
                begin,
                end,
                momentum,
                time,
            } if self.popup_contains(*position) => {
                let result = self
                    .view
                    .options
                    .wheel_event(crate::feedback_view::MenuWheelInput {
                        point: *position,
                        delta: *delta,
                        precise: *precise,
                        begin: *begin,
                        end: *end,
                        momentum: *momentum,
                        time: *time,
                    });
                match result {
                    crate::feedback_view::MenuWheelEvent::Ignored => ContentResponse::default(),
                    crate::feedback_view::MenuWheelEvent::Consumed { scrolled } => {
                        ContentResponse::consumed(scrolled)
                    }
                }
            }
            ContentEvent::Pointer(pointer) => self.overlay_pointer_event(pointer),
            ContentEvent::PointerDown(position) => {
                if self.popup_contains(*position) {
                    self.popup_pointer(PointerPhase::Down, *position)
                } else if self.query_contains(*position) {
                    ContentResponse::default()
                } else if self.close() {
                    ContentResponse::consumed(true)
                } else {
                    ContentResponse::default()
                }
            }
            ContentEvent::PointerUp(position) => self.popup_pointer(PointerPhase::Up, *position),
            ContentEvent::PointerMove(position) => {
                self.popup_pointer(PointerPhase::Move, *position)
            }
            _ => ContentResponse::default(),
        }
    }

    fn overlay_pointer_event(&mut self, pointer: &PointerEvent) -> ContentResponse {
        if !pointer.is_primary() || self.query_text().is_some_and(TextFieldContent::composing) {
            return ContentResponse::default();
        }
        match pointer.phase {
            PointerPhase::Down if self.popup_contains(pointer.position) => {
                self.popup_pointer(pointer.phase, pointer.position)
            }
            PointerPhase::Down if self.query_contains(pointer.position) => {
                ContentResponse::default()
            }
            PointerPhase::Down if self.close() => ContentResponse::consumed(true),
            PointerPhase::Up => self.popup_pointer(pointer.phase, pointer.position),
            PointerPhase::Move | PointerPhase::Drag if self.popup_contains(pointer.position) => {
                self.popup_pointer(pointer.phase, pointer.position)
            }
            _ => ContentResponse::default(),
        }
    }

    fn event(&mut self, event: &ContentEvent) -> ContentResponse {
        self.last_selection = None;
        self.focus_requested = false;
        if self.model.combo.open {
            match event {
                ContentEvent::PointerDown(position) if self.popup_contains(*position) => {
                    return self.popup_pointer(PointerPhase::Down, *position);
                }
                ContentEvent::PointerUp(position) => {
                    return self.popup_pointer(PointerPhase::Up, *position);
                }
                ContentEvent::PointerMove(position) => {
                    return self.popup_pointer(PointerPhase::Move, *position);
                }
                ContentEvent::Cancel => {
                    self.last_selection = None;
                    self.view.cancel(&mut self.model);
                    self.sync_child_activation();
                    return ContentResponse::consumed(true);
                }
                _ => {}
            }
        }
        match event {
            ContentEvent::Pointer(pointer) if !self.model.combo.open => match pointer.phase {
                PointerPhase::Down => {
                    let consumed = self.view.pointer_down_trigger(pointer.position);
                    ContentResponse {
                        consumed,
                        capture_pointer: consumed,
                        ..Default::default()
                    }
                }
                PointerPhase::Up => {
                    let changed = self
                        .view
                        .pointer_up_trigger(pointer.position, &mut self.model);
                    if changed {
                        self.trigger_focused = false;
                        self.sync_query_text();
                        self.sync_child_activation();
                    }
                    ContentResponse {
                        consumed: true,
                        changed,
                        activated: changed,
                        ..Default::default()
                    }
                }
                PointerPhase::Move | PointerPhase::Enter | PointerPhase::Exit => {
                    self.view.pointer_move(pointer.position, &mut self.model);
                    ContentResponse::consumed(false)
                }
                _ => ContentResponse::default(),
            },
            ContentEvent::PointerDown(position) if !self.model.combo.open => {
                let consumed = self.view.pointer_down_trigger(*position);
                ContentResponse {
                    consumed,
                    capture_pointer: consumed,
                    ..Default::default()
                }
            }
            ContentEvent::PointerUp(position) if !self.model.combo.open => {
                let changed = self.view.pointer_up_trigger(*position, &mut self.model);
                if changed {
                    self.trigger_focused = false;
                    self.sync_query_text();
                    self.sync_child_activation();
                }
                ContentResponse {
                    consumed: true,
                    changed,
                    activated: changed,
                    ..Default::default()
                }
            }
            ContentEvent::Key { key, down } if !self.model.combo.open => {
                self.last_selection = None;
                let result = self.view.trigger_key(*key, *down, &mut self.model);
                if result.changed {
                    self.trigger_focused = false;
                    self.sync_query_text();
                    self.sync_child_activation();
                }
                ContentResponse {
                    consumed: result.consumed,
                    changed: result.changed,
                    activated: result.changed,
                    ..Default::default()
                }
            }
            _ => ContentResponse::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_text_field_query_does_not_panic_on_open_or_close() {
        let trigger = Content::new(ComponentId(1), Button::new("Commands"));
        let bad_query = Content::new(ComponentId(2), Button::new("NotAField"));
        let model = CommandPalette {
            combo: crate::extended::ComboBox {
                items: vec!["One".into(), "Two".into()],
                ..Default::default()
            },
        };
        let mut palette = CommandPaletteContent::new(trigger, bad_query, model);
        assert!(palette.validate().is_err());
        assert!(!palette.open());
        assert!(!palette.close());
        assert!(!palette.requires_text_services());
    }
}
