//! Opt-in, local-only editor. The native field never sees unmasked text.
use super::*;
use std::rc::Rc;
use tekes_ui_controls::{
    ControlKey, ExternalSelection, ExternalUndo, ExternalValueResult, TextEditCommand,
};
use unicode_segmentation::UnicodeSegmentation;

/// A trusted local recipient. The borrow is valid only during a focused Return
/// submission. Never log the value or forward it through the A2UI channel.
pub trait SecureSubmitSink {
    fn submitted(&self, surface: &SurfaceInstanceKey, id: ComponentId, value: &str);
}

pub struct SecureFieldAdapter(Rc<dyn SecureSubmitSink>);
impl SecureFieldAdapter {
    pub fn new(sink: Rc<dyn SecureSubmitSink>) -> Self {
        Self(sink)
    }
}
impl fmt::Debug for SecureFieldAdapter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecureFieldAdapter")
    }
}

#[derive(Default)]
struct Secret(Vec<u8>);
impl Secret {
    fn text(&self) -> &str {
        // Constructed exclusively by splicing validated UTF-8 on grapheme boundaries.
        std::str::from_utf8(&self.0).expect("invalid local edit")
    }
}
impl Drop for Secret {
    fn drop(&mut self) {
        self.0.fill(0);
        std::hint::black_box(&mut self.0);
    }
}

struct Editor {
    field: TextFieldContent,
    secret: Secret,
    focused: bool,
    active: bool,
    surface: SurfaceInstanceKey,
    id: ComponentId,
    label: String,
    sink: Rc<dyn SecureSubmitSink>,
}
impl fmt::Debug for Editor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecureEditor([redacted])")
    }
}
impl Editor {
    fn mask(&mut self, count: usize, caret: usize) -> bool {
        if matches!(
            self.field.replace_value(
                "•".repeat(count),
                ExternalSelection::Preserve,
                ExternalUndo::Reset
            ),
            ExternalValueResult::Conflict(_)
        ) {
            return false;
        }
        self.field.set_selection(caret, caret);
        true
    }
    fn clear(&mut self) {
        self.secret = Secret::default();
        self.mask(0, 0);
    }
    fn replace(&mut self, range: std::ops::Range<usize>, fragment: &str) -> bool {
        // Bound both storage and segmentation work for untrusted pasted text.
        const MAX_BYTES: usize = 4096;
        if !self.focused
            || !self.active
            || range.start > range.end
            || fragment.len() > MAX_BYTES
            || fragment.chars().any(|c| {
                c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{f700}'..='\u{f8ff}')
            })
        {
            return false;
        }
        let old = self.secret.text();
        let offsets: Vec<_> = old
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .chain([old.len()])
            .collect();
        let (Some(&a), Some(&b)) = (offsets.get(range.start), offsets.get(range.end)) else {
            return false;
        };
        let len = old.len() - (b - a) + fragment.len();
        if len > MAX_BYTES || (a == b && fragment.is_empty()) {
            return false;
        }
        let mut next = Secret(Vec::with_capacity(len));
        next.0.extend_from_slice(&old.as_bytes()[..a]);
        next.0.extend_from_slice(fragment.as_bytes());
        next.0.extend_from_slice(&old.as_bytes()[b..]);
        // A combining mark or joiner can merge adjacent clusters.
        let caret = next
            .text()
            .grapheme_indices(true)
            .take_while(|(i, _)| *i < a + fragment.len())
            .count();
        if !self.mask(next.text().graphemes(true).count(), caret) {
            return false;
        }
        self.secret = next;
        true
    }
    fn command(&mut self, cmd: TextEditCommand) -> ContentResponse {
        use TextEditCommand::*;
        if cmd.is_movement() || matches!(cmd, SelectAll | SelectLine | SelectParagraph) {
            return self.field.event(&ContentEvent::TextCommand(cmd));
        }
        let mut r = self.field.input().selection();
        match cmd {
            DeleteBackward if r.is_empty() => r.start = r.start.saturating_sub(1),
            DeleteForward if r.is_empty() => r.end += 1,
            DeleteBackward | DeleteForward | DeleteSelection => {}
            _ => return ContentResponse::consumed(false),
        }
        ContentResponse::consumed(self.replace(r, ""))
    }
    fn key(&mut self, k: &ContentKeyEvent) -> ContentResponse {
        use ControlKey::*;
        use TextEditCommand::*;
        let m = k.modifiers;
        if !k.down || !self.focused || !self.active {
            return ContentResponse::consumed(false);
        }
        if matches!(k.key, Some(Tab { .. })) {
            return ContentResponse::default();
        }
        if m.command
            && !m.control
            && !m.alt
            && k.characters_ignoring_modifiers.eq_ignore_ascii_case("a")
        {
            return self.command(SelectAll);
        }
        if m.command || m.control {
            return ContentResponse::consumed(false);
        }
        match k.key {
            Some(Enter) => {
                if !k.repeat
                    && !m.shift
                    && !m.alt
                    && matches!(k.native_code, 36 | 76)
                    && !self.secret.0.is_empty()
                    && self.mask(0, 0)
                {
                    let value = std::mem::take(&mut self.secret);
                    self.sink.submitted(&self.surface, self.id, value.text());
                    return ContentResponse::consumed(true);
                }
                ContentResponse::consumed(false)
            }
            Some(Escape) => {
                self.clear();
                ContentResponse::consumed(true)
            }
            Some(Left) => self.command(if m.shift {
                MoveLeftAndModifySelection
            } else {
                MoveLeft
            }),
            Some(Right) => self.command(if m.shift {
                MoveRightAndModifySelection
            } else {
                MoveRight
            }),
            Some(Home | Up) => self.command(if m.shift {
                MoveToBeginningOfLineAndModifySelection
            } else {
                MoveToBeginningOfLine
            }),
            Some(End | Down) => self.command(if m.shift {
                MoveToEndOfLineAndModifySelection
            } else {
                MoveToEndOfLine
            }),
            None if matches!(k.native_code, 51 | 117) && m.alt => ContentResponse::consumed(false),
            None if k.native_code == 51 => self.command(DeleteBackward),
            None if k.native_code == 117 => self.command(DeleteForward),
            None | Some(Space) if !k.characters.is_empty() => ContentResponse::consumed(
                self.replace(self.field.input().selection(), &k.characters),
            ),
            _ => ContentResponse::consumed(false),
        }
    }
}
impl Component for Editor {
    fn delegated_owner(&self) -> Option<&dyn Component> {
        Some(&self.field)
    }
    fn delegated_owner_mut(&mut self) -> Option<&mut dyn Component> {
        Some(&mut self.field)
    }
    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        self.field.curve_subtree_capability()
    }
    fn rectangular_input_geometry(&self) -> bool {
        true
    }
    fn validate(&self) -> Result<(), CompositionError> {
        self.field.validate()
    }
    fn requires_text_services(&self) -> bool {
        self.field.requires_text_services()
    }
    fn text_surface(&self) -> Option<&TextSurface> {
        self.field.text_surface()
    }
    fn composing(&self) -> bool {
        self.field.composing()
    }
    fn focusable(&self) -> bool {
        self.field.focusable()
    }
    fn set_focus(&mut self, focused: bool, visible: bool) {
        self.field.set_focus(focused, visible);
        self.focused = focused;
        if !focused {
            self.clear();
        }
    }
    fn lifecycle(&mut self, event: Lifecycle) {
        if event == Lifecycle::Unmounted {
            self.focused = false;
            self.clear();
        }
        self.field.lifecycle(event);
    }
    fn window_active_changed(&mut self, active: bool) {
        self.active = active;
        if !active {
            self.clear();
        }
        self.field.window_active_changed(active);
    }
    fn presentation_runnable_changed(&mut self, runnable: bool) {
        self.field.presentation_runnable_changed(runnable);
    }
    fn semantics(&self) -> ContentSemantics {
        self.field.semantics()
    }
    fn semantic_frame(&self, frame: Rect) -> Rect {
        self.field.semantic_frame(frame)
    }
    fn semantic_parts(&self) -> Vec<SemanticPart> {
        self.field.semantic_parts()
    }
    fn semantic_part_preserves_activation_focus(&self, part: usize) -> bool {
        self.field.semantic_part_preserves_activation_focus(part)
    }
    fn preserves_activation_focus(&self) -> bool {
        self.field.preserves_activation_focus()
    }
    fn action_kinds(&self, _response: &ContentResponse) -> Vec<ContentActionKind> {
        Vec::new()
    }
    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        self.field.measure(text, available)
    }
    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        self.field.arrange(text, frame, clip);
    }
    fn prepare_text_input(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        self.field.prepare_text_input(text, frame, clip);
    }
    fn paint(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        theme: ContentTheme,
    ) {
        self.field.paint(scene, text, frame, clip, theme);
    }
    fn sensitive_text_input(&self) -> bool {
        true
    }
    fn accessibility_action(
        &mut self,
        part: Option<usize>,
        action: &AccessibilityAction,
    ) -> ContentResponse {
        match action {
            AccessibilityAction::Focus | AccessibilityAction::SetSelection(_) => {
                self.field.accessibility_action(part, action)
            }
            _ => ContentResponse::default(),
        }
    }
    fn pointer_event(&mut self, pointer: &PointerEvent) -> ContentResponse {
        self.field.pointer_event(pointer)
    }
    fn key_event(&mut self, key: &ContentKeyEvent) -> ContentResponse {
        self.key(key)
    }
    fn event(&mut self, event: &ContentEvent) -> ContentResponse {
        match event {
            ContentEvent::KeyInput(k) => self.key(k),
            ContentEvent::Commit { text, replacement } => {
                let r = replacement
                    .clone()
                    .unwrap_or_else(|| self.field.input().selection());
                ContentResponse::consumed(self.replace(r, text))
            }
            ContentEvent::TextCommand(cmd) => self.command(*cmd),
            ContentEvent::Key {
                key: ControlKey::Tab { .. },
                ..
            } => ContentResponse::default(),
            ContentEvent::Pointer(_)
            | ContentEvent::PointerMove(_)
            | ContentEvent::PointerDown(_)
            | ContentEvent::PointerUp(_)
            | ContentEvent::Scroll { .. }
            | ContentEvent::Cancel => self.field.event(event),
            _ => ContentResponse::consumed(false),
        }
    }
}

fn label<'a>(ctx: &'a BuildContext<'_>) -> Result<&'a str, RuntimeError> {
    let string = |key: &str| ctx.props.get(key).and_then(DynamicValue::as_str);
    if string("variant") != Some("obscured")
        || string("value") != Some("")
        || !ctx.checks.is_empty()
    {
        return Err(RuntimeError::new(
            RuntimeErrorKind::InvalidNodeSpec,
            "expected an empty local obscured field",
        ));
    }
    Ok(string("label").unwrap_or("密码"))
}
impl CatalogComponentAdapter for SecureFieldAdapter {
    fn component_type(&self) -> &str {
        "TextField"
    }
    fn is_interactive(&self) -> bool {
        true
    }
    fn allowed_children(&self) -> Option<&[&str]> {
        Some(&[])
    }
    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        _: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        let label = label(ctx)?;
        Ok(wrap_with_a11y(
            id,
            Editor {
                field: TextFieldContent::new(label, "").clear_button(false),
                secret: Secret::default(),
                focused: false,
                active: true,
                id,
                surface: ctx.surface.clone(),
                label: label.to_owned(),
                sink: self.0.clone(),
            },
            ctx,
        ))
    }
    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        let label = label(ctx)?;
        if !update_a11y_wrapper(content, ctx) {
            return Ok(UpdateOutcome::NeedsRebuild);
        }
        let Some(editor) = inner_mut::<Editor>(content) else {
            return Ok(UpdateOutcome::NeedsRebuild);
        };
        Ok(if &editor.surface == ctx.surface && editor.label == label {
            UpdateOutcome::Applied
        } else {
            UpdateOutcome::NeedsRebuild
        })
    }
}
