//! Retained interaction and presentation runtimes for the existing selection controls.
//!
//! Gallery and consumers provide text shaping and the semantic model. These
//! runtimes own normalized/clipped geometry, paint, pointer capture, focus, and
//! keyboard activation without changing the model structs or their literals.
use crate::control_motion::{ProgressTransition, motion_for};
use crate::{
    ButtonTextAlign, ButtonTextRenderer, ControlKey, ControlMotionContext, ControlState,
    extended::{
        Axis, ControlFrame, MiniSwitch, RadioGroup, Slider, Switch, radio_on_surface_with_progress,
        slider_on_surface, switch_on_surface, switch_on_surface_with_thumb_progress,
        switch_with_presentation,
    },
};
use std::time::Duration;
use tekes_ui_scene::{Point, Rect, Scene, Size};
use tekes_ui_tokens::{Palette, proposal};

fn invalid_rect(rect: Rect) -> bool {
    !rect.origin.x.is_finite() || !rect.origin.y.is_finite()
}
fn invalid_clip(clip: Option<Rect>) -> bool {
    clip.is_some_and(invalid_rect)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SliderLayout {
    pub frame: Rect,
    pub visible: Option<Rect>,
    pub track: Rect,
    pub thumb: Rect,
}

#[derive(Clone, Debug)]
pub struct SliderView {
    surface: &'static str,
    layout: SliderLayout,
    clip: Option<Rect>,
    hovered: bool,
    focused: bool,
    focus_visible: bool,
    captured: bool,
    window_active: bool,
    last_drag_x: Option<f32>,
    fine_t: f64,
    detents: Vec<f64>,
    detent_radius: f64,
    active_detent: Option<f64>,
    detent_triggered: Option<f64>,
}
impl SliderView {
    const MIN_HIT_HEIGHT: f32 = 32.0;
    const TRACK_HIT_SLOP_Y: f32 = 14.0;
    const FINE_SCRUB_FACTOR: f64 = 0.1;

    pub fn new() -> Self {
        Self::default()
    }
    fn hit_rect(&self) -> Option<Rect> {
        let visible = self.layout.visible?;
        let track = self.layout.track;
        let cy = if track.size.height > 0.0 {
            track.center().y
        } else {
            visible.center().y
        };
        let min_y = if track.size.height > 0.0 {
            (track.min_y() - Self::TRACK_HIT_SLOP_Y)
                .min(cy - Self::MIN_HIT_HEIGHT * 0.5)
                .min(visible.min_y())
        } else {
            (cy - Self::MIN_HIT_HEIGHT * 0.5).min(visible.min_y())
        };
        let max_y = if track.size.height > 0.0 {
            (track.max_y() + Self::TRACK_HIT_SLOP_Y)
                .max(cy + Self::MIN_HIT_HEIGHT * 0.5)
                .max(visible.max_y())
        } else {
            (cy + Self::MIN_HIT_HEIGHT * 0.5).max(visible.max_y())
        };
        let expanded = Rect::new(
            visible.min_x(),
            min_y,
            visible.size.width,
            (max_y - min_y).max(0.0),
        );
        match self.clip {
            Some(clip) => expanded.intersection(&clip),
            None => Some(expanded),
        }
    }
    pub fn surface(&self) -> &'static str {
        self.surface
    }
    pub fn set_surface(
        &mut self,
        surface: &str,
    ) -> Result<(), tekes_ui_tokens::surface_palette::SurfaceError> {
        self.surface = tekes_ui_tokens::surface_palette::canonical_surface(surface)?;
        Ok(())
    }
    pub fn render(
        &mut self,
        scene: &mut Scene,
        model: Slider,
        frame: Rect,
        clip: Option<Rect>,
        palette: Palette,
    ) -> SliderLayout {
        if invalid_rect(frame) || invalid_clip(clip) {
            self.layout = SliderLayout::default();
            self.clip = None;
            self.blur();
            return self.layout;
        }
        self.clip = clip;
        if model.disabled {
            self.blur();
        }
        let component = model.layout(frame, clip);
        let normalized = component.frame();
        let visible = component.visible_frame();
        if visible.is_some() {
            // Focus rings extend beyond the thumb. Clip to the ancestor's
            // viewport while keeping pointer hit testing on `visible`.
            if let Some(clip) = clip {
                scene.push_clip(clip);
            }
        }
        let geom = if visible.is_some() {
            slider_on_surface(
                scene,
                normalized,
                palette,
                model,
                ControlState {
                    hovered: self.hovered,
                    pressed: self.captured,
                    focused: self.focused && self.window_active,
                    focus_visible: self.focus_visible,
                    disabled: model.disabled,
                    ..Default::default()
                },
                self.surface,
            )
            .expect("SliderView Surface packet")
        } else {
            crate::extended::SliderGeometry {
                track: Rect::default(),
                thumb: Rect::default(),
                thumb_center_x: 0.,
            }
        };
        if visible.is_some() && clip.is_some() {
            scene.pop_clip();
        }
        self.layout = SliderLayout {
            frame: normalized,
            visible,
            track: geom.track,
            thumb: geom.thumb,
        };
        if self.layout.visible.is_none() || model.disabled {
            self.blur();
        }
        self.layout
    }
    pub fn focus(&mut self, focus_visible: bool) {
        self.focused = true;
        self.focus_visible = focus_visible;
    }
    pub fn blur(&mut self) {
        self.focused = false;
        self.focus_visible = false;
        self.hovered = false;
        self.cancel();
    }
    pub fn set_window_active(&mut self, active: bool) {
        self.window_active = active;
        if !active {
            self.blur();
        }
    }
    pub(crate) fn is_window_active(&self) -> bool {
        self.window_active
    }
    pub(crate) fn clear_layout(&mut self) {
        self.layout = SliderLayout::default();
        self.clip = None;
        self.blur();
    }
    /// Semantic value update on the current visible mount. `None` rejects the
    /// request; `Some(false)` consumes a valid request already at its value.
    /// A valid semantic update supersedes an in-flight pointer gesture.
    pub fn set_value(&mut self, value: f64, model: &mut Slider) -> Option<bool> {
        if !value.is_finite() || !self.value_update_available(model) {
            return None;
        }
        self.cancel();
        Some(model.set(value))
    }
    /// Relative semantic update using the original model's step and bounds.
    pub fn adjust_value(&mut self, increase: bool, model: &mut Slider) -> Option<bool> {
        if !self.value_update_available(model) {
            return None;
        }
        self.cancel();
        Some(model.key(if increase {
            ControlKey::Up
        } else {
            ControlKey::Down
        }))
    }
    fn value_update_available(&mut self, model: &Slider) -> bool {
        if model.disabled {
            self.blur();
        }
        !model.disabled && self.window_active && self.layout.visible.is_some()
    }
    pub fn pointer_move(&mut self, point: Point, model: &mut Slider) -> bool {
        self.pointer_move_with_precision(point, model, false)
    }

    pub fn set_detents(&mut self, detents: impl IntoIterator<Item = f64>, snap_radius: f64) {
        let mut clean: Vec<f64> = detents.into_iter().filter(|d| d.is_finite()).collect();
        clean.sort_by(f64::total_cmp);
        clean.dedup_by(|a, b| (*a - *b).abs() <= 1e-9);
        self.detents = clean;
        self.detent_radius = if snap_radius.is_finite() && snap_radius > 0.0 {
            snap_radius
        } else {
            0.0
        };
        self.active_detent = None;
        self.detent_triggered = None;
    }

    pub fn detents(&self) -> &[f64] {
        &self.detents
    }

    pub fn detent_radius(&self) -> f64 {
        self.detent_radius
    }

    pub fn active_detent(&self) -> Option<f64> {
        self.active_detent
    }

    pub fn take_detent_triggered(&mut self) -> Option<f64> {
        self.detent_triggered.take()
    }

    fn apply_detent(&mut self, model: &mut Slider) -> bool {
        if self.detents.is_empty() || self.detent_radius <= 0.0 {
            return false;
        }
        let range = model.range();
        let value = model.value();
        let closest = self
            .detents
            .iter()
            .copied()
            .filter(|d| {
                *d >= *range.start()
                    && *d <= *range.end()
                    && (value - *d).abs() <= self.detent_radius
            })
            .min_by(|a, b| (value - *a).abs().total_cmp(&(value - *b).abs()));
        if let Some(d) = closest {
            let changed = model.set(d);
            if self.active_detent != Some(d) {
                self.active_detent = Some(d);
                self.detent_triggered = Some(d);
            }
            changed
        } else {
            self.active_detent = None;
            false
        }
    }

    /// Update hover and captured drag position. When `fine` is `true` (e.g. Shift held),
    /// horizontal pointer deltas move the value at fine-scrub scale (`0.1x`).
    pub fn pointer_move_with_precision(
        &mut self,
        point: Point,
        model: &mut Slider,
        fine: bool,
    ) -> bool {
        if model.disabled {
            let changed = self.captured || self.hovered || self.focused;
            self.blur();
            return changed;
        }

        let hovered = self.window_active
            && !model.disabled
            && self.hit_rect().is_some_and(|r| r.contains(point));
        let mut changed = std::mem::replace(&mut self.hovered, hovered) != hovered;
        if self.captured && (!self.window_active || model.disabled) {
            self.cancel();
        }
        if self.captured && self.window_active && !model.disabled {
            if fine && self.layout.track.size.width > 0.0 && point.x.is_finite() {
                self.active_detent = None;
                let prev_x = self.last_drag_x.replace(point.x).unwrap_or(point.x);
                let dt = (f64::from(point.x - prev_x) / f64::from(self.layout.track.size.width))
                    * Self::FINE_SCRUB_FACTOR;
                if dt.is_finite() {
                    self.fine_t = (self.fine_t + dt).clamp(0.0, 1.0);
                    let range = model.range();
                    let next = *range.start() * (1.0 - self.fine_t) + *range.end() * self.fine_t;
                    changed |= model.set(next);
                }
            } else {
                if fine {
                    self.active_detent = None;
                }
                changed |= model.drag(point.x, self.layout.track);
                if !fine {
                    changed |= self.apply_detent(model);
                }
                self.last_drag_x = Some(point.x);
                self.fine_t = model.normalized_value();
            }
        }
        changed
    }
    pub fn pointer_down(&mut self, point: Point, model: &mut Slider) -> bool {
        // Availability observations end the current gesture even before paint.
        if model.disabled {
            self.blur();
            return false;
        }

        if !self.window_active
            || model.disabled
            || !self.hit_rect().is_some_and(|r| r.contains(point))
        {
            return false;
        }
        self.captured = true;
        self.focused = true;
        self.focus_visible = false;
        model.drag(point.x, self.layout.track);
        self.apply_detent(model);
        self.last_drag_x = Some(point.x);
        self.fine_t = model.normalized_value();
        true
    }
    pub fn pointer_up(&mut self, _point: Point, model: &Slider) -> bool {
        // Availability observations end the current gesture even before paint.
        if model.disabled {
            self.blur();
            return false;
        }

        let captured = std::mem::replace(&mut self.captured, false);
        captured && self.window_active && !model.disabled
    }
    pub fn key(&mut self, key: ControlKey, down: bool, model: &mut Slider) -> bool {
        // Availability observations end the current gesture even before paint.
        if model.disabled {
            self.blur();
            return false;
        }

        if !self.focused || !self.window_active {
            return false;
        }
        if !down {
            return matches!(
                key,
                ControlKey::Left
                    | ControlKey::Right
                    | ControlKey::Up
                    | ControlKey::Down
                    | ControlKey::Home
                    | ControlKey::End
            );
        }
        if matches!(
            key,
            ControlKey::Left
                | ControlKey::Right
                | ControlKey::Up
                | ControlKey::Down
                | ControlKey::Home
                | ControlKey::End
        ) {
            self.focus_visible = true;
            model.key(key)
        } else {
            false
        }
    }
    pub fn cancel(&mut self) -> bool {
        self.last_drag_x = None;
        self.active_detent = None;
        std::mem::replace(&mut self.captured, false)
    }
    pub fn layout(&self) -> SliderLayout {
        self.layout
    }
    pub fn is_focused(&self) -> bool {
        self.focused
    }
    pub fn is_captured(&self) -> bool {
        self.captured
    }
}

impl Default for SliderView {
    fn default() -> Self {
        Self {
            surface: "canvas",
            layout: SliderLayout::default(),
            clip: None,
            hovered: false,
            focused: false,
            focus_visible: false,
            captured: false,
            window_active: true,
            last_drag_x: None,
            fine_t: 0.0,
            detents: Vec::new(),
            detent_radius: 0.0,
            active_detent: None,
            detent_triggered: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RadioGroupLayout {
    pub frame: Rect,
    pub rows: Vec<ControlFrame>,
    pub indicators: Vec<Rect>,
    pub labels: Vec<Rect>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelectionEvent {
    #[default]
    Ignored,
    Handled,
    Changed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SwitchLayout {
    pub frame: Rect,
    pub visible: Option<Rect>,
    pub toggle: ControlFrame,
    pub label: Rect,
}

#[derive(Clone, Debug)]
pub struct RadioGroupView {
    surface: &'static str,
    layout: RadioGroupLayout,
    axis: Axis,
    adaptive_axis: bool,
    effective_axis: Axis,
    content_alignment: proposal::layout::MainAxisDistribution,
    focused: Option<usize>,
    focus_visible: bool,
    hovered: Option<usize>,
    pressed: Option<usize>,
    window_active: bool,
    disabled: bool,
    error: bool,
    select_progress: Vec<ProgressTransition>,
    select_motion_initialized: bool,
    motion_now: Duration,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RadioActionState {
    axis: Axis,
    focused: Option<usize>,
    focus_visible: bool,
    pressed: Option<usize>,
    window_active: bool,
    disabled: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RadioViewDecision {
    before: RadioActionState,
    next: RadioActionState,
    pub(crate) event: SelectionEvent,
    write_focus: bool,
    write_pressed: bool,
}
impl RadioGroupView {
    /// Surface identity affects paint only, retaining original focus and armed gestures.
    pub fn set_surface(
        &mut self,
        surface: &str,
    ) -> Result<(), tekes_ui_tokens::surface_palette::SurfaceError> {
        self.surface = tekes_ui_tokens::surface_palette::canonical_surface(surface)?;
        Ok(())
    }

    /// Validation is independent of selection, focus and disabled interaction.
    /// The host supplies the explanatory message (for example through Field).
    pub fn set_error(&mut self, error: bool) {
        self.error = error;
    }
    pub fn error(&self) -> bool {
        self.error
    }
    pub fn new() -> Self {
        Self::default()
    }
    /// Change the layout direction and discard geometry and gesture state from
    /// the previous arrangement. Selection remains in the original model.
    /// Explicitly setting an axis disables adaptive orientation.
    pub fn set_axis(&mut self, axis: Axis) {
        if self.axis != axis || self.adaptive_axis || self.effective_axis != axis {
            self.axis = axis;
            self.adaptive_axis = false;
            self.effective_axis = axis;
            self.clear_content_layout();
        }
    }
    pub fn axis(&self) -> Axis {
        self.axis
    }
    /// Enable or disable adaptive orientation (horizontal when all options fit on
    /// one line without wrapping, vertical otherwise). Disabled by default so
    /// explicit `Axis` callers keep their exact layout contract.
    pub fn set_adaptive_axis(&mut self, adaptive: bool) {
        if self.adaptive_axis != adaptive {
            self.adaptive_axis = adaptive;
            self.effective_axis = if adaptive {
                Axis::Horizontal
            } else {
                self.axis
            };
            self.clear_content_layout();
        }
    }
    pub fn adaptive_axis(&self) -> bool {
        self.adaptive_axis
    }
    pub fn effective_axis(&self) -> Axis {
        if self.adaptive_axis {
            self.effective_axis
        } else {
            self.axis
        }
    }
    pub fn set_content_alignment(&mut self, alignment: proposal::layout::MainAxisDistribution) {
        if self.content_alignment != alignment {
            self.content_alignment = alignment;
            self.clear_content_layout();
        }
    }
    pub fn content_alignment(&self) -> proposal::layout::MainAxisDistribution {
        self.content_alignment
    }
    pub(crate) fn natural_width(
        text: &mut impl ButtonTextRenderer,
        model: &RadioGroup,
        labels: &[&str],
        axis: Axis,
    ) -> f32 {
        let row_gap = tekes_ui_tokens::Spacing::Snug.value();
        let indicator_size =
            proposal::metric("size", "size-icon-standard").expect("radio indicator size");
        let indicator_gap = tekes_ui_tokens::Spacing::Regular.value();
        let chrome_width = indicator_size + indicator_gap;
        if axis == Axis::Horizontal {
            let sum: f32 = (0..model.len())
                .map(|index| {
                    let label = labels.get(index).copied().unwrap_or("");
                    (text
                        .measure(label, proposal::TextRole::UiBody, f32::MAX)
                        .width
                        .max(0.)
                        + chrome_width)
                        .max(56.)
                })
                .sum();
            sum + row_gap * model.len().saturating_sub(1) as f32
        } else {
            (0..model.len())
                .map(|index| {
                    let label = labels.get(index).copied().unwrap_or("");
                    text.measure(label, proposal::TextRole::UiBody, f32::MAX)
                        .width
                        .max(0.)
                        + chrome_width
                })
                .fold(0., f32::max)
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn measured_layout_aligned(
        text: &mut impl ButtonTextRenderer,
        model: &RadioGroup,
        bounds: Rect,
        clip: Option<Rect>,
        labels: &[&str],
        axis: Axis,
        adaptive_axis: bool,
        alignment: proposal::layout::MainAxisDistribution,
    ) -> (RadioGroupLayout, Axis) {
        if invalid_rect(bounds) || invalid_clip(clip) {
            return (RadioGroupLayout::default(), axis);
        }
        let normalized = ControlFrame::new(bounds, clip).frame();
        let minimum =
            proposal::metric("size", "size-row-height").expect("design system control row height");
        let row_gap = tekes_ui_tokens::Spacing::Snug.value();
        let pad_x = tekes_ui_tokens::Spacing::None.value();
        let indicator_size_nominal =
            proposal::metric("size", "size-icon-standard").expect("radio indicator size");
        let indicator_gap = tekes_ui_tokens::Spacing::Regular.value();
        let chrome_width = pad_x + indicator_size_nominal + indicator_gap + pad_x;
        let check_horizontal = axis == Axis::Horizontal || adaptive_axis;
        let horizontal_intrinsic_widths: Vec<f32> = if check_horizontal {
            (0..model.len())
                .map(|index| {
                    let label = labels.get(index).copied().unwrap_or("");
                    (text
                        .measure(label, proposal::TextRole::UiBody, f32::MAX)
                        .width
                        .max(0.)
                        + chrome_width)
                        .max(56.)
                })
                .collect()
        } else {
            Vec::new()
        };
        let horizontal_intrinsic_total = horizontal_intrinsic_widths.iter().sum::<f32>()
            + row_gap * model.len().saturating_sub(1) as f32;
        let horizontal_gap = if check_horizontal && model.len() > 1 {
            row_gap.min(normalized.size.width.max(0.) / (model.len() - 1) as f32)
        } else {
            row_gap
        };
        let gap_total = horizontal_gap * model.len().saturating_sub(1) as f32;
        // Adaptive mode switches cleanly between single-line horizontal and stacked
        // vertical; non-adaptive horizontal+End falls back only when ultra-narrow.
        let effective_axis = if adaptive_axis {
            if model.len() > 1 && horizontal_intrinsic_total > normalized.size.width + 0.01 {
                Axis::Vertical
            } else {
                Axis::Horizontal
            }
        } else if axis == Axis::Horizontal
            && alignment == proposal::layout::MainAxisDistribution::End
            && model.len() > 1
            && horizontal_intrinsic_total > normalized.size.width + 0.01
            && (normalized.size.width - gap_total).max(0.) / (model.len() as f32)
                < chrome_width + 32.0
        {
            Axis::Vertical
        } else {
            axis
        };
        let trailing = alignment == proposal::layout::MainAxisDistribution::End;
        let vertical_block_width = if effective_axis == Axis::Vertical && trailing {
            (0..model.len())
                .map(|index| {
                    let label = labels.get(index).copied().unwrap_or("");
                    text.measure(label, proposal::TextRole::UiBody, f32::MAX)
                        .width
                        .max(0.)
                        + chrome_width
                })
                .fold(0., f32::max)
                .min(normalized.size.width.max(0.))
        } else {
            normalized.size.width
        };
        let item_widths = if effective_axis == Axis::Horizontal {
            let available = normalized.size.width.max(0.);
            if horizontal_intrinsic_total <= available {
                horizontal_intrinsic_widths.clone()
            } else {
                vec![(available - gap_total).max(0.) / model.len() as f32; model.len()]
            }
        } else {
            vec![vertical_block_width; model.len()]
        };
        let mut labels_metrics = Vec::with_capacity(model.len());
        let pad_y = tekes_ui_tokens::Spacing::Tight.value() * 2.0;
        for (index, item_width) in item_widths.iter().enumerate() {
            let label = labels.get(index).copied().unwrap_or("");
            let width = (*item_width - chrome_width).max(0.);
            let measured = text
                .measure(label, proposal::TextRole::UiBody, width)
                .height;
            let first_line = text.first_line_height(label, proposal::TextRole::UiBody, width);
            let measured = measured.max(first_line).max(0.0);
            labels_metrics.push((minimum.max(measured + pad_y), measured, first_line.max(0.0)));
        }
        let rows = match effective_axis {
            Axis::Vertical => {
                let row_x = if trailing {
                    normalized.max_x() - vertical_block_width
                } else {
                    normalized.min_x()
                };
                let mut y = normalized.min_y();
                labels_metrics
                    .iter()
                    .map(|(height, _, _)| {
                        let row = ControlFrame::new(
                            Rect::new(row_x, y, vertical_block_width, *height),
                            clip,
                        );
                        y += *height + row_gap;
                        row
                    })
                    .collect::<Vec<_>>()
            }
            Axis::Horizontal => {
                let total_w = item_widths.iter().sum::<f32>() + gap_total;
                let mut x = if trailing {
                    normalized.min_x() + (normalized.size.width - total_w).max(0.)
                } else {
                    normalized.min_x()
                };
                item_widths
                    .iter()
                    .zip(&labels_metrics)
                    .map(|(width, (height, _, _))| {
                        let row = ControlFrame::new(
                            Rect::new(x, normalized.min_y(), *width, *height),
                            clip,
                        );
                        x += *width + horizontal_gap;
                        row
                    })
                    .collect::<Vec<_>>()
            }
        };
        let frame = match effective_axis {
            Axis::Vertical => Rect::new(
                if trailing {
                    normalized.max_x() - vertical_block_width
                } else {
                    normalized.min_x()
                },
                normalized.min_y(),
                vertical_block_width,
                labels_metrics
                    .iter()
                    .map(|(height, _, _)| *height)
                    .sum::<f32>()
                    + row_gap * rows.len().saturating_sub(1) as f32,
            ),
            Axis::Horizontal => {
                let total_w =
                    rows.iter().map(|row| row.frame().size.width).sum::<f32>() + gap_total;
                Rect::new(
                    if trailing {
                        normalized.min_x() + (normalized.size.width - total_w).max(0.)
                    } else {
                        normalized.min_x()
                    },
                    normalized.min_y(),
                    total_w,
                    labels_metrics
                        .iter()
                        .map(|(height, _, _)| *height)
                        .fold(0., f32::max),
                )
            }
        };
        let mut indicators = Vec::with_capacity(rows.len());
        let mut label_slots = Vec::with_capacity(rows.len());
        for (index, row) in rows.iter().enumerate() {
            let r = row.frame();
            let (_, measured, first_line) = labels_metrics[index];
            // Text is vertically centered as a paragraph in its row. Align
            // the control to the first line box, not the paragraph midpoint.
            let first_line_center = r.min_y() + (r.size.height - measured) * 0.5 + first_line * 0.5;
            let indicator_size = indicator_size_nominal.min(r.size.width.max(0.));
            let indicator_x = r.min_x() + pad_x.min((r.size.width - indicator_size).max(0.) * 0.5);
            let indicator = Rect::new(
                indicator_x,
                first_line_center - indicator_size * 0.5,
                indicator_size,
                indicator_size,
            );
            let label_start =
                (pad_x + indicator_size_nominal + indicator_gap).min(r.size.width.max(0.));
            let label = Rect::new(
                r.min_x() + label_start,
                r.min_y(),
                (r.size.width - chrome_width).max(0.),
                r.size.height,
            );
            indicators.push(indicator);
            label_slots.push(label);
        }
        (
            RadioGroupLayout {
                frame,
                rows,
                indicators,
                labels: label_slots,
            },
            effective_axis,
        )
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn measure_content_aligned(
        text: &mut impl ButtonTextRenderer,
        model: &RadioGroup,
        width: f32,
        labels: &[&str],
        axis: Axis,
        adaptive_axis: bool,
        alignment: proposal::layout::MainAxisDistribution,
    ) -> Size {
        Self::measured_layout_aligned(
            text,
            model,
            Rect::new(0., 0., width, 0.),
            None,
            labels,
            axis,
            adaptive_axis,
            alignment,
        )
        .0
        .frame
        .size
    }
    pub(crate) fn arrange_content(
        &mut self,
        text: &mut impl ButtonTextRenderer,
        model: &RadioGroup,
        bounds: Rect,
        clip: Option<Rect>,
        labels: &[&str],
    ) -> RadioGroupLayout {
        let (layout, effective_axis) = Self::measured_layout_aligned(
            text,
            model,
            bounds,
            clip,
            labels,
            self.axis,
            self.adaptive_axis,
            self.content_alignment,
        );
        self.layout = layout;
        self.effective_axis = effective_axis;
        if self
            .focused
            .is_some_and(|i| i >= model.len() || !model.is_enabled(i))
        {
            self.focused = model
                .selected
                .filter(|i| model.is_enabled(*i))
                .or_else(|| (0..model.len()).find(|i| model.is_enabled(*i)));
        }
        let all_hidden = self
            .layout
            .rows
            .iter()
            .all(|row| row.visible_frame().is_none());
        if self.disabled || self.pressed.is_some_and(|index| !model.is_enabled(index)) {
            self.cancel();
        }
        if all_hidden {
            self.blur();
        }
        if all_hidden
            || self
                .pressed
                .is_some_and(|index| rows_visibility_for(&self.layout, index).is_none())
        {
            self.cancel();
        }
        self.layout.clone()
    }
    /// Paint only the original arranged geometry, without a second reconciliation.
    pub(crate) fn paint_content(
        &mut self,
        scene: &mut Scene,
        text: &mut impl ButtonTextRenderer,
        model: &RadioGroup,
        clip: Option<Rect>,
        palette: Palette,
        labels: &[&str],
    ) {
        let count = self.layout.rows.len();
        let progresses: Vec<f32> = if let Some(context) = text.motion_context() {
            self.motion_now = self.motion_now.max(context.now);
            let prev_len = self.select_progress.len();
            self.select_progress
                .resize_with(count, ProgressTransition::default);
            let motion = motion_for("switch_thumb");
            let mut values = Vec::with_capacity(count);
            for (index, transition) in self.select_progress.iter_mut().enumerate() {
                let target = if model.selected == Some(index) {
                    1.0
                } else {
                    0.0
                };
                let v = if !self.select_motion_initialized || index >= prev_len {
                    transition.snap(target, self.motion_now)
                } else {
                    transition.retarget(target, motion, self.motion_now, context.reduced_motion)
                }
                .unwrap_or(target);
                values.push(v.clamp(0., 1.) as f32);
            }
            self.select_motion_initialized = true;
            if self.needs_animation() {
                text.request_animation_frame();
            }
            values
        } else if self.needs_animation() {
            let prev_len = self.select_progress.len();
            self.select_progress
                .resize_with(count, ProgressTransition::default);
            (0..count)
                .map(|index| {
                    let target = if model.selected == Some(index) {
                        1.0
                    } else {
                        0.0
                    };
                    if index >= prev_len {
                        let _ = self.select_progress[index].snap(target, self.motion_now);
                        target as f32
                    } else {
                        self.select_progress[index]
                            .snap(target, self.motion_now)
                            .unwrap_or(target)
                            .clamp(0., 1.) as f32
                    }
                })
                .collect()
        } else {
            (0..count)
                .map(|index| {
                    if model.selected == Some(index) {
                        1.
                    } else {
                        0.
                    }
                })
                .collect()
        };

        for (index, row) in self.layout.rows.iter().enumerate() {
            let indicator = self.layout.indicators[index];
            let label = self.layout.labels[index];
            if row.visible_frame().is_some() {
                if let Some(clip) = clip {
                    scene.push_clip(clip);
                }
                let focused = self.focused == Some(index) && self.window_active && !self.disabled;
                let state = ControlState {
                    error: self.error,
                    selected: model.selected == Some(index),
                    disabled: self.disabled || !model.is_enabled(index),
                    hovered: self.hovered == Some(index),
                    pressed: self.pressed == Some(index),
                    focused,
                    focus_visible: focused && self.focus_visible,
                    ..Default::default()
                };
                radio_on_surface_with_progress(
                    scene,
                    indicator,
                    palette,
                    state,
                    self.surface,
                    progresses[index],
                );
                let label_visible = ControlFrame::new(label, row.visible_frame()).visible_frame();
                if let Some(label_clip) = label_visible {
                    scene.push_clip(label_clip);
                    text.draw(
                        scene,
                        labels.get(index).copied().unwrap_or(""),
                        proposal::TextRole::UiBody,
                        label,
                        ButtonTextAlign::Leading,
                        if state.disabled {
                            tekes_ui_tokens::surface_palette::resolve_surface(
                                palette,
                                self.surface,
                                "content",
                                "disabled",
                            )
                            .expect("Radio disabled label surface")
                            .text
                        } else {
                            crate::paint::choice_label_color(palette, self.surface, state)
                        },
                    );
                    scene.pop_clip();
                }
                if clip.is_some() {
                    scene.pop_clip();
                }
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        scene: &mut Scene,
        text: &mut impl ButtonTextRenderer,
        model: &RadioGroup,
        bounds: Rect,
        clip: Option<Rect>,
        palette: Palette,
        labels: &[&str],
    ) -> RadioGroupLayout {
        self.arrange_content(text, model, bounds, clip, labels);
        self.paint_content(scene, text, model, clip, palette, labels);
        self.layout.clone()
    }
    pub(crate) fn clear_content_layout(&mut self) {
        self.blur();
        self.layout = RadioGroupLayout::default();
    }
    fn action_state(&self) -> RadioActionState {
        RadioActionState {
            axis: self.axis,
            focused: self.focused,
            focus_visible: self.focus_visible,
            pressed: self.pressed,
            window_active: self.window_active,
            disabled: self.disabled,
        }
    }
    pub(crate) fn prepare_content_focus(
        &self,
        model: &RadioGroup,
        index: Option<usize>,
        visible: bool,
    ) -> RadioViewDecision {
        let before = self.action_state();
        let mut next = before;
        next.focused = if self.disabled {
            None
        } else {
            index
                .filter(|i| *i < model.len() && model.is_enabled(*i))
                .or(model.selected.filter(|i| model.is_enabled(*i)))
                .or_else(|| (0..model.len()).find(|i| model.is_enabled(*i)))
        };
        let write_pressed = next.focused != before.focused || self.disabled;
        if write_pressed {
            next.pressed = None;
        }
        next.focus_visible = next.focused.is_some() && visible;
        RadioViewDecision {
            before,
            next,
            event: SelectionEvent::Handled,
            write_focus: true,
            write_pressed,
        }
    }
    pub(crate) fn prepare_content_down(
        &self,
        point: Point,
        model: &RadioGroup,
    ) -> RadioViewDecision {
        let before = self.action_state();
        let mut next = before;
        let mut write_focus = false;
        let mut write_pressed = false;
        if next.pressed.is_some_and(|i| !model.is_enabled(i)) {
            next.pressed = None;
            write_pressed = true;
        }
        let event = if !self.window_active {
            SelectionEvent::Ignored
        } else if let Some(i) = self.layout.rows.iter().position(|r| r.contains(point)) {
            if !self.disabled && model.is_enabled(i) {
                next.pressed = Some(i);
                next.focused = Some(i);
                next.focus_visible = false;
                write_focus = true;
                write_pressed = true;
            }
            SelectionEvent::Handled
        } else {
            SelectionEvent::Ignored
        };
        RadioViewDecision {
            before,
            next,
            event,
            write_focus,
            write_pressed,
        }
    }
    pub(crate) fn prepare_content_press(
        &self,
        model: &RadioGroup,
        index: usize,
    ) -> RadioViewDecision {
        let mut decision = self.prepare_content_focus(model, Some(index), true);
        decision.next.pressed = None;
        decision.write_pressed = true;
        decision
    }
    pub(crate) fn apply_content_action(&mut self, decision: RadioViewDecision) {
        // Final validation precedes Host focus hooks. Consume the original next
        // state; a hook may have focused the owner, but cannot invalidate it.
        // Preserve hook writes for fields the original event did not write.
        if decision.write_focus {
            self.focused = decision.next.focused;
            self.focus_visible = decision.next.focus_visible;
        }
        if decision.write_pressed {
            self.pressed = decision.next.pressed;
        }
    }
    pub fn focus(&mut self, model: &RadioGroup, index: Option<usize>, focus_visible: bool) {
        let decision = self.prepare_content_focus(model, index, focus_visible);
        if self.disabled {
            self.hovered = None;
        }
        self.apply_content_action(decision);
    }
    pub fn blur(&mut self) {
        self.focused = None;
        self.focus_visible = false;
        self.hovered = None;
        self.cancel();
    }
    pub fn needs_animation(&self) -> bool {
        self.select_progress
            .iter()
            .any(ProgressTransition::needs_animation)
    }
    pub fn set_window_active(&mut self, active: bool) {
        self.window_active = active;
        if !active {
            self.blur();
            for transition in &mut self.select_progress {
                let target = transition.target();
                let _ = transition.snap(target, self.motion_now);
            }
        }
    }
    pub fn set_disabled(&mut self, disabled: bool) {
        self.disabled = disabled;
        if disabled {
            self.cancel();
            self.focus_visible = false;
            self.focused = None;
        }
    }
    pub fn pointer_move(&mut self, point: Point) -> bool {
        let next = (self.window_active && !self.disabled)
            .then(|| self.layout.rows.iter().position(|row| row.contains(point)))
            .flatten();
        let changed = self.hovered != next;
        self.hovered = next;
        changed
    }
    pub fn pointer_down(&mut self, point: Point, model: &RadioGroup) -> SelectionEvent {
        let decision = self.prepare_content_down(point, model);
        let event = decision.event;
        self.apply_content_action(decision);
        event
    }
    pub fn pointer_up(&mut self, point: Point, model: &mut RadioGroup) -> SelectionEvent {
        let Some(index) = self.pressed.take() else {
            return SelectionEvent::Ignored;
        };
        if self.disabled || !self.window_active {
            return SelectionEvent::Handled;
        }
        if self
            .layout
            .rows
            .get(index)
            .is_some_and(|row| row.contains(point))
        {
            if model.select(index) {
                SelectionEvent::Changed
            } else {
                SelectionEvent::Handled
            }
        } else {
            SelectionEvent::Handled
        }
    }
    pub fn key(&mut self, key: ControlKey, down: bool, model: &mut RadioGroup) -> SelectionEvent {
        // A disabled or removed captured row cannot revive on a later release.
        if self.pressed.is_some_and(|index| !model.is_enabled(index)) {
            self.cancel();
        }

        if !self.window_active || self.focused.is_none() {
            return SelectionEvent::Ignored;
        }
        if self.disabled {
            return if matches!(
                key,
                ControlKey::Left
                    | ControlKey::Right
                    | ControlKey::Up
                    | ControlKey::Down
                    | ControlKey::Home
                    | ControlKey::End
                    | ControlKey::Space
            ) {
                SelectionEvent::Handled
            } else {
                SelectionEvent::Ignored
            };
        }
        let navigation = matches!(
            key,
            ControlKey::Left
                | ControlKey::Right
                | ControlKey::Up
                | ControlKey::Down
                | ControlKey::Home
                | ControlKey::End
        );
        let nav_axis = if self.adaptive_axis {
            self.effective_axis
        } else {
            self.axis
        };
        let navigation = match nav_axis {
            Axis::Vertical => navigation,
            Axis::Horizontal => matches!(
                key,
                ControlKey::Left | ControlKey::Right | ControlKey::Home | ControlKey::End
            ),
        };
        if !down {
            return if navigation || key == ControlKey::Space {
                SelectionEvent::Handled
            } else {
                SelectionEvent::Ignored
            };
        }
        if navigation {
            self.focus_visible = true;
            let previous = model.selected;
            model.key_from(key, self.focused);
            let changed = model.selected != previous;
            if self.focused != model.selected {
                self.cancel();
            }
            self.focused = model.selected;
            return if changed {
                SelectionEvent::Changed
            } else {
                SelectionEvent::Handled
            };
        }
        if key == ControlKey::Space {
            self.focus_visible = true;
            return if self.focused.is_some_and(|i| model.select(i)) {
                SelectionEvent::Changed
            } else {
                SelectionEvent::Handled
            };
        }
        SelectionEvent::Ignored
    }
    pub fn cancel(&mut self) -> bool {
        self.pressed.take().is_some()
    }
    pub fn focused(&self) -> Option<usize> {
        self.focused
    }
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }
    pub fn layout(&self) -> &RadioGroupLayout {
        &self.layout
    }
}

impl Default for RadioGroupView {
    fn default() -> Self {
        Self {
            surface: "canvas",
            layout: RadioGroupLayout::default(),
            axis: Axis::Vertical,
            adaptive_axis: false,
            effective_axis: Axis::Vertical,
            content_alignment: proposal::layout::MainAxisDistribution::Start,
            focused: None,
            focus_visible: false,
            hovered: None,
            pressed: None,
            window_active: true,
            disabled: false,
            error: false,
            select_progress: Vec::new(),
            select_motion_initialized: false,
            motion_now: Duration::default(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct SwitchView {
    pub(crate) mini: Option<MiniSwitch>,
    pub(crate) inline_size: Option<crate::ButtonSize>,
    pub(crate) intrinsic_width: bool,
    surface: &'static str,
    error: bool,
    placement: ControlFrame,
    row_visible: Option<Rect>,
    hovered: bool,
    focused: bool,
    focus_visible: bool,
    pointer_armed: bool,
    space_armed: bool,
    window_active: bool,
    thumb_transition: ProgressTransition,
    motion_palette: Option<(
        tekes_ui_tokens::Theme,
        tekes_ui_tokens::palette::PaletteSource,
    )>,
    motion_initialized: bool,
    motion_now: Duration,
    motion_suspended: bool,
}
impl SwitchView {
    /// Intrinsic track width of the shared Switch control.
    pub const TRACK_WIDTH: f32 = 36.0;
    pub(crate) const TRACK_HEIGHT: f32 = 20.0;
    pub(crate) const TARGET_WIDTH: f32 = 48.0;

    fn target_width(&self) -> f32 {
        if self.mini.is_some() {
            self.track_size().width
        } else {
            Self::TARGET_WIDTH
        }
    }

    fn minimum_height(&self, text: &mut (impl ButtonTextRenderer + ?Sized)) -> f32 {
        match self.inline_size {
            Some(size) => {
                let role = proposal::TextRole::UiBody;
                let scale = crate::button_typography_scale(text, role);
                let line = text.first_line_height("M", role, f32::MAX);
                (size.minimum_height() * scale).max(line + 2. * size.vertical_inset(role) * scale)
            }
            None => proposal::metric("size", "size-row-height").expect("switch row height"),
        }
    }

    fn track_size(&self) -> Size {
        if self.mini.is_some() {
            Size::new(36., 16.)
        } else {
            Size::new(Self::TRACK_WIDTH, Self::TRACK_HEIGHT)
        }
    }

    fn label_offset(&self) -> f32 {
        self.track_size().width + tekes_ui_tokens::Spacing::Regular.value()
    }

    pub(crate) fn measure_labeled_intrinsic(
        &self,
        text: &mut (impl ButtonTextRenderer + ?Sized),
        label: &str,
    ) -> Size {
        let min_row = self.minimum_height(text);
        if label.is_empty() {
            return Size::new(self.target_width(), min_row);
        }
        let pad_y = tekes_ui_tokens::Spacing::Tight.value() * 2.0;
        let measured = text.measure(label, proposal::TextRole::UiBody, f32::MAX);
        let first_line = text.first_line_height(label, proposal::TextRole::UiBody, f32::MAX);
        let row_height = min_row.max(measured.height.max(first_line).max(0.0) + pad_y);
        Size::new(self.label_offset() + measured.width.max(0.0), row_height)
    }

    pub(crate) fn measure_labeled(
        &self,
        text: &mut (impl ButtonTextRenderer + ?Sized),
        label: &str,
        max_width: f32,
    ) -> Size {
        let min_row = self.minimum_height(text);
        if label.is_empty() {
            let clamped_width = if max_width.is_nan() {
                0.0
            } else {
                max_width.clamp(0.0, self.target_width())
            };
            return Size::new(clamped_width, min_row);
        }
        let pad_y = tekes_ui_tokens::Spacing::Tight.value() * 2.0;
        let label_width = (max_width - self.label_offset()).max(0.0);
        let measured = text.measure(label, proposal::TextRole::UiBody, label_width);
        let first_line = text.first_line_height(label, proposal::TextRole::UiBody, label_width);
        let row_height = min_row.max(measured.height.max(first_line).max(0.0) + pad_y);
        let width = if self.mini.is_some() || self.intrinsic_width {
            max_width.min(self.label_offset() + measured.width)
        } else {
            max_width
        };
        Size::new(width.max(0.0), row_height)
    }

    pub fn surface(&self) -> &'static str {
        self.surface
    }
    pub fn set_surface(
        &mut self,
        surface: &str,
    ) -> Result<(), tekes_ui_tokens::surface_palette::SurfaceError> {
        self.surface = tekes_ui_tokens::surface_palette::canonical_surface(surface)?;
        Ok(())
    }

    /// Host validation does not disable toggling or erase the current value.
    pub fn set_error(&mut self, error: bool) {
        self.error = error;
    }
    pub fn error(&self) -> bool {
        self.error
    }
    pub fn new() -> Self {
        Self::default()
    }
    pub fn render(
        &mut self,
        scene: &mut Scene,
        model: Switch,
        frame: Rect,
        clip: Option<Rect>,
        palette: Palette,
    ) -> ControlFrame {
        self.render_with_motion_context(scene, model, frame, clip, palette, None)
    }

    /// Render with explicit host-clock motion; model and hit geometry remain immediate.
    #[allow(clippy::too_many_arguments)]
    pub fn render_animated(
        &mut self,
        scene: &mut Scene,
        model: Switch,
        frame: Rect,
        clip: Option<Rect>,
        palette: Palette,
        now: Duration,
        reduced_motion: bool,
    ) -> ControlFrame {
        self.render_with_motion_context(
            scene,
            model,
            frame,
            clip,
            palette,
            Some(ControlMotionContext {
                now,
                reduced_motion,
            }),
        )
    }

    fn render_with_motion_context(
        &mut self,
        scene: &mut Scene,
        model: Switch,
        frame: Rect,
        clip: Option<Rect>,
        palette: Palette,
        context: Option<ControlMotionContext>,
    ) -> ControlFrame {
        if invalid_rect(frame) || invalid_clip(clip) {
            self.placement = ControlFrame::default();
            self.row_visible = None;
            self.blur();
            let _ = self
                .thumb_transition
                .snap(if model.checked { 1.0 } else { 0.0 }, self.motion_now);
            return self.placement;
        }
        if model.disabled {
            self.blur();
        }
        self.placement = model.layout(frame, clip);
        self.row_visible = self.placement.visible_frame();
        if self.placement.visible_frame().is_some() {
            if let Some(clip) = clip {
                scene.push_clip(clip);
            }
            let state = ControlState {
                error: self.error,
                selected: model.checked,
                disabled: model.disabled,
                hovered: self.hovered,
                pressed: (self.pointer_armed && self.hovered) || self.space_armed,
                focused: self.focused && self.window_active,
                focus_visible: self.focus_visible,
                ..Default::default()
            };
            if let Some(context) = context {
                let progress =
                    self.prepare_thumb_progress(model.checked, model.disabled, palette, context);
                let _ = switch_on_surface_with_thumb_progress(
                    scene,
                    self.placement.frame(),
                    palette,
                    state,
                    progress,
                    self.surface,
                );
            } else {
                let _ = self
                    .thumb_transition
                    .snap(if model.checked { 1.0 } else { 0.0 }, self.motion_now);
                let _ =
                    switch_on_surface(scene, self.placement.frame(), palette, state, self.surface);
            }
            if clip.is_some() {
                scene.pop_clip();
            }
        }
        if self.placement.visible_frame().is_none() || model.disabled {
            if self.placement.visible_frame().is_none() {
                self.blur();
                let _ = self
                    .thumb_transition
                    .snap(f64::from(model.checked as u8), self.motion_now);
            } else {
                self.cancel();
            }
        }
        self.placement
    }
    #[allow(clippy::too_many_arguments)]
    pub fn render_labeled(
        &mut self,
        scene: &mut Scene,
        text: &mut impl ButtonTextRenderer,
        model: Switch,
        frame: Rect,
        clip: Option<Rect>,
        palette: Palette,
        label_text: &str,
    ) -> SwitchLayout {
        let context = text.motion_context();
        self.render_labeled_with_motion_context(
            scene, text, model, frame, clip, palette, label_text, context,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_labeled_animated(
        &mut self,
        scene: &mut Scene,
        text: &mut impl ButtonTextRenderer,
        model: Switch,
        frame: Rect,
        clip: Option<Rect>,
        palette: Palette,
        label_text: &str,
        now: Duration,
        reduced_motion: bool,
    ) -> SwitchLayout {
        self.render_labeled_with_motion_context(
            scene,
            text,
            model,
            frame,
            clip,
            palette,
            label_text,
            Some(ControlMotionContext {
                now,
                reduced_motion,
            }),
        )
    }

    fn prepare_thumb_progress(
        &mut self,
        checked: bool,
        disabled: bool,
        palette: Palette,
        context: ControlMotionContext,
    ) -> f32 {
        self.motion_now = context.now;
        let palette_key = (palette.theme, palette.source());
        let palette_changed = self
            .motion_palette
            .is_some_and(|previous| previous != palette_key);
        self.motion_palette = Some(palette_key);
        let target = if checked { 1.0 } else { 0.0 };
        let initialize = !self.motion_initialized;
        self.motion_initialized = true;
        let value = if initialize || palette_changed || disabled || self.motion_suspended {
            self.thumb_transition.snap(target, context.now)
        } else {
            self.thumb_transition.retarget(
                target,
                motion_for("switch_thumb"),
                context.now,
                context.reduced_motion,
            )
        }
        .unwrap_or_else(|_| self.thumb_transition.value());
        value.clamp(0.0, 1.0) as f32
    }

    pub fn needs_animation(&self) -> bool {
        self.thumb_transition.needs_animation()
    }

    /// Advance the thumb presentation using a host monotonic timestamp.
    pub fn tick(&mut self, now: Duration) -> bool {
        self.motion_now = now;
        let before = self.thumb_transition.value();
        let _ = self.thumb_transition.advance(now);
        before != self.thumb_transition.value()
    }

    /// Apply the host reduced-motion preference immediately.
    pub fn set_reduced_motion(&mut self, reduced: bool, now: Duration, model: &Switch) -> bool {
        self.motion_now = now;
        let before = self.thumb_transition.value();
        let _ = self.thumb_transition.set_reduced_motion(reduced, now);
        if reduced {
            let _ = self
                .thumb_transition
                .snap(if model.checked { 1.0 } else { 0.0 }, now);
        }
        before != self.thumb_transition.value()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_labeled_with_motion_context(
        &mut self,
        scene: &mut Scene,
        text: &mut impl ButtonTextRenderer,
        model: Switch,
        frame: Rect,
        clip: Option<Rect>,
        palette: Palette,
        label_text: &str,
        context: Option<ControlMotionContext>,
    ) -> SwitchLayout {
        if invalid_rect(frame) || invalid_clip(clip) {
            self.placement = ControlFrame::default();
            self.row_visible = None;
            self.blur();
            let _ = self
                .thumb_transition
                .snap(if model.checked { 1.0 } else { 0.0 }, self.motion_now);
            return SwitchLayout::default();
        }
        if model.disabled {
            self.blur();
        }
        let min_row = self.minimum_height(text);
        let pad_y = tekes_ui_tokens::Spacing::Tight.value() * 2.0;
        let label_offset = self.label_offset();
        let label_width = (frame.size.width - label_offset).max(0.0);
        let (measured_size, first_line) = if label_text.is_empty() {
            (Size::default(), 0.0)
        } else {
            (
                text.measure(label_text, proposal::TextRole::UiBody, label_width),
                text.first_line_height(label_text, proposal::TextRole::UiBody, label_width),
            )
        };
        let measured = measured_size.height;
        let row_height = min_row.max(measured.max(first_line).max(0.0) + pad_y);
        let outer = ControlFrame::new(
            Rect::new(frame.min_x(), frame.min_y(), frame.size.width, row_height),
            clip,
        );
        let normalized = outer.frame();
        let first_line_center = if label_text.is_empty() {
            normalized.center().y
        } else {
            normalized.min_y()
                + (normalized.size.height - measured.max(first_line).max(0.0)) * 0.5
                + first_line.max(0.0) * 0.5
        };
        let optical_y = if label_text.is_empty() || self.inline_size.is_some() {
            0.0
        } else {
            1.0
        };
        let track = self.track_size();
        let target_width = self.target_width().min(normalized.size.width);
        let inset = if label_text.is_empty() {
            (target_width - track.width).max(0.0) * 0.5
        } else {
            0.0
        };
        let toggle_frame = Rect::new(
            normalized.min_x() + inset,
            first_line_center + optical_y - track.height * 0.5,
            track.width,
            track.height,
        );
        let paint_clip = match (clip, outer.visible_frame()) {
            (_, None) => Some(Rect::default()),
            (_, visible) if self.mini.is_some() => visible,
            (Some(clip), Some(_)) => Some(clip),
            (None, Some(_)) => None,
        };
        self.placement = ControlFrame::new(toggle_frame, paint_clip);
        let hit_frame = if label_text.is_empty() {
            Rect::new(
                normalized.min_x(),
                normalized.min_y(),
                target_width,
                normalized.size.height,
            )
        } else if self.mini.is_some() {
            let hit_width =
                (label_offset + measured_size.width.max(0.0)).min(normalized.size.width);
            Rect::new(
                normalized.min_x(),
                normalized.min_y(),
                hit_width,
                normalized.size.height,
            )
        } else {
            normalized
        };
        self.row_visible = ControlFrame::new(hit_frame, paint_clip)
            .visible_frame()
            .filter(|_| !label_text.is_empty() || self.placement.visible_frame().is_some());
        if self.placement.visible_frame().is_some() {
            if let Some(clip) = paint_clip {
                scene.push_clip(clip);
            }
            let state = ControlState {
                error: self.error,
                selected: model.checked,
                disabled: model.disabled,
                hovered: self.hovered,
                pressed: (self.pointer_armed && self.hovered) || self.space_armed,
                focused: self.focused && self.window_active,
                focus_visible: self.focus_visible,
                ..Default::default()
            };
            let progress = if let Some(context) = context {
                self.prepare_thumb_progress(model.checked, model.disabled, palette, context)
            } else {
                let endpoint = f64::from(model.checked as u8);
                let _ = self.thumb_transition.snap(endpoint, self.motion_now);
                endpoint as f32
            };
            let _ = switch_with_presentation(
                scene,
                self.placement.frame(),
                palette,
                state,
                progress,
                self.surface,
                self.mini,
            );
            if self.needs_animation() {
                text.request_animation_frame();
            }
            if paint_clip.is_some() {
                scene.pop_clip();
            }
        }
        let label = Rect::new(
            normalized.min_x() + label_offset,
            normalized.min_y(),
            (normalized.size.width - label_offset).max(0.0),
            normalized.size.height,
        );
        let label_visible = outer
            .visible_frame()
            .and_then(|visible| ControlFrame::new(label, Some(visible)).visible_frame());
        if let Some(label_clip) = label_visible {
            let ink = tekes_ui_tokens::surface_palette::resolve_surface(
                palette,
                self.surface,
                "content",
                if model.disabled { "disabled" } else { "rest" },
            )
            .expect("Design System label text")
            .text;
            scene.push_clip(label_clip);
            text.draw(
                scene,
                label_text,
                proposal::TextRole::UiBody,
                label,
                ButtonTextAlign::Leading,
                ink,
            );
            scene.pop_clip();
        }
        if self.row_visible.is_none() {
            self.blur();
            let _ = self
                .thumb_transition
                .snap(if model.checked { 1.0 } else { 0.0 }, self.motion_now);
        } else if model.disabled {
            self.cancel();
        }
        SwitchLayout {
            frame: normalized,
            visible: outer.visible_frame(),
            toggle: self.placement,
            label,
        }
    }
    pub fn focus(&mut self, focus_visible: bool) {
        self.focused = true;
        self.focus_visible = focus_visible;
    }
    pub fn blur(&mut self) {
        self.focused = false;
        self.focus_visible = false;
        self.cancel();
        self.hovered = false;
        let _ = self
            .thumb_transition
            .snap(self.thumb_transition.target(), self.motion_now);
    }
    pub fn set_window_active(&mut self, active: bool) {
        self.window_active = active;
        self.motion_suspended = !active;
        if !active {
            self.blur();
        }
    }
    fn hit_contains(&self, point: Point) -> bool {
        self.row_visible.map_or_else(
            || self.placement.contains(point),
            |rect| rect.contains(point),
        )
    }
    pub fn pointer_move(&mut self, point: Point) -> bool {
        self.pointer_move_in_region(point, true)
    }
    pub(crate) fn pointer_move_in_region(&mut self, point: Point, inside: bool) -> bool {
        let next = inside && self.window_active && self.hit_contains(point);
        let changed = self.hovered != next;
        self.hovered = next;
        changed
    }
    pub fn pointer_down(&mut self, point: Point, model: &Switch) -> bool {
        if model.disabled {
            self.cancel();
            return false;
        }

        if !self.window_active || model.disabled || self.space_armed || !self.hit_contains(point) {
            return false;
        }
        self.pointer_armed = true;
        self.hovered = true;
        self.focused = true;
        self.focus_visible = false;
        true
    }
    pub fn pointer_up(&mut self, point: Point, model: &mut Switch) -> SelectionEvent {
        self.pointer_up_in_region(point, model, true)
    }
    pub(crate) fn pointer_up_in_region(
        &mut self,
        point: Point,
        model: &mut Switch,
        inside: bool,
    ) -> SelectionEvent {
        if model.disabled {
            return if self.cancel() {
                SelectionEvent::Handled
            } else {
                SelectionEvent::Ignored
            };
        }

        if !std::mem::replace(&mut self.pointer_armed, false) {
            return SelectionEvent::Ignored;
        }
        if !self.window_active || model.disabled {
            return SelectionEvent::Handled;
        }
        if inside && self.hit_contains(point) && model.toggle() {
            SelectionEvent::Changed
        } else {
            SelectionEvent::Handled
        }
    }
    pub fn key(&mut self, key: ControlKey, down: bool, model: &mut Switch) -> SelectionEvent {
        // Availability observations terminate either old activation owner even
        // when this key belongs to a parent. Preserve normal key consumption.
        if model.disabled {
            self.cancel();
            return if self.focused && self.window_active && key == ControlKey::Space {
                SelectionEvent::Handled
            } else {
                SelectionEvent::Ignored
            };
        }
        if !self.focused || !self.window_active || key != ControlKey::Space {
            return SelectionEvent::Ignored;
        }
        if down {
            if self.pointer_armed {
                return SelectionEvent::Handled;
            }
            self.space_armed = true;
            self.focus_visible = true;
            return SelectionEvent::Handled;
        }
        if std::mem::replace(&mut self.space_armed, false) {
            if model.toggle() {
                SelectionEvent::Changed
            } else {
                SelectionEvent::Handled
            }
        } else {
            SelectionEvent::Handled
        }
    }
    pub fn cancel(&mut self) -> bool {
        let was = self.pointer_armed || self.space_armed;
        self.pointer_armed = false;
        self.space_armed = false;
        was
    }
    pub fn layout(&self) -> ControlFrame {
        self.placement
    }
    pub fn is_focused(&self) -> bool {
        self.focused
    }
}

fn rows_visibility_for(layout: &RadioGroupLayout, index: usize) -> Option<Rect> {
    layout.rows.get(index).and_then(|row| row.visible_frame())
}

impl Default for SwitchView {
    fn default() -> Self {
        Self {
            mini: None,
            inline_size: None,
            intrinsic_width: false,
            surface: "canvas",
            error: false,
            placement: ControlFrame::default(),
            row_visible: None,
            hovered: false,
            focused: false,
            focus_visible: false,
            pointer_armed: false,
            space_armed: false,
            window_active: true,
            thumb_transition: ProgressTransition::new(0.0),
            motion_palette: None,
            motion_initialized: false,
            motion_now: Duration::ZERO,
            motion_suspended: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tekes_ui_tokens::Theme;

    #[test]
    fn hidden_or_invalid_selection_layout_releases_keyboard_focus_and_capture() {
        let palette = Palette::new(Theme::LIGHT, 0).expect("registered Gallery brand");
        for (bounds, clip) in [
            (
                Rect::new(0., 0., 160., 30.),
                Some(Rect::new(500., 500., 1., 1.)),
            ),
            (Rect::new(f32::NAN, 0., 160., 30.), None),
        ] {
            let mut scene = Scene::new();
            let mut text = TestText::default();
            let mut slider = Slider::new(50., 0., 100., 5.).unwrap();
            let mut slider_view = SliderView::new();
            slider_view.render(
                &mut scene,
                slider,
                Rect::new(0., 0., 160., 30.),
                None,
                palette,
            );
            assert!(slider_view.pointer_down(Point::new(80., 15.), &mut slider));
            let before = slider.value();
            slider_view.render(&mut scene, slider, bounds, clip, palette);
            assert!(!slider_view.is_focused());
            assert!(!slider_view.is_captured());
            assert!(!slider_view.key(ControlKey::Right, true, &mut slider));
            assert_eq!(slider.value(), before);

            let mut radio = RadioGroup::new(2);
            let mut radio_view = RadioGroupView::new();
            radio_view.render(
                &mut scene,
                &mut text,
                &radio,
                Rect::new(0., 0., 160., 0.),
                None,
                palette,
                &["One", "Two"],
            );
            radio_view.focus(&radio, Some(0), true);
            radio_view.render(
                &mut scene,
                &mut text,
                &radio,
                bounds,
                clip,
                palette,
                &["One", "Two"],
            );
            assert_eq!(radio_view.focused(), None);
            assert_eq!(
                radio_view.key(ControlKey::Right, true, &mut radio),
                SelectionEvent::Ignored
            );
            assert_eq!(radio.selected, Some(0));
        }
    }

    #[test]
    fn switch_overlapping_pointer_and_space_have_one_activation_owner() {
        let mut scene = Scene::new();
        let mut model = Switch::default();
        let mut view = SwitchView::new();
        view.render(
            &mut scene,
            model,
            Rect::new(0., 0., 48., 26.),
            None,
            Palette::new(Theme::LIGHT, 0).expect("registered Gallery brand"),
        );
        let inside = Point::new(12., 12.);
        assert!(view.pointer_down(inside, &model));
        view.key(ControlKey::Space, true, &mut model);
        assert_eq!(view.pointer_up(inside, &mut model), SelectionEvent::Changed);
        assert_eq!(
            view.key(ControlKey::Space, false, &mut model),
            SelectionEvent::Handled
        );
        assert!(model.checked);
        view.key(ControlKey::Space, true, &mut model);
        assert!(!view.pointer_down(inside, &model));
        assert_eq!(view.pointer_up(inside, &mut model), SelectionEvent::Ignored);
        assert_eq!(
            view.key(ControlKey::Space, false, &mut model),
            SelectionEvent::Changed
        );
        assert!(!model.checked);
        assert_eq!(
            view.key(ControlKey::Space, false, &mut model),
            SelectionEvent::Handled
        );
    }

    #[test]
    fn radio_disabling_an_armed_row_cancels_even_after_reenable() {
        let mut scene = Scene::new();
        let mut text = TestText::default();
        let mut model = RadioGroup::new(2);
        let mut view = RadioGroupView::new();
        let palette = Palette::new(Theme::LIGHT, 0).expect("registered Gallery brand");
        let bounds = Rect::new(0., 0., 160., 0.);
        let layout = view.render(
            &mut scene,
            &mut text,
            &model,
            bounds,
            None,
            palette,
            &["One", "Two"],
        );
        let inside = layout.rows[1].frame().center();
        assert_eq!(view.pointer_down(inside, &model), SelectionEvent::Handled);
        model.set_enabled(1, false);
        view.render(
            &mut scene,
            &mut text,
            &model,
            bounds,
            None,
            palette,
            &["One", "Two"],
        );
        model.set_enabled(1, true);
        assert_eq!(view.pointer_up(inside, &mut model), SelectionEvent::Ignored);
        assert_eq!(model.selected, Some(0));
    }

    #[test]
    fn slider_view_keeps_finite_thumb_and_bounded_value_for_extreme_ranges_and_steps() {
        let palette = Palette::new(Theme::LIGHT, 0).expect("registered Gallery brand");
        let mut view = SliderView::new();
        let mut scene = Scene::new();
        let frame = Rect::new(0., 0., 160., 30.);
        let snapped = Slider::new(9.8, 0., 10., 6.).unwrap();
        assert_eq!(snapped.value(), 10.);
        let mut model = Slider::new(0., -f64::MAX, f64::MAX, 1.).unwrap();
        let layout = view.render(&mut scene, model, frame, None, palette);
        assert!(layout.thumb.min_x().is_finite());
        assert_eq!(layout.thumb.center().x, frame.center().x);
        assert!(view.pointer_down(layout.thumb.center(), &mut model));
        view.pointer_move(Point::new(layout.track.max_x(), 15.), &mut model);
        assert_eq!(model.value(), f64::MAX);
        let layout = view.render(&mut scene, model, frame, None, palette);
        assert!(layout.thumb.max_x().is_finite());
        view.pointer_move(Point::new(layout.track.min_x(), 15.), &mut model);
        assert_eq!(model.value(), -f64::MAX);
        let mut large_step = Slider::new(f64::MAX * 0.75, 0., f64::MAX, f64::MAX * 0.75).unwrap();
        view.focus(true);
        assert!(view.key(ControlKey::Right, true, &mut large_step));
        assert_eq!(large_step.value(), f64::MAX);
    }

    #[test]
    fn radio_navigation_starts_at_retained_focus_when_selection_differs() {
        let mut model = RadioGroup::new(4);
        model.set_enabled(3, false);
        let mut view = RadioGroupView::new();
        view.focus(&model, Some(2), true);
        assert_eq!(
            view.key(ControlKey::Right, true, &mut model),
            SelectionEvent::Handled
        );
        assert_eq!(model.selected, Some(0));
        assert_eq!(view.focused(), Some(0));
        assert_eq!(
            view.key(ControlKey::Home, true, &mut model),
            SelectionEvent::Handled
        );
        view.focus(&model, Some(2), true);
        assert_eq!(
            view.key(ControlKey::Left, true, &mut model),
            SelectionEvent::Changed
        );
        assert_eq!(model.selected, Some(1));
        assert_eq!(view.focused(), Some(1));
    }

    #[test]
    fn radio_unchecked_rest_surface_retains_original_indicator_packet() {
        for theme in Theme::ALL {
            for brand in [0, 1, 2] {
                let palette = Palette::new(theme, brand).expect("registered Gallery brand");
                for surface in ["canvas", "sidebar", "toolbar"] {
                    for error in [false, true] {
                        let frame = Rect::new(8., 12., 16., 16.);
                        let state = ControlState {
                            error,
                            ..Default::default()
                        };
                        let mut actual = Scene::new();
                        crate::extended::radio_on_surface_with_progress(
                            &mut actual,
                            frame,
                            palette,
                            state,
                            surface,
                            0.,
                        );
                        // The unchanged public Radio primitive is independent of
                        // the recovered Surface painter and Checkbox's packet.
                        let mut original = Scene::new();
                        crate::extended::radio_with_state(&mut original, frame, palette, state);
                        assert_eq!(actual.primitives().len(), 1);
                        assert_eq!(original.primitives().len(), 1);
                        assert_eq!(
                            format!("{actual:?}"),
                            format!("{original:?}"),
                            "{theme:?} {brand} {surface} {error}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn radio_disabled_surface_view_retains_original_boundary_marker_and_label() {
        for theme in Theme::ALL {
            for brand in [0, 1, 2] {
                let palette = Palette::new(theme, brand).expect("registered Gallery brand");
                for surface in ["canvas", "sidebar", "toolbar"] {
                    for error in [false, true] {
                        let model = RadioGroup::new(1);
                        let mut view = RadioGroupView::new();
                        view.set_surface(surface).unwrap();
                        view.set_disabled(true);
                        view.set_error(error);
                        let mut actual = Scene::new();
                        let mut text = TestText::default();
                        let layout = view.render(
                            &mut actual,
                            &mut text,
                            &model,
                            Rect::new(0., 0., 240., 48.),
                            None,
                            palette,
                            &["Choice"],
                        );
                        // The existing public primitive is an unchanged independent
                        // oracle for Radio's disabled channel roles, not Checkbox's.
                        let mut original = Scene::new();
                        crate::extended::radio_with_state(
                            &mut original,
                            layout.indicators[0],
                            palette,
                            ControlState {
                                selected: true,
                                disabled: true,
                                error,
                                ..Default::default()
                            },
                        );
                        let actual: Vec<_> = actual
                            .primitives()
                            .iter()
                            .filter_map(|p| {
                                if let tekes_ui_scene::Primitive::Quad(q) = p {
                                    Some(q)
                                } else {
                                    None
                                }
                            })
                            .collect();
                        let original: Vec<_> = original
                            .primitives()
                            .iter()
                            .filter_map(|p| {
                                if let tekes_ui_scene::Primitive::Quad(q) = p {
                                    Some(q)
                                } else {
                                    None
                                }
                            })
                            .collect();
                        assert_eq!(actual.len(), 2);
                        assert_eq!(original.len(), 2);
                        assert_eq!(
                            actual[0].border_color, original[0].border_color,
                            "{theme:?} {brand} {surface} {error}"
                        );
                        assert_eq!(
                            actual[1].fill, original[1].fill,
                            "{theme:?} {brand} {surface} {error}"
                        );
                        assert_eq!(text.inks, vec![original[1].fill]);
                    }
                }
            }
        }
    }

    #[test]
    fn selection_labels_use_disabled_semantic_ink_for_group_item_and_switch() {
        let palette = Palette::new(Theme::LIGHT, 0).expect("registered Gallery brand");
        let mut scene = Scene::new();
        let mut text = TestText::default();
        let mut model = RadioGroup::new(2);
        model.set_enabled(1, false);
        let mut view = RadioGroupView::new();
        let bounds = Rect::new(0., 0., 180., 0.);
        view.render(
            &mut scene,
            &mut text,
            &model,
            bounds,
            None,
            palette,
            &["One", "Two"],
        );
        assert_eq!(
            text.inks,
            vec![
                palette.color("primary-text").unwrap(),
                palette.color("disabled-text").unwrap()
            ]
        );
        text.inks.clear();
        view.set_disabled(true);
        view.render(
            &mut scene,
            &mut text,
            &model,
            bounds,
            None,
            palette,
            &["One", "Two"],
        );
        assert_eq!(text.inks, vec![palette.color("disabled-text").unwrap(); 2]);
        text.inks.clear();
        SwitchView::new().render_labeled(
            &mut scene,
            &mut text,
            Switch {
                checked: true,
                disabled: true,
            },
            Rect::new(0., 100., 180., 32.),
            None,
            palette,
            "Disabled",
        );
        assert_eq!(text.inks, vec![palette.color("disabled-text").unwrap()]);
    }

    #[test]
    fn switch_pointer_leaving_clears_pressed_paint_and_returning_restores_it() {
        let palette = Palette::new(Theme::LIGHT, 0).expect("registered Gallery brand");
        let mut scene = Scene::new();
        let mut view = SwitchView::new();
        let mut model = Switch::default();
        let frame = Rect::new(0., 0., 48., 26.);
        view.render(&mut scene, model, frame, None, palette);
        let inside = Point::new(12., 12.);
        assert!(view.pointer_down(inside, &model));
        let track_ink = |scene: &Scene| {
            scene
                .primitives()
                .iter()
                .find_map(|p| match p {
                    tekes_ui_scene::Primitive::Quad(quad) => Some(quad.fill),
                    _ => None,
                })
                .unwrap()
        };
        scene.clear();
        view.render(&mut scene, model, frame, None, palette);
        assert_eq!(
            track_ink(&scene),
            palette.color("c-switch-off-pressed").unwrap()
        );
        view.pointer_move(Point::new(100., 100.));
        scene.clear();
        view.render(&mut scene, model, frame, None, palette);
        assert_eq!(
            track_ink(&scene),
            palette.color("c-switch-off-ground").unwrap()
        );
        view.pointer_move(inside);
        scene.clear();
        view.render(&mut scene, model, frame, None, palette);
        assert_eq!(
            track_ink(&scene),
            palette.color("c-switch-off-pressed").unwrap()
        );
        assert_eq!(view.pointer_up(inside, &mut model), SelectionEvent::Changed);
    }

    #[test]
    fn slider_owns_clipped_drag_mapping_and_cancels_capture() {
        let mut model = Slider::new(50., 0., 100., 5.).unwrap();
        let mut view = SliderView::new();
        let mut scene = Scene::new();
        let layout = view.render(
            &mut scene,
            model,
            Rect::new(10., 10., 100., 30.),
            Some(Rect::new(20., 0., 80., 60.)),
            Palette::new(Theme::LIGHT, 0).expect("registered Gallery brand"),
        );
        assert_eq!(layout.visible, Some(Rect::new(20., 10., 80., 30.)));
        assert!(view.pointer_down(Point::new(layout.track.center().x, 20.), &mut model));
        view.pointer_move(Point::new(layout.track.max_x() + 20., 20.), &mut model);
        assert_eq!(model.value(), 100.);
        assert!(view.cancel());
        assert!(!view.pointer_up(Point::new(0., 0.), &model));
    }

    #[test]
    fn radio_runtime_owns_roving_focus_pointer_selection_and_disabled_skip() {
        let mut model = RadioGroup::new(3);
        model.set_enabled(1, false);
        let mut view = RadioGroupView::new();
        let mut scene = Scene::new();
        let mut text = TestText::default();
        let layout = view.render(
            &mut scene,
            &mut text,
            &model,
            Rect::new(0., 0., 180., 0.),
            None,
            Palette::new(Theme::LIGHT, 0).expect("registered Gallery brand"),
            &["One", "Two", "Three"],
        );
        assert_eq!(layout.rows.len(), 3);
        view.focus(&model, Some(0), true);
        assert_eq!(
            view.key(ControlKey::Right, true, &mut model),
            SelectionEvent::Changed
        );
        assert_eq!(model.selected, Some(2));
        assert_eq!(view.focused(), Some(2));
        let point = layout.rows[0].frame().center();
        assert_eq!(view.pointer_down(point, &model), SelectionEvent::Handled);
        assert_eq!(view.pointer_up(point, &mut model), SelectionEvent::Changed);
        assert_eq!(model.selected, Some(0));
    }

    #[test]
    fn switch_activates_on_matching_pointer_release_or_space_release_only() {
        let mut model = Switch::default();
        let mut view = SwitchView::new();
        let mut scene = Scene::new();
        view.render(
            &mut scene,
            model,
            Rect::new(0., 0., 48., 26.),
            None,
            Palette::new(Theme::LIGHT, 0).expect("registered Gallery brand"),
        );
        assert!(view.pointer_down(Point::new(5., 5.), &model));
        assert_eq!(
            view.pointer_up(Point::new(80., 80.), &mut model),
            SelectionEvent::Handled
        );
        assert!(!model.checked);
        view.focus(true);
        assert_eq!(
            view.key(ControlKey::Space, true, &mut model),
            SelectionEvent::Handled
        );
        assert!(!model.checked);
        assert_eq!(
            view.key(ControlKey::Space, false, &mut model),
            SelectionEvent::Changed
        );
        assert!(model.checked);
    }

    #[test]
    fn whole_radio_group_disable_preserves_model_and_rejects_pointer_and_keys() {
        let mut model = RadioGroup::new(3);
        model.select(2);
        let mut view = RadioGroupView::new();
        let mut text = TestText::default();
        let mut scene = Scene::new();
        view.focus(&model, Some(2), true);
        let layout = view.render(
            &mut scene,
            &mut text,
            &model,
            Rect::new(0., 0., 200., 0.),
            None,
            Palette::new(Theme::LIGHT, 0).expect("registered Gallery brand"),
            &["One", "Two", "Three"],
        );
        view.set_disabled(true);
        assert_eq!(
            view.key(ControlKey::Left, true, &mut model),
            SelectionEvent::Ignored
        );
        let point = layout.rows[0].frame().center();
        assert_eq!(view.pointer_down(point, &model), SelectionEvent::Handled);
        assert_eq!(model.selected, Some(2));
        view.set_disabled(false);
        assert_eq!(model.selected, Some(2));
        view.focus(&model, Some(2), false);
        assert_eq!(
            view.key(ControlKey::Right, true, &mut model),
            SelectionEvent::Changed
        );
        assert_eq!(model.selected, Some(0));
    }

    #[test]
    fn radio_focus_change_cancels_a_pointer_arm_before_late_release() {
        let mut model = RadioGroup::new(3);
        let mut view = RadioGroupView::new();
        let mut text = TestText::default();
        let mut scene = Scene::new();
        let layout = view.render(
            &mut scene,
            &mut text,
            &model,
            Rect::new(0., 0., 200., 0.),
            None,
            Palette::new(Theme::LIGHT, 0).expect("registered Gallery brand"),
            &["One", "Two", "Three"],
        );
        view.focus(&model, Some(0), false);
        let row0 = layout.rows[0].frame().center();
        assert_eq!(view.pointer_down(row0, &model), SelectionEvent::Handled);
        assert_eq!(
            view.key(ControlKey::Right, true, &mut model),
            SelectionEvent::Changed
        );
        assert_eq!(model.selected, Some(1));
        assert_eq!(view.pointer_up(row0, &mut model), SelectionEvent::Ignored);
        assert_eq!(model.selected, Some(1));

        let row1 = layout.rows[1].frame().center();
        view.pointer_down(row1, &model);
        view.focus(&model, Some(0), true);
        assert_eq!(view.pointer_up(row1, &mut model), SelectionEvent::Ignored);
        assert_eq!(model.selected, Some(1));
    }

    #[test]
    fn default_views_are_active_and_nan_or_complete_clip_never_paints_or_captures() {
        let mut slider = Slider::new(25., 0., 100., 5.).unwrap();
        let mut slider_view = SliderView::default();
        let switch = Switch::default();
        let mut switch_view = SwitchView::default();
        let mut scene = Scene::new();
        let palette = Palette::new(Theme::LIGHT, 0).expect("registered Gallery brand");
        assert_eq!(
            slider_view
                .render(
                    &mut scene,
                    slider,
                    Rect::new(f32::NAN, 2., 90., 32.),
                    None,
                    palette
                )
                .visible,
            None
        );
        assert_eq!(
            switch_view
                .render(
                    &mut scene,
                    switch,
                    Rect::new(0., 0., 48., 26.),
                    Some(Rect::new(80., 80., 10., 10.)),
                    palette
                )
                .visible_frame(),
            None
        );
        assert!(!slider_view.pointer_down(Point::new(5., 5.), &mut slider));
        assert!(!switch_view.pointer_down(Point::new(5., 5.), &switch));
    }

    #[test]
    fn switch_uses_the_button_tier_inline_and_a_full_hit_target_in_forms() {
        use crate::composition::{Button, Component, SwitchContent};
        let mut text = TestText::default();
        let available = Size::new(240., 80.);
        for compact in [false, true] {
            let mut switch = SwitchContent::new("", true).with_inline_size(compact);
            let mut button = Button::new("Edit").with_compact(compact);
            let size = switch.measure(&mut text, available).size;
            assert_eq!(size.width, SwitchView::TARGET_WIDTH);
            assert_eq!(
                size.height,
                button.measure(&mut text, available).size.height
            );
            let layout = switch.view.render_labeled(
                &mut Scene::new(),
                &mut text,
                switch.model,
                Rect::new(0., 0., size.width, size.height),
                None,
                Theme::LIGHT.into(),
                "",
            );
            assert_eq!(layout.frame.size, size);
            assert_eq!(layout.toggle.frame().center(), layout.frame.center());
        }
        let mut view = SwitchView::new();
        let mut model = Switch::default();
        let size = view.measure_labeled(&mut text, "", available.width);
        assert_eq!(size, Size::new(48., 32.));
        let layout = view.render_labeled(
            &mut Scene::new(),
            &mut text,
            model,
            Rect::new(0., 0., size.width, size.height),
            None,
            Theme::DARK.into(),
            "",
        );
        assert_eq!(layout.toggle.frame().size, Size::new(36., 20.));
        assert_eq!(layout.toggle.frame().center(), layout.frame.center());
        let edge = Point::new(2., 2.);
        assert!(!layout.toggle.contains(edge));
        assert!(view.pointer_down(edge, &model));
        assert_eq!(view.pointer_up(edge, &mut model), SelectionEvent::Changed);
        assert!(!view.pointer_down(Point::new(49., 16.), &model));
    }

    #[test]
    fn radio_and_labeled_switch_expand_for_wrapped_text_and_align_to_first_line() {
        let palette = Palette::new(Theme::LIGHT, 0).expect("registered Gallery brand");
        let mut text = TestText::default();
        let mut scene = Scene::new();
        let radio = RadioGroup::new(1);
        let mut radio_view = RadioGroupView::new();
        let radio_layout = radio_view.render(
            &mut scene,
            &mut text,
            &radio,
            Rect::new(0., 0., 90., 0.),
            None,
            palette,
            &["A long label that wraps across several lines"],
        );
        assert!(radio_layout.rows[0].frame().size.height > 32.0);
        let radio_measure = text.measure(
            "A long label that wraps across several lines",
            proposal::TextRole::UiBody,
            90.0 - proposal::metric("size", "size-icon-standard").unwrap()
                - tekes_ui_tokens::Spacing::Regular.value(),
        );
        let first_line_center = radio_layout.rows[0].frame().min_y()
            + (radio_layout.rows[0].frame().size.height - radio_measure.height) * 0.5
            + 10.0;
        assert_eq!(radio_layout.indicators[0].center().y, first_line_center);
        assert_eq!(radio_layout.indicators[0].size, Size::new(16.0, 16.0));

        // Unlabeled switch centers symmetrically without +1pt optical label bias.
        let mut unlabeled_switch = SwitchView::new();
        let unlabeled_layout = unlabeled_switch.render_labeled(
            &mut scene,
            &mut text,
            Switch::default(),
            Rect::new(0., 60., 90., 32.),
            None,
            palette,
            "",
        );
        assert_eq!(unlabeled_layout.frame.size.height, 32.0);
        assert_eq!(
            unlabeled_layout.toggle.frame().center().y,
            unlabeled_layout.frame.center().y
        );

        let switch = Switch::default();
        let mut switch_view = SwitchView::new();
        let switch_layout = switch_view.render_labeled(
            &mut scene,
            &mut text,
            switch,
            Rect::new(0., 100., 90., 32.),
            None,
            palette,
            "A long label that wraps across several lines",
        );
        assert!(switch_layout.frame.size.height > 32.0);
        let label_measure = text.measure(
            "A long label that wraps across several lines",
            proposal::TextRole::UiBody,
            90.0 - switch_view.label_offset(),
        );
        let expected_center = switch_layout.frame.min_y()
            + (switch_layout.frame.size.height - label_measure.height) * 0.5
            + 10.0
            + 1.0;
        assert_eq!(switch_layout.toggle.frame().center().y, expected_center);
    }

    #[test]
    fn disabled_or_inactive_changes_cancel_armed_controls_without_mutating_values() {
        let palette = Palette::new(Theme::LIGHT, 0).expect("registered Gallery brand");
        let mut scene = Scene::new();
        let mut slider = Slider::new(50., 0., 100., 1.).unwrap();
        let mut slider_view = SliderView::new();
        let slider_layout = slider_view.render(
            &mut scene,
            slider,
            Rect::new(0., 0., 120., 32.),
            None,
            palette,
        );
        assert!(
            slider_view.pointer_down(Point::new(slider_layout.track.center().x, 16.), &mut slider)
        );
        slider.disabled = true;
        slider_view.pointer_move(Point::new(slider_layout.track.max_x(), 16.), &mut slider);
        assert!(!slider_view.is_captured());
        assert_eq!(slider.value(), 50.);
        slider.disabled = false;
        assert!(
            slider_view.pointer_down(Point::new(slider_layout.track.center().x, 16.), &mut slider)
        );
        slider_view.set_window_active(false);
        assert!(!slider_view.is_captured());
        assert!(!slider_view.pointer_up(Point::new(slider_layout.track.max_x(), 16.), &slider));
        assert_eq!(slider.value(), 50.);

        let mut switch = Switch::default();
        let mut switch_view = SwitchView::new();
        switch_view.render(
            &mut scene,
            switch,
            Rect::new(0., 0., 48., 26.),
            None,
            palette,
        );
        assert!(switch_view.pointer_down(Point::new(5., 5.), &switch));
        switch.disabled = true;
        assert_eq!(
            switch_view.pointer_up(Point::new(5., 5.), &mut switch),
            SelectionEvent::Handled
        );
        assert!(!switch.checked);
        switch.disabled = false;
        assert!(switch_view.pointer_down(Point::new(5., 5.), &switch));
        switch_view.set_window_active(false);
        assert_eq!(
            switch_view.pointer_up(Point::new(5., 5.), &mut switch),
            SelectionEvent::Ignored
        );
        assert!(!switch.checked);
        switch_view.set_window_active(true);
        switch_view.focus(true);
        switch_view.key(ControlKey::Space, true, &mut switch);
        switch.disabled = true;
        assert_eq!(
            switch_view.key(ControlKey::Space, false, &mut switch),
            SelectionEvent::Handled
        );
        assert!(!switch.checked);
    }

    #[test]
    fn completely_hidden_radio_rows_cancel_pointer_arm_and_switch_focus_ring_uses_ancestor_clip() {
        let palette = Palette::new(Theme::LIGHT, 0).expect("registered Gallery brand");
        let mut scene = Scene::new();
        let mut text = TestText::default();
        let model = RadioGroup::new(2);
        let mut radio_view = RadioGroupView::new();
        let visible = radio_view.render(
            &mut scene,
            &mut text,
            &model,
            Rect::new(0., 0., 180., 0.),
            None,
            palette,
            &["One", "Two"],
        );
        let point = visible.rows[0].frame().center();
        radio_view.pointer_down(point, &model);
        assert!(radio_view.cancel());
        radio_view.render(
            &mut scene,
            &mut text,
            &model,
            Rect::new(0., 0., 180., 0.),
            Some(Rect::new(300., 300., 1., 1.)),
            palette,
            &["One", "Two"],
        );
        assert_eq!(
            radio_view.pointer_up(point, &mut model.clone()),
            SelectionEvent::Ignored
        );

        let switch = Switch::default();
        let mut switch_view = SwitchView::new();
        switch_view.focus(true);
        let clip = Rect::new(0., 0., 60., 26.);
        scene.clear();
        switch_view.render(
            &mut scene,
            switch,
            Rect::new(0., 0., 48., 26.),
            Some(clip),
            palette,
        );
        let clips: Vec<_> = scene
            .primitives()
            .iter()
            .filter_map(|primitive| match primitive {
                tekes_ui_scene::Primitive::PushClip(rect) => Some(*rect),
                _ => None,
            })
            .collect();
        assert!(clips.contains(&clip));
    }

    #[test]
    fn narrow_radio_and_switch_label_slots_do_not_call_text_painter_outside_the_frame() {
        let palette = Palette::new(Theme::LIGHT, 0).expect("registered Gallery brand");
        let mut scene = Scene::new();
        let mut text = TestText::default();
        let radio = RadioGroup::new(1);
        RadioGroupView::new().render(
            &mut scene,
            &mut text,
            &radio,
            Rect::new(0., 0., 24., 0.),
            None,
            palette,
            &["Too narrow"],
        );
        assert_eq!(text.draw_count, 0);

        let mut switch_view = SwitchView::new();
        switch_view.render_labeled(
            &mut scene,
            &mut text,
            Switch::default(),
            Rect::new(0., 40., switch_view.label_offset(), 32.),
            None,
            palette,
            "No label space",
        );
        assert_eq!(text.draw_count, 0);
    }

    #[derive(Default)]
    struct TestText {
        draw_count: usize,
        motion: Option<ControlMotionContext>,
        frame_requests: usize,
        inks: Vec<tekes_ui_tokens::Rgba>,
    }
    impl ButtonTextRenderer for TestText {
        fn motion_context(&self) -> Option<ControlMotionContext> {
            self.motion
        }

        fn request_animation_frame(&mut self) {
            self.frame_requests += 1;
        }

        fn measure(
            &mut self,
            text: &str,
            _: proposal::TextRole,
            max_width: f32,
        ) -> tekes_ui_scene::Size {
            let chars_per_line = (max_width / 7.).floor().max(1.);
            let lines = (text.chars().count() as f32 / chars_per_line)
                .ceil()
                .max(1.);
            tekes_ui_scene::Size::new((text.len() as f32 * 7.).min(max_width), lines * 20.)
        }
        fn first_line_height(&mut self, _: &str, _: proposal::TextRole, _: f32) -> f32 {
            20.
        }
        fn draw(
            &mut self,
            _: &mut Scene,
            _: &str,
            _: proposal::TextRole,
            _: Rect,
            _: ButtonTextAlign,
            ink: tekes_ui_tokens::Rgba,
        ) {
            self.draw_count += 1;
            self.inks.push(ink);
        }
    }

    #[test]
    fn switch_host_delivers_one_activation_per_pointer_space_and_accessibility_toggle() {
        use crate::composition::{
            AccessibilityAction, Component, ComponentId, Content, ContentAction, ContentActionKind,
            ContentActionSource, ContentEvent, ContentHost, ContentRole, SwitchContent,
        };
        use tekes_ui_tokens::Rgba;
        let mut text = TestText::default();
        let available = Size::new(200., 80.);
        let mini = |label| {
            SwitchContent::new(label, false).with_mini(Rgba::rgb8(10, 112, 252), Rgba::gray(1.))
        };
        for mut control in [
            SwitchContent::new("Memory", false),
            mini("Memory"),
            mini("").with_accessible_name("Memory"),
        ] {
            let size = control.measure(&mut text, available).size;
            let point = if control.label().is_empty() {
                assert_eq!(size, Size::new(36., 32.));
                Point::new(18., 3.) // Padding above the painted track
            } else {
                Point::new(70., 16.) // Label only
            };
            let id = ComponentId(7);
            let mut host = ContentHost::new(Content::new(id, control)).unwrap();
            host.set_action_events(true);
            let frame = Rect::new(0., 0., size.width, size.height);
            let clip = Rect::new(0., 2., size.width, size.height - 2.);
            host.render(
                &mut Scene::new(),
                &mut text,
                frame,
                clip,
                Theme::DARK.into(),
            )
            .unwrap();
            let node = &host.semantics()[0];
            assert_eq!(node.semantics.role, ContentRole::Switch);
            assert_eq!(node.semantics.name, "Memory");
            assert_eq!(node.frame, frame);
            assert_eq!(node.visible, Some(clip));
            let check = |host: &mut ContentHost, source, selected| {
                assert_eq!(
                    host.drain_actions(),
                    [ContentAction {
                        target: id,
                        kind: ContentActionKind::Activate,
                        source
                    }]
                );
                assert_eq!(host.semantics()[0].semantics.selected, selected);
            };
            let outside = Point::new(point.x, 1.);
            assert!(!host.event(&ContentEvent::PointerDown(outside)).consumed);
            assert!(
                host.event(&ContentEvent::PointerDown(point))
                    .capture_pointer
            );
            assert!(host.drain_actions().is_empty());
            assert!(host.event(&ContentEvent::PointerUp(point)).changed);
            check(&mut host, ContentActionSource::Pointer, true);
            let space = |down| ContentEvent::Key {
                key: ControlKey::Space,
                down,
            };
            assert!(host.event(&space(true)).consumed);
            assert!(host.drain_actions().is_empty());
            assert!(host.event(&space(false)).changed);
            check(&mut host, ContentActionSource::Keyboard, false);
            assert!(
                host.accessibility_action(id, None, AccessibilityAction::Press)
                    .changed
            );
            check(&mut host, ContentActionSource::Accessibility, true);
            host.event(&ContentEvent::PointerDown(point));
            host.event(&ContentEvent::PointerUp(outside));
            assert!(host.drain_actions().is_empty());
            assert!(host.semantics()[0].semantics.selected);
        }
    }

    #[test]
    fn mini_switch_keeps_the_capsule_and_state_colors_across_themes() {
        use tekes_ui_scene::Primitive;
        use tekes_ui_tokens::Rgba;
        let style = MiniSwitch {
            accent: Rgba::rgb8(20, 105, 207),
            thumb: Rgba::gray(1.),
        };
        let mut view = SwitchView {
            mini: Some(style),
            ..Default::default()
        };
        let frame = Rect::new(0., 0., 36., 32.);
        let mut text = TestText::default();
        for theme in Theme::ALL {
            let palette = Palette::from(theme);
            for (checked, disabled) in [(false, false), (true, false), (true, true)] {
                let model = Switch { checked, disabled };
                view.focus(true);
                let mut scene = Scene::new();
                view.render_labeled(&mut scene, &mut text, model, frame, None, palette, "");
                let quads: Vec<_> = scene
                    .primitives()
                    .iter()
                    .filter_map(|p| match p {
                        Primitive::Quad(q) => Some(q),
                        _ => None,
                    })
                    .collect();
                assert_eq!(quads[0].rect, Rect::new(0., 8., 36., 16.));
                assert_eq!(
                    quads[1].rect,
                    Rect::new(if checked { 13.5 } else { 1.5 }, 9.5, 21., 13.)
                );
                if disabled {
                    assert_eq!(quads.len(), 2);
                    assert_eq!(quads[1].fill, palette.color("disabled-text").unwrap());
                    assert!(!view.pointer_down(frame.center(), &model));
                } else {
                    assert_eq!(quads[1].fill, style.thumb);
                    assert_eq!(quads[2].rect, quads[0].rect);
                    assert_eq!(
                        quads[2].border_color,
                        palette.color("border-focused").unwrap()
                    );
                    if checked {
                        assert_eq!(quads[0].fill, style.accent);
                    }
                }
            }
        }
    }

    #[test]
    fn switch_wrapped_label_still_toggles_when_the_track_is_scrolled_out() {
        use tekes_ui_tokens::Rgba;
        let mut text = TestText::default();
        for mini in [
            None,
            Some(MiniSwitch {
                accent: Rgba::gray(0.4),
                thumb: Rgba::gray(1.),
            }),
        ] {
            let mut view = SwitchView {
                mini,
                ..Default::default()
            };
            let mut model = Switch::default();
            let label = "Automatically save this workspace";
            let size = view.measure_labeled(&mut text, label, 110.);
            let clip = Rect::new(0., 40., 100., 20.);
            let layout = view.render_labeled(
                &mut Scene::new(),
                &mut text,
                model,
                Rect::new(0., 0., size.width, size.height),
                Some(clip),
                Theme::LIGHT.into(),
                label,
            );
            assert_eq!(layout.frame.size, size);
            assert!(layout.toggle.visible_frame().is_none());
            let point = Point::new(85., 50.);
            assert!(layout.label.contains(point));
            assert!(!view.pointer_down(Point::new(105., 50.), &model));
            assert!(view.pointer_down(point, &model));
            assert_eq!(view.pointer_up(point, &mut model), SelectionEvent::Changed);
        }
    }

    #[test]
    fn switch_thumb_is_component_owned_interruptible_and_model_changes_immediately() {
        let palette = Palette::new(Theme::LIGHT, 0).expect("registered Gallery brand");
        let mut model = Switch::default();
        let mut view = SwitchView::new();
        let mut text = TestText {
            motion: Some(ControlMotionContext {
                now: Duration::ZERO,
                reduced_motion: false,
            }),
            ..Default::default()
        };
        let mut scene = Scene::new();
        let frame = Rect::new(0., 0., 180., 32.);
        view.render_labeled(
            &mut scene, &mut text, model, frame, None, palette, "Enabled",
        );

        let toggle = view.layout().frame();
        let center = Point::new(toggle.center().x, toggle.center().y);
        assert!(view.pointer_down(center, &model));
        assert_eq!(view.pointer_up(center, &mut model), SelectionEvent::Changed);
        assert!(
            model.checked,
            "the semantic model changes on pointer release immediately"
        );

        text.motion = Some(ControlMotionContext {
            now: Duration::from_millis(1),
            reduced_motion: false,
        });
        scene.clear();
        view.render_labeled(
            &mut scene, &mut text, model, frame, None, palette, "Enabled",
        );
        assert!(view.needs_animation());
        assert!(text.frame_requests > 0);
        assert!(view.tick(Duration::from_millis(60)));
        let midflight = view.thumb_transition.value();
        assert!(
            midflight > 0.0 && midflight < 1.0,
            "thumb should be between both endpoints"
        );

        assert!(model.set(false));
        text.motion = Some(ControlMotionContext {
            now: Duration::from_millis(60),
            reduced_motion: false,
        });
        scene.clear();
        view.render_labeled(
            &mut scene, &mut text, model, frame, None, palette, "Enabled",
        );
        view.tick(Duration::from_millis(90));
        let reversed = view.thumb_transition.value();
        assert!(
            reversed >= 0.0 && reversed < midflight,
            "reversal should retarget without jumping"
        );
    }

    #[test]
    fn switch_reduced_motion_snaps_and_fully_clipped_render_blurs() {
        let palette = Palette::new(Theme::LIGHT, 0).expect("registered Gallery brand");
        let mut view = SwitchView::new();
        let mut text = TestText {
            motion: Some(ControlMotionContext {
                now: Duration::ZERO,
                reduced_motion: false,
            }),
            ..Default::default()
        };
        let mut scene = Scene::new();
        let mut model = Switch::default();
        let frame = Rect::new(0., 0., 180., 32.);
        view.render_labeled(
            &mut scene, &mut text, model, frame, None, palette, "Enabled",
        );
        let point = Point::new(
            view.layout().frame().center().x,
            view.layout().frame().center().y,
        );
        assert!(view.pointer_down(point, &model));
        view.pointer_up(point, &mut model);
        assert!(model.checked);
        view.set_reduced_motion(true, Duration::from_millis(1), &model);
        assert_eq!(view.thumb_transition.value(), 1.0);
        assert!(!view.needs_animation());

        view.focus(true);
        view.render(
            &mut scene,
            model,
            frame,
            Some(Rect::new(500., 500., 1., 1.)),
            palette,
        );
        assert!(
            !view.is_focused(),
            "a fully clipped switch must release focus"
        );
        assert_eq!(view.pointer_up(point, &mut model), SelectionEvent::Ignored);
    }

    #[test]
    fn radio_group_uses_symmetric_horizontal_insets() {
        let palette = Palette::new(Theme::LIGHT, 0).expect("registered Gallery brand");
        let mut text = TestText::default();
        let mut scene = Scene::new();
        let radio = RadioGroup::new(2);
        let mut view = RadioGroupView::new();
        let layout = view.render(
            &mut scene,
            &mut text,
            &radio,
            Rect::new(0., 0., 200., 120.),
            None,
            palette,
            &["First", "Second"],
        );
        let row = layout.rows[0].frame();
        let left_inset = layout.indicators[0].min_x() - row.min_x();
        let indicator_gap = layout.labels[0].min_x() - layout.indicators[0].max_x();
        let right_inset = row.max_x() - layout.labels[0].max_x();
        let regular = tekes_ui_tokens::Spacing::Regular.value();
        let pad_x = tekes_ui_tokens::Spacing::None.value();
        assert!((left_inset - pad_x).abs() <= 0.01);
        assert!((indicator_gap - regular).abs() <= 0.01);
        assert!((right_inset - pad_x).abs() <= 0.01);
    }

    #[test]
    fn slider_and_switch_resolve_surface_packets_across_themes_and_surfaces() {
        for theme in Theme::ALL {
            let palette = Palette::new(theme, 0).expect("registered Gallery brand");
            for surface in ["canvas", "panel", "sidebar", "toolbar"] {
                let mut slider_view = SliderView::new();
                slider_view.set_surface(surface).unwrap();
                assert_eq!(slider_view.surface(), surface);
                let mut scene = Scene::new();
                let mut slider = Slider::new(40., 0., 100., 5.).unwrap();
                slider_view.render(
                    &mut scene,
                    slider,
                    Rect::new(0., 0., 160., 30.),
                    None,
                    palette,
                );
                let expected_range = tekes_ui_tokens::surface_palette::resolve_range_surface(
                    palette, surface, "rest",
                )
                .unwrap();
                let slider_quads: Vec<_> = scene
                    .primitives()
                    .iter()
                    .filter_map(|p| match p {
                        tekes_ui_scene::Primitive::Quad(q) => Some(*q),
                        _ => None,
                    })
                    .collect();
                assert_eq!(slider_quads[0].fill, expected_range.track.background);
                assert_eq!(slider_quads[1].fill, expected_range.track.marker.unwrap());
                assert_eq!(slider_quads[2].fill, expected_range.thumb.background);
                assert_eq!(
                    slider_quads[2].border_color,
                    expected_range
                        .thumb
                        .boundary
                        .unwrap_or(slider_quads[2].fill)
                );

                slider.disabled = true;
                slider_view.render(
                    &mut scene,
                    slider,
                    Rect::new(0., 0., 160., 30.),
                    None,
                    palette,
                );

                let mut switch_view = SwitchView::new();
                switch_view.set_surface(surface).unwrap();
                assert_eq!(switch_view.surface(), surface);
                let mut sw_scene = Scene::new();
                let mut text = TestText::default();
                switch_view.render_labeled(
                    &mut sw_scene,
                    &mut text,
                    Switch {
                        checked: false,
                        disabled: false,
                    },
                    Rect::new(0., 0., 180., 32.),
                    None,
                    palette,
                    "Surface",
                );
                let expected_toggle = tekes_ui_tokens::surface_palette::resolve_toggle_surface(
                    palette,
                    surface,
                    "rest",
                    tekes_ui_tokens::surface_palette::SurfaceOptions::default(),
                )
                .unwrap();
                let sw_quads: Vec<_> = sw_scene
                    .primitives()
                    .iter()
                    .filter_map(|p| match p {
                        tekes_ui_scene::Primitive::Quad(q) => Some(*q),
                        _ => None,
                    })
                    .collect();
                assert_eq!(sw_quads[0].fill, expected_toggle.track.background);
                if theme.is_increased() {
                    assert_eq!(
                        sw_quads[0].border_color,
                        expected_toggle.track.boundary.unwrap_or(sw_quads[0].fill)
                    );
                } else {
                    assert_eq!(sw_quads[0].border_width, 0.0);
                }
                assert_eq!(sw_quads[1].fill, expected_toggle.thumb.background);
                assert_eq!(
                    sw_quads[1].corner_radii,
                    tekes_ui_scene::CornerRadii::uniform(
                        tekes_ui_tokens::CornerRadius::concentric(
                            sw_quads[0].rect.size.height * 0.5,
                            2.0
                        )
                    )
                );
            }
        }
    }

    #[test]
    fn radio_group_progress_transition_animates_under_clock_and_snaps_when_reduced_or_static() {
        #[derive(Default)]
        struct ClockText {
            ms: u64,
            reduced: bool,
            requests: usize,
        }
        impl ButtonTextRenderer for ClockText {
            fn motion_context(&self) -> Option<ControlMotionContext> {
                Some(ControlMotionContext {
                    now: Duration::from_millis(self.ms),
                    reduced_motion: self.reduced,
                })
            }
            fn request_animation_frame(&mut self) {
                self.requests += 1;
            }
            fn measure(&mut self, value: &str, role: proposal::TextRole, max: f32) -> Size {
                Size::new(
                    (value.chars().count() as f32 * 8.).min(max),
                    role.style().line_height,
                )
            }
            fn draw(
                &mut self,
                _: &mut Scene,
                _: &str,
                _: proposal::TextRole,
                _: Rect,
                _: ButtonTextAlign,
                _: tekes_ui_tokens::Rgba,
            ) {
            }
        }
        struct StaticText;
        impl ButtonTextRenderer for StaticText {
            fn measure(&mut self, value: &str, role: proposal::TextRole, max: f32) -> Size {
                Size::new(
                    (value.chars().count() as f32 * 8.).min(max),
                    role.style().line_height,
                )
            }
            fn draw(
                &mut self,
                _: &mut Scene,
                _: &str,
                _: proposal::TextRole,
                _: Rect,
                _: ButtonTextAlign,
                _: tekes_ui_tokens::Rgba,
            ) {
            }
        }

        let bounds = Rect::new(10., 10., 220., 120.);
        let labels = ["Alpha", "Beta"];
        let palette = Palette::from(tekes_ui_tokens::Theme::LIGHT);
        let mut model = RadioGroup::new(2);
        model.select(0);
        let mut view = RadioGroupView::new();
        let mut text = ClockText::default();

        view.render(
            &mut Scene::new(),
            &mut text,
            &model,
            bounds,
            None,
            palette,
            &labels,
        );
        assert!(!view.needs_animation());
        assert_eq!(text.requests, 0);

        model.select(1);
        text.ms = 10;
        let mut s_start = Scene::new();
        view.render(
            &mut s_start,
            &mut text,
            &model,
            bounds,
            None,
            palette,
            &labels,
        );
        assert!(view.needs_animation());
        assert!(text.requests > 0);

        text.ms = 70;
        let mut s_mid = Scene::new();
        let layout = view.render(
            &mut s_mid, &mut text, &model, bounds, None, palette, &labels,
        );
        let dot_mid = s_mid
            .primitives()
            .iter()
            .filter_map(|p| match p {
                tekes_ui_scene::Primitive::Quad(q)
                    if q.rect.size.width > 0.
                        && q.rect.size.width < layout.indicators[1].size.width * 0.44 =>
                {
                    Some(*q)
                }
                _ => None,
            })
            .count();
        assert!(
            dot_mid >= 1,
            "mid-transition radio indicators should have scaled dot quads"
        );

        text.ms = 200;
        view.render(
            &mut Scene::new(),
            &mut text,
            &model,
            bounds,
            None,
            palette,
            &labels,
        );
        assert!(!view.needs_animation());

        // Reduced motion snaps in one frame.
        let mut rm_model = RadioGroup::new(2);
        rm_model.select(0);
        let mut rm_view = RadioGroupView::new();
        let mut rm_text = ClockText {
            ms: 0,
            reduced: true,
            requests: 0,
        };
        rm_view.render(
            &mut Scene::new(),
            &mut rm_text,
            &rm_model,
            bounds,
            None,
            palette,
            &labels,
        );
        rm_model.select(1);
        rm_text.ms = 10;
        rm_text.requests = 0;
        rm_view.render(
            &mut Scene::new(),
            &mut rm_text,
            &rm_model,
            bounds,
            None,
            palette,
            &labels,
        );
        assert!(!rm_view.needs_animation());
        assert_eq!(rm_text.requests, 0);

        // No clock snaps deterministically.
        let mut static_view = RadioGroupView::new();
        static_view.render(
            &mut Scene::new(),
            &mut StaticText,
            &model,
            bounds,
            None,
            palette,
            &labels,
        );
        assert!(!static_view.needs_animation());
    }
}
