//! ISO 8601 editor. The native field owns typing, selection, IME, layout and
//! accessibility. Only complete, in-range edits cross the two-way binding.
use super::*;
use serde_json::{Value, json};

pub(super) fn schema() -> Value {
    let bound = json!({
        "$ref": "common_types.json#/$defs/DynamicString",
        "description": "Inclusive ISO 8601 bound in the enabled date/time mode."
    });
    json!({
        "type": "object",
        "allOf": [
            {"$ref": "common_types.json#/$defs/Checkable"},
            {
                "type": "object",
                "properties": {
                    "component": {"const": "DateTimeInput"},
                    "value": {"$ref": "common_types.json#/$defs/DynamicString",
                              "description": "ISO 8601 date, time or date-time. Empty string means unset."},
                    "enableDate": {"type": "boolean", "default": false},
                    "enableTime": {"type": "boolean", "default": false},
                    "min": bound,
                    "max": bound,
                    "label": {"$ref": "common_types.json#/$defs/DynamicString"},
                    "weight": {"$ref": "#/$defs/Weight"}
                },
                "required": ["component", "value"]
            }
        ]
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Disabled,
    Date,
    Time,
    Both,
}

impl Mode {
    fn hint(self) -> &'static str {
        match self {
            Self::Disabled => "",
            Self::Date => "YYYY-MM-DD",
            Self::Time => "HH:MM",
            Self::Both => "YYYY-MM-DDTHH:MM",
        }
    }
}

fn digits(s: &str, len: usize) -> Option<i64> {
    if s.len() != len || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

// Days relative to January 1 of year 1, using the proleptic Gregorian calendar.
fn day_number(s: &str) -> Option<i64> {
    let (year, rest) = s.split_once('-')?;
    let (month, day) = rest.split_once('-')?;
    let year = digits(year, 4)?;
    let month = digits(month, 2)?;
    let day = digits(day, 2)?;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let feb = if leap { 29 } else { 28 };
    let lengths = [31, feb, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let index = usize::try_from(month - 1).ok()?;
    if !(1..=*lengths.get(index)?).contains(&day) {
        return None;
    }
    let y = year - 1;
    Some(
        365 * y + y.div_euclid(4) - y.div_euclid(100)
            + y.div_euclid(400)
            + lengths[..index].iter().sum::<i64>()
            + day
            - 1,
    )
}

fn hours_minutes(hours: &str, minutes: &str) -> Option<i64> {
    let h = digits(hours, 2)?;
    let m = digits(minutes, 2)?;
    (h < 24 && m < 60).then_some(h * 3600 + m * 60)
}

// Fractional seconds compare lexically after trimming trailing zeroes, so even
// long fractions retain their original precision. Never guess a local UTC offset.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Instant {
    seconds: i64,
    fraction: String,
}

fn parse(mode: Mode, text: &str) -> Option<(Instant, bool)> {
    let (days, time) = match mode {
        Mode::Disabled => return None,
        Mode::Date => {
            return Some((
                Instant {
                    seconds: day_number(text)? * 86400,
                    fraction: String::new(),
                },
                false,
            ));
        }
        Mode::Time => (0, text),
        Mode::Both => {
            let (date, time) = text.split_once(['T', 't'])?;
            (day_number(date)?, time)
        }
    };
    let (clock, offset) = if let Some(clock) = time.strip_suffix(['Z', 'z']) {
        (clock, Some(0))
    } else if let Some(pos) = time.find(['+', '-']) {
        let (clock, zone) = time.split_at(pos);
        let (h, m) = zone[1..].split_once(':')?;
        let sign = if zone.starts_with('-') { -1 } else { 1 };
        (clock, Some(sign * hours_minutes(h, m)?))
    } else {
        (time, None)
    };
    let (h, rest) = clock.split_once(':')?;
    let (m, seconds, fraction) = if let Some((m, seconds)) = rest.split_once(':') {
        let (seconds, fraction) = if let Some((s, f)) = seconds.split_once(['.', ',']) {
            if f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            (s, f.trim_end_matches('0'))
        } else {
            (seconds, "")
        };
        (m, digits(seconds, 2)?, fraction)
    } else {
        (rest, 0, "")
    };
    if seconds > 59 {
        return None;
    }
    let seconds = days * 86400 + hours_minutes(h, m)? + seconds - offset.unwrap_or_default();
    Some((
        Instant {
            seconds,
            fraction: fraction.to_owned(),
        },
        offset.is_some(),
    ))
}

#[derive(Debug)]
struct Rules {
    mode: Mode,
    min: Option<(Instant, bool)>,
    max: Option<(Instant, bool)>,
    check_error: Option<String>,
}

fn invalid(message: &str) -> RuntimeError {
    RuntimeError::new(
        RuntimeErrorKind::InvalidNodeSpec,
        format!("DateTimeInput: {message}"),
    )
}

impl Rules {
    fn from_context(ctx: &BuildContext<'_>) -> Result<Self, RuntimeError> {
        let enabled = |key: &str| {
            ctx.props
                .get(key)
                .and_then(DynamicValue::as_bool)
                .unwrap_or(false)
        };
        let mode = match (enabled("enableDate"), enabled("enableTime")) {
            (false, false) => Mode::Disabled,
            (true, false) => Mode::Date,
            (false, true) => Mode::Time,
            (true, true) => Mode::Both,
        };
        let bound = |key: &str| match ctx.props.get(key) {
            None | Some(DynamicValue::Null) => Ok(None),
            _ if mode == Mode::Disabled => Ok(None),
            Some(v) => v
                .as_str()
                .and_then(|s| parse(mode, s))
                .map(Some)
                .ok_or_else(|| {
                    invalid(&format!(
                        "{key} must be an ISO 8601 value in the enabled mode"
                    ))
                }),
        };
        let min = bound("min")?;
        let max = bound("max")?;
        if let (Some((a, az)), Some((b, bz))) = (&min, &max)
            && (az != bz || a > b)
        {
            return Err(invalid("min and max must be comparable and ordered"));
        }
        Ok(Self {
            mode,
            min,
            max,
            check_error: first_check_error(ctx),
        })
    }

    fn error(&self, text: &str) -> Option<String> {
        if text.is_empty() || self.mode == Mode::Disabled {
            return None;
        }
        let Some((value, zoned)) = parse(self.mode, text) else {
            return Some(format!(
                "请输入有效的日期或时间，格式为 {}",
                self.mode.hint()
            ));
        };
        if self.min.iter().chain(&self.max).any(|(_, z)| *z != zoned) {
            return Some("请与允许范围使用相同的时区标记方式。".into());
        }
        if self.min.as_ref().is_some_and(|(min, _)| &value < min) {
            return Some("输入值早于允许的最早时间。".into());
        }
        if self.max.as_ref().is_some_and(|(max, _)| &value > max) {
            return Some("输入值晚于允许的最晚时间。".into());
        }
        None
    }
}

#[derive(Debug)]
struct Editor {
    field: TextFieldContent,
    rules: Rules,
    source: String,
    pending_literal: Option<String>,
}

impl Editor {
    fn refresh(&mut self) {
        if !self.field.composing() {
            // A revision arriving during preedit can only replace the old literal
            // if cancelling composition restored that exact text. Keep local edits.
            if let Some(next) = self.pending_literal.take() {
                if self.field.text() == self.source && next != self.source {
                    let _ = self.field.replace_value(
                        &next,
                        tekes_ui_controls::ExternalSelection::Preserve,
                        tekes_ui_controls::ExternalUndo::Preserve,
                    );
                }
                self.source = next;
            }
            let error = self
                .rules
                .error(self.field.text())
                .or_else(|| self.rules.check_error.clone());
            self.field.set_error(error);
        }
    }

    fn configure(&mut self, ctx: &BuildContext<'_>) {
        let label = ctx
            .accessibility
            .label
            .as_deref()
            .or_else(|| ctx.props.get("label").and_then(DynamicValue::as_str))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(match self.rules.mode {
                Mode::Date => "日期",
                Mode::Time => "时间",
                _ => "日期和时间",
            });
        self.field.set_label(label);
        self.field.set_disabled(self.rules.mode == Mode::Disabled);
        self.field
            .set_placeholder(Some(self.rules.mode.hint().into()));
        self.field
            .set_help(ctx.accessibility.description.clone().unwrap_or_default());
        self.refresh();
    }

    fn committed(&self) -> bool {
        !self.field.is_disabled()
            && !self.field.composing()
            && self.rules.error(self.field.text()).is_none()
    }
}

// Delegate original-owner admission to the real text editor. Revalidate on edit
// even when the draft cannot yet be published to the data model.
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
        self.refresh();
    }
    fn lifecycle(&mut self, event: Lifecycle) {
        self.field.lifecycle(event);
    }
    fn window_active_changed(&mut self, active: bool) {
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
    fn action_kinds(&self, response: &ContentResponse) -> Vec<ContentActionKind> {
        self.field.action_kinds(response)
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
    fn accessibility_action(
        &mut self,
        part: Option<usize>,
        action: &AccessibilityAction,
    ) -> ContentResponse {
        let response = self.field.accessibility_action(part, action);
        self.refresh();
        response
    }
    fn pointer_event(&mut self, pointer: &PointerEvent) -> ContentResponse {
        let response = self.field.pointer_event(pointer);
        self.refresh();
        response
    }
    fn key_event(&mut self, key: &ContentKeyEvent) -> ContentResponse {
        let response = self.field.key_event(key);
        self.refresh();
        response
    }
    fn event(&mut self, event: &ContentEvent) -> ContentResponse {
        let response = self.field.event(event);
        self.refresh();
        response
    }
}

#[derive(Debug)]
pub(super) struct DateTimeAdapter;

fn source(ctx: &BuildContext<'_>) -> Result<String, RuntimeError> {
    match ctx.props.get("value") {
        Some(DynamicValue::String(s)) => Ok(s.clone()),
        Some(DynamicValue::Null) | None => Ok(String::new()),
        _ => Err(invalid("value must resolve to a string")),
    }
}

impl CatalogComponentAdapter for DateTimeAdapter {
    fn component_type(&self) -> &str {
        "DateTimeInput"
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
        let value = source(ctx)?;
        let mut editor = Editor {
            field: TextFieldContent::new("", &value),
            rules: Rules::from_context(ctx)?,
            source: value,
            pending_literal: None,
        };
        editor.configure(ctx);
        Ok(wrap_with_a11y(id, editor, ctx))
    }

    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        let rules = Rules::from_context(ctx)?;
        let value = source(ctx)?;
        if !update_a11y_wrapper(content, ctx) {
            return Ok(UpdateOutcome::NeedsRebuild);
        }
        let Some(editor) = inner_mut::<Editor>(content) else {
            return Ok(UpdateOutcome::NeedsRebuild);
        };
        editor.rules = rules;
        if ctx
            .props
            .get("__date_time_bound")
            .and_then(DynamicValue::as_bool)
            == Some(true)
            && ctx.props.get("value").is_some_and(|v| !v.is_null())
        {
            // The runtime applies controlled patches after its transaction commits.
            editor.source = value;
            editor.pending_literal = None;
        } else {
            editor.pending_literal = Some(value);
        }
        editor.configure(ctx);
        Ok(UpdateOutcome::Applied)
    }

    fn text_edit_baseline(&self, content: &Content) -> Option<TextEditBaseline> {
        Some(
            inner_ref::<Editor>(content)?
                .field
                .input()
                .external_baseline(),
        )
    }
    fn is_composing(&self, content: &Content) -> bool {
        inner_ref::<Editor>(content).is_some_and(Component::composing)
    }
    fn read_committed_input(&self, content: &Content) -> Option<DynamicValue> {
        let editor = inner_ref::<Editor>(content)?;
        editor
            .committed()
            .then(|| DynamicValue::String(editor.field.text().to_owned()))
    }
    fn sync_editor_to_draft(
        &self,
        content: &Content,
        draft: &mut DraftSyncState,
    ) -> Option<String> {
        let editor = inner_ref::<Editor>(content)?;
        if !editor.committed() {
            return None;
        }
        draft
            .sync_from_editor(&editor.field, |_| Ok(()))
            .ok()
            .flatten()
    }
    fn apply_controlled_text(
        &self,
        content: &mut Content,
        draft: &mut DraftSyncState,
        generation: SurfaceGeneration,
        text: String,
    ) -> Option<RemoteTextOutcome> {
        let editor = inner_mut::<Editor>(content)?;
        let result = draft.apply_remote_value(&mut editor.field, generation, text);
        editor.refresh();
        Some(result)
    }
    fn flush_controlled_text(
        &self,
        content: &mut Content,
        draft: &mut DraftSyncState,
        generation: SurfaceGeneration,
    ) -> Option<RemoteTextOutcome> {
        let editor = inner_mut::<Editor>(content)?;
        let result = draft.flush_pending(&mut editor.field, generation);
        editor.refresh();
        result
    }
    fn flush_cancelled_composition(
        &self,
        content: &mut Content,
        draft: &mut DraftSyncState,
        generation: SurfaceGeneration,
    ) -> Option<RemoteTextOutcome> {
        let editor = inner_mut::<Editor>(content)?;
        let result = draft.flush_after_composition_cancel(&mut editor.field, generation);
        editor.refresh();
        result
    }
}
