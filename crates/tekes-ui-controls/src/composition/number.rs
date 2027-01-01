//! Editable numeric Content. TextFieldContent owns all text editing and IME;
//! NumberField owns bounded arithmetic; ordinary Button owns activation.
use super::*;
use crate::{NumberField, TextSurface, TextSurfaceAlignment, TextSurfacePresentation};
use std::collections::VecDeque;
use tekes_ui_tokens::Spacing;

#[derive(Clone, Debug, PartialEq)]
pub enum NumberParseError {
    Incomplete,
    Invalid,
}
/// A paired codec. Every formatted finite value must parse back to that value.
/// Parsing never strips arbitrary punctuation or changes numeric units implicitly.
pub trait NumberFormat: Debug {
    fn format(&self, value: f64) -> String;
    fn parse(&self, text: &str) -> Result<f64, NumberParseError>;
    /// Format a sizing-only digit run, preserving the normal affixes/precision.
    /// Override for formats whose zero has no ASCII `0`, or nontrivial numeric
    /// fields. This sample is never inserted into the editor or parsed as input.
    fn width_sample(&self, digits: &str) -> String {
        self.format(0.).replacen('0', digits, 1)
    }
}
/// Shortest round-tripping decimal, with an optional consumer-chosen suffix.
/// Input accepts ASCII decimal digits, a decimal point, an optional leading sign,
/// and the declared suffix. Exponents, localized digits and words are not parsed.
/// The suffix is optional on input. A percentage uses suffix "%" and values
/// in percentage points; the codec performs no multiplication or division.
#[derive(Clone, Debug, Default)]
pub struct DecimalNumberFormat {
    pub suffix: String,
}
impl DecimalNumberFormat {
    pub fn with_forgiving_input(self, forgiving: bool) -> ForgivingDecimalNumberFormat {
        ForgivingDecimalNumberFormat {
            suffix: self.suffix,
            forgiving,
        }
    }

    pub fn normalize_forgiving_input(
        text: &str,
        allow_decimal: bool,
    ) -> Result<String, NumberParseError> {
        let mapped: String = text
            .trim()
            .chars()
            .map(map_fullwidth_numeric_char)
            .collect();
        if mapped.is_empty()
            || matches!(mapped.as_str(), "+" | "-")
            || (allow_decimal && matches!(mapped.as_str(), "." | "+." | "-."))
        {
            return Err(NumberParseError::Incomplete);
        }
        let (sign, rest) = if let Some(rest) = mapped.strip_prefix('+') {
            ("+", rest)
        } else if let Some(rest) = mapped.strip_prefix('-') {
            ("-", rest)
        } else {
            ("", mapped.as_str())
        };
        if allow_decimal && let Some((int_part, frac_part)) = rest.split_once('.') {
            if !frac_part.bytes().all(|b| b.is_ascii_digit()) {
                return Err(NumberParseError::Invalid);
            }
            let int_clean = if int_part.is_empty() {
                String::new()
            } else {
                strip_valid_grouping_commas(int_part).ok_or(NumberParseError::Invalid)?
            };
            return Ok(format!("{sign}{int_clean}.{frac_part}"));
        }
        let clean = strip_valid_grouping_commas(rest).ok_or(NumberParseError::Invalid)?;
        Ok(format!("{sign}{clean}"))
    }

    fn strip_suffix<'a>(&self, text: &'a str) -> &'a str {
        if self.suffix.is_empty() {
            text.trim()
        } else if let Some(stem) = text.strip_suffix(&self.suffix) {
            stem.trim()
        } else if let Some(stem) = text.trim().strip_suffix(&self.suffix) {
            stem.trim()
        } else if !self.suffix.trim().is_empty()
            && let Some(stem) = text.trim().strip_suffix(self.suffix.trim())
        {
            stem.trim()
        } else {
            text.trim()
        }
    }
}
fn map_fullwidth_numeric_char(ch: char) -> char {
    match ch {
        '０'..='９' => char::from(b'0' + (ch as u32 - '０' as u32) as u8),
        '．' => '.',
        '＋' => '+',
        '－' => '-',
        '，' => ',',
        _ => ch,
    }
}
fn strip_valid_grouping_commas(int_part: &str) -> Option<String> {
    if !int_part.contains(',') {
        return int_part
            .bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| int_part.to_owned());
    }
    let mut out = String::with_capacity(int_part.len());
    for (idx, group) in int_part.split(',').enumerate() {
        if group.is_empty() || !group.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        if idx == 0 {
            if group.len() > 3 {
                return None;
            }
        } else if group.len() != 3 {
            return None;
        }
        out.push_str(group);
    }
    Some(out)
}
fn normalize_forgiving_preserving_suffix(text: &str) -> Option<String> {
    let trimmed = text.trim();
    let mapped: String = trimmed.chars().map(map_fullwidth_numeric_char).collect();
    let mut split_idx = 0usize;
    for (i, ch) in mapped.char_indices() {
        if ch.is_ascii_digit() || matches!(ch, '.' | ',') || (i == 0 && matches!(ch, '+' | '-')) {
            split_idx = i + ch.len_utf8();
        } else {
            break;
        }
    }
    if split_idx == 0 {
        return (mapped != trimmed).then_some(mapped);
    }
    let (num_part, tail) = mapped.split_at(split_idx);
    if !num_part.contains(',') {
        return (mapped != trimmed).then_some(mapped);
    }
    let (sign, rest) = if let Some(rest) = num_part.strip_prefix('+') {
        ("+", rest)
    } else if let Some(rest) = num_part.strip_prefix('-') {
        ("-", rest)
    } else {
        ("", num_part)
    };
    let normalized_num = if let Some((int_part, frac_part)) = rest.split_once('.') {
        if !frac_part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let int_clean = if int_part.is_empty() {
            String::new()
        } else {
            strip_valid_grouping_commas(int_part)?
        };
        format!("{sign}{int_clean}.{frac_part}")
    } else {
        let int_clean = strip_valid_grouping_commas(rest)?;
        format!("{sign}{int_clean}")
    };
    Some(format!("{normalized_num}{tail}"))
}
#[derive(Clone, Debug, Default)]
pub struct ForgivingDecimalNumberFormat {
    pub suffix: String,
    pub forgiving: bool,
}
impl NumberFormat for ForgivingDecimalNumberFormat {
    fn width_sample(&self, digits: &str) -> String {
        format!("{digits}{}", self.suffix)
    }
    fn format(&self, value: f64) -> String {
        format!("{value}{}", self.suffix)
    }
    fn parse(&self, text: &str) -> Result<f64, NumberParseError> {
        let base = DecimalNumberFormat {
            suffix: self.suffix.clone(),
        };
        if !self.forgiving {
            return base.parse(text);
        }
        let stem = base.strip_suffix(text);
        let normalized = DecimalNumberFormat::normalize_forgiving_input(stem, true)?;
        normalized
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or(NumberParseError::Invalid)
    }
}
impl NumberFormat for DecimalNumberFormat {
    fn width_sample(&self, digits: &str) -> String {
        format!("{digits}{}", self.suffix)
    }
    fn format(&self, value: f64) -> String {
        format!("{value}{}", self.suffix)
    }
    fn parse(&self, text: &str) -> Result<f64, NumberParseError> {
        let text = self.strip_suffix(text);
        if text.is_empty() || matches!(text, "+" | "-" | "." | "+." | "-.") {
            return Err(NumberParseError::Incomplete);
        }
        if !text.bytes().enumerate().all(|(i, byte)| {
            byte.is_ascii_digit() || byte == b'.' || (i == 0 && matches!(byte, b'+' | b'-'))
        }) {
            return Err(NumberParseError::Invalid);
        }
        text.parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or(NumberParseError::Invalid)
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum NumberValidation {
    Valid(f64),
    Incomplete,
    Invalid,
    OutOfRange,
    /// Consumer codec cannot represent this value without changing it.
    FormatMismatch,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NumberValueError {
    Editing,
    InvalidValue,
    FormatMismatch,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberCommitReason {
    Submit,
    Blur,
    Step,
}
#[derive(Clone, Debug, PartialEq)]
pub struct NumberValueChange {
    pub previous: f64,
    pub value: f64,
    pub reason: NumberCommitReason,
}
#[derive(Clone, Debug, PartialEq)]
pub struct NumberEditState {
    pub text: String,
    pub focused: bool,
    pub composing: bool,
    pub dirty: bool,
    pub validation: NumberValidation,
    pub committed_value: f64,
}
/// One keyboard stop: Tab/Backtab navigate; Up/Down step; Enter commits;
/// Escape restores the last committed value. Left/Right retain text navigation.
/// Invalid/incomplete drafts survive submit, blur and step. During IME no numeric
/// commit, cancellation or step occurs (Escape is delegated to the text editor).
#[derive(Debug)]
pub struct NumberFieldContent {
    editor: TextFieldContent,
    name: String,
    input_digits: Option<usize>,
    number: NumberField,
    min: f64,
    max: f64,
    format: Box<dyn NumberFormat>,
    buttons: [Button; 2],
    frames: [Rect; 2],
    editor_frame: Rect,
    captured: Option<usize>,
    editor_captured: bool,
    focused: bool,
    forgiving_input: bool,
    deferred_validation: bool,
    strict_validation_error: bool,
    changes: VecDeque<NumberValueChange>,
    description: Option<String>,
    /// Accessible names and hover hints for the two actions.
    decrement_label: String,
    increment_label: String,
}
impl NumberFieldContent {
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
    pub fn set_description(&mut self, description: Option<String>) {
        self.description = description;
    }
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }
    pub fn with_step_labels(
        mut self,
        decrement_label: impl Into<String>,
        increment_label: impl Into<String>,
    ) -> Self {
        self.decrement_label = decrement_label.into();
        self.increment_label = increment_label.into();
        self
    }
    pub fn decrement_label(&self) -> &str {
        &self.decrement_label
    }
    pub fn increment_label(&self) -> &str {
        &self.increment_label
    }
    /// Rejects invalid configuration and out-of-range initial values; never clamps input.
    pub fn new(
        name: impl Into<String>,
        value: f64,
        min: f64,
        max: f64,
        step: f64,
        format: impl NumberFormat + 'static,
    ) -> Option<Self> {
        let number = NumberField::new(value, min, max, step)?;
        if value < min || value > max || format.parse(&format.format(value)) != Ok(value) {
            return None;
        }
        let name = name.into();
        let mut editor = TextFieldContent::new("", &format.format(value)).clear_button(false);
        editor.submit_policy = TextSubmitPolicy::Enter;
        editor.show_metadata = false;

        let mut buttons = [Button::new("−"), Button::new("+")];
        for button in &mut buttons {
            button.button.frame_policy = crate::ButtonFramePolicy::Exact;
            button.set_transparent_chrome(true);
        }
        Some(Self {
            editor,
            name,
            input_digits: None,
            number,
            min,
            max,
            format: Box::new(format),
            buttons,
            frames: [Rect::default(); 2],
            editor_frame: Rect::default(),
            captured: None,
            editor_captured: false,
            focused: false,
            forgiving_input: false,
            deferred_validation: false,
            strict_validation_error: false,
            changes: VecDeque::new(),
            description: None,
            decrement_label: "Decrease".into(),
            increment_label: "Increase".into(),
        })
    }
    pub fn with_forgiving_input(mut self, forgiving: bool) -> Self {
        self.forgiving_input = forgiving;
        self.sync_buttons();
        self
    }
    pub fn with_deferred_validation(mut self, deferred: bool) -> Self {
        self.deferred_validation = deferred;
        self.sync_buttons();
        self
    }
    fn parse_draft(&self, text: &str) -> Result<f64, NumberParseError> {
        let direct = self.format.parse(text);
        if !self.forgiving_input || direct.is_ok() {
            return direct;
        }
        if let Some(normalized) = normalize_forgiving_preserving_suffix(text) {
            let retried = self.format.parse(&normalized);
            if retried.is_ok() || matches!(retried, Err(NumberParseError::Incomplete)) {
                return retried;
            }
        }
        direct
    }
    fn shows_validation_error(&self) -> bool {
        match self.validation() {
            NumberValidation::Valid(_) => false,
            NumberValidation::Incomplete | NumberValidation::OutOfRange
                if self.deferred_validation && self.focused && !self.strict_validation_error =>
            {
                false
            }
            NumberValidation::Incomplete
            | NumberValidation::OutOfRange
            | NumberValidation::Invalid
            | NumberValidation::FormatMismatch => true,
        }
    }
    /// Reserve a fixed input-box width for this many digits plus format symbols.
    /// Accepts 1..=1024; invalid requests leave the previous setting unchanged.
    /// The width follows the active font/scale, never the current draft length.
    /// This is layout capacity, not a character limit or a numeric constraint.
    pub fn set_input_digits(&mut self, digits: usize) -> bool {
        if !(1..=1024).contains(&digits) {
            return false;
        }
        self.input_digits = Some(digits);
        true
    }
    pub fn input_digits(&self) -> Option<usize> {
        self.input_digits
    }
    /// Restore the default width that follows the current editor content.
    pub fn clear_input_digits(&mut self) {
        self.input_digits = None;
    }
    fn input_width(&self, text: &mut dyn ButtonTextRenderer) -> f32 {
        let role = self.editor.surface.role;
        let mut width = 0_f32;
        // Measure the formatter with every digit, rather than assuming that a
        // particular digit or a fixed point size is widest in the active font.
        if let Some(digits) = self.input_digits {
            for digit in '0'..='9' {
                let run = digit.to_string().repeat(digits);
                let sample = self.format.width_sample(&run);
                width = width.max(text.measure(&sample, role, f32::MAX).width);
                if self.min < 0. {
                    let sample = self.format.width_sample(&format!("-{run}"));
                    width = width.max(text.measure(&sample, role, f32::MAX).width);
                }
            }
        } else {
            let minimum = self.format.width_sample("0");
            width = text.measure(&minimum, role, f32::MAX).width.max(
                text.measure(&self.editor.surface.input.text, role, f32::MAX)
                    .width,
            );
        }
        let padding = if self.editor.surface.presentation == TextSurfacePresentation::Field {
            2. * proposal::SCROLL_CONTENT_PADDING
        } else {
            0.
        };
        let width = width + padding + tekes_ui_tokens::Stroke::Rule.value();
        let scale = text.backing_scale().max(1.);
        (width * scale).ceil() / scale
    }
    fn step_button_width(
        &mut self,
        index: usize,
        t: &mut dyn ButtonTextRenderer,
        available: Size,
    ) -> f32 {
        let target = proposal::metric("size", "size-inline-action").expect("stepper hit target")
            * crate::button_typography_scale(t, proposal::TextRole::UiBody);
        self.buttons[index]
            .measure(t, available)
            .size
            .width
            .max(target)
    }
    pub fn set_alignment(&mut self, alignment: TextSurfaceAlignment) {
        self.editor.surface.alignment = alignment;
    }
    /// Uses TextSurface's existing field chrome, or its undecorated Content presentation.
    pub fn set_borderless(&mut self, borderless: bool) {
        self.editor.surface.presentation = if borderless {
            TextSurfacePresentation::Content
        } else {
            TextSurfacePresentation::Field
        };
    }
    pub fn with_read_only(mut self, read_only: bool) -> Self {
        self.set_read_only(read_only);
        self
    }
    pub fn set_read_only(&mut self, read_only: bool) {
        self.editor.surface.input.read_only = read_only;
        if read_only {
            self.captured = None;
            self.editor_captured = false;
        }
        self.sync_buttons();
    }
    pub fn is_read_only(&self) -> bool {
        self.editor.surface.input.read_only
    }
    pub fn set_disabled(&mut self, disabled: bool) {
        self.editor.surface.input.disabled = disabled;
        if disabled {
            self.captured = None;
            self.editor_captured = false;
        }
        self.sync_buttons();
    }
    pub fn value(&self) -> f64 {
        self.number.value()
    }
    /// Apply consumer-owned state (including configuration Undo/Redo).
    /// Refuses to overwrite a dirty draft or marked text. Call cancel_edit first
    /// when discarding a non-IME draft is an explicit consumer decision.
    /// Synchronizes disabled fields too, without a numeric change notification.
    /// Changing values must retain their format through single-line text normalization.
    pub fn set_value(&mut self, value: f64) -> Result<bool, NumberValueError> {
        if !value.is_finite() || value < self.min || value > self.max {
            return Err(NumberValueError::InvalidValue);
        }
        let display = self.format.format(value);
        if self.format.parse(&display) != Ok(value) {
            return Err(NumberValueError::FormatMismatch);
        }
        if value == self.value() {
            return Ok(false);
        }
        if self.composing() || self.edit_state().dirty {
            return Err(NumberValueError::Editing);
        }
        // This private numeric editor is single-line. Its checked text update
        // removes control characters; such a codec cannot preserve its display.
        if display.chars().any(char::is_control) {
            return Err(NumberValueError::FormatMismatch);
        }
        // Programmatic synchronization is not a disabled user edit. Keep the
        // original editor/history and apply its checked controlled transaction
        // before publishing the numeric model; a rejected update changes neither.
        let surface = &mut self.editor.surface;
        let baseline = surface.input.external_baseline();
        // Only this component can mutate its private editor: this authority is
        // not a caller-owned publication stream (text_surface exposes & only).
        let current = surface.input.external_value();
        let revision = crate::DraftRevision {
            identity: current.map_or_else(
                || "tekes-ui:NumberFieldContent".into(),
                |current| current.identity.clone(),
            ),
            version: match current {
                Some(current) => current
                    .version
                    .checked_add(1)
                    .ok_or(NumberValueError::Editing)?,
                None => 1,
            },
            payload: display,
        };
        let end = revision.payload.encode_utf16().count();
        if !matches!(
            surface.apply_external_value(
                &baseline,
                &revision,
                crate::ExternalSelection::Set(end..end),
                crate::ExternalUndo::Transaction,
            ),
            crate::ExternalValueResult::Applied { .. }
        ) {
            return Err(NumberValueError::Editing);
        }
        let changed = self.number.set(value);
        self.strict_validation_error = false;
        self.sync_buttons();
        Ok(changed)
    }
    /// Inject draft text into the editor without changing focus or emitting
    /// numeric value changes. Rejects active IME composition.
    pub fn set_draft_text(&mut self, text: &str) -> bool {
        if self.composing() {
            return false;
        }
        let end = text.encode_utf16().count();
        let result = match self.editor.replace_value(
            text,
            crate::ExternalSelection::Set(end..end),
            crate::ExternalUndo::Reset,
        ) {
            crate::ExternalValueResult::Conflict(crate::ExternalValueConflict::Selection) => {
                self.editor.replace_value(
                    text,
                    crate::ExternalSelection::Reset,
                    crate::ExternalUndo::Reset,
                )
            }
            other => other,
        };
        let changed = matches!(
            result,
            crate::ExternalValueResult::Applied { changed: true, .. }
        );
        if changed {
            self.strict_validation_error = false;
        }
        if !matches!(result, crate::ExternalValueResult::Conflict(_)) {
            self.sync_buttons();
        }
        changed
    }
    pub fn validation(&self) -> NumberValidation {
        match self.parse_draft(&self.editor.surface.input.text) {
            Err(NumberParseError::Incomplete) => NumberValidation::Incomplete,
            Err(NumberParseError::Invalid) => NumberValidation::Invalid,
            Ok(v) if !v.is_finite() => NumberValidation::Invalid,
            Ok(v) if v < self.min || v > self.max => NumberValidation::OutOfRange,
            Ok(v) if self.format.parse(&self.format.format(v)) != Ok(v) => {
                NumberValidation::FormatMismatch
            }
            Ok(v) => NumberValidation::Valid(v),
        }
    }
    pub fn edit_state(&self) -> NumberEditState {
        NumberEditState {
            text: self.editor.surface.input.text.clone(),
            focused: self.focused,
            composing: self.composing(),
            dirty: self.editor.surface.input.text != self.format.format(self.value()),
            validation: self.validation(),
            committed_value: self.value(),
        }
    }
    /// Inspect the commit queue without requesting mutable host access.
    pub fn has_value_changes(&self) -> bool {
        !self.changes.is_empty()
    }
    /// Includes blur commits, which cannot be represented by activation alone.
    /// Drain after every host delivery/focus change; only changed committed values enter this queue.
    pub fn drain_value_changes(&mut self) -> impl Iterator<Item = NumberValueChange> + '_ {
        self.changes.drain(..)
    }
    fn replace_display(&mut self) {
        let display = self.format.format(self.value());
        if display != self.editor.surface.input.text {
            let len = self.editor.surface.input.len();
            self.editor.surface.input.insert(&display, Some(0..len));
            self.editor.surface.reveal();
        }
    }
    fn publish(&mut self, value: f64, reason: NumberCommitReason) -> bool {
        let previous = self.value();
        let changed = self.number.set(value);
        self.strict_validation_error = false;
        self.replace_display();
        if changed {
            self.changes.push_back(NumberValueChange {
                previous,
                value: self.value(),
                reason,
            });
        }
        self.sync_buttons();
        changed
    }
    pub fn commit(&mut self, reason: NumberCommitReason) -> bool {
        if self.composing() || !self.focusable() {
            return false;
        }
        let NumberValidation::Valid(value) = self.validation() else {
            if matches!(
                reason,
                NumberCommitReason::Submit | NumberCommitReason::Blur
            ) {
                self.strict_validation_error = true;
                self.sync_buttons();
            }
            return false;
        };
        self.publish(value, reason)
    }
    pub fn cancel_edit(&mut self) -> bool {
        if self.composing() || !self.focusable() {
            return false;
        }
        let changed = self.edit_state().dirty;
        self.strict_validation_error = false;
        self.replace_display();
        self.sync_buttons();
        changed
    }
    pub fn can_step(&self, increment: bool) -> bool {
        if self.composing() || !self.focusable() || self.editor.surface.input.read_only {
            return false;
        }
        let NumberValidation::Valid(value) = self.validation() else {
            return false;
        };
        let mut candidate = self.number;
        candidate.set(value);
        if !candidate.can_increment(increment) {
            return false;
        }
        if !candidate.increment(increment) {
            return false;
        }
        self.format.parse(&self.format.format(candidate.value())) == Ok(candidate.value())
    }
    pub fn step(&mut self, increment: bool) -> bool {
        if !self.can_step(increment) {
            return false;
        }
        let NumberValidation::Valid(value) = self.validation() else {
            return false;
        };
        let mut candidate = self.number;
        candidate.set(value);
        candidate.increment(increment);
        self.publish(candidate.value(), NumberCommitReason::Step)
    }
    fn sync_buttons(&mut self) {
        for i in 0..2 {
            let disabled = !self.can_step(i == 1);
            self.buttons[i].button.state.disabled = disabled;
            if disabled {
                self.buttons[i].button.cancel();
            }
        }
        self.editor.surface.error = self.shows_validation_error();
    }
    fn finish_edit_event(&mut self, mut result: ContentResponse) -> ContentResponse {
        if result.activated {
            result.activated = self.commit(NumberCommitReason::Submit);
            result.changed = true;
        }
        self.sync_buttons();
        result
    }
    fn finish_editor_text_change(
        &mut self,
        before: &str,
        result: ContentResponse,
    ) -> ContentResponse {
        if self.editor.surface.input.text != before {
            self.strict_validation_error = false;
        }
        self.finish_edit_event(result)
    }
}
impl Component for NumberFieldContent {
    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Local
    }

    fn requires_text_services(&self) -> bool {
        true
    }
    fn text_surface(&self) -> Option<&TextSurface> {
        self.editor.text_surface()
    }
    fn composing(&self) -> bool {
        self.editor.composing()
    }
    fn focusable(&self) -> bool {
        self.editor.focusable()
    }
    fn set_focus(&mut self, focused: bool, visible: bool) {
        let was_composing = self.composing();
        if self.focused && !focused && !was_composing {
            self.commit(NumberCommitReason::Blur);
        }
        self.editor.set_focus(focused, visible);
        self.focused = focused;
        if !focused {
            self.captured = None;
            self.editor_captured = false;
            for b in &mut self.buttons {
                b.button.cancel();
            }
        }
        self.sync_buttons();
    }
    fn lifecycle(&mut self, event: Lifecycle) {
        if event == Lifecycle::Unmounted {
            self.editor.set_focus(false, false);
            self.editor.last_frame = None;
            self.focused = false;
            self.strict_validation_error = false;
            self.captured = None;
            self.editor_captured = false;
            for b in &mut self.buttons {
                b.button.cancel();
            }
        }
    }
    fn window_active_changed(&mut self, active: bool) {
        self.editor.window_active_changed(active);
    }
    fn presentation_runnable_changed(&mut self, runnable: bool) {
        self.editor.presentation_runnable_changed(runnable);
    }
    fn value_range(&self) -> Option<std::ops::RangeInclusive<f64>> {
        Some(self.min..=self.max)
    }
    fn semantics(&self) -> ContentSemantics {
        let mut s = self.editor.semantics();
        s.invalid = self.shows_validation_error();
        s.name = self.name.clone();
        s.description = Some(format!(
            "{}{}Range {} to {}",
            self.description.as_deref().unwrap_or(""),
            if self.description.is_some() { ". " } else { "" },
            self.format.format(self.min),
            self.format.format(self.max)
        ));
        s
    }
    fn semantic_frame(&self, _: Rect) -> Rect {
        self.editor.surface.outer
    }
    fn semantic_parts(&self) -> Vec<SemanticPart> {
        (0..2)
            .map(|i| {
                let mut semantics = ContentSemantics::new(
                    ContentRole::Button,
                    if i == 0 {
                        &self.decrement_label
                    } else {
                        &self.increment_label
                    },
                );
                semantics.disabled = !self.can_step(i == 1);
                SemanticPart {
                    index: i,
                    frame: self.frames[i],
                    focused: false,
                    semantics,
                }
            })
            .collect()
    }
    fn semantic_part_help(&self, part: usize) -> Option<(&str, u64)> {
        match part {
            0 => Some((&self.decrement_label, 0)),
            1 => Some((&self.increment_label, 0)),
            _ => None,
        }
    }
    fn accessibility_action(
        &mut self,
        part: Option<usize>,
        action: &AccessibilityAction,
    ) -> ContentResponse {
        let direction = match (part, action) {
            (Some(0), AccessibilityAction::Press) | (None, AccessibilityAction::Decrement) => {
                Some(false)
            }
            (Some(1), AccessibilityAction::Press) | (None, AccessibilityAction::Increment) => {
                Some(true)
            }
            _ => None,
        };
        if let Some(up) = direction {
            let changed = self.step(up);
            return ContentResponse {
                activated: changed,
                ..ContentResponse::consumed(changed)
            };
        }
        let before = self.editor.surface.input.text.clone();
        let r = self.editor.accessibility_action(part, action);
        self.finish_editor_text_change(&before, r)
    }
    fn measure(&mut self, t: &mut dyn ButtonTextRenderer, a: Size) -> MeasuredChild {
        let outer_w = a.width.max(0.);
        let outer_limit = outer_w / 3.;
        let minus_h = self.buttons[0].measure(t, a).size.height;
        let plus_h = self.buttons[1].measure(t, a).size.height;
        let minus_w = self.step_button_width(0, t, a).min(outer_limit);
        let plus_w = self.step_button_width(1, t, a).min(outer_limit);
        let gap = Spacing::Tight.value().min(outer_w / 4.);
        let input_w = self.input_width(t);
        let natural_total = input_w + minus_w + plus_w + 2. * Spacing::Tight.value();
        let (w0, w1) = if outer_w >= natural_total {
            (minus_w, plus_w)
        } else {
            let button_limit = ((outer_w - 2. * gap).max(0.) / 3.).max(0.);
            (minus_w.min(button_limit), plus_w.min(button_limit))
        };
        let field = self
            .editor
            .measure(
                t,
                Size::new((outer_w - w0 - w1 - 2. * gap).max(0.), a.height),
            )
            .size;
        MeasuredChild::new(Size::new(
            (input_w + w0 + w1 + 2. * Spacing::Tight.value()).min(outer_w),
            field
                .height
                .max(minus_h)
                .max(plus_h)
                .max(proposal::metric("size", "size-button-md").expect("JSON input minimum")),
        ))
    }
    fn min_inline_width(&mut self, t: &mut dyn ButtonTextRenderer) -> f32 {
        self.measure(t, Size::new(1e6, 1e6)).size.width
    }
    fn arrange(&mut self, t: &mut dyn ButtonTextRenderer, mut f: Rect, c: Rect) {
        let outer_w = f.size.width.max(0.);
        let outer_limit = outer_w / 3.;
        let width = self.input_width(t);
        let minus = self.step_button_width(0, t, f.size).min(outer_limit);
        let plus = self.step_button_width(1, t, f.size).min(outer_limit);
        let nominal_gap = Spacing::Tight.value();
        let natural_total = width + minus + plus + 2. * nominal_gap;
        let (gap, w0, w1) = if outer_w >= natural_total {
            f.size.width = natural_total;
            (nominal_gap, minus, plus)
        } else {
            let gap = nominal_gap.min(outer_w / 4.);
            let button_limit = ((outer_w - 2. * gap).max(0.) / 3.).max(0.);
            (gap, minus.min(button_limit), plus.min(button_limit))
        };
        let editor_width = (f.size.width - w0 - w1 - 2. * gap).max(0.);
        self.editor_frame = Rect::new(f.min_x() + w0 + gap, f.min_y(), editor_width, f.size.height);
        self.frames = [
            Rect::new(f.min_x(), f.min_y(), w0, f.size.height),
            Rect::new(
                self.editor_frame.max_x() + gap,
                f.min_y(),
                w1,
                f.size.height,
            ),
        ];
        let height = self.editor.measure(t, self.editor_frame.size).size.height;
        self.editor_frame.origin.y += (f.size.height - height).max(0.) * 0.5;
        self.editor_frame.size.height = height;
        self.editor.arrange(t, self.editor_frame, c);
        self.sync_buttons();
        for i in 0..2 {
            self.buttons[i].arrange(t, self.frames[i], c);
        }
    }
    fn prepare_text_input(&mut self, t: &mut dyn ButtonTextRenderer, _: Rect, c: Rect) {
        self.editor.prepare_text_input(t, self.editor_frame, c);
    }
    fn paint(
        &mut self,
        s: &mut Scene,
        t: &mut dyn ButtonTextRenderer,
        _: Rect,
        c: Rect,
        theme: ContentTheme,
    ) {
        self.sync_buttons();
        self.editor.paint(s, t, self.editor_frame, c, theme);
        for i in 0..2 {
            self.buttons[i].paint(s, t, self.frames[i], c, theme);
        }
    }
    fn pointer_regions(&self, _: Rect, clip: Rect) -> Vec<Rect> {
        self.frames
            .iter()
            .copied()
            .chain(std::iter::once(self.editor.surface.outer))
            .filter_map(|frame| frame.intersection(&clip))
            .filter(|frame| !frame.is_empty())
            .collect()
    }
    fn pointer_event(&mut self, p: &PointerEvent) -> ContentResponse {
        if !p.is_primary() {
            return ContentResponse::default();
        }
        self.sync_buttons();
        let event = p.routing_event();
        let position = match event {
            ContentEvent::PointerDown(p)
            | ContentEvent::PointerMove(p)
            | ContentEvent::PointerUp(p) => p,
            _ => return ContentResponse::default(),
        };
        let hit = self
            .captured
            .or_else(|| self.frames.iter().position(|f| f.contains(position)));
        let mut button_changed = false;
        if matches!(event, ContentEvent::PointerMove(_)) && self.captured.is_none() {
            let exit = PointerEvent {
                phase: PointerPhase::Exit,
                ..*p
            };
            for (idx, button) in self.buttons.iter_mut().enumerate() {
                if Some(idx) != hit {
                    button_changed |= button.pointer_event(&exit).changed;
                }
            }
        }
        if self.editor_captured {
            let before = self.editor.surface.input.text.clone();
            let r = self.editor.pointer_event(p);
            if matches!(event, ContentEvent::PointerUp(_)) {
                self.editor_captured = false;
            }
            let mut out = self.finish_editor_text_change(&before, r);
            out.changed |= button_changed;
            return out;
        }
        if let Some(i) = hit {
            let mut r = self.buttons[i].pointer_event(p);
            if r.capture_pointer {
                self.captured = Some(i);
            }
            if matches!(event, ContentEvent::PointerUp(_)) {
                self.captured = None;
                self.editor_captured = false;
            }
            if r.activated {
                r.activated = self.step(i == 1);
            }
            r.changed |= button_changed;
            return r;
        }
        let before = self.editor.surface.input.text.clone();
        let r = self.editor.pointer_event(p);
        self.editor_captured = r.capture_pointer;
        let mut out = self.finish_editor_text_change(&before, r);
        out.changed |= button_changed;
        out
    }
    fn key_event(&mut self, key: &ContentKeyEvent) -> ContentResponse {
        if key.down
            && !key.modifiers.command
            && !key.modifiers.alt
            && !key.modifiers.control
            && !key.modifiers.shift
        {
            if matches!(key.key, Some(ControlKey::Up | ControlKey::Down)) {
                let changed = self.step(key.key == Some(ControlKey::Up));
                return ContentResponse {
                    activated: changed,
                    ..ContentResponse::consumed(changed)
                };
            }
            if key.key == Some(ControlKey::Escape) && !self.composing() {
                return ContentResponse::consumed(self.cancel_edit());
            }
        }
        let before = self.editor.surface.input.text.clone();
        let r = self.editor.key_event(key);
        self.finish_editor_text_change(&before, r)
    }
    fn event(&mut self, e: &ContentEvent) -> ContentResponse {
        match e {
            ContentEvent::Pointer(p) => return self.pointer_event(p),
            ContentEvent::PointerDown(position)
            | ContentEvent::PointerUp(position)
            | ContentEvent::PointerMove(position) => {
                return self.pointer_event(&PointerEvent {
                    position: *position,
                    phase: match e {
                        ContentEvent::PointerDown(_) => PointerPhase::Down,
                        ContentEvent::PointerUp(_) => PointerPhase::Up,
                        _ => PointerPhase::Move,
                    },
                    button: Some(PointerButton::Primary),
                    modifiers: InputModifiers::default(),
                    click_count: 1,
                });
            }
            ContentEvent::Key { key, down } => {
                return self.key_event(&ContentKeyEvent {
                    key: Some(*key),
                    down: *down,
                    repeat: false,
                    modifiers: InputModifiers::default(),
                    native_code: 0,
                    characters: String::new(),
                    characters_ignoring_modifiers: String::new(),
                });
            }
            ContentEvent::TextCommand(command) if !self.composing() => match command {
                TextEditCommand::MoveUp | TextEditCommand::MoveDown => {
                    let changed = self.step(*command == TextEditCommand::MoveUp);
                    return ContentResponse {
                        activated: changed,
                        ..ContentResponse::consumed(changed)
                    };
                }
                TextEditCommand::InsertNewline | TextEditCommand::InsertLineBreak => {
                    let changed = self.commit(NumberCommitReason::Submit);
                    return ContentResponse {
                        activated: changed,
                        ..ContentResponse::consumed(true)
                    };
                }
                TextEditCommand::CancelOperation => {
                    return ContentResponse::consumed(self.cancel_edit());
                }
                _ => {}
            },
            ContentEvent::Cancel => {
                self.captured = None;
                self.editor_captured = false;
                for b in &mut self.buttons {
                    b.button.cancel();
                }
            }
            _ => {}
        }
        let before = self.editor.surface.input.text.clone();
        let r = self.editor.event(e);
        self.finish_editor_text_change(&before, r)
    }
}

#[cfg(test)]
mod geometry_tests {
    use super::*;

    #[derive(Debug)]
    struct Text;
    impl ButtonTextRenderer for Text {
        fn measure(&mut self, text: &str, _: proposal::TextRole, _: f32) -> Size {
            Size::new(text.chars().count() as f32 * 7., 18.)
        }
        fn draw(
            &mut self,
            _: &mut Scene,
            _: &str,
            _: proposal::TextRole,
            _: Rect,
            _: crate::ButtonTextAlign,
            _: tekes_ui_tokens::Rgba,
        ) {
        }
    }

    #[test]
    fn editable_number_step_symbols_use_state_ink_without_hover_background() {
        struct InkText(Vec<tekes_ui_tokens::Rgba>);
        impl ButtonTextRenderer for InkText {
            fn measure(&mut self, text: &str, role: proposal::TextRole, width: f32) -> Size {
                Text.measure(text, role, width)
            }
            fn draw(
                &mut self,
                _: &mut Scene,
                _: &str,
                _: proposal::TextRole,
                _: Rect,
                _: crate::ButtonTextAlign,
                ink: tekes_ui_tokens::Rgba,
            ) {
                self.0.push(ink);
            }
        }
        let mut field =
            NumberFieldContent::new("Size", 100., 50., 300., 10., DecimalNumberFormat::default())
                .unwrap();
        let frame = Rect::new(0., 0., 160., 36.);
        field.arrange(&mut Text, frame, frame);
        let button_frame = field.frames[1];
        let palette = Palette::from(tekes_ui_tokens::Theme::LIGHT);
        let mut text = InkText(vec![]);
        let mut scene = Scene::new();
        field.buttons[1].paint(&mut scene, &mut text, button_frame, frame, palette.into());
        let rest = *text.0.last().unwrap();
        field.buttons[1]
            .button
            .pointer_move_at(button_frame.center());
        field.buttons[1].paint(&mut scene, &mut text, button_frame, frame, palette.into());
        let hover = *text.0.last().unwrap();
        assert_ne!(
            rest, hover,
            "hover must be visible in the original semantic ink"
        );
        assert!(
            !scene
                .primitives()
                .iter()
                .any(|primitive| matches!(primitive, tekes_ui_scene::Primitive::Quad(_)))
        );
        assert_eq!(
            field.buttons[1].button.layout().unwrap().frame,
            button_frame
        );
        assert!(field.step(true));
        assert_eq!(field.value(), 110.);
        assert!(field.set_value(300.).is_ok());
        assert!(!field.can_step(true));
    }

    #[test]
    fn number_field_spacing_is_shared_by_editor_layout_and_semantics_at_narrow_widths() {
        for width in [320., 28., 5.] {
            let mut field =
                NumberFieldContent::new("Count", 2., 0., 9., 1., DecimalNumberFormat::default())
                    .unwrap();
            let frame = Rect::new(0., 0., width, 32.);
            field.arrange(&mut Text, frame, frame);
            let parts = field.semantic_parts();
            let editor = field.editor_frame;
            assert!(
                parts
                    .iter()
                    .all(|part| { part.frame.size.width >= 0. && part.frame.size.height >= 0. })
            );
            assert!(editor.size.width >= 0. && editor.size.height >= 0.);
            if width >= 100. {
                let gap = Spacing::Tight.value();
                assert_eq!(parts[0].frame.max_x() + gap, editor.min_x());
                assert_eq!(editor.max_x() + gap, parts[1].frame.min_x());
            }
        }
    }

    #[test]
    fn pointer_move_from_step_button_into_gap_reports_hover_exit_change() {
        let mut field =
            NumberFieldContent::new("Count", 2., 0., 9., 1., DecimalNumberFormat::default())
                .unwrap();
        let frame = Rect::new(0., 0., 160., 32.);
        field.arrange(&mut Text, frame, frame);
        let enter_btn = PointerEvent {
            position: field.frames[1].center(),
            phase: PointerPhase::Move,
            button: None,
            modifiers: InputModifiers::default(),
            click_count: 0,
        };
        assert!(field.pointer_event(&enter_btn).changed);
        let gap_x = (field.editor_frame.max_x() + field.frames[1].min_x()) * 0.5;
        let to_gap = PointerEvent {
            position: Point::new(gap_x, frame.center().y),
            phase: PointerPhase::Move,
            button: None,
            modifiers: InputModifiers::default(),
            click_count: 0,
        };
        assert!(
            field.pointer_event(&to_gap).changed,
            "leaving step button into 6pt gap must report changed=true"
        );
    }

    #[test]
    fn stepper_hit_targets_meet_24pt_action_minimum_and_respect_narrow_third_cap() {
        let mut field =
            NumberFieldContent::new("Count", 2., 0., 9., 1., DecimalNumberFormat::default())
                .unwrap();
        let frame = Rect::new(0., 0., 300., 32.);
        let measured = field.measure(&mut Text, frame.size).size;
        field.arrange(&mut Text, frame, frame);
        let parts = field.semantic_parts();
        assert!(parts[0].frame.size.width >= 24.0);
        assert!(parts[1].frame.size.width >= 24.0);
        assert!(measured.width >= parts[0].frame.size.width + parts[1].frame.size.width);

        for narrow in [42., 90., 300.] {
            let narrow_frame = Rect::new(0., 0., narrow, 32.);
            field.arrange(&mut Text, narrow_frame, narrow_frame);
            assert!(
                field
                    .semantic_parts()
                    .iter()
                    .all(|part| part.frame.size.width <= narrow / 3. + 0.01)
            );
        }
    }

    #[test]
    fn read_only_number_field_disables_steppers_and_rejects_steps() {
        let mut field =
            NumberFieldContent::new("Gap", 10., 0., 512., 1., DecimalNumberFormat::default())
                .unwrap()
                .with_read_only(true);
        assert!(field.is_read_only());
        assert!(!field.can_step(true));
        assert!(!field.can_step(false));
        assert!(!field.step(true));
        assert!(!field.step(false));
        assert_eq!(field.value(), 10.);
        assert_eq!(field.edit_state().text, "10");
        assert!(field.focusable());
        field.set_read_only(false);
        assert!(field.can_step(true));
        assert!(field.step(true));
        assert_eq!(field.value(), 11.);
    }
}
