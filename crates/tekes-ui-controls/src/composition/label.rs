//! Per-node readonly label service adapter. No interaction or semantics ownership.
use super::*;
use std::borrow::Cow;
use std::rc::Rc;
use std::time::Duration;
use tekes_ui_text::{
    LabelForeground, LabelLayout, LabelOptions, LabelOverflow, LabelSourceVersion, SemanticLabel,
    SemanticLabelError, TypographyOptions,
};

/// Timing specification for hover-driven ping-pong marquee on truncated single-line list titles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverflowMarqueeSpec {
    pub start_delay_secs: f32,
    pub speed_pt_per_sec: f32,
    pub end_pause_secs: f32,
    pub start_pause_secs: f32,
    pub tail_padding_pt: f32,
}

impl Default for OverflowMarqueeSpec {
    fn default() -> Self {
        Self {
            start_delay_secs: 0.70,
            speed_pt_per_sec: 32.0,
            end_pause_secs: 1.00,
            start_pause_secs: 1.00,
            tail_padding_pt: 2.0,
        }
    }
}

/// Current phase of a single-line overflow marquee cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarqueePhase {
    Idle,
    Delay,
    Forward,
    EndPause,
    Returning,
    StartPause,
}

impl MarqueePhase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Delay => "Delay",
            Self::Forward => "Forward",
            Self::EndPause => "EndPause",
            Self::Returning => "Returning",
            Self::StartPause => "StartPause",
        }
    }
}

/// Read-only snapshot of a single-line label's marquee state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SingleLineMarqueeSnapshot {
    pub offset_pt: f32,
    pub travel_pt: f32,
    pub truncated: bool,
    pub phase: MarqueePhase,
}

/// Pure deterministic ping-pong marquee timeline sampler.
pub fn sample_marquee(
    elapsed_secs: f32,
    travel_pt: f32,
    spec: OverflowMarqueeSpec,
) -> (f32, MarqueePhase) {
    if !travel_pt.is_finite() || travel_pt <= 0.5 || !elapsed_secs.is_finite() || elapsed_secs < 0.0
    {
        return (0.0, MarqueePhase::Idle);
    }
    let delay = spec.start_delay_secs.max(0.0);
    if elapsed_secs < delay {
        return (0.0, MarqueePhase::Delay);
    }
    let speed = spec.speed_pt_per_sec.max(1.0);
    let move_secs = travel_pt / speed;
    let end_pause = spec.end_pause_secs.max(0.0);
    let start_pause = spec.start_pause_secs.max(0.0);
    let cycle = move_secs + end_pause + move_secs + start_pause;
    if cycle <= 0.0 {
        return (0.0, MarqueePhase::Idle);
    }
    let t = (elapsed_secs - delay) % cycle;
    if t < move_secs {
        ((t * speed).clamp(0.0, travel_pt), MarqueePhase::Forward)
    } else if t < move_secs + end_pause {
        (travel_pt, MarqueePhase::EndPause)
    } else if t < move_secs + end_pause + move_secs {
        let back = t - move_secs - end_pause;
        (
            (travel_pt - back * speed).clamp(0.0, travel_pt),
            MarqueePhase::Returning,
        )
    } else {
        (0.0, MarqueePhase::StartPause)
    }
}

/// Normalize hard line breaks into spaces for single-line display while leaving the source intact.
fn normalize_single_line(text: &str) -> Cow<'_, str> {
    if !text.contains(['\r', '\n', '\u{2028}', '\u{2029}']) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut prev_space = false;
    while let Some(ch) = chars.next() {
        let is_break = matches!(ch, '\r' | '\n' | '\u{2028}' | '\u{2029}');
        if is_break {
            if ch == '\r' && chars.peek() == Some(&'\n') {
                let _ = chars.next();
            }
            if !prev_space && !out.is_empty() {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = ch == ' ';
        }
    }
    Cow::Owned(out)
}

#[derive(Debug)]
struct MarqueeRuntime {
    hover_marquee: Option<bool>,
    spec: OverflowMarqueeSpec,
    started_at: Option<Duration>,
    last_offset: f32,
    last_travel_pt: f32,
    last_truncated: bool,
    last_phase: MarqueePhase,
    full_cached: Option<(String, proposal::TextRole, LabelMetricsKey, Rc<LabelLayout>)>,
}

impl Default for MarqueeRuntime {
    fn default() -> Self {
        Self {
            hover_marquee: None,
            spec: OverflowMarqueeSpec::default(),
            started_at: None,
            last_offset: 0.0,
            last_travel_pt: 0.0,
            last_truncated: false,
            last_phase: MarqueePhase::Idle,
            full_cached: None,
        }
    }
}

impl MarqueeRuntime {
    fn reset_motion(&mut self) {
        self.started_at = None;
        self.last_offset = 0.0;
        self.last_travel_pt = 0.0;
        self.last_phase = MarqueePhase::Idle;
    }
    fn snapshot(&self) -> SingleLineMarqueeSnapshot {
        SingleLineMarqueeSnapshot {
            offset_pt: self.last_offset,
            travel_pt: self.last_travel_pt,
            truncated: self.last_truncated,
            phase: self.last_phase,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LabelMetricsKey {
    font_size: u32,
    type_scale: u32,
    backing_scale: u32,
    layout_direction: crate::layout::LayoutDirection,
}

#[derive(Debug)]
pub(super) struct LabelState {
    options: LabelOptions,
    typography: TypographyOptions,
    cached: Option<(
        String,
        proposal::TextRole,
        u32,
        LabelMetricsKey,
        Rc<LabelLayout>,
    )>,
    pub failed: bool,
    pub toolbar: bool,
    pub graceful_fallback: bool,
    semantic: Option<SemanticLabel>,
    marquee: MarqueeRuntime,
}
impl LabelState {
    pub fn new(options: LabelOptions) -> Self {
        Self {
            options,
            typography: TypographyOptions::default(),
            cached: None,
            failed: false,
            toolbar: false,
            graceful_fallback: false,
            semantic: None,
            marquee: MarqueeRuntime::default(),
        }
    }
    pub fn set_hover_marquee(&mut self, enabled: Option<bool>) {
        self.marquee.hover_marquee = enabled;
        if enabled == Some(false) {
            self.marquee.reset_motion();
        }
    }
    pub fn reset_marquee(&mut self) {
        self.marquee.reset_motion();
    }
    pub fn marquee_snapshot(&self) -> SingleLineMarqueeSnapshot {
        self.marquee.snapshot()
    }
    pub fn is_truncated_marquee_candidate(&self) -> bool {
        self.marquee.last_truncated
            && self.options.max_lines == std::num::NonZeroUsize::new(1)
            && self.options.overflow == LabelOverflow::TailEllipsis
            && self.semantic.is_none()
            && self.marquee.hover_marquee != Some(false)
    }
    pub fn set_graceful_fallback(&mut self, enabled: bool) {
        self.graceful_fallback = enabled;
    }
    pub fn set_typography(&mut self, typography: TypographyOptions) {
        if self.typography != typography {
            self.typography = typography;
            self.cached = None;
            self.failed = false;
        }
    }
    #[allow(dead_code)]
    pub fn typography(&self) -> TypographyOptions {
        self.typography
    }
    pub fn toolbar(&mut self) {
        let single = std::num::NonZeroUsize::new(1);
        if self.options.max_lines != single || !self.toolbar {
            self.options.max_lines = single;
            self.toolbar = true;
            self.cached = None;
            self.failed = false;
        }
    }
    pub fn reset(&mut self) {
        // A new measure pass may use a new host, font registry or type scale.
        self.cached = None;
        self.marquee.full_cached = None;
        self.marquee.reset_motion();
        self.failed = false;
    }
    pub fn clear_failure(&mut self) {
        self.failed = false;
    }
    pub fn has_cached(&self) -> bool {
        self.cached.is_some()
    }
    pub fn capability_kind(&self) -> u8 {
        if self.semantic.is_some() {
            1 << 2
        } else if self.typography != TypographyOptions::default() {
            1 << 1
        } else {
            1 << 0
        }
    }
    pub fn verify_cached_capability(&mut self, host: &mut dyn ButtonTextRenderer) -> bool {
        let Some((source, role, width_bits, _, layout)) = self.cached.as_mut() else {
            return true;
        };
        let Some(surface_host) = host.text_surface_host() else {
            return self.toolbar && self.semantic.is_none();
        };
        let width = f32::from_bits(*width_bits);
        let probed = match self.semantic.as_ref() {
            Some(label) => surface_host.shape_semantic_label(label, *role, width, self.options),
            None if self.typography == TypographyOptions::default() => {
                surface_host.shape_label(source, *role, width, self.options)
            }
            None => surface_host.shape_label_with_typography(
                source,
                *role,
                width,
                self.options,
                self.typography,
            ),
        };
        if let Some(fresh) = probed {
            *layout = fresh;
            self.failed = false;
            true
        } else {
            self.cached = None;
            self.failed = true;
            false
        }
    }
}
pub(super) struct LabelRenderer<'a> {
    host: &'a mut dyn ButtonTextRenderer,
    state: &'a mut LabelState,
    clip: Rect,
    palette: Option<Palette>,
    surface: &'static str,
    in_list_row: bool,
    list_row_content_hovered: bool,
    is_text_content: bool,
    text_reveal: Option<crate::TextRevealState>,
}
impl<'a> LabelRenderer<'a> {
    pub fn new(
        host: &'a mut dyn ButtonTextRenderer,
        state: &'a mut LabelState,
        clip: Rect,
    ) -> Self {
        Self {
            host,
            state,
            clip,
            palette: None,
            surface: "canvas",
            in_list_row: false,
            list_row_content_hovered: false,
            is_text_content: false,
            text_reveal: None,
        }
    }
    pub fn with_theme(mut self, theme: ContentTheme) -> Self {
        self.palette = Some(theme.palette);
        self.surface = theme.surface();
        self.in_list_row = theme.in_list_row;
        self.list_row_content_hovered = theme.list_row_content_hovered;
        self
    }
    pub fn with_text_content(mut self, is_text_content: bool) -> Self {
        self.is_text_content = is_text_content;
        self
    }
    pub fn with_text_reveal(mut self, reveal: Option<crate::TextRevealState>) -> Self {
        self.text_reveal = reveal;
        self
    }
    pub(super) fn failed(&self) -> bool {
        self.state.failed
    }
    fn metrics(&mut self, role: proposal::TextRole) -> Option<LabelMetricsKey> {
        let type_scale = self.host.text_surface_host()?.type_scale().to_bits();
        Some(LabelMetricsKey {
            font_size: self.host.resolved_font_size(role).to_bits(),
            type_scale,
            backing_scale: self.host.backing_scale().to_bits(),
            layout_direction: self.host.layout_direction(),
        })
    }
    fn single_line_source<'t>(&self, text: &'t str) -> Cow<'t, str> {
        if self.state.options.max_lines == std::num::NonZeroUsize::new(1)
            && self.state.semantic.is_none()
        {
            normalize_single_line(text)
        } else {
            Cow::Borrowed(text)
        }
    }
    fn layout_full_single_line(
        &mut self,
        effective_text: &str,
        role: proposal::TextRole,
    ) -> Option<Rc<LabelLayout>> {
        let metrics = self.metrics(role)?;
        if let Some((src, cached_role, cached_metrics, layout)) = &self.state.marquee.full_cached
            && src == effective_text
            && *cached_role == role
            && *cached_metrics == metrics
        {
            return Some(layout.clone());
        }
        let full_opts = LabelOptions::single_line(LabelOverflow::Clip);
        let result = self.host.text_surface_host().and_then(|host| {
            if self.state.typography == TypographyOptions::default() {
                host.shape_label(effective_text, role, f32::INFINITY, full_opts)
            } else {
                host.shape_label_with_typography(
                    effective_text,
                    role,
                    f32::INFINITY,
                    full_opts,
                    self.state.typography,
                )
            }
        });
        if let Some(layout) = &result {
            self.state.marquee.full_cached =
                Some((effective_text.to_owned(), role, metrics, layout.clone()));
        }
        result
    }
    fn layout(
        &mut self,
        text: &str,
        role: proposal::TextRole,
        width: f32,
    ) -> Option<Rc<LabelLayout>> {
        if self
            .state
            .semantic
            .as_ref()
            .is_some_and(|label| label.text() != text)
        {
            self.state.failed = true;
            self.state.cached = None;
            return None;
        }
        let effective = self.single_line_source(text);
        let effective_str = effective.as_ref();
        let Some(metrics) = self.metrics(role) else {
            self.state.failed = true;
            self.state.cached = None;
            return None;
        };
        let width_bits = width.to_bits();
        if let Some((source, cached_role, cached_width, cached_metrics, layout)) =
            &self.state.cached
            && source == effective_str
            && *cached_role == role
            && *cached_width == width_bits
            && *cached_metrics == metrics
        {
            self.state.failed = false;
            return Some(layout.clone());
        }
        let result =
            self.host
                .text_surface_host()
                .and_then(|host| match self.state.semantic.as_ref() {
                    Some(label) => {
                        host.shape_semantic_label(label, role, width, self.state.options)
                    }
                    None if self.state.typography == TypographyOptions::default() => {
                        host.shape_label(effective_str, role, width, self.state.options)
                    }
                    None => host.shape_label_with_typography(
                        effective_str,
                        role,
                        width,
                        self.state.options,
                        self.state.typography,
                    ),
                });
        if let Some(layout) = &result {
            self.state.failed = false;
            self.state.cached = Some((
                effective_str.to_owned(),
                role,
                width_bits,
                metrics,
                layout.clone(),
            ));
        } else if self.state.graceful_fallback {
            self.state.failed = false;
            self.state.cached = None;
        } else {
            self.state.failed = true;
            self.state.cached = None;
        }
        result
    }
}
impl ButtonTextRenderer for LabelRenderer<'_> {
    fn icon_renderer(&mut self) -> Option<&mut dyn crate::layout_view::IconRenderer> {
        self.host.icon_renderer()
    }
    fn resolved_font_size(&mut self, role: proposal::TextRole) -> f32 {
        self.host.resolved_font_size(role)
    }
    fn measure(&mut self, text: &str, role: proposal::TextRole, width: f32) -> Size {
        // Label-only legacy hosts retain clipped, unwrapped text. Hosts with
        // label shaping use the existing ellipsis service below; an advertised
        // but failed service still fails explicitly.
        if self.state.toolbar
            && self.state.semantic.is_none()
            && self.host.text_surface_host().is_none()
        {
            let source = text.replace(['\r', '\n'], " ");
            let size = self.host.measure(&source, role, f32::MAX);
            return Size::new(size.width.min(width), size.height);
        }
        if let Some(layout) = self.layout(text, role, width) {
            // Reuse the existing label service's 1/64pt fit precision.
            // Intrinsic f64 advances must not round downward into an f32
            // constraint, wrap the final grapheme, and trigger ellipsis.
            let measured_width = ((layout.width() * 64.).ceil() / 64.) as f32;
            Size::new(measured_width.min(width), layout.height() as f32)
        } else if self.state.graceful_fallback {
            let source = text.replace(['\r', '\n'], " ");
            let size = self.host.measure(&source, role, f32::MAX);
            Size::new(size.width.min(width), size.height)
        } else {
            Size::default()
        }
    }
    fn first_line_height(&mut self, text: &str, role: proposal::TextRole, width: f32) -> f32 {
        self.layout(text, role, width)
            .and_then(|layout| {
                layout
                    .paragraph()
                    .lines
                    .first()
                    .map(|line| line.height as f32)
            })
            .unwrap_or(0.)
    }
    fn draw(
        &mut self,
        scene: &mut Scene,
        text: &str,
        role: proposal::TextRole,
        rect: Rect,
        align: ButtonTextAlign,
        ink: Rgba,
    ) {
        if self.state.toolbar
            && self.state.semantic.is_none()
            && self.host.text_surface_host().is_none()
        {
            let source = text.replace(['\r', '\n'], " ");
            let ink = if let Some(reveal) = &self.text_reveal {
                let frame = reveal.sync_and_sample(
                    &source,
                    self.host.motion_context(),
                    self.host.animation_frames_allowed(),
                );
                if frame.needs_frame() {
                    self.host.request_animation_frame();
                }
                ink.with_alpha((ink.a * frame.fallback_alpha()).clamp(0.0, 1.0))
            } else {
                ink
            };
            let size = self.host.measure(&source, role, f32::MAX);
            let x = match align {
                ButtonTextAlign::Leading => rect.min_x(),
                ButtonTextAlign::Center => {
                    rect.min_x() + (rect.size.width - size.width).max(0.) * 0.5
                }
            };
            scene.push_clip(self.clip.intersection(&rect).unwrap_or_default());
            self.host.draw(
                scene,
                &source,
                role,
                Rect::new(x, rect.min_y(), size.width, rect.size.height),
                ButtonTextAlign::Leading,
                ink,
            );
            scene.pop_clip();
            return;
        }
        // Use the final measurement object only when it matches this draw width
        // (or fits without ellipsis inside it).
        let effective = self.single_line_source(text);
        let effective_str = effective.as_ref().to_owned();
        let metrics = self.metrics(role);
        let measured = metrics.and_then(|metrics| {
            self.state
                .cached
                .as_ref()
                .filter(|(s, r, w, m, p)| {
                    s == &effective_str
                        && *r == role
                        && *m == metrics
                        && ((f32::from_bits(*w) - rect.size.width).abs() <= 0.5
                            || (p.elided_utf16().is_empty()
                                && (p.width() as f32) <= rect.size.width + 0.5))
                })
                .map(|(_, _, _, _, p)| p.clone())
        });
        let Some(layout) = measured.or_else(|| self.layout(text, role, rect.size.width)) else {
            self.state.marquee.last_truncated = false;
            self.state.marquee.reset_motion();
            if self.state.graceful_fallback {
                let source = normalize_single_line(text);
                let ink = if let Some(reveal) = &self.text_reveal {
                    let frame = reveal.sync_and_sample(
                        source.as_ref(),
                        self.host.motion_context(),
                        self.host.animation_frames_allowed(),
                    );
                    if frame.needs_frame() {
                        self.host.request_animation_frame();
                    }
                    ink.with_alpha((ink.a * frame.fallback_alpha()).clamp(0.0, 1.0))
                } else {
                    ink
                };
                let size = self.host.measure(&source, role, f32::MAX);
                let x = match align {
                    ButtonTextAlign::Leading => rect.min_x(),
                    ButtonTextAlign::Center => {
                        rect.min_x() + (rect.size.width - size.width).max(0.) * 0.5
                    }
                };
                scene.push_clip(self.clip.intersection(&rect).unwrap_or_default());
                self.host.draw(
                    scene,
                    &source,
                    role,
                    Rect::new(x, rect.min_y(), size.width, rect.size.height),
                    ButtonTextAlign::Leading,
                    ink,
                );
                scene.pop_clip();
            }
            return;
        };
        let reveal_frame = self.text_reveal.as_ref().map(|reveal| {
            let frame = reveal.sync_and_sample(
                &effective_str,
                self.host.motion_context(),
                self.host.animation_frames_allowed(),
            );
            if frame.needs_frame() {
                self.host.request_animation_frame();
            }
            frame
        });
        let active_reveal = reveal_frame.as_ref().filter(|frame| !frame.is_settled());
        let is_truncated = !layout.elided_utf16().is_empty();
        self.state.marquee.last_truncated = is_truncated;
        let marquee_policy_enabled = self.in_list_row
            && self.is_text_content
            && self.state.options.max_lines == std::num::NonZeroUsize::new(1)
            && self.state.options.overflow == LabelOverflow::TailEllipsis
            && self.state.semantic.is_none()
            && match self.state.marquee.hover_marquee {
                Some(enabled) => enabled,
                None => role == proposal::TextRole::UiBody,
            };
        let reduced_motion = self.host.motion_context().is_some_and(|m| m.reduced_motion);
        let can_marquee = marquee_policy_enabled
            && is_truncated
            && self.list_row_content_hovered
            && self.host.animation_frames_allowed()
            && !reduced_motion
            && rect.size.width > 0.0;
        if can_marquee && let Some(full) = self.layout_full_single_line(&effective_str, role) {
            let spec = self.state.marquee.spec;
            let travel = ((full.width() as f32) - rect.size.width + spec.tail_padding_pt).max(0.0);
            if travel > 0.5
                && let Some(motion) = self.host.motion_context()
            {
                let started = *self.state.marquee.started_at.get_or_insert(motion.now);
                let elapsed = motion.now.saturating_sub(started).as_secs_f32();
                let (offset, phase) = sample_marquee(elapsed, travel, spec);
                self.state.marquee.last_offset = offset;
                self.state.marquee.last_travel_pt = travel;
                self.state.marquee.last_phase = phase;
                self.host.request_animation_frame();
                if offset > 0.01 {
                    if let Some(host) = self.host.text_surface_host() {
                        let title_clip = self.clip.intersection(&rect).unwrap_or_default();
                        scene.push_clip(title_clip);
                        let origin = Point::new(
                            (rect.min_x() - offset).round(),
                            (rect.min_y() + (rect.size.height - full.height() as f32) * 0.5)
                                .round(),
                        );
                        if let Some(reveal) = active_reveal {
                            text_reveal::push_paragraph_revealed(
                                host,
                                scene,
                                full.paragraph(),
                                origin,
                                ink,
                                title_clip,
                                reveal,
                            );
                        } else {
                            host.push_visible(scene, full.paragraph(), origin, ink, title_clip);
                        }
                        scene.pop_clip();
                    }
                    return;
                }
            } else {
                self.state.marquee.reset_motion();
            }
        } else {
            self.state.marquee.reset_motion();
        }
        let x = match align {
            ButtonTextAlign::Leading => rect.min_x(),
            ButtonTextAlign::Center => {
                rect.min_x() + (rect.size.width - layout.width() as f32).max(0.) * 0.5
            }
        };
        let origin = Point::new(
            x.round(),
            (rect.min_y() + (rect.size.height - layout.height() as f32) * 0.5).round(),
        );
        if let Some(host) = self.host.text_surface_host() {
            let clip = if self.state.options.overflow == LabelOverflow::Clip {
                self.clip.intersection(&rect).unwrap_or_default()
            } else {
                // Ellipsis keeps complete shaped glyph bearings. The original
                // component's Scene clip still enforces its visible outer frame.
                self.clip
            };
            scene.push_clip(clip);
            if let Some(label) = self.state.semantic.as_ref() {
                let Some(palette) = self.palette else {
                    self.state.failed = true;
                    scene.pop_clip();
                    return;
                };
                // CoreText has already shaped the complete attributed source.
                // Partition only its retained glyphs for painting, in original
                // line/run/glyph order. Do not shape text fragments or move ink.
                let p = layout.paragraph();
                for line in &p.lines {
                    for run in &line.runs {
                        let foreground = |g: &tekes_ui_text::ShapedGlyph| {
                            if g.cluster_utf16.is_empty() {
                                LabelForeground::Inherited
                            } else {
                                label.foreground_at(g.utf16_index)
                            }
                        };
                        let mut start = 0;
                        while start < run.glyphs.len() {
                            let role = foreground(&run.glyphs[start]);
                            let mut end = start + 1;
                            while end < run.glyphs.len() && foreground(&run.glyphs[end]) == role {
                                end += 1;
                            }
                            let color = match role {
                                LabelForeground::Inherited => ink,
                                LabelForeground::Secondary => {
                                    tekes_ui_tokens::surface_palette::resolve_surface(
                                        palette,
                                        self.surface,
                                        "data-category-label",
                                        "rest",
                                    )
                                    .expect("label secondary Surface packet")
                                    .text
                                }
                                LabelForeground::Positive => {
                                    tekes_ui_tokens::surface_palette::resolve_surface(
                                        palette,
                                        self.surface,
                                        "content-status-succeeded",
                                        "rest",
                                    )
                                    .expect("label positive Surface packet")
                                    .text
                                }
                                LabelForeground::Negative => {
                                    tekes_ui_tokens::surface_palette::resolve_surface(
                                        palette,
                                        self.surface,
                                        "content-status-failed",
                                        "rest",
                                    )
                                    .expect("label negative Surface packet")
                                    .text
                                }
                            };
                            let mut part_line = line.clone();
                            part_line.runs = vec![tekes_ui_text::ShapedRun {
                                font: run.font,
                                utf16: run.utf16.clone(),
                                glyphs: run.glyphs[start..end].to_vec(),
                            }];
                            let part = tekes_ui_text::Paragraph {
                                lines: vec![part_line],
                                height: p.height,
                                width: p.width,
                                default_line_height: p.default_line_height,
                                fonts: p.fonts.clone(),
                                utf16_len: p.utf16_len,
                            };
                            if let Some(reveal) = active_reveal {
                                text_reveal::push_paragraph_revealed(
                                    host, scene, &part, origin, color, clip, reveal,
                                );
                            } else {
                                host.push_visible(scene, &part, origin, color, clip);
                            }
                            start = end;
                        }
                    }
                }
            } else if let Some(reveal) = active_reveal {
                text_reveal::push_paragraph_revealed(
                    host,
                    scene,
                    layout.paragraph(),
                    origin,
                    ink,
                    clip,
                    reveal,
                );
            } else {
                host.push_visible(scene, layout.paragraph(), origin, ink, clip);
            }
            scene.pop_clip();
        } else {
            self.state.failed = true;
        }
    }
    fn text_surface_host(&mut self) -> Option<&mut dyn crate::TextSurfaceHost> {
        self.host.text_surface_host()
    }
    fn motion_context(&self) -> Option<ControlMotionContext> {
        self.host.motion_context()
    }
    fn layout_direction(&self) -> crate::layout::LayoutDirection {
        self.host.layout_direction()
    }
    fn animation_frames_allowed(&self) -> bool {
        self.host.animation_frames_allowed()
    }
    fn request_animation_frame(&mut self) {
        self.host.request_animation_frame();
    }
    fn backing_scale(&self) -> f32 {
        self.host.backing_scale()
    }
}

impl Content {
    /// Attach validated foreground attributes to this original label owner.
    /// Custom Buttons style their existing decorative TextContent slot; the
    /// Button itself retains its explicit complete accessible name/action.
    pub fn with_semantic_label(
        mut self,
        label: SemanticLabel,
        options: LabelOptions,
    ) -> Result<Self, SemanticLabelError> {
        let source = self
            .component::<TextContent>()
            .map(|text| text.text.as_str())
            .or_else(|| {
                self.component::<Button>()
                    .filter(|button| button.supports_label_layout())
                    .map(|button| button.label.as_str())
            })
            .ok_or(SemanticLabelError::UnsupportedComponent)?;
        if source != label.text() {
            return Err(SemanticLabelError::SourceMismatch);
        }
        let mut state = LabelState::new(options);
        state.semantic = Some(label);
        self.label = Some(state);
        Ok(self)
    }
    pub fn semantic_label(&self) -> Option<&SemanticLabel> {
        self.label.as_ref()?.semantic.as_ref()
    }
    /// Reject stale/foreign revisions before replacing either source or runs.
    /// Valid construction has already checked all Unicode/range limits.
    pub fn update_semantic_label(
        &mut self,
        expected: LabelSourceVersion,
        next: SemanticLabel,
    ) -> Result<(), SemanticLabelError> {
        let old = self
            .semantic_label()
            .ok_or(SemanticLabelError::UnsupportedComponent)?;
        if old.version() != expected
            || next.version().source != expected.source
            || next.version().revision <= expected.revision
        {
            return Err(SemanticLabelError::StaleUpdate);
        }
        let source = self
            .component::<TextContent>()
            .map(|text| text.text.as_str())
            .or_else(|| {
                self.component::<Button>()
                    .filter(|button| button.supports_label_layout())
                    .map(|button| button.label.as_str())
            })
            .ok_or(SemanticLabelError::UnsupportedComponent)?;
        if source != old.text() {
            return Err(SemanticLabelError::SourceMismatch);
        }
        if let Some(text) = self.component_mut::<TextContent>() {
            text.text = next.text().to_owned();
        } else {
            self.component_mut::<Button>()
                .expect("validated original Button")
                .label = next.text().to_owned();
        }
        let state = self.label.as_mut().expect("validated original label state");
        state.semantic = Some(next);
        state.reset();
        Ok(())
    }
}
