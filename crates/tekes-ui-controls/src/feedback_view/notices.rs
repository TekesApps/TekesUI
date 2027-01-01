use super::{
    ViewLayout, clipped, notice_marker_frame, paint_notice_background, safe_inset,
    valid_logical_target,
};
use crate::extended::{Banner, NoticeTone, Toast};
use crate::{ButtonModel, ButtonSize, ButtonTextAlign, ButtonTextRenderer, ControlKey, paint};
use tekes_ui_scene::{Point, Quad, Rect, Scene, Size};
use tekes_ui_tokens::{Palette, proposal};

/// Toast rendering keeps duration progression deterministic in its model.
#[derive(Clone, Copy, Debug)]
struct NoticePrepared {
    message: Rect,
    marker: Rect,
    role: proposal::TextRole,
    clip: Option<Rect>,
}
pub(crate) fn notice_usage(tone: NoticeTone, toast: bool) -> &'static str {
    match tone {
        NoticeTone::Info => "notice-marker-info",
        NoticeTone::Success => "notice-marker-success",
        NoticeTone::Error => "notice-marker-error",
        NoticeTone::Warning if toast => "notice-marker-toast-warning",
        NoticeTone::Warning => "notice-marker-banner-warning",
    }
}
const NOTICE_STACK_WIDTH: f32 = 280.0;

pub(crate) fn notice_marker_diameter() -> f32 {
    proposal::metric("size", "size-dot").expect("notice marker dot size token")
}

pub(crate) fn paint_notice_marker(
    scene: &mut Scene,
    marker: Rect,
    tone: NoticeTone,
    color: tekes_ui_tokens::Rgba,
    cutout: tekes_ui_tokens::Rgba,
) {
    let w = marker.size.width;
    let h = marker.size.height;
    let cx = marker.center().x;
    let cy = marker.center().y;
    match tone {
        NoticeTone::Info => {
            scene.push_quad(Quad::new(marker, color).with_corner_radius(h * 0.5));
            scene.push_quad(
                Quad::new(Rect::new(cx - 0.75, marker.min_y() + 1.1, 1.5, 1.2), cutout)
                    .with_corner_radius(0.5),
            );
            scene.push_quad(Quad::new(
                Rect::new(cx - 0.75, marker.min_y() + 2.8, 1.5, (h - 3.8).max(1.5)),
                cutout,
            ));
        }
        NoticeTone::Success => {
            scene.push_quad(Quad::new(marker, color).with_corner_radius(h * 0.5));
            scene.push_quad(Quad::new(
                Rect::new(marker.min_x() + 1.3, cy - 0.2, 1.2, 2.0),
                cutout,
            ));
            scene.push_quad(Quad::new(
                Rect::new(marker.min_x() + 2.1, cy + 0.6, 2.5, 1.2),
                cutout,
            ));
        }
        NoticeTone::Warning => {
            scene.push_quad(Quad::new(marker, color).with_corner_radius((h * 0.25).min(1.5)));
            scene.push_quad(Quad::new(
                Rect::new(cx - 0.8, marker.min_y() + 1.0, 1.6, (h - 3.6).max(1.8)),
                cutout,
            ));
            scene.push_quad(
                Quad::new(Rect::new(cx - 0.8, marker.max_y() - 2.1, 1.6, 1.2), cutout)
                    .with_corner_radius(0.5),
            );
        }
        NoticeTone::Error => {
            scene.push_quad(Quad::new(marker, color).with_corner_radius((w * 0.1).min(0.5)));
            scene.push_quad(Quad::new(
                Rect::new(marker.min_x() + 1.2, cy - 0.75, (w - 2.4).max(2.0), 1.5),
                cutout,
            ));
        }
    }
}

fn notice_min_row_height() -> f32 {
    proposal::metric("size", "size-row-height").expect("notice minimum row height token")
}

fn notice_button_metrics(
    text: &mut impl ButtonTextRenderer,
    label: &str,
    available_width: f32,
    role: proposal::TextRole,
    min_row: f32,
) -> (f32, f32) {
    let width = ButtonModel::measure(text, label, f32::MAX, ButtonSize::Body, role)
        .width
        .min(available_width);
    let height = ButtonModel::measure(text, label, width, ButtonSize::Body, role)
        .height
        .max(min_row);
    (width, height)
}

fn notice_dismiss_metrics(
    text: &mut impl ButtonTextRenderer,
    available_width: f32,
    role: proposal::TextRole,
    min_row: f32,
) -> (f32, f32) {
    notice_button_metrics(text, "Dismiss", available_width, role, min_row)
}

#[derive(Clone, Copy, Debug)]
struct ToastButtonMetrics {
    stacked: bool,
    pad: f32,
    gap: f32,
    tight_gap: f32,
    leading_inset: f32,
    min_row: f32,
    dismiss_w: f32,
    dismiss_h: f32,
    action: Option<(f32, f32)>,
    side_by_side: bool,
}

fn measure_toast_buttons(
    text: &mut impl ButtonTextRenderer,
    action_label: Option<&str>,
    width: f32,
    role: proposal::TextRole,
) -> ToastButtonMetrics {
    let width = width.max(0.0);
    let stacked = width < NOTICE_STACK_WIDTH;
    let pad = tekes_ui_tokens::Spacing::Relaxed.value();
    let gap = tekes_ui_tokens::Spacing::Regular.value();
    let tight_gap = tekes_ui_tokens::Spacing::Tight.value();
    let marker_diameter = notice_marker_diameter();
    let min_row = notice_min_row_height();
    let leading_inset = pad + marker_diameter + gap;
    let available_action_width = if stacked {
        (width - pad * 2.0).max(0.0)
    } else {
        (width - leading_inset - gap - pad).max(0.0)
    };
    let normalized_action = action_label.filter(|l| !l.trim().is_empty());
    match normalized_action {
        None => {
            let (dismiss_w, dismiss_h) =
                notice_dismiss_metrics(text, available_action_width, role, min_row);
            ToastButtonMetrics {
                stacked,
                pad,
                gap,
                tight_gap,
                leading_inset,
                min_row,
                dismiss_w,
                dismiss_h,
                action: None,
                side_by_side: false,
            }
        }
        Some(label) if !stacked => {
            let (dismiss_w, dismiss_h) = notice_button_metrics(
                text,
                "Dismiss",
                (available_action_width - tight_gap).max(0.0),
                role,
                min_row,
            );
            let (action_w, action_h) = notice_button_metrics(
                text,
                label,
                (available_action_width - dismiss_w - tight_gap).max(0.0),
                role,
                min_row,
            );
            ToastButtonMetrics {
                stacked,
                pad,
                gap,
                tight_gap,
                leading_inset,
                min_row,
                dismiss_w,
                dismiss_h,
                action: Some((action_w, action_h)),
                side_by_side: true,
            }
        }
        Some(label) => {
            let (action_w, action_h) =
                notice_button_metrics(text, label, available_action_width, role, min_row);
            let (dismiss_w, dismiss_h) =
                notice_dismiss_metrics(text, available_action_width, role, min_row);
            let side_by_side = action_w + tight_gap + dismiss_w <= available_action_width;
            ToastButtonMetrics {
                stacked,
                pad,
                gap,
                tight_gap,
                leading_inset,
                min_row,
                dismiss_w,
                dismiss_h,
                action: Some((action_w, action_h)),
                side_by_side,
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ToastView {
    pub(super) layout: ViewLayout,
    pub(super) dismiss: ButtonModel,
    pub(super) dismiss_layout: Option<crate::ButtonLayout>,
    exit_dismiss_layout: Option<crate::ButtonLayout>,
    pub(super) logical_dismiss_frame: Option<Rect>,
    action_label: Option<String>,
    action: ButtonModel,
    action_layout: Option<crate::ButtonLayout>,
    exit_action_layout: Option<crate::ButtonLayout>,
    logical_action_frame: Option<Rect>,
    pub(super) inactive: bool,
    pub(super) surface: Option<&'static str>,
    prepared: Option<NoticePrepared>,
    presence: crate::control_motion::OverlayPresence,
}
impl ToastView {
    pub fn set_action_label(&mut self, label: Option<String>) {
        let normalized = label.and_then(|l| (!l.trim().is_empty()).then_some(l));
        if normalized.is_none() {
            self.action_layout = None;
            self.exit_action_layout = None;
            self.logical_action_frame = None;
            self.action.clear_layout();
        } else if self.action_label != normalized {
            self.action_layout = None;
            self.logical_action_frame = None;
            self.action.clear_layout();
        }
        self.action_label = normalized;
    }
    pub fn action_label(&self) -> Option<&str> {
        self.action_label.as_deref()
    }
    /// Measures the toast's content and dismiss action using the same text backend
    /// and width constraint used by `render`. Hosts can size the outer frame before
    /// drawing so large text does not clip the action or message.
    pub fn measure(
        text: &mut impl ButtonTextRenderer,
        message: &str,
        width: f32,
        role: proposal::TextRole,
    ) -> Size {
        Self::measure_with_action(text, message, None, width, role)
    }

    pub fn measure_with_action(
        text: &mut impl ButtonTextRenderer,
        message: &str,
        action_label: Option<&str>,
        width: f32,
        role: proposal::TextRole,
    ) -> Size {
        let width = width.max(0.0);
        let m = measure_toast_buttons(text, action_label, width, role);
        let content_width = if m.stacked {
            (width - m.leading_inset - m.pad).max(0.0)
        } else {
            let buttons_w = match m.action {
                Some((action_w, _)) => action_w + m.tight_gap + m.dismiss_w,
                None => m.dismiss_w,
            };
            (width - m.leading_inset - m.gap - buttons_w - m.pad).max(0.0)
        };
        let content_height = text
            .measure(message, role, content_width)
            .height
            .max(m.min_row);
        let buttons_height = match m.action {
            Some((_, action_h)) if m.stacked && !m.side_by_side => {
                action_h + m.tight_gap + m.dismiss_h
            }
            Some((_, action_h)) => action_h.max(m.dismiss_h),
            None => m.dismiss_h,
        };
        let height = if m.stacked {
            m.pad + content_height + m.gap + buttons_height + m.pad
        } else {
            m.pad + content_height.max(buttons_height) + m.pad
        };
        Size::new(width, height)
    }

    pub fn prepare(
        &mut self,
        text: &mut impl ButtonTextRenderer,
        model: &Toast,
        frame: Rect,
        clip: Option<Rect>,
        role: proposal::TextRole,
    ) -> ViewLayout {
        let dir = text.layout_direction();
        let visible = clipped(frame, clip);
        let m = measure_toast_buttons(text, self.action_label.as_deref(), frame.size.width, role);
        let dismiss_h = m.dismiss_h.min(frame.size.height.max(0.0));
        let (dismiss_x, action_x, action_w, action_h, content_width) = if m.stacked {
            let content_w = (frame.size.width - m.leading_inset - m.pad).max(0.0);
            match m.action {
                Some((action_w, raw_action_h)) if m.side_by_side => {
                    let row_w = action_w + m.tight_gap + m.dismiss_w;
                    let start_x = frame.min_x() + (frame.size.width - row_w) * 0.5;
                    (
                        start_x + action_w + m.tight_gap,
                        start_x,
                        action_w,
                        raw_action_h.min(frame.size.height.max(0.0)),
                        content_w,
                    )
                }
                Some((action_w, raw_action_h)) => (
                    frame.min_x() + (frame.size.width - m.dismiss_w) * 0.5,
                    frame.min_x() + (frame.size.width - action_w) * 0.5,
                    action_w,
                    raw_action_h.min(frame.size.height.max(0.0)),
                    content_w,
                ),
                None => (
                    frame.min_x() + (frame.size.width - m.dismiss_w) * 0.5,
                    0.0,
                    0.0,
                    0.0,
                    content_w,
                ),
            }
        } else {
            let dismiss_x = frame.min_x() + (frame.size.width - m.pad - m.dismiss_w).max(0.0);
            match m.action {
                Some((action_w, raw_action_h)) => {
                    let action_x = frame.min_x()
                        + (frame.size.width - m.pad - m.dismiss_w - m.tight_gap - action_w)
                            .max(0.0);
                    let content_w = (action_x - m.gap - (frame.min_x() + m.leading_inset)).max(0.0);
                    (
                        dismiss_x,
                        action_x,
                        action_w,
                        raw_action_h.min(frame.size.height.max(0.0)),
                        content_w,
                    )
                }
                None => {
                    let content_w =
                        (dismiss_x - m.gap - (frame.min_x() + m.leading_inset)).max(0.0);
                    (dismiss_x, 0.0, 0.0, 0.0, content_w)
                }
            }
        };
        let content_height = text
            .measure(&model.message, role, content_width)
            .height
            .max(m.min_row);
        self.layout = ViewLayout {
            frame,
            content: Rect::new(
                frame.min_x() + m.leading_inset,
                frame.min_y() + m.pad,
                content_width,
                content_height,
            ),
            visible: model.visible.then_some(visible).flatten(),
        };
        self.dismiss_layout = None;
        self.action_layout = None;
        let (dismiss_y, logical_action_frame) = if m.stacked {
            let buttons_top = self.layout.content.max_y() + m.gap;
            match m.action {
                Some(_) if m.side_by_side => {
                    let row_h = action_h.max(dismiss_h);
                    let action_y = buttons_top + (row_h - action_h).max(0.0) * 0.5;
                    let dismiss_y = buttons_top + (row_h - dismiss_h).max(0.0) * 0.5;
                    (
                        dismiss_y,
                        Some(Rect::new(action_x, action_y, action_w, action_h)),
                    )
                }
                Some(_) => {
                    let action_y = buttons_top;
                    let dismiss_y = action_y + action_h + m.tight_gap;
                    (
                        dismiss_y,
                        Some(Rect::new(action_x, action_y, action_w, action_h)),
                    )
                }
                None => (buttons_top, None),
            }
        } else {
            let dismiss_y = frame.min_y() + (frame.size.height - dismiss_h).max(0.0) * 0.5;
            let action_frame = m.action.map(|_| {
                let action_y = frame.min_y() + (frame.size.height - action_h).max(0.0) * 0.5;
                Rect::new(action_x, action_y, action_w, action_h)
            });
            (dismiss_y, action_frame)
        };
        let logical_dismiss_frame = Rect::new(dismiss_x, dismiss_y, m.dismiss_w, dismiss_h);

        let message = self.layout.content;
        let marker = notice_marker_frame(
            text,
            &model.message,
            role,
            message,
            frame.min_x() + m.pad,
            notice_marker_diameter(),
        );
        let h = text
            .measure(&model.message, role, message.size.width)
            .height
            .max(0.)
            .min(message.size.height);
        let draw = Rect::new(message.min_x(), message.min_y(), message.size.width, h);
        let (logical_dismiss_frame, logical_action_frame, marker, draw) = if dir.is_rtl() {
            self.layout.content = dir.mirror_rect(frame, self.layout.content);
            (
                dir.mirror_rect(frame, logical_dismiss_frame),
                logical_action_frame.map(|action_frame| dir.mirror_rect(frame, action_frame)),
                dir.mirror_rect(frame, marker),
                dir.mirror_rect(frame, draw),
            )
        } else {
            (logical_dismiss_frame, logical_action_frame, marker, draw)
        };
        self.logical_dismiss_frame =
            (model.visible && !self.inactive && valid_logical_target(logical_dismiss_frame, clip))
                .then_some(logical_dismiss_frame);
        self.logical_action_frame = logical_action_frame.filter(|&action_frame| {
            model.visible && !self.inactive && valid_logical_target(action_frame, clip)
        });
        self.prepared = Some(NoticePrepared {
            message: draw,
            marker,
            role,
            clip,
        });
        self.dismiss_layout = if model.visible {
            visible.map(|v| {
                self.dismiss
                    .prepare_label(text, "Dismiss", logical_dismiss_frame, Some(v), role)
            })
        } else {
            None
        };
        self.action_layout = if model.visible
            && let (Some(label), Some(action_frame)) =
                (self.action_label.as_deref(), logical_action_frame)
        {
            visible.map(|v| {
                self.action
                    .prepare_label(text, label, action_frame, Some(v), role)
            })
        } else {
            None
        };
        if model.visible {
            self.exit_dismiss_layout = self.dismiss_layout;
            self.exit_action_layout = self.action_layout;
        } else if !self.presence.is_presented() {
            self.exit_dismiss_layout = None;
            self.exit_action_layout = None;
        }
        if self.dismiss_layout.is_none() {
            self.dismiss.clear_layout();
        }
        if self.action_layout.is_none() {
            self.action.clear_layout();
        }
        self.layout
    }
    pub fn is_presented(&self) -> bool {
        self.presence.is_presented()
    }
    pub fn needs_animation(&self) -> bool {
        self.presence.needs_animation()
    }
    pub fn clear_presentation(&mut self) {
        self.presence.clear();
        self.exit_dismiss_layout = None;
        self.exit_action_layout = None;
    }
    pub fn set_surface(
        &mut self,
        name: &str,
    ) -> Result<(), tekes_ui_tokens::surface_palette::SurfaceError> {
        self.surface = Some(tekes_ui_tokens::surface_palette::canonical_surface(name)?);
        Ok(())
    }
    pub fn invalidate_geometry(&mut self) {
        self.prepared = None;
        self.dismiss_layout = None;
        self.logical_dismiss_frame = None;
        self.dismiss.clear_layout();
        self.action_layout = None;
        self.logical_action_frame = None;
        self.action.clear_layout();
    }
    pub fn activate_dismiss(&mut self, model: &mut Toast) -> bool {
        if !model.visible || self.focus_target().is_none() {
            return false;
        }
        self.dismiss.pointer_down();
        let activated = self.dismiss.pointer_up(true);
        if activated {
            model.dismiss();
            self.dismiss.blur();
            self.action.blur();
        }
        activated
    }
    pub fn activate_action(&mut self, model: &mut Toast) -> bool {
        if !model.visible || self.action_focus_target().is_none() {
            return false;
        }
        self.action.pointer_down();
        let activated = self.action.pointer_up(true);
        if activated {
            model.dismiss();
            self.action.blur();
            self.dismiss.blur();
        }
        activated
    }
    pub fn pointer_move_button(&mut self, p: Point) {
        self.dismiss.pointer_move_at(p);
    }
    pub fn pointer_move_action(&mut self, p: Point) {
        self.action.pointer_move_at(p);
    }
    pub fn paint_prepared(
        &mut self,
        scene: &mut Scene,
        text: &mut impl ButtonTextRenderer,
        model: &Toast,
        palette: Palette,
    ) {
        let open = model.visible && !self.inactive;
        if !open && !self.presence.is_presented() {
            self.exit_dismiss_layout = None;
            self.exit_action_layout = None;
            return;
        }
        let surface = self.surface.unwrap_or("panel");
        let paint_context = format!(
            "{:?}{:?}{:?}{:?}{}{:?}{}{:?}",
            self.layout.frame,
            self.prepared.and_then(|p| p.clip),
            palette,
            surface,
            text.backing_scale(),
            model.tone,
            model.message,
            self.action_label
        );
        let paint_frame = if open {
            match (self.prepared, self.layout.visible) {
                (Some(p), Some(v)) => Some((p, v, self.dismiss_layout, self.action_layout)),
                _ => None,
            }
        } else if let Some(p) = self.prepared
            && let Some(v) = clipped(self.layout.frame, p.clip)
        {
            Some((p, v, self.exit_dismiss_layout, self.exit_action_layout))
        } else {
            None
        };
        let overlay = paint_frame.map(|(p, v, dismiss_layout, action_layout)| {
            let mut overlay_scene = scene.fragment();
            let usage = notice_usage(model.tone, true);
            let marker =
                tekes_ui_tokens::surface_palette::resolve_surface(palette, surface, usage, "rest")
                    .expect("validated notice marker packet");
            let body = tekes_ui_tokens::surface_palette::resolve_surface(
                palette, surface, "content", "rest",
            )
            .expect("validated notice content packet");
            let frame_colors = tekes_ui_tokens::surface_palette::resolve_surface(
                palette,
                surface,
                "surface-frame",
                "rest",
            )
            .expect("validated notice frame packet");
            self.dismiss.set_surface(surface);
            let _action =
                self.dismiss
                    .surface_colors(palette, paint::ButtonVariant::Quiet, surface);
            if self.action_label.is_some() {
                self.action.set_surface(surface);
                let _ = self
                    .action
                    .surface_colors(palette, paint::ButtonVariant::Panel, surface);
            }
            paint_notice_background(
                &mut overlay_scene,
                self.layout.frame,
                p.clip,
                Some(v),
                palette,
                paint::SurfaceKind::Floating,
                text.backing_scale(),
                frame_colors,
            );
            overlay_scene.push_clip(v);
            paint_notice_marker(
                &mut overlay_scene,
                p.marker,
                model.tone,
                marker.marker.expect("notice marker"),
                frame_colors.background,
            );
            if !p.message.is_empty() && !model.message.is_empty() {
                text.draw(
                    &mut overlay_scene,
                    &model.message,
                    p.role,
                    p.message,
                    ButtonTextAlign::Leading,
                    body.text,
                );
            }
            if let (Some(label), Some(layout)) = (self.action_label.as_deref(), action_layout) {
                self.action.paint_prepared_label_variant(
                    &mut overlay_scene,
                    text,
                    label,
                    layout,
                    Some(v),
                    palette,
                    p.role,
                    paint::ButtonVariant::Panel,
                );
            }
            if let Some(layout) = dismiss_layout {
                self.dismiss.paint_prepared_label_variant(
                    &mut overlay_scene,
                    text,
                    "Dismiss",
                    layout,
                    Some(v),
                    palette,
                    p.role,
                    paint::ButtonVariant::Quiet,
                );
            }
            overlay_scene.pop_clip();
            overlay_scene
        });
        if open && overlay.is_none() {
            return;
        }
        self.presence
            .paint(scene, text, open, paint_context, overlay);
        if !open && !self.presence.is_presented() {
            self.exit_dismiss_layout = None;
            self.exit_action_layout = None;
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        scene: &mut Scene,
        text: &mut impl ButtonTextRenderer,
        model: &Toast,
        frame: Rect,
        clip: Option<Rect>,
        palette: Palette,
        role: proposal::TextRole,
    ) -> ViewLayout {
        self.prepare(text, model, frame, clip, role);
        self.paint_prepared(scene, text, model, palette);
        self.layout
    }
    pub fn focus_dismiss(&mut self, focused: bool, focus_visible: bool) {
        let enabled = focused && self.logical_dismiss_frame.is_some() && !self.inactive;
        self.dismiss.state.focused = enabled;
        self.dismiss.state.focus_visible = enabled && focus_visible;
        if !enabled {
            self.dismiss.cancel();
        }
    }
    pub fn focus_action(&mut self, focused: bool, focus_visible: bool) {
        let enabled = focused && self.logical_action_frame.is_some() && !self.inactive;
        self.action.state.focused = enabled;
        self.action.state.focus_visible = enabled && focus_visible;
        if !enabled {
            self.action.cancel();
        }
    }
    pub fn pointer_down(&mut self, p: Point) -> bool {
        !self.inactive
            && self.dismiss_layout.is_some_and(|l| l.hit_test(p))
            && self.dismiss.pointer_down_at(p)
    }
    pub fn pointer_down_action(&mut self, p: Point) -> bool {
        !self.inactive
            && self.action_layout.is_some_and(|l| l.hit_test(p))
            && self.action.pointer_down_at(p)
    }
    pub fn pointer_up(&mut self, model: &mut Toast, p: Point) -> bool {
        // Always deliver pointer-up to the child so it can release a press
        // that began on the button and ended outside it.
        let activated = self.dismiss.pointer_up_at(p);
        if self.inactive || !model.visible {
            self.dismiss.blur();
            self.action.blur();
            return false;
        }
        if activated && self.dismiss_layout.is_some_and(|l| l.hit_test(p)) {
            model.dismiss();
            self.dismiss.blur();
            self.action.blur();
            true
        } else {
            false
        }
    }
    pub fn pointer_up_action(&mut self, model: &mut Toast, p: Point) -> bool {
        let activated = self.action.pointer_up_at(p);
        if self.inactive || !model.visible {
            self.action.blur();
            self.dismiss.blur();
            return false;
        }
        if activated && self.action_layout.is_some_and(|l| l.hit_test(p)) {
            model.dismiss();
            self.action.blur();
            self.dismiss.blur();
            true
        } else {
            false
        }
    }
    pub fn key(&mut self, model: &mut Toast, key: ControlKey, down: bool) -> bool {
        if !self.inactive
            && model.visible
            && self.dismiss.state.focused
            && self.dismiss.key(key, down)
        {
            model.dismiss();
            self.dismiss.blur();
            self.action.blur();
            true
        } else {
            false
        }
    }
    pub fn key_action(&mut self, model: &mut Toast, key: ControlKey, down: bool) -> bool {
        if !self.inactive
            && model.visible
            && self.action.state.focused
            && self.action.key(key, down)
        {
            model.dismiss();
            self.action.blur();
            self.dismiss.blur();
            true
        } else {
            false
        }
    }
    pub fn cancel(&mut self) {
        self.dismiss.cancel();
        self.action.cancel();
    }
    pub fn set_window_active(&mut self, active: bool) {
        self.inactive = !active;
        if !active {
            self.cancel();
            self.dismiss.blur();
            self.action.blur();
            self.clear_presentation();
        }
    }
    pub fn pointer_move(&mut self, model: &mut Toast, p: Point) {
        model.paused = model.visible && self.layout.hit_test(p);
        self.dismiss.pointer_move_at(p);
        self.action.pointer_move_at(p);
    }
    pub fn advance(&mut self, model: &mut Toast, elapsed_ms: u32) -> bool {
        model.advance(elapsed_ms)
    }
    pub fn layout(&self) -> ViewLayout {
        self.layout
    }
    /// Clipped focus target for the visible Dismiss button.
    pub fn focus_target(&self) -> Option<Rect> {
        (!self.inactive)
            .then_some(self.dismiss_layout?)
            .and_then(|layout| layout.visible)
    }
    /// Full mounted Dismiss action frame, even when its ancestor clip is
    /// currently disjoint. Pointer handling still uses the clipped target.
    pub fn logical_focus_target(&self) -> Option<Rect> {
        (!self.inactive).then_some(self.logical_dismiss_frame?)
    }
    /// Clipped focus target for the visible secondary action button.
    pub fn action_focus_target(&self) -> Option<Rect> {
        (!self.inactive)
            .then_some(self.action_layout?)
            .and_then(|layout| layout.visible)
    }
    /// Full mounted secondary action frame, even when its ancestor clip is
    /// currently disjoint. Pointer handling still uses the clipped target.
    pub fn logical_action_focus_target(&self) -> Option<Rect> {
        (!self.inactive).then_some(self.logical_action_frame?)
    }
}
/// Banner presentation owns its message and dismiss hit target.
#[derive(Clone, Debug, Default)]
pub struct BannerView {
    pub(super) layout: ViewLayout,
    pub(super) dismiss_button: ButtonModel,
    pub(super) dismiss_layout: Option<crate::ButtonLayout>,
    pub(super) logical_dismiss_frame: Option<Rect>,
    pub(super) inactive: bool,
    pub(super) surface: Option<&'static str>,
    prepared: Option<NoticePrepared>,
}
impl BannerView {
    fn stacked(width: f32, dismissible: bool) -> bool {
        dismissible && width < NOTICE_STACK_WIDTH
    }

    /// Returns the banner's natural frame size for the supplied message and
    /// width. Narrow dismissible banners place the action after the wrapped
    /// message so the two never compete for the same horizontal slot.
    pub fn measure(
        text: &mut impl ButtonTextRenderer,
        message: &str,
        width: f32,
        dismissible: bool,
        role: proposal::TextRole,
    ) -> Size {
        let width = width.max(0.0);
        let pad = tekes_ui_tokens::Spacing::Relaxed.value();
        let gap = tekes_ui_tokens::Spacing::Regular.value();
        let marker_diameter = notice_marker_diameter();
        let min_row = notice_min_row_height();
        let leading_inset = pad + marker_diameter + gap;
        if Self::stacked(width, dismissible) {
            let message_width = (width - leading_inset - pad).max(0.0);
            let message_height = text
                .measure(message, role, message_width)
                .height
                .max(min_row);
            let available_action_width = (width - pad * 2.0).max(0.0);
            let (_, action_height) =
                notice_dismiss_metrics(text, available_action_width, role, min_row);
            Size::new(width, pad + message_height + gap + action_height + pad)
        } else {
            let action_size = if dismissible {
                let available = (width - leading_inset - gap - pad).max(0.0);
                let (action_w, action_h) = notice_dismiss_metrics(text, available, role, min_row);
                Size::new(action_w, action_h)
            } else {
                Size::default()
            };
            let message_width = if dismissible {
                (width - leading_inset - gap - action_size.width - pad).max(0.0)
            } else {
                (width - leading_inset - pad).max(0.0)
            };
            let message_height = text
                .measure(message, role, message_width)
                .height
                .max(min_row);
            Size::new(width, pad + message_height.max(action_size.height) + pad)
        }
    }

    pub fn focus_dismiss(&mut self, focused: bool, focus_visible: bool) {
        let enabled = focused && self.logical_dismiss_frame.is_some() && !self.inactive;
        self.dismiss_button.state.focused = enabled;
        self.dismiss_button.state.focus_visible = enabled && focus_visible;
        if !enabled {
            self.dismiss_button.cancel();
        }
    }
    pub fn prepare(
        &mut self,
        text: &mut impl ButtonTextRenderer,
        model: &Banner,
        frame: Rect,
        clip: Option<Rect>,
        role: proposal::TextRole,
    ) -> ViewLayout {
        let dir = text.layout_direction();
        let visible = clipped(frame, clip);
        let pad = tekes_ui_tokens::Spacing::Relaxed.value();
        let gap = tekes_ui_tokens::Spacing::Regular.value();
        let marker_diameter = notice_marker_diameter();
        let min_row = notice_min_row_height();
        let leading_inset = pad + marker_diameter + gap;
        self.layout = ViewLayout {
            frame,
            content: safe_inset(frame, pad, pad),
            visible: model.visible.then_some(visible).flatten(),
        };
        let stacked = Self::stacked(frame.size.width, model.dismissible);
        let available_action_width = if stacked {
            (frame.size.width - pad * 2.0).max(0.0)
        } else {
            (frame.size.width - leading_inset - gap - pad).max(0.0)
        };
        let (dismiss_w, dismiss_h) = if model.dismissible {
            let (w, h) = notice_dismiss_metrics(text, available_action_width, role, min_row);
            (w, h.min(frame.size.height.max(0.0)))
        } else {
            (0.0, 0.0)
        };
        let dismiss_x = if stacked {
            frame.min_x() + (frame.size.width - dismiss_w) * 0.5
        } else {
            frame.min_x() + (frame.size.width - pad - dismiss_w).max(0.0)
        };
        let msg_width = if stacked {
            (frame.size.width - leading_inset - pad).max(0.0)
        } else if model.dismissible {
            (dismiss_x - gap - (frame.min_x() + leading_inset)).max(0.0)
        } else {
            (frame.size.width - leading_inset - pad).max(0.0)
        };
        let height = text
            .measure(&model.message, role, msg_width)
            .height
            .max(min_row)
            .min((frame.size.height - pad * 2.0).max(0.0));
        let message = Rect::new(
            frame.min_x() + leading_inset,
            frame.min_y() + pad,
            msg_width,
            height,
        );
        let dismiss_y = if stacked {
            message.max_y() + gap
        } else {
            frame.min_y() + (frame.size.height - dismiss_h).max(0.0) * 0.5
        };
        let logical_dismiss_frame = Rect::new(dismiss_x, dismiss_y, dismiss_w, dismiss_h);
        self.dismiss_layout = None;
        let marker = notice_marker_frame(
            text,
            &model.message,
            role,
            message,
            frame.min_x() + pad,
            marker_diameter,
        );
        let h = text
            .measure(&model.message, role, message.size.width)
            .height
            .max(0.)
            .min(message.size.height);
        let draw = Rect::new(message.min_x(), message.min_y(), message.size.width, h);
        let (logical_dismiss_frame, marker, draw) = if dir.is_rtl() {
            (
                dir.mirror_rect(frame, logical_dismiss_frame),
                dir.mirror_rect(frame, marker),
                dir.mirror_rect(frame, draw),
            )
        } else {
            (logical_dismiss_frame, marker, draw)
        };
        self.logical_dismiss_frame = (model.visible
            && model.dismissible
            && !self.inactive
            && valid_logical_target(logical_dismiss_frame, clip))
        .then_some(logical_dismiss_frame);
        self.prepared = Some(NoticePrepared {
            message: draw,
            marker,
            role,
            clip,
        });
        self.dismiss_layout = if model.visible && model.dismissible {
            visible.map(|v| {
                self.dismiss_button.prepare_label(
                    text,
                    "Dismiss",
                    logical_dismiss_frame,
                    Some(v),
                    role,
                )
            })
        } else {
            None
        };
        if self.dismiss_layout.is_none() {
            self.dismiss_button.clear_layout();
        }
        self.layout
    }
    pub fn set_surface(
        &mut self,
        name: &str,
    ) -> Result<(), tekes_ui_tokens::surface_palette::SurfaceError> {
        self.surface = Some(tekes_ui_tokens::surface_palette::canonical_surface(name)?);
        Ok(())
    }
    pub fn invalidate_geometry(&mut self) {
        self.prepared = None;
        self.dismiss_layout = None;
        self.logical_dismiss_frame = None;
        self.dismiss_button.clear_layout();
    }
    pub fn activate_dismiss(&mut self, model: &mut Banner) -> bool {
        if !model.visible || !model.dismissible || self.focus_target().is_none() {
            return false;
        }
        self.dismiss_button.pointer_down();
        let activated = self.dismiss_button.pointer_up(true);
        if activated {
            model.dismiss();
            self.dismiss_button.blur();
        }
        activated
    }
    pub fn pointer_move_button(&mut self, p: Point) {
        self.dismiss_button.pointer_move_at(p);
    }
    pub fn paint_prepared(
        &mut self,
        scene: &mut Scene,
        text: &mut impl ButtonTextRenderer,
        model: &Banner,
        palette: Palette,
    ) {
        if !model.visible {
            return;
        }
        let (Some(p), Some(v)) = (self.prepared, self.layout.visible) else {
            return;
        };
        let surface = self.surface.unwrap_or("panel");
        let usage = notice_usage(model.tone, false);
        let marker =
            tekes_ui_tokens::surface_palette::resolve_surface(palette, surface, usage, "rest")
                .expect("validated notice marker packet");
        let body =
            tekes_ui_tokens::surface_palette::resolve_surface(palette, surface, "content", "rest")
                .expect("validated notice content packet");
        let frame_colors = tekes_ui_tokens::surface_palette::resolve_surface(
            palette,
            surface,
            "surface-frame",
            "rest",
        )
        .expect("validated notice frame packet");
        self.dismiss_button.set_surface(surface);
        let _action =
            self.dismiss_button
                .surface_colors(palette, paint::ButtonVariant::Quiet, surface);
        paint_notice_background(
            scene,
            self.layout.frame,
            p.clip,
            Some(v),
            palette,
            paint::SurfaceKind::Panel,
            text.backing_scale(),
            frame_colors,
        );
        scene.push_clip(v);
        paint_notice_marker(
            scene,
            p.marker,
            model.tone,
            marker.marker.expect("notice marker"),
            frame_colors.background,
        );
        if !p.message.is_empty() && !model.message.is_empty() {
            text.draw(
                scene,
                &model.message,
                p.role,
                p.message,
                ButtonTextAlign::Leading,
                body.text,
            );
        }
        if let Some(layout) = self.dismiss_layout {
            self.dismiss_button.paint_prepared_label_variant(
                scene,
                text,
                "Dismiss",
                layout,
                Some(v),
                palette,
                p.role,
                paint::ButtonVariant::Quiet,
            );
        }
        scene.pop_clip();
    }
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        scene: &mut Scene,
        text: &mut impl ButtonTextRenderer,
        model: &Banner,
        frame: Rect,
        clip: Option<Rect>,
        palette: Palette,
        role: proposal::TextRole,
    ) -> ViewLayout {
        self.prepare(text, model, frame, clip, role);
        self.paint_prepared(scene, text, model, palette);
        self.layout
    }
    pub fn pointer_move(&mut self, p: Point) {
        self.dismiss_button.pointer_move_at(p);
    }
    pub fn pointer_down(&mut self, p: Point) -> bool {
        !self.inactive
            && self.dismiss_layout.is_some_and(|l| l.hit_test(p))
            && self.dismiss_button.pointer_down_at(p)
    }
    pub fn pointer_up(&mut self, model: &mut Banner, p: Point) -> bool {
        // Release the owned button even when the pointer left its bounds;
        // otherwise its pressed state can stick and activate on a later up.
        let activated = self.dismiss_button.pointer_up_at(p);
        if self.inactive || !model.visible || !model.dismissible {
            self.dismiss_button.blur();
            return false;
        }
        let dismissed =
            activated && self.dismiss_layout.is_some_and(|l| l.hit_test(p)) && model.dismiss();
        if dismissed {
            self.dismiss_button.blur();
        }
        dismissed
    }
    pub fn set_window_active(&mut self, active: bool) {
        self.inactive = !active;
        if !active {
            self.cancel();
            self.dismiss_button.blur();
        }
    }
    pub fn key(&mut self, model: &mut Banner, key: ControlKey, down: bool) -> bool {
        let dismissed = !self.inactive
            && model.visible
            && model.dismissible
            && self.dismiss_button.key(key, down)
            && model.dismiss();
        if dismissed {
            self.dismiss_button.blur();
        }
        dismissed
    }
    pub fn cancel(&mut self) {
        self.dismiss_button.cancel();
    }
    pub fn layout(&self) -> ViewLayout {
        self.layout
    }
    /// Clipped focus target for the visible Dismiss button.
    pub fn focus_target(&self) -> Option<Rect> {
        (!self.inactive)
            .then_some(self.dismiss_layout?)
            .and_then(|layout| layout.visible)
    }
    /// Full mounted Dismiss action frame in document coordinates. This stays
    /// available for keyboard reveal while pointer visibility remains clipped.
    pub fn logical_focus_target(&self) -> Option<Rect> {
        (!self.inactive).then_some(self.logical_dismiss_frame?)
    }
}
