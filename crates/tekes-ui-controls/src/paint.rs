//! Shared token-driven control geometry; clients supply text shaping via their adapter.
use crate::{CheckState, ControlState};
use tekes_ui_scene::{CornerCurve, CornerRadii, Point, Quad, Rect, Scene, ShadowQuad};
use tekes_ui_tokens::{Palette, Rgba, proposal};

/// Semantic foreground tone for quiet/toolbar actions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonTone {
    #[default]
    Default,
    Secondary,
    Warning,
    Error,
}

/// Semantic surface roles mapped directly to the JSON Design System tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceKind {
    Canvas,
    Panel,
    Floating,
    Dialog,
    Code,
}

fn metric(family: &str, name: &str, fallback: f32) -> f32 {
    proposal::metric(family, name).unwrap_or(fallback)
}

fn fallback_surface_colors(palette: Palette) -> tekes_ui_tokens::surface_palette::SurfaceColors {
    tekes_ui_tokens::surface_palette::SurfaceColors {
        background: color(palette, "surface-2"),
        text: color(palette, "primary-text"),
        icon: color(palette, "primary-text"),
        boundary: None,
        focus: Some(color(palette, "border-focused")),
        marker: Some(color(palette, "control-checked-mark")),
        helper: None,
    }
}

pub(crate) fn color(theme: impl Into<Palette>, role: &str) -> Rgba {
    theme
        .into()
        .color(role)
        .unwrap_or(Rgba::new(0., 0., 0., 0.))
}
/// Flat window-chrome ground, shared by Toolbar consumers and split seams.
/// Reuse the existing window-base semantic; no panel boundary or elevation.
/// The allocation, natural row and ancestor clip all bound this paint.
pub(crate) fn toolbar_background(
    scene: &mut Scene,
    allocated: Rect,
    clip: Option<Rect>,
    row_height: f32,
    palette: Palette,
) {
    let row = Rect::new(
        allocated.min_x(),
        allocated.min_y(),
        allocated.size.width,
        allocated.size.height.min(row_height),
    );
    let visible = clip.map_or(Some(row), |clip| row.intersection(&clip));
    if let Some(rect) = visible.filter(|r| r.size.width > 0. && r.size.height > 0.) {
        scene.push_quad(Quad::new(rect, color(palette, "surface-0")));
    }
}

pub(crate) fn surface(scene: &mut Scene, rect: Rect, theme: impl Into<Palette>, panel: bool) {
    surface_at_scale(scene, rect, theme, panel, 1.0);
}

/// Paints a Surface/Panel at the renderer's backing scale. Decorative panel
/// boundaries follow the JSON hairline policy; the legacy `surface` API uses
/// a 1x backing scale for source compatibility.
pub(crate) fn surface_at_scale(
    scene: &mut Scene,
    rect: Rect,
    theme: impl Into<Palette>,
    panel: bool,
    backing_scale: f32,
) {
    surface_kind_at_scale(
        scene,
        rect,
        theme,
        if panel {
            SurfaceKind::Panel
        } else {
            SurfaceKind::Canvas
        },
        backing_scale,
    );
}

/// Paint a semantic surface role using existing color, radius and boundary
/// tokens. All non-canvas roles retain a boundary; its width follows the
/// decorative hairline policy at the host backing scale.
pub(crate) fn surface_kind_at_scale(
    scene: &mut Scene,
    rect: Rect,
    theme: impl Into<Palette>,
    kind: SurfaceKind,
    backing_scale: f32,
) {
    surface_kind_with_curve(
        scene,
        rect,
        theme,
        kind,
        backing_scale,
        CornerCurve::Circular,
    );
}

/// Opt-in helper to paint a semantic surface role with an explicit corner
/// curve profile (e.g. [`CornerCurve::Continuous`] for squircle surfaces).
pub(crate) fn surface_kind_with_curve(
    scene: &mut Scene,
    rect: Rect,
    theme: impl Into<Palette>,
    kind: SurfaceKind,
    backing_scale: f32,
    curve: CornerCurve,
) {
    let elevation_role = match kind {
        SurfaceKind::Floating => "popover",
        SurfaceKind::Dialog => "dialog",
        SurfaceKind::Panel => "panel",
        SurfaceKind::Canvas | SurfaceKind::Code => "none",
    };
    surface_kind_with_elevation_and_curve_at_scale(
        scene,
        rect,
        theme.into(),
        kind,
        backing_scale,
        elevation_role,
        curve,
    );
}

pub(crate) fn surface_kind_with_elevation_at_scale(
    scene: &mut Scene,
    rect: Rect,
    theme: Palette,
    kind: SurfaceKind,
    backing_scale: f32,
    elevation_role: &str,
) {
    surface_kind_with_elevation_and_curve_at_scale(
        scene,
        rect,
        theme,
        kind,
        backing_scale,
        elevation_role,
        CornerCurve::Circular,
    );
}

fn surface_kind_with_elevation_and_curve_at_scale(
    scene: &mut Scene,
    rect: Rect,
    theme: Palette,
    kind: SurfaceKind,
    backing_scale: f32,
    elevation_role: &str,
    curve: CornerCurve,
) {
    let (fill, radius, boundary) = match kind {
        SurfaceKind::Canvas => ("surface-1", "radius-panel", false),
        SurfaceKind::Panel => ("surface-panel", "radius-panel", true),
        SurfaceKind::Floating => ("surface-popover", "radius-floating", true),
        SurfaceKind::Dialog => ("surface-popover", "c-dialog-radius", true),
        SurfaceKind::Code => ("code-surface", "c-code-radius", true),
    };
    let radius = metric("radius", radius, 8.0);
    // JSON layers are front-to-back; painter order is back-to-front. Shadows
    // retain the caller's ancestor clip, never the surface's own bounds.
    for layer in proposal::elevation(elevation_role, theme.theme)
        .iter()
        .rev()
    {
        let mut ink = color(theme, layer.color);
        ink.a *= layer.alpha;
        scene.push_shadow(
            ShadowQuad::new(rect, ink)
                .with_corner_radius(radius)
                .with_offset(Point::new(layer.offset_x, layer.offset_y))
                .with_blur_radius(layer.blur_radius)
                .with_outset(layer.spread),
        );
    }
    let mut q = Quad::new(rect, color(theme, fill))
        .with_corner_radius(radius)
        .with_corner_curve(curve);
    if boundary {
        let (width, ink) = decorative_border(theme, backing_scale);
        q = q.with_border(width, ink);
    }
    scene.push_quad(q);
}
#[allow(clippy::too_many_arguments)]
pub(crate) fn surface_kind_with_elevation_colors_at_scale(
    scene: &mut Scene,
    rect: Rect,
    theme: Palette,
    kind: SurfaceKind,
    backing_scale: f32,
    elevation_role: &str,
    colors: tekes_ui_tokens::surface_palette::SurfaceColors,
) {
    let radius_token = match kind {
        SurfaceKind::Canvas | SurfaceKind::Panel => "radius-panel",
        SurfaceKind::Floating => "radius-floating",
        SurfaceKind::Dialog => "c-dialog-radius",
        SurfaceKind::Code => "c-code-radius",
    };
    surface_kind_with_elevation_colors_radius_at_scale(
        scene,
        rect,
        theme,
        kind,
        backing_scale,
        elevation_role,
        colors,
        radius_token,
    );
}
#[allow(clippy::too_many_arguments)]
pub(crate) fn surface_kind_with_elevation_colors_radius_at_scale(
    scene: &mut Scene,
    rect: Rect,
    theme: Palette,
    kind: SurfaceKind,
    backing_scale: f32,
    elevation_role: &str,
    colors: tekes_ui_tokens::surface_palette::SurfaceColors,
    radius_token: &str,
) {
    let radius = metric("radius", radius_token, 8.0);
    surface_kind_with_elevation_colors_radius_value_at_scale(
        scene,
        rect,
        theme,
        kind,
        backing_scale,
        elevation_role,
        colors,
        radius,
    );
}
#[allow(clippy::too_many_arguments)]
pub(crate) fn surface_kind_with_elevation_colors_radius_value_at_scale(
    scene: &mut Scene,
    rect: Rect,
    theme: Palette,
    kind: SurfaceKind,
    backing_scale: f32,
    elevation_role: &str,
    colors: tekes_ui_tokens::surface_palette::SurfaceColors,
    radius: f32,
) {
    let framed = !matches!(kind, SurfaceKind::Canvas);
    // JSON layers are front-to-back; painter order is back-to-front. Shadows
    // retain the caller's ancestor clip, never the surface's own bounds.
    for layer in proposal::elevation(elevation_role, theme.theme)
        .iter()
        .rev()
    {
        let mut ink = color(theme, layer.color);
        ink.a *= layer.alpha;
        scene.push_shadow(
            ShadowQuad::new(rect, ink)
                .with_corner_radius(radius)
                .with_offset(Point::new(layer.offset_x, layer.offset_y))
                .with_blur_radius(layer.blur_radius)
                .with_outset(layer.spread),
        );
    }
    let mut q = Quad::new(rect, colors.background).with_corner_radius(radius);
    if framed && let Some(ink) = colors.boundary {
        q = q.with_border(decorative_border(theme, backing_scale).0, ink);
    }
    scene.push_quad(q);
}
// Panel's original paint order places children between the semantic Surface
// fill/elevation and the Surface boundary/focus decoration.
#[derive(Clone, Copy)]
enum PanelSurfaceKind {
    Standard,
    Canvas,
    Composer,
}
#[derive(Clone, Copy)]
enum PanelSurfacePhase {
    Background,
    Boundary,
}
fn panel_surface_parts(
    scene: &mut Scene,
    rect: Rect,
    palette: Palette,
    surface: &str,
    kind: PanelSurfaceKind,
    backing_scale: f32,
    phase: PanelSurfacePhase,
) -> Result<(), tekes_ui_tokens::surface_palette::SurfaceError> {
    let (fill, border, shadows) = match phase {
        PanelSurfacePhase::Background => (true, false, true),
        PanelSurfacePhase::Boundary => (false, true, false),
    };
    let framed = !matches!(kind, PanelSurfaceKind::Canvas);
    let colors = tekes_ui_tokens::surface_palette::resolve_surface(
        palette,
        surface,
        if framed { "surface-frame" } else { "content" },
        "rest",
    )?;
    let background = if matches!(kind, PanelSurfaceKind::Composer) {
        color(palette, "c-composer-ground")
    } else {
        colors.background
    };
    let radius = metric("radius", "radius-panel", 10.0);
    for layer in proposal::elevation("panel", palette.theme)
        .iter()
        .rev()
        .filter(|_| shadows && framed)
    {
        let mut ink = color(palette, layer.color);
        ink.a *= layer.alpha;
        scene.push_shadow(
            ShadowQuad::new(rect, ink)
                .with_corner_radius(radius)
                .with_offset(Point::new(layer.offset_x, layer.offset_y))
                .with_blur_radius(layer.blur_radius)
                .with_outset(layer.spread),
        );
    }
    let mut quad = Quad::new(
        rect,
        if fill {
            background
        } else {
            Rgba::new(0., 0., 0., 0.)
        },
    )
    .with_corner_radius(radius);
    if border
        && framed
        && let Some(ink) = colors.boundary
    {
        let (width, _) = decorative_border(palette, backing_scale);
        quad = quad.with_border(width, ink);
    }
    scene.push_quad(quad);
    Ok(())
}

/// Paint the existing Panel fill/elevation and decorative boundary on an
/// explicit semantic Surface. This uses the same phases as PanelContent;
/// callers with owned children can keep using its separate paint order.
/// Invalid Surface resolution returns before the Scene is changed.
pub(crate) fn panel_on_surface_at_scale(
    scene: &mut Scene,
    rect: Rect,
    palette: Palette,
    surface: &str,
    backing_scale: f32,
) -> Result<(), tekes_ui_tokens::surface_palette::SurfaceError> {
    panel_surface_parts(
        scene,
        rect,
        palette,
        surface,
        PanelSurfaceKind::Standard,
        backing_scale,
        PanelSurfacePhase::Background,
    )?;
    panel_surface_parts(
        scene,
        rect,
        palette,
        surface,
        PanelSurfaceKind::Standard,
        backing_scale,
        PanelSurfacePhase::Boundary,
    )
}

pub(crate) fn panel_background(
    scene: &mut Scene,
    rect: Rect,
    palette: Palette,
    surface: &str,
    canvas: bool,
    backing_scale: f32,
) {
    let _ = panel_surface_parts(
        scene,
        rect,
        palette,
        surface,
        if canvas {
            PanelSurfaceKind::Canvas
        } else {
            PanelSurfaceKind::Standard
        },
        backing_scale,
        PanelSurfacePhase::Background,
    );
}

pub(crate) fn panel_composer_background(
    scene: &mut Scene,
    rect: Rect,
    palette: Palette,
    surface: &str,
    backing_scale: f32,
) {
    let _ = panel_surface_parts(
        scene,
        rect,
        palette,
        surface,
        PanelSurfaceKind::Composer,
        backing_scale,
        PanelSurfacePhase::Background,
    );
}

pub(crate) fn panel_boundary(
    scene: &mut Scene,
    rect: Rect,
    palette: Palette,
    surface: &str,
    canvas: bool,
    backing_scale: f32,
    focused: bool,
) {
    if !canvas {
        let _ = panel_surface_parts(
            scene,
            rect,
            palette,
            surface,
            PanelSurfaceKind::Standard,
            backing_scale,
            PanelSurfacePhase::Boundary,
        );
    }
    if focused {
        let radius = metric("radius", "radius-panel", 10.0);
        focus_ring(scene, rect, palette, radius);
    }
}
/// Decorative frame, following layout.json hairline policy. Never use this
/// for a necessary control boundary or a focus/selection indicator.
pub(crate) fn decorative_border(theme: impl Into<Palette>, backing_scale: f32) -> (f32, Rgba) {
    let theme = theme.into();
    let width = if theme.theme.contrast == tekes_ui_tokens::Contrast::Increased {
        metric("stroke", "stroke-rule", 1.0)
    } else {
        1.0 / if backing_scale.is_finite() && backing_scale > 0.0 {
            backing_scale
        } else {
            1.0
        }
    };
    (width, color(theme, "separator"))
}
pub(crate) const FOCUS_STROKE_WIDTH: f32 = 0.5;
pub(crate) const FOCUS_OUTSET: f32 = 0.5;

/// Normal-theme focus inner stroke width read from `c-focus-stroke-width` (default 0.5pt).
pub(crate) fn focus_stroke_width() -> f32 {
    proposal::metric("stroke", "c-focus-stroke-width").unwrap_or(FOCUS_STROKE_WIDTH)
}

/// Normal-theme focus outer soft cushion halo width read from `c-focus-halo-width` (default 0.0pt).
pub(crate) fn focus_halo_width() -> f32 {
    proposal::metric("stroke", "c-focus-halo-width").unwrap_or(0.0)
}

/// Primary focus stroke color for the current theme: neutral `border-focused`
/// across ordinary and increased-contrast themes.
pub(crate) fn focus_ring_ink(palette: Palette) -> Rgba {
    color(palette, "border-focused")
}

/// Outer soft cushion halo color for normal themes (`focus-ring-halo`).
/// Returns fully transparent when the token is absent or zero-alpha (e.g. `*-ic`).
pub(crate) fn focus_halo_ink(palette: Palette) -> Rgba {
    palette
        .color("focus-ring-halo")
        .or_else(|| proposal::render_color("focus-ring-halo", palette.theme))
        .unwrap_or(Rgba::new(0., 0., 0., 0.))
}

/// Push the optional soft outer cushion halo quad outside `rect.inset(-inner_outset)`
/// (no-op when width or alpha is 0).
pub(crate) fn push_focus_halo(
    scene: &mut Scene,
    rect: Rect,
    radii: CornerRadii,
    inner_outset: f32,
    halo_w: f32,
    halo_ink: Rgba,
) {
    if halo_w <= 0.0 || halo_ink.a <= 0.0 {
        return;
    }
    let total = inner_outset + halo_w;
    let expand = |r: f32| if r > 0.0 { r + total } else { 0.0 };
    let halo_radii = CornerRadii {
        top_left: expand(radii.top_left),
        top_right: expand(radii.top_right),
        bottom_right: expand(radii.bottom_right),
        bottom_left: expand(radii.bottom_left),
    };
    scene.push_quad(
        Quad::new(rect.inset(-total), Rgba::new(0., 0., 0., 0.))
            .with_corner_radii(halo_radii)
            .with_border(halo_w, halo_ink),
    );
}

/// Independent keyboard/editing focus ring.
/// - When `palette.focus_ring_visible()` is `false`: no focus border or halo is drawn.
/// - In normal light/dark themes (F1): paints a crisp translucent `c-focus-stroke-width` (0.5pt)
///   neutral stroke (`border-focused`) at `rect.inset(-0.5)` plus an optional outer soft
///   `c-focus-halo-width` halo (`focus-ring-halo`, omitted when width is 0).
/// - In increased-contrast themes (`*-ic`): paints the strict 2pt opaque `border-focused`
///   ring at `rect.inset(-4.0)` with no halo.
///
/// Hosts keep their ancestor viewport clip; this never changes layout or hit targets.
pub(crate) fn focus_ring(scene: &mut Scene, rect: Rect, theme: impl Into<Palette>, radius: f32) {
    focus_ring_for_palette(scene, rect, theme.into(), CornerRadii::uniform(radius));
}

pub(crate) fn focus_ring_for_palette(
    scene: &mut Scene,
    rect: Rect,
    palette: Palette,
    radii: CornerRadii,
) {
    if !palette.focus_ring_visible() {
        return;
    }
    let ink = focus_ring_ink(palette);
    if palette.theme.contrast == tekes_ui_tokens::Contrast::Increased {
        focus_ring_with_radii(scene, rect, ink, radii);
    } else {
        push_focus_halo(
            scene,
            rect,
            radii,
            FOCUS_OUTSET,
            focus_halo_width(),
            focus_halo_ink(palette),
        );
        focus_crisp_with_radii(scene, rect, ink, radii);
    }
}

pub(crate) fn focus_crisp_with_radii(scene: &mut Scene, rect: Rect, ink: Rgba, radii: CornerRadii) {
    let outset = FOCUS_OUTSET;
    let stroke_w = focus_stroke_width();
    let expand = |r: f32, outset: f32| if r > 0.0 { r + outset } else { 0.0 };
    let ring_radii = CornerRadii {
        top_left: expand(radii.top_left, outset),
        top_right: expand(radii.top_right, outset),
        bottom_right: expand(radii.bottom_right, outset),
        bottom_left: expand(radii.bottom_left, outset),
    };
    scene.push_quad(
        Quad::new(rect.inset(-outset), Rgba::new(0., 0., 0., 0.))
            .with_corner_radii(ring_radii)
            .with_border(stroke_w, ink),
    );
}

pub(crate) fn focus_ring_with_color(scene: &mut Scene, rect: Rect, ink: Rgba, radius: f32) {
    focus_ring_with_radii(scene, rect, ink, CornerRadii::uniform(radius));
}

pub(crate) fn focus_ring_with_radii(scene: &mut Scene, rect: Rect, ink: Rgba, radii: CornerRadii) {
    let metrics = crate::extended::FocusRingMetrics::new(1.0);
    let outset = metrics.outset();
    let expand = |r: f32| if r > 0.0 { r + outset } else { 0.0 };
    let outer_radii = CornerRadii {
        top_left: expand(radii.top_left),
        top_right: expand(radii.top_right),
        bottom_right: expand(radii.bottom_right),
        bottom_left: expand(radii.bottom_left),
    };
    scene.push_quad(
        Quad::new(rect.inset(-outset), Rgba::new(0., 0., 0., 0.))
            .with_corner_radii(outer_radii)
            .with_border(metrics.width, ink),
    );
}

/// Elevated grouped-capsule surface over a flat toolbar ground.
pub(crate) fn toolbar_capsule_background(
    scene: &mut Scene,
    rect: Rect,
    clip: Option<Rect>,
    palette: Palette,
    radius: f32,
) {
    if rect.size.width <= 0. || rect.size.height <= 0. {
        return;
    }
    let fill = tekes_ui_tokens::surface_palette::resolve_surface(
        palette,
        "panel",
        "surface-frame",
        "rest",
    )
    .unwrap_or_else(|_| fallback_surface_colors(palette))
    .background;
    if let Some(clip) = clip {
        scene.push_clip(clip);
    }
    for layer in proposal::elevation("panel", palette.theme).iter().rev() {
        let mut ink = color(palette, layer.color);
        ink.a *= layer.alpha;
        scene.push_shadow(
            ShadowQuad::new(rect, ink)
                .with_corner_radius(radius)
                .with_offset(Point::new(layer.offset_x, layer.offset_y))
                .with_blur_radius(layer.blur_radius)
                .with_outset(layer.spread),
        );
    }
    scene.push_quad(Quad::new(rect, fill).with_corner_radius(radius));
    if clip.is_some() {
        scene.pop_clip();
    }
}

/// Crisp hairline capsule perimeter and pixel-aligned internal segment dividers.
#[allow(clippy::too_many_arguments)]
pub(crate) fn toolbar_capsule_boundary(
    scene: &mut Scene,
    rect: Rect,
    clip: Option<Rect>,
    palette: Palette,
    backing_scale: f32,
    radius: f32,
    horizontal: bool,
    divider_positions: &[f32],
) {
    if rect.size.width <= 0. || rect.size.height <= 0. {
        return;
    }
    let (stroke, ink) = decorative_border(palette, backing_scale);
    let scale = if backing_scale.is_finite() && backing_scale > 0.0 {
        backing_scale
    } else {
        1.0
    };
    let snap = |v: f32| (v * scale).round() / scale;
    let cross_len = if horizontal {
        rect.size.height
    } else {
        rect.size.width
    };
    let inset = snap(metric("spacing", "space-tight", 4.0).min((cross_len * 0.25).max(stroke)));
    if let Some(clip) = clip {
        scene.push_clip(clip);
    }
    for &pos in divider_positions {
        let min_pos = snap(pos - stroke * 0.5);
        let divider = if horizontal {
            let h = (rect.size.height - inset * 2.0).max(0.0);
            Rect::new(min_pos, snap(rect.min_y() + inset), stroke, h)
        } else {
            let w = (rect.size.width - inset * 2.0).max(0.0);
            Rect::new(snap(rect.min_x() + inset), min_pos, w, stroke)
        };
        if divider.size.width > 0.0 && divider.size.height > 0.0 {
            scene.push_quad(Quad::new(divider, ink));
        }
    }
    scene.push_quad(
        Quad::new(rect, Rgba::new(0., 0., 0., 0.))
            .with_corner_radius(radius)
            .with_border(stroke, ink),
    );
    if clip.is_some() {
        scene.pop_clip();
    }
}

#[cfg(test)]
pub(crate) fn button(
    scene: &mut Scene,
    rect: Rect,
    theme: impl Into<Palette>,
    state: ControlState,
) -> Rgba {
    button_with_radius(
        scene,
        rect,
        theme.into(),
        state,
        metric("radius", "c-button-md-radius", 8.0),
    )
}
#[cfg(test)]
fn button_with_radius(
    scene: &mut Scene,
    rect: Rect,
    theme: Palette,
    state: ControlState,
    radius: f32,
) -> Rgba {
    button_variant_with_interaction(
        scene,
        rect,
        theme,
        state,
        ButtonVariant::Quiet,
        radius,
        if state.hovered { 1. } else { 0. },
        if state.pressed { 1. } else { 0. },
    )
}

#[cfg(test)]
pub(crate) fn checkbox(
    scene: &mut Scene,
    rect: Rect,
    theme: impl Into<Palette>,
    state: ControlState,
    checked: CheckState,
) -> Rgba {
    let theme = theme.into();
    let checked_ink = checked != CheckState::Unchecked && !state.disabled;
    let fill = if state.disabled {
        "surface-2"
    } else if checked_ink {
        if state.pressed {
            "control-checked-pressed"
        } else if state.hovered {
            "control-checked-hover"
        } else {
            "control-checked-ground"
        }
    } else if state.selected {
        if state.hovered {
            "row-selection-hover"
        } else {
            "row-selection"
        }
    } else if state.pressed {
        "button-pressed"
    } else if state.hovered {
        "button-hover"
    } else {
        "surface-2"
    };
    let boundary = check_surface_colors(theme, "canvas", state, checked)
        .boundary
        .unwrap_or(Rgba::new(0., 0., 0., 0.));
    let radius = metric("radius", "c-checkbox-radius", 4.0);
    let ink = color(
        theme,
        if checked_ink {
            "control-checked-mark"
        } else if state.disabled {
            "tertiary-text"
        } else {
            "primary-text"
        },
    );
    scene.push_quad(
        Quad::new(rect, color(theme, fill))
            .with_corner_radius(radius)
            .with_border(metric("stroke", "stroke-rule", 1.0), boundary),
    );
    if checked == CheckState::Mixed {
        scene.push_quad(
            Quad::new(
                Rect::new(
                    rect.min_x() + 4.,
                    rect.center().y - 1.,
                    rect.size.width - 8.,
                    2.,
                ),
                ink,
            )
            .with_corner_radius(1.),
        );
    } else if checked == CheckState::Checked {
        let stroke = metric("size", "size-icon-artboard-stroke", 1.5);
        for (a, b) in [((0.20, 0.50), (0.42, 0.72)), ((0.42, 0.72), (0.80, 0.28))] {
            let ax = rect.min_x() + rect.size.width * a.0;
            let ay = rect.min_y() + rect.size.height * a.1;
            let dx = rect.size.width * (b.0 - a.0);
            let dy = rect.size.height * (b.1 - a.1);
            let steps = dx.abs().max(dy.abs()).ceil().max(1.) as usize;
            for n in 0..=steps {
                let t = n as f32 / steps as f32;
                scene.push_quad(
                    Quad::new(Rect::new(ax + dx * t, ay + dy * t, stroke, stroke), ink)
                        .with_corner_radius(stroke / 2.),
                );
            }
        }
    }

    if state.focused && state.focus_visible && !state.disabled {
        focus_ring(scene, rect, theme, radius);
    }
    ink
}
pub(crate) fn control_surface_state(state: ControlState) -> &'static str {
    match (state.selected, state.disabled, state.pressed, state.hovered) {
        (true, true, _, _) => "selected-disabled",
        (_, true, _, _) => "disabled",
        (true, _, true, _) => "selected-pressed",
        (_, _, true, _) => "pressed",
        (true, _, _, true) => "selected-hover",
        (_, _, _, true) => "hover",
        (true, _, _, _) => "selected",
        _ => "rest",
    }
}

/// Complete generated marker bundle; the surrounding label resolves `control-label` separately.
pub(crate) fn check_surface_colors(
    palette: Palette,
    surface: &str,
    state: ControlState,
    checked: CheckState,
) -> tekes_ui_tokens::surface_palette::SurfaceColors {
    use tekes_ui_tokens::surface_palette::{SurfaceOptions, resolve_surface_with_options};
    let usage = match checked {
        CheckState::Unchecked => "check-unchecked",
        CheckState::Checked => "check-checked",
        CheckState::Mixed => "check-mixed",
    };
    let state_name = control_surface_state(state);
    resolve_surface_with_options(
        palette,
        surface,
        usage,
        state_name,
        SurfaceOptions {
            error: state.error,
            read_only: false,
        },
    )
    .unwrap_or_else(|_| fallback_surface_colors(palette))
}

pub(crate) fn choice_label_color(palette: Palette, surface: &str, state: ControlState) -> Rgba {
    tekes_ui_tokens::surface_palette::resolve_surface(
        palette,
        surface,
        "control-label",
        control_surface_state(state),
    )
    .map(|colors| colors.text)
    .unwrap_or_else(|_| color(palette, "primary-text"))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn checkbox_on_surface_with_progress(
    scene: &mut Scene,
    rect: Rect,
    palette: Palette,
    state: ControlState,
    checked: CheckState,
    surface: &str,
    check_progress: f32,
    mark_state: CheckState,
) -> Rgba {
    let progress = if check_progress.is_finite() {
        check_progress.clamp(0., 1.)
    } else if checked == CheckState::Unchecked {
        0.
    } else {
        1.
    };
    let active_mark = if mark_state == CheckState::Unchecked {
        CheckState::Checked
    } else {
        mark_state
    };
    let (colors, draw_mark) = if progress <= 0. {
        (
            check_surface_colors(palette, surface, state, CheckState::Unchecked),
            None,
        )
    } else if progress >= 1. {
        let resolved = if checked == CheckState::Unchecked {
            active_mark
        } else {
            checked
        };
        (
            check_surface_colors(palette, surface, state, resolved),
            Some(resolved),
        )
    } else {
        let unchecked = check_surface_colors(palette, surface, state, CheckState::Unchecked);
        let target_checked = check_surface_colors(palette, surface, state, active_mark);
        (
            mix_button_colors(unchecked, target_checked, progress),
            Some(active_mark),
        )
    };
    let radius = metric("radius", "c-checkbox-radius", 4.0);
    let ink = colors.marker.unwrap_or(colors.icon);
    let mut quad = Quad::new(rect, colors.background).with_corner_radius(radius);
    if let Some(boundary) = colors.boundary {
        quad = quad.with_border(metric("stroke", "stroke-rule", 1.0), boundary);
    }
    scene.push_quad(quad);
    if draw_mark == Some(CheckState::Mixed) {
        scene.push_quad(
            Quad::new(
                Rect::new(
                    rect.min_x() + 4.,
                    rect.center().y - 1.,
                    rect.size.width - 8.,
                    2.,
                ),
                ink,
            )
            .with_corner_radius(1.),
        );
    } else if draw_mark == Some(CheckState::Checked) {
        let stroke = metric("size", "size-icon-artboard-stroke", 1.5);
        for (a, b) in [((0.20, 0.50), (0.42, 0.72)), ((0.42, 0.72), (0.80, 0.28))] {
            let ax = rect.min_x() + rect.size.width * a.0;
            let ay = rect.min_y() + rect.size.height * a.1;
            let dx = rect.size.width * (b.0 - a.0);
            let dy = rect.size.height * (b.1 - a.1);
            let steps = dx.abs().max(dy.abs()).ceil().max(1.) as usize;
            for n in 0..=steps {
                let t = n as f32 / steps as f32;
                scene.push_quad(
                    Quad::new(Rect::new(ax + dx * t, ay + dy * t, stroke, stroke), ink)
                        .with_corner_radius(stroke / 2.),
                );
            }
        }
    }

    if state.focused && state.focus_visible && !state.disabled && colors.focus.is_some() {
        focus_ring(scene, rect, palette, radius);
    }
    ink
}
pub(crate) fn skeleton(scene: &mut Scene, rect: Rect, theme: impl Into<Palette>) {
    let _ = skeleton_on_surface(scene, rect, theme.into(), "canvas");
}
/// Resolve the complete shared packet before changing the scene. Geometry and
/// surface-2 fill are the original Skeleton; its necessary border stays inside
/// the same frame. No intrinsic extent, animation phase or state is introduced.
pub(crate) fn skeleton_on_surface(
    scene: &mut Scene,
    rect: Rect,
    palette: Palette,
    surface: &str,
) -> Result<(), tekes_ui_tokens::surface_palette::SurfaceError> {
    use tekes_ui_tokens::surface_palette::{SurfaceError, resolve_surface};
    let colors = resolve_surface(palette, surface, "skeleton", "rest")?;
    let boundary = colors.boundary.ok_or(SurfaceError::UnknownRole)?;
    let stroke = metric("stroke", "stroke-rule", 1.0);
    let radius = metric("radius", "radius-badge", 4.0);
    scene.push_quad(Quad::new(rect, colors.background).with_corner_radius(radius));
    scene.push_quad(
        Quad::new(rect, Rgba::new(0., 0., 0., 0.))
            .with_corner_radius(radius)
            .with_border(stroke, boundary),
    );
    Ok(())
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonVariant {
    #[default]
    Quiet,
    Primary,
    /// Secondary action with a visible resting surface and subtle hairline border.
    Secondary,
    /// Inline destructive action with a tinted subtle surface and destructive foreground.
    Destructive,
    /// High-emphasis solid destructive confirm action for irreversible confirmation dialogs.
    DestructiveSolid,
    /// Quiet action whose resting surface inherits its parent panel.
    Panel,
    /// Quiet action on the existing window toolbar Surface.
    Toolbar,
}
#[cfg(test)]
pub(crate) fn button_variant(
    scene: &mut Scene,
    rect: Rect,
    theme: impl Into<Palette>,
    state: ControlState,
    variant: ButtonVariant,
) -> Rgba {
    button_variant_with_radius(
        scene,
        rect,
        theme.into(),
        state,
        variant,
        metric("radius", "c-button-md-radius", 8.0),
    )
}
/// Size-aware production Button paint; legacy painters retain their md radius.
#[cfg(test)]
pub(crate) fn button_variant_with_radius(
    scene: &mut Scene,
    rect: Rect,
    theme: Palette,
    state: ControlState,
    variant: ButtonVariant,
    radius: f32,
) -> Rgba {
    button_variant_with_interaction(
        scene,
        rect,
        theme,
        state,
        variant,
        radius,
        if state.hovered { 1. } else { 0. },
        if state.pressed { 1. } else { 0. },
    )
}

/// Component-owned interaction progress changes only presentation colors;
/// layout, semantic state, hit testing and independent focus remain immediate.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn button_variant_with_interaction(
    scene: &mut Scene,
    rect: Rect,
    theme: Palette,
    state: ControlState,
    variant: ButtonVariant,
    radius: f32,
    hover_progress: f32,
    pressed_progress: f32,
) -> Rgba {
    button_variant_with_selection_fill(
        scene,
        rect,
        theme,
        state,
        variant,
        radius,
        hover_progress,
        pressed_progress,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn button_variant_with_selection_fill(
    scene: &mut Scene,
    rect: Rect,
    theme: Palette,
    state: ControlState,
    variant: ButtonVariant,
    radius: f32,
    hover_progress: f32,
    pressed_progress: f32,
    selection_fill_only: bool,
) -> Rgba {
    let solid_variant = matches!(
        variant,
        ButtonVariant::Primary | ButtonVariant::DestructiveSolid
    );
    let container_variant = matches!(
        variant,
        ButtonVariant::Primary
            | ButtonVariant::Secondary
            | ButtonVariant::Destructive
            | ButtonVariant::DestructiveSolid
    );
    let primary = variant == ButtonVariant::Primary && !state.disabled;
    let (rest, hover, pressed) = if state.disabled {
        if container_variant {
            (
                "button-disabled-ground",
                "button-disabled-ground",
                "button-disabled-ground",
            )
        } else if variant == ButtonVariant::Panel {
            ("surface-panel", "surface-panel", "surface-panel")
        } else {
            ("surface-2", "surface-2", "surface-2")
        }
    } else if primary {
        (
            "action-primary-ground",
            "action-primary-hover",
            "action-primary-pressed",
        )
    } else if variant == ButtonVariant::DestructiveSolid {
        (
            "destructive-solid-ground",
            "destructive-solid-hover",
            "destructive-solid-pressed",
        )
    } else if variant == ButtonVariant::Destructive {
        if state.selected {
            (
                "destructive-subtle-hover",
                "destructive-subtle-pressed",
                "destructive-subtle-pressed",
            )
        } else {
            (
                "destructive-subtle-ground",
                "destructive-subtle-hover",
                "destructive-subtle-pressed",
            )
        }
    } else if variant == ButtonVariant::Secondary {
        if state.selected {
            (
                "row-selection",
                "row-selection-hover",
                "button-secondary-pressed",
            )
        } else {
            (
                "button-secondary-ground",
                "button-secondary-hover",
                "button-secondary-pressed",
            )
        }
    } else if state.selected {
        (
            "row-selection",
            "row-selection-hover",
            if variant == ButtonVariant::Panel {
                "button-pressed"
            } else {
                "row-selection"
            },
        )
    } else {
        (
            if variant == ButtonVariant::Panel {
                "surface-panel"
            } else {
                "surface-2"
            },
            "button-hover",
            "button-pressed",
        )
    };
    let progress = |value: f32| {
        if value.is_finite() {
            value.clamp(0., 1.)
        } else {
            0.
        }
    };
    let mix = |a: Rgba, b: Rgba, t: f32| mix_rgba_linear(a, b, t);
    let pressed_progress = if state.selected && variant == ButtonVariant::Quiet {
        0.
    } else {
        pressed_progress
    };
    let fill = mix(
        mix(
            color(theme, rest),
            color(theme, hover),
            progress(hover_progress),
        ),
        color(theme, pressed),
        progress(pressed_progress),
    );
    let boundary = if state.disabled {
        if container_variant {
            "separator"
        } else {
            "none"
        }
    } else if state.error {
        proposal::control_boundary("error", theme.theme).unwrap_or("status-failed")
    } else if variant == ButtonVariant::Secondary {
        "button-secondary-border"
    } else if variant == ButtonVariant::Destructive {
        "destructive-subtle-border"
    } else if solid_variant {
        "fill"
    } else if state.selected && !selection_fill_only {
        proposal::control_boundary("selected", theme.theme).unwrap_or("none")
    } else {
        let role = match variant {
            ButtonVariant::Panel => "action-panel",
            _ => "action-quiet",
        };
        proposal::control_boundary(role, theme.theme).unwrap_or("none")
    };
    let stroke = metric("stroke", "stroke-rule", 1.0);
    let quad = Quad::new(rect, fill).with_corner_radius(radius);
    let quad = match boundary {
        "none" => quad,
        "fill" => quad.with_border(stroke, fill),
        color_role => quad.with_border(stroke, color(theme, color_role)),
    };
    scene.push_quad(quad);
    if state.focused && state.focus_visible && !state.disabled {
        focus_ring(scene, rect, theme, radius);
    }
    color(
        theme,
        if state.disabled {
            if container_variant {
                "disabled-text"
            } else {
                "tertiary-text"
            }
        } else {
            match variant {
                ButtonVariant::Primary => "action-primary-foreground",
                ButtonVariant::Destructive => "status-failed",
                ButtonVariant::DestructiveSolid => "destructive-solid-foreground",
                ButtonVariant::Secondary
                | ButtonVariant::Quiet
                | ButtonVariant::Panel
                | ButtonVariant::Toolbar => "primary-text",
            }
        },
    )
}

// Surface override for the original EmptyState action; legacy callers retain
// their existing palette path unless their Button owner supplies a Surface.
pub(crate) fn button_surface_colors(
    palette: Palette,
    surface: &str,
    state: ControlState,
    variant: ButtonVariant,
    hover: f32,
    pressed: f32,
) -> tekes_ui_tokens::surface_palette::SurfaceColors {
    button_surface_colors_with_tone(
        palette,
        surface,
        state,
        variant,
        hover,
        pressed,
        ButtonTone::Default,
        false,
    )
}

fn resolve_tone_foreground(
    palette: Palette,
    surface: &str,
    tone: ButtonTone,
    disabled: bool,
) -> Option<Rgba> {
    if disabled {
        return None;
    }
    let usage = match tone {
        ButtonTone::Default => return None,
        ButtonTone::Secondary => "data-category-label",
        ButtonTone::Warning => "content-status-running",
        ButtonTone::Error => "content-status-failed",
    };
    tekes_ui_tokens::surface_palette::resolve_surface(palette, surface, usage, "rest")
        .ok()
        .map(|colors| colors.text)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn button_surface_colors_with_tone(
    palette: Palette,
    surface: &str,
    state: ControlState,
    variant: ButtonVariant,
    hover: f32,
    pressed: f32,
    tone: ButtonTone,
    transparent_rest: bool,
) -> tekes_ui_tokens::surface_palette::SurfaceColors {
    use tekes_ui_tokens::surface_palette::{SurfaceOptions, resolve_surface_with_options};
    let usage = match variant {
        ButtonVariant::Primary => "action-primary",
        ButtonVariant::Secondary => "action-secondary",
        ButtonVariant::Destructive => "action-destructive",
        ButtonVariant::DestructiveSolid => "action-destructive-solid",
        ButtonVariant::Quiet | ButtonVariant::Panel | ButtonVariant::Toolbar => "action-quiet",
    };
    let allow_transparent_rest = transparent_rest
        && matches!(
            variant,
            ButtonVariant::Quiet | ButtonVariant::Panel | ButtonVariant::Toolbar
        );
    let options = SurfaceOptions {
        error: state.error,
        read_only: false,
    };
    let endpoint = |suffix| {
        let name = match (state.selected, suffix) {
            (true, "rest") => "selected",
            (true, "hover") => "selected-hover",
            (true, "pressed") => "selected-pressed",
            (true, "disabled") => "selected-disabled",
            (_, name) => name,
        };
        let mut colors = resolve_surface_with_options(palette, surface, usage, name, options)
            .unwrap_or_else(|_| fallback_surface_colors(palette));
        if allow_transparent_rest && suffix == "rest" && !state.selected {
            colors.background.a = 0.0;
        }
        colors
    };
    let mut colors = if state.disabled {
        endpoint("disabled")
    } else {
        mix_button_colors(
            mix_button_colors(endpoint("rest"), endpoint("hover"), hover),
            endpoint("pressed"),
            pressed,
        )
    };
    if !matches!(
        variant,
        ButtonVariant::Primary | ButtonVariant::Destructive | ButtonVariant::DestructiveSolid
    ) && let Some(ink) = resolve_tone_foreground(palette, surface, tone, state.disabled)
    {
        colors.text = ink;
        colors.icon = ink;
    }
    colors
}

pub(crate) fn mix_rgba_linear(a: Rgba, b: Rgba, t: f32) -> Rgba {
    if !t.is_finite() || t <= 0. {
        return a;
    }
    if t >= 1. {
        return b;
    }
    let encode_srgb = |linear: f32| -> f32 {
        let clamped = linear.clamp(0., 1.);
        if clamped <= 0.003_130_8 {
            12.92 * clamped
        } else {
            1.055 * clamped.powf(1. / 2.4) - 0.055
        }
        .clamp(0., 1.)
    };
    let al = a.to_linear();
    let bl = b.to_linear();
    Rgba::new(
        encode_srgb(al[0] + (bl[0] - al[0]) * t),
        encode_srgb(al[1] + (bl[1] - al[1]) * t),
        encode_srgb(al[2] + (bl[2] - al[2]) * t),
        (a.a + (b.a - a.a) * t).clamp(0., 1.),
    )
}

pub(crate) fn mix_button_colors(
    a: tekes_ui_tokens::surface_palette::SurfaceColors,
    b: tekes_ui_tokens::surface_palette::SurfaceColors,
    progress: f32,
) -> tekes_ui_tokens::surface_palette::SurfaceColors {
    use tekes_ui_tokens::surface_palette::SurfaceColors;
    let t = if progress.is_finite() {
        progress.clamp(0., 1.)
    } else {
        0.
    };
    if t == 0. {
        return a;
    }
    if t == 1. {
        return b;
    }
    let mix = |a: Rgba, b: Rgba| mix_rgba_linear(a, b, t);
    let optional = |a: Option<Rgba>, b: Option<Rgba>| match (a, b) {
        (None, None) => None,
        (Some(a), Some(b)) => Some(mix(a, b)),
        (Some(a), None) => Some(mix(a, Rgba::new(a.r, a.g, a.b, 0.))),
        (None, Some(b)) => Some(mix(Rgba::new(b.r, b.g, b.b, 0.), b)),
    };
    SurfaceColors {
        background: mix(a.background, b.background),
        text: mix(a.text, b.text),
        icon: mix(a.icon, b.icon),
        boundary: optional(a.boundary, b.boundary),
        focus: optional(a.focus, b.focus),
        marker: optional(a.marker, b.marker),
        helper: optional(a.helper, b.helper),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn button_surface_colors_with_tone_and_selection_progress(
    palette: Palette,
    surface: &str,
    state: ControlState,
    variant: ButtonVariant,
    hover: f32,
    pressed: f32,
    tone: ButtonTone,
    transparent_rest: bool,
    selection_progress: Option<f32>,
) -> tekes_ui_tokens::surface_palette::SurfaceColors {
    let Some(progress) = selection_progress.filter(|value| value.is_finite()) else {
        return button_surface_colors_with_tone(
            palette,
            surface,
            state,
            variant,
            hover,
            pressed,
            tone,
            transparent_rest,
        );
    };
    let progress = progress.clamp(0., 1.);
    if progress <= 0. {
        return button_surface_colors_with_tone(
            palette,
            surface,
            ControlState {
                selected: false,
                ..state
            },
            variant,
            hover,
            pressed,
            tone,
            transparent_rest,
        );
    }
    if progress >= 1. {
        return button_surface_colors_with_tone(
            palette,
            surface,
            ControlState {
                selected: true,
                ..state
            },
            variant,
            hover,
            pressed,
            tone,
            transparent_rest,
        );
    }
    let unselected = button_surface_colors_with_tone(
        palette,
        surface,
        ControlState {
            selected: false,
            ..state
        },
        variant,
        hover,
        pressed,
        tone,
        transparent_rest,
    );
    let selected = button_surface_colors_with_tone(
        palette,
        surface,
        ControlState {
            selected: true,
            ..state
        },
        variant,
        hover,
        pressed,
        tone,
        transparent_rest,
    );
    mix_button_colors(unselected, selected, progress)
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn button_variant_on_surface(
    scene: &mut Scene,
    rect: Rect,
    palette: Palette,
    state: ControlState,
    variant: ButtonVariant,
    radius: f32,
    hover: f32,
    pressed: f32,
    surface: &str,
    selection_fill_only: bool,
    transparent_background: bool,
) -> tekes_ui_tokens::surface_palette::SurfaceColors {
    button_variant_on_surface_styled(
        scene,
        rect,
        palette,
        state,
        variant,
        CornerRadii::uniform(radius),
        hover,
        pressed,
        surface,
        selection_fill_only,
        transparent_background,
        false,
        ButtonTone::Default,
        None,
    )
}

/// Chromeless inline symbol actions (`transparent_background`) have no hover fill,
/// so quiet default-tone actions transition ink from subdued resting ink to primary
/// ink on hover/press so pointer feedback remains legible without a rectangular fill.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_transparent_chrome_quiet_ink(
    colors: &mut tekes_ui_tokens::surface_palette::SurfaceColors,
    palette: Palette,
    surface: &str,
    state: ControlState,
    variant: ButtonVariant,
    tone: ButtonTone,
    hover: f32,
    pressed: f32,
) {
    if variant == ButtonVariant::Quiet
        && tone == ButtonTone::Default
        && !state.disabled
        && !state.selected
        && !state.error
        && let Some(rest_ink) =
            resolve_tone_foreground(palette, surface, ButtonTone::Secondary, false)
    {
        let active = if hover.is_finite() {
            hover.clamp(0.0, 1.0)
        } else {
            0.0
        }
        .max(if pressed.is_finite() {
            pressed.clamp(0.0, 1.0)
        } else {
            0.0
        });
        colors.text = mix_rgba_linear(rest_ink, colors.text, active);
        colors.icon = mix_rgba_linear(rest_ink, colors.icon, active);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn button_variant_on_surface_styled(
    scene: &mut Scene,
    rect: Rect,
    palette: Palette,
    state: ControlState,
    variant: ButtonVariant,
    radii: CornerRadii,
    hover: f32,
    pressed: f32,
    surface: &str,
    selection_fill_only: bool,
    transparent_background: bool,
    transparent_rest: bool,
    tone: ButtonTone,
    selection_progress: Option<f32>,
) -> tekes_ui_tokens::surface_palette::SurfaceColors {
    let mut colors = button_surface_colors_with_tone_and_selection_progress(
        palette,
        surface,
        state,
        variant,
        hover,
        pressed,
        tone,
        transparent_rest,
        selection_progress,
    );
    if transparent_background {
        apply_transparent_chrome_quiet_ink(
            &mut colors,
            palette,
            surface,
            state,
            variant,
            tone,
            hover,
            pressed,
        );
    }
    if selection_fill_only && state.selected && !state.error {
        colors.boundary = None;
    }
    let mut quad = Quad::new(rect, colors.background).with_corner_radii(radii);
    if let Some(boundary) = colors.boundary {
        quad = quad.with_border(metric("stroke", "stroke-rule", 1.0), boundary);
    }
    if !transparent_background
        && (!transparent_rest || colors.background.a > 0.0 || colors.boundary.is_some())
    {
        scene.push_quad(quad);
    }
    if state.focused && state.focus_visible && !state.disabled && colors.focus.is_some() {
        focus_ring_for_palette(scene, rect, palette, radii);
    }
    colors
}

#[cfg(test)]
mod boundary_tests {
    use super::*;
    use tekes_ui_tokens::{Contrast, Theme};
    #[test]
    fn composer_panel_uses_composer_ground_token_with_panel_radius() {
        let frame = Rect::new(0.0, 0.0, 320.0, 96.0);
        let radius = metric("radius", "radius-panel", 10.0);
        for theme in [Theme::LIGHT, Theme::DARK] {
            let palette = Palette::from(theme);
            let mut scene = Scene::new();
            panel_composer_background(&mut scene, frame, palette, "panel", 2.0);
            let quad = scene
                .primitives()
                .iter()
                .find_map(|primitive| match primitive {
                    tekes_ui_scene::Primitive::Quad(q) => Some(q),
                    _ => None,
                })
                .expect("composer panel fill quad");
            assert_eq!(quad.fill, color(palette, "c-composer-ground"));
            assert_eq!(quad.corner_radii, CornerRadii::uniform(radius));
        }
    }

    #[test]
    fn panel_on_surface_facade_matches_original_phases_and_rejects_atomically() {
        let frame = Rect::new(3.25, 7.5, 140., 80.);
        for theme in [Theme::LIGHT, Theme::DARK] {
            let palette = Palette::from(theme);
            for surface in tekes_ui_tokens::surface_palette::surface_names() {
                for scale in [1., 2.] {
                    let mut actual = Scene::new();
                    panel_on_surface_at_scale(&mut actual, frame, palette, surface, scale).unwrap();
                    let mut original = Scene::new();
                    panel_background(&mut original, frame, palette, surface, false, scale);
                    panel_boundary(&mut original, frame, palette, surface, false, scale, false);
                    assert_eq!(actual, original, "{theme:?}/{surface}/{scale}");
                    let resolved = tekes_ui_tokens::surface_palette::resolve_surface(
                        palette,
                        surface,
                        "surface-frame",
                        "rest",
                    )
                    .unwrap();
                    let fill = actual
                        .primitives()
                        .iter()
                        .find_map(|primitive| match primitive {
                            tekes_ui_scene::Primitive::Quad(quad) => Some(quad.fill),
                            _ => None,
                        })
                        .unwrap();
                    assert_eq!(fill, resolved.background);
                }
            }
            let mut scene = Scene::new();
            scene.push_quad(Quad::new(frame, Rgba::gray(0.25)));
            let before = scene.clone();
            assert_eq!(
                panel_on_surface_at_scale(&mut scene, frame, palette, "not-a-surface", 2.),
                Err(tekes_ui_tokens::surface_palette::SurfaceError::UnknownCombination)
            );
            assert_eq!(scene, before);
        }
    }

    #[test]
    fn decorative_frames_and_optional_actions_have_distinct_boundary_roles() {
        for theme in Theme::ALL {
            for scale in [1., 2.] {
                let (width, ink) = decorative_border(theme, scale);
                assert_eq!(
                    width,
                    if theme.contrast == Contrast::Increased {
                        1.
                    } else {
                        1. / scale
                    }
                );
                assert_eq!(ink, color(theme, "separator"));
                let mut scene = Scene::new();
                button(
                    &mut scene,
                    Rect::new(0., 0., 100., 32.),
                    theme,
                    ControlState::default(),
                );
                let tekes_ui_scene::Primitive::Quad(q) = &scene.primitives()[0] else {
                    panic!("control quad")
                };
                assert_eq!(q.border_width, 0.);
            }
        }
    }

    #[test]
    fn checkbox_base_and_marked_states_share_the_component_square_radius() {
        let frame = Rect::new(4.0, 6.0, 16.0, 16.0);
        let states = [
            (ControlState::default(), CheckState::Unchecked),
            (ControlState::default(), CheckState::Checked),
            (
                ControlState {
                    hovered: true,
                    pressed: true,
                    ..Default::default()
                },
                CheckState::Mixed,
            ),
            (
                ControlState {
                    disabled: true,
                    ..Default::default()
                },
                CheckState::Unchecked,
            ),
            (
                ControlState {
                    disabled: true,
                    focused: true,
                    focus_visible: true,
                    ..Default::default()
                },
                CheckState::Checked,
            ),
        ];
        let radius = proposal::metric("radius", "c-checkbox-radius").unwrap();
        assert_eq!(radius, 4.0);
        assert!(radius < frame.size.width.min(frame.size.height) * 0.5);

        for theme in Theme::ALL {
            for (state, checked) in states {
                let mut scene = Scene::new();
                checkbox(&mut scene, frame, theme, state, checked);
                let tekes_ui_scene::Primitive::Quad(outline) = &scene.primitives()[0] else {
                    panic!("checkbox outline")
                };
                assert_eq!(outline.rect, frame);
                assert_eq!(
                    outline.corner_radii,
                    tekes_ui_scene::CornerRadii::uniform(radius),
                    "outer shape must not change for {checked:?} / {state:?} / {theme:?}"
                );
            }
        }
    }

    #[test]
    fn panel_surface_uses_panel_token_and_scale_aware_decorative_boundary() {
        for theme in Theme::ALL {
            for scale in [1.0, 2.0] {
                let panel_rect = Rect::new(2.0, 3.0, 120.0, 64.0);
                let mut panel_scene = Scene::new();
                surface_at_scale(&mut panel_scene, panel_rect, theme, true, scale);
                let tekes_ui_scene::Primitive::Quad(panel) =
                    panel_scene.primitives().last().unwrap()
                else {
                    panic!("panel surface quad")
                };
                let shadow_count = panel_scene
                    .primitives()
                    .iter()
                    .filter(|p| matches!(p, tekes_ui_scene::Primitive::Shadow(_)))
                    .count();
                assert_eq!(
                    shadow_count,
                    proposal::elevation("panel", theme).len(),
                    "panel surface uses theme card elevation ({theme:?})"
                );
                let (width, ink) = decorative_border(theme, scale);
                assert_eq!(panel.rect, panel_rect);
                assert_eq!(panel.fill, color(theme, "surface-panel"));
                assert_eq!(panel.border_color, ink);
                assert_eq!(panel.border_width, width);

                let mut surface_scene = Scene::new();
                surface_at_scale(&mut surface_scene, panel_rect, theme, false, scale);
                let tekes_ui_scene::Primitive::Quad(surface) = &surface_scene.primitives()[0]
                else {
                    panic!("surface quad")
                };
                assert_eq!(surface.rect, panel_rect);
                assert_eq!(surface.fill, color(theme, "surface-1"));
                assert_eq!(surface.border_width, 0.0);
            }
        }
    }

    #[test]
    fn semantic_surface_roles_use_existing_fill_radius_and_hairline_tokens() {
        let cases = [
            (SurfaceKind::Canvas, "surface-1", "radius-panel", false),
            (SurfaceKind::Panel, "surface-panel", "radius-panel", true),
            (
                SurfaceKind::Floating,
                "surface-popover",
                "radius-floating",
                true,
            ),
            (
                SurfaceKind::Dialog,
                "surface-popover",
                "c-dialog-radius",
                true,
            ),
            (SurfaceKind::Code, "code-surface", "c-code-radius", true),
        ];
        for theme in Theme::ALL {
            for scale in [1.0, 2.0] {
                for (kind, fill, radius, bordered) in cases {
                    let frame = Rect::new(10.0, 20.0, 180.0, 90.0);
                    let mut scene = Scene::new();
                    surface_kind_at_scale(&mut scene, frame, theme, kind, scale);
                    let tekes_ui_scene::Primitive::Quad(q) = scene.primitives().last().unwrap()
                    else {
                        panic!("semantic surface quad")
                    };
                    assert_eq!(q.rect, frame);
                    assert_eq!(q.fill, color(theme, fill));
                    assert_eq!(
                        q.corner_radii,
                        tekes_ui_scene::CornerRadii::uniform(
                            proposal::metric("radius", radius).expect("radius token"),
                        )
                    );
                    if bordered {
                        assert_eq!(q.border_color, color(theme, "separator"));
                        assert_eq!(q.border_width, decorative_border(theme, scale).0);
                    } else {
                        assert_eq!(q.border_width, 0.0);
                    }
                    assert_eq!(q.corner_curve, CornerCurve::Circular);
                }
            }
        }
    }

    #[test]
    fn surface_kind_with_curve_applies_continuous_curve_opt_in() {
        let frame = Rect::new(10.0, 20.0, 180.0, 90.0);
        let mut scene = Scene::new();
        surface_kind_with_curve(
            &mut scene,
            frame,
            Theme::LIGHT,
            SurfaceKind::Panel,
            2.0,
            CornerCurve::Continuous,
        );
        let tekes_ui_scene::Primitive::Quad(q) = scene.primitives().last().unwrap() else {
            panic!("semantic surface quad")
        };
        assert_eq!(q.rect, frame);
        assert_eq!(q.corner_curve, CornerCurve::Continuous);
        assert_eq!(q.fill, color(Theme::LIGHT, "surface-panel"));
    }
}

#[cfg(test)]
mod focus_tests {
    use super::*;
    use tekes_ui_scene::Primitive;
    use tekes_ui_tokens::Theme;

    #[test]
    fn focus_is_an_independent_two_point_ring_with_two_point_visible_gap() {
        for theme in Theme::ALL {
            for brand in [0, 1, 2] {
                for scale in [1.0, 2.0] {
                    let palette = Palette::new(theme, brand).expect("registered Gallery brand");
                    let frame = Rect::new(20.25, 22.5, 120., 36.);
                    let mut scene = Scene::new();
                    button(
                        &mut scene,
                        frame,
                        palette,
                        ControlState {
                            focused: true,
                            focus_visible: true,
                            error: true,
                            ..Default::default()
                        },
                    );
                    let quads = scene
                        .primitives()
                        .iter()
                        .filter_map(|p| match p {
                            Primitive::Quad(q) => Some(q),
                            _ => None,
                        })
                        .collect::<Vec<_>>();
                    assert_eq!(quads[0].rect, frame);
                    assert_eq!(quads[0].border_color, color(palette, "status-failed"));
                    if theme.contrast == tekes_ui_tokens::Contrast::Increased {
                        assert_eq!(quads.len(), 2);
                        let ring = quads[1];
                        assert_eq!(ring.fill.a, 0.);
                        assert_eq!(ring.rect, frame.inset(-4.));
                        assert_eq!(ring.border_width * scale, 2. * scale);
                        assert_eq!(frame.min_x() - (ring.rect.min_x() + ring.border_width), 2.);
                        assert_eq!(ring.border_color, color(palette, "border-focused"));
                    } else {
                        let focus_ink = color(palette, "border-focused");
                        let expect_halo =
                            focus_halo_width() > 0.0 && focus_halo_ink(palette).a > 0.0;
                        assert_eq!(quads.len(), if expect_halo { 3 } else { 2 });
                        if expect_halo {
                            let halo = quads[1];
                            assert_eq!(halo.fill.a, 0.);
                            assert_eq!(
                                halo.rect,
                                frame.inset(-(FOCUS_OUTSET + focus_halo_width()))
                            );
                            assert_eq!(halo.border_width, focus_halo_width());
                            assert_eq!(halo.border_color, focus_halo_ink(palette));
                        }
                        let crisp = *quads.last().unwrap();
                        assert_eq!(crisp.fill.a, 0.);
                        assert_eq!(crisp.rect, frame.inset(-FOCUS_OUTSET));
                        assert_eq!(crisp.border_width, focus_stroke_width());
                        assert_eq!(crisp.border_color, focus_ink);
                    }
                }
            }
        }
    }

    #[test]
    fn action_emphasis_preserves_primary_error_selection_and_independent_focus_in_all_themes() {
        for theme in Theme::ALL {
            for variant in [
                ButtonVariant::Quiet,
                ButtonVariant::Panel,
                ButtonVariant::Primary,
            ] {
                for (selected, error, focused) in [
                    (false, false, false),
                    (false, false, true),
                    (true, false, false),
                    (false, true, true),
                ] {
                    let mut scene = Scene::new();
                    button_variant(
                        &mut scene,
                        Rect::new(10., 10., 100., 32.),
                        theme,
                        ControlState {
                            selected,
                            error,
                            focused,
                            focus_visible: focused,
                            ..Default::default()
                        },
                        variant,
                    );
                    let tekes_ui_scene::Primitive::Quad(q) = &scene.primitives()[0] else {
                        panic!("action")
                    };
                    if error {
                        assert_eq!(q.border_color, color(theme, "status-failed"));
                        assert_eq!(
                            q.border_width,
                            proposal::metric("stroke", "stroke-rule").unwrap()
                        );
                    } else if variant == ButtonVariant::Primary {
                        assert_eq!(q.border_color, q.fill);
                    } else if selected {
                        assert_eq!(
                            q.border_color,
                            color(
                                theme,
                                proposal::control_boundary("selected", theme).unwrap()
                            )
                        );
                    } else {
                        assert_eq!(q.border_width, 0.);
                    }
                    let expected_len = if focused {
                        if theme.contrast == tekes_ui_tokens::Contrast::Increased
                            || focus_halo_width() <= 0.0
                        {
                            2
                        } else {
                            3
                        }
                    } else {
                        1
                    };
                    assert_eq!(scene.primitives().len(), expected_len);
                    if focused {
                        let tekes_ui_scene::Primitive::Quad(ring) =
                            scene.primitives().last().unwrap()
                        else {
                            panic!("focus")
                        };
                        assert_eq!(ring.border_color, focus_ring_ink(theme.into()));
                    }
                }
            }
        }
    }

    #[test]
    fn fill_only_selection_does_not_change_ordinary_actions_or_error_boundaries() {
        for theme in Theme::ALL {
            let palette = Palette::from(theme);
            for (fill_only, error) in [(false, false), (true, false), (true, true)] {
                let mut scene = Scene::new();
                let colors = button_variant_on_surface(
                    &mut scene,
                    Rect::new(10., 10., 120., 36.),
                    palette,
                    ControlState {
                        selected: true,
                        error,
                        ..Default::default()
                    },
                    ButtonVariant::Quiet,
                    4.,
                    0.,
                    0.,
                    "popover",
                    fill_only,
                    false,
                );
                assert_eq!(colors.boundary.is_none(), fill_only && !error);
                if error {
                    assert_eq!(colors.boundary, palette.color("status-failed"));
                }
            }
        }
    }

    #[test]
    fn focus_ring_visible_false_suppresses_focus_ring_without_altering_controls() {
        for theme in Theme::ALL {
            let hidden = Palette::from(theme).with_focus_ring(false);
            let mut scene = Scene::new();
            button(
                &mut scene,
                Rect::new(10., 10., 100., 32.),
                hidden,
                ControlState {
                    focused: true,
                    focus_visible: true,
                    ..Default::default()
                },
            );
            assert_eq!(scene.primitives().len(), 1);
        }
    }

    #[test]
    fn disabled_controls_do_not_paint_keyboard_focus() {
        for variant in [
            ButtonVariant::Quiet,
            ButtonVariant::Primary,
            ButtonVariant::Panel,
        ] {
            let mut scene = Scene::new();
            button_variant(
                &mut scene,
                Rect::new(0., 0., 80., 32.),
                Theme::LIGHT,
                ControlState {
                    focused: true,
                    focus_visible: true,
                    disabled: true,
                    ..Default::default()
                },
                variant,
            );
            assert_eq!(scene.primitives().len(), 1);
        }
    }

    #[test]
    fn mix_rgba_linear_interpolates_in_linear_rgb_space_and_preserves_endpoints() {
        let black = Rgba::new(0., 0., 0., 1.);
        let white = Rgba::new(1., 1., 1., 1.);
        assert_eq!(mix_rgba_linear(black, white, 0.0), black);
        assert_eq!(mix_rgba_linear(black, white, 1.0), white);
        assert_eq!(mix_rgba_linear(black, white, -0.5), black);
        assert_eq!(mix_rgba_linear(black, white, 1.5), white);
        let mid = mix_rgba_linear(black, white, 0.5);
        assert!(
            mid.r > 0.72 && mid.r < 0.75,
            "linear 0.5 encodes to sRGB ~0.735, got {}",
            mid.r
        );
        assert!((mid.r - mid.g).abs() < 1e-6 && (mid.g - mid.b).abs() < 1e-6);
        assert_eq!(mid.a, 1.0);
    }
}
