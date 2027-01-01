//! Passive Progress over the original scalar model and presentation View.
use super::*;
use crate::control_motion::LoadingPresence;
use crate::{
    extended::Progress,
    feedback_view::{ProgressView, ViewLayout},
};
use std::time::Duration;

/// A visible, noninteractive progress indicator with token-based intrinsic bar height.
/// Label and host loading/error/success text remain ordinary siblings.
/// Unknown progress is explicit and never reports the retained scalar as 0%.
#[derive(Clone, Debug)]
pub struct ProgressContent {
    model: Progress,
    name: String,
    description: Option<String>,
    view: ProgressView,
    height: Option<f32>,
    max_width: Option<f32>,
    indeterminate_label: Option<String>,
    loading: LoadingPresence,
}
impl ProgressContent {
    pub const DEFAULT_HEIGHT: f32 = 12.0;

    pub fn new(name: impl Into<String>, value: f32) -> Self {
        Self {
            model: Progress::new(value),
            name: name.into(),
            description: None,
            view: ProgressView::default(),
            height: None,
            max_width: None,
            indeterminate_label: None,
            loading: LoadingPresence::default(),
        }
    }
    pub fn value(&self) -> f32 {
        self.model.value()
    }
    pub fn set_value(&mut self, value: f32) -> bool {
        self.model.set(value)
    }
    pub fn is_indeterminate(&self) -> bool {
        self.model.indeterminate
    }
    pub fn with_indeterminate(mut self, indeterminate: bool) -> Self {
        self.model.indeterminate = indeterminate;
        self
    }
    pub fn set_indeterminate(&mut self, indeterminate: bool) {
        self.model.indeterminate = indeterminate;
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn set_name(&mut self, name: impl Into<String>) {
        self.name = name.into();
    }
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
    pub fn set_description(&mut self, description: Option<String>) {
        self.description = description;
    }
    pub fn model(&self) -> Progress {
        self.model
    }
    /// Override the bar height when an enclosing layout needs a non-default height.
    pub fn with_height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }
    /// Cap the intrinsic measured width while preserving parent shrinking bounds.
    pub fn with_max_width(mut self, max_width: f32) -> Self {
        self.max_width = Some(max_width);
        self
    }
    /// Customize the accessible value reported when indeterminate is true.
    pub fn with_indeterminate_label(mut self, label: impl Into<String>) -> Self {
        self.indeterminate_label = Some(label.into());
        self
    }
    /// Defer painting until loading exceeds `delay` (anti-flicker). Default is `Duration::ZERO`.
    pub fn with_show_delay(mut self, delay: Duration) -> Self {
        self.loading.show_delay = delay;
        self
    }
    pub fn set_show_delay(&mut self, delay: Duration) {
        self.loading.show_delay = delay;
    }
    pub fn show_delay(&self) -> Duration {
        self.loading.show_delay
    }
    /// Once shown, keep painting for at least `duration` even after `set_active(false)`.
    pub fn with_min_display(mut self, duration: Duration) -> Self {
        self.loading.min_display = duration;
        self
    }
    pub fn set_min_display(&mut self, duration: Duration) {
        self.loading.min_display = duration;
    }
    pub fn min_display(&self) -> Duration {
        self.loading.min_display
    }
    pub fn with_active(mut self, active: bool) -> Self {
        self.loading.set_active(active);
        self
    }
    pub fn set_active(&mut self, active: bool) {
        self.loading.set_active(active);
    }
    pub fn is_active(&self) -> bool {
        self.loading.active
    }
    pub fn layout(&self) -> ViewLayout {
        self.view.layout()
    }
}
impl Component for ProgressContent {
    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Local
    }
    fn has_stable_hooks(&self) -> bool {
        true
    }
    fn supports_prepared_lifecycle(&self) -> bool {
        true
    }
    #[cfg(feature = "inspection")]
    fn inspection_properties(&self) -> Option<Vec<InspectionProperty>> {
        Some(vec![
            InspectionProperty::new("component", "ProgressContent"),
            InspectionProperty::new("name", &self.name),
            InspectionProperty::new("value", self.model.value().to_string()),
            InspectionProperty::new("indeterminate", self.model.indeterminate.to_string()),
        ])
    }
    fn validate(&self) -> Result<(), CompositionError> {
        if self.name.trim().is_empty() {
            return Err(CompositionError::EmptyAccessibleName);
        }
        Ok(())
    }
    fn measure(&mut self, _text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        let avail = clean_size(available);
        let width = self
            .max_width
            .filter(|w| w.is_finite() && *w >= 0.)
            .map_or(avail.width, |w| avail.width.min(w));
        let target_h = self
            .height
            .filter(|h| h.is_finite() && *h >= 0.)
            .unwrap_or_else(|| {
                proposal::metric("size", "size-icon-small").unwrap_or(Self::DEFAULT_HEIGHT)
            });
        let height = if avail.height > 0. {
            target_h.min(avail.height)
        } else {
            0.
        };
        MeasuredChild::new(Size::new(width, height))
    }
    fn paint(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        theme: ContentTheme,
    ) {
        if !self.loading.should_paint(text) {
            self.view = ProgressView::default();
            return;
        }
        self.view
            .set_surface(theme.surface())
            .expect("validated inherited Surface");
        self.view
            .render(scene, self.model, frame, Some(clip), theme.palette);
    }
    fn lifecycle(&mut self, event: Lifecycle) {
        if event == Lifecycle::Unmounted {
            self.loading.reset();
        }
    }
    fn semantics(&self) -> ContentSemantics {
        let mut semantics = ContentSemantics::new(ContentRole::ProgressIndicator, &self.name);
        semantics.value = Some(if self.model.indeterminate {
            self.indeterminate_label
                .clone()
                .unwrap_or_else(|| "Indeterminate".into())
        } else {
            format!("{}%", self.model.value() * 100.)
        });
        semantics.description = self.description.clone();
        semantics
    }
    fn value_range(&self) -> Option<std::ops::RangeInclusive<f64>> {
        (!self.model.indeterminate).then_some(0.0..=100.0)
    }
    // Numeric metadata is read-only. Routing, focus and text services stay passive.
}

fn normalize_fraction(fraction: f32) -> f32 {
    if !fraction.is_finite() {
        return 0.0;
    }
    let clamped = fraction.clamp(0.0, 1.0);
    if clamped == 0.0 { 0.0 } else { clamped }
}

fn progress_ring_percent(fraction: f32) -> u32 {
    (normalize_fraction(fraction) * 100.0)
        .round()
        .clamp(0.0, 100.0) as u32
}

#[cfg_attr(not(feature = "svg-icons"), allow(dead_code))]
#[derive(Clone, Debug, PartialEq, Eq)]
struct RingBitmapKey {
    renderer: u64,
    side_px: u32,
    stroke_bits: u32,
    fraction_bits: u32,
    track_rgba: [u32; 4],
    active_rgba: [u32; 4],
}

#[cfg(feature = "svg-icons")]
fn rgba_svg_hex_and_opacity(color: Rgba) -> (String, f32) {
    let channel = |v: f32| -> u8 {
        if v.is_finite() {
            (v.clamp(0.0, 1.0) * 255.0).round() as u8
        } else {
            0
        }
    };
    let alpha = if color.a.is_finite() {
        color.a.clamp(0.0, 1.0)
    } else {
        0.0
    };
    (
        format!(
            "#{:02x}{:02x}{:02x}",
            channel(color.r),
            channel(color.g),
            channel(color.b)
        ),
        alpha,
    )
}

#[cfg(feature = "svg-icons")]
fn progress_ring_svg(
    fraction: f32,
    stroke_vb: f32,
    track_color: Rgba,
    active_color: Rgba,
) -> String {
    let radius = (12.0 - stroke_vb * 0.5).max(0.5);
    let (track_hex, track_alpha) = rgba_svg_hex_and_opacity(track_color);
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><circle cx="12" cy="12" r="{radius:.3}" fill="none" stroke="{track_hex}" stroke-opacity="{track_alpha:.3}" stroke-width="{stroke_vb:.3}"/>"#,
    );
    if fraction >= 0.9995 {
        let (active_hex, active_alpha) = rgba_svg_hex_and_opacity(active_color);
        svg.push_str(&format!(
            r#"<circle cx="12" cy="12" r="{radius:.3}" fill="none" stroke="{active_hex}" stroke-opacity="{active_alpha:.3}" stroke-width="{stroke_vb:.3}"/>"#,
        ));
    } else if fraction > 0.0005 {
        let (active_hex, active_alpha) = rgba_svg_hex_and_opacity(active_color);
        let angle = fraction * std::f32::consts::TAU;
        let start_y = 12.0 - radius;
        let end_x = 12.0 + radius * angle.sin();
        let end_y = 12.0 - radius * angle.cos();
        let large_arc = usize::from(fraction > 0.5);
        svg.push_str(&format!(
            r#"<path d="M 12.000 {start_y:.3} A {radius:.3} {radius:.3} 0 {large_arc} 1 {end_x:.3} {end_y:.3}" fill="none" stroke="{active_hex}" stroke-opacity="{active_alpha:.3}" stroke-width="{stroke_vb:.3}" stroke-linecap="round"/>"#,
        ));
    }
    svg.push_str("</svg>");
    svg
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LabelSlotMetricsKey {
    font_size_bits: u32,
    backing_scale_bits: u32,
}

const PERCENT_SLOT_SAMPLES: [&str; 10] = [
    "000%", "100%", "222%", "333%", "444%", "555%", "666%", "777%", "888%", "999%",
];

/// Compact, read-only circular progress indicator with percentage text.
/// Reserves a font-measured width covering `0%..=100%` so sibling toolbar items
/// do not shift across refreshes or digit-count transitions.
/// Reuses `progress-track` and secondary label surface tokens without button fill.
#[derive(Clone, Debug)]
pub struct ProgressRingContent {
    fraction: f32,
    name: String,
    tooltip: Option<String>,
    help_revision: u64,
    layout: ViewLayout,
    cached_bitmap: Option<(RingBitmapKey, IconImage)>,
    cached_label_slot: Option<(LabelSlotMetricsKey, Size)>,
}

impl ProgressRingContent {
    pub fn new(fraction: f32, tooltip: impl Into<String>) -> Self {
        let tip = tooltip.into();
        let tooltip = (!tip.trim().is_empty()).then_some(tip);
        let name = tooltip.clone().unwrap_or_else(|| "Progress".into());
        Self {
            fraction: normalize_fraction(fraction),
            name,
            tooltip,
            help_revision: 0,
            layout: ViewLayout::default(),
            cached_bitmap: None,
            cached_label_slot: None,
        }
    }

    pub fn fraction(&self) -> f32 {
        self.fraction
    }

    pub fn percent(&self) -> u32 {
        progress_ring_percent(self.fraction)
    }

    pub fn percent_label(&self) -> String {
        format!("{}%", self.percent())
    }

    pub fn set_fraction(&mut self, fraction: f32) -> bool {
        let next = normalize_fraction(fraction);
        if self.fraction.to_bits() == next.to_bits() {
            return false;
        }
        self.fraction = next;
        self.cached_bitmap = None;
        true
    }

    pub fn tooltip(&self) -> Option<&str> {
        self.tooltip.as_deref()
    }

    pub fn set_tooltip(&mut self, tooltip: Option<String>) -> bool {
        let next = tooltip.filter(|text| !text.trim().is_empty());
        if self.tooltip == next {
            return false;
        }
        self.tooltip = next.clone();
        self.name = next.unwrap_or_else(|| "Progress".into());
        self.help_revision = self
            .help_revision
            .checked_add(1)
            .expect("progress ring help revision exhausted");
        true
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn with_accessible_name(mut self, name: impl Into<String>) -> Self {
        self.set_accessible_name(name);
        self
    }

    pub fn set_accessible_name(&mut self, name: impl Into<String>) {
        let next = name.into();
        if !next.trim().is_empty() {
            self.name = next;
        }
    }

    pub fn layout(&self) -> ViewLayout {
        self.layout
    }

    fn label_slot_metrics(&mut self, text: &mut dyn ButtonTextRenderer) -> Size {
        let key = LabelSlotMetricsKey {
            font_size_bits: text
                .resolved_font_size(proposal::TextRole::UiCaption)
                .to_bits(),
            backing_scale_bits: text.backing_scale().to_bits(),
        };
        if let Some((cached_key, cached_size)) = self.cached_label_slot
            && cached_key == key
        {
            return cached_size;
        }
        let mut max_w = 0.0f32;
        let mut max_h = proposal::TextRole::UiCaption.style().line_height;
        for sample in PERCENT_SLOT_SAMPLES {
            let measured = text.measure_tabular(sample, proposal::TextRole::UiCaption, 1e6);
            if measured.width.is_finite() {
                max_w = max_w.max(measured.width.max(0.0));
            }
            if measured.height.is_finite() && measured.height > 0.0 {
                max_h = max_h.max(measured.height);
            }
        }
        let size = Size::new(max_w, max_h);
        if max_w > 0.0 {
            self.cached_label_slot = Some((key, size));
        }
        size
    }

    fn metrics(text: &mut dyn ButtonTextRenderer) -> (f32, f32, f32, f32) {
        let base_size = proposal::TextRole::UiBody.style().size;
        let resolved = text.resolved_font_size(proposal::TextRole::UiBody);
        let scale = if base_size > 0.0 && resolved.is_finite() && resolved > 0.0 {
            resolved / base_size
        } else {
            1.0
        };
        let ring_diameter = proposal::metric("size", "size-icon-standard").unwrap_or(16.0) * scale;
        let gap = proposal::metric("spacing", "space-tight").unwrap_or(4.0) * scale;
        let pad_x = proposal::metric("spacing", "space-tight").unwrap_or(4.0) * scale;
        let stroke_w =
            (proposal::metric("stroke", "stroke-emphasis").unwrap_or(2.0) * scale).max(1.5);
        (ring_diameter, gap, pad_x, stroke_w)
    }

    fn paint_ring_fallback(
        scene: &mut Scene,
        ring_rect: Rect,
        ring_d: f32,
        stroke: f32,
        fraction: f32,
        track_color: Rgba,
        active_color: Rgba,
    ) {
        let transparent = Rgba::new(0.0, 0.0, 0.0, 0.0);
        scene.push_quad(
            tekes_ui_scene::Quad::new(ring_rect, transparent)
                .with_corner_radius(ring_d * 0.5)
                .with_border(stroke, track_color),
        );
        if fraction >= 0.9995 {
            scene.push_quad(
                tekes_ui_scene::Quad::new(ring_rect, transparent)
                    .with_corner_radius(ring_d * 0.5)
                    .with_border(stroke, active_color),
            );
        } else if fraction > 0.0005 {
            let dot = stroke.min(ring_d * 0.5).max(1.0);
            let mid_r = ((ring_d - dot) * 0.5).max(0.0);
            let arc_len = fraction * std::f32::consts::TAU * mid_r;
            let steps = ((arc_len / (dot * 0.45)).ceil() as usize).clamp(2, 96);
            let center = ring_rect.center();
            for step in 0..=steps {
                let t = step as f32 / steps as f32;
                let angle = fraction * std::f32::consts::TAU * t;
                let px = center.x + mid_r * angle.sin() - dot * 0.5;
                let py = center.y - mid_r * angle.cos() - dot * 0.5;
                scene.push_quad(
                    tekes_ui_scene::Quad::new(Rect::new(px, py, dot, dot), active_color)
                        .with_corner_radius(dot * 0.5),
                );
            }
        }
    }
}

impl Component for ProgressRingContent {
    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Local
    }

    fn has_stable_hooks(&self) -> bool {
        true
    }

    fn supports_prepared_lifecycle(&self) -> bool {
        true
    }

    fn ignores_pointer_actions(&self) -> bool {
        true
    }

    fn help(&self) -> Option<(&str, u64)> {
        self.tooltip.as_deref().map(|tip| (tip, self.help_revision))
    }

    #[cfg(feature = "inspection")]
    fn inspection_properties(&self) -> Option<Vec<InspectionProperty>> {
        Some(vec![
            InspectionProperty::new("component", "ProgressRingContent"),
            InspectionProperty::new("name", &self.name),
            InspectionProperty::new("fraction", self.fraction.to_string()),
            InspectionProperty::new("percent", self.percent().to_string()),
        ])
    }

    fn lifecycle(&mut self, event: Lifecycle) {
        if event == Lifecycle::Unmounted {
            self.cached_bitmap = None;
            self.cached_label_slot = None;
        }
    }

    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        let avail = clean_size(available);
        let (ring_diameter, gap, pad_x, _) = Self::metrics(text);
        let slot = self.label_slot_metrics(text);
        let label = self.percent_label();
        let measured = text.measure_tabular(&label, proposal::TextRole::UiCaption, avail.width);
        let current_w = if measured.width.is_finite() {
            measured.width.max(0.0)
        } else {
            0.0
        };
        let current_h = if measured.height.is_finite() && measured.height > 0.0 {
            measured.height
        } else {
            proposal::TextRole::UiCaption.style().line_height
        };
        let text_w = slot.width.max(current_w);
        let text_h = slot.height.max(current_h);
        let natural_w = pad_x * 2.0 + ring_diameter + gap + text_w;
        let natural_h = ring_diameter.max(text_h);
        MeasuredChild::new(Size::new(
            natural_w.min(avail.width),
            natural_h.min(avail.height),
        ))
    }

    fn min_inline_width(&mut self, text: &mut dyn ButtonTextRenderer) -> f32 {
        self.measure(text, Size::new(1e6, 1e6)).size.width
    }

    fn paint(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        theme: ContentTheme,
    ) {
        let visible = frame.intersection(&clip).filter(|rect| !rect.is_empty());
        self.layout = ViewLayout {
            frame,
            content: frame,
            visible,
        };
        let Some(visible) = visible else {
            self.cached_bitmap = None;
            return;
        };

        let surface = theme.surface();
        let progress_colors = tekes_ui_tokens::surface_palette::resolve_surface(
            theme.palette,
            surface,
            "progress-track",
            "rest",
        )
        .or_else(|_| {
            tekes_ui_tokens::surface_palette::resolve_surface(
                theme.palette,
                "canvas",
                "progress-track",
                "rest",
            )
        })
        .expect("generated ProgressRing Surface packet");
        let track_color = progress_colors
            .boundary
            .unwrap_or(progress_colors.background);
        let active_color = progress_colors.marker.unwrap_or(progress_colors.icon);
        let text_color = theme.foreground.unwrap_or_else(|| {
            tekes_ui_tokens::surface_palette::resolve_surface(
                theme.palette,
                surface,
                "data-category-label",
                "rest",
            )
            .map(|packet| packet.text)
            .unwrap_or(progress_colors.text)
        });

        let (ring_diameter, gap, _, stroke_w) = Self::metrics(text);
        let ring_d = ring_diameter
            .min(frame.size.height)
            .min(frame.size.width)
            .max(0.0);
        if ring_d <= 0.0 {
            return;
        }
        let slot = self.label_slot_metrics(text);
        let label = self.percent_label();
        let measured =
            text.measure_tabular(&label, proposal::TextRole::UiCaption, frame.size.width);
        let current_w = if measured.width.is_finite() {
            measured.width.max(0.0)
        } else {
            0.0
        };
        let text_h = if measured.height.is_finite() && measured.height > 0.0 {
            measured.height.min(frame.size.height)
        } else {
            proposal::TextRole::UiCaption
                .style()
                .line_height
                .min(frame.size.height)
        };
        let reserved_w = slot.width.max(current_w);
        let show_label = current_w > 0.0 && ring_d + gap + current_w <= frame.size.width;
        let label_slot_w = if ring_d + gap + reserved_w <= frame.size.width {
            reserved_w
        } else {
            current_w
        };
        let is_rtl = text.layout_direction().is_rtl();
        let (ring_rect, label_rect) = if show_label {
            let total_w = ring_d + gap + label_slot_w;
            let start_x = frame.min_x() + (frame.size.width - total_w) * 0.5;
            let ring_y = frame.min_y() + (frame.size.height - ring_d) * 0.5;
            let label_y = frame.min_y() + (frame.size.height - text_h) * 0.5;
            if is_rtl {
                (
                    Rect::new(start_x + label_slot_w + gap, ring_y, ring_d, ring_d),
                    Rect::new(start_x, label_y, current_w, text_h),
                )
            } else {
                let slot_x = start_x + ring_d + gap;
                let label_x = slot_x + (label_slot_w - current_w).max(0.0);
                (
                    Rect::new(start_x, ring_y, ring_d, ring_d),
                    Rect::new(label_x, label_y, current_w, text_h),
                )
            }
        } else {
            let ring_x = frame.min_x() + (frame.size.width - ring_d) * 0.5;
            let ring_y = frame.min_y() + (frame.size.height - ring_d) * 0.5;
            (Rect::new(ring_x, ring_y, ring_d, ring_d), Rect::default())
        };
        let stroke_clamped = stroke_w.min(ring_d * 0.35).max(1.0);

        scene.push_clip(visible);
        #[cfg_attr(not(feature = "svg-icons"), allow(unused_mut))]
        let mut drew_bitmap = false;
        #[cfg(feature = "svg-icons")]
        {
            let backing = text.backing_scale();
            let raw_px = (ring_d * backing).ceil();
            if raw_px.is_finite()
                && (1.0..=512.0).contains(&raw_px)
                && let Some(service) = text.icon_renderer()
                && let Some(renderer) = service.resource_identity()
            {
                let side_px = raw_px as u32;
                let key = RingBitmapKey {
                    renderer,
                    side_px,
                    stroke_bits: stroke_clamped.to_bits(),
                    fraction_bits: self.fraction.to_bits(),
                    track_rgba: [track_color.r, track_color.g, track_color.b, track_color.a]
                        .map(f32::to_bits),
                    active_rgba: [
                        active_color.r,
                        active_color.g,
                        active_color.b,
                        active_color.a,
                    ]
                    .map(f32::to_bits),
                };
                if let Some((cached_key, cached_image)) = &self.cached_bitmap
                    && *cached_key == key
                {
                    scene.push_image(tekes_ui_scene::ImageQuad {
                        rect: ring_rect,
                        image: cached_image.id(),
                        opacity: 1.0,
                    });
                    drew_bitmap = true;
                } else {
                    let stroke_vb = (stroke_clamped / ring_d * 24.0).clamp(1.0, 8.0);
                    let svg =
                        progress_ring_svg(self.fraction, stroke_vb, track_color, active_color);
                    if let Ok(tree) =
                        resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default())
                        && let Some(mut pixmap) = resvg::tiny_skia::Pixmap::new(side_px, side_px)
                    {
                        resvg::render(
                            &tree,
                            resvg::tiny_skia::Transform::from_scale(
                                side_px as f32 / 24.0,
                                side_px as f32 / 24.0,
                            ),
                            &mut pixmap.as_mut(),
                        );
                        if let Ok(image) =
                            service.register_icon_bitmap(pixmap.data(), side_px, side_px)
                        {
                            scene.push_image(tekes_ui_scene::ImageQuad {
                                rect: ring_rect,
                                image: image.id(),
                                opacity: 1.0,
                            });
                            self.cached_bitmap = Some((key, image));
                            drew_bitmap = true;
                        }
                    }
                }
            }
        }
        if !drew_bitmap {
            Self::paint_ring_fallback(
                scene,
                ring_rect,
                ring_d,
                stroke_clamped,
                self.fraction,
                track_color,
                active_color,
            );
        }
        if !label_rect.is_empty() {
            text.draw_tabular(
                scene,
                &label,
                proposal::TextRole::UiCaption,
                label_rect,
                ButtonTextAlign::Leading,
                text_color,
            );
        }
        scene.pop_clip();
    }

    fn semantics(&self) -> ContentSemantics {
        let mut semantics = ContentSemantics::new(ContentRole::ProgressIndicator, &self.name);
        semantics.value = Some(self.percent_label());
        semantics
    }

    fn value_range(&self) -> Option<std::ops::RangeInclusive<f64>> {
        Some(0.0..=100.0)
    }
}

#[cfg(test)]
mod accessibility_tests {
    use super::*;

    #[test]
    fn progress_metadata_is_passive_across_known_unknown_known() {
        let mut progress = ProgressContent::new("Transfer progress", 0.45);
        progress.description = Some("Download".into());
        for unknown in [false, true, false] {
            progress.model.indeterminate = unknown;
            let semantics = progress.semantics();
            assert_eq!(semantics.role, ContentRole::ProgressIndicator);
            assert_eq!(semantics.name, "Transfer progress");
            assert_eq!(semantics.description.as_deref(), Some("Download"));
            assert_eq!(
                semantics.value.as_deref(),
                Some(if unknown { "Indeterminate" } else { "45%" })
            );
            assert_eq!(progress.value_range(), (!unknown).then_some(0.0..=100.0));
            assert!(!progress.focusable());
            assert!(!progress.interactive());
            assert!(!progress.requires_text_services());
            assert!(progress.text_surface().is_none());
            for action in [
                AccessibilityAction::Press,
                AccessibilityAction::Focus,
                AccessibilityAction::SetValue("50".into()),
                AccessibilityAction::Increment,
                AccessibilityAction::Decrement,
            ] {
                assert_eq!(
                    progress.accessibility_action(None, &action),
                    ContentResponse::default()
                );
            }
        }
        let custom = progress.with_indeterminate_label("Pending");
        assert_eq!(custom.semantics().value.as_deref(), Some("45%"));
        let mut custom_unknown = custom;
        custom_unknown.set_indeterminate(true);
        assert_eq!(custom_unknown.semantics().value.as_deref(), Some("Pending"));
    }

    #[test]
    fn progress_has_token_intrinsic_height_under_unbounded_scroll_budget() {
        struct NoText;
        impl ButtonTextRenderer for NoText {
            fn measure(&mut self, _: &str, _: proposal::TextRole, _: f32) -> Size {
                Size::default()
            }
            fn draw(
                &mut self,
                _: &mut Scene,
                _: &str,
                _: proposal::TextRole,
                _: Rect,
                _: ButtonTextAlign,
                _: Rgba,
            ) {
            }
        }
        let mut bar = ProgressContent::new("Download", 0.5);
        let mut text = NoText;
        assert_eq!(ProgressContent::DEFAULT_HEIGHT, 12.0);
        let measured = bar.measure(&mut text, Size::new(240., 1e8));
        assert_eq!(
            measured.size,
            Size::new(240., proposal::metric("size", "size-icon-small").unwrap())
        );
        assert_eq!(
            ProgressContent::new("Narrow", 0.5)
                .with_max_width(120.)
                .with_height(18.)
                .measure(&mut text, Size::new(240., 1e8))
                .size,
            Size::new(120., 18.)
        );
    }

    #[test]
    fn progress_ring_is_read_only_normalizes_value_paints_without_button_fill_and_exposes_tooltip_ax()
     {
        struct RingTestText {
            now: Duration,
            draws: Vec<(String, proposal::TextRole, Rect, Rgba)>,
        }
        impl ButtonTextRenderer for RingTestText {
            fn motion_context(&self) -> Option<ControlMotionContext> {
                Some(ControlMotionContext {
                    now: self.now,
                    reduced_motion: true,
                })
            }
            fn measure(&mut self, text: &str, role: proposal::TextRole, width: f32) -> Size {
                Size::new(
                    (text.chars().count() as f32 * 6.5).min(width),
                    role.style().line_height,
                )
            }
            fn draw(
                &mut self,
                _: &mut Scene,
                text: &str,
                role: proposal::TextRole,
                rect: Rect,
                _: ButtonTextAlign,
                ink: Rgba,
            ) {
                self.draws.push((text.to_owned(), role, rect, ink));
            }
        }

        let mut ring = ProgressRingContent::new(f32::NAN, "Sync status");
        assert_eq!(ring.fraction(), 0.0);
        assert_eq!(ring.percent(), 0);
        assert_eq!(ring.percent_label(), "0%");
        assert!(!ring.set_fraction(-0.0));
        assert!(ring.set_fraction(1.4));
        assert_eq!(ring.fraction(), 1.0);
        assert_eq!(ring.percent(), 100);
        assert!(ring.set_fraction(0.42));
        assert_eq!(ring.percent_label(), "42%");

        let semantics = ring.semantics();
        assert_eq!(semantics.role, ContentRole::ProgressIndicator);
        assert_eq!(semantics.name, "Sync status");
        assert_eq!(semantics.value.as_deref(), Some("42%"));
        assert_eq!(ring.value_range(), Some(0.0..=100.0));
        assert!(!ring.focusable());
        assert!(!ring.interactive());
        assert!(ring.ignores_pointer_actions());
        for action in [
            AccessibilityAction::Press,
            AccessibilityAction::Focus,
            AccessibilityAction::SetValue("80".into()),
            AccessibilityAction::Increment,
            AccessibilityAction::Decrement,
        ] {
            assert_eq!(
                ring.accessibility_action(None, &action),
                ContentResponse::default()
            );
        }

        let id = ComponentId(9101);
        let mut host = ContentHost::new(Content::new(id, ring)).unwrap();
        host.set_action_events(true);
        let mut text = RingTestText {
            now: Duration::ZERO,
            draws: Vec::new(),
        };
        let frame = Rect::new(0.0, 0.0, 96.0, 28.0);
        for theme in [tekes_ui_tokens::Theme::LIGHT, tekes_ui_tokens::Theme::DARK] {
            text.draws.clear();
            let mut scene = Scene::new();
            host.render(&mut scene, &mut text, frame, frame, theme.into())
                .unwrap();
            assert!(
                !scene.primitives().iter().any(|prim| matches!(
                    prim,
                    tekes_ui_scene::Primitive::Quad(q)
                        if q.rect == frame && q.fill.a > 0.0
                )),
                "progress ring must not paint a button background fill"
            );
            assert!(
                text.draws
                    .iter()
                    .any(|(label, role, _, _)| label == "42%"
                        && *role == proposal::TextRole::UiCaption),
                "wide slot must draw tabular percentage label"
            );
        }

        let node = host.semantics().into_iter().find(|n| n.id == id).unwrap();
        assert_eq!(node.semantics.description.as_deref(), Some("Sync status"));
        let center = frame.center();
        assert!(!host.event(&ContentEvent::PointerMove(center)).consumed);
        assert!(!host.event(&ContentEvent::PointerDown(center)).consumed);
        assert!(!host.event(&ContentEvent::PointerUp(center)).activated);
        assert_eq!(host.focused(), None);
        assert!(host.drain_action_records().is_empty());

        // Leave after click suppression so re-entry starts a fresh hover dwell
        // request, matching ContentHost's click-dismissal contract.
        host.event(&ContentEvent::PointerMove(Point::new(-1.0, -1.0)));
        host.event(&ContentEvent::PointerMove(center));
        host.render(
            &mut Scene::new(),
            &mut text,
            frame,
            frame,
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
        .unwrap();
        assert!(host.help_tooltip().is_none());
        text.now += Duration::from_secs_f32(proposal::tooltip_hover_delay().unwrap() + 0.5);
        host.render(
            &mut Scene::new(),
            &mut text,
            frame,
            frame,
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
        .unwrap();
        assert_eq!(
            host.help_tooltip().map(|(owner, tip, _)| (owner, tip)),
            Some((id, "Sync status"))
        );

        // Narrow slot degrades cleanly to ring-only without overlapping text.
        text.draws.clear();
        let narrow = Rect::new(0.0, 0.0, 20.0, 28.0);
        let mut narrow_scene = Scene::new();
        host.render(
            &mut narrow_scene,
            &mut text,
            narrow,
            narrow,
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
        .unwrap();
        assert!(!narrow_scene.primitives().is_empty());
        assert!(!text.draws.iter().any(|(label, _, _, _)| label == "42%"));
    }

    #[test]
    fn progress_ring_reserves_stable_cached_width_for_proportional_digits_and_font_scales() {
        struct ProportionalText {
            scale: f32,
            backing: f32,
            measures: usize,
            draws: Vec<(String, Rect, ButtonTextAlign)>,
        }
        impl ProportionalText {
            fn raw_width(&self, text: &str) -> f32 {
                text.chars()
                    .map(|ch| match ch {
                        '1' => 4.0,
                        '5' => 6.0,
                        '6' | '8' => 8.0,
                        '0' | '9' => 7.5,
                        '%' => 9.0,
                        _ => 6.5,
                    })
                    .sum::<f32>()
                    * self.scale
            }
        }
        impl ButtonTextRenderer for ProportionalText {
            fn backing_scale(&self) -> f32 {
                self.backing
            }
            fn resolved_font_size(&mut self, role: proposal::TextRole) -> f32 {
                role.style().size * self.scale
            }
            fn measure(&mut self, text: &str, role: proposal::TextRole, width: f32) -> Size {
                self.measures += 1;
                Size::new(
                    self.raw_width(text).min(width),
                    role.style().line_height * self.scale,
                )
            }
            fn draw(
                &mut self,
                _: &mut Scene,
                text: &str,
                _: proposal::TextRole,
                rect: Rect,
                align: ButtonTextAlign,
                _: Rgba,
            ) {
                self.draws.push((text.to_owned(), rect, align));
            }
        }

        let mut ring = ProgressRingContent::new(0.0, "Quota");
        let mut text = ProportionalText {
            scale: 1.0,
            backing: 1.0,
            measures: 0,
            draws: Vec::new(),
        };
        let baseline = ring.measure(&mut text, Size::new(400.0, 44.0)).size;
        assert_eq!(text.measures, 11);
        let frame = Rect::new(0.0, 0.0, baseline.width, 28.0);
        let mut first_label_rect: Option<Rect> = None;
        for percent in [0, 9, 10, 25, 26, 99, 100] {
            ring.set_fraction(percent as f32 / 100.0);
            let before = text.measures;
            let measured = ring.measure(&mut text, Size::new(400.0, 44.0)).size;
            assert_eq!(measured, baseline, "width must stay stable at {percent}%");
            assert_eq!(
                text.measures - before,
                1,
                "cached slot must not re-measure sample strings at {percent}%"
            );
            text.draws.clear();
            ring.paint(
                &mut Scene::new(),
                &mut text,
                frame,
                frame,
                ContentTheme::from(Palette::from(tekes_ui_tokens::Theme::LIGHT)),
            );
            let expected = format!("{percent}%");
            let (label, rect, align) = text.draws.last().expect("label draw");
            assert_eq!(label, &expected);
            assert_eq!(*align, ButtonTextAlign::Leading);
            assert!(
                rect.size.width >= text.raw_width(&expected),
                "label rect must fit {expected} without truncation"
            );
            if let Some(prev) = first_label_rect {
                assert_eq!(
                    rect.max_x(),
                    prev.max_x(),
                    "label trailing edge must stay fixed at {percent}%"
                );
            } else {
                first_label_rect = Some(*rect);
            }
        }

        // Font scale / DPI change invalidates the cached slot and scales cleanly.
        text.scale = 1.5;
        text.backing = 2.0;
        let scaled_before = text.measures;
        let scaled = ring.measure(&mut text, Size::new(400.0, 80.0)).size;
        assert!(scaled.width > baseline.width);
        assert_eq!(text.measures - scaled_before, 11);
        for pct in 0..=100 {
            let label = format!("{pct}%");
            let w = text.raw_width(&label);
            let (ring_d, gap, pad_x, _) = ProgressRingContent::metrics(&mut text);
            assert!(scaled.width >= pad_x * 2.0 + ring_d + gap + w);
        }
    }
}
