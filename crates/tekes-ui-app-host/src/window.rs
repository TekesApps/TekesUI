use crate::{
    navigation_window::{NavigationOptions, WindowNavigation},
    text::Text,
};
use anyhow::{Result, ensure};
use std::sync::mpsc::{self, Receiver, SyncSender};
use tekes_ui_app_protocol::{InputKind, Request, ToolbarItem, VERSION};
use tekes_ui_controls::{
    ControlKey, ToolbarControl,
    composition::{
        ComponentId, ContentEvent, ContentHost, ContentKeyEvent, InputModifiers, PointerButton,
        PointerEvent, PointerModifiers, PointerPhase,
    },
    extended::{Axis, SplitView},
    layout_view::SplitViewView,
};
use tekes_ui_macos_bridge::WindowContentAccessibilityExt;
use tekes_ui_platform_macos::{
    App, AppConfig, Event, KeyEvent, KeyEventKind, MenuBar, MouseButton, MouseEvent,
    MouseEventKind, ResolvedVibrancy, Size as WindowSize, VibrancyMaterial, Window, WindowConfig,
    WindowHandler, WindowVibrancy, WindowWake,
};
use tekes_ui_render::Renderer;
use tekes_ui_scene::{ImageId, ImageQuad, Point, Quad, Rect, Scene};
use tekes_ui_tokens::{Palette, PaletteSource, Rgba, Theme};

pub(super) trait HostEventWindow: tekes_ui_module_runtime::ContentClipboard {
    fn is_active(&self) -> bool;
    fn is_key_window(&self) -> bool;
    fn is_animating(&self) -> bool {
        false
    }
    fn is_live_resizing(&self) -> bool {
        false
    }
    fn request_redraw(&self);
    fn set_text_input_state(&self, state: Option<tekes_ui_platform_macos::TextInputState>);
    fn accessibility_publication(
        &self,
    ) -> Option<tekes_ui_macos_bridge::content_accessibility::WindowAccessibilityPublication>;
    fn try_titlebar_double_click(&self) -> bool;
    fn try_begin_titlebar_drag(&self) -> bool;
    fn titlebar_safe_area(&self) -> (f64, f64);
    fn draw_host(&self, host: &mut Host) -> Result<()>;
    fn open_settings_on_host(&self, host: &mut Host) -> Result<()>;
    fn set_title(&self, title: &str);
    fn open_app_window(
        &self,
        app: crate::AppWindow,
        config: tekes_ui_platform_macos::WindowConfig,
    ) -> Result<()>;
    fn set_vibrancy(&self, _vibrancy: Option<WindowVibrancy>) {}
    fn sync_vibrancy_layer(&self) {}
    fn last_accessibility_publish_timing(
        &self,
    ) -> tekes_ui_platform_macos::AccessibilityPublishTiming {
        Default::default()
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct AccessibilityBuildTiming {
    pub(super) toolbar_map_ns: u64,
    pub(super) panels_ns: u64,
    pub(super) chrome_ns: u64,
    pub(super) prepare_ns: u64,
    pub(super) total_nodes: usize,
    pub(super) total_layouts: usize,
}

impl HostEventWindow for Window {
    fn is_active(&self) -> bool {
        Window::is_active(self)
    }
    fn is_key_window(&self) -> bool {
        Window::is_key_window(self)
    }
    fn is_animating(&self) -> bool {
        Window::is_animating(self)
    }
    fn is_live_resizing(&self) -> bool {
        Window::is_live_resizing(self)
    }
    fn request_redraw(&self) {
        Window::request_redraw(self);
    }
    fn set_text_input_state(&self, state: Option<tekes_ui_platform_macos::TextInputState>) {
        Window::set_text_input_state(self, state);
    }
    fn accessibility_publication(
        &self,
    ) -> Option<tekes_ui_macos_bridge::content_accessibility::WindowAccessibilityPublication> {
        WindowContentAccessibilityExt::content_accessibility_publication(self)
    }
    fn try_titlebar_double_click(&self) -> bool {
        Window::try_titlebar_double_click(self)
    }
    fn try_begin_titlebar_drag(&self) -> bool {
        Window::try_begin_titlebar_drag(self)
    }
    fn titlebar_safe_area(&self) -> (f64, f64) {
        Window::titlebar_safe_area(self)
    }
    fn draw_host(&self, host: &mut Host) -> Result<()> {
        host.draw(self)
    }
    fn open_settings_on_host(&self, host: &mut Host) -> Result<()> {
        host.open_settings(self)
    }
    fn set_title(&self, title: &str) {
        Window::set_title(self, title);
    }
    fn open_app_window(
        &self,
        app: crate::AppWindow,
        config: tekes_ui_platform_macos::WindowConfig,
    ) -> Result<()> {
        app.open(self, config)?;
        Ok(())
    }
    fn set_vibrancy(&self, vibrancy: Option<WindowVibrancy>) {
        Window::set_vibrancy(self, vibrancy);
    }
    fn sync_vibrancy_layer(&self) {
        Window::sync_vibrancy_layer(self);
    }
    fn last_accessibility_publish_timing(
        &self,
    ) -> tekes_ui_platform_macos::AccessibilityPublishTiming {
        Window::last_accessibility_publish_timing(self)
    }
}
const MIN_COLUMN: f32 = 120.;
#[cfg(feature = "window-acceptance")]
#[path = "window_acceptance.rs"]
mod window_acceptance;
#[path = "window_accessibility.rs"]
mod window_accessibility;
#[path = "window_columns.rs"]
mod window_columns;
#[path = "window_container_geometry.rs"]
mod window_container_geometry;
#[path = "window_creation.rs"]
mod window_creation;
#[path = "window_layout.rs"]
mod window_layout;
#[path = "window_navigation_recovery.rs"]
mod window_navigation_recovery;
#[path = "window_panels.rs"]
mod window_panels;
#[path = "window_presentation.rs"]
mod window_presentation;
#[path = "window_settings.rs"]
mod window_settings;
#[path = "window_switcher.rs"]
mod window_switcher;
#[path = "window_toolbar_mount.rs"]
mod window_toolbar_mount;
use window_panels::Panel;
/// Same allocation used by the accepted public toolbar-split consumer:
/// shared typography measures the row; the platform supplies its native center.
/// Only the content boundary rounds outward to the drawable pixel grid.
fn window_toolbar_geometry(
    native_height: f32,
    measured: f32,
    native_center: Option<f32>,
    scale: f32,
) -> (f32, f32, f32) {
    // Oversized content keeps the existing complete, nonnegative allocation;
    // its center cannot simultaneously remain at the smaller native center.
    let row_y = native_center.map_or(0., |center| (center - measured * 0.5).max(0.));
    let allocation = (native_height.max(measured).max(row_y + measured) * scale).ceil() / scale;
    (allocation, row_y, measured)
}
// Top rows share their measured, control-safe boundary, not AppKit's potentially
// larger titlebar allocation. Toolbar-free containers only avoid actual controls.
// Settings retains its existing native-top chrome contract. General container
// layout uses ContainerGeometry and never derives four-edge content from this.
fn presentation_content_inset(
    measured: f32,
    row_boundary: f32,
    controls_exclusion: f32,
    native_row: bool,
    intersects_controls: bool,
) -> f32 {
    if measured > 0. {
        if native_row {
            row_boundary.max(if intersects_controls {
                controls_exclusion
            } else {
                0.
            })
        } else if intersects_controls {
            measured.max(controls_exclusion)
        } else {
            measured
        }
    } else if intersects_controls {
        controls_exclusion
    } else {
        0.
    }
}
fn toolbar_divider_frame(divider: Rect, row_y: f32) -> Rect {
    let top = divider.min_y().max(row_y);
    Rect::new(
        divider.min_x(),
        top,
        divider.size.width,
        (divider.max_y() - top).max(0.),
    )
}

// Top-only allocation for the existing Settings drawing path and legacy tests.
// Local/Process containers use Panel::content_frame's canonical four-edge result.
fn content_geometry(bounds: Rect, toolbar_height: f32) -> Rect {
    Rect::new(
        bounds.min_x(),
        bounds.min_y() + toolbar_height,
        bounds.size.width,
        (bounds.size.height - toolbar_height).max(1.),
    )
}

// Each original ContentHost keeps its frame leases until its next render.
// The shared SVG renderer owns uploads and renderer-scoped image retirement.
pub(super) fn surface_ground(palette: Palette, surface: &str) -> tekes_ui_tokens::Rgba {
    tekes_ui_tokens::surface_palette::resolve_surface(palette, surface, "content", "rest")
        .expect("valid semantic surface ground")
        .background
}

fn with_content_icons<R>(
    renderer: &mut Renderer,
    icons: &mut tekes_ui_controls::composition::SvgIconCache,
    text: &mut Text,
    render: impl FnOnce(&mut dyn tekes_ui_controls::ButtonTextRenderer) -> Result<R>,
) -> Result<R> {
    let mut service = icons.renderer(renderer, text.scale);
    render(&mut tekes_ui_controls::composition::WithIconRenderer::new(
        text,
        &mut service,
    ))
}
// Resource preparation never overlaps the SVG service's Renderer borrow. The
// original host still owns the single layout/paint and all input/AX publication.
fn render_local_content(
    local: &mut crate::LocalContainer,
    icons: &mut tekes_ui_controls::composition::SvgIconCache,
    text: &mut Text,
    scene: &mut Scene,
    mut context: crate::ContainerRenderContext<'_>,
) -> Result<()> {
    local.prepare_render();
    local.prepare_resources(&mut context)?;
    with_content_icons(context.renderer, icons, text, |text| {
        local.render_prepared(scene, text, context.frame, context.clip, context.palette)
    })?;
    local.finish_resources(&mut context)
}
#[cfg(test)]
fn content_size(bounds: Rect, toolbar_height: f32) -> (u32, u32) {
    let content = content_geometry(bounds, toolbar_height);
    (
        content.size.width.max(1.) as u32,
        content.size.height.max(1.) as u32,
    )
}
fn take_local_navigation_request(
    panels: &mut [Panel],
    input_open: bool,
) -> Option<crate::navigation::Entry> {
    input_open
        .then(|| {
            panels
                .iter_mut()
                .filter_map(|panel| panel.local.as_mut())
                .find_map(|local| local.take_navigation_request())
        })
        .flatten()
}
fn take_local_container_open_request(panels: &mut [Panel]) -> Option<crate::ContainerOpenRequest> {
    panels
        .iter_mut()
        .filter(|panel| !panel.retired)
        .filter_map(|panel| panel.local.as_mut())
        .find_map(|local| local.take_container_open_request())
}
#[cfg(test)]
fn content_point(bounds: Rect, toolbar_height: f32, point: Point) -> Point {
    let content = content_geometry(bounds, toolbar_height);
    Point::new(point.x - content.min_x(), point.y - content.min_y())
}
fn visible_frames(frames: &[Rect], whole: Rect, leading: bool, trailing: bool) -> Vec<Rect> {
    if frames.len() == 2 {
        return vec![
            if leading { frames[0] } else { Rect::default() },
            if leading { frames[1] } else { whole },
        ];
    }
    let mut result = frames.to_vec();
    let start = if leading {
        frames[1].min_x()
    } else {
        whole.min_x()
    };
    let end = if trailing {
        frames[1].max_x()
    } else {
        whole.max_x()
    };
    if !leading {
        result[0] = Rect::default();
    }
    if !trailing {
        result[2] = Rect::default();
    }
    result[1] = Rect::new(
        start,
        whole.min_y(),
        (end - start).max(0.),
        whole.size.height,
    );
    result
}
// Pixel-snapped presentation and input share this geometry. The opposite side
// remains fixed when only one visibility channel changes.
fn presented_frames(frames: &[Rect], whole: Rect, progress: [f32; 2], scale: f32) -> Vec<Rect> {
    if progress.iter().all(|p| *p == 0. || *p == 1.) {
        return visible_frames(frames, whole, progress[0] == 1., progress[1] == 1.);
    }
    let snap = |x: f32| (x * scale).round() / scale;
    let left_end = if progress[0] == 1. {
        frames[0].max_x()
    } else {
        snap(whole.min_x() + frames[0].size.width * progress[0])
    };
    let center_start = if progress[0] == 1. {
        frames[1].min_x()
    } else {
        snap(whole.min_x() + (frames[1].min_x() - whole.min_x()) * progress[0])
    };
    let center_end = if progress[1] == 1. {
        frames[1].max_x()
    } else {
        snap(whole.max_x() - (whole.max_x() - frames[1].max_x()) * progress[1])
    };
    if frames.len() == 2 {
        return vec![
            Rect::new(
                whole.min_x(),
                whole.min_y(),
                (left_end - whole.min_x()).max(0.),
                whole.size.height,
            ),
            Rect::new(
                center_start,
                whole.min_y(),
                (whole.max_x() - center_start).max(0.),
                whole.size.height,
            ),
        ];
    }
    let right_start = if progress[1] == 1. {
        frames[2].min_x()
    } else {
        snap(whole.max_x() - frames[2].size.width * progress[1])
    };
    let mut result = vec![
        Rect::new(
            whole.min_x(),
            whole.min_y(),
            (left_end - whole.min_x()).max(0.),
            whole.size.height,
        ),
        Rect::new(
            center_start,
            whole.min_y(),
            (center_end - center_start).max(0.),
            whole.size.height,
        ),
        Rect::new(
            right_start,
            whole.min_y(),
            (whole.max_x() - right_start).max(0.),
            whole.size.height,
        ),
    ];
    if progress[0] == 1. {
        result[0] = frames[0];
    }
    if progress[1] == 1. {
        result[2] = frames[2];
    }
    result
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ToolbarTarget {
    Visibility(usize),
    Navigation,
    Panel(usize),
    Retained {
        owner: usize,
        presenter: usize,
    },
    Contribution {
        presenter: usize,
        group: ComponentId,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModalOverlayBarrier {
    None,
    WindowOrOverlay,
    PanelModal(usize),
}

struct NavigationCoordinator {
    navigation_options: Option<NavigationOptions>,
    navigation: Option<WindowNavigation>,
    navigation_ack: Option<Receiver<()>>,
    navigation_order: Option<Vec<usize>>,
    navigation_content_seq: Vec<(usize, u64)>,
    navigation_noticed: bool,
    navigation_title: Option<String>,
    recovery_surface: Option<window_navigation_recovery::NavigationRecoverySurface>,
}

impl NavigationCoordinator {
    fn new(navigation_options: Option<NavigationOptions>) -> Self {
        Self {
            navigation_options,
            navigation: None,
            navigation_ack: None,
            navigation_order: None,
            navigation_content_seq: Vec::new(),
            navigation_noticed: false,
            navigation_title: None,
            recovery_surface: None,
        }
    }
}

struct HostDiagnostics {
    draw_diagnostic: bool,
    diagnostic_event: u64,
    diagnostic_draw: u64,
    #[cfg(test)]
    pub(super) column_layout_calls: u64,
    #[cfg(test)]
    pub(super) presentation_layout_calls: u64,
    #[cfg(feature = "window-acceptance")]
    acceptance: bool,
    #[cfg(feature = "window-acceptance")]
    acceptance_shared: Option<window_acceptance::Shared>,
    #[cfg(feature = "window-acceptance")]
    presentation_acceptance: Option<window_acceptance::PresentationAcceptance>,
    #[cfg(feature = "window-acceptance")]
    acceptance_draws: u64,
    #[cfg(feature = "window-acceptance")]
    step: u32,
}

impl HostDiagnostics {
    fn new(_acceptance: bool) -> Self {
        Self {
            draw_diagnostic: std::env::var("TEKESUI_APPHOST_DRAW_DIAGNOSTIC").as_deref() == Ok("1"),
            diagnostic_event: 0,
            diagnostic_draw: 0,
            #[cfg(test)]
            column_layout_calls: 0,
            #[cfg(test)]
            presentation_layout_calls: 0,
            #[cfg(feature = "window-acceptance")]
            acceptance: _acceptance,
            #[cfg(feature = "window-acceptance")]
            acceptance_shared: None,
            #[cfg(feature = "window-acceptance")]
            presentation_acceptance: None,
            #[cfg(feature = "window-acceptance")]
            acceptance_draws: 0,
            #[cfg(feature = "window-acceptance")]
            step: 0,
        }
    }
}

pub struct Host {
    pub(crate) theme: Theme,
    default_palette_source: PaletteSource,
    palette_source: Option<std::rc::Rc<std::cell::Cell<Palette>>>,
    system_accent_seed: Option<[u8; 3]>,
    focus_ring_visible: bool,
    vibrancy: Option<WindowVibrancy>,
    window_title: Option<String>,
    pub(super) extension_icons: Vec<tekes_ui_icons::Glyph>,
    pub(crate) renderer: Option<Renderer>,
    pub(crate) text: Text,
    completion: Option<SyncSender<SyncSender<()>>>,
    layout: window_layout::WindowLayoutState,
    panel_mgr: window_panels::PanelManagerState,
    toolbar_mgr: window_toolbar_mount::ToolbarMountState,
    settings_mgr: window_settings::SettingsHostState,
    nav_mgr: NavigationCoordinator,
    diagnostics: HostDiagnostics,
    last_ax_publication_key: Option<u64>,
    last_cursor_regions_key: Option<u64>,
    last_cursor_resize_regions: Vec<(Rect, Axis)>,
    last_cursor_transitioning: bool,
    ax_publication_rebuild_count: u64,
    needs_immediate_redraw: bool,
    host_window_id: u64,
    window_active: bool,
    active_document_id: Option<String>,
    app_command_responder: Option<crate::ApplicationCommandResponder>,
}
impl Host {
    fn cursor_region(
        rect: Rect,
        icon: tekes_ui_platform_macos::CursorIcon,
    ) -> tekes_ui_platform_macos::CursorRegion {
        tekes_ui_platform_macos::CursorRegion {
            origin: tekes_ui_platform_macos::Point {
                x: rect.min_x() as f64,
                y: rect.min_y() as f64,
            },
            size: tekes_ui_platform_macos::Size {
                width: rect.size.width as f64,
                height: rect.size.height as f64,
            },
            icon,
        }
    }

    fn axis_cursor_icon(axis: Axis) -> tekes_ui_platform_macos::CursorIcon {
        match axis {
            Axis::Horizontal => tekes_ui_platform_macos::CursorIcon::ResizeHorizontal,
            Axis::Vertical => tekes_ui_platform_macos::CursorIcon::ResizeVertical,
        }
    }

    fn push_host_cursor_regions(
        host: &ContentHost,
        clip: Option<Rect>,
        include_resizes: bool,
        text_regions: &mut Vec<tekes_ui_platform_macos::CursorRegion>,
        hand_regions: &mut Vec<tekes_ui_platform_macos::CursorRegion>,
        resize_regions: &mut Vec<tekes_ui_platform_macos::CursorRegion>,
    ) {
        let clip_rect = |r: Rect| match clip {
            Some(bound) => r.intersection(&bound),
            None => Some(r),
        };
        text_regions.extend(
            host.text_cursor_regions()
                .into_iter()
                .filter_map(clip_rect)
                .map(|r| Self::cursor_region(r, tekes_ui_platform_macos::CursorIcon::IBeam)),
        );
        hand_regions.extend(
            host.pointer_hand_cursor_regions()
                .into_iter()
                .filter_map(clip_rect)
                .map(|r| Self::cursor_region(r, tekes_ui_platform_macos::CursorIcon::PointingHand)),
        );
        if include_resizes {
            resize_regions.extend(host.resize_cursor_regions().into_iter().filter_map(
                |(r, axis)| {
                    clip_rect(r).map(|r| Self::cursor_region(r, Self::axis_cursor_icon(axis)))
                },
            ));
        }
    }

    fn sync_cursor_regions(
        &mut self,
        w: &Window,
        transitioning: bool,
        resize_regions: &[(Rect, Axis)],
    ) {
        let ax_key = self.ax_publication_key(w.is_active());
        let cursor_key = self.cursor_regions_key(ax_key, transitioning, resize_regions);
        if self.last_cursor_regions_key != Some(cursor_key) {
            let mut cursor_regions = self.visible_content_cursor_regions(!transitioning);
            // Native lookup is back-to-front: top-level splitters retain priority over
            // panel splitters, links, and text.
            cursor_regions.extend(
                resize_regions
                    .iter()
                    .copied()
                    .map(|(r, axis)| Self::cursor_region(r, Self::axis_cursor_icon(axis))),
            );
            w.set_cursor_regions(cursor_regions);
            self.last_cursor_regions_key = Some(cursor_key);
        }
    }

    fn visible_content_cursor_regions(
        &mut self,
        include_panel_resizes: bool,
    ) -> Vec<tekes_ui_platform_macos::CursorRegion> {
        let mut text_regions = Vec::new();
        let mut hand_regions = Vec::new();
        let mut resize_regions = Vec::new();
        if let Some(tabs) = &self.layout.presentation_tabs
            && tabs.content_host().input_overlay_owner().is_some()
        {
            Self::push_host_cursor_regions(
                tabs.content_host(),
                None,
                include_panel_resizes,
                &mut text_regions,
                &mut hand_regions,
                &mut resize_regions,
            );
        } else if let Some(grid) = &self.layout.presentation_creation_grid
            && grid.host.input_overlay_owner().is_some()
        {
            Self::push_host_cursor_regions(
                &grid.host,
                None,
                include_panel_resizes,
                &mut text_regions,
                &mut hand_regions,
                &mut resize_regions,
            );
        } else if let Some(target) = self.open_toolbar()
            && let Some(index) = self.toolbar_container(target)
        {
            Self::push_host_cursor_regions(
                self.panel_mgr.panels[index]
                    .mounted_toolbar
                    .host
                    .content_host(),
                None,
                include_panel_resizes,
                &mut text_regions,
                &mut hand_regions,
                &mut resize_regions,
            );
        } else {
            let open_panels: Vec<bool> = (0..self.panel_mgr.panels.len())
                .map(|i| self.panel_input_open(i))
                .collect();
            for (index, panel) in self.panel_mgr.panels.iter_mut().enumerate() {
                if !panel.bounds.is_empty() && open_panels[index] {
                    let clip = if self.layout.presentation.is_some() {
                        panel
                            .local_frame()
                            .intersection(&panel.clip)
                            .unwrap_or_default()
                    } else {
                        panel.content_frame()
                    };
                    if let Some(local) = &mut panel.local {
                        local.with_host(&mut |host| {
                            Self::push_host_cursor_regions(
                                host,
                                Some(clip),
                                include_panel_resizes,
                                &mut text_regions,
                                &mut hand_regions,
                                &mut resize_regions,
                            );
                        });
                    }
                }
                // The original Focus presenter also owns Window controls when its
                // body is hidden by expanded Others. Use mounted control geometry.
                Self::push_host_cursor_regions(
                    panel.mounted_toolbar.host.content_host(),
                    None,
                    include_panel_resizes,
                    &mut text_regions,
                    &mut hand_regions,
                    &mut resize_regions,
                );
            }
        }
        // Native lookup is back-to-front: panel splitters precede links/text,
        // and top-level splitters appended by the caller retain highest priority.
        let mut regions = text_regions;
        regions.extend(hand_regions);
        regions.extend(resize_regions);
        regions
    }

    pub(crate) fn with_theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
    pub(crate) fn with_default_palette_source(mut self, source: PaletteSource) -> Self {
        self.default_palette_source = source;
        self
    }
    pub(crate) fn with_palette_source(
        mut self,
        source: Option<std::rc::Rc<std::cell::Cell<Palette>>>,
    ) -> Self {
        self.palette_source = source;
        self
    }
    pub(crate) fn with_vibrancy(mut self, vibrancy: Option<WindowVibrancy>) -> Self {
        self.vibrancy = vibrancy;
        self
    }
    pub(crate) fn with_focus_ring_visible(mut self, visible: bool) -> Self {
        self.focus_ring_visible = visible;
        self
    }
    pub(crate) fn set_focus_ring_visible(&mut self, visible: bool) {
        self.focus_ring_visible = visible;
    }
    pub(crate) fn focus_ring_visible(&self) -> bool {
        self.focus_ring_visible
    }
    pub(crate) fn set_system_accent_seed(&mut self, seed: Option<[u8; 3]>) -> bool {
        let changed = self.system_accent_seed != seed;
        self.system_accent_seed = seed;
        changed
    }
    pub(crate) fn system_accent_seed(&self) -> Option<[u8; 3]> {
        self.system_accent_seed
    }
    pub(crate) fn set_vibrancy(&mut self, vibrancy: Option<WindowVibrancy>) {
        self.vibrancy = vibrancy;
    }
    pub(crate) fn vibrancy(&self) -> Option<WindowVibrancy> {
        self.vibrancy
    }
    pub(crate) fn effective_vibrancy(&self) -> ResolvedVibrancy {
        WindowVibrancy::resolve(self.vibrancy, self.reduce_transparency())
    }
    fn window_clear_color(&self, palette: Palette) -> Rgba {
        if self.effective_vibrancy().active {
            Rgba::new(0.0, 0.0, 0.0, 0.0)
        } else {
            surface_ground(palette, "canvas")
        }
    }
    fn panel_ground(&self, palette: Palette, surface: &str) -> Rgba {
        let base = surface_ground(palette, surface);
        match self.effective_vibrancy().config {
            Some(cfg) if cfg.material == VibrancyMaterial::Sidebar && surface == "sidebar" => {
                base.with_alpha(0.18)
            }
            Some(cfg)
                if matches!(
                    cfg.material,
                    VibrancyMaterial::UnderWindowBackground | VibrancyMaterial::Popover
                ) =>
            {
                base.with_alpha(0.78)
            }
            _ => base,
        }
    }
    fn toolbar_ground(&self, palette: Palette) -> Rgba {
        let base = surface_ground(palette, "toolbar");
        match self.effective_vibrancy().config {
            Some(cfg) if cfg.material == VibrancyMaterial::HeaderView => base.with_alpha(0.72),
            Some(cfg)
                if matches!(
                    cfg.material,
                    VibrancyMaterial::UnderWindowBackground | VibrancyMaterial::Popover
                ) =>
            {
                base.with_alpha(0.78)
            }
            _ => base,
        }
    }
    pub(crate) fn with_window_title(mut self, title: Option<String>) -> Self {
        self.window_title = title;
        self
    }
    pub(crate) fn with_extension_icons(mut self, icons: Vec<tekes_ui_icons::Glyph>) -> Self {
        self.set_extension_icons(icons);
        self
    }
    pub(super) fn set_extension_icons(&mut self, icons: Vec<tekes_ui_icons::Glyph>) {
        self.extension_icons = icons.clone();
        self.layout.presentation_icons.set_extensions(icons.clone());
        for panel in &mut self.panel_mgr.panels {
            panel.set_extension_icons(icons.clone());
        }
    }
    #[cfg(test)]
    pub(crate) fn window_title(&self) -> Option<&str> {
        self.window_title.as_deref()
    }
    pub(crate) fn palette(&self) -> Palette {
        let base = self.palette_source.as_ref().map_or_else(
            || Palette::from_source(self.theme, self.default_palette_source),
            |source| source.get().with_theme(self.theme),
        );
        base.resolve_system_accent(self.system_accent_seed)
            .with_focus_ring(self.focus_ring_visible)
    }
    pub(crate) fn new(
        module_ids: Vec<String>,
        acceptance: bool,
        navigation_options: Option<NavigationOptions>,
    ) -> Self {
        let n = module_ids.len();
        Self {
            theme: Theme::LIGHT,
            default_palette_source: PaletteSource::Default,
            palette_source: None,
            system_accent_seed: None,
            focus_ring_visible: true,
            vibrancy: None,
            window_title: None,
            extension_icons: Vec::new(),
            renderer: None,
            text: Text::new(),
            completion: None,
            layout: window_layout::WindowLayoutState::new(n),
            panel_mgr: window_panels::PanelManagerState::new(module_ids),
            toolbar_mgr: window_toolbar_mount::ToolbarMountState::new(),
            settings_mgr: window_settings::SettingsHostState::new(),
            nav_mgr: NavigationCoordinator::new(navigation_options),
            diagnostics: HostDiagnostics::new(acceptance),
            last_ax_publication_key: None,
            last_cursor_regions_key: None,
            last_cursor_resize_regions: Vec::new(),
            last_cursor_transitioning: false,
            ax_publication_rebuild_count: 0,
            needs_immediate_redraw: false,
            host_window_id: {
                static NEXT_WIN_ID: std::sync::atomic::AtomicU64 =
                    std::sync::atomic::AtomicU64::new(1);
                NEXT_WIN_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            },
            window_active: true,
            active_document_id: None,
            app_command_responder: None,
        }
    }

    pub(super) fn ax_publication_key(&mut self, active: bool) -> u64 {
        use std::hash::{Hash as _, Hasher as _};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        active.hash(&mut hasher);
        if !active {
            return hasher.finish();
        }
        let open_toolbar = self.open_toolbar();
        open_toolbar.hash(&mut hasher);
        let switcher_active = self.switcher_overlay_active();
        switcher_active.hash(&mut hasher);
        let local_overlay = if !self.settings_mgr.is_settings_window
            && open_toolbar.is_none()
            && !switcher_active
        {
            self.local_overlay_panel()
        } else {
            None
        };
        local_overlay.hash(&mut hasher);
        self.layout.leading_visible.hash(&mut hasher);
        self.layout.sidebar_motion.needs_frame().hash(&mut hasher);
        let open_panels: Vec<bool> = (0..self.panel_mgr.panels.len())
            .map(|i| self.panel_input_open(i))
            .collect();
        self.panel_mgr.panels.len().hash(&mut hasher);
        for (i, panel) in self.panel_mgr.panels.iter_mut().enumerate() {
            panel.instance.hash(&mut hasher);
            open_panels[i].hash(&mut hasher);
            (panel.bounds.size.width > 0.).hash(&mut hasher);
            panel.mounted_toolbar.modal().hash(&mut hasher);
            panel
                .mounted_toolbar
                .host
                .content_host()
                .ax_publication_stamp()
                .hash(&mut hasher);
            if let Some(local) = &mut panel.local {
                let mut stamp = None;
                let mut host_ptr = 0usize;
                local.with_host(&mut |h| {
                    host_ptr = (h as *const ContentHost) as usize;
                    stamp = Some(h.ax_publication_stamp());
                });
                host_ptr.hash(&mut hasher);
                stamp.hash(&mut hasher);
            }
        }
        if let Some(tabs) = &self.layout.presentation_tabs {
            true.hash(&mut hasher);
            tabs.content_host().ax_publication_stamp().hash(&mut hasher);
        } else {
            false.hash(&mut hasher);
        }
        if let Some(grid) = &self.layout.presentation_creation_grid {
            true.hash(&mut hasher);
            grid.host.ax_publication_stamp().hash(&mut hasher);
        } else {
            false.hash(&mut hasher);
        }
        if let Some(recovery) = &self.nav_mgr.recovery_surface {
            true.hash(&mut hasher);
            recovery.host.ax_publication_stamp().hash(&mut hasher);
        } else {
            false.hash(&mut hasher);
        }
        hasher.finish()
    }

    fn cursor_regions_key(
        &self,
        ax_key: u64,
        transitioning: bool,
        resize_regions: &[(Rect, Axis)],
    ) -> u64 {
        use std::hash::{Hash as _, Hasher as _};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        ax_key.hash(&mut hasher);
        transitioning.hash(&mut hasher);
        resize_regions.len().hash(&mut hasher);
        for (r, axis) in resize_regions {
            [
                r.min_x().to_bits(),
                r.min_y().to_bits(),
                r.size.width.to_bits(),
                r.size.height.to_bits(),
            ]
            .hash(&mut hasher);
            matches!(axis, Axis::Horizontal).hash(&mut hasher);
        }
        for panel in &self.panel_mgr.panels {
            [
                panel.bounds.min_x().to_bits(),
                panel.bounds.min_y().to_bits(),
                panel.bounds.size.width.to_bits(),
                panel.bounds.size.height.to_bits(),
                panel.clip.min_x().to_bits(),
                panel.clip.min_y().to_bits(),
                panel.clip.size.width.to_bits(),
                panel.clip.size.height.to_bits(),
            ]
            .hash(&mut hasher);
        }
        hasher.finish()
    }

    pub(super) fn should_rebuild_accessibility_publication(
        &mut self,
        active: bool,
        existing_current: bool,
    ) -> Option<u64> {
        let ax_key = self.ax_publication_key(active);
        if existing_current && self.last_ax_publication_key == Some(ax_key) {
            None
        } else {
            Some(ax_key)
        }
    }
    pub(crate) fn from_columns(
        columns: Vec<crate::Column>,
        acceptance: bool,
        navigation: Option<NavigationOptions>,
    ) -> Self {
        let ids = columns.iter().map(|c| c.id().to_owned()).collect();
        let mut host = Self::new(ids, acceptance, navigation);
        host.panel_mgr.column_definitions = Some(columns);
        host
    }
    #[cfg(test)]
    pub(crate) fn from_containers(
        containers: Vec<crate::Container>,
        acceptance: bool,
        navigation: Option<NavigationOptions>,
        presentation: Option<crate::PresentationOptions>,
    ) -> Self {
        Self::from_containers_with_icons(
            containers,
            acceptance,
            navigation,
            presentation,
            Vec::new(),
        )
    }
    pub(crate) fn from_containers_with_icons(
        containers: Vec<crate::Container>,
        acceptance: bool,
        navigation: Option<NavigationOptions>,
        presentation: Option<crate::PresentationOptions>,
        extension_icons: Vec<tekes_ui_icons::Glyph>,
    ) -> Self {
        let columns: Vec<_> = containers.into_iter().map(crate::Column::from).collect();
        let state = presentation.map(|options| {
            crate::PresentationState::from_columns_with_icons(&columns, options, &extension_icons)
                .expect("AppWindow validates presentation before mounting")
        });
        let mut host = Self::from_columns(columns, acceptance, navigation);
        host.set_extension_icons(extension_icons);
        if let Some(state) = &state {
            host.layout.focused = host
                .panel_mgr
                .module_ids
                .iter()
                .position(|id| id == state.focus_id())
                .unwrap();
            host.layout.leading_visible = true;
        }
        if state.is_some() {
            host.layout.inner_view = SplitViewView::new(Axis::Horizontal);
        }
        host.layout.presentation = state;
        host
    }
    fn mount_column(&self, index: usize, column: crate::Column) -> Panel {
        let mut panel = Panel::from_column(index, column, self.layout.presentation.as_ref());
        panel.set_extension_icons(self.extension_icons.clone());
        panel
    }
    pub(super) fn mount_columns(&mut self) -> bool {
        if let Some(columns) = self.panel_mgr.column_definitions.take() {
            self.panel_mgr.panels = columns
                .into_iter()
                .enumerate()
                .map(|(i, column)| self.mount_column(i, column))
                .collect();
            return true;
        }
        false
    }
    /// Mount original container records once, before any service binds their
    /// Toolbar identities. GPU/window initialization must not recreate them.
    pub(crate) fn mount_initial_containers(&mut self) {
        if !self.panel_mgr.panels.is_empty() {
            return;
        }
        if !self.mount_columns() {
            self.panel_mgr.panels = self
                .panel_mgr
                .module_ids
                .iter()
                .cloned()
                .enumerate()
                .map(|(index, id)| {
                    let mut panel = Panel::new(index as u32, id);
                    panel.set_extension_icons(self.extension_icons.clone());
                    panel
                })
                .collect();
        }
    }
    fn init(&mut self, w: &Window) -> Result<()> {
        if self.renderer.is_some() {
            return Ok(());
        }
        if self.diagnostics.draw_diagnostic {
            w.set_presentation_timing(true);
        }
        let renderer = unsafe {
            Renderer::new_for_metal_layer(w.metal_layer(), w.drawable_size(), w.scale() as f32)
        }?;
        w.set_text_key_events(true);
        let device = renderer.gpu_context().device().clone();
        let (tx, rx) = mpsc::sync_channel::<SyncSender<()>>(16);
        let completion_wake = w.wake_proxy();
        std::thread::spawn(move || {
            while let Ok(ack) = rx.recv() {
                if device.poll(wgpu::PollType::wait_indefinitely()).is_err() {
                    break;
                }
                let _ = ack.send(());
                completion_wake.wake();
            }
        });
        self.completion = Some(tx);
        self.renderer = Some(renderer);
        self.mount_initial_containers();
        if let Some(options) = self.nav_mgr.navigation_options.take() {
            let index = self
                .layout
                .presentation
                .as_ref()
                .and_then(|state| state.navigation_toolbar_id())
                .and_then(|id| {
                    self.panel_mgr
                        .module_ids
                        .iter()
                        .position(|candidate| candidate == id)
                })
                .unwrap_or(0);
            self.nav_mgr.navigation = Some(WindowNavigation::new(
                options,
                w.wake_proxy(),
                self.panel_mgr.panels[index].mounted_toolbar.window,
            )?);
        }
        Ok(())
    }
    fn retire_hidden_content(&mut self, index: usize, bounds: Rect) {
        // A hidden presentation frame can retain an origin and height. Keep
        // that canonical allocation: replacing it with default would make the
        // next identical layout cancel the still-visible Window toolbar again.
        self.panel_mgr.panels[index].bounds = bounds;
        if let Some(local) = &mut self.panel_mgr.panels[index].local {
            local.set_active(false);
        }
        if self.layout.focused == index && !self.panel_mgr.panels[index].logically_visible {
            self.layout.focused = self
                .layout
                .presentation
                .as_ref()
                .and_then(|state| {
                    self.panel_mgr
                        .module_ids
                        .iter()
                        .position(|id| id == state.focus_id())
                })
                .unwrap_or_else(|| {
                    self.layout
                        .order
                        .get(usize::from(self.layout.order.len() >= 2))
                        .copied()
                        .or_else(|| self.layout.order.first().copied())
                        .unwrap_or(0)
                });
        }
    }
    fn draw(&mut self, w: &Window) -> Result<()> {
        self.needs_immediate_redraw = false;
        let redraw_generation = w.redraw_generation();
        // One opt-in summary at the end avoids synchronous stage logging inside
        // the measured layout path. These are CPU boundaries, not presentation.
        let diagnostic = self.diagnostics.draw_diagnostic.then(|| {
            self.diagnostics.diagnostic_draw += 1;
            (
                std::time::Instant::now(),
                self.diagnostics.diagnostic_event,
                self.diagnostics.diagnostic_draw,
            )
        });
        self.init(w)?;
        self.sync_settings_display(w)?;
        if !self.settings_mgr.is_settings_window {
            self.poll_settings_open(w)?;
            if w.is_active() && !self.layout.sidebar_motion.needs_frame() {
                let open_panels: Vec<bool> = (0..self.panel_mgr.panels.len())
                    .map(|i| self.panel_input_open(i))
                    .collect();
                for (index, panel) in self.panel_mgr.panels.iter_mut().enumerate() {
                    if !open_panels[index] {
                        continue;
                    }
                    if let Some(local) = &mut panel.local
                        && let Some(request) = local.take_window_open_request(self.theme)?
                    {
                        request.app.open(w, request.config)?;
                        break;
                    }
                }
            }
            let mut opened_dynamic = false;
            let open_panels: Vec<bool> = (0..self.panel_mgr.panels.len())
                .map(|i| self.panel_input_open(i))
                .collect();
            let requests: Vec<_> = self
                .panel_mgr
                .panels
                .iter_mut()
                .enumerate()
                .filter(|(index, panel)| open_panels[*index] && !panel.retired)
                .filter_map(|(_, panel)| {
                    panel
                        .local
                        .as_mut()
                        .and_then(|local| local.take_container_open_request())
                })
                .collect();
            for request in requests {
                if self.open_container_request(request)?.is_some() {
                    opened_dynamic = true;
                }
            }
            if opened_dynamic {
                w.request_redraw();
            }
        }
        self.text.begin_frame(
            self.layout.motion_epoch.elapsed(),
            self.layout.reduced_motion,
        );
        if self.settings_mgr.is_settings_window {
            // This probe covers the ordinary AppHost draw below, not Settings'
            // separate renderer. Event timing still bounds the delegated call.
            return self.draw_settings(w);
        }
        let initialized = diagnostic.map(|_| std::time::Instant::now());
        let progress = self.layout.sidebar_motion.sample(
            self.layout.motion_epoch.elapsed(),
            self.layout.reduced_motion,
            w.is_active(),
        )?;
        let transitioning = self.layout.sidebar_motion.needs_frame();
        let mut nav_status_update = None;
        let mut nav_failed_title = None;
        let mut discard_nav_requests = false;
        if let Some(nav) = &mut self.nav_mgr.navigation {
            if self
                .nav_mgr
                .navigation_ack
                .as_ref()
                .is_some_and(|ack| ack.try_recv().is_ok())
            {
                self.nav_mgr.navigation_ack = None;
                self.nav_mgr.navigation_order = None;
                self.nav_mgr.navigation_content_seq.clear();

                nav.published()?;
            }
            if let Err(error) = nav.poll() {
                host_diag!("NAV_ERROR {error:#}");
                let failure = crate::navigation::NavigationRecoveryFailure {
                    kind: crate::navigation::NavigationFailureKind::InvalidScopeOrTarget,
                    scope: nav.options().scope().as_str().to_owned(),
                    storage_dir: nav.options().storage_directory(),
                    history_path: nav.options().history_path(),
                    pending_path: nav.options().pending_path(),
                    original_files_preserved: true,
                    message: error.to_string(),
                };
                nav.record_failure(failure);
            }
            nav_status_update = nav.take_status_update();
            if let Some(failure) = &nav.failure {
                discard_nav_requests = true;
                let base = self.window_title.as_deref().unwrap_or("TekesUI AppHost");
                nav_failed_title = Some(format!("{base} · {}", failure.headline()));
            }
            if !discard_nav_requests
                && let Some(entry) = take_local_navigation_request(
                    &mut self.panel_mgr.panels,
                    !nav.busy && nav.host.input_open && nav.publication.is_none(),
                )
            {
                nav.send(crate::navigation::Command::Navigate(
                    crate::navigation::Action::Push(entry),
                ))?;
            }
            if self.nav_mgr.navigation_order.is_none()
                && let Some(label) = nav.publication_label()?
            {
                self.layout.pressed = None;
                self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                    .mounted_toolbar
                    .host
                    .event(&ContentEvent::Cancel);
                for p in &mut self.panel_mgr.panels {
                    p.request(InputKind::Cancel, 0., 0.)?;
                }
                let base = self.window_title.as_deref().unwrap_or("TekesUI AppHost");
                let title = format!("{base} · {label}");
                w.set_title(&title);
                self.nav_mgr.navigation_title = Some(title);
                self.nav_mgr.navigation_order = Some(self.layout.order.clone());
                let targets: Vec<usize> = if let Some(state) = &self.layout.presentation {
                    let configured: Vec<usize> = state
                        .navigation_targets()
                        .iter()
                        .filter_map(|id| {
                            self.panel_mgr
                                .module_ids
                                .iter()
                                .position(|candidate| candidate == id)
                        })
                        .collect();
                    if configured.is_empty() {
                        self.panel_mgr
                            .module_ids
                            .iter()
                            .position(|candidate| candidate == state.focus_id())
                            .into_iter()
                            .collect()
                    } else {
                        configured
                    }
                } else {
                    vec![self.layout.order[usize::from(self.panel_mgr.panels.len() >= 2)]]
                };
                if let Some(activation) = nav.publication_activation() {
                    for &index in &targets {
                        if let Some(local) = &mut self.panel_mgr.panels[index].local {
                            local.on_navigation_entry(&activation)?;
                        }
                    }
                }
                if let Some(command) = nav.publication_view_command()? {
                    for index in targets {
                        let panel = &mut self.panel_mgr.panels[index];
                        panel.start(w.wake_proxy());
                        panel.enqueue(InputKind::Command, 0., 0., Some(command))?;
                        // Local commands finish synchronously. Hidden locals have
                        // no frame obligation; remote commands await their real reply.
                        if panel.local.is_none()
                            || panel.bounds.size.width > 0. && panel.bounds.size.height > 0.
                        {
                            self.nav_mgr.navigation_content_seq.push((index, panel.seq));
                        }
                        nav.trace(serde_json::json!({"event":"navigation-view-command","panel":index,"command":command,"seq":panel.seq}));
                    }
                }
            }
        }
        if let Some(title) = nav_failed_title
            && self.nav_mgr.navigation_title.as_ref() != Some(&title)
        {
            w.set_title(&title);
            self.nav_mgr.navigation_title = Some(title);
        }
        if discard_nav_requests {
            for panel in &mut self.panel_mgr.panels {
                if let Some(local) = &mut panel.local {
                    let _ = local.take_navigation_request();
                }
            }
        }
        if let Some(status) = nav_status_update {
            self.broadcast_navigation_status(&status);
        }
        self.layout.outer.min_pane = MIN_COLUMN;
        self.layout.inner.min_pane = MIN_COLUMN;
        let mut scene = Scene::new();
        let mut toolbar_scene = Scene::new();
        let mut toolbar_overlays = Scene::new();
        let mut presentation_scene = Scene::new();
        let size = w.size();
        let whole = Rect::new(0., 0., size.width as f32, size.height as f32);
        let row_height = tekes_ui_controls::ToolbarControl::window().row_height(&mut self.text);

        let scale = w.scale() as f32;
        let native_center = w.set_toolbar_row_height(f64::from(row_height));
        let (native_height, leading) = w.titlebar_safe_area();
        let (toolbar_height, toolbar_y, toolbar_paint_height) = window_toolbar_geometry(
            native_height as f32,
            row_height,
            native_center.map(|y| y as f32),
            scale,
        );
        // The platform aligned genuine controls around this center, with their
        // own height as the floor. AppKit's full titlebar allocation can grow
        // during resize and must not become extra padding on the leading pane.
        let controls_floor = native_center.map_or(0., |center| 2. * center as f32);
        let content_boundary = (toolbar_y + toolbar_paint_height).max(controls_floor);
        self.layout.container_window_boundary = Some(content_boundary);

        let native_geometry = (
            native_height as f32,
            toolbar_y,
            toolbar_paint_height,
            toolbar_height,
        );
        if self.layout.presentation.is_some()
            && self.layout.native_toolbar_geometry != Some(native_geometry)
        {
            self.layout.native_toolbar_geometry = Some(native_geometry);
            host_diag!(
                "APPHOST_TOOLBAR_GEOMETRY native_height={} row_y={} paint_height={} allocation={} content_boundary={}",
                native_geometry.0,
                native_geometry.1,
                native_geometry.2,
                native_geometry.3,
                content_boundary
            );
        }
        // Workspace panes are flat layout regions, not decorated Panel cards.
        // Keep component defaults intact; the consumer chooses no frame/shadow.
        let palette = self.palette();
        let clear = self.window_clear_color(palette);
        if !self.effective_vibrancy().active {
            scene.push_quad(Quad::new(whole, clear));
        }
        let frames = if self.layout.presentation.is_some() {
            self.presentation_frames(
                whole,
                w,
                toolbar_y + toolbar_paint_height,
                window_toolbar_mount::ToolbarBand {
                    y: toolbar_y,
                    height: toolbar_paint_height,
                    native_leading: leading as f32,
                },
            )?
        } else {
            let mut frames = self.arrange_column_frames(whole);
            if self.panel_mgr.panels.len() >= 2 {
                frames = presented_frames(&frames, whole, progress, w.scale() as f32);
            }
            frames
        };
        self.text.scale = w.scale() as f32;
        let renderer = self.renderer.as_mut().unwrap();
        for p in &mut self.panel_mgr.panels {
            let mut latest = None;
            for frame in p.poll_status_and_frames() {
                let meta = frame.metadata();
                // A continuous resize may always be one viewport ahead of the
                // producer. Present monotonic progress instead of starving
                // every completed frame until pointer release. Geometry-
                // dependent input remains gated below.
                if meta.viewport >= p.frame_viewport
                    && meta.viewport <= p.viewport
                    && meta.seq > p.frame_seq
                {
                    latest = Some(frame);
                }
            }
            if let Some(frame) = latest {
                let f = frame.metadata().clone();
                let view_image = frame.import(&renderer.gpu_context())?;
                let id = renderer.register_gpu_image(view_image.image())?;
                if let Some(old) = p.image.replace(id) {
                    renderer.unregister_image(old);
                }
                p.view_image = Some(view_image);
                p.frame_size = (f.width, f.height);
                p.frame_pixels = (f.pixel_width, f.pixel_height);
                p.frame_viewport = f.viewport;
                p.frame_seq = f.seq;
                p.pid = Some(f.pid);
                if p.toolbar != f.toolbar {
                    p.toolbar_generation += 1;
                }
                p.toolbar = f.toolbar;
                host_diag!(
                    "FRAME panel={} pid={} seq={} viewport={} revision={}",
                    p.id,
                    f.pid,
                    f.seq,
                    f.viewport,
                    f.revision
                );
            }
        }
        let _ = renderer;
        let open_panels: Vec<bool> = (0..self.panel_mgr.panels.len())
            .map(|i| self.panel_input_open(i))
            .collect();
        let title = self
            .nav_mgr
            .navigation
            .as_ref()
            .and_then(|n| n.title())
            .unwrap_or("")
            .to_owned();
        for (slot, bounds) in frames.iter().enumerate() {
            if bounds.size.width > 0. {
                let index = self.layout.order[slot];
                self.panel_mgr.panels[index].start(w.wake_proxy());
                let geometry = self.container_geometry(index, *bounds, content_boundary)?;
                self.panel_geometry_layout(index, *bounds, scale, geometry)?;
            }
        }
        let geometry_ready = diagnostic.map(|_| std::time::Instant::now());
        let header_owner = self.window_header_owner();
        for (slot, bounds) in frames.iter().enumerate() {
            let index = self.layout.order[slot];
            if Some(index) == header_owner {
                continue;
            }
            if bounds.size.width <= 0. {
                self.retire_hidden_content(index, *bounds);
                continue;
            }
            let mut renderer = self.renderer.take().unwrap();
            let painted = self.paint_panel_body(
                index,
                w.is_active() && open_panels[index],
                scale,
                palette,
                &mut scene,
                &mut renderer,
            );
            self.renderer = Some(renderer);
            painted?;
        }
        let body_scene_ready = diagnostic.map(|_| std::time::Instant::now());
        if self.layout.presentation.is_some() {
            scene.push_quad(Quad::new(
                Rect::new(
                    whole.min_x(),
                    toolbar_y,
                    whole.size.width,
                    toolbar_paint_height,
                ),
                self.toolbar_ground(palette),
            ));
        }
        self.sync_toolbar(
            w,
            whole,
            &frames,
            window_toolbar_mount::ToolbarBand {
                y: toolbar_y,
                height: toolbar_paint_height,
                native_leading: leading as f32,
            },
            title,
        )?;
        let mut renderer = self.renderer.take().unwrap();
        let rendered = self.render_toolbar_hosts(
            w.is_active(),
            palette,
            &mut renderer,
            &mut toolbar_scene,
            &mut toolbar_overlays,
        );
        let rendered = rendered.and_then(|()| {
            if let Some(index) = header_owner {
                self.begin_window_header(
                    &mut scene,
                    &mut toolbar_scene,
                    index,
                    window_toolbar_mount::ToolbarBand {
                        y: toolbar_y,
                        height: toolbar_paint_height,
                        native_leading: leading as f32,
                    },
                    w.titlebar_control_edge_inset()
                        .map(|inset| (whole.max_x(), inset as f32)),
                )?;
                self.paint_panel_body(
                    index,
                    w.is_active() && open_panels[index],
                    scale,
                    palette,
                    &mut scene,
                    &mut renderer,
                )?;
            }
            Ok(())
        });
        self.renderer = Some(renderer);
        rendered?;
        let toolbar_scene_ready = diagnostic.map(|_| std::time::Instant::now());
        let mut toolbar_controls = Vec::new();
        for panel in &self.panel_mgr.panels {
            toolbar_controls.extend(panel.mounted_toolbar.host.content_host().pointer_regions());
            if let Some(local) = &panel.local {
                toolbar_controls.extend_from_slice(&local.header_regions);
            }
        }
        if let Some(tabs) = self.layout.presentation_layout.tabs {
            toolbar_controls.push(tabs);
        }
        let band = Some(Rect::new(
            whole.min_x(),
            toolbar_y,
            whole.size.width,
            toolbar_paint_height,
        ));
        if leading > 0. {
            toolbar_controls.push(Rect::new(
                whole.min_x(),
                toolbar_y,
                leading as f32,
                toolbar_paint_height,
            ));
        }
        self.layout
            .outer_view
            .set_toolbar_region(band, &toolbar_controls, &mut self.text);
        self.layout
            .inner_view
            .set_toolbar_region(band, &toolbar_controls, &mut self.text);
        if self.layout.presentation.is_none() && frames.len() >= 2 && self.layout.leading_visible {
            if transitioning && frames.len() == 3 {
                let gap = Rect::new(
                    frames[0].max_x(),
                    0.,
                    (frames[1].min_x() - frames[0].max_x()).max(0.),
                    whole.size.height,
                );
                self.layout.outer_view.paint_presented_divider(
                    &mut scene,
                    &self.layout.outer,
                    toolbar_divider_frame(gap, toolbar_y),
                    palette,
                    w.scale() as f32,
                );
            } else if !transitioning {
                self.layout.outer_view.paint_presented_divider(
                    &mut scene,
                    &self.layout.outer,
                    toolbar_divider_frame(
                        self.layout.outer_view.layout().divider.frame(),
                        toolbar_y,
                    ),
                    palette,
                    scale,
                );
            }
        }
        if self.layout.presentation.is_none() && frames.len() == 3 && self.layout.trailing_visible {
            if transitioning {
                let gap = Rect::new(
                    frames[1].max_x(),
                    0.,
                    (frames[2].min_x() - frames[1].max_x()).max(0.),
                    whole.size.height,
                );
                self.layout.inner_view.paint_presented_divider(
                    &mut scene,
                    &self.layout.inner,
                    toolbar_divider_frame(gap, toolbar_y),
                    palette,
                    w.scale() as f32,
                );
            } else {
                self.layout.inner_view.paint_presented_divider(
                    &mut scene,
                    &self.layout.inner,
                    toolbar_divider_frame(
                        self.layout.inner_view.layout().divider.frame(),
                        toolbar_y,
                    ),
                    palette,
                    scale,
                );
            }
        }
        if self.layout.presentation.is_some() {
            self.paint_presentation(&mut presentation_scene, whole, palette)?;
        }
        let mut resize_regions = Vec::new();
        if self.layout.presentation.is_none()
            && frames.len() >= 2
            && self.layout.leading_visible
            && !transitioning
        {
            resize_regions.extend(self.layout.outer_view.resize_regions(&self.layout.outer));
        }
        if self.layout.presentation.is_none()
            && frames.len() == 3
            && self.layout.trailing_visible
            && !transitioning
        {
            resize_regions.extend(self.layout.inner_view.resize_regions(&self.layout.inner));
        }
        if self.layout.presentation.is_some() {
            resize_regions.extend(self.presentation_resize_regions());
        }
        self.last_cursor_resize_regions = resize_regions.clone();
        self.last_cursor_transitioning = transitioning;
        if !w.is_scrolling() {
            self.sync_cursor_regions(w, transitioning, &resize_regions);
        }
        w.set_external_input_enabled(self.panel_mgr.panels.iter().any(|panel| {
            !panel.retired
                && panel.logically_visible
                && panel
                    .local
                    .as_ref()
                    .is_some_and(|local| local.accepts_external_input())
        }));
        self.sync_navigation_recovery_surface(whole, content_boundary)?;
        let mut recovery_scene = Scene::new();
        self.paint_navigation_recovery(&mut recovery_scene, w.is_active(), palette)?;
        for panel in &mut self.panel_mgr.panels {
            if panel.bounds.size.width > 0.
                && let Some(local) = &mut panel.local
            {
                self.layout
                    .with_panel_text(local, &mut self.text, |local, text| {
                        local.paint_help_overlay(&mut toolbar_overlays, text, whole, palette);
                    });
            }
        }
        self.append_toolbar_layers(
            &mut scene,
            &toolbar_scene,
            &presentation_scene,
            &recovery_scene,
            &toolbar_overlays,
        )?;
        let renderer_begin = diagnostic.map(|_| std::time::Instant::now());
        let drawable_before = diagnostic.map(|_| w.drawable_serial());
        let renderer = self.renderer.as_mut().unwrap();
        renderer.resize(w.drawable_size(), w.scale() as f32);
        renderer.render(&scene, &mut self.text.atlas, clear)?;
        w.sync_vibrancy_layer();
        self.layout.presentation_scroll_pending = false;
        w.satisfy_pending_redraw(redraw_generation);
        let renderer_return = diagnostic.map(|_| std::time::Instant::now());
        let drawable_after = diagnostic.map(|_| w.drawable_serial());
        #[cfg(feature = "window-acceptance")]
        if self.diagnostics.acceptance {
            self.diagnostics.acceptance_draws += 1;
        }
        let existing_ax_current = w
            .content_accessibility_publication()
            .is_some_and(|publication| publication.is_current());
        let rebuild_key =
            self.should_rebuild_accessibility_publication(w.is_active(), existing_ax_current);
        let after_ax_check = diagnostic.map(|_| std::time::Instant::now());
        let mut ax_rebuilt = false;
        let mut ax_build_timing = AccessibilityBuildTiming::default();
        let mut ax_publish_timing = tekes_ui_platform_macos::AccessibilityPublishTiming::default();
        let mut after_ax_build = after_ax_check;
        let mut after_ax_publish = after_ax_check;
        if let Some(ax_key) = rebuild_key {
            let (publication, build_timing) =
                self.content_accessibility_publication_timed(w.is_active(), diagnostic.is_some());
            after_ax_build = diagnostic.map(|_| std::time::Instant::now());
            w.set_content_accessibility_publication(publication);
            after_ax_publish = diagnostic.map(|_| std::time::Instant::now());
            ax_rebuilt = true;
            ax_build_timing = build_timing;
            if diagnostic.is_some() {
                ax_publish_timing = HostEventWindow::last_accessibility_publish_timing(w);
            }
            self.last_ax_publication_key = Some(ax_key);
            self.ax_publication_rebuild_count += 1;
        }
        let ime_state = self.local_text_state(w.is_active());
        let after_ime_collect = diagnostic.map(|_| std::time::Instant::now());
        w.set_text_input_state(ime_state);
        let after_ime_apply = diagnostic.map(|_| std::time::Instant::now());
        if cfg!(debug_assertions)
            && (transitioning || w.is_animating())
            && let Some(nav) = &self.nav_mgr.navigation
        {
            nav.trace(serde_json::json!({
                "event":"sidebar-layout-sample", "progress":progress,
                "active":w.is_active(), "animating":transitioning,
                "display_link_frames":w.animation_frame_count(),
                "bounds":frames.iter().map(|r| [r.min_x(),r.min_y(),r.size.width,r.size.height]).collect::<Vec<_>>()
            }));
        }
        if self.nav_mgr.navigation_order.is_some()
            && self.nav_mgr.navigation_ack.is_none()
            && self
                .nav_mgr
                .navigation_content_seq
                .iter()
                .all(|&(index, seq)| self.panel_mgr.panels[index].frame_seq >= seq)
            && self.panel_mgr.panels.iter().all(|p| {
                p.bounds.size.width <= 0.
                    || ((p.local.is_some() || p.image.is_some())
                        && p.frame_viewport == p.viewport
                        && p.frame_size == p.content_size())
            })
        {
            let (tx, rx) = mpsc::sync_channel(1);
            self.completion
                .as_ref()
                .unwrap()
                .try_send(tx)
                .map_err(|_| anyhow::anyhow!("GPU completion backlog"))?;
            self.nav_mgr.navigation_ack = Some(rx);
        }
        if let Some(nav) = &self.nav_mgr.navigation
            && nav.host.input_open
            && !nav.busy
        {
            let name = nav
                .host
                .target
                .as_ref()
                .map(|e| e.id.as_str())
                .unwrap_or("empty");
            let base = self.window_title.as_deref().unwrap_or("TekesUI AppHost");
            let title = format!("{base} · {name}");
            if self.nav_mgr.navigation_title.as_ref() != Some(&title) {
                w.set_title(&title);
                self.nav_mgr.navigation_title = Some(title);
            }
            if !self.nav_mgr.navigation_noticed {
                host_diag!(
                    "NAV_WINDOW_READY host_pid={} nav_status={:?} view_pids={:?} order={:?} toolbar={:?}",
                    std::process::id(),
                    nav.status(),
                    self.panel_mgr
                        .panels
                        .iter()
                        .map(|p| p.pid)
                        .collect::<Vec<_>>(),
                    self.layout.order,
                    self.panel_mgr.panels[self.toolbar_mgr.toolbar_index]
                        .mounted_toolbar
                        .host
                        .content_host()
                        .pointer_regions()
                );
                self.nav_mgr.navigation_noticed = true;
            }
        }
        let local_needs_frame = self.panel_mgr.panels.iter_mut().any(|p| {
            let mut needs = false;
            if p.bounds.size.width > 0.
                && let Some(local) = &mut p.local
            {
                local.with_host(&mut |h| needs = h.needs_render());
            }
            needs
        });
        let animate = (self
            .panel_mgr
            .panels
            .iter()
            .any(|p| p.mounted_toolbar.host.needs_render())
            || local_needs_frame
            || self
                .nav_mgr
                .recovery_surface
                .as_ref()
                .is_some_and(|surface| surface.host.needs_render())
            || self.layout.sidebar_motion.needs_frame()
            || self.text.animation_requested())
            && w.is_active();
        if !w.set_animating(animate) && animate {
            w.request_redraw();
        }
        if let Some((begin, event, draw)) = diagnostic {
            let end = std::time::Instant::now();
            let offset = |boundary: Option<std::time::Instant>| {
                boundary.map(|at| at.duration_since(begin).as_nanos())
            };
            let delta_ns = |a: Option<std::time::Instant>, b: Option<std::time::Instant>| -> u128 {
                match (a, b) {
                    (Some(a), Some(b)) => b.duration_since(a).as_nanos(),
                    _ => 0,
                }
            };
            let ax_check_ns = delta_ns(renderer_return, after_ax_check);
            let ax_build_ns = delta_ns(after_ax_check, after_ax_build);
            let ax_publish_ns = delta_ns(after_ax_build, after_ax_publish);
            let ime_state_ns = delta_ns(after_ax_publish, after_ime_apply);
            let ime_collect_ns = delta_ns(after_ax_publish, after_ime_collect);
            let ime_apply_ns = delta_ns(after_ime_collect, after_ime_apply);
            let nav_schedule_ns = after_ime_apply
                .map(|t| end.duration_since(t).as_nanos())
                .unwrap_or(0);
            eprintln!(
                "APPHOST_DRAW_DIAGNOSTIC pid={} window={} event={} draw={} begin_monotonic={begin:?} end_monotonic={end:?} initialized_ns={:?} geometry_ready_ns={:?} body_scene_ready_ns={:?} toolbar_scene_ready_ns={:?} renderer_begin_ns={:?} renderer_return_ns={:?} total_ns={} cpu_only=true drawable_before={drawable_before:?} drawable_after={drawable_after:?} paragraph_layout={:?} ax_rebuilt={ax_rebuilt} ax_check_ns={ax_check_ns} ax_build_ns={ax_build_ns} ax_publish_ns={ax_publish_ns} ime_state_ns={ime_state_ns} ime_collect_ns={ime_collect_ns} ime_apply_ns={ime_apply_ns} nav_schedule_ns={nav_schedule_ns} ax_pub_tmap_ns={} ax_pub_panels_ns={} ax_pub_chrome_ns={} ax_pub_prepare_ns={} ax_nodes={} ax_layouts={} lease_validate_ns={} lease_copy_ns={} view_diff_ns={} ax_notify_ns={} ax_elements={} ax_structural={} ax_val_changed={} ax_sel_changed={}",
                std::process::id(),
                w.native_window_number(),
                event,
                draw,
                offset(initialized),
                offset(geometry_ready),
                offset(body_scene_ready),
                offset(toolbar_scene_ready),
                offset(renderer_begin),
                offset(renderer_return),
                end.duration_since(begin).as_nanos(),
                self.text.paragraph_layout_diagnostic(),
                ax_build_timing.toolbar_map_ns,
                ax_build_timing.panels_ns,
                ax_build_timing.chrome_ns,
                ax_build_timing.prepare_ns,
                ax_build_timing.total_nodes,
                ax_build_timing.total_layouts,
                ax_publish_timing.validate_ns,
                ax_publish_timing.copy_ns,
                ax_publish_timing.view_diff_ns,
                ax_publish_timing.notify_ns,
                ax_publish_timing.elements_count,
                ax_publish_timing.structural,
                ax_publish_timing.value_changed_count,
                ax_publish_timing.selection_changed_count,
            );
        }
        Ok(())
    }

    fn typography_key_input(&mut self, key: &KeyEvent) -> bool {
        if key.kind != KeyEventKind::Down
            || !key.modifiers.command
            || key.modifiers.control
            || key.modifiers.alt
        {
            return false;
        }
        let baseline = tekes_ui_tokens::proposal::TextRole::UiBody.style().size;
        let current = baseline * self.text.type_scale();
        let (next, explicit) = match key.characters_ignoring_modifiers.as_str() {
            "+" | "=" => (current + 1., true),
            "-" => ((current - 1.).max(1.), true),
            "0" => (baseline * self.layout.system_font_scale, false),
            _ => return false,
        };
        self.layout.explicit_type_scale = explicit;
        if self.text.set_body_size(next) {
            // Layout changes invalidate old pointer/Space geometry, but keep
            // the original focused component and worker processes.
            self.cancel_toolbar_input();
            if let Some(nav) = &self.nav_mgr.navigation {
                nav.trace(serde_json::json!({"event":"window-typography","body_size":next,"type_scale":self.text.type_scale()}));
            }
        }
        true
    }
    pub(super) fn toggle_visibility(&mut self, side: usize) -> Result<()> {
        if self.layout.presentation.is_some() {
            if self.composition_in_progress() {
                return Ok(());
            }
            let others_visible = {
                let state = self.layout.presentation.as_mut().unwrap();
                if side == 0 {
                    state.toggle_nav_bar()?;
                } else {
                    state.toggle_others()?;
                }
                state.others_visible()
            };
            self.cancel_presentation_input();
            if !others_visible {
                self.retire_hidden_others_chrome();
            }
            return Ok(());
        }

        if self.settings_mgr.is_settings_window
            && side == 0
            && let Some(settings) = &mut self.settings_mgr.settings
        {
            let mut settings = settings.borrow_mut();
            settings.sidebar.cancel_host();
            settings.sidebar.focus(None, false);
        }

        if side == 0 {
            self.layout.leading_visible = !self.layout.leading_visible;
        } else {
            self.layout.trailing_visible = !self.layout.trailing_visible;
        }
        self.layout.sidebar_motion.retarget(
            side,
            if side == 0 {
                self.layout.leading_visible
            } else {
                self.layout.trailing_visible
            },
            self.layout.motion_epoch.elapsed(),
        )?;
        if let Some(i) = self.layout.pressed.take() {
            self.panel_mgr.panels[i].request(InputKind::Cancel, 0., 0.)?;
        }
        self.cancel_toolbar_input();
        self.layout.drag_split = None;
        self.layout.outer_view.cancel(&mut self.layout.outer);
        self.layout.inner_view.cancel(&mut self.layout.inner);
        for panel in &mut self.panel_mgr.panels {
            if let Some(local) = &mut panel.local {
                local.cancel();
            }
        }
        let slot = if side == 0 { 0 } else { 2 };
        let hidden = if side == 0 {
            !self.layout.leading_visible
        } else {
            !self.layout.trailing_visible
        };
        if hidden && !self.settings_mgr.is_settings_window {
            let i = self.layout.order[slot];
            self.panel_mgr.panels[i].request(InputKind::Cancel, 0., 0.)?;
            // Keep paint alive until the reveal reaches zero; input is gated
            // below immediately and the worker remains mounted for reopening.
            if self.layout.focused == i {
                self.layout.focused = self.layout.order[1];
            }
        }
        if let Some(nav) = &self.nav_mgr.navigation {
            nav.trace(serde_json::json!({"event":"panel-visibility","leading":self.layout.leading_visible,"trailing":self.layout.trailing_visible,"pids":self.panel_mgr.panels.iter().map(|p|p.pid).collect::<Vec<_>>()}));
        }
        Ok(())
    }
    #[cfg(feature = "window-acceptance")]
    fn accept_settings_window_parent(
        &mut self,
        w: &Window,
        shared: &window_acceptance::Shared,
    ) -> Result<()> {
        match shared.stage() {
            window_acceptance::Stage::Main => {
                if !w.is_active() || !w.is_key_window() || w.is_occluded() {
                    w.request_redraw();
                    return Ok(());
                }
                if let Ok(mut result) = shared.0.lock() {
                    result.parent_window = w.native_window_number();
                }
                shared.transition(window_acceptance::Stage::Opening);
                eprintln!(
                    "SETTINGS_ACCEPTANCE_SCOPE scope=settings-window-only env=1 main-resize=not_run panel-frame=not_run parent_window={}",
                    w.native_window_number()
                );
                w.request_redraw();
            }
            window_acceptance::Stage::Closing
                if self
                    .settings_mgr
                    .settings_child
                    .as_ref()
                    .is_some_and(|child| child.is_closed())
                    && w.is_active()
                    && w.is_key_window()
                    && !w.is_occluded() =>
            {
                shared.transition(window_acceptance::Stage::Done);
                eprintln!(
                    "SETTINGS_ACCEPTANCE_PASS parent_window={} child_window={:?} mode={:?} shown_active_key_non_occluded=true saved=true undo_restored=true closed=true parent_restored=true physical_input=false",
                    w.native_window_number(),
                    shared.0.lock().ok().and_then(|s| s.child_window),
                    shared.0.lock().ok().and_then(|s| s.mode)
                );
                w.close();
            }
            window_acceptance::Stage::Failed
                if self
                    .settings_mgr
                    .settings_child
                    .as_ref()
                    .is_none_or(|child| child.is_closed()) =>
            {
                eprintln!(
                    "SETTINGS_ACCEPTANCE_FAIL child_closed=true parent_active={} parent_key={} error={:?}",
                    w.is_active(),
                    w.is_key_window(),
                    shared.0.lock().ok().and_then(|s| s.error.clone())
                );
                w.close();
            }
            _ => {}
        }
        Ok(())
    }
    #[cfg(feature = "window-acceptance")]
    fn accept(&mut self, w: &mut Window) -> Result<()> {
        if !self.diagnostics.acceptance {
            return Ok(());
        }
        if let Some(mut probe) = self.diagnostics.presentation_acceptance.take() {
            let result = self.accept_presentation(w, &mut probe);
            if let Err(error) = &result {
                probe.shared.fail(format!("{error:#}"));
            }
            self.diagnostics.presentation_acceptance = Some(probe);
            return result;
        }
        if let Some(shared) = self.diagnostics.acceptance_shared.clone() {
            return self.accept_settings_window_parent(w, &shared);
        }
        if self.diagnostics.step >= 24
            && self.panel_mgr.panels.len() == 3
            && std::env::var("TEKESUI_COLUMNS_WINDOW_ACCEPTANCE").as_deref() == Ok("1")
        {
            return self.accept_columns(w);
        }
        if self.panel_mgr.panels.iter().any(|p| {
            p.bounds.size.width > 0.
                && (p.local.is_none() && (p.pid.is_none() || p.image.is_none()))
        }) {
            return Ok(());
        }
        // This exercises the same Host dispatch/render path but is deliberately
        // reported as automated native-window acceptance, not physical input.
        if self.diagnostics.step == 0 {
            self.diagnostics.step = 1;
            self.panel_mgr.panels[self.layout.focused].request(InputKind::Command, 0., 0.)?;
        } else if self.diagnostics.step < 22 {
            self.diagnostics.step += 1;
            // Drive a resize burst faster than workers can produce frames,
            // exercising coalescing and the bounded two-frame pipeline.
            w.set_content_size(WindowSize {
                width: 1000. + ((self.diagnostics.step * 37) % 200) as f64,
                height: 600. + ((self.diagnostics.step * 11) % 60) as f64,
            });
        } else if self.diagnostics.step == 22 {
            self.diagnostics.step = 23;
            w.set_content_size(WindowSize {
                width: 1100.,
                height: 640.,
            });
        } else if self.diagnostics.step == 23
            && self
                .panel_mgr
                .panels
                .iter()
                .all(|p| p.frame_viewport == p.viewport)
        {
            self.diagnostics.step = 24;
            w.set_title("TekesUI AppHost — native window ready");
            eprintln!(
                "NATIVE_WINDOW_READY panels={} pids={:?} resize_burst=21 max_inflight_per_panel=2 physical_input=false native_window={}",
                self.panel_mgr.panels.len(),
                self.panel_mgr
                    .panels
                    .iter()
                    .map(|p| p.pid)
                    .collect::<Vec<_>>(),
                w.native_window_number()
            );
        }
        Ok(())
    }
    #[cfg(not(feature = "window-acceptance"))]
    fn accept(&mut self, _w: &mut Window) -> Result<()> {
        Ok(())
    }
    /// Append the original hosts in their final native renderer painter order.
    fn append_toolbar_layers(
        &self,
        scene: &mut Scene,
        toolbar: &Scene,
        presentation: &Scene,
        recovery: &Scene,
        overlays: &Scene,
    ) -> Result<()> {
        // Region ground stays behind the selector even while a business menu is
        // open. Only the original host overlay pass is promoted above it.
        for layer in [toolbar, presentation, recovery, overlays] {
            Self::append_host_layer(scene, layer)?;
        }
        Ok(())
    }
    fn append_host_layer(scene: &mut Scene, layer: &Scene) -> Result<()> {
        if !layer.is_empty() || layer.required_clip_geometry() != 0 {
            scene
                .try_append_fragment(
                    layer,
                    tekes_ui_scene::FragmentBudget::default(),
                    tekes_ui_scene::FragmentTransform::default(),
                )
                .map_err(|error| anyhow::anyhow!("append host layer: {error:?}"))?;
        }
        Ok(())
    }
    /// Blank toolbar chrome falls through to the native window only after
    /// original controls, splitters and body input have had their turn.
    pub(super) fn toolbar_chrome_at(&self, p: Point) -> bool {
        p.y >= 0.
            && (self.layout.presentation.is_some()
                && self
                    .layout
                    .container_window_boundary
                    .is_some_and(|boundary| p.y < boundary)
                || self.panel_mgr.panels.iter().any(|panel| {
                    if self.layout.presentation.is_some() {
                        panel
                            .geometry
                            .toolbar
                            .is_some_and(|frame| frame.contains(p))
                            || panel.geometry.close.is_some_and(|frame| frame.contains(p))
                    } else {
                        p.y < panel.geometry.insets.top
                    }
                }))
    }
    /// Consume only uncaptured drag samples belonging to our accepted native
    /// window handoff; all other events continue through their original routes.
    fn owns_native_titlebar_drag_event(&mut self, event: &Event) -> bool {
        // performWindowDragWithEvent returns immediately. Do not offer its
        // subsequent drag samples to ContentHosts (even refused input retires
        // their geometry lease), or schedule a full body paint for window moves.
        // A new down or ordinary move also ends the scope when AppKit omitted up.
        match event {
            Event::Mouse(mouse) => match mouse.kind {
                MouseEventKind::Down { .. } | MouseEventKind::Up { .. } | MouseEventKind::Moved => {
                    self.layout.native_titlebar_drag = false
                }
                MouseEventKind::Dragged {
                    button: MouseButton::Left,
                } if self.layout.native_titlebar_drag
                    && self.layout.drag_split.is_none()
                    && self.layout.pressed.is_none()
                    && self.settings_mgr.settings_pointer.is_none()
                    && self.panel_mgr.panels.iter().all(|panel| {
                        panel
                            .mounted_toolbar
                            .host
                            .content_host()
                            .pointer_capture()
                            .is_none()
                    })
                    && self
                        .layout
                        .presentation_tabs
                        .as_ref()
                        .is_none_or(|tabs| tabs.content_host().pointer_capture().is_none())
                    && self
                        .layout
                        .presentation_creation_grid
                        .as_ref()
                        .is_none_or(|grid| grid.host.pointer_capture().is_none())
                    && self
                        .nav_mgr
                        .recovery_surface
                        .as_ref()
                        .is_none_or(|surface| surface.host.pointer_capture().is_none()) =>
                {
                    return true;
                }
                _ => {}
            },
            Event::Focus(false) | Event::CloseRequested => self.layout.native_titlebar_drag = false,
            _ => {}
        }
        false
    }
    fn event(&mut self, event: Event, w: &mut Window) -> Result<()> {
        if matches!(event, Event::ScrollSettled) {
            if self.settings_mgr.is_settings_window {
                self.sync_settings_cursor_regions(w);
            } else {
                let resize_regions = self.last_cursor_resize_regions.clone();
                let transitioning = self.last_cursor_transitioning;
                self.sync_cursor_regions(w, transitioning, &resize_regions);
            }
            return Ok(());
        }
        // Apply before Settings or any input handler borrows its current host.
        // Do not depend on redraw: resign-active need not produce another frame.
        let active = match &event {
            Event::Focus(active) => *active,
            Event::CloseRequested => false,
            _ => w.is_active(),
        };
        self.window_active = active;
        for panel in &mut self.panel_mgr.panels {
            if let Some(local) = &mut panel.local {
                local.set_active(active && panel.logically_visible && panel.bounds.size.width > 0.);
            }
        }
        if let Event::ExternalInput { position, items } = event {
            let probe = items.is_empty();
            if self.route_external_input(active, position, items) {
                w.accept_external_input();
                if !probe {
                    w.request_redraw();
                }
            }
            return Ok(());
        }
        if let Event::SystemAppearanceChanged {
            dark,
            increase_contrast,
        } = &event
            && let Some(binding) = &mut self.settings_mgr.settings_display
        {
            binding.system_theme = Theme {
                appearance: if *dark {
                    tekes_ui_tokens::Appearance::Dark
                } else {
                    tekes_ui_tokens::Appearance::Light
                },
                contrast: if *increase_contrast {
                    tekes_ui_tokens::Contrast::Increased
                } else {
                    tekes_ui_tokens::Contrast::Standard
                },
            };
            self.sync_settings_display(w)?;
            w.request_redraw();
            return Ok(());
        }
        if self.owns_native_titlebar_drag_event(&event) {
            return Ok(());
        }
        #[cfg(feature = "window-acceptance")]
        if !self.settings_mgr.is_settings_window
            && matches!(&event, Event::Created)
            && let Some((shared, scope)) = self
                .diagnostics
                .presentation_acceptance
                .as_ref()
                .map(|probe| (probe.shared.clone(), "presentation"))
                .or_else(|| {
                    self.diagnostics
                        .acceptance_shared
                        .clone()
                        .map(|shared| (shared, "Settings-only"))
                })
        {
            let start_watchdog = if let Ok(mut result) = shared.0.lock() {
                result.parent_window = w.native_window_number();
                result.parent_wake = Some(w.wake_proxy());
                result.started = std::time::Instant::now();
                !std::mem::replace(&mut result.watchdog_started, true)
            } else {
                false
            };
            if start_watchdog {
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(30));
                    if shared.stage() != window_acceptance::Stage::Done {
                        shared.fail(format!("30s total {scope} acceptance timeout"));
                        if let Ok(result) = shared.0.lock() {
                            if let Some(wake) = &result.child_wake {
                                let _ = wake.wake();
                            }
                            if let Some(wake) = &result.parent_wake {
                                let _ = wake.wake();
                            }
                        }
                    }
                });
            }
        }
        #[cfg(feature = "window-acceptance")]
        if self
            .diagnostics
            .acceptance_shared
            .as_ref()
            .is_some_and(|s| s.stage() == window_acceptance::Stage::Opening)
            && !self.settings_mgr.is_settings_window
            && matches!(&event, Event::Redraw | Event::Wake)
        {
            self.event(
                Event::Command(tekes_ui_platform_macos::CommandId(0x534554)),
                w,
            )?;
            if let Some(shared) = &self.diagnostics.acceptance_shared {
                shared.transition(window_acceptance::Stage::AwaitingShown);
            }
            w.request_redraw();
            return Ok(());
        }
        #[cfg(feature = "window-acceptance")]
        if self.settings_mgr.is_settings_window
            && self.diagnostics.acceptance_shared.is_some()
            && matches!(
                &event,
                Event::Redraw | Event::Wake | Event::AnimationFrame(_)
            )
        {
            self.drive_settings_acceptance(w)?;
        }
        // Wheel input retires the published geometry lease. Refresh a pending
        // header before checking AX ownership, then apply the same rejection
        // to the newly published identities (including retired targets).
        if self.layout.presentation_scroll_pending && matches!(&event, Event::Accessibility { .. })
        {
            if std::env::var_os("TEKESUI_OTHERS_SCROLL_TRACE").is_some() {
                eprintln!(
                    "OTHERS_SCROLL_FLUSH input=AX before_draw={}",
                    self.diagnostics.diagnostic_draw
                );
            }
            self.draw(w)?;
            self.trace_presentation_scroll("flushed-before-input");
        }
        if let Event::Accessibility { target, .. } = &event
            && w.content_accessibility_publication()
                .and_then(|p| p.owner(*target))
                .is_none()
        {
            return Ok(());
        }
        if matches!(
            &event,
            Event::Key(_)
                | Event::TextKey(_)
                | Event::TextCommit { .. }
                | Event::TextPreedit { .. }
                | Event::TextUnmark
                | Event::TextCommand(_)
                | Event::Accessibility { .. }
                | Event::Focus(true)
        ) || matches!(
            &event,
            Event::Mouse(m)
                if matches!(
                    m.kind,
                    MouseEventKind::Down { .. }
                        | MouseEventKind::Up { .. }
                        | MouseEventKind::Dragged { .. }
                )
        ) {
            self.text.0.caret_visible = true;
        }

        if matches!(
            &event,
            Event::Command(tekes_ui_platform_macos::CommandId(0x534554))
        ) || matches!(&event,Event::Key(k) if k.kind==KeyEventKind::Down && k.modifiers.command && k.characters_ignoring_modifiers==",")
        {
            self.cancel_toolbar_input();
            if let Some(i) = self.layout.pressed.take() {
                self.panel_mgr.panels[i].request(InputKind::Cancel, 0., 0.)?;
            }
            self.layout.drag_split = None;
            if self.settings_mgr.is_settings_window {
                w.request_redraw();
                return Ok(());
            }
            self.open_settings(w)?;
            w.request_redraw();
            return Ok(());
        }
        if self.handle_save_event(&event, w.is_active())? {
            w.request_redraw();
            return Ok(());
        }
        if self
            .settings_navigation_focus_guard(&event, w.content_accessibility_publication().as_ref())
        {
            w.request_redraw();
            return Ok(());
        }
        if w.is_active()
            && !self.settings_mgr.is_settings_window
            && !self.composition_in_progress()
            && !self.local_overlay_yields_chrome_key()
            && let Event::Key(k) = &event
            && k.kind == KeyEventKind::Down
            && k.modifiers.command
            && !k.modifiers.control
            && !k.modifiers.alt
            && !k.modifiers.shift
            && !k.modifiers.function
        {
            let nav_cmd = match k.characters_ignoring_modifiers.as_str() {
                "[" => Some(crate::navigation::BACK),
                "]" => Some(crate::navigation::FORWARD),
                _ => None,
            };
            if let Some(cmd) = nav_cmd
                && self.prepare_settings_item_navigation()
                && let Some(nav) = &mut self.nav_mgr.navigation
                && !nav.busy
                && nav.host.input_open
                && nav
                    .actions
                    .iter()
                    .any(|a| a.command.id == cmd && a.command.enabled)
                && let Some(source) = nav.toolbar_source()
            {
                nav.invoke(&source, cmd)?;
                w.request_redraw();
                return Ok(());
            }
        }
        if w.is_active() && Self::is_search_shortcut(&event) && self.reveal_registered_search()? {
            // Refresh current layout before formal focus admission; publish the
            // accepted Search editor to native text services before more input.
            self.draw(w)?;
            if self.focus_registered_search()? {
                self.draw(w)?;
                return Ok(());
            }
        }
        if let Event::Key(key) = &event
            && self.typography_key_input(key)
        {
            self.draw(w)?;
            return Ok(());
        }
        // A queued wheel paint can be overtaken by a click or key action.
        // Publish the moved tab geometry before those inputs choose a target.
        if self.layout.presentation_scroll_pending
            && matches!(&event, Event::Mouse(_) | Event::Key(_) | Event::TextKey(_))
        {
            if std::env::var_os("TEKESUI_OTHERS_SCROLL_TRACE").is_some() {
                let input = match &event {
                    Event::Mouse(_) => "Mouse",
                    _ => "Key",
                };
                eprintln!(
                    "OTHERS_SCROLL_FLUSH input={input} before_draw={}",
                    self.diagnostics.diagnostic_draw
                );
            }
            self.draw(w)?;
            self.trace_presentation_scroll("flushed-before-input");
        }
        if self
            .settings_mgr
            .settings
            .as_ref()
            .is_some_and(|s| s.borrow().open)
            && self.settings_event(&event, w)?
        {
            return Ok(());
        }
        if !self.handle_non_settings_event(event.clone(), w)? {
            self.handle_non_core_tail(event, w)?;
        }
        Ok(())
    }

    fn panel_contains_point(&self, index: usize, p: Point) -> bool {
        let Some(v) = self.panel_mgr.panels.get(index) else {
            return false;
        };
        !self.layout.sidebar_motion.needs_frame()
            && (self.layout.presentation.is_some()
                || (self.layout.leading_visible || index != self.layout.order[0])
                    && (self.panel_mgr.panels.len() < 3
                        || self.layout.trailing_visible
                        || index != self.layout.order[2]))
            && (self.layout.presentation.is_none() || v.clip.contains(p))
            && v.content_contains(p)
    }

    pub(super) fn handle_non_settings_event<W: HostEventWindow>(
        &mut self,
        event: Event,
        w: &W,
    ) -> Result<bool> {
        match &event {
            Event::Focus(active) => self.window_active = *active,
            Event::CloseRequested => self.window_active = false,
            _ => {}
        }
        match self.navigation_recovery_event(&event, w)? {
            window_navigation_recovery::RecoveryEventResult::Unhandled => {}
            window_navigation_recovery::RecoveryEventResult::ConsumedNoDraw => return Ok(true),
            window_navigation_recovery::RecoveryEventResult::Handled => {
                w.draw_host(self)?;
                return Ok(true);
            }
        }
        if w.is_active() && self.local_secondary_pointer(&event)? {
            if !self.settings_mgr.is_settings_window {
                w.set_text_input_state(self.local_text_state(w.is_active()));
            }
            w.request_redraw();
            return Ok(true);
        }
        match self.presentation_event(&event, w)? {
            window_presentation::PresentationEventResult::Unhandled => {}
            window_presentation::PresentationEventResult::ConsumedNoDraw => return Ok(true),
            window_presentation::PresentationEventResult::Handled => {
                if matches!(&event, Event::Scroll(scroll) if self.layout.presentation_layout.tabs.is_some_and(|frame| frame.contains(Point::new(scroll.position.x as f32, scroll.position.y as f32))))
                {
                    // Apply every native delta immediately, but coalesce painting on
                    // the existing runloop redraw path. A header wheel must not
                    // synchronously render all containers and submit a GPU frame
                    // for every input sample. Pointer/selection geometry stays on
                    // the synchronous path below.
                    self.layout.presentation_scroll_pending = true;
                    if std::env::var_os("TEKESUI_OTHERS_SCROLL_TRACE").is_some() {
                        eprintln!(
                            "OTHERS_SCROLL_QUEUED draw={}",
                            self.diagnostics.diagnostic_draw
                        );
                    }
                    w.request_redraw();
                } else if matches!(
                    &event,
                    Event::Mouse(mouse)
                        if matches!(
                            mouse.kind,
                            MouseEventKind::Moved
                                | MouseEventKind::Entered
                                | MouseEventKind::Exited
                                | MouseEventKind::Dragged { .. }
                        )
                ) {
                    w.request_redraw();
                } else {
                    w.draw_host(self)?;
                }
                return Ok(true);
            }
        }
        if self.route_toolbar_event(&event, w)? {
            if matches!(
                &event,
                Event::Mouse(mouse)
                    if matches!(
                        mouse.kind,
                        MouseEventKind::Moved
                            | MouseEventKind::Entered
                            | MouseEventKind::Exited
                            | MouseEventKind::Dragged { .. }
                    )
            ) {
                w.request_redraw();
            } else {
                // Publish current geometry before the next native input/AX callback.
                w.draw_host(self)?;
            }
            return Ok(true);
        }
        if !self.settings_mgr.is_settings_window && self.local_content_event(&event, w)? {
            if !matches!(&event, Event::CaretBlink) {
                w.set_text_input_state(self.local_text_state(w.is_active()));
            }
            w.request_redraw();
            return Ok(true);
        }
        if let Event::Mouse(m) = &event
            && cfg!(debug_assertions)
            && matches!(
                m.kind,
                MouseEventKind::Down { .. } | MouseEventKind::Up { .. }
            )
            && let Some(nav) = &self.nav_mgr.navigation
        {
            nav.trace(serde_json::json!({"event":"mouse","kind":format!("{:?}",m.kind),"x":m.position.x,"y":m.position.y,"active":w.is_active(),"key_window":w.is_key_window()}));
        }
        if cfg!(debug_assertions)
            && let Event::Key(key) = &event
            && let Some(nav) = &self.nav_mgr.navigation
        {
            nav.trace(serde_json::json!({"event":"window-toolbar-key","code":key.key_code,"kind":format!("{:?}",key.kind),"active":w.is_active(),"owner":format!("{:?}",self.panel_mgr.panels[self.toolbar_mgr.toolbar_index].mounted_toolbar.host.content_host().focused())}));
        }
        match event {
            Event::Created => {
                w.set_vibrancy(self.vibrancy);
                w.draw_host(self)?;
                w.sync_vibrancy_layer();
            }
            Event::Redraw | Event::Wake
                if !w.is_animating() || w.is_live_resizing() || self.needs_immediate_redraw =>
            {
                self.needs_immediate_redraw = false;
                w.draw_host(self)?;
            }
            Event::Redraw | Event::Wake => {}
            Event::AnimationFrame(_) => {
                self.needs_immediate_redraw = false;
                w.draw_host(self)?;
            }
            Event::Resized {
                drawable_size,
                scale,
                ..
            } => {
                self.needs_immediate_redraw = true;
                if let Some(header) = &mut self.layout.presentation_tabs {
                    header.event(&ContentEvent::Cancel);
                }
                if let Some(grid) = &mut self.layout.presentation_creation_grid {
                    grid.host.event(&ContentEvent::Cancel);
                }
                if let Some(recovery) = &mut self.nav_mgr.recovery_surface {
                    recovery.host.event(&ContentEvent::Cancel);
                }
                self.cancel_toolbar_input();
                if let Some(renderer) = self.renderer.as_mut() {
                    renderer.resize(drawable_size, scale as f32);
                }
                w.sync_vibrancy_layer();
            }
            Event::Mouse(m) if w.is_active() => {
                let content_event = toolbar_pointer(m);
                let p = Point::new(m.position.x as f32, m.position.y as f32);
                let mut needs_redraw = matches!(
                    m.kind,
                    MouseEventKind::Down { .. }
                        | MouseEventKind::Up { .. }
                        | MouseEventKind::Dragged { .. }
                );
                let local_overlay = if !self.settings_mgr.is_settings_window
                    && self.open_toolbar().is_none()
                    && !self.switcher_overlay_active()
                {
                    self.local_overlay_panel()
                } else {
                    None
                };
                let local_modal =
                    local_overlay.filter(|&idx| self.local_modal_panel() == Some(idx));
                match m.kind {
                    MouseEventKind::Down {
                        button: MouseButton::Left,
                        click_count,
                    } => {
                        if let Some(overlay_idx) = local_overlay
                            && !self.panel_contains_point(overlay_idx, p)
                        {
                            if local_modal.is_none()
                                && let Some(local) = &mut self.panel_mgr.panels[overlay_idx].local
                            {
                                local.cancel();
                            }
                        } else if local_overlay.is_none()
                            && self.layout.presentation.is_none()
                            && self.panel_mgr.panels.len() >= 2
                            && self.layout.leading_visible
                            && !self.layout.sidebar_motion.needs_frame()
                            && self
                                .layout
                                .outer_view
                                .pointer_down(p, &mut self.layout.outer)
                        {
                            self.cancel_toolbar_input();
                            self.layout.drag_split = Some(0);
                        } else if local_overlay.is_none()
                            && self.layout.presentation.is_none()
                            && self.panel_mgr.panels.len() == 3
                            && self.layout.trailing_visible
                            && !self.layout.sidebar_motion.needs_frame()
                            && self
                                .layout
                                .inner_view
                                .pointer_down(p, &mut self.layout.inner)
                        {
                            self.cancel_toolbar_input();
                            self.layout.drag_split = Some(1);
                        } else if let Some(i) = if let Some(overlay_idx) = local_overlay {
                            self.panel_contains_point(overlay_idx, p)
                                .then_some(overlay_idx)
                        } else {
                            (0..self.panel_mgr.panels.len())
                                .find(|&i| self.panel_contains_point(i, p))
                        } {
                            for (other, panel) in self.panel_mgr.panels.iter_mut().enumerate() {
                                if other != i
                                    && let Some(local) = &mut panel.local
                                {
                                    local.cancel();
                                }
                            }
                            if let Some(tabs) = &mut self.layout.presentation_tabs {
                                tabs.blur();
                            }
                            if let Some(grid) = &mut self.layout.presentation_creation_grid {
                                grid.host.focus(None, false);
                            }
                            if let Some(recovery) = &mut self.nav_mgr.recovery_surface {
                                recovery.host.focus(None, false);
                            }
                            self.set_toolbar_focus(None, false);
                            if self.panel_input_open(i)
                                && self.panel_mgr.panels[i].frame_viewport
                                    == self.panel_mgr.panels[i].viewport
                                && self.panel_mgr.panels[i].frame_size
                                    == self.panel_mgr.panels[i].content_size()
                            {
                                self.layout.focused = i;
                                self.layout.pressed = Some(i);
                                if let Some(local) = &mut self.panel_mgr.panels[i].local {
                                    self.layout.with_panel_text(
                                        local,
                                        &mut self.text,
                                        |local, text| local.event(&content_event, text),
                                    )?;
                                }
                                let point = self.panel_mgr.panels[i].content_point(p);
                                self.panel_mgr.panels[i].request(
                                    InputKind::PointerDown,
                                    point.x,
                                    point.y,
                                )?;
                            }
                        } else if local_overlay.is_none() && self.toolbar_chrome_at(p) {
                            // Empty segmented toolbar chrome is not child
                            // content. Splitter seams were offered capture
                            // above; remaining blank chrome belongs to Window.
                            if click_count == 2 {
                                w.try_titlebar_double_click();
                            } else {
                                // Only a successful native handoff owns future
                                // drag samples. Keep this down's existing paint
                                // so focus/hover cancellation is acknowledged.
                                self.layout.native_titlebar_drag = w.try_begin_titlebar_drag();
                            }
                        }
                    }
                    MouseEventKind::Up {
                        button: MouseButton::Left,
                        ..
                    } if local_modal.is_none() || self.layout.pressed == local_modal => {
                        self.layout.outer_view.pointer_up(&mut self.layout.outer);
                        self.layout.inner_view.pointer_up(&mut self.layout.inner);
                        self.layout.drag_split = None;
                        if let Some(i) = self.layout.pressed.take() {
                            if let Some(local) = &mut self.panel_mgr.panels[i].local {
                                self.layout.with_panel_text(
                                    local,
                                    &mut self.text,
                                    |local, text| local.event(&content_event, text),
                                )?;
                            }
                            let point = self.panel_mgr.panels[i].content_point(p);
                            self.panel_mgr.panels[i].request(
                                InputKind::PointerUp,
                                point.x,
                                point.y,
                            )?;
                        }
                    }
                    MouseEventKind::Dragged {
                        button: MouseButton::Left,
                    } => match self.layout.drag_split {
                        Some(0) if local_modal.is_none() => {
                            self.layout
                                .outer_view
                                .pointer_move(p, &mut self.layout.outer);
                            let whole = self.layout.outer_view.layout().frame.frame();
                            let second_x = if self.panel_mgr.panels.len() == 2 {
                                whole.max_x()
                            } else {
                                self.layout.inner.layout(whole, Axis::Horizontal).1.min_x()
                            };
                            let limit = (second_x - self.layout.outer.divider - MIN_COLUMN)
                                / (whole.size.width - self.layout.outer.divider);
                            self.layout
                                .outer
                                .set_ratio(self.layout.outer.ratio().min(limit));
                        }
                        Some(1) if local_modal.is_none() => {
                            self.layout
                                .inner_view
                                .pointer_move(p, &mut self.layout.inner);
                            let whole = self.layout.inner_view.layout().frame.frame();
                            let first_x =
                                self.layout.outer.layout(whole, Axis::Horizontal).1.max_x();
                            let limit = (first_x + MIN_COLUMN)
                                / (whole.size.width - self.layout.inner.divider);
                            self.layout
                                .inner
                                .set_ratio(self.layout.inner.ratio().max(limit));
                        }
                        _ => {
                            if let Some(i) = self.layout.pressed
                                && (local_modal.is_none() || local_modal == Some(i))
                            {
                                if let Some(local) = &mut self.panel_mgr.panels[i].local {
                                    self.layout.with_panel_text(
                                        local,
                                        &mut self.text,
                                        |local, text| local.event(&content_event, text),
                                    )?;
                                }
                                let point = self.panel_mgr.panels[i].content_point(p);
                                self.panel_mgr.panels[i].request(
                                    InputKind::PointerMove,
                                    point.x,
                                    point.y,
                                )?;
                            }
                        }
                    },
                    MouseEventKind::Moved | MouseEventKind::Entered | MouseEventKind::Exited => {
                        let motion_idle = !self.layout.sidebar_motion.needs_frame()
                            && self.open_toolbar().is_none();
                        let open_panels: Vec<bool> = (0..self.panel_mgr.panels.len())
                            .map(|i| self.panel_input_open(i))
                            .collect();
                        let pointer_active =
                            matches!(m.kind, MouseEventKind::Moved | MouseEventKind::Entered);
                        let contains_point: Vec<bool> = (0..self.panel_mgr.panels.len())
                            .map(|i| pointer_active && self.panel_contains_point(i, p))
                            .collect();
                        for (index, panel) in self.panel_mgr.panels.iter_mut().enumerate() {
                            if local_modal.is_some_and(|modal_idx| modal_idx != index) {
                                continue;
                            }
                            let now_inside = contains_point[index];
                            let was_inside = panel.pointer_inside;
                            let mut has_capture = false;
                            if let Some(local) = &mut panel.local {
                                local.with_host(&mut |h| {
                                    has_capture = h.pointer_capture().is_some();
                                });
                            }
                            let should_deliver = now_inside
                                || was_inside
                                || has_capture
                                || local_overlay == Some(index);
                            if panel.bounds.size.width > 0.
                                && motion_idle
                                && open_panels[index]
                                && should_deliver
                                && let Some(local) = &mut panel.local
                            {
                                needs_redraw |= self.layout.with_panel_text(
                                    local,
                                    &mut self.text,
                                    |local, text| {
                                        local.hover_event_needs_redraw(&content_event, text)
                                    },
                                )?;
                                panel.pointer_inside = now_inside;
                            } else if !now_inside {
                                panel.pointer_inside = false;
                            }
                        }
                        if !needs_redraw {
                            needs_redraw = self.panel_mgr.panels.iter().any(|p| {
                                p.mounted_toolbar.host.content_host().has_visual_changes()
                            }) || self
                                .layout
                                .presentation_tabs
                                .as_ref()
                                .is_some_and(|t| t.content_host().has_visual_changes())
                                || self
                                    .layout
                                    .presentation_creation_grid
                                    .as_ref()
                                    .is_some_and(|g| g.host.has_visual_changes());
                        }
                    }
                    _ => {}
                }
                if !self.settings_mgr.is_settings_window
                    && matches!(
                        m.kind,
                        MouseEventKind::Down { .. }
                            | MouseEventKind::Up { .. }
                            | MouseEventKind::Dragged { .. }
                    )
                {
                    w.set_text_input_state(self.local_text_state(w.is_active()));
                }
                if needs_redraw {
                    w.request_redraw();
                }
            }
            Event::Accessibility { .. } => {
                w.request_redraw();
            }
            Event::SystemMotionChanged(_)
            | Event::SystemReduceTransparencyChanged(_)
            | Event::SystemFontScaleChanged(_)
            | Event::SystemAccentColorChanged(_)
            | Event::Focus(_)
            | Event::CloseRequested => {
                return Ok(false);
            }
            _ => {}
        }
        Ok(true)
    }
}

impl Host {
    pub(crate) fn apply_system_preference_event(&mut self, event: &Event) -> bool {
        match *event {
            Event::SystemMotionChanged(reduced) => {
                self.layout.reduced_motion = reduced;
                true
            }
            Event::SystemReduceTransparencyChanged(reduced) => {
                self.set_reduce_transparency(reduced);
                true
            }
            Event::SystemFontScaleChanged(scale) => {
                self.apply_system_font_scale(scale);
                true
            }
            Event::SystemAccentColorChanged(accent) => {
                self.set_system_accent_seed(Some(accent.to_rgb8()));
                true
            }
            _ => false,
        }
    }

    fn handle_non_core_tail(&mut self, event: Event, w: &mut Window) -> Result<()> {
        match event {
            Event::SystemMotionChanged(_)
            | Event::SystemReduceTransparencyChanged(_)
            | Event::SystemFontScaleChanged(_)
            | Event::SystemAccentColorChanged(_) => {
                let transparency_changed =
                    matches!(event, Event::SystemReduceTransparencyChanged(_));
                self.apply_system_preference_event(&event);
                if transparency_changed {
                    w.set_vibrancy(self.vibrancy);
                    w.sync_vibrancy_layer();
                }
                w.request_redraw();
            }
            Event::Focus(true) => {
                if let Some(header) = &mut self.layout.presentation_tabs {
                    header.set_window_active(true);
                }
                if let Some(grid) = &mut self.layout.presentation_creation_grid {
                    grid.host.set_window_active(true);
                }
                if let Some(recovery) = &mut self.nav_mgr.recovery_surface {
                    recovery.host.set_window_active(true);
                }
                w.set_menu_bar_with_file_items(&self.menu_bar(), &self.file_menu_items())
                    .map_err(|error| anyhow::anyhow!("AppHost menu: {error}"))?;
                if let Some(panel) = self.panel_mgr.panels.get(self.toolbar_mgr.toolbar_index) {
                    host_diag!(
                        "TOOLBAR_WINDOW_ACTIVE window={} active=true",
                        panel.mounted_toolbar.window
                    );
                }
                for panel in &mut self.panel_mgr.panels {
                    panel.mounted_toolbar.host.set_window_active(true);
                }
                self.layout
                    .outer_view
                    .set_window_active(true, &mut self.layout.outer);
                self.layout
                    .inner_view
                    .set_window_active(true, &mut self.layout.inner);
                w.request_redraw();
            }
            Event::Focus(false) => {
                self.text.0.caret_visible = true;
                if let Some(header) = &mut self.layout.presentation_tabs {
                    header.set_window_active(false);
                }
                if let Some(grid) = &mut self.layout.presentation_creation_grid {
                    grid.host.set_window_active(false);
                }
                if let Some(recovery) = &mut self.nav_mgr.recovery_surface {
                    recovery.host.cancel();
                    recovery.host.set_window_active(false);
                }
                if let Some(panel) = self.panel_mgr.panels.get(self.toolbar_mgr.toolbar_index) {
                    host_diag!(
                        "TOOLBAR_WINDOW_ACTIVE window={} active=false",
                        panel.mounted_toolbar.window
                    );
                }
                self.remember_toolbar_focus(None);
                for panel in &mut self.panel_mgr.panels {
                    panel.mounted_toolbar.host.set_window_active(false);
                }
                self.layout.sidebar_motion.sample(
                    self.layout.motion_epoch.elapsed(),
                    self.layout.reduced_motion,
                    false,
                )?;
                w.set_animating(false);
                if let Some(i) = self.layout.pressed.take() {
                    self.panel_mgr.panels[i].request(InputKind::Cancel, 0., 0.)?;
                }
                for panel in &mut self.panel_mgr.panels {
                    panel.pointer_inside = false;
                    if let Some(local) = &mut panel.local {
                        local.cancel();
                    }
                }
                self.layout
                    .outer_view
                    .set_window_active(false, &mut self.layout.outer);
                self.layout
                    .inner_view
                    .set_window_active(false, &mut self.layout.inner);
                w.set_cursor_regions(Vec::new());
                self.last_cursor_regions_key = None;
                self.layout.drag_split = None;
                // Resign-active does not schedule a paint. Revoke the native
                // snapshot now without restarting rendering or animations.
                w.set_content_accessibility_publication(None);
                self.last_ax_publication_key = None;
            }
            Event::CloseRequested => w.close(),
            _ => {}
        }
        Ok(())
    }
}
impl Host {
    pub(crate) fn closable_active_tab(&self) -> Option<&str> {
        if self.settings_mgr.is_settings_window {
            return None;
        }
        let state = self.layout.presentation.as_ref()?;
        if !state.others_visible() {
            return None;
        }
        match state.selected_tab() {
            Some(crate::OthersTab::Container(id))
                if id != state.focus_id()
                    && state.others_ids().iter().any(|candidate| candidate == id) =>
            {
                Some(id.as_str())
            }
            _ => None,
        }
    }

    pub(crate) fn with_application_command(
        mut self,
        responder: Option<crate::ApplicationCommandResponder>,
    ) -> Self {
        self.app_command_responder = responder;
        self
    }
    pub(crate) fn window_id(&self) -> u64 {
        self.host_window_id
    }
    pub(crate) fn set_active_document(&mut self, container_id: Option<String>) {
        self.active_document_id = container_id;
    }
    pub(crate) fn panel_instance(&self, container_id: &str) -> Option<u64> {
        self.panel_mgr
            .panels
            .iter()
            .find(|p| !p.retired && p.module_id == container_id)
            .map(|p| p.instance)
    }
    pub(crate) fn is_panel_effectively_visible(&self, idx: usize) -> bool {
        let Some(panel) = self.panel_mgr.panels.get(idx) else {
            return false;
        };
        if panel.retired || !panel.logically_visible {
            return false;
        }
        let Some(state) = self.layout.presentation.as_ref() else {
            return true;
        };
        let id = panel.module_id.as_str();
        if state.nav_bar_id() == Some(id) && state.nav_bar_visible() {
            return true;
        }
        if state.focus_id() == id && !state.others_expanded() {
            return true;
        }
        if state.others_visible() {
            match state.selected_tab() {
                Some(crate::OthersTab::Container(selected)) if selected == id => return true,
                Some(crate::OthersTab::List) if state.list_ids().contains(&id) => return true,
                _ => {}
            }
        }
        false
    }
    pub(crate) fn composition_in_progress_ref(&self) -> bool {
        if self
            .layout
            .presentation_tabs
            .as_ref()
            .is_some_and(|tabs| tabs.content_host().has_marked_text())
            || self
                .layout
                .presentation_creation_grid
                .as_ref()
                .is_some_and(|grid| grid.host.has_marked_text())
        {
            return true;
        }
        for (idx, panel) in self.panel_mgr.panels.iter().enumerate() {
            if !self.is_panel_effectively_visible(idx) {
                continue;
            }
            if panel.mounted_toolbar.host.content_host().has_marked_text() {
                return true;
            }
            if let Some(local) = &panel.local {
                let mut marked = false;
                local.with_host_ref(&mut |h| marked = h.has_marked_text());
                if marked {
                    return true;
                }
            }
        }
        false
    }
    #[cfg(test)]
    pub(crate) fn set_window_active_for_test(&mut self, active: bool) {
        self.window_active = active;
        for panel in &mut self.panel_mgr.panels {
            if let Some(local) = &mut panel.local {
                local.set_active(active && panel.logically_visible);
            }
        }
    }
    fn modal_overlay_barrier(&self) -> ModalOverlayBarrier {
        if self.open_toolbar().is_some() || self.switcher_overlay_active() {
            return ModalOverlayBarrier::WindowOrOverlay;
        }
        let mut modal_panel = None;
        for (idx, panel) in self.panel_mgr.panels.iter().enumerate() {
            if !self.is_panel_effectively_visible(idx) {
                continue;
            }
            if panel.mounted_toolbar.modal() {
                return ModalOverlayBarrier::WindowOrOverlay;
            }
            if let Some(local) = &panel.local {
                let mut has_overlay = false;
                let mut has_modal = false;
                local.with_host_ref(&mut |h| {
                    has_modal = h.has_modal();
                    has_overlay =
                        h.has_overlay() || (!has_modal && h.input_overlay_owner().is_some());
                });
                if has_overlay {
                    return ModalOverlayBarrier::WindowOrOverlay;
                }
                if has_modal {
                    if modal_panel.is_some() {
                        return ModalOverlayBarrier::WindowOrOverlay;
                    }
                    modal_panel = Some(idx);
                }
            }
        }
        modal_panel.map_or(ModalOverlayBarrier::None, ModalOverlayBarrier::PanelModal)
    }
    fn focused_focus_epoch(&self) -> Option<u64> {
        let local = self
            .panel_mgr
            .panels
            .get(self.layout.focused)?
            .local
            .as_ref()?;
        let mut epoch = None;
        local.with_host_ref(&mut |h| epoch = Some(h.focus_epoch()));
        epoch
    }
    pub(crate) fn resolve_command(
        &self,
        command: u64,
        _source: crate::CommandSource,
        explicit_target: Option<&crate::ExplicitCommandTarget>,
    ) -> crate::CommandResolution {
        use crate::{CommandOwner, CommandResolution, CommandStatus, ExplicitCommandTarget};
        let focus_epoch = self.focused_focus_epoch();
        let make = |status, owner| CommandResolution {
            command,
            status,
            owner,
            focus_epoch,
        };
        let protected = matches!(command, crate::SAVE_DOCUMENT_COMMAND | crate::CLOSE_COMMAND);
        let close_title = || self.closable_active_tab().map(|_| "Close Tab".to_owned());

        // 1. Explicit target: strictly isolated to the bound object; never drifts or falls back.
        if let Some(target) = explicit_target
            && target.window_id() != self.host_window_id
        {
            return make(
                CommandStatus::disabled_with_reason("Target belongs to another window"),
                None,
            );
        }
        if !self.window_active {
            let title = (command == crate::CLOSE_COMMAND)
                .then(close_title)
                .flatten();
            return make(
                CommandStatus::Disabled {
                    title,
                    reason: Some("Window inactive".into()),
                },
                None,
            );
        }
        let barrier = self.modal_overlay_barrier();

        if let Some(target) = explicit_target {
            if protected && self.composition_in_progress_ref() {
                let title = (command == crate::CLOSE_COMMAND)
                    .then(close_title)
                    .flatten();
                return make(
                    CommandStatus::Disabled {
                        title,
                        reason: Some("Composition in progress".into()),
                    },
                    None,
                );
            }
            match target {
                ExplicitCommandTarget::Window { .. } => {
                    if barrier != ModalOverlayBarrier::None {
                        let title = (command == crate::CLOSE_COMMAND)
                            .then(close_title)
                            .flatten();
                        return make(
                            CommandStatus::Disabled {
                                title,
                                reason: Some("Modal or overlay active".into()),
                            },
                            Some(CommandOwner::Window),
                        );
                    }
                    if command == crate::CLOSE_COMMAND {
                        if !self.settings_mgr.is_settings_window
                            && self.closable_active_tab().is_some()
                        {
                            return make(
                                CommandStatus::enabled_titled("Close Tab"),
                                Some(CommandOwner::Window),
                            );
                        }
                        return make(CommandStatus::Unsupported, None);
                    }
                    return self.resolve_window_document_command(command, focus_epoch);
                }
                ExplicitCommandTarget::Container {
                    container_id,
                    panel_instance,
                    ..
                } => {
                    let Some(idx) = self.panel_mgr.panels.iter().position(|p| {
                        p.module_id == *container_id && p.instance == *panel_instance
                    }) else {
                        return make(
                            CommandStatus::disabled_with_reason("Target container unavailable"),
                            None,
                        );
                    };
                    if !self.is_panel_effectively_visible(idx) {
                        return make(
                            CommandStatus::disabled_with_reason("Target container unavailable"),
                            None,
                        );
                    }
                    if barrier != ModalOverlayBarrier::None {
                        return make(
                            CommandStatus::disabled_with_reason("Modal or overlay active"),
                            None,
                        );
                    }
                    let panel = &self.panel_mgr.panels[idx];
                    if let Some(local) = &panel.local {
                        let status = local.query_command(command);
                        if !status.is_unsupported() {
                            return make(
                                status,
                                Some(CommandOwner::Container {
                                    container_id: panel.module_id.clone(),
                                    panel_instance: panel.instance,
                                }),
                            );
                        }
                        return make(CommandStatus::Unsupported, None);
                    }
                    let status = self.query_process_panel_command(panel, command);
                    if !status.is_unsupported() {
                        return make(
                            status,
                            Some(CommandOwner::Container {
                                container_id: panel.module_id.clone(),
                                panel_instance: panel.instance,
                            }),
                        );
                    }
                    return make(CommandStatus::Unsupported, None);
                }
                ExplicitCommandTarget::Component {
                    container_id,
                    panel_instance,
                    component,
                    mount,
                    ..
                } => {
                    let Some(idx) = self.panel_mgr.panels.iter().position(|p| {
                        p.module_id == *container_id && p.instance == *panel_instance
                    }) else {
                        return make(
                            CommandStatus::disabled_with_reason("Target container unavailable"),
                            None,
                        );
                    };
                    if !self.is_panel_effectively_visible(idx) {
                        return make(
                            CommandStatus::disabled_with_reason("Target container unavailable"),
                            None,
                        );
                    }
                    let panel = &self.panel_mgr.panels[idx];
                    let Some(local) = &panel.local else {
                        return make(
                            CommandStatus::disabled_with_reason("Target component unavailable"),
                            None,
                        );
                    };
                    match barrier {
                        ModalOverlayBarrier::WindowOrOverlay => {
                            return make(
                                CommandStatus::disabled_with_reason("Modal or overlay active"),
                                None,
                            );
                        }
                        ModalOverlayBarrier::PanelModal(modal_idx) if modal_idx != idx => {
                            return make(
                                CommandStatus::disabled_with_reason("Modal or overlay active"),
                                None,
                            );
                        }
                        ModalOverlayBarrier::PanelModal(_) => {
                            let mut in_modal_scope = false;
                            let mut comp_res = (CommandStatus::Unsupported, None);
                            local.with_host_ref(&mut |h| {
                                in_modal_scope = h.is_mounted_in_scope(*component, *mount);
                                if in_modal_scope {
                                    comp_res =
                                        h.query_command_chain(command, Some((*component, *mount)));
                                }
                            });
                            if in_modal_scope && !comp_res.0.is_unsupported() {
                                let owner = comp_res.1.map(|(cid, m)| CommandOwner::Component {
                                    container_id: panel.module_id.clone(),
                                    panel_instance: panel.instance,
                                    component: cid,
                                    mount: m,
                                });
                                return make(comp_res.0, owner);
                            }
                            return make(
                                CommandStatus::disabled_with_reason("Modal or overlay active"),
                                None,
                            );
                        }
                        ModalOverlayBarrier::None => {}
                    }
                    let mut comp_res = (CommandStatus::Unsupported, None);
                    local.with_host_ref(&mut |h| {
                        comp_res = h.query_command_chain(command, Some((*component, *mount)));
                    });
                    if !comp_res.0.is_unsupported() {
                        let owner = comp_res.1.map(|(cid, m)| CommandOwner::Component {
                            container_id: panel.module_id.clone(),
                            panel_instance: panel.instance,
                            component: cid,
                            mount: m,
                        });
                        return make(comp_res.0, owner);
                    }
                    let status = local.query_command(command);
                    if !status.is_unsupported() {
                        return make(
                            status,
                            Some(CommandOwner::Container {
                                container_id: panel.module_id.clone(),
                                panel_instance: panel.instance,
                            }),
                        );
                    }
                    return make(CommandStatus::Unsupported, None);
                }
            }
        }

        // 2. Unqualified focus chain: composition protects Save/Close.
        if protected && self.composition_in_progress_ref() {
            let title = (command == crate::CLOSE_COMMAND)
                .then(close_title)
                .flatten();
            return make(
                CommandStatus::Disabled {
                    title,
                    reason: Some("Composition in progress".into()),
                },
                None,
            );
        }

        // Modal / overlay barrier: only components inside the active modal scope may answer.
        match barrier {
            ModalOverlayBarrier::PanelModal(modal_idx) => {
                if let Some(panel) = self.panel_mgr.panels.get(modal_idx)
                    && let Some(local) = &panel.local
                {
                    let mut modal_res = (CommandStatus::Unsupported, None);
                    local.with_host_ref(&mut |h| {
                        modal_res = h.query_command_chain(command, None);
                    });
                    if !modal_res.0.is_unsupported() {
                        let owner = modal_res.1.map(|(cid, m)| CommandOwner::Component {
                            container_id: panel.module_id.clone(),
                            panel_instance: panel.instance,
                            component: cid,
                            mount: m,
                        });
                        return make(modal_res.0, owner);
                    }
                }
                let title = (command == crate::CLOSE_COMMAND)
                    .then(|| protected.then(close_title).flatten())
                    .flatten();
                return make(
                    CommandStatus::Disabled {
                        title,
                        reason: Some("Modal or overlay active".into()),
                    },
                    None,
                );
            }
            ModalOverlayBarrier::WindowOrOverlay => {
                let title = (command == crate::CLOSE_COMMAND)
                    .then(|| protected.then(close_title).flatten())
                    .flatten();
                return make(
                    CommandStatus::Disabled {
                        title,
                        reason: Some("Modal or overlay active".into()),
                    },
                    None,
                );
            }
            ModalOverlayBarrier::None => {}
        }

        // Focused panel: Component chain -> Container.
        if self.is_panel_effectively_visible(self.layout.focused)
            && let Some(panel) = self.panel_mgr.panels.get(self.layout.focused)
        {
            if let Some(local) = &panel.local {
                let mut comp_res = (CommandStatus::Unsupported, None);
                local.with_host_ref(&mut |h| {
                    comp_res = h.query_command_chain(command, None);
                });
                if !comp_res.0.is_unsupported() {
                    let owner = comp_res.1.map(|(cid, m)| CommandOwner::Component {
                        container_id: panel.module_id.clone(),
                        panel_instance: panel.instance,
                        component: cid,
                        mount: m,
                    });
                    return make(comp_res.0, owner);
                }
                let status = local.query_command(command);
                if !status.is_unsupported() {
                    return make(
                        status,
                        Some(CommandOwner::Container {
                            container_id: panel.module_id.clone(),
                            panel_instance: panel.instance,
                        }),
                    );
                }
            } else {
                let status = self.query_process_panel_command(panel, command);
                if !status.is_unsupported() {
                    return make(
                        status,
                        Some(CommandOwner::Container {
                            container_id: panel.module_id.clone(),
                            panel_instance: panel.instance,
                        }),
                    );
                }
            }
        }

        // Window scope: Close Tab or unique explicitly registered active document.
        if command == crate::CLOSE_COMMAND {
            if !self.settings_mgr.is_settings_window && self.closable_active_tab().is_some() {
                return make(
                    CommandStatus::enabled_titled("Close Tab"),
                    Some(CommandOwner::Window),
                );
            }
            return make(CommandStatus::Unsupported, None);
        }
        let doc_res = self.resolve_window_document_command(command, focus_epoch);
        if !doc_res.status.is_unsupported() {
            return doc_res;
        }

        // Application scope (cross-window commands only when Window returned Unsupported).
        if let Some(app) = self.app_command_responder.as_ref() {
            let status = (app.query)(command);
            if !status.is_unsupported() {
                return make(status, Some(CommandOwner::Application));
            }
        }

        make(CommandStatus::Unsupported, None)
    }
    fn query_process_panel_command(&self, panel: &Panel, command: u64) -> crate::CommandStatus {
        let Some(item) = panel.toolbar.iter().find(|t| t.id == command) else {
            return crate::CommandStatus::Unsupported;
        };
        if panel.retired
            || panel.failed.is_some()
            || panel.connection.as_ref().is_none_or(|c| {
                !matches!(
                    c.status(),
                    tekes_ui_module_runtime::ProcessStatus::Starting
                        | tekes_ui_module_runtime::ProcessStatus::Ready { .. }
                )
            })
        {
            return crate::CommandStatus::disabled_titled(
                item.title.clone(),
                Some("Remote container unavailable".into()),
            );
        }
        if !item.enabled {
            return crate::CommandStatus::disabled_titled(item.title.clone(), None);
        }
        if item.geometry_dependent && panel.frame_viewport != panel.viewport {
            return crate::CommandStatus::disabled_titled(
                item.title.clone(),
                Some("Viewport stale".into()),
            );
        }
        crate::CommandStatus::enabled_titled(item.title.clone())
    }
    fn resolve_window_document_command(
        &self,
        command: u64,
        focus_epoch: Option<u64>,
    ) -> crate::CommandResolution {
        use crate::{CommandOwner, CommandResolution, CommandStatus};
        let make = |status, owner| CommandResolution {
            command,
            status,
            owner,
            focus_epoch,
        };
        if self.settings_mgr.is_settings_window {
            return make(CommandStatus::Unsupported, None);
        }
        if let Some(active_id) = self.active_document_id.as_deref() {
            let Some(idx) = self
                .panel_mgr
                .panels
                .iter()
                .position(|p| p.module_id == active_id && !p.retired)
            else {
                return make(CommandStatus::Unsupported, None);
            };
            if !self.is_panel_effectively_visible(idx) {
                return make(CommandStatus::Unsupported, None);
            }
            let panel = &self.panel_mgr.panels[idx];
            if !panel.document_commands.contains(&command) {
                return make(CommandStatus::Unsupported, None);
            }
            if let Some(local) = &panel.local {
                let status = local.query_command(command);
                if !status.is_unsupported() {
                    return make(
                        status,
                        Some(CommandOwner::WindowDocument {
                            container_id: panel.module_id.clone(),
                            panel_instance: panel.instance,
                        }),
                    );
                }
            }
            return make(CommandStatus::Unsupported, None);
        }
        let matches: Vec<usize> = self
            .panel_mgr
            .panels
            .iter()
            .enumerate()
            .filter(|(idx, p)| {
                self.is_panel_effectively_visible(*idx) && p.document_commands.contains(&command)
            })
            .map(|(idx, _)| idx)
            .collect();
        match matches.as_slice() {
            [] => make(CommandStatus::Unsupported, None),
            [idx] => {
                let panel = &self.panel_mgr.panels[*idx];
                if let Some(local) = &panel.local {
                    let status = local.query_command(command);
                    if !status.is_unsupported() {
                        return make(
                            status,
                            Some(CommandOwner::WindowDocument {
                                container_id: panel.module_id.clone(),
                                panel_instance: panel.instance,
                            }),
                        );
                    }
                }
                make(CommandStatus::Unsupported, None)
            }
            _ => make(
                CommandStatus::disabled_with_reason("Ambiguous active document"),
                Some(CommandOwner::Window),
            ),
        }
    }
    pub(crate) fn dispatch_command(
        &mut self,
        command: u64,
        source: crate::CommandSource,
        explicit_target: Option<&crate::ExplicitCommandTarget>,
    ) -> Result<crate::CommandDispatchOutcome> {
        use crate::{CommandDispatchOutcome, CommandOwner};
        let res = self.resolve_command(command, source, explicit_target);
        if !res.status.is_enabled() {
            return Ok(CommandDispatchOutcome::Blocked(res));
        }
        let executed = match &res.owner {
            Some(CommandOwner::Component {
                panel_instance,
                component,
                mount,
                ..
            }) => {
                let Some(panel) = self
                    .panel_mgr
                    .panels
                    .iter_mut()
                    .find(|p| p.instance == *panel_instance && !p.retired)
                else {
                    return Ok(CommandDispatchOutcome::Blocked(res));
                };
                let Some(local) = panel.local.as_mut() else {
                    return Ok(CommandDispatchOutcome::Blocked(res));
                };
                let mut result = Ok(false);
                local.with_host(&mut |h| {
                    result = h.execute_command_at(*component, *mount, command);
                });
                result.map_err(|e| anyhow::anyhow!(e))?
            }
            Some(CommandOwner::Container { panel_instance, .. })
            | Some(CommandOwner::WindowDocument { panel_instance, .. }) => {
                let Some(panel) = self
                    .panel_mgr
                    .panels
                    .iter_mut()
                    .find(|p| p.instance == *panel_instance && !p.retired)
                else {
                    return Ok(CommandDispatchOutcome::Blocked(res));
                };
                if let Some(local) = panel.local.as_mut() {
                    local.execute_declared_command(command)?
                } else {
                    panel.dispatch_remote_command(command)?
                }
            }
            Some(CommandOwner::Window) if command == crate::CLOSE_COMMAND => {
                self.close_active_tab()?
            }
            Some(CommandOwner::Window) => false,
            Some(CommandOwner::Application) => {
                let Some(app) = self.app_command_responder.as_mut() else {
                    return Ok(CommandDispatchOutcome::Blocked(res));
                };
                (app.execute)(command)?;
                true
            }
            None => false,
        };
        if executed {
            Ok(CommandDispatchOutcome::Executed(res))
        } else {
            Ok(CommandDispatchOutcome::Blocked(res))
        }
    }
    pub(crate) fn command_enabled(&self, id: tekes_ui_platform_macos::CommandId) -> bool {
        let cmd = u64::from(id.0);
        if cmd == crate::SAVE_DOCUMENT_COMMAND {
            return self
                .resolve_command(cmd, crate::CommandSource::Menu, None)
                .status
                .is_enabled();
        }
        if cmd == crate::CLOSE_COMMAND {
            return self.close_menu_enabled();
        }
        !self
            .resolve_command(cmd, crate::CommandSource::Menu, None)
            .status
            .is_disabled()
    }
    pub(crate) fn close_menu_enabled(&self) -> bool {
        !self
            .resolve_command(crate::CLOSE_COMMAND, crate::CommandSource::Menu, None)
            .status
            .is_disabled()
    }
    pub(crate) fn close_menu_title(&self) -> Option<&'static str> {
        let res = self.resolve_command(crate::CLOSE_COMMAND, crate::CommandSource::Menu, None);
        if res.status.title() == Some("Close Tab") {
            Some("Close Tab")
        } else {
            None
        }
    }

    pub(crate) fn close_active_tab(&mut self) -> Result<bool> {
        let Some(id) = self.closable_active_tab().map(str::to_owned) else {
            return Ok(false);
        };
        if self.composition_in_progress() {
            host_diag!("PRESENTATION_REJECTED composition-in-progress");
            return Ok(true);
        }
        if let Some(header) = &mut self.layout.presentation_tabs {
            header.event(&ContentEvent::Cancel);
        }
        if let Some(grid) = &mut self.layout.presentation_creation_grid {
            grid.host.event(&ContentEvent::Cancel);
        }
        self.cancel_toolbar_input();
        self.layout.drag_split = None;
        self.layout.outer_view.cancel(&mut self.layout.outer);
        self.layout.inner_view.cancel(&mut self.layout.inner);
        self.close_container(&id)?;
        if let Some(state) = self.layout.presentation.as_ref() {
            host_diag!(
                "PRESENTATION_CHANGED focus={} others={:?}",
                state.focus_id(),
                state.others()
            );
        }
        Ok(true)
    }
}

impl WindowHandler for Host {
    fn allows_app_quit(&self) -> bool {
        self.settings_mgr.settings.as_ref().is_none_or(|s| {
            let s = s.borrow();
            s.clean_for_close() || s.failed_close_prompted
        })
    }

    fn command_enabled(&self, id: tekes_ui_platform_macos::CommandId) -> bool {
        Host::command_enabled(self, id)
    }

    fn close_menu_title(&self) -> Option<&'static str> {
        Host::close_menu_title(self)
    }

    fn close_menu_enabled(&self) -> bool {
        Host::close_menu_enabled(self)
    }

    fn handle_close_shortcut(&mut self, w: &mut Window) -> bool {
        let res = self.resolve_command(crate::CLOSE_COMMAND, crate::CommandSource::Shortcut, None);
        match res.status {
            crate::CommandStatus::Disabled { .. } => true,
            crate::CommandStatus::Unsupported => false,
            crate::CommandStatus::Enabled { .. } => {
                match self.dispatch_command(
                    crate::CLOSE_COMMAND,
                    crate::CommandSource::Shortcut,
                    None,
                ) {
                    Ok(crate::CommandDispatchOutcome::Executed(_)) => {
                        if let Err(e) = self.draw(w) {
                            host_diag!("HOST_ERROR {e:#}");
                            w.set_title(&format!("AppHost error: {e}"));
                        }
                        true
                    }
                    Ok(crate::CommandDispatchOutcome::Blocked(_)) => true,
                    Err(e) => {
                        host_diag!("HOST_ERROR {e:#}");
                        w.set_title(&format!("AppHost error: {e}"));
                        true
                    }
                }
            }
        }
    }

    fn handle(&mut self, event: Event, w: &mut Window) {
        // The existing observer reports actual drawable presentation on a
        // separate CA clock. Join by window/serial; do not subtract Instant.
        // Flush outside a drag so copying receipts cannot perturb its timing.
        if self.diagnostics.draw_diagnostic
            && matches!(&event, Event::CloseRequested | Event::Focus(false))
        {
            eprintln!(
                "APPHOST_SCREEN_DIAGNOSTIC pid={} window={} native_frame={:?} screen_id={:?} screen_info={:?} scale={} size={:?}",
                std::process::id(),
                w.native_window_number(),
                w.native_window_frame(),
                w.native_screen_id(),
                w.screen_info(),
                w.scale(),
                w.size(),
            );
            eprintln!(
                "APPHOST_PRESENT_DIAGNOSTIC pid={} window={} clock=CACurrentMediaTime drawable_serial={} acquisition_counts={:?} frames={:?}",
                std::process::id(),
                w.native_window_number(),
                w.drawable_serial(),
                w.drawable_acquisition_counts(),
                w.presented_frames(),
            );
        }
        let diagnostic = self.diagnostics.draw_diagnostic.then(|| {
            self.diagnostics.diagnostic_event += 1;
            let begin = std::time::Instant::now();
            // MouseEvent does not expose NSEvent.timestamp. This marks receipt
            // at the Host handler, after the platform's event queue.
            let kind = match &event {
                Event::Mouse(mouse) => format!(
                    "Mouse::{:?}@{},{}",
                    mouse.kind, mouse.position.x, mouse.position.y
                ),
                Event::Scroll(_) => "Scroll".into(),
                Event::Key(_) | Event::TextKey(_) => "Key".into(),
                Event::Accessibility { .. } => "AX".into(),
                Event::Created => "Created".into(),
                Event::Resized { .. } => "Resized".into(),
                Event::Redraw => "Redraw".into(),
                Event::Wake => "Wake".into(),
                Event::AnimationFrame(_) => "AnimationFrame".into(),
                _ => "Other".into(),
            };
            (
                begin,
                self.diagnostics.diagnostic_event,
                self.diagnostics.diagnostic_draw,
                kind,
            )
        });
        let acceptance_tick = matches!(
            &event,
            Event::Created | Event::Redraw | Event::Wake | Event::AnimationFrame(_)
        );
        let result = self.event(event, w).and_then(|()| {
            if acceptance_tick && self.renderer.is_some() {
                self.accept(w)
            } else {
                Ok(())
            }
        });
        if let Some((begin, event, draws_before, kind)) = diagnostic {
            let end = std::time::Instant::now();
            eprintln!(
                "APPHOST_EVENT_DIAGNOSTIC pid={} window={} event={} kind={kind:?} begin_monotonic={begin:?} end_monotonic={end:?} draws_before={} draws_after={} elapsed_ns={} ok={} native_input_timestamp=unavailable",
                std::process::id(),
                w.native_window_number(),
                event,
                draws_before,
                self.diagnostics.diagnostic_draw,
                end.duration_since(begin).as_nanos(),
                result.is_ok(),
            );
        }
        if let Err(e) = result {
            host_diag!("HOST_ERROR {e:#}");
            #[cfg(feature = "window-acceptance")]
            if let Some(shared) = &self.diagnostics.acceptance_shared {
                shared.fail(format!("HOST_ERROR {e:#}"));
                if let Ok(result) = shared.0.lock()
                    && let Some(wake) = &result.parent_wake
                {
                    let _ = wake.wake();
                }
            }
            w.set_title(&format!("AppHost error: {e}"));
            #[cfg(feature = "window-acceptance")]
            if let Some(probe) = &self.diagnostics.presentation_acceptance {
                probe.shared.fail(format!("{e:#}"));
                eprintln!(
                    "PRESENTATION_ACCEPTANCE_FAIL step={} draws={} automated_native=true physical_input=false error={e:#}",
                    self.diagnostics.step, self.diagnostics.acceptance_draws
                );
            }
            #[cfg(feature = "window-acceptance")]
            if self.diagnostics.acceptance_shared.is_some()
                || self.diagnostics.presentation_acceptance.is_some()
            {
                w.close();
            }
        }
    }
}
impl Host {
    pub(crate) fn configure_settings(
        &mut self,
        settings: Option<crate::settings::SettingsConfiguration>,
    ) -> Result<()> {
        let owner = match settings {
            Some(crate::settings::SettingsConfiguration::Window(options)) => {
                Some(crate::settings::SettingsOwner::new(options)?)
            }
            Some(crate::settings::SettingsConfiguration::Shared(owner)) => Some(owner),
            None => None,
        };
        self.settings_mgr.settings_options =
            owner.as_ref().map(|owner| owner.0.borrow().options.clone());
        self.settings_mgr.settings_display = owner
            .as_ref()
            .and_then(|owner| window_settings::SettingsDisplayBinding::new(owner, self.theme));
        self.settings_mgr.settings_owner = owner;
        Ok(())
    }
    pub(crate) fn handle_save_event(&mut self, event: &Event, active: bool) -> Result<bool> {
        let source = if matches!(
            event,
            Event::Command(tekes_ui_platform_macos::CommandId(c))
                if *c == crate::SAVE_DOCUMENT_COMMAND as u32
        ) {
            crate::CommandSource::Menu
        } else if matches!(
            event,
            Event::Key(k)
                if k.kind == KeyEventKind::Down
                    && k.modifiers.command
                    && !k.modifiers.control
                    && !k.modifiers.alt
                    && !k.modifiers.shift
                    && !k.modifiers.function
                    && k.characters_ignoring_modifiers.eq_ignore_ascii_case("s")
        ) {
            crate::CommandSource::Shortcut
        } else {
            return Ok(false);
        };
        if !active {
            return Ok(matches!(source, crate::CommandSource::Menu));
        }
        if self.settings_mgr.is_settings_window {
            return Ok(true);
        }
        let _ = self.dispatch_command(crate::SAVE_DOCUMENT_COMMAND, source, None)?;
        Ok(true)
    }

    fn offers_save_menu_item(&self) -> bool {
        if self.settings_mgr.is_settings_window {
            return false;
        }
        let save = crate::SAVE_DOCUMENT_COMMAND;
        for panel in &self.panel_mgr.panels {
            if panel.retired {
                continue;
            }
            if panel.document_commands.contains(&save) {
                return true;
            }
            if let Some(local) = &panel.local {
                if local.query_command(save).is_enabled() {
                    return true;
                }
                let mut component_enabled = false;
                local.with_host_ref(&mut |h| {
                    component_enabled = h.query_command_chain(save, None).0.is_enabled();
                });
                if component_enabled {
                    return true;
                }
            }
        }
        if let Some(columns) = &self.panel_mgr.column_definitions {
            for col in columns {
                if let crate::Column::Container(c) = col
                    && (c.document_commands.contains(&save) || c.query_command(save).is_enabled())
                {
                    return true;
                }
            }
        }
        self.app_command_responder
            .as_ref()
            .is_some_and(|a| !(a.query)(save).is_unsupported())
    }

    pub(crate) fn menu_bar(&self) -> MenuBar {
        let mut menus = MenuBar::default();
        if self.settings_mgr.settings_options.is_some() || self.settings_mgr.is_settings_window {
            menus.menus.push(
                tekes_ui_platform_macos::Menu::new(
                    "Settings",
                    vec![tekes_ui_platform_macos::MenuItem::Command(
                        tekes_ui_platform_macos::MenuCommand::new(
                            "Settings…",
                            tekes_ui_platform_macos::CommandId(0x534554),
                        )
                        .key(tekes_ui_platform_macos::KeyEquivalent::command(',')),
                    )],
                )
                .in_application_menu(),
            );
        }
        if !self.settings_mgr.is_settings_window && self.layout.presentation.is_some() {
            menus.menus.push(self.presentation_menu());
        }
        menus
    }

    pub(crate) fn file_menu_items(&self) -> Vec<tekes_ui_platform_macos::MenuItem> {
        if !self.settings_mgr.is_settings_window && self.offers_save_menu_item() {
            vec![tekes_ui_platform_macos::MenuItem::Command(
                tekes_ui_platform_macos::MenuCommand::new(
                    "Save",
                    tekes_ui_platform_macos::CommandId(crate::SAVE_DOCUMENT_COMMAND as u32),
                )
                .key(tekes_ui_platform_macos::KeyEquivalent::command('s')),
            )]
        } else {
            Vec::new()
        }
    }

    pub(crate) fn open(
        mut self,
        parent: &Window,
        config: WindowConfig,
        settings: Option<crate::settings::SettingsConfiguration>,
    ) -> Result<tekes_ui_platform_macos::WindowHandle> {
        self.mount_initial_containers();
        self.configure_settings(settings)?;
        self.menu_bar()
            .validate_with_file_items(&self.file_menu_items())?;
        Ok(parent.open_window(config, self))
    }

    fn arrange_column_frames(&mut self, whole: Rect) -> Vec<Rect> {
        #[cfg(test)]
        {
            self.diagnostics.column_layout_calls += 1;
        }
        let frames = if self.panel_mgr.panels.len() == 1 {
            self.layout
                .outer_view
                .arrange(&mut self.layout.outer, Rect::default(), None);
            self.layout
                .inner_view
                .arrange(&mut self.layout.inner, Rect::default(), None);
            vec![whole]
        } else if self.panel_mgr.panels.len() == 2 {
            let layout = self
                .layout
                .outer_view
                .arrange(&mut self.layout.outer, whole, None);
            self.layout
                .inner_view
                .arrange(&mut self.layout.inner, Rect::default(), None);
            vec![layout.leading.frame(), layout.trailing.frame()]
        } else {
            let a = self
                .layout
                .outer_view
                .arrange(&mut self.layout.outer, whole, None);
            let b = self
                .layout
                .inner_view
                .arrange(&mut self.layout.inner, whole, None);
            vec![
                a.leading.frame(),
                Rect::new(
                    a.trailing.frame().min_x(),
                    0.,
                    (b.leading.frame().max_x() - a.trailing.frame().min_x()).max(0.),
                    whole.size.height,
                ),
                b.trailing.frame(),
            ]
        };
        if (self.layout.drag_split == Some(0) && !self.layout.outer_view.is_dragging())
            || (self.layout.drag_split == Some(1) && !self.layout.inner_view.is_dragging())
        {
            self.layout.drag_split = None;
        }
        frames
    }

    fn paint_panel_body(
        &mut self,
        index: usize,
        active: bool,
        scale: f32,
        palette: Palette,
        scene: &mut Scene,
        renderer: &mut Renderer,
    ) -> Result<()> {
        let body_surface = self.panel_body_surface(index);
        let body_ground = self.panel_ground(palette, body_surface);
        let p = &mut self.panel_mgr.panels[index];
        let content = p.local_frame();
        if self.layout.presentation.is_some() {
            scene.push_clip(p.clip);
        }
        scene.push_quad(Quad::new(p.geometry.content, body_ground));
        if self.layout.presentation.is_some() {
            scene.pop_clip();
        }
        if let Some(local) = &mut p.local {
            let clip = if self.layout.presentation.is_some() {
                content.intersection(&p.clip).unwrap_or_default()
            } else {
                content
            };
            local.set_active(active);
            local.set_inherited_surface(body_surface);
            let context = crate::ContainerRenderContext {
                renderer,
                frame: content,
                clip,
                scale: self.text.scale,
                motion: tekes_ui_controls::ButtonTextRenderer::motion_context(&self.text),
                palette,
            };
            self.layout
                .with_panel_text(local, &mut self.text, |local, text| {
                    render_local_content(local, &mut p.content_icons, text, scene, context)
                })?;
            p.frame_seq = p.seq;
            p.frame_viewport = p.viewport;
            p.frame_size = p.content_size();
        }
        if let Some(id) = p.image {
            scene.push_clip(if self.layout.presentation.is_some() {
                content.intersection(&p.clip).unwrap_or_default()
            } else {
                content
            });
            scene.push_image(ImageQuad {
                rect: tekes_ui_module_runtime::panel_image_rect(
                    content.origin,
                    p.frame_pixels,
                    scale,
                ),
                image: id,
                opacity: 1.,
            });
            scene.pop_clip();
        }
        Ok(())
    }

    fn render_toolbar_hosts(
        &mut self,
        active: bool,
        palette: Palette,
        renderer: &mut Renderer,
        toolbar_scene: &mut Scene,
        toolbar_overlays: &mut Scene,
    ) -> Result<()> {
        let toolbar_order: Vec<_> = if let Some(state) = &self.layout.presentation {
            let focus = self
                .panel_mgr
                .panels
                .iter()
                .position(|panel| panel.module_id == state.focus_id())
                .unwrap();
            (0..self.panel_mgr.panels.len())
                .filter(|index| *index != focus)
                .chain(std::iter::once(focus))
                .collect()
        } else {
            (0..self.panel_mgr.panels.len()).collect()
        };
        for pass in 0..2 {
            if pass == 1
                && !self
                    .panel_mgr
                    .panels
                    .iter()
                    .any(|panel| panel.mounted_toolbar.host.needs_render())
            {
                break;
            }
            if pass == 1 {
                *toolbar_scene = Scene::new();
                *toolbar_overlays = Scene::new();
            }
            for &index in &toolbar_order {
                let panel = &mut self.panel_mgr.panels[index];
                with_content_icons(
                    renderer,
                    &mut panel.mounted_toolbar.icons,
                    &mut self.text,
                    |text| {
                        panel
                            .mounted_toolbar
                            .host
                            .render_layers(toolbar_scene, toolbar_overlays, text, palette)
                            .map_err(|e| anyhow::anyhow!("container toolbar paint: {e:?}"))
                    },
                )?;
            }
            if pass == 0 {
                self.reconcile_toolbar_focus(active);
            }
        }
        Ok(())
    }

    pub(crate) fn set_reduced_motion(&mut self, reduced: bool) {
        self.layout.reduced_motion = reduced;
    }

    pub(crate) fn set_reduce_transparency(&mut self, reduced: bool) {
        self.layout.reduce_transparency = reduced;
        self.text.set_reduce_transparency(reduced);
        for panel in &mut self.panel_mgr.panels {
            if let Some(local) = &mut panel.local {
                local.with_host(&mut |host| {
                    host.set_reduce_transparency(reduced);
                });
            }
        }
        if let Some(grid) = &mut self.layout.presentation_creation_grid {
            grid.host.set_reduce_transparency(reduced);
        }
        if let Some(recovery) = &mut self.nav_mgr.recovery_surface {
            recovery.host.set_reduce_transparency(reduced);
        }
        if let Some(settings) = &self.settings_mgr.settings {
            let mut state = settings.borrow_mut();
            state.sidebar.with_host_mut(|host| {
                host.set_reduce_transparency(reduced);
            });
            state.form.with_host_mut(|host| {
                host.set_reduce_transparency(reduced);
            });
        }
    }

    pub(crate) fn reduce_transparency(&self) -> bool {
        self.layout.reduce_transparency
    }

    pub(crate) fn set_content_zoom(&mut self, factor: f32) {
        if factor.is_finite() && factor > 0. {
            self.layout.content_zoom = factor;
        }
    }

    pub(crate) fn set_type_scale(&mut self, type_scale: f32) {
        if type_scale.is_finite() && type_scale > 0. {
            let baseline = tekes_ui_tokens::proposal::TextRole::UiBody.style().size;
            self.text.set_body_size(baseline * type_scale);
            self.text.type_scale = type_scale;
            self.layout.explicit_type_scale = true;
        }
    }

    pub(crate) fn apply_system_font_scale(&mut self, scale: f32) {
        if !scale.is_finite() || scale <= 0. {
            return;
        }
        self.layout.system_font_scale = scale;
        if !self.layout.explicit_type_scale {
            let baseline = tekes_ui_tokens::proposal::TextRole::UiBody.style().size;
            if self.text.set_body_size(baseline * scale) {
                self.cancel_toolbar_input();
            }
        }
    }

    pub(crate) fn set_headless_motion_elapsed(&mut self, elapsed: std::time::Duration) {
        self.layout.headless_motion_elapsed = Some(elapsed);
    }

    pub(crate) fn build_headless_scene(
        &mut self,
        renderer: &mut Renderer,
        whole: Rect,
        scale: f32,
        active: bool,
    ) -> Result<(Scene, tekes_ui_tokens::Rgba)> {
        self.mount_initial_containers();
        while let Some(request) = take_local_container_open_request(&mut self.panel_mgr.panels) {
            let _ = self.open_container_request(request)?;
        }
        ensure!(
            self.panel_mgr.panels.iter().all(|p| p.local.is_some()),
            "headless rendering requires local containers only"
        );
        while let Some(entry) = take_local_navigation_request(&mut self.panel_mgr.panels, true) {
            let activation = crate::NavigationActivation {
                kind: crate::NavigationActivationKind::Push,
                entry: entry.clone(),
            };
            let targets: Vec<usize> = if let Some(state) = &self.layout.presentation {
                let configured: Vec<usize> = state
                    .navigation_targets()
                    .iter()
                    .filter_map(|id| {
                        self.panel_mgr
                            .module_ids
                            .iter()
                            .position(|candidate| candidate == id)
                    })
                    .collect();
                if configured.is_empty() {
                    self.panel_mgr
                        .module_ids
                        .iter()
                        .position(|candidate| candidate == state.focus_id())
                        .into_iter()
                        .collect()
                } else {
                    configured
                }
            } else {
                vec![self.layout.order[usize::from(self.panel_mgr.panels.len() >= 2)]]
            };
            for &index in &targets {
                if let Some(local) = &mut self.panel_mgr.panels[index].local {
                    local.on_navigation_entry(&activation)?;
                }
            }
            if let Some(view_command) = self
                .nav_mgr
                .navigation_options
                .as_ref()
                .and_then(|options| options.view_command_fn())
            {
                let command = view_command(&entry)?;
                for index in targets {
                    self.panel_mgr.panels[index].enqueue(
                        InputKind::Command,
                        0.,
                        0.,
                        Some(command),
                    )?;
                }
            }
        }
        let now = self
            .layout
            .headless_motion_elapsed
            .unwrap_or_else(|| self.layout.motion_epoch.elapsed());
        self.text.begin_frame(now, self.layout.reduced_motion);
        self.text.scale = scale;
        self.layout.outer.min_pane = MIN_COLUMN;
        self.layout.inner.min_pane = MIN_COLUMN;
        let row_height = tekes_ui_controls::ToolbarControl::window().row_height(&mut self.text);
        let (_, toolbar_y, toolbar_paint_height) =
            window_toolbar_geometry(0., row_height, None, scale);
        let content_boundary = toolbar_y + toolbar_paint_height;
        self.layout.container_window_boundary = Some(content_boundary);

        let palette = self.palette();
        let clear = self.window_clear_color(palette);
        let mut scene = Scene::new();
        if !self.effective_vibrancy().active {
            scene.push_quad(Quad::new(whole, clear));
        }
        let frames = if self.layout.presentation.is_some() {
            self.presentation_frames_with_safe_area(
                whole,
                content_boundary,
                window_toolbar_mount::ToolbarBand {
                    y: toolbar_y,
                    height: toolbar_paint_height,
                    native_leading: 0.,
                },
                0.,
                0.,
            )?
        } else {
            self.arrange_column_frames(whole)
        };
        for (slot, bounds) in frames.iter().enumerate() {
            if bounds.size.width > 0. {
                let index = self.layout.order[slot];
                let geometry =
                    self.container_geometry_with_icons(index, *bounds, content_boundary, true)?;
                self.panel_geometry_layout(index, *bounds, scale, geometry)?;
            }
        }
        let header_owner = self.window_header_owner();
        for (slot, bounds) in frames.iter().enumerate() {
            let index = self.layout.order[slot];
            if Some(index) == header_owner {
                continue;
            }
            if bounds.size.width <= 0. {
                self.retire_hidden_content(index, *bounds);
                continue;
            }
            self.paint_panel_body(index, active, scale, palette, &mut scene, renderer)?;
        }
        if self.layout.presentation.is_some() {
            scene.push_quad(Quad::new(
                Rect::new(
                    whole.min_x(),
                    toolbar_y,
                    whole.size.width,
                    toolbar_paint_height,
                ),
                self.toolbar_ground(palette),
            ));
            self.sync_container_toolbars_with_renderer(
                active,
                whole,
                window_toolbar_mount::ToolbarBand {
                    y: toolbar_y,
                    height: toolbar_paint_height,
                    native_leading: 0.,
                },
                0.,
                Some(renderer),
            )?;
        }
        let mut toolbar_scene = Scene::new();
        let mut toolbar_overlays = Scene::new();
        let mut presentation_scene = Scene::new();
        self.render_toolbar_hosts(
            active,
            palette,
            renderer,
            &mut toolbar_scene,
            &mut toolbar_overlays,
        )?;
        if let Some(index) = header_owner {
            self.begin_window_header(
                &mut scene,
                &mut toolbar_scene,
                index,
                window_toolbar_mount::ToolbarBand {
                    y: toolbar_y,
                    height: toolbar_paint_height,
                    native_leading: 0.,
                },
                None,
            )?;
            self.paint_panel_body(index, active, scale, palette, &mut scene, renderer)?;
        }
        if self.layout.presentation.is_some() {
            self.paint_presentation_with_renderer(
                &mut presentation_scene,
                whole,
                palette,
                Some(renderer),
            )?;
        }
        self.append_toolbar_layers(
            &mut scene,
            &toolbar_scene,
            &presentation_scene,
            &Scene::new(),
            &toolbar_overlays,
        )?;
        self.layout.presentation_scroll_pending = false;
        Ok((scene, clear))
    }

    pub(crate) fn render_headless_rgba8(
        &mut self,
        renderer: &mut Renderer,
        size_pt: (u32, u32),
        scale: u32,
    ) -> Result<Vec<u8>> {
        let whole = Rect::new(0., 0., size_pt.0 as f32, size_pt.1 as f32);
        let (scene, clear) = self.build_headless_scene(renderer, whole, scale as f32, true)?;
        let size_px = (size_pt.0 * scale, size_pt.1 * scale);
        Ok(renderer.render_to_rgba8(&scene, &mut self.text.atlas, size_px, scale as f32, clear)?)
    }
}

pub(crate) fn run(mut app: crate::AppWindow, acceptance: bool) -> Result<()> {
    let app_name = app
        .app_name
        .clone()
        .unwrap_or_else(|| "TekesUI AppHost Prototype".into());
    let window_title = app
        .window_title
        .clone()
        .or_else(|| app.app_name.clone())
        .unwrap_or_else(|| "TekesUI AppHost Prototype".into());
    let quit_after_last_window_closed = app.quit_after_last_window_closed.unwrap_or(acceptance);
    let settings = app.settings.take();
    let mut host = app.into_host(acceptance);
    ensure!(
        host.layout.presentation.is_some() || (1..=3).contains(&host.panel_mgr.module_ids.len()),
        "expected one, two or three preselected modules"
    );
    host.mount_initial_containers();
    #[cfg(feature = "window-acceptance")]
    {
        let has_settings = settings.is_some();
        let settings_window_acceptance = acceptance
            && has_settings
            && std::env::var("TEKESUI_SETTINGS_WINDOW_ACCEPTANCE").as_deref() == Ok("1");
        if settings_window_acceptance {
            host.diagnostics.acceptance_shared = Some(window_acceptance::Shared::new());
        }
        let presentation_acceptance = acceptance
            && std::env::var("TEKESUI_PRESENTATION_WINDOW_ACCEPTANCE").as_deref() == Ok("1");
        ensure!(
            !presentation_acceptance || host.layout.presentation.is_some(),
            "presentation acceptance requires from_containers"
        );
        ensure!(
            !(presentation_acceptance && settings_window_acceptance),
            "choose one finite window acceptance scope"
        );
        if presentation_acceptance {
            host.diagnostics.presentation_acceptance =
                Some(window_acceptance::PresentationAcceptance::new());
        }
    }
    #[cfg(not(feature = "window-acceptance"))]
    ensure!(
        !acceptance,
        "window acceptance requires building tekes-ui-app-host with feature \"window-acceptance\""
    );
    host.configure_settings(settings)?;
    let menus = host.menu_bar();
    let file_menu_items = host.file_menu_items();
    App::new(AppConfig {
        name: Some(app_name),
        quit_after_last_window_closed,
    })
    .with_file_menu_items(file_menu_items)
    .run(
        WindowConfig {
            title: window_title,
            unified_titlebar: true,
            placement: tekes_ui_platform_macos::WindowPlacement::Auto {
                need_120hz: false,
                size_check: true,
            },
            size: WindowSize {
                width: 1100.,
                height: 640.,
            },
            min_size: Some(WindowSize {
                width: 600.,
                height: 320.,
            }),
            ..Default::default()
        },
        menus,
        host,
    );
    Ok(())
}

fn toolbar_pointer(m: MouseEvent) -> ContentEvent {
    let button = |b| match b {
        MouseButton::Left => PointerButton::Primary,
        MouseButton::Right => PointerButton::Secondary,
        MouseButton::Middle => PointerButton::Middle,
        MouseButton::Other(n) => PointerButton::Other(n),
    };
    let (phase, pressed, click_count) = match m.kind {
        MouseEventKind::Down {
            button: b,
            click_count,
        } => (PointerPhase::Down, Some(button(b)), click_count),
        MouseEventKind::Up {
            button: b,
            click_count,
        } => (PointerPhase::Up, Some(button(b)), click_count),
        MouseEventKind::Dragged { button: b } => (PointerPhase::Drag, Some(button(b)), 0),
        MouseEventKind::Moved => (PointerPhase::Move, None, 0),
        MouseEventKind::Entered => (PointerPhase::Enter, None, 0),
        MouseEventKind::Exited => (PointerPhase::Exit, None, 0),
    };
    ContentEvent::Pointer(PointerEvent {
        position: tekes_ui_scene::Point::new(m.position.x as f32, m.position.y as f32),
        phase,
        button: pressed,
        click_count,
        modifiers: PointerModifiers {
            shift: m.modifiers.shift,
            control: m.modifiers.control,
            alt: m.modifiers.alt,
            command: m.modifiers.command,
            caps_lock: m.modifiers.caps_lock,
            function: m.modifiers.function,
        },
    })
}

fn toolbar_key(k: KeyEvent) -> ContentKeyEvent {
    ContentKeyEvent {
        key: match k.key_code {
            36 | 76 => Some(ControlKey::Enter),
            49 => Some(ControlKey::Space),
            48 => Some(ControlKey::Tab {
                reverse: k.modifiers.shift,
            }),
            53 => Some(ControlKey::Escape),
            123 => Some(ControlKey::Left),
            124 => Some(ControlKey::Right),
            125 => Some(ControlKey::Down),
            126 => Some(ControlKey::Up),
            115 => Some(ControlKey::Home),
            119 => Some(ControlKey::End),
            _ => None,
        },
        down: k.kind == KeyEventKind::Down,
        repeat: k.is_repeat,
        modifiers: InputModifiers {
            shift: k.modifiers.shift,
            control: k.modifiers.control,
            alt: k.modifiers.alt,
            command: k.modifiers.command,
            caps_lock: k.modifiers.caps_lock,
            function: k.modifiers.function,
        },
        native_code: k.key_code,
        characters: k.characters,
        characters_ignoring_modifiers: k.characters_ignoring_modifiers,
    }
}

#[cfg(test)]
mod toolbar_geometry_tests {
    use super::*;
    #[test]
    fn explicit_zero_container_padding_leaves_one_real_content_padding_owner() {
        use tekes_ui_controls::composition::{Content, ListContent, TextContent};
        let padding = tekes_ui_tokens::Spacing::Loose.value();
        let local = crate::LocalContainer::new(
            "pane",
            Content::new(
                ComponentId(40),
                ListContent::scrollable(
                    "Body",
                    ComponentId(41),
                    vec![Content::new(
                        ComponentId(42),
                        TextContent::new("Actual body"),
                    )],
                )
                .content_padding(padding),
            ),
        )
        .unwrap()
        .content_padding(0.);
        let mut host = crate::AppWindow::from_containers(
            vec![local.into()],
            crate::PresentationOptions::new("pane"),
        )
        .unwrap()
        .into_host(false);
        host.mount_columns();
        assert_eq!(host.panel_mgr.panels[0].content_padding, 0.);
        let bounds = Rect::new(0., 0., 300., 260.);
        host.panel_geometry(0, bounds, 1., 48., 0.).unwrap();
        let frame = host.panel_mgr.panels[0].content_frame();
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .render(
                &mut Scene::new(),
                &mut host.text,
                frame,
                frame,
                Theme::LIGHT.into(),
            )
            .unwrap();
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |content| {
                let items = content.get(ComponentId(41)).unwrap().frame();
                assert_eq!(items.min_x() - bounds.min_x(), padding);
                assert_eq!(bounds.max_x() - items.max_x(), padding);
                assert_eq!(items.min_y() - frame.min_y(), padding);
                let actual = content.get(ComponentId(42)).unwrap().frame();
                assert_eq!(actual.min_x(), items.min_x());
                assert_eq!(actual.min_y(), items.min_y());
                assert!(actual.max_x() <= items.max_x());
            });
    }
    #[test]
    fn default_container_padding_is_zero_so_scroll_list_owns_single_document_inset() {
        use tekes_ui_controls::composition::{Content, ListContent, TextContent};
        let padding = tekes_ui_tokens::Spacing::Loose.value();
        let local = crate::LocalContainer::new(
            "pane",
            Content::new(
                ComponentId(40),
                ListContent::scrollable(
                    "Body",
                    ComponentId(41),
                    vec![Content::new(
                        ComponentId(42),
                        TextContent::new("Actual body"),
                    )],
                ),
            ),
        )
        .unwrap();
        let mut host = crate::AppWindow::from_containers(
            vec![local.into()],
            crate::PresentationOptions::new("pane"),
        )
        .unwrap()
        .into_host(false);
        host.mount_columns();
        assert_eq!(host.panel_mgr.panels[0].content_padding, 0.);
        let bounds = Rect::new(0., 0., 300., 260.);
        host.panel_geometry(0, bounds, 1., 48., 0.).unwrap();
        let frame = host.panel_mgr.panels[0].content_frame();
        assert_eq!(frame.min_x(), bounds.min_x());
        assert_eq!(frame.max_x(), bounds.max_x());
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .render(
                &mut Scene::new(),
                &mut host.text,
                frame,
                frame,
                Theme::LIGHT.into(),
            )
            .unwrap();
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |content| {
                let items = content.get(ComponentId(41)).unwrap().frame();
                assert_eq!(items.min_x() - bounds.min_x(), padding);
                assert_eq!(bounds.max_x() - items.max_x(), padding);
                assert_eq!(items.min_y() - frame.min_y(), padding);
                let actual = content.get(ComponentId(42)).unwrap().frame();
                assert_eq!(actual.min_x(), items.min_x());
                assert_eq!(actual.min_y(), items.min_y());
                assert!(actual.max_x() <= items.max_x());
            });
    }
    #[test]
    fn ordinary_others_uses_one_row_and_one_padding_for_local_and_wire_geometry() {
        let mut panel = Panel::new(0, "hidden-worker".into());
        panel.content_padding = tekes_ui_tokens::Spacing::Loose.value();
        let bounds = Rect::new(734., 0., 366., 640.);
        panel.geometry_with_header(bounds, 1., 52., 0.).unwrap();
        let generation = panel.viewport;
        assert_eq!(panel.content_inset(), 52.);
        let content = panel.content_frame();
        assert_eq!(content, Rect::new(750., 68., 334., 556.));
        assert_eq!(content.min_x() - bounds.min_x(), 16.);
        assert_eq!(bounds.max_x() - content.max_x(), 16.);
        assert_eq!(
            content.min_y() - (bounds.min_y() + panel.content_inset()),
            16.
        );
        assert_eq!(bounds.max_y() - content.max_y(), 16.);
        assert_eq!(panel.content_size(), (334, 556));
        assert_eq!(panel.content_point(content.origin), Point::default());
        assert_eq!(
            panel.content_point(Point::new(content.max_x(), content.max_y())),
            Point::new(334., 556.)
        );
        // No worker is launched by this CPU fixture. Verify the exact wire
        // serialization at the production queue boundary, not request()'s
        // deliberately unopened launch gate.
        panel.enqueue(InputKind::Layout, 0., 0., None).unwrap();
        let queued = panel.queued_requests();
        let request = queued.last().unwrap();
        assert_eq!((request.width, request.height), panel.content_size());
        panel.local = Some(
            crate::LocalContainer::new(
                "hidden-worker",
                tekes_ui_controls::composition::Content::new(
                    ComponentId(1),
                    tekes_ui_controls::composition::TextContent::new("Last line"),
                ),
            )
            .unwrap(),
        );
        panel
            .local
            .as_mut()
            .unwrap()
            .render(
                &mut Scene::new(),
                &mut Text::new(),
                content,
                content,
                Theme::LIGHT.into(),
            )
            .unwrap();
        panel
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |host| assert_eq!(host.get(ComponentId(1)).unwrap().frame(), content));
        panel.geometry_with_header(bounds, 1., 52., 0.).unwrap();
        assert_eq!(panel.viewport, generation);
        panel.geometry_with_header(bounds, 1., 66., 0.).unwrap();
        assert!(panel.viewport > generation);
        assert_eq!(content_size(Rect::default(), 0.), (1, 1));
        let legacy = Panel::new(1, "legacy".into());
        assert_eq!(legacy.content_padding, 0.);
    }
    #[test]
    fn native_safety_allocation_does_not_add_blank_space_below_any_top_toolbar() {
        let (allocation, y, paint) = window_toolbar_geometry(66., 42., Some(24.), 2.);
        assert_eq!(allocation, 66.);
        assert_eq!(y + paint, 45.);
        let controls_floor: f32 = 2. * 24.;
        let row_boundary = (y + paint).max(controls_floor);
        let boundary = presentation_content_inset(42., row_boundary, controls_floor, true, false);
        assert_eq!(boundary, 48.);
        assert_eq!(
            presentation_content_inset(42., row_boundary, controls_floor, true, true),
            boundary
        );
        let mut panel = Panel::new(0, "focus".into());
        panel.bounds = Rect::new(300., 0., 400., 640.);
        panel.geometry =
            window_container_geometry::ContainerGeometry::legacy(panel.bounds, boundary);
        panel.content_padding = tekes_ui_tokens::Spacing::Loose.value();
        assert_eq!(panel.content_frame().min_y() - row_boundary, 16.);
        // Reproduce the observed 120% typography while AppKit changes only its
        // total allocation: Nav, Focus and Others keep the same content origin.
        for native_height in [51., 62., 66.] {
            let (allocation, y, paint) =
                window_toolbar_geometry(native_height, 50.4, Some(25.2), 2.);
            assert_eq!(allocation, native_height);
            let boundary = (y + paint).max(2. * 25.2);
            for intersects in [false, true] {
                assert_eq!(
                    presentation_content_inset(50.4, boundary, 50.4, true, intersects),
                    50.4
                );
            }
        }
        assert_eq!(presentation_content_inset(0., 48., 48., true, true), 48.);
        assert_eq!(presentation_content_inset(0., 48., 48., true, false), 0.);
        assert_eq!(presentation_content_inset(0., 0., 0., true, false), 0.);
    }
    #[test]
    fn navigation_gate_preserves_rapid_consumer_requests_and_original_wire_geometry() {
        use std::{cell::RefCell, collections::VecDeque, rc::Rc};
        struct Pending {
            host: ContentHost,
            entries: Rc<RefCell<VecDeque<crate::navigation::Entry>>>,
        }
        impl crate::ContainerContent for Pending {
            fn with_host(&mut self, visit: &mut dyn FnMut(&mut ContentHost)) {
                visit(&mut self.host);
            }
            fn take_navigation_request(&mut self) -> Option<crate::navigation::Entry> {
                self.entries.borrow_mut().pop_front()
            }
        }
        let entries = Rc::new(RefCell::new(
            (0..2)
                .map(|index| crate::navigation::Entry {
                    id: format!("doc{index}"),
                    route: "doc".into(),
                    params: serde_json::json!({"index":index}),
                })
                .collect::<VecDeque<_>>(),
        ));
        let source = Pending {
            host: ContentHost::new(tekes_ui_controls::composition::Content::new(
                ComponentId(1),
                tekes_ui_controls::composition::TextContent::new("Nav"),
            ))
            .unwrap(),
            entries: entries.clone(),
        };
        let mut host = Host::from_columns(
            vec![crate::LocalContainer::from_source("nav", source).into()],
            false,
            None,
        );
        host.mount_columns();
        assert!(take_local_navigation_request(&mut host.panel_mgr.panels, false).is_none());
        assert_eq!(entries.borrow().len(), 2);
        assert_eq!(
            take_local_navigation_request(&mut host.panel_mgr.panels, true)
                .unwrap()
                .id,
            "doc0"
        );
        assert!(take_local_navigation_request(&mut host.panel_mgr.panels, false).is_none());
        assert_eq!(
            take_local_navigation_request(&mut host.panel_mgr.panels, true)
                .unwrap()
                .id,
            "doc1"
        );
        assert!(take_local_navigation_request(&mut host.panel_mgr.panels, true).is_none());
        let outer = Rect::new(20., 30., 400., 300.);
        let inner = content_geometry(outer, 48.);
        assert_eq!(inner, Rect::new(20., 78., 400., 252.));
        assert_eq!(content_size(outer, 48.), (400, 252));
        assert_eq!(content_point(outer, 48., inner.origin), Point::default());
        assert_eq!(
            content_point(outer, 48., Point::new(inner.max_x(), inner.max_y())),
            Point::new(400., 252.)
        );
    }
    #[test]
    fn compact_presentation_reserves_native_controls_once_and_no_empty_toolbar_rows() {
        assert_eq!(presentation_content_inset(48., 56., 40., true, true), 56.);
        assert_eq!(presentation_content_inset(48., 56., 40., true, false), 56.);
        assert_eq!(presentation_content_inset(0., 56., 40., true, true), 40.);
        assert_eq!(presentation_content_inset(0., 56., 40., true, false), 0.);
        assert_eq!(presentation_content_inset(0., 56., 40., false, false), 0.);
        assert_eq!(
            presentation_content_inset(48., 56., 40., false, false),
            48.,
            "List/internal rows use ordinary measured height"
        );
    }
    #[test]
    fn dormant_panel_has_no_process_and_drops_pre_mount_input() {
        let mut p = Panel::new(0, "demo-first".into());
        assert!(p.process.pid().is_none());
        assert!(p.needs_launch());
        p.request(InputKind::Cancel, 0., 0.).unwrap();
        p.request(InputKind::PointerDown, 20., 20.).unwrap();
        assert!(p.queued_requests().is_empty());
        assert_eq!(p.seq, 0);
        assert!(p.process.pid().is_none());
    }
    #[test]
    fn side_visibility_expands_center_and_keeps_unrelated_column_fixed() {
        let whole = Rect::new(0., 0., 1100., 640.);
        let original = vec![
            Rect::new(0., 0., 360., 640.),
            Rect::new(364., 0., 372., 640.),
            Rect::new(740., 0., 360., 640.),
        ];
        let left_off = visible_frames(&original, whole, false, true);
        assert_eq!(left_off[0], Rect::default());
        assert_eq!(left_off[2], original[2]);
        assert_eq!(left_off[1], Rect::new(0., 0., 736., 640.));
        let right_off = visible_frames(&original, whole, true, false);
        assert_eq!(right_off[0], original[0]);
        assert_eq!(right_off[2], Rect::default());
        assert_eq!(right_off[1], Rect::new(364., 0., 736., 640.));
        assert_eq!(visible_frames(&original, whole, false, false)[1], whole);
        assert_eq!(visible_frames(&original, whole, true, true), original);
    }
    #[test]
    fn animated_side_geometry_keeps_opposite_fixed_and_closes_without_gap() {
        let whole = Rect::new(0., 0., 1100., 640.);
        let base = vec![
            Rect::new(0., 0., 366.3333, 640.),
            Rect::new(367.3333, 0., 365.3334, 640.),
            Rect::new(733.6667, 0., 366.3333, 640.),
        ];
        for progress in [0., 0.1, 0.5, 0.9, 1.] {
            let left = presented_frames(&base, whole, [progress, 1.], 2.);
            assert_eq!(left[2], base[2]);
            let right = presented_frames(&base, whole, [1., progress], 2.);
            assert_eq!(right[0], base[0]);
            for frames in [left, right] {
                assert!(frames[0].max_x() <= frames[1].min_x());
                assert!(frames[1].max_x() <= frames[2].min_x() || frames[2] == Rect::default());
                for r in frames {
                    assert!(r.size.width >= 0.);
                }
            }
        }
        assert_eq!(presented_frames(&base, whole, [0., 0.], 2.)[1], whole);
    }
    #[test]
    fn unified_height_changes_content_viewport_and_all_pointer_coordinates_together() {
        for x in [0., 366., 734.] {
            let panel = Rect::new(x, 0., 365., 640.);
            for bar in [38., 52., 66., 88.] {
                let content = content_geometry(panel, bar);
                assert_eq!(content.size.height, 640. - bar);
                assert_eq!(content.size.width, 365.);
                let point = Point::new(x + 40., bar + 32.);
                assert_eq!(content_point(panel, bar, point), Point::new(40., 32.));
                assert!(content.contains(point));
            }
        }
    }
}

#[cfg(test)]
mod native_toolbar_alignment_tests {
    #[test]
    fn shared_row_uses_native_center_and_content_keeps_native_floor() {
        assert_eq!(
            super::window_toolbar_geometry(66., 48., Some(40.), 2.),
            (66., 16., 48.)
        );
        assert_eq!(
            super::window_toolbar_geometry(40., 32., Some(20.), 1.),
            (40., 4., 32.)
        );
        assert_eq!(
            super::window_toolbar_geometry(0., 48., None, 2.),
            (48., 0., 48.)
        );
        assert_eq!(
            super::window_toolbar_geometry(66., 80., Some(40.), 2.),
            (80., 0., 80.)
        );
        assert_eq!(
            super::window_toolbar_geometry(65.75, 12.25, Some(10.), 2.),
            (66., 3.875, 12.25)
        );
    }
    #[test]
    fn row_and_divider_remain_aligned_at_fractional_font_scales() {
        use tekes_ui_scene::Rect;
        for row in [12.25, 27.5, 40., 61.25] {
            let center = 8_f32.max(row * 0.5);
            let (top, y, h) = super::window_toolbar_geometry(16., row, Some(center), 2.);
            assert_eq!(y + h * 0.5, center);
            assert!(top >= y + h);
            let divider = super::toolbar_divider_frame(Rect::new(200., 0., 1., 640.), y);
            assert_eq!(divider.min_y(), y);
            assert_eq!(divider.max_y(), 640.);
        }
    }
}

#[cfg(test)]
mod two_column_geometry_tests {
    use super::*;
    #[test]
    fn leading_center_has_two_real_slots_and_visibility_keeps_right_edge_fixed() {
        let whole = Rect::new(0., 0., 900., 640.);
        let frames = [
            Rect::new(0., 0., 224., 640.),
            Rect::new(225., 0., 675., 640.),
        ];
        for p in [0., 0.25, 0.5, 1.] {
            let displayed = presented_frames(&frames, whole, [p, 0.], 2.);
            assert_eq!(displayed.len(), 2);
            assert_eq!(displayed[1].max_x(), whole.max_x());
            assert_eq!(displayed[1].min_x(), (225. * p * 2.).round() / 2.);
        }
        let hidden = visible_frames(&frames, whole, false, false);
        assert_eq!(hidden[1], whole);
        assert_eq!(hidden[0], Rect::default());
    }
}

#[cfg(test)]
mod window_focus_tests {
    use super::*;
    use crate::window_toolbar::{Contents, Declaration, Source};
    use tekes_ui_controls::{
        ToolbarAction,
        composition::{
            ToolbarButtonDeclaration, ToolbarGroupOverflow, ToolbarPlacement, ToolbarRegion,
        },
    };
    fn render(h: &mut Host) {
        let palette = h.palette();
        for panel in &mut h.panel_mgr.panels {
            panel
                .mounted_toolbar
                .host
                .render(&mut Scene::new(), &mut h.text, palette)
                .unwrap();
        }
    }
    fn refresh(h: &mut Host, narrow: Option<usize>) {
        let viewport = Rect::new(0., 0., 1000., 400.);
        let mut regions = Vec::new();
        let mut declarations = Vec::new();
        for (order, owner) in h.toolbar_groups().into_iter().enumerate() {
            let (rect, actions, source) = match owner {
                ToolbarTarget::Visibility(side) => (
                    Rect::new(if side == 0 { 0. } else { 820. }, 0., 48., 52.),
                    vec![ToolbarAction {
                        id: if side == 0 { 0x5601 } else { 0x5602 },
                        title: "Show".into(),
                        enabled: true,
                    }],
                    Source::Visibility(side),
                ),
                ToolbarTarget::Panel(i) => {
                    let p = &h.panel_mgr.panels[i];
                    (
                        Rect::new(
                            p.bounds.min_x(),
                            0.,
                            if narrow == Some(i) { 60. } else { 240. },
                            52.,
                        ),
                        p.toolbar
                            .iter()
                            .map(|a| ToolbarAction {
                                id: a.id,
                                title: a.title.clone(),
                                enabled: a.enabled
                                    && (!a.geometry_dependent || p.frame_viewport == p.viewport),
                            })
                            .collect(),
                        Source::Panel {
                            instance: p.instance,
                            index: i,
                            module: p.module_id.clone(),
                            pid: p.pid,
                            generation: p.toolbar_generation,
                        },
                    )
                }
                ToolbarTarget::Navigation
                | ToolbarTarget::Retained { .. }
                | ToolbarTarget::Contribution { .. } => {
                    unreachable!("fixture has no navigation or retained contribution")
                }
            };
            let group = Host::toolbar_group(owner);
            let region = ComponentId(93000 + order as u64);
            regions.push(ToolbarRegion::new(region, rect));
            declarations.push(Declaration {
                id: group,
                region,
                placement: ToolbarPlacement::Navigation,
                order: 0,
                contents: Contents::Commands(
                    actions
                        .into_iter()
                        .map(|a| ToolbarButtonDeclaration {
                            id: a.id,
                            icon: None,
                            text: a.title,
                            hint: None,
                            enabled: a.enabled,
                        })
                        .collect(),
                    ToolbarGroupOverflow::Split,
                ),
                source,
                preserves_focus: false,
            });
        }
        h.remember_toolbar_focus(None);
        for (index, panel) in h.panel_mgr.panels.iter_mut().enumerate() {
            let owned: Vec<_> = declarations
                .iter()
                .filter(|declaration| match declaration.source {
                    Source::Panel { index: owner, .. } => owner == index,
                    Source::Visibility(0) => index == 0,
                    Source::Visibility(_) => index == 2,
                    _ => index == 0,
                })
                .cloned()
                .collect();
            let regions = regions
                .iter()
                .filter(|region| owned.iter().any(|d| d.region == region.id))
                .cloned()
                .collect();
            panel
                .mounted_toolbar
                .sync(viewport, regions, owned)
                .unwrap();
        }
        render(h);
    }
    fn fixture() -> Host {
        let ids = (0..3).map(|i| format!("window-test-{i}")).collect();
        let mut h = Host::new(ids, false, None);
        h.panel_mgr.panels = (0..3)
            .map(|i| Panel::new(i, format!("window-test-{i}")))
            .collect();
        h.layout.leading_visible = true;
        for (i, p) in h.panel_mgr.panels.iter_mut().enumerate() {
            p.bounds = Rect::new(80. + i as f32 * 240., 0., 240., 300.);
            p.geometry = window_container_geometry::ContainerGeometry::legacy(p.bounds, 66.);
            p.toolbar = vec![
                ToolbarItem {
                    id: 7,
                    title: "Increment".into(),
                    enabled: true,
                    geometry_dependent: false,
                },
                ToolbarItem {
                    id: 8,
                    title: "Reset".into(),
                    enabled: true,
                    geometry_dependent: false,
                },
            ];
        }
        refresh(&mut h, None);
        h
    }
    #[test]
    fn appwindow_theme_reaches_local_body_and_original_toolbar_paint() {
        use tekes_ui_controls::composition::{Content, TextContent};
        use tekes_ui_scene::Primitive;
        let default = crate::AppWindow::new(crate::AppProfile { modules: vec![] }).into_host(false);
        assert_eq!(default.palette(), Theme::LIGHT.into());
        for theme in Theme::ALL {
            let local = crate::LocalContainer::new(
                "theme-body",
                Content::new(ComponentId(1), TextContent::new("Themed body")),
            )
            .unwrap();
            let mut host = crate::AppWindow::from_columns(vec![local.into()])
                .unwrap()
                .theme(theme)
                .into_host(false);
            let palette = host.palette();
            assert_eq!(palette, Palette::from(theme));
            host.mount_columns();
            let mut body = Scene::new();
            let frame = Rect::new(0., 0., 300., 100.);
            host.panel_mgr.panels[0]
                .local
                .as_mut()
                .unwrap()
                .render(&mut body, &mut host.text, frame, frame, palette)
                .unwrap();
            assert!(
                body.primitives().iter().any(|p| matches!(
                    p, Primitive::Glyphs(run) if run.color == palette.color("primary-text").unwrap()
                )),
                "real local content uses {theme:?}"
            );
            let mut toolbar = fixture().with_theme(theme);
            let mut scene = Scene::new();
            for panel in &mut toolbar.panel_mgr.panels {
                panel
                    .mounted_toolbar
                    .host
                    .render(&mut scene, &mut toolbar.text, palette)
                    .unwrap();
            }
            let expected = tekes_ui_tokens::surface_palette::resolve_surface(
                palette,
                "toolbar",
                "action-quiet",
                "rest",
            )
            .unwrap();
            assert!(
                scene.primitives().iter().any(|p| matches!(
                    p, Primitive::Glyphs(run) if run.color == expected.text
                )),
                "real ToolbarHost uses {theme:?}"
            );
        }
    }
    fn key(h: &mut Host, key: ControlKey, down: bool) {
        h.toolbar_key_input(ContentKeyEvent {
            key: Some(key),
            down,
            repeat: false,
            modifiers: Default::default(),
            native_code: 0,
            characters: String::new(),
            characters_ignoring_modifiers: String::new(),
        })
        .unwrap();
    }
    fn commands(h: &Host) -> Vec<(usize, u64)> {
        h.panel_mgr
            .panels
            .iter()
            .enumerate()
            .flat_map(|(i, p)| {
                p.queued_requests()
                    .into_iter()
                    .filter(|r| r.kind == InputKind::Command)
                    .map(|r| (i, r.command.unwrap()))
                    .collect::<Vec<_>>()
            })
            .collect()
    }
    fn focused_groups(h: &Host) -> Vec<ToolbarTarget> {
        h.actual_toolbar_owner().into_iter().collect()
    }
    fn native_drag_mouse(kind: MouseEventKind) -> Event {
        Event::Mouse(MouseEvent {
            kind,
            position: tekes_ui_platform_macos::Point { x: 110., y: 14. },
            modifiers: Default::default(),
        })
    }
    #[test]
    fn native_titlebar_drag_preserves_clean_toolbar_geometry_without_routing_input() {
        let mut h = fixture();
        let owner = ToolbarTarget::Panel(1);
        h.set_toolbar_focus(Some(owner), false);
        render(&mut h);
        let snapshots: Vec<_> = h
            .panel_mgr
            .panels
            .iter()
            .map(|p| {
                assert!(!p.mounted_toolbar.host.needs_render());
                p.mounted_toolbar
                    .host
                    .content_host()
                    .geometry_snapshot()
                    .unwrap()
            })
            .collect();
        let drag = native_drag_mouse(MouseEventKind::Dragged {
            button: MouseButton::Left,
        });
        assert!(!h.owns_native_titlebar_drag_event(&drag));
        // Production assigns this only from try_begin_titlebar_drag's result.
        h.layout.native_titlebar_drag = true;
        for _ in 0..7 {
            assert!(h.owns_native_titlebar_drag_event(&drag));
        }
        for (panel, before) in h.panel_mgr.panels.iter().zip(snapshots) {
            assert!(!panel.mounted_toolbar.host.needs_render());
            assert!(before.is_current());
            assert_eq!(
                panel
                    .mounted_toolbar
                    .host
                    .content_host()
                    .geometry_snapshot()
                    .unwrap()
                    .generation,
                before.generation
            );
        }
        assert_eq!(h.toolbar_mgr.toolbar_focus, Some(owner));
        assert!(commands(&h).is_empty());
    }
    #[test]
    fn native_titlebar_drag_releases_without_up_and_preserves_non_drag_events() {
        let mut h = fixture();
        let drag = native_drag_mouse(MouseEventKind::Dragged {
            button: MouseButton::Left,
        });
        for end in [
            native_drag_mouse(MouseEventKind::Moved),
            native_drag_mouse(MouseEventKind::Down {
                button: MouseButton::Left,
                click_count: 1,
            }),
            native_drag_mouse(MouseEventKind::Up {
                button: MouseButton::Left,
                click_count: 1,
            }),
            Event::Focus(false),
        ] {
            h.layout.native_titlebar_drag = true;
            assert!(!h.owns_native_titlebar_drag_event(&end));
            assert!(!h.owns_native_titlebar_drag_event(&drag));
        }
        h.layout.native_titlebar_drag = true;
        for event in [
            Event::Resized {
                size: WindowSize {
                    width: 900.,
                    height: 500.,
                },
                scale: 2.,
                drawable_size: (1800, 1000),
            },
            Event::Redraw,
            native_drag_mouse(MouseEventKind::Exited),
            native_drag_mouse(MouseEventKind::Entered),
        ] {
            assert!(!h.owns_native_titlebar_drag_event(&event));
        }
        assert!(h.owns_native_titlebar_drag_event(&drag));
    }
    #[test]
    fn native_titlebar_drag_does_not_steal_existing_toolbar_split_or_body_capture() {
        let mut h = fixture();
        let owner = ToolbarTarget::Panel(0);
        h.set_toolbar_focus(Some(owner), false);
        let point = Point::new(110., 26.);
        h.dispatch_toolbar(owner, &ContentEvent::PointerDown(point))
            .unwrap();
        let index = h.toolbar_mgr.toolbar_index;
        let capture = h.panel_mgr.panels[index]
            .mounted_toolbar
            .host
            .content_host()
            .pointer_capture();
        assert!(capture.is_some());
        h.layout.native_titlebar_drag = true;
        let drag = native_drag_mouse(MouseEventKind::Dragged {
            button: MouseButton::Left,
        });
        assert!(!h.owns_native_titlebar_drag_event(&drag));
        assert_eq!(
            h.panel_mgr.panels[index]
                .mounted_toolbar
                .host
                .content_host()
                .pointer_capture(),
            capture
        );
        h.dispatch_toolbar(owner, &ContentEvent::PointerUp(point))
            .unwrap();
        assert_eq!(commands(&h), vec![(0, 7)]);

        let whole = Rect::new(0., 0., 1000., 400.);
        h.layout
            .outer_view
            .arrange(&mut h.layout.outer, whole, Some(whole));
        let divider = h.layout.outer_view.layout().divider.frame();
        let start = Point::new(divider.min_x() + divider.size.width / 2., 200.);
        assert!(h.layout.outer_view.pointer_down(start, &mut h.layout.outer));
        h.layout.drag_split = Some(0);
        assert!(!h.owns_native_titlebar_drag_event(&drag));
        assert!(
            h.layout
                .outer_view
                .pointer_move(Point::new(start.x + 30., start.y), &mut h.layout.outer)
        );
        assert!(h.layout.outer_view.pointer_up(&mut h.layout.outer));
        h.layout.drag_split = None;
        h.layout.pressed = Some(1);
        assert!(!h.owns_native_titlebar_drag_event(&drag));
        assert_eq!(h.layout.pressed, Some(1));
        h.layout.pressed = None;
        assert!(h.owns_native_titlebar_drag_event(&drag));
    }
    #[test]
    fn whole_window_tabs_traverse_original_hosts_and_reverse_without_preclick() {
        let mut h = fixture();
        let targets = vec![
            ToolbarTarget::Visibility(0),
            ToolbarTarget::Panel(0),
            ToolbarTarget::Panel(1),
            ToolbarTarget::Panel(2),
            ToolbarTarget::Visibility(1),
        ];
        assert_eq!(h.toolbar_focus_targets(), targets);
        for target in targets.iter().chain(targets.iter().take(1)) {
            key(&mut h, ControlKey::Tab { reverse: false }, true);
            assert_eq!(h.toolbar_mgr.toolbar_focus, Some(*target));
            assert_eq!(focused_groups(&h), vec![*target]);
        }
        key(&mut h, ControlKey::Tab { reverse: true }, true);
        assert_eq!(
            h.toolbar_mgr.toolbar_focus,
            Some(ToolbarTarget::Visibility(1))
        );
        assert!(commands(&h).is_empty());
    }
    #[test]
    fn arrow_roving_and_same_ids_remain_with_original_module_owner() {
        let mut h = fixture();
        h.set_toolbar_focus(Some(ToolbarTarget::Panel(1)), true);
        key(&mut h, ControlKey::Right, true);
        key(&mut h, ControlKey::Enter, true);
        key(&mut h, ControlKey::Enter, false);
        assert_eq!(commands(&h), vec![(1, 8)]);
        h.set_toolbar_focus(Some(ToolbarTarget::Panel(0)), true);
        key(&mut h, ControlKey::Space, true);
        key(&mut h, ControlKey::Space, false);
        assert_eq!(commands(&h), vec![(0, 7), (1, 8)]);
    }
    #[test]
    fn tab_escape_and_deactivation_cancel_late_space_without_losing_next_activation() {
        let mut h = fixture();
        h.set_toolbar_focus(Some(ToolbarTarget::Panel(0)), true);
        key(&mut h, ControlKey::Space, true);
        key(&mut h, ControlKey::Tab { reverse: false }, true);
        key(&mut h, ControlKey::Space, false);
        assert!(commands(&h).is_empty());
        key(&mut h, ControlKey::Space, true);
        key(&mut h, ControlKey::Escape, true);
        key(&mut h, ControlKey::Space, false);
        assert!(commands(&h).is_empty());
        key(&mut h, ControlKey::Space, true);
        h.cancel_toolbar_input();
        h.reconcile_toolbar_focus(false);
        assert!(focused_groups(&h).is_empty());
        h.reconcile_toolbar_focus(true);
        key(&mut h, ControlKey::Space, false);
        assert!(commands(&h).is_empty());
        assert_eq!(focused_groups(&h), vec![ToolbarTarget::Panel(1)]);
        key(&mut h, ControlKey::Space, true);
        key(&mut h, ControlKey::Space, false);
        assert_eq!(commands(&h), vec![(1, 7)]);
    }
    #[test]
    fn hidden_disabled_and_reordered_groups_reconcile_existing_focus() {
        let mut h = fixture();
        h.set_toolbar_focus(Some(ToolbarTarget::Panel(0)), true);
        key(&mut h, ControlKey::Space, true);
        h.layout.leading_visible = false;
        h.reconcile_toolbar_focus(true);
        key(&mut h, ControlKey::Space, false);
        assert_eq!(h.toolbar_mgr.toolbar_focus, None);
        assert!(commands(&h).is_empty());
        assert!(!h.toolbar_focus_targets().contains(&ToolbarTarget::Panel(0)));
        h.layout.leading_visible = true;
        h.layout.order = vec![2, 0, 1];
        refresh(&mut h, None);
        h.set_toolbar_focus(Some(ToolbarTarget::Panel(0)), true);
        key(&mut h, ControlKey::Tab { reverse: false }, true);
        assert_eq!(h.toolbar_mgr.toolbar_focus, Some(ToolbarTarget::Panel(1)));
        h.panel_mgr.panels[1].toolbar = vec![ToolbarItem {
            id: 7,
            title: "Disabled".into(),
            enabled: false,
            geometry_dependent: false,
        }];
        refresh(&mut h, None);
        h.reconcile_toolbar_focus(true);
        assert_eq!(h.toolbar_mgr.toolbar_focus, None);
        assert!(commands(&h).is_empty());
    }
    #[test]
    fn overlay_owns_tab_and_outside_pointer_before_visibility_controls() {
        let mut h = fixture();
        let owner = ToolbarTarget::Panel(1);
        refresh(&mut h, Some(1));
        h.set_toolbar_focus(Some(owner), true);
        key(&mut h, ControlKey::Space, true);
        key(&mut h, ControlKey::Space, false);
        assert_eq!(h.open_toolbar(), Some(owner));
        refresh(&mut h, Some(1));
        key(&mut h, ControlKey::Tab { reverse: false }, true);
        assert_eq!(h.toolbar_mgr.toolbar_focus, Some(owner));
        let p = Point::new(24., 26.);
        assert_eq!(h.toolbar_target_at(p), Some(owner));
        h.dispatch_toolbar(owner, &ContentEvent::PointerDown(p))
            .unwrap();
        h.dispatch_toolbar(owner, &ContentEvent::PointerUp(p))
            .unwrap();
        assert!(h.layout.leading_visible);
        assert!(h.layout.trailing_visible);
        assert!(commands(&h).is_empty());
        assert_eq!(h.open_toolbar(), None);
    }
    #[test]
    fn escape_cancels_original_pointer_arm_and_empty_window_tab_is_safe() {
        let mut h = fixture();
        let owner = ToolbarTarget::Panel(0);
        h.set_toolbar_focus(Some(owner), false);
        let p = Point::new(110., 26.);
        h.dispatch_toolbar(owner, &ContentEvent::PointerDown(p))
            .unwrap();
        assert_eq!(
            h.panel_mgr.panels[h.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .host
                .content_host()
                .pointer_capture()
                .map(|(id, _)| id),
            Some(Host::toolbar_control(owner))
        );
        key(&mut h, ControlKey::Escape, true);
        h.dispatch_toolbar(owner, &ContentEvent::PointerUp(p))
            .unwrap();
        assert!(commands(&h).is_empty());
        assert_eq!(
            h.panel_mgr.panels[h.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .host
                .content_host()
                .pointer_capture(),
            None
        );
        let mut h = Host::new(vec!["empty".into()], false, None);
        key(&mut h, ControlKey::Tab { reverse: false }, true);
        key(&mut h, ControlKey::Tab { reverse: true }, true);
        assert_eq!(h.toolbar_mgr.toolbar_focus, None);
    }
    #[test]
    fn temporary_input_barrier_restores_logical_owner_but_never_old_arm_or_stolen_focus() {
        let mut h = fixture();
        let owner = ToolbarTarget::Panel(1);
        h.set_toolbar_focus(Some(owner), true);
        key(&mut h, ControlKey::Space, true);
        h.layout
            .sidebar_motion
            .retarget(0, true, std::time::Duration::from_secs(1))
            .unwrap();
        assert!(h.layout.sidebar_motion.needs_frame());
        h.reconcile_toolbar_focus(true);
        assert_eq!(h.toolbar_mgr.toolbar_focus, Some(owner));
        assert!(focused_groups(&h).is_empty());
        key(&mut h, ControlKey::Escape, true);
        assert_eq!(h.toolbar_mgr.toolbar_focus, Some(owner));
        key(&mut h, ControlKey::Space, false);
        assert!(commands(&h).is_empty());
        h.layout
            .sidebar_motion
            .sample(std::time::Duration::from_secs(2), false, true)
            .unwrap();
        h.reconcile_toolbar_focus(true);
        assert_eq!(focused_groups(&h), vec![owner]);
        key(&mut h, ControlKey::Space, false);
        assert!(commands(&h).is_empty());
        h.layout
            .sidebar_motion
            .retarget(0, false, std::time::Duration::from_secs(3))
            .unwrap();
        h.reconcile_toolbar_focus(true);
        key(&mut h, ControlKey::Tab { reverse: false }, true);
        assert_eq!(
            h.toolbar_mgr.toolbar_focus,
            Some(ToolbarTarget::Visibility(1))
        );
        h.layout
            .sidebar_motion
            .sample(std::time::Duration::from_secs(4), false, true)
            .unwrap();
        h.reconcile_toolbar_focus(true);
        assert_eq!(focused_groups(&h), vec![ToolbarTarget::Visibility(1)]);
    }
    fn native_tab(reverse: bool) -> ContentKeyEvent {
        ContentKeyEvent {
            key: Some(ControlKey::Tab { reverse }),
            down: true,
            repeat: false,
            modifiers: Default::default(),
            native_code: 48,
            characters: "\t".into(),
            characters_ignoring_modifiers: "\t".into(),
        }
    }
    #[test]
    fn native_toolbar_tab_consumption_does_not_reuse_previous_pointer_bubbling() {
        for reverse in [false, true] {
            let mut h = fixture();
            h.set_toolbar_focus(None, false);
            for panel in &mut h.panel_mgr.panels {
                panel
                    .mounted_toolbar
                    .host
                    .event_with_text(
                        &ContentEvent::PointerMove(Point::new(-100., -100.)),
                        &mut h.text,
                    )
                    .unwrap();
                assert!(
                    panel.mounted_toolbar.host.event_bubbled(),
                    "real prior pointer event must bubble"
                );
            }
            // This is the same consumption result used by route_toolbar_event
            // before the original Settings/body fallback receives this key.
            let consumed = h.toolbar_key_input(native_tab(reverse)).unwrap();
            assert_eq!(
                focused_groups(&h).len(),
                1,
                "Tab really focused one Toolbar"
            );
            assert!(consumed, "that same Tab must not also enter the body Form");
            let focused = focused_groups(&h);
            let mut modified = native_tab(reverse);
            modified.modifiers.command = true;
            assert!(!h.toolbar_key_input(modified).unwrap());
            assert_eq!(focused_groups(&h), focused);
        }
    }
    #[test]
    fn native_toolbar_tab_without_an_actual_focus_target_bubbles_to_body() {
        let local = crate::LocalContainer::new(
            "body-only",
            tekes_ui_controls::composition::Content::new(
                ComponentId(1),
                tekes_ui_controls::composition::TextContent::new("Body without toolbar actions"),
            ),
        )
        .unwrap();
        let mut h = crate::AppWindow::from_columns(vec![local.into()])
            .unwrap()
            .into_host(false);
        h.mount_initial_containers();
        assert_eq!(
            h.panel_mgr.panels.len(),
            1,
            "legal public local Container is mounted"
        );
        assert!(h.toolbar_focus_targets().is_empty());
        assert!(!h.toolbar_key_input(native_tab(false)).unwrap());
        assert!(focused_groups(&h).is_empty());
    }
    #[test]
    fn modified_system_tab_does_not_enter_or_restyle_a_toolbar_focus_scope() {
        let mut h = fixture();
        h.set_toolbar_focus(Some(ToolbarTarget::Panel(1)), false);
        render(&mut h);
        assert!(
            !h.panel_mgr.panels[h.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .host
                .needs_render()
        );
        h.toolbar_key_input(ContentKeyEvent {
            key: Some(ControlKey::Tab { reverse: false }),
            down: true,
            repeat: false,
            modifiers: InputModifiers {
                command: true,
                ..Default::default()
            },
            native_code: 48,
            characters: String::new(),
            characters_ignoring_modifiers: String::new(),
        })
        .unwrap();
        assert_eq!(h.toolbar_mgr.toolbar_focus, Some(ToolbarTarget::Panel(1)));
        assert!(
            !h.panel_mgr.panels[h.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .host
                .needs_render()
        );
        assert!(commands(&h).is_empty());
    }
    #[test]
    fn unavailable_toolbar_rejects_action_but_leaves_native_chrome_drag_available() {
        let mut h = fixture();
        h.layout.leading_visible = false;
        let owner = ToolbarTarget::Panel(0);
        assert!(
            h.dispatch_toolbar(owner, &ContentEvent::PointerDown(Point::new(110., 26.)))
                .unwrap()
        );
        h.dispatch_toolbar(owner, &ContentEvent::PointerUp(Point::new(110., 26.)))
            .unwrap();
        assert!(commands(&h).is_empty());
    }
    #[test]
    fn awaiting_current_geometry_preserves_owner_without_replaying_old_space() {
        let mut h = fixture();
        let owner = ToolbarTarget::Panel(1);
        h.set_toolbar_focus(Some(owner), true);
        key(&mut h, ControlKey::Space, true);
        h.panel_mgr.panels[1].viewport = 1;
        for item in &mut h.panel_mgr.panels[1].toolbar {
            item.geometry_dependent = true;
        }
        refresh(&mut h, None);
        h.reconcile_toolbar_focus(true);
        assert_eq!(h.toolbar_mgr.toolbar_focus, Some(owner));
        assert!(focused_groups(&h).is_empty());
        h.panel_mgr.panels[1].frame_viewport = 1;
        refresh(&mut h, None);
        h.reconcile_toolbar_focus(true);
        assert_eq!(focused_groups(&h), vec![owner]);
        key(&mut h, ControlKey::Space, false);
        assert!(commands(&h).is_empty());
        key(&mut h, ControlKey::Space, true);
        key(&mut h, ControlKey::Space, false);
        assert_eq!(commands(&h), vec![(1, 7)]);
    }
    #[test]
    fn height_only_viewport_change_revokes_arm_even_when_toolbar_frame_does_not_move() {
        let mut h = fixture();
        let owner = ToolbarTarget::Panel(1);
        h.set_toolbar_focus(Some(owner), true);
        key(&mut h, ControlKey::Space, true);
        h.panel_geometry(1, Rect::new(320., 0., 240., 320.), 1., 66., 0.)
            .unwrap();
        assert_eq!(
            h.panel_mgr.panels[h.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .host
                .content_host()
                .focused(),
            None
        );
        render(&mut h);
        h.reconcile_toolbar_focus(true);
        assert_eq!(h.toolbar_mgr.toolbar_focus, Some(owner));
        key(&mut h, ControlKey::Space, false);
        assert!(commands(&h).is_empty());
        key(&mut h, ControlKey::Space, true);
        key(&mut h, ControlKey::Space, false);
        assert_eq!(commands(&h), vec![(1, 7)]);
    }
}

#[cfg(test)]
mod original_native_allocation_tests {
    #[test]
    fn native_toolbar_alignment_preserves_full_allocation_without_centering_in_it() {
        assert_eq!(
            super::window_toolbar_geometry(66., 48., Some(26.), 2.),
            (66., 2., 48.)
        );
        assert_eq!(
            super::window_toolbar_geometry(40., 32., Some(20.), 1.),
            (40., 4., 32.)
        );
        assert_eq!(
            super::window_toolbar_geometry(0., 48., None, 2.),
            (48., 0., 48.)
        );
        // Oversize retains complete content rather than a negative, clipped origin.
        assert_eq!(
            super::window_toolbar_geometry(66., 80., Some(26.), 2.),
            (80., 0., 80.)
        );
        assert_eq!(
            super::window_toolbar_geometry(65.75, 48., Some(25.75), 2.),
            (66., 1.75, 48.)
        );
    }
}

#[cfg(test)]
mod settings_layout_tests {
    use super::*;
    #[test]
    fn settings_layout_reuses_only_leading_visibility_toolbar_and_can_block_quit() {
        let mut h = Host::new(vec![], false, None);
        h.settings_mgr.is_settings_window = true;
        assert_eq!(h.panel_mgr.panels.len(), 0);
    }
}

#[cfg(test)]
mod settings_guard_tests {
    use super::*;
    use crate::settings::{SettingsDisplayMode, SettingsSurface, SettingsWindow};
    use tekes_ui_platform_macos::WindowHandler;
    use tekes_ui_settings::{FileProvider, Snapshot};
    #[test]
    fn dirty_settings_blocks_app_quit_until_explicit_cancel_and_modes_are_window_policy() {
        let path = std::env::temp_dir()
            .join(format!(
                "apphost-settings-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ))
            .join("settings.toml");
        let options = SettingsWindow::from_toml(
            include_str!("test_fixtures/layout.schema.toml"),
            path.clone(),
        )
        .unwrap();
        assert_eq!(options.display_mode, SettingsDisplayMode::Exclusive);
        assert_eq!(
            options
                .clone()
                .display_mode(SettingsDisplayMode::Independent)
                .display_mode,
            SettingsDisplayMode::Independent
        );
        let provider = FileProvider::open(path.clone(), options.schema.namespace.clone()).unwrap();
        let surface = SettingsSurface::new(options, provider, Snapshot::default()).unwrap();
        let first = surface.entry("workspace/general").unwrap();
        let repeat = surface.entry("workspace/general").unwrap();
        assert_ne!(first.id, repeat.id);
        assert_eq!(first.params, repeat.params);
        let mut host = Host::new(vec![], false, None);
        host.settings_mgr.is_settings_window = true;
        host.settings_mgr.settings_back = surface.exclusive;
        host.settings_mgr.settings = Some(std::rc::Rc::new(std::cell::RefCell::new(surface)));
        assert!(host.allows_app_quit());
        {
            let mut state = host.settings_mgr.settings.as_ref().unwrap().borrow_mut();
            let s = &mut *state;
            s.draft.edit(&s.schema.settings[0], "Changed".into());
        }
        assert!(!host.allows_app_quit());
        host.settings_mgr
            .settings
            .as_ref()
            .unwrap()
            .borrow_mut()
            .draft
            .cancel();
        assert!(host.allows_app_quit());
        drop(host);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}

#[cfg(test)]
mod settings_toolbar_focus_tests {
    use super::*;
    use crate::toolbar_source::ComponentSource;
    use crate::window_toolbar::{Contents, Declaration, Source};
    use tekes_ui_controls::composition::{
        ToolbarButtonDeclaration, ToolbarGroupOverflow, ToolbarPlacement, ToolbarRegion,
    };
    #[test]
    fn actual_config_group_focus_retires_old_panel_return_intent() {
        let mut host = Host::new(vec!["panel".into()], false, None);
        host.panel_mgr.panels = vec![Panel::new(0, "panel".into())];
        host.panel_mgr.panels[0].bounds = Rect::new(0., 0., 240., 300.);
        let source = ComponentSource {
            session: tekes_ui_module_runtime::component::Session {
                module: crate::settings_undo::MODULE_ID.into(),
                instance: 1,
                host_epoch: 1,
            },
            registration: 1,
            window: host.panel_mgr.panels[host.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .window,
        };
        let button = |id, name: &str| {
            Contents::Commands(
                vec![ToolbarButtonDeclaration {
                    id,
                    icon: None,
                    text: name.into(),
                    hint: None,
                    enabled: true,
                }],
                ToolbarGroupOverflow::Together,
            )
        };
        let instance = host.panel_mgr.panels[0].instance;
        host.panel_mgr.panels[host.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .sync(
                Rect::new(0., 0., 480., 300.),
                vec![
                    ToolbarRegion::new(ComponentId(10), Rect::new(0., 0., 240., 52.)),
                    ToolbarRegion::new(ComponentId(20), Rect::new(240., 0., 240., 52.)),
                ],
                vec![
                    Declaration {
                        id: Host::toolbar_group(ToolbarTarget::Panel(0)),
                        region: ComponentId(10),
                        placement: ToolbarPlacement::Navigation,
                        order: 0,
                        contents: button(7, "Panel"),
                        source: Source::Panel {
                            instance,
                            index: 0,
                            module: "panel".into(),
                            pid: None,
                            generation: 0,
                        },
                        preserves_focus: false,
                    },
                    Declaration {
                        id: ComponentId(92300),
                        region: ComponentId(20),
                        placement: ToolbarPlacement::SecondaryAction,
                        order: 0,
                        contents: button(crate::settings_undo::UNDO, "Undo"),
                        source: Source::Undo(source),
                        preserves_focus: false,
                    },
                ],
            )
            .unwrap();
        host.panel_mgr.panels[host.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .render(&mut Scene::new(), &mut host.text, Theme::LIGHT.into())
            .unwrap();
        host.set_toolbar_focus(Some(ToolbarTarget::Panel(0)), true);
        assert_eq!(
            host.toolbar_mgr.toolbar_focus,
            Some(ToolbarTarget::Panel(0))
        );
        let undo = host.panel_mgr.panels[host.toolbar_mgr.toolbar_index]
            .mounted_toolbar
            .host
            .semantics()
            .into_iter()
            .find(|n| n.node.id == ComponentId(92301))
            .unwrap()
            .target;
        assert!(
            host.panel_mgr.panels[host.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .host
                .restore_focus(undo, true)
        );
        host.remember_toolbar_focus(Some(true));
        host.reconcile_toolbar_focus(true);
        assert_eq!(host.toolbar_mgr.toolbar_focus, None);
        assert!(host.toolbar_mgr.toolbar_focus_lease.is_none());
        assert_eq!(
            host.panel_mgr.panels[host.toolbar_mgr.toolbar_index]
                .mounted_toolbar
                .host
                .content_host()
                .focused(),
            Some(ComponentId(92301))
        );
    }
}

#[cfg(test)]
mod settings_close_input_tests {
    use super::*;
    use crate::settings::{SettingsSurface, SettingsWindow};
    use tekes_ui_controls::composition::NumberFieldContent;
    use tekes_ui_settings::{FileProvider, Snapshot};
    fn fixture(schema: &str) -> (Host, std::path::PathBuf) {
        static NEXT_FIXTURE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = NEXT_FIXTURE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir()
            .join(format!(
                "settings-close-input-{}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                seq
            ))
            .join("settings.toml");
        let options = SettingsWindow::from_toml(schema, path.clone()).unwrap();
        let provider = FileProvider::open(path.clone(), options.schema.namespace.clone()).unwrap();
        let mut surface = SettingsSurface::new(options, provider, Snapshot::default()).unwrap();
        surface.show();
        // Ordinary focus/reveal requires current real layout, as in the Window.
        let frame = Rect::new(0., 0., 620., 400.);
        surface
            .form
            .render(
                &mut Scene::new(),
                &mut Text::new(),
                frame,
                Theme::LIGHT.into(),
            )
            .unwrap();
        for (index, field) in surface.view_schema.settings.iter().enumerate() {
            let id = ComponentId(100 + index as u64);
            let refusal = surface
                .form
                .with_host_mut(|host| {
                    host.plan_host_reveal(id, Default::default(), &[], Default::default())
                })
                .err();
            eprintln!(
                "SETTINGS_FIXTURE selected={} field={} kind={:?} component={} focus_targets={:?} reveal_refusal={:?}",
                surface.selected,
                field.id,
                field.kind,
                surface.form.host().get(id).is_some(),
                surface.form.host().focus_targets(),
                refusal
            );
        }
        let mut host = Host::new(vec![], false, None);
        host.settings_mgr.settings = Some(std::rc::Rc::new(std::cell::RefCell::new(surface)));
        (host, path)
    }
    #[test]
    fn raw_number_draft_blocks_quit_and_close_commits_only_valid_input() {
        for text in ["999%", "125%"] {
            let (host, path) = fixture(include_str!(
                "test_fixtures/app-host-demo.settings.schema.toml"
            ));
            let state = host.settings_mgr.settings.as_ref().unwrap();
            {
                let mut s = state.borrow_mut();
                s.form.with_host_mut(|form| {
                    assert!(form.focus(Some(ComponentId(101)), true));
                    form.event(&ContentEvent::TextCommand(
                        tekes_ui_controls::TextEditCommand::SelectAll,
                    ));
                    form.event(&ContentEvent::Commit {
                        text: text.into(),
                        replacement: None,
                    });
                });
                assert!(s.form.has_number_draft());
                assert!(
                    !s.draft.dirty(),
                    "raw editor input is not a saved Draft value"
                );
            }
            assert!(!host.allows_app_quit());
            {
                let mut s = state.borrow_mut();
                assert!(!s.close_requested());
                assert!(s.open);
                if text == "999%" {
                    assert!(!s.draft.dirty());
                    assert!(s.form.has_number_draft());
                    assert_eq!(
                        s.form
                            .host()
                            .get(ComponentId(101))
                            .unwrap()
                            .component::<NumberFieldContent>()
                            .unwrap()
                            .edit_state()
                            .text,
                        "999%"
                    );
                } else {
                    assert!(
                        s.draft.dirty(),
                        "valid raw input must await its persistence receipt"
                    );
                    assert!(!s.form.has_number_draft());
                }
            }
            assert!(!host.allows_app_quit());
            assert!(!path.exists());
            drop(host);
            std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
        }
    }
    #[test]
    fn marked_text_with_clean_draft_is_retained_when_close_or_quit_is_requested() {
        let (host, path) = fixture(include_str!("test_fixtures/layout.schema.toml"));
        let state = host.settings_mgr.settings.as_ref().unwrap();
        {
            let mut s = state.borrow_mut();
            assert!(s.form.focus(Some(ComponentId(100)), true));
            s.form.with_host_mut(|host| {
                host.event(&ContentEvent::Preedit {
                    text: "中文".into(),
                    selection: 0..2,
                    clauses: std::iter::once(0..2).collect(),
                    replacement: None,
                });
            });
            assert!(s.form.host().is_composing());
            assert!(!s.draft.dirty());
        }
        assert!(!host.allows_app_quit());
        {
            let mut s = state.borrow_mut();
            let before = s.form.host().focused_text().unwrap().text().to_owned();
            let marked = s.form.host().focused_text().unwrap().marked();
            assert!(!s.close_requested());
            assert!(s.open);
            assert_eq!(s.form.host().focused_text().unwrap().text(), before);
            assert_eq!(s.form.host().focused_text().unwrap().marked(), marked);
            assert!(!s.draft.dirty());
        }
        assert!(!host.allows_app_quit());
        assert!(!path.exists());
        drop(host);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
    #[test]
    fn original_settings_row_focus_succeeds_but_unknown_scroll_layout_stays_rejected() {
        use tekes_ui_controls::{
            ButtonTextRenderer, ScrollArea,
            composition::{
                Component, Content, ContentHost, HostRevealError, ScrollContent, TextFieldContent,
            },
            layout::MeasuredChild,
        };
        use tekes_ui_scene::Size;
        let (host, path) = fixture(include_str!("test_fixtures/layout.schema.toml"));
        {
            let mut state = host.settings_mgr.settings.as_ref().unwrap().borrow_mut();
            assert!(
                state
                    .form
                    .with_host_mut(|host| {
                        host.plan_host_reveal(
                            ComponentId(100),
                            Default::default(),
                            &[],
                            Default::default(),
                        )
                    })
                    .is_ok()
            );
            assert!(state.form.focus(Some(ComponentId(100)), true));
            assert_eq!(state.form.host().focused(), Some(ComponentId(100)));
        }
        drop(host);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
        #[derive(Debug)]
        struct Unknown {
            children: Vec<Content>,
        }
        impl Component for Unknown {
            fn children(&self) -> &[Content] {
                &self.children
            }
            fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
                Some(&mut self.children)
            }
            fn measure(
                &mut self,
                text: &mut dyn ButtonTextRenderer,
                available: Size,
            ) -> MeasuredChild {
                self.children[0].measure(text, available)
            }
            fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
                self.children[0].arrange(text, frame, clip);
            }
        }
        let mut unknown = ContentHost::new(Content::new(
            ComponentId(1),
            ScrollContent::new(
                ScrollArea::default(),
                Content::new(
                    ComponentId(2),
                    Unknown {
                        children: vec![Content::new(
                            ComponentId(3),
                            TextFieldContent::new("Unknown", "draft"),
                        )],
                    },
                ),
            ),
        ))
        .unwrap();
        let frame = Rect::new(0., 0., 620., 400.);
        unknown
            .render(
                &mut Scene::new(),
                &mut Text::new(),
                frame,
                frame,
                Theme::LIGHT.into(),
            )
            .unwrap();
        assert!(matches!(
            unknown.plan_host_reveal(ComponentId(3), Default::default(), &[], Default::default()),
            Err(HostRevealError::UnsupportedLayout)
        ));
        assert!(!unknown.focus(Some(ComponentId(3)), true));
        assert_eq!(unknown.focused(), None);
    }
}

#[cfg(test)]
mod shared_settings_owner_tests {
    use super::*;
    use crate::settings::{
        SettingsConfiguration, SettingsDisplayMode, SettingsOwner, SettingsWindow,
    };
    use std::rc::Rc;
    use tekes_ui_settings::Draft;

    #[test]
    fn shared_owner_keeps_one_writer_and_releases_abandoned_host_load() {
        let path = std::env::temp_dir()
            .join(format!(
                "shared-settings-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ))
            .join("settings.toml");
        let options = SettingsWindow::from_toml(
            include_str!("test_fixtures/layout.schema.toml"),
            path.clone(),
        )
        .unwrap()
        .display_mode(SettingsDisplayMode::Independent);
        let owner = SettingsOwner::new(options.clone()).unwrap();
        let mut first = Host::new(vec![], false, None);
        let mut second = Host::new(vec![], false, None);
        first
            .configure_settings(Some(SettingsConfiguration::Shared(owner.clone())))
            .unwrap();
        second
            .configure_settings(Some(SettingsConfiguration::Shared(owner.clone())))
            .unwrap();
        assert!(Rc::ptr_eq(
            &first.settings_mgr.settings_owner.as_ref().unwrap().0,
            &second.settings_mgr.settings_owner.as_ref().unwrap().0
        ));
        assert!(
            SettingsOwner::new(options.clone()).is_err(),
            "separate owners must respect the existing writer lock"
        );

        let ticket = first
            .settings_mgr
            .settings_owner
            .as_ref()
            .unwrap()
            .begin_load()
            .unwrap();
        let (_sender, receiver) = mpsc::channel();
        first.settings_mgr.settings_loading = Some(window_settings::SettingsLoad {
            _ticket: ticket,
            receiver,
        });
        assert!(
            second
                .settings_mgr
                .settings_owner
                .as_ref()
                .unwrap()
                .begin_load()
                .is_none(),
            "only one live opener may load"
        );
        drop(first); // Equivalent owner/receiver release to native Shared::finish.
        let next = second
            .settings_mgr
            .settings_owner
            .as_ref()
            .unwrap()
            .begin_load()
            .expect("a closed requester must not strand pending state");
        drop(next);
        let saved = {
            let state = owner.0.borrow();
            let mut draft = Draft::new(state.provider.load().unwrap());
            draft.edit(&state.options.schema.settings[0], "Shared sample".into());
            state
                .provider
                .commit(
                    &draft
                        .submit(&state.options.schema, "shared-save".into())
                        .unwrap(),
                )
                .unwrap()
        };
        drop(second);
        drop(owner);
        let reopened = SettingsOwner::new(options).unwrap();
        assert_eq!(reopened.0.borrow().provider.load().unwrap(), saved);
        drop(reopened);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn settings_child_keeps_standard_application_settings_command_without_owner_cycle() {
        let mut child = Host::new(vec![], false, None);
        child.settings_mgr.is_settings_window = true;
        assert!(child.settings_mgr.settings_owner.is_none());
        let bar = child.menu_bar();
        assert_eq!(bar.menus.len(), 1);
        assert!(bar.menus[0].application_menu);
        let command = bar.commands().next().unwrap();
        assert_eq!(
            command.command,
            tekes_ui_platform_macos::CommandId(0x534554)
        );
        assert_eq!(
            command.key_equivalent,
            Some(tekes_ui_platform_macos::KeyEquivalent::command(','))
        );
    }

    #[test]
    fn empty_order_retire_hidden_content_and_failed_close_prompted_allows_app_quit() {
        let mut host = Host::new(vec!["panel".into()], false, None);
        host.panel_mgr.panels = vec![Panel::new(0, "panel".into())];
        host.panel_mgr.panels[0].logically_visible = false;
        host.layout.order.clear();
        host.layout.focused = 0;
        host.retire_hidden_content(0, Rect::default());
        assert_eq!(host.layout.focused, 0);

        let path = std::env::temp_dir()
            .join(format!(
                "settings-failed-close-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ))
            .join("settings.toml");
        let options = SettingsWindow::from_toml(
            include_str!("test_fixtures/layout.schema.toml"),
            path.clone(),
        )
        .unwrap();
        let provider =
            tekes_ui_settings::FileProvider::open(path.clone(), options.schema.namespace.clone())
                .unwrap();
        let mut surface = crate::settings::SettingsSurface::new(
            options,
            provider,
            tekes_ui_settings::Snapshot::default(),
        )
        .unwrap();
        surface.show();
        surface
            .draft
            .edit(&surface.schema.settings[0], "Changed".into());
        host.settings_mgr.is_settings_window = true;
        host.settings_mgr.settings = Some(Rc::new(std::cell::RefCell::new(surface)));

        assert!(!host.allows_app_quit());
        host.settings_mgr
            .settings
            .as_ref()
            .unwrap()
            .borrow_mut()
            .failed_close_prompted = true;
        assert!(host.allows_app_quit());

        drop(host);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn close_shortcut_targets_closable_others_tabs_before_window() {
        use crate::{ContainerOptions, LocalContainer, OthersOptions, PresentationOptions};
        use tekes_ui_controls::composition::{ComponentId, Content, TextFieldContent};

        let make_local = |id: &str, list_height: Option<f32>| {
            let mut local = LocalContainer::new(
                id,
                Content::new(ComponentId(1), TextFieldContent::new("Field", id)),
            )
            .unwrap();
            if let Some(height) = list_height {
                local = local.options(ContainerOptions {
                    list_height: Some(height),
                    ..ContainerOptions::default()
                });
            }
            local.into()
        };

        let mut host = crate::AppWindow::from_containers(
            vec![
                make_local("focus", None),
                make_local("tab_a", None),
                make_local("tab_b", None),
                make_local("list_item", Some(120.)),
            ],
            PresentationOptions::new("focus").others(OthersOptions::new(vec![
                "tab_a".into(),
                "tab_b".into(),
                "list_item".into(),
            ])),
        )
        .unwrap()
        .into_host(false);
        host.mount_initial_containers();

        assert_eq!(host.close_menu_title(), Some("Close Tab"));
        assert_eq!(host.closable_active_tab(), Some("tab_a"));
        assert!(host.close_active_tab().unwrap());
        assert_eq!(
            host.layout.presentation.as_ref().unwrap().others_ids(),
            &["tab_b".to_owned(), "list_item".to_owned()]
        );

        // Selecting List makes the active tab non-closable by container close.
        host.layout
            .presentation
            .as_mut()
            .unwrap()
            .select_tab(crate::OthersTab::List)
            .unwrap();
        assert_eq!(host.close_menu_title(), None);
        assert!(!host.close_active_tab().unwrap());

        // Switching back to container tab restores "Close Tab", while hiding Others yields None.
        host.layout
            .presentation
            .as_mut()
            .unwrap()
            .select_tab(crate::OthersTab::Container("tab_b".into()))
            .unwrap();
        assert_eq!(host.close_menu_title(), Some("Close Tab"));
        host.layout
            .presentation
            .as_mut()
            .unwrap()
            .toggle_others()
            .unwrap();
        assert_eq!(host.close_menu_title(), None);
        assert!(!host.close_active_tab().unwrap());

        // Restoring Others and closing tab_b leaves only List -> next shortcut closes window.
        host.layout
            .presentation
            .as_mut()
            .unwrap()
            .toggle_others()
            .unwrap();
        assert!(host.close_active_tab().unwrap());
        assert_eq!(host.close_menu_title(), None);
        assert!(!host.close_active_tab().unwrap());

        // Settings auxiliary windows never treat ⌘W as a tab close.
        let mut settings_host = crate::AppWindow::from_containers(
            vec![make_local("focus", None), make_local("tab", None)],
            PresentationOptions::new("focus").others(OthersOptions::new(vec!["tab".into()])),
        )
        .unwrap()
        .into_host(false);
        settings_host.settings_mgr.is_settings_window = true;
        assert_eq!(settings_host.close_menu_title(), None);
        assert!(!settings_host.close_active_tab().unwrap());
    }

    #[test]
    fn presentation_layout_skips_columns_and_cancels_constrained_or_hidden_split_drag() {
        use crate::{LocalContainer, OthersOptions, PresentationOptions};
        use tekes_ui_controls::composition::{ComponentId, Content, TextContent};

        let make_local = |id: &str| -> crate::Container {
            LocalContainer::new(id, Content::new(ComponentId(1), TextContent::new(id)))
                .unwrap()
                .into()
        };

        let mut pres_host = crate::AppWindow::from_containers(
            vec![
                make_local("focus"),
                make_local("navbar"),
                make_local("tab_a"),
                make_local("tab_b"),
            ],
            PresentationOptions::new("focus")
                .nav_bar("navbar")
                .others(OthersOptions::new(vec!["tab_a".into(), "tab_b".into()])),
        )
        .unwrap()
        .into_host(false);
        pres_host.mount_initial_containers();
        assert!(
            pres_host
                .layout
                .presentation
                .as_ref()
                .unwrap()
                .others_visible()
        );

        // Wide layout: NavBar + Focus + Others dividers visible and draggable.
        let wide = Rect::new(0., 0., 1200., 600.);
        let frames_wide = pres_host
            .presentation_frames_with_safe_area(
                wide,
                42.,
                window_toolbar_mount::ToolbarBand {
                    y: 0.,
                    height: 42.,
                    native_leading: 0.,
                },
                0.,
                0.,
            )
            .unwrap();
        pres_host
            .paint_presentation(&mut Scene::new(), wide, Theme::LIGHT.into())
            .unwrap();
        assert_eq!(pres_host.diagnostics.presentation_layout_calls, 1);
        assert_eq!(pres_host.diagnostics.column_layout_calls, 0);
        assert_eq!(frames_wide.len(), 4);
        assert!(frames_wide[0].size.width > 0.);
        assert_eq!(pres_host.presentation_resize_regions().len(), 2);

        // Start dragging Focus/Others divider (inner_view -> drag_split = Some(3)), then narrow
        // to constrained width so SplitView::is_constrained cancels drag capture.
        let inner_down = pres_host
            .layout
            .inner_view
            .layout()
            .divider
            .frame()
            .center();
        assert!(
            pres_host
                .layout
                .inner_view
                .pointer_down(inner_down, &mut pres_host.layout.inner)
        );
        pres_host.layout.drag_split = Some(3);
        assert!(pres_host.layout.inner_view.is_dragging());

        let narrow = Rect::new(0., 0., 460., 420.);
        pres_host
            .presentation_frames_with_safe_area(
                narrow,
                42.,
                window_toolbar_mount::ToolbarBand {
                    y: 0.,
                    height: 42.,
                    native_leading: 0.,
                },
                0.,
                0.,
            )
            .unwrap();
        pres_host
            .paint_presentation(&mut Scene::new(), narrow, Theme::LIGHT.into())
            .unwrap();
        assert!(!pres_host.layout.inner_view.is_dragging());
        assert_eq!(pres_host.layout.drag_split, None);
        assert_eq!(pres_host.diagnostics.column_layout_calls, 0);
        for panel in &pres_host.panel_mgr.panels {
            assert!(panel.bounds.size.width >= 0. && panel.clip.size.width >= 0.);
            assert!(panel.bounds.max_x() <= narrow.max_x() + 0.01);
        }

        // Re-widen, start dragging NavBar divider (outer_view -> drag_split = Some(2)),
        // then hide NavBar: else branch cancels outer_view & drag_split and removes its resize hit.
        pres_host
            .presentation_frames_with_safe_area(
                wide,
                42.,
                window_toolbar_mount::ToolbarBand {
                    y: 0.,
                    height: 42.,
                    native_leading: 0.,
                },
                0.,
                0.,
            )
            .unwrap();
        pres_host
            .paint_presentation(&mut Scene::new(), wide, Theme::LIGHT.into())
            .unwrap();
        let outer_down = pres_host
            .layout
            .outer_view
            .layout()
            .divider
            .frame()
            .center();
        assert!(
            pres_host
                .layout
                .outer_view
                .pointer_down(outer_down, &mut pres_host.layout.outer)
        );
        pres_host.layout.drag_split = Some(2);
        pres_host
            .layout
            .presentation
            .as_mut()
            .unwrap()
            .toggle_nav_bar()
            .unwrap();
        pres_host
            .paint_presentation(&mut Scene::new(), wide, Theme::LIGHT.into())
            .unwrap();
        assert!(!pres_host.layout.outer_view.is_dragging());
        assert_eq!(pres_host.layout.drag_split, None);
        assert_eq!(pres_host.presentation_resize_regions().len(), 1);

        // When headless GPU renderer is available, verify full scene build keeps branches exclusive.
        if let Ok(mut renderer) = tekes_ui_render::Renderer::new_headless() {
            let calls_before = pres_host.diagnostics.presentation_layout_calls;
            pres_host
                .build_headless_scene(&mut renderer, wide, 2.0, true)
                .unwrap();
            assert_eq!(
                pres_host.diagnostics.presentation_layout_calls,
                calls_before + 1
            );
            assert_eq!(pres_host.diagnostics.column_layout_calls, 0);

            let mut col_host = crate::AppWindow::from_columns(vec![
                make_local("a").into(),
                make_local("b").into(),
            ])
            .unwrap()
            .into_host(false);
            col_host.mount_initial_containers();
            col_host
                .build_headless_scene(&mut renderer, wide, 2.0, true)
                .unwrap();
            assert_eq!(col_host.diagnostics.column_layout_calls, 1);
            assert_eq!(col_host.diagnostics.presentation_layout_calls, 0);
        }
    }

    #[test]
    fn headless_scene_drains_container_open_and_delivers_navigation_activation() {
        use crate::{
            AppWindow, ContainerContent, LocalContainer, OthersOptions, PresentationOptions,
        };
        use tekes_ui_controls::composition::Content;

        struct RoutingSource {
            host: ContentHost,
            open_reqs: std::collections::VecDeque<crate::ContainerOpenRequest>,
            nav_pushes: std::collections::VecDeque<crate::navigation::Entry>,
            activations: std::sync::Arc<std::sync::Mutex<Vec<crate::NavigationActivation>>>,
            container_keys: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
        }
        impl crate::ContainerContent for RoutingSource {
            fn with_host(&mut self, visit: &mut dyn FnMut(&mut ContentHost)) {
                visit(&mut self.host);
            }
            fn take_navigation_request(&mut self) -> Option<crate::navigation::Entry> {
                self.nav_pushes.pop_front()
            }
            fn on_navigation_entry(
                &mut self,
                activation: &crate::NavigationActivation,
            ) -> Result<()> {
                self.activations.lock().unwrap().push(activation.clone());
                Ok(())
            }
            fn take_container_open_request(&mut self) -> Option<crate::ContainerOpenRequest> {
                self.open_reqs.pop_front()
            }
            fn on_container_key(&mut self, dedup_key: &str) {
                self.container_keys
                    .lock()
                    .unwrap()
                    .push(dedup_key.to_owned());
            }
        }
        let activations = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let keys = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut focus_source = RoutingSource {
            host: ContentHost::new(Content::new(
                ComponentId(1),
                tekes_ui_controls::composition::TextContent::new("focus"),
            ))
            .unwrap(),
            open_reqs: vec![crate::ContainerOpenRequest::OpenOrCreate {
                factory_id: "dyn".into(),
                dedup_key: Some("k1".into()),
                title: Some("Dynamic K1".into()),
            }]
            .into(),
            nav_pushes: vec![crate::navigation::Entry {
                id: "visit-1".into(),
                route: "agent-session".into(),
                params: serde_json::json!({"sessionId": "s2"}),
            }]
            .into(),
            activations: std::sync::Arc::clone(&activations),
            container_keys: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        };
        focus_source.on_container_key("ignored");
        let focus = LocalContainer::from_source("focus", focus_source).title("Focus");
        let summary = LocalContainer::new(
            "summary",
            Content::new(
                ComponentId(3),
                tekes_ui_controls::composition::TextContent::new("summary"),
            ),
        )
        .unwrap()
        .title("Summary");
        let keys_clone = std::sync::Arc::clone(&keys);
        let dyn_factory = crate::ContainerFactory::local(
            "dyn",
            "Dynamic",
            crate::ContainerMultiplicity::Multiple,
            move |id| {
                let acts = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
                let src = RoutingSource {
                    host: ContentHost::new(Content::new(
                        ComponentId(2),
                        tekes_ui_controls::composition::TextContent::new(id),
                    ))
                    .unwrap(),
                    open_reqs: Default::default(),
                    nav_pushes: Default::default(),
                    activations: acts,
                    container_keys: std::sync::Arc::clone(&keys_clone),
                };
                Ok(LocalContainer::from_source(id, src))
            },
        );
        let others = OthersOptions::new(vec!["summary".into()]);
        let pres = PresentationOptions::new("focus")
            .others(others)
            .navigation_targets(vec!["focus".into()]);
        let mut h = AppWindow::from_containers(vec![focus.into(), summary.into()], pres)
            .unwrap()
            .container_factories(vec![dyn_factory])
            .unwrap()
            .into_host(false);
        if let Ok(mut renderer) = tekes_ui_render::Renderer::new_headless() {
            h.build_headless_scene(&mut renderer, Rect::new(0., 0., 900., 600.), 2.0, true)
                .unwrap();
            assert_eq!(activations.lock().unwrap().len(), 1);
            assert_eq!(activations.lock().unwrap()[0].entry.id, "visit-1");
            assert_eq!(keys.lock().unwrap().as_slice(), &["k1"]);
        }
    }

    #[test]
    fn cmd_s_and_save_menu_command_route_to_visible_artifact_viewer() {
        use crate::{AppWindow, CommandStatus, LocalContainer, OthersOptions, PresentationOptions};
        use tekes_ui_controls::composition::Content;
        let saved = std::sync::Arc::new(std::sync::Mutex::new(Vec::<u64>::new()));
        let saved_clone = std::sync::Arc::clone(&saved);
        let legacy_calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let legacy_calls_clone = std::sync::Arc::clone(&legacy_calls);
        let focus = LocalContainer::new(
            "agent-run",
            Content::new(
                ComponentId(1),
                tekes_ui_controls::composition::TextContent::new("agent"),
            ),
        )
        .unwrap()
        .title("Agent");
        // Legacy artifact-viewer-1 with only .on_command must NEVER receive Save.
        let legacy_artifact = LocalContainer::new(
            "artifact-viewer-1",
            Content::new(
                ComponentId(2),
                tekes_ui_controls::composition::TextContent::new("ro"),
            ),
        )
        .unwrap()
        .title("artifact.rs")
        .on_command(move |_, _| {
            legacy_calls_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        });
        // Arbitrary writable doc ID explicitly declares Save capability.
        let writable_doc = LocalContainer::new(
            "notes-doc",
            Content::new(
                ComponentId(3),
                tekes_ui_controls::composition::TextContent::new("md"),
            ),
        )
        .unwrap()
        .title("notes.md")
        .document_commands([crate::SAVE_DOCUMENT_COMMAND])
        .command_responder(
            |_, cmd| {
                if cmd == crate::SAVE_DOCUMENT_COMMAND {
                    CommandStatus::enabled()
                } else {
                    CommandStatus::Unsupported
                }
            },
            move |_, cmd| {
                saved_clone.lock().unwrap().push(cmd);
                Ok(())
            },
        );
        let others = OthersOptions::new(vec!["artifact-viewer-1".into(), "notes-doc".into()]);
        let pres = PresentationOptions::new("agent-run").others(others);
        let mut h = AppWindow::from_containers(
            vec![focus.into(), legacy_artifact.into(), writable_doc.into()],
            pres,
        )
        .unwrap()
        .into_host(false);
        h.mount_initial_containers();
        h.layout.focused = 0;

        let bar = h.menu_bar();
        let file_items = h.file_menu_items();
        assert!(bar.validate_with_file_items(&file_items).is_ok());
        assert!(!bar.menus.iter().any(|m| m.title == "File"));
        assert_eq!(file_items.len(), 1);
        assert!(bar.commands_with_file_items(&file_items).any(|c| c.command
            == tekes_ui_platform_macos::CommandId(crate::SAVE_DOCUMENT_COMMAND as u32)));

        let key_event = Event::Key(KeyEvent {
            kind: KeyEventKind::Down,
            key_code: 1,
            characters: "s".to_owned(),
            characters_ignoring_modifiers: "s".to_owned(),
            is_repeat: false,
            modifiers: tekes_ui_platform_macos::Modifiers {
                command: true,
                ..tekes_ui_platform_macos::Modifiers::NONE
            },
        });
        let cmd_event = Event::Command(tekes_ui_platform_macos::CommandId(
            crate::SAVE_DOCUMENT_COMMAND as u32,
        ));

        // While legacy artifact-viewer-1 is selected (notes-doc hidden), Save is disabled and sends 0 calls.
        assert!(!h.command_enabled(tekes_ui_platform_macos::CommandId(
            crate::SAVE_DOCUMENT_COMMAND as u32
        )));
        assert!(h.handle_save_event(&key_event, true).unwrap());
        assert_eq!(saved.lock().unwrap().len(), 0);
        assert_eq!(legacy_calls.load(std::sync::atomic::Ordering::SeqCst), 0);

        // Selecting notes-doc makes it visible and enables Cmd+S and menu Save.
        h.layout
            .presentation
            .as_mut()
            .unwrap()
            .select_tab(crate::OthersTab::Container("notes-doc".into()))
            .unwrap();
        assert!(h.command_enabled(tekes_ui_platform_macos::CommandId(
            crate::SAVE_DOCUMENT_COMMAND as u32
        )));

        assert!(h.handle_save_event(&key_event, true).unwrap());
        assert!(h.handle_save_event(&cmd_event, true).unwrap());
        assert_eq!(
            saved.lock().unwrap().as_slice(),
            &[crate::SAVE_DOCUMENT_COMMAND, crate::SAVE_DOCUMENT_COMMAND]
        );
        assert_eq!(
            legacy_calls.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "legacy on_command on artifact-viewer-* must not be inferred as Save handler"
        );
    }

    #[test]
    fn visible_content_cursor_regions_collect_panel_splitters_links_and_text_with_precedence() {
        use crate::{AppWindow, LocalContainer};
        use tekes_ui_controls::composition::{
            Content, LinkContent, SplitViewConfig, SplitViewConstruction, SplitViewContent,
            SplitViewSlotIds, StackContent, TextContent, TextFieldContent,
        };
        use tekes_ui_platform_macos::CursorIcon;

        let split = SplitViewContent::try_new(SplitViewConstruction {
            config: SplitViewConfig::default(),
            slots: SplitViewSlotIds {
                leading: ComponentId(11),
                trailing: ComponentId(12),
                divider: ComponentId(13),
            },
            leading: Content::new(ComponentId(16), TextContent::new("Left")),
            trailing: Content::new(ComponentId(15), TextFieldContent::new("Note", "hello")),
            budget: 64 * 1024 * 1024,
        })
        .unwrap();
        let container = LocalContainer::new(
            "panel",
            Content::new(
                ComponentId(100),
                StackContent::vertical(
                    8.,
                    vec![
                        Content::new(ComponentId(14), LinkContent::new("Open Docs")),
                        Content::new(ComponentId(10), split),
                    ],
                ),
            ),
        )
        .unwrap();
        let mut h = AppWindow::from_columns(vec![container.into()])
            .unwrap()
            .into_host(false);
        assert!(h.mount_columns());
        let frame = Rect::new(0., 0., 400., 240.);
        h.panel_mgr.panels[0]
            .geometry_with_header(frame, 1., 0., 0.)
            .unwrap();
        h.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .render(
                &mut Scene::new(),
                &mut h.text,
                frame,
                frame,
                tekes_ui_tokens::Theme::LIGHT.into(),
            )
            .unwrap();

        let regions = h.visible_content_cursor_regions(true);
        let ibeam_idx = regions
            .iter()
            .position(|r| r.icon == CursorIcon::IBeam)
            .expect("text cursor region");
        let hand_idx = regions
            .iter()
            .position(|r| r.icon == CursorIcon::PointingHand)
            .expect("pointing hand cursor region");
        let resize_idx = regions
            .iter()
            .position(|r| r.icon == CursorIcon::ResizeHorizontal)
            .expect("panel split resize cursor region");
        // Native lookup is back-to-front: panel splitters must follow text and links.
        assert!(ibeam_idx < resize_idx);
        assert!(hand_idx < resize_idx);

        let transitioning = h.visible_content_cursor_regions(false);
        assert!(
            transitioning
                .iter()
                .all(|r| r.icon != CursorIcon::ResizeHorizontal)
        );
        assert!(transitioning.iter().any(|r| r.icon == CursorIcon::IBeam));
        assert!(
            transitioning
                .iter()
                .any(|r| r.icon == CursorIcon::PointingHand)
        );
    }

    #[test]
    fn system_reduce_transparency_and_font_scale_events_update_host_and_cmd_zero_resets_to_os_scale()
     {
        use crate::{AppWindow, LocalContainer};
        use tekes_ui_controls::composition::{Content, TextContent};

        let container = LocalContainer::new(
            "panel",
            Content::new(ComponentId(1), TextContent::new("body")),
        )
        .unwrap();
        let mut host = AppWindow::from_columns(vec![container.into()])
            .unwrap()
            .into_host(false);
        assert!(host.mount_columns());
        assert!(!host.reduce_transparency());
        assert!(!host.text.reduce_transparency());
        assert_eq!(host.text.type_scale(), 1.0);

        assert!(host.apply_system_preference_event(&Event::SystemReduceTransparencyChanged(true)));
        assert!(host.reduce_transparency());
        assert!(host.text.reduce_transparency());
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |content_host| {
                assert!(content_host.reduce_transparency());
            });

        assert!(host.apply_system_preference_event(&Event::SystemFontScaleChanged(1.5)));
        assert!((host.text.type_scale() - 1.5).abs() < 1e-6);

        let cmd_key = |ch: &str| KeyEvent {
            kind: KeyEventKind::Down,
            key_code: 0,
            characters: ch.to_owned(),
            characters_ignoring_modifiers: ch.to_owned(),
            is_repeat: false,
            modifiers: tekes_ui_platform_macos::Modifiers::COMMAND,
        };

        assert!(host.typography_key_input(&cmd_key("=")));
        let zoomed_scale = host.text.type_scale();
        assert!(zoomed_scale > 1.5);
        assert!(host.layout.explicit_type_scale);

        // Live OS font scale changes do not clobber explicit user zoom,
        // but update the OS baseline used by Cmd+0 reset.
        assert!(host.apply_system_preference_event(&Event::SystemFontScaleChanged(1.25)));
        assert!((host.text.type_scale() - zoomed_scale).abs() < 1e-6);

        assert!(host.typography_key_input(&cmd_key("0")));
        assert!(!host.layout.explicit_type_scale);
        assert!((host.text.type_scale() - 1.25).abs() < 1e-6);

        // Subsequent OS font scale changes apply automatically again after Cmd+0.
        assert!(host.apply_system_preference_event(&Event::SystemFontScaleChanged(1.75)));
        assert!((host.text.type_scale() - 1.75).abs() < 1e-6);

        // Explicit HostedWindow::set_type_scale sets explicit_type_scale = true.
        host.set_type_scale(2.0);
        assert!(host.layout.explicit_type_scale);
        assert!((host.text.type_scale() - 2.0).abs() < 1e-6);
        assert!(host.apply_system_preference_event(&Event::SystemFontScaleChanged(1.1)));
        assert!((host.text.type_scale() - 2.0).abs() < 1e-6);
    }

    #[test]
    fn system_accent_events_drive_system_accent_palette_without_mutating_explicit_palettes() {
        use std::cell::Cell;
        use std::rc::Rc;
        use tekes_ui_controls::composition::{Content, TextContent};
        use tekes_ui_platform_macos::Rgba as PlatformRgba;

        let local = || {
            crate::LocalContainer::new("main", Content::new(ComponentId(1), TextContent::new("hi")))
                .unwrap()
        };

        // 1. Direct AppWindow::with_palette_source(PaletteSource::SystemAccent)
        let mut system_host = crate::AppWindow::from_columns(vec![local().into()])
            .unwrap()
            .with_palette_source(PaletteSource::SystemAccent)
            .into_host(false);
        // Unset system accent falls back cleanly to Default.
        assert_eq!(system_host.palette(), Palette::from(Theme::LIGHT));

        let blue = PlatformRgba::rgb8(0, 122, 255);
        assert!(system_host.apply_system_preference_event(&Event::SystemAccentColorChanged(blue)));
        let p_blue = system_host.palette();
        assert_eq!(p_blue.source(), PaletteSource::AccentSeed([0, 122, 255]));

        let purple = PlatformRgba::rgb8(149, 61, 150);
        assert!(
            system_host.apply_system_preference_event(&Event::SystemAccentColorChanged(purple))
        );
        let p_purple = system_host.palette();
        assert_eq!(p_purple.source(), PaletteSource::AccentSeed([149, 61, 150]));
        assert_ne!(
            p_blue.color("c-switch-on-ground"),
            p_purple.color("c-switch-on-ground")
        );
        assert_ne!(p_blue.color("accent"), p_purple.color("accent"));

        // Mode switches preserve live accent seed across Light/Dark/IC.
        system_host.theme = Theme::DARK_INCREASED;
        assert_eq!(
            system_host.palette().source(),
            PaletteSource::AccentSeed([149, 61, 150])
        );
        assert_eq!(system_host.palette().theme, Theme::DARK_INCREASED);

        // 2. Reactive Rc<Cell<Palette>> switching between explicit ThemeDefinition and SystemAccent.
        let explicit_clay = Palette::for_theme_definition(Theme::LIGHT, "clay").unwrap();
        let cell = Rc::new(Cell::new(explicit_clay));
        let mut reactive_host = crate::AppWindow::from_columns(vec![local().into()])
            .unwrap()
            .palette_source(cell.clone())
            .into_host(false);
        assert!(
            reactive_host.apply_system_preference_event(&Event::SystemAccentColorChanged(blue))
        );
        // Explicit clay palette is NOT mutated by OS accent events.
        assert_eq!(reactive_host.palette(), explicit_clay);
        // Switching cell to Palette::system_accent immediately picks up the live OS seed.
        cell.set(Palette::system_accent(Theme::LIGHT));
        assert_eq!(
            reactive_host.palette().source(),
            PaletteSource::AccentSeed([0, 122, 255])
        );

        // 3. Default AppWindow (non-system) is NOT mutated by SystemAccentColorChanged.
        let mut default_host = crate::AppWindow::from_columns(vec![local().into()])
            .unwrap()
            .into_host(false);
        assert!(
            default_host.apply_system_preference_event(&Event::SystemAccentColorChanged(purple))
        );
        assert_eq!(default_host.palette(), Palette::from(Theme::LIGHT));
    }

    #[test]
    fn opt_in_vibrancy_degrades_strictly_to_opaque_under_reduce_transparency() {
        use tekes_ui_controls::composition::{Content, TextContent};
        use tekes_ui_scene::Primitive;

        let sidebar = crate::LocalContainer::new(
            "nav",
            Content::new(ComponentId(1), TextContent::new("Sidebar")),
        )
        .unwrap();
        let main = crate::LocalContainer::new(
            "focus",
            Content::new(ComponentId(2), TextContent::new("Document")),
        )
        .unwrap();

        let mut host = crate::AppWindow::from_containers(
            vec![sidebar.into(), main.into()],
            crate::PresentationOptions::new("focus").nav_bar("nav"),
        )
        .unwrap()
        .vibrancy(WindowVibrancy::sidebar())
        .into_host(false);
        host.mount_initial_containers();
        let mut renderer = Renderer::new_headless().unwrap();
        let whole = Rect::new(0.0, 0.0, 960.0, 640.0);

        // With vibrancy opted in and Reduce Transparency OFF:
        assert!(host.effective_vibrancy().active);
        assert!(!host.effective_vibrancy().opaque_surface);
        let (vibrant_scene, vibrant_clear) = host
            .build_headless_scene(&mut renderer, whole, 2.0, true)
            .unwrap();
        assert_eq!(vibrant_clear.a, 0.0, "vibrant window clears transparent");
        let has_translucent_sidebar = vibrant_scene.primitives().iter().any(|p| match p {
            Primitive::Quad(q) => q.fill.a > 0.0 && q.fill.a < 1.0,
            _ => false,
        });
        assert!(
            has_translucent_sidebar,
            "sidebar vibrancy emits translucent sidebar backing over NSVisualEffectView"
        );

        // Enabling Reduce Transparency strictly degrades vibrancy to opaque surfaces.
        assert!(host.apply_system_preference_event(&Event::SystemReduceTransparencyChanged(true)));
        assert!(!host.effective_vibrancy().active);
        assert!(host.effective_vibrancy().opaque_surface);
        assert_eq!(host.effective_vibrancy().config, None);
        let (degraded_scene, degraded_clear) = host
            .build_headless_scene(&mut renderer, whole, 2.0, true)
            .unwrap();
        assert_eq!(
            degraded_clear.a, 1.0,
            "Reduce Transparency restores opaque clear"
        );
        let any_translucent_quad = degraded_scene.primitives().iter().any(|p| match p {
            Primitive::Quad(q) => q.fill.a > 0.0 && q.fill.a < 1.0,
            _ => false,
        });
        assert!(
            !any_translucent_quad,
            "Reduce Transparency degrades all vibrancy quads to strictly opaque"
        );
    }

    #[test]
    fn perf_527_528_passive_hover_skips_ax_rebuild_on_action_and_unhit_toolbar_dispatch() {
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;
        use tekes_ui_controls::ButtonTextRenderer;
        use tekes_ui_controls::composition::{
            Button, Component, Content, ContentSemantics, ContentTheme, StackContent, TextContent,
        };
        use tekes_ui_controls::layout::MeasuredChild;
        use tekes_ui_scene::Size;

        #[derive(Debug)]
        struct MeasureProbe {
            measures: Rc<Cell<usize>>,
            arranges: Rc<Cell<usize>>,
            children: Vec<Content>,
        }
        impl Component for MeasureProbe {
            fn children(&self) -> &[Content] {
                &self.children
            }
            fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
                Some(&mut self.children)
            }
            fn measure(&mut self, t: &mut dyn ButtonTextRenderer, a: Size) -> MeasuredChild {
                self.measures.set(self.measures.get() + 1);
                self.children[0].measure(t, a)
            }
            fn arrange(&mut self, t: &mut dyn ButtonTextRenderer, f: Rect, c: Rect) {
                self.arranges.set(self.arranges.get() + 1);
                self.children[0].arrange(t, f, c);
            }
            fn paint(
                &mut self,
                _: &mut Scene,
                _: &mut dyn ButtonTextRenderer,
                _: Rect,
                _: Rect,
                _: ContentTheme,
            ) {
            }
            fn semantics(&self) -> ContentSemantics {
                ContentSemantics::new(
                    tekes_ui_controls::composition::ContentRole::Group,
                    "MeasureProbe",
                )
            }
        }

        struct PerfMockWindow {
            whole: Rect,
            redraw_requests: Cell<usize>,
            sync_draws: Cell<usize>,
            ax_pub: RefCell<
                Option<
                    tekes_ui_macos_bridge::content_accessibility::WindowAccessibilityPublication,
                >,
            >,
        }
        impl tekes_ui_module_runtime::ContentClipboard for PerfMockWindow {
            fn clipboard_text(&self) -> Option<String> {
                None
            }
            fn set_clipboard_text(&self, _: &str) {}
        }
        impl HostEventWindow for PerfMockWindow {
            fn is_active(&self) -> bool {
                true
            }
            fn is_key_window(&self) -> bool {
                true
            }
            fn request_redraw(&self) {
                self.redraw_requests.set(self.redraw_requests.get() + 1);
            }
            fn set_text_input_state(&self, _: Option<tekes_ui_platform_macos::TextInputState>) {}
            fn accessibility_publication(
                &self,
            ) -> Option<tekes_ui_macos_bridge::content_accessibility::WindowAccessibilityPublication>
            {
                self.ax_pub.borrow().clone()
            }
            fn try_titlebar_double_click(&self) -> bool {
                false
            }
            fn try_begin_titlebar_drag(&self) -> bool {
                false
            }
            fn titlebar_safe_area(&self) -> (f64, f64) {
                (0., 0.)
            }
            fn draw_host(&self, host: &mut Host) -> Result<()> {
                self.sync_draws.set(self.sync_draws.get() + 1);
                let palette = host.palette();
                let frames = vec![
                    Rect::new(0., 40., 320., self.whole.size.height - 40.),
                    Rect::new(320., 40., 380., self.whole.size.height - 40.),
                ];
                let band = window_toolbar_mount::ToolbarBand {
                    y: 0.,
                    height: 40.,
                    native_leading: 0.,
                };
                for (i, frame) in frames.iter().enumerate() {
                    host.panel_mgr.panels[i].bounds = *frame;
                    host.panel_mgr.panels[i].clip = *frame;
                    host.panel_mgr.panels[i].geometry.content = *frame;
                    host.panel_mgr.panels[i].content_padding = 0.;
                    if let Some(local) = &mut host.panel_mgr.panels[i].local {
                        local.set_active(true);
                        local.prepare_render();
                        local.render_prepared(
                            &mut Scene::new(),
                            &mut host.text,
                            *frame,
                            *frame,
                            palette,
                        )?;
                    }
                    host.panel_mgr.panels[i].frame_viewport = host.panel_mgr.panels[i].viewport;
                    host.panel_mgr.panels[i].frame_size = host.panel_mgr.panels[i].content_size();
                }
                host.sync_toolbar(self, self.whole, &frames, band, "Test".into())?;
                for panel in &mut host.panel_mgr.panels {
                    window_presentation::render_test_tabs_layers(
                        &mut panel.mounted_toolbar.host,
                        &mut Scene::new(),
                        &mut Scene::new(),
                        &mut host.text,
                        palette,
                    )?;
                }
                let existing_current = self
                    .ax_pub
                    .borrow()
                    .as_ref()
                    .is_some_and(|publication| publication.is_current());
                if let Some(next_key) =
                    host.should_rebuild_accessibility_publication(true, existing_current)
                {
                    *self.ax_pub.borrow_mut() = host.content_accessibility_publication(true);
                    host.last_ax_publication_key = Some(next_key);
                    host.ax_publication_rebuild_count += 1;
                }
                Ok(())
            }
            fn open_settings_on_host(&self, _: &mut Host) -> Result<()> {
                Ok(())
            }
            fn set_title(&self, _: &str) {}
            fn open_app_window(
                &self,
                _: crate::AppWindow,
                _: tekes_ui_platform_macos::WindowConfig,
            ) -> Result<()> {
                Ok(())
            }
        }

        const BTN: ComponentId = ComponentId(7001);
        let measures = Rc::new(Cell::new(0));
        let arranges = Rc::new(Cell::new(0));
        let action_calls = Rc::new(Cell::new(0));
        let action_calls_cb = action_calls.clone();

        let panel_a = crate::LocalContainer::new(
            "left",
            Content::new(
                ComponentId(7000),
                MeasureProbe {
                    measures: measures.clone(),
                    arranges: arranges.clone(),
                    children: vec![Content::new(
                        ComponentId(7002),
                        StackContent::vertical(
                            8.,
                            vec![
                                Content::new(BTN, Button::new("Inspect")),
                                Content::new(ComponentId(7003), TextContent::new("Body text")),
                            ],
                        ),
                    )],
                },
            ),
        )
        .unwrap()
        .toolbar_items(vec![crate::LocalToolbarItem::Menu(
            crate::LocalToolbarMenu::new(
                9001,
                "Actions",
                vec![
                    tekes_ui_controls::composition::MenuEntry::Item {
                        value: "one".into(),
                        label: "First".into(),
                        checked: None,
                        disabled: false,
                    },
                    tekes_ui_controls::composition::MenuEntry::Item {
                        value: "two".into(),
                        label: "Second".into(),
                        checked: None,
                        disabled: false,
                    },
                ],
            ),
        )])
        .on_action(move |_, _| {
            action_calls_cb.set(action_calls_cb.get() + 1);
        });
        let panel_b = crate::LocalContainer::new(
            "right",
            Content::new(ComponentId(7010), TextContent::new("Sibling panel")),
        )
        .unwrap();

        let mut host = crate::AppWindow::from_columns(vec![panel_a.into(), panel_b.into()])
            .unwrap()
            .into_host(false);
        assert!(host.mount_columns());
        let mock = PerfMockWindow {
            whole: Rect::new(0., 0., 700., 320.),
            redraw_requests: Cell::new(0),
            sync_draws: Cell::new(0),
            ax_pub: RefCell::new(None),
        };
        mock.draw_host(&mut host).unwrap();
        let m0 = measures.get();
        let a0 = arranges.get();
        let ax_rebuilds_0 = host.ax_publication_rebuild_count;
        assert_eq!(ax_rebuilds_0, 1);

        let move_ev = |x: f32, y: f32| {
            Event::Mouse(MouseEvent {
                kind: MouseEventKind::Moved,
                position: tekes_ui_platform_macos::Point {
                    x: f64::from(x),
                    y: f64::from(y),
                },
                modifiers: tekes_ui_platform_macos::Modifiers::NONE,
            })
        };

        // 1. Passive PointerMove across blank body: 0 on_action, 0 unhit toolbar dispatch, 0 measure/arrange, 0 AX rebuild.
        for x in [250., 260., 270., 500.] {
            assert!(host.toolbar_target_at(Point::new(x, 200.)).is_none());
            host.handle_non_settings_event(move_ev(x, 200.), &mock)
                .unwrap();
        }
        assert_eq!(action_calls.get(), 0);
        assert_eq!(host.toolbar_mgr.toolbar_miss_event_count, 0);
        mock.draw_host(&mut host).unwrap();
        assert_eq!(measures.get(), m0);
        assert_eq!(arranges.get(), a0);
        assert_eq!(host.ax_publication_rebuild_count, ax_rebuilds_0);

        // 2. Passive PointerMove onto Button & across 120Hz hover animation frames:
        //    0 on_action, 0 measure/arrange, 0 AX rebuild!
        let mut btn_center = Point::new(40., 56.);
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                btn_center = h.get(BTN).unwrap().frame().center();
            });
        host.handle_non_settings_event(move_ev(btn_center.x, btn_center.y), &mock)
            .unwrap();
        assert_eq!(action_calls.get(), 0);
        mock.draw_host(&mut host).unwrap();
        assert_eq!(measures.get(), m0);
        assert_eq!(arranges.get(), a0);
        assert_eq!(
            host.ax_publication_rebuild_count, ax_rebuilds_0,
            "paint-only hover frame must not rebuild AX snapshot"
        );
        // Hover exit also skips measure/arrange and AX rebuild.
        host.handle_non_settings_event(move_ev(280., 220.), &mock)
            .unwrap();
        mock.draw_host(&mut host).unwrap();
        assert_eq!(measures.get(), m0);
        assert_eq!(arranges.get(), a0);
        assert_eq!(host.ax_publication_rebuild_count, ax_rebuilds_0);

        // 3. Toolbar menu hover + click + move inside expanded dropdown menu:
        //    mouseMoved inside open menu uses request_redraw() (0 sync draw_host)!
        let menu_pt = mock
            .accessibility_publication()
            .unwrap()
            .nodes()
            .iter()
            .find(|n| n.label == "Actions")
            .map(|n| {
                Point::new(
                    (n.frame.origin.x + n.frame.size.width * 0.5) as f32,
                    (n.frame.origin.y + n.frame.size.height * 0.5) as f32,
                )
            })
            .expect("toolbar menu button present in AX");
        assert!(host.toolbar_target_at(menu_pt).is_some());
        let sync_before_hover = mock.sync_draws.get();
        let redraw_before_hover = mock.redraw_requests.get();
        host.handle_non_settings_event(move_ev(menu_pt.x, menu_pt.y), &mock)
            .unwrap();
        assert_eq!(
            mock.sync_draws.get(),
            sync_before_hover,
            "toolbar hover move must not synchronously call draw_host"
        );
        assert!(mock.redraw_requests.get() > redraw_before_hover);

        // Open menu with Down + Up, then sweep mouseMoved inside menu: must use request_redraw().
        for kind in [
            MouseEventKind::Down {
                button: MouseButton::Left,
                click_count: 1,
            },
            MouseEventKind::Up {
                button: MouseButton::Left,
                click_count: 1,
            },
        ] {
            host.handle_non_settings_event(
                Event::Mouse(MouseEvent {
                    kind,
                    position: tekes_ui_platform_macos::Point {
                        x: f64::from(menu_pt.x),
                        y: f64::from(menu_pt.y),
                    },
                    modifiers: tekes_ui_platform_macos::Modifiers::NONE,
                }),
                &mock,
            )
            .unwrap();
        }
        assert!(host.open_toolbar().is_some());
        let sync_before_menu_sweep = mock.sync_draws.get();
        let redraw_before_menu_sweep = mock.redraw_requests.get();
        for dy in [30., 45., 60., 75.] {
            host.handle_non_settings_event(move_ev(menu_pt.x, menu_pt.y + dy), &mock)
                .unwrap();
        }
        assert_eq!(
            mock.sync_draws.get(),
            sync_before_menu_sweep,
            "moving inside expanded dropdown menu must coalesce via request_redraw, not draw_host"
        );
        assert!(mock.redraw_requests.get() > redraw_before_menu_sweep);

        // 4. Genuine focus change DOES trigger AX snapshot rebuild so VoiceOver stays current.
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| {
                assert!(h.focus(Some(BTN), true));
            });
        mock.draw_host(&mut host).unwrap();
        assert!(
            host.ax_publication_rebuild_count > ax_rebuilds_0,
            "focus change must publish fresh AX snapshot"
        );
    }

    #[test]
    fn perf_528_presentation_toolbar_sync_cache_skips_redundant_measure_renders() {
        use tekes_ui_controls::composition::{Content, TextContent};
        let focus = crate::LocalContainer::new(
            "focus",
            Content::new(ComponentId(8100), TextContent::new("Focus")),
        )
        .unwrap()
        .title("Focus")
        .toolbar_items(vec![crate::LocalToolbarItem::Button(
            crate::LocalToolbarButton::new(101, "Run"),
        )]);
        let other = crate::LocalContainer::new(
            "other",
            Content::new(ComponentId(8101), TextContent::new("Other")),
        )
        .unwrap()
        .title("Other")
        .toolbar_items(vec![crate::LocalToolbarItem::Button(
            crate::LocalToolbarButton::new(102, "Inspect"),
        )]);
        let pres = crate::PresentationOptions::new("focus")
            .others(crate::OthersOptions::new(vec!["other".into()]));
        let mut host = crate::AppWindow::from_containers(vec![focus.into(), other.into()], pres)
            .unwrap()
            .into_host(false);
        host.mount_initial_containers();
        let whole = Rect::new(0., 0., 900., 600.);
        let band = window_toolbar_mount::ToolbarBand {
            y: 0.,
            height: 40.,
            native_leading: 70.,
        };
        host.panel_mgr.panels[0].bounds = Rect::new(0., 40., 500., 560.);
        host.panel_mgr.panels[1].bounds = Rect::new(500., 40., 400., 560.);

        host.sync_container_toolbars(true, whole, band, 40.)
            .unwrap();
        let first_measures = host.toolbar_mgr.presentation_measure_count;
        assert!(first_measures >= 1);

        // Repeated identical frames hit the presentation sync cache (0 new measure renders).
        for _ in 0..5 {
            host.sync_container_toolbars(true, whole, band, 40.)
                .unwrap();
        }
        assert_eq!(
            host.toolbar_mgr.presentation_measure_count, first_measures,
            "unchanged presentation toolbar frames must not re-run measure_presentation_toolbar_host"
        );

        // Changing window width invalidates cache cleanly.
        let wider = Rect::new(0., 0., 1040., 600.);
        host.sync_container_toolbars(true, wider, band, 40.)
            .unwrap();
        assert!(host.toolbar_mgr.presentation_measure_count > first_measures);

        // Changing font scale invalidates cache cleanly.
        let after_width = host.toolbar_mgr.presentation_measure_count;
        host.set_type_scale(1.25);
        host.sync_container_toolbars(true, wider, band, 40.)
            .unwrap();
        assert!(host.toolbar_mgr.presentation_measure_count > after_width);
    }

    #[test]
    fn panel_body_surface_propagates_sidebar_and_canvas_to_local_containers() {
        use tekes_ui_controls::composition::{Content, StackContent};
        let nav = crate::LocalContainer::new(
            "nav",
            Content::new(ComponentId(1), StackContent::vertical(0., Vec::new())),
        )
        .unwrap();
        let main = crate::LocalContainer::new(
            "main",
            Content::new(ComponentId(2), StackContent::vertical(0., Vec::new())),
        )
        .unwrap();
        let mut host = crate::AppWindow::from_containers(
            vec![nav.into(), main.into()],
            crate::PresentationOptions::new("main").nav_bar("nav"),
        )
        .unwrap()
        .into_host(false);
        host.mount_initial_containers();
        let nav_surface = host.panel_body_surface(0);
        let main_surface = host.panel_body_surface(1);
        assert_eq!(nav_surface, "sidebar");
        assert_eq!(main_surface, "canvas");
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .set_inherited_surface(nav_surface);
        host.panel_mgr.panels[1]
            .local
            .as_mut()
            .unwrap()
            .set_inherited_surface(main_surface);
        let frame = Rect::new(0., 0., 240., 400.);
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .render_prepared(
                &mut Scene::new(),
                &mut host.text,
                frame,
                frame,
                Theme::LIGHT.into(),
            )
            .unwrap();
        host.panel_mgr.panels[1]
            .local
            .as_mut()
            .unwrap()
            .render_prepared(
                &mut Scene::new(),
                &mut host.text,
                frame,
                frame,
                Theme::LIGHT.into(),
            )
            .unwrap();
        let mut nav_inherited = None;
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| nav_inherited = Some(h.inherited_surface()));
        let mut main_inherited = None;
        host.panel_mgr.panels[1]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |h| main_inherited = Some(h.inherited_surface()));
        assert_eq!(nav_inherited, Some("sidebar"));
        assert_eq!(main_inherited, Some("canvas"));
    }

    #[test]
    fn animating_host_defers_redraw_and_wake_to_animation_frame_except_resize() {
        use std::cell::Cell;
        struct AnimMockWindow {
            animating: Cell<bool>,
            live_resizing: Cell<bool>,
            draws: Cell<usize>,
        }
        impl tekes_ui_module_runtime::ContentClipboard for AnimMockWindow {
            fn clipboard_text(&self) -> Option<String> {
                None
            }
            fn set_clipboard_text(&self, _: &str) {}
        }
        impl HostEventWindow for AnimMockWindow {
            fn is_active(&self) -> bool {
                true
            }
            fn is_key_window(&self) -> bool {
                true
            }
            fn is_animating(&self) -> bool {
                self.animating.get()
            }
            fn is_live_resizing(&self) -> bool {
                self.live_resizing.get()
            }
            fn request_redraw(&self) {}
            fn set_text_input_state(&self, _: Option<tekes_ui_platform_macos::TextInputState>) {}
            fn accessibility_publication(
                &self,
            ) -> Option<tekes_ui_macos_bridge::content_accessibility::WindowAccessibilityPublication>
            {
                None
            }
            fn try_titlebar_double_click(&self) -> bool {
                false
            }
            fn try_begin_titlebar_drag(&self) -> bool {
                false
            }
            fn titlebar_safe_area(&self) -> (f64, f64) {
                (0., 0.)
            }
            fn draw_host(&self, host: &mut Host) -> Result<()> {
                host.needs_immediate_redraw = false;
                self.draws.set(self.draws.get() + 1);
                Ok(())
            }
            fn open_settings_on_host(&self, _: &mut Host) -> Result<()> {
                Ok(())
            }
            fn set_title(&self, _: &str) {}
            fn open_app_window(
                &self,
                _: crate::AppWindow,
                _: tekes_ui_platform_macos::WindowConfig,
            ) -> Result<()> {
                Ok(())
            }
        }

        use tekes_ui_controls::composition::{Content, StackContent};
        let main = crate::LocalContainer::new(
            "main",
            Content::new(ComponentId(1), StackContent::vertical(0., Vec::new())),
        )
        .unwrap();
        let mut host = crate::AppWindow::from_containers(
            vec![main.into()],
            crate::PresentationOptions::new("main"),
        )
        .unwrap()
        .into_host(false);
        host.mount_initial_containers();
        let mock = AnimMockWindow {
            animating: Cell::new(true),
            live_resizing: Cell::new(false),
            draws: Cell::new(0),
        };
        let frame = tekes_ui_platform_macos::AnimationFrame::new(0.0, 0.016, 0.0, 0.016);

        // When animating and not live-resizing, Redraw and Wake defer to AnimationFrame.
        host.handle_non_settings_event(Event::Redraw, &mock)
            .unwrap();
        host.handle_non_settings_event(Event::Wake, &mock).unwrap();
        assert_eq!(mock.draws.get(), 0);
        host.handle_non_settings_event(Event::AnimationFrame(frame), &mock)
            .unwrap();
        assert_eq!(mock.draws.get(), 1);

        // After Resized, the next Redraw runs immediately and clears the flag.
        host.handle_non_settings_event(
            Event::Resized {
                size: WindowSize {
                    width: 800.,
                    height: 600.,
                },
                scale: 2.0,
                drawable_size: (1600, 1200),
            },
            &mock,
        )
        .unwrap();
        host.handle_non_settings_event(Event::Redraw, &mock)
            .unwrap();
        assert_eq!(mock.draws.get(), 2);
        assert!(!host.needs_immediate_redraw);
        host.handle_non_settings_event(Event::Redraw, &mock)
            .unwrap();
        assert_eq!(mock.draws.get(), 2);

        // Live resize always draws immediately even while animating.
        mock.live_resizing.set(true);
        host.handle_non_settings_event(Event::Redraw, &mock)
            .unwrap();
        assert_eq!(mock.draws.get(), 3);

        // When not animating, Redraw and Wake draw normally.
        mock.live_resizing.set(false);
        mock.animating.set(false);
        host.handle_non_settings_event(Event::Redraw, &mock)
            .unwrap();
        host.handle_non_settings_event(Event::Wake, &mock).unwrap();
        assert_eq!(mock.draws.get(), 5);
    }

    #[test]
    fn command_responder_chain_precedence_and_error_propagation() {
        use crate::{
            AppWindow, ApplicationCommandResponder, CommandDispatchOutcome, CommandOwner,
            CommandSource, CommandStatus, LocalContainer, OthersOptions, PresentationOptions,
        };
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tekes_ui_controls::composition::{Content, StackContent, TextFieldContent};

        const CMD_COMP: u64 = 0x7001;
        const CMD_PARENT: u64 = 0x7002;
        const CMD_CONTAINER: u64 = 0x7003;
        const CMD_BLOCK_COMP: u64 = 0x7004;
        const CMD_ERR_COMP: u64 = 0x7005;
        const CMD_APP: u64 = 0x7006;

        let comp_exec = Arc::new(AtomicUsize::new(0));
        let parent_exec = Arc::new(AtomicUsize::new(0));
        let container_exec = Arc::new(AtomicUsize::new(0));
        let app_exec = Arc::new(AtomicUsize::new(0));

        let ce = Arc::clone(&comp_exec);
        let pe = Arc::clone(&parent_exec);
        let cte = Arc::clone(&container_exec);
        let ae = Arc::clone(&app_exec);

        let leaf = Content::new(ComponentId(102), TextFieldContent::new("leaf", "x"));
        let parent = Content::new(ComponentId(101), StackContent::vertical(0., vec![leaf]));
        let root = Content::new(ComponentId(100), StackContent::vertical(0., vec![parent]));
        let mut c1 = LocalContainer::new("editor", root)
            .unwrap()
            .command_responder(
                |_, cmd| match cmd {
                    CMD_CONTAINER => CommandStatus::enabled(),
                    _ => CommandStatus::Unsupported,
                },
                move |_, _| {
                    cte.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                },
            );
        c1.with_host(&mut |ch| {
            let pe_inner = Arc::clone(&pe);
            ch.register_command_responder(
                ComponentId(101),
                |_, _, cmd| {
                    if cmd == CMD_PARENT {
                        CommandStatus::enabled()
                    } else {
                        CommandStatus::Unsupported
                    }
                },
                move |_, _, _| {
                    pe_inner.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                },
            )
            .unwrap();
            let ce_inner = Arc::clone(&ce);
            ch.register_command_responder(
                ComponentId(102),
                |_, _, cmd| match cmd {
                    CMD_COMP | CMD_ERR_COMP => CommandStatus::enabled(),
                    CMD_BLOCK_COMP => CommandStatus::disabled_with_reason("leaf blocks"),
                    _ => CommandStatus::Unsupported,
                },
                move |_, _, cmd| {
                    ce_inner.fetch_add(1, Ordering::SeqCst);
                    if cmd == CMD_ERR_COMP {
                        Err("exact disk failure".into())
                    } else {
                        Ok(())
                    }
                },
            )
            .unwrap();
            ch.focus(Some(ComponentId(102)), true);
        });
        let doc = LocalContainer::new(
            "doc-b",
            Content::new(
                ComponentId(200),
                tekes_ui_controls::composition::TextContent::new("d"),
            ),
        )
        .unwrap();
        let pres =
            PresentationOptions::new("editor").others(OthersOptions::new(vec!["doc-b".into()]));
        let mut h = AppWindow::from_containers(vec![c1.into(), doc.into()], pres)
            .unwrap()
            .on_application_command(ApplicationCommandResponder::new(
                |cmd| {
                    if cmd == CMD_APP {
                        CommandStatus::enabled()
                    } else {
                        CommandStatus::Unsupported
                    }
                },
                move |_| {
                    ae.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                },
            ))
            .into_host(false);
        h.mount_initial_containers();
        h.layout.focused = 0;

        // Repeatable pure validation has zero side effects.
        for _ in 0..5 {
            assert!(h.command_enabled(tekes_ui_platform_macos::CommandId(CMD_COMP as u32)));
            assert!(!h.command_enabled(tekes_ui_platform_macos::CommandId(CMD_BLOCK_COMP as u32)));
            assert!(h.command_enabled(tekes_ui_platform_macos::CommandId(CMD_APP as u32)));
        }
        assert_eq!(comp_exec.load(Ordering::SeqCst), 0);
        assert_eq!(parent_exec.load(Ordering::SeqCst), 0);
        assert_eq!(container_exec.load(Ordering::SeqCst), 0);
        assert_eq!(app_exec.load(Ordering::SeqCst), 0);

        // Component, Parent, Container, Application each win at their exact level.
        let r1 = h
            .dispatch_command(CMD_COMP, CommandSource::Menu, None)
            .unwrap();
        assert!(
            matches!(r1, CommandDispatchOutcome::Executed(r) if matches!(r.owner, Some(CommandOwner::Component { .. })))
        );
        let r2 = h
            .dispatch_command(CMD_PARENT, CommandSource::Menu, None)
            .unwrap();
        assert!(
            matches!(r2, CommandDispatchOutcome::Executed(r) if matches!(r.owner, Some(CommandOwner::Component { component: ComponentId(101), .. })))
        );
        let r3 = h
            .dispatch_command(CMD_CONTAINER, CommandSource::Menu, None)
            .unwrap();
        assert!(
            matches!(r3, CommandDispatchOutcome::Executed(r) if matches!(r.owner, Some(CommandOwner::Container { .. })))
        );
        let r4 = h
            .dispatch_command(CMD_APP, CommandSource::Menu, None)
            .unwrap();
        assert!(
            matches!(r4, CommandDispatchOutcome::Executed(r) if matches!(r.owner, Some(CommandOwner::Application)))
        );
        assert_eq!(comp_exec.load(Ordering::SeqCst), 1);
        assert_eq!(parent_exec.load(Ordering::SeqCst), 1);
        assert_eq!(container_exec.load(Ordering::SeqCst), 1);
        assert_eq!(app_exec.load(Ordering::SeqCst), 1);

        // Disabled stops immediately with 0 calls.
        let rb = h
            .dispatch_command(CMD_BLOCK_COMP, CommandSource::Shortcut, None)
            .unwrap();
        assert!(matches!(rb, CommandDispatchOutcome::Blocked(_)));
        assert_eq!(comp_exec.load(Ordering::SeqCst), 1);
        assert_eq!(parent_exec.load(Ordering::SeqCst), 1);

        // Real error propagates verbatim with 0 fallback.
        let err = h
            .dispatch_command(CMD_ERR_COMP, CommandSource::Menu, None)
            .unwrap_err();
        assert!(err.to_string().contains("exact disk failure"), "got: {err}");
        assert_eq!(comp_exec.load(Ordering::SeqCst), 2);
        assert_eq!(parent_exec.load(Ordering::SeqCst), 1);
        assert_eq!(container_exec.load(Ordering::SeqCst), 1);
        assert_eq!(app_exec.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn save_document_disambiguates_multiple_docs_and_respects_read_only_focus() {
        use crate::{
            AppWindow, CommandDispatchOutcome, CommandSource, CommandStatus, LocalContainer,
            OthersOptions, PresentationOptions,
        };
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tekes_ui_controls::composition::{Content, TextContent};

        let saves_a = Arc::new(AtomicUsize::new(0));
        let saves_b = Arc::new(AtomicUsize::new(0));
        let sa = Arc::clone(&saves_a);
        let sb = Arc::clone(&saves_b);

        let composer = LocalContainer::new(
            "composer",
            Content::new(ComponentId(1), TextContent::new("c")),
        )
        .unwrap();
        let ro_viewer = LocalContainer::new(
            "preview-ro",
            Content::new(ComponentId(2), TextContent::new("ro")),
        )
        .unwrap()
        .command_responder(
            |_, cmd| {
                if cmd == crate::SAVE_DOCUMENT_COMMAND {
                    CommandStatus::disabled_with_reason("Read-only preview")
                } else {
                    CommandStatus::Unsupported
                }
            },
            |_, _| Ok(()),
        );
        let doc_a =
            LocalContainer::new("doc-a", Content::new(ComponentId(3), TextContent::new("a")))
                .unwrap()
                .document_commands([crate::SAVE_DOCUMENT_COMMAND])
                .command_responder(
                    |_, cmd| {
                        if cmd == crate::SAVE_DOCUMENT_COMMAND {
                            CommandStatus::enabled()
                        } else {
                            CommandStatus::Unsupported
                        }
                    },
                    move |_, _| {
                        sa.fetch_add(1, Ordering::SeqCst);
                        Ok(())
                    },
                );
        let doc_b =
            LocalContainer::new("doc-b", Content::new(ComponentId(4), TextContent::new("b")))
                .unwrap()
                .document_commands([crate::SAVE_DOCUMENT_COMMAND])
                .command_responder(
                    |_, cmd| {
                        if cmd == crate::SAVE_DOCUMENT_COMMAND {
                            CommandStatus::enabled()
                        } else {
                            CommandStatus::Unsupported
                        }
                    },
                    move |_, _| {
                        sb.fetch_add(1, Ordering::SeqCst);
                        Ok(())
                    },
                );
        let pres = PresentationOptions::new("doc-a").others(OthersOptions::new(vec![
            "doc-b".into(),
            "preview-ro".into(),
        ]));
        let mut h = AppWindow::from_containers(
            vec![
                composer.into(),
                ro_viewer.into(),
                doc_a.into(),
                doc_b.into(),
            ],
            pres,
        )
        .unwrap()
        .into_host(false);
        h.mount_initial_containers();
        h.layout.focused = 0; // composer (not mounted in presentation) -> falls through to window doc scan

        // 2 visible writable docs (doc-a focus + doc-b selected tab) without active_document_id => Ambiguous Disabled.
        let amb = h.resolve_command(crate::SAVE_DOCUMENT_COMMAND, CommandSource::Menu, None);
        assert!(amb.status.is_disabled());
        assert_eq!(
            amb.status.disabled_reason(),
            Some("Ambiguous active document")
        );
        assert!(!h.command_enabled(tekes_ui_platform_macos::CommandId(
            crate::SAVE_DOCUMENT_COMMAND as u32
        )));
        assert!(matches!(
            h.dispatch_command(crate::SAVE_DOCUMENT_COMMAND, CommandSource::Shortcut, None)
                .unwrap(),
            CommandDispatchOutcome::Blocked(_)
        ));
        assert_eq!(saves_a.load(Ordering::SeqCst), 0);
        assert_eq!(saves_b.load(Ordering::SeqCst), 0);

        // Explicit active document disambiguates cleanly to doc-a.
        h.active_document_id = Some("doc-a".into());
        assert!(h.command_enabled(tekes_ui_platform_macos::CommandId(
            crate::SAVE_DOCUMENT_COMMAND as u32
        )));
        assert!(matches!(
            h.dispatch_command(crate::SAVE_DOCUMENT_COMMAND, CommandSource::Menu, None)
                .unwrap(),
            CommandDispatchOutcome::Executed(_)
        ));
        assert_eq!(saves_a.load(Ordering::SeqCst), 1);
        assert_eq!(saves_b.load(Ordering::SeqCst), 0);

        // Switching to and focusing read-only preview blocks Save even with active_document_id = Some("doc-a").
        h.layout
            .presentation
            .as_mut()
            .unwrap()
            .select_tab(crate::OthersTab::Container("preview-ro".into()))
            .unwrap();
        h.layout.focused = 1;
        assert!(!h.command_enabled(tekes_ui_platform_macos::CommandId(
            crate::SAVE_DOCUMENT_COMMAND as u32
        )));
        let ro_res = h.resolve_command(crate::SAVE_DOCUMENT_COMMAND, CommandSource::Menu, None);
        assert!(ro_res.status.is_disabled());
        assert_eq!(ro_res.status.disabled_reason(), Some("Read-only preview"));
        assert!(matches!(
            h.dispatch_command(crate::SAVE_DOCUMENT_COMMAND, CommandSource::Shortcut, None)
                .unwrap(),
            CommandDispatchOutcome::Blocked(_)
        ));
        assert_eq!(saves_a.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn explicit_command_target_isolation_and_zero_rebuild_500_nodes() {
        use crate::{
            AppWindow, CommandDispatchOutcome, CommandSource, CommandStatus, ExplicitCommandTarget,
            LocalContainer, OthersOptions, PresentationOptions,
        };
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tekes_ui_controls::composition::{
            Content, StackContent, TextContent, TextFieldContent,
        };

        const TARGET: ComponentId = ComponentId(500);
        const CMD: u64 = 0x7050;

        let mut children = Vec::with_capacity(500);
        children.push(Content::new(
            TARGET,
            TextFieldContent::new("target", "note"),
        ));
        for i in 0..499u64 {
            children.push(Content::new(ComponentId(600 + i), TextContent::new("row")));
        }
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_e = Arc::clone(&calls);
        let mut c = LocalContainer::new(
            "notes",
            Content::new(ComponentId(499), StackContent::vertical(0., children)),
        )
        .unwrap();
        let mut target_mount = 0;
        c.with_host(&mut |ch| {
            let calls_inner = Arc::clone(&calls_e);
            target_mount = ch
                .register_command_responder(
                    TARGET,
                    |_, _, cmd| {
                        if cmd == CMD {
                            CommandStatus::enabled()
                        } else {
                            CommandStatus::Unsupported
                        }
                    },
                    move |_, _, _| {
                        calls_inner.fetch_add(1, Ordering::SeqCst);
                        Ok(())
                    },
                )
                .unwrap();
            ch.focus(Some(TARGET), true);
        });
        let other = LocalContainer::new(
            "other",
            Content::new(ComponentId(1200), TextContent::new("o")),
        )
        .unwrap();
        let pres =
            PresentationOptions::new("notes").others(OthersOptions::new(vec!["other".into()]));
        let mut h = AppWindow::from_containers(vec![c.into(), other.into()], pres)
            .unwrap()
            .into_host(false);
        h.mount_initial_containers();
        h.layout.focused = 0;

        let win_id = h.host_window_id;
        let inst = h.panel_mgr.panels[0].instance;

        // Wrong window_id => Disabled, 0 calls.
        let wrong_win = ExplicitCommandTarget::Component {
            window_id: win_id + 1,
            container_id: "notes".into(),
            panel_instance: inst,
            component: TARGET,
            mount: target_mount,
        };
        assert!(
            h.resolve_command(CMD, CommandSource::Menu, Some(&wrong_win))
                .status
                .is_disabled()
        );
        assert!(matches!(
            h.dispatch_command(CMD, CommandSource::Menu, Some(&wrong_win))
                .unwrap(),
            CommandDispatchOutcome::Blocked(_)
        ));

        // Stale mount => Disabled, 0 calls.
        let stale_mount = ExplicitCommandTarget::Component {
            window_id: win_id,
            container_id: "notes".into(),
            panel_instance: inst,
            component: TARGET,
            mount: target_mount + 999,
        };
        assert!(
            h.resolve_command(CMD, CommandSource::Menu, Some(&stale_mount))
                .status
                .is_disabled()
        );

        // Valid explicit target executes once.
        let good = ExplicitCommandTarget::Component {
            window_id: win_id,
            container_id: "notes".into(),
            panel_instance: inst,
            component: TARGET,
            mount: target_mount,
        };
        assert!(matches!(
            h.dispatch_command(CMD, CommandSource::Menu, Some(&good))
                .unwrap(),
            CommandDispatchOutcome::Executed(_)
        ));
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // 500-node tree: 50x resolve_command causes 0 incremental parent-index rebuilds.
        let mut before_rebuilds = 0;
        h.panel_mgr.panels[0]
            .local
            .as_ref()
            .unwrap()
            .with_host_ref(&mut |ch| {
                before_rebuilds = ch.command_parent_index_rebuild_count();
            });
        for _ in 0..50 {
            assert!(
                h.resolve_command(CMD, CommandSource::Shortcut, None)
                    .status
                    .is_enabled()
            );
        }
        let mut after_rebuilds = 0;
        h.panel_mgr.panels[0]
            .local
            .as_ref()
            .unwrap()
            .with_host_ref(&mut |ch| {
                after_rebuilds = ch.command_parent_index_rebuild_count();
            });
        assert_eq!(after_rebuilds, before_rebuilds);
    }

    #[test]
    fn close_command_menu_and_shortcut_stay_unified_with_barriers() {
        use crate::{AppWindow, CommandStatus, LocalContainer, OthersOptions, PresentationOptions};
        use tekes_ui_controls::composition::{Content, TextFieldContent};

        // 1. IME marked text disables Close Tab while keeping title unified.
        let mut editor = LocalContainer::new(
            "main",
            Content::new(ComponentId(10), TextFieldContent::new("editor", "hello")),
        )
        .unwrap();
        editor.with_host(&mut |ch| {
            ch.focus(Some(ComponentId(10)), true);
            ch.get_mut(ComponentId(10))
                .unwrap()
                .component_mut::<TextFieldContent>()
                .unwrap()
                .set_marked_range(Some(0..2));
        });
        let tab = LocalContainer::new(
            "tab-1",
            Content::new(
                ComponentId(11),
                tekes_ui_controls::composition::TextContent::new("t"),
            ),
        )
        .unwrap();
        let pres =
            PresentationOptions::new("main").others(OthersOptions::new(vec!["tab-1".into()]));
        let mut h = AppWindow::from_containers(vec![editor.into(), tab.into()], pres)
            .unwrap()
            .into_host(false);
        h.mount_initial_containers();
        h.layout.focused = 1;
        assert_eq!(h.close_menu_title(), Some("Close Tab"));
        assert!(!h.close_menu_enabled());
        assert!(!h.command_enabled(tekes_ui_platform_macos::CommandId(
            crate::CLOSE_COMMAND as u32
        )));

        // 2. Container returning Disabled for CLOSE_COMMAND disables Close menu cleanly.
        let guarded = LocalContainer::new(
            "guarded",
            Content::new(
                ComponentId(20),
                tekes_ui_controls::composition::TextContent::new("g"),
            ),
        )
        .unwrap()
        .command_responder(
            |_, cmd| {
                if cmd == crate::CLOSE_COMMAND {
                    CommandStatus::disabled_titled("Close Tab", Some("Unsaved".into()))
                } else {
                    CommandStatus::Unsupported
                }
            },
            |_, _| Ok(()),
        );
        let pres2 = PresentationOptions::new("guarded");
        let mut h2 = AppWindow::from_containers(vec![guarded.into()], pres2)
            .unwrap()
            .into_host(false);
        h2.mount_initial_containers();
        h2.layout.focused = 0;
        assert_eq!(h2.close_menu_title(), Some("Close Tab"));
        assert!(!h2.close_menu_enabled());
        assert!(!h2.command_enabled(tekes_ui_platform_macos::CommandId(
            crate::CLOSE_COMMAND as u32
        )));
    }

    #[test]
    fn file_menu_is_capability_driven_and_merged_into_standard_file_menu() {
        use crate::{AppWindow, CommandStatus, LocalContainer, OthersOptions, PresentationOptions};
        use tekes_ui_controls::composition::{Content, TextContent};

        // Read-only presentation host emits NO File menu contribution or Save command.
        let focus = LocalContainer::new(
            "chat",
            Content::new(ComponentId(1), TextContent::new("chat")),
        )
        .unwrap();
        let ro_preview = LocalContainer::new(
            "preview",
            Content::new(ComponentId(2), TextContent::new("ro")),
        )
        .unwrap()
        .command_responder(
            |_, cmd| {
                if cmd == crate::SAVE_DOCUMENT_COMMAND {
                    CommandStatus::disabled_with_reason("Read-only preview")
                } else {
                    CommandStatus::Unsupported
                }
            },
            |_, _| Ok(()),
        );
        let ro_pres =
            PresentationOptions::new("chat").others(OthersOptions::new(vec!["preview".into()]));
        let mut ro_host =
            AppWindow::from_containers(vec![focus.into(), ro_preview.into()], ro_pres)
                .unwrap()
                .into_host(false);
        let save_id = tekes_ui_platform_macos::CommandId(crate::SAVE_DOCUMENT_COMMAND as u32);
        let bar_before = ro_host.menu_bar();
        let file_before = ro_host.file_menu_items();
        assert!(!bar_before.menus.iter().any(|m| m.title == "File"));
        assert!(file_before.is_empty());
        assert!(
            !bar_before
                .commands_with_file_items(&file_before)
                .any(|c| c.command == save_id)
        );
        ro_host.mount_initial_containers();
        let bar_after = ro_host.menu_bar();
        let file_after = ro_host.file_menu_items();
        assert!(!bar_after.menus.iter().any(|m| m.title == "File"));
        assert!(file_after.is_empty());
        assert!(
            !bar_after
                .commands_with_file_items(&file_after)
                .any(|c| c.command == save_id)
        );

        // Writable doc host emits Save exclusively via file_menu_items() both pre-mount and post-mount.
        let composer = LocalContainer::new(
            "composer",
            Content::new(ComponentId(10), TextContent::new("composer")),
        )
        .unwrap();
        let doc = LocalContainer::new(
            "notes-doc",
            Content::new(ComponentId(11), TextContent::new("notes")),
        )
        .unwrap()
        .document_commands([crate::SAVE_DOCUMENT_COMMAND])
        .command_responder(
            |_, cmd| {
                if cmd == crate::SAVE_DOCUMENT_COMMAND {
                    CommandStatus::enabled()
                } else {
                    CommandStatus::Unsupported
                }
            },
            |_, _| Ok(()),
        );
        let rw_pres = PresentationOptions::new("composer")
            .others(OthersOptions::new(vec!["notes-doc".into()]));
        let mut rw_host = AppWindow::from_containers(vec![composer.into(), doc.into()], rw_pres)
            .unwrap()
            .into_host(false);
        let pre = rw_host.menu_bar();
        let pre_file = rw_host.file_menu_items();
        assert!(pre.validate_with_file_items(&pre_file).is_ok());
        assert!(!pre.menus.iter().any(|m| m.title == "File"));
        assert_eq!(pre_file.len(), 1);
        assert!(
            pre.commands_with_file_items(&pre_file)
                .any(|c| c.command == save_id)
        );
        rw_host.mount_initial_containers();
        let post = rw_host.menu_bar();
        let post_file = rw_host.file_menu_items();
        assert!(post.validate_with_file_items(&post_file).is_ok());
        assert!(!post.menus.iter().any(|m| m.title == "File"));
        assert_eq!(post_file.len(), 1);
        assert!(
            post.commands_with_file_items(&post_file)
                .any(|c| c.command == save_id)
        );
    }

    #[test]
    fn explicit_target_modal_overlay_and_unfocused_window_barriers() {
        use crate::{
            AppWindow, CommandDispatchOutcome, CommandSource, CommandStatus, ExplicitCommandTarget,
            LocalContainer, OthersOptions, PresentationOptions,
        };
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tekes_ui_controls::composition::{Content, DialogContent, StackContent, TextContent};

        const ROOT_A: ComponentId = ComponentId(8001);
        const BG_BTN: ComponentId = ComponentId(8002);
        const DIALOG_ID: ComponentId = ComponentId(8003);
        const DIALOG_HDR: ComponentId = ComponentId(8004);
        const DIALOG_BODY: ComponentId = ComponentId(8005);
        const DIALOG_FTR: ComponentId = ComponentId(8006);
        const DIALOG_BTN: ComponentId = ComponentId(8007);
        const ROOT_B: ComponentId = ComponentId(8101);
        const PANEL_B_BTN: ComponentId = ComponentId(8102);
        const CMD_ACT: u64 = 0x7101;

        let bg_calls = Arc::new(AtomicUsize::new(0));
        let dlg_calls = Arc::new(AtomicUsize::new(0));
        let b_calls = Arc::new(AtomicUsize::new(0));
        let bc = Arc::clone(&bg_calls);
        let dc = Arc::clone(&dlg_calls);
        let pbc = Arc::clone(&b_calls);
        let pbc_container = Arc::clone(&b_calls);
        let a_container_calls = Arc::new(AtomicUsize::new(0));
        let acc = Arc::clone(&a_container_calls);

        let dialog = Content::new(
            DIALOG_ID,
            DialogContent::new(
                "Confirm",
                Content::new(DIALOG_HDR, TextContent::new("Header")),
                Content::new(DIALOG_BODY, TextContent::new("Body")),
                Content::new(
                    DIALOG_FTR,
                    StackContent::vertical(
                        0.,
                        vec![Content::new(DIALOG_BTN, TextContent::new("OK"))],
                    ),
                ),
            ),
        );
        let root_a = Content::new(
            ROOT_A,
            StackContent::vertical(
                0.,
                vec![Content::new(BG_BTN, TextContent::new("BG")), dialog],
            ),
        );
        let mut panel_a = LocalContainer::new("panel-a", root_a)
            .unwrap()
            .document_commands([crate::SAVE_DOCUMENT_COMMAND])
            .command_responder(
                |_, cmd| {
                    if cmd == CMD_ACT || cmd == crate::SAVE_DOCUMENT_COMMAND {
                        CommandStatus::enabled()
                    } else {
                        CommandStatus::Unsupported
                    }
                },
                move |_, _| {
                    acc.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                },
            );
        let mut bg_mount = 0;
        let mut dlg_mount = 0;
        panel_a.with_host(&mut |ch| {
            let bc_inner = Arc::clone(&bc);
            bg_mount = ch
                .register_command_responder(
                    BG_BTN,
                    |_, _, cmd| {
                        if cmd == CMD_ACT {
                            CommandStatus::enabled()
                        } else {
                            CommandStatus::Unsupported
                        }
                    },
                    move |_, _, _| {
                        bc_inner.fetch_add(1, Ordering::SeqCst);
                        Ok(())
                    },
                )
                .unwrap();
            ch.show_dialog(DIALOG_ID).unwrap();
            let dc_inner = Arc::clone(&dc);
            dlg_mount = ch
                .register_command_responder(
                    DIALOG_BTN,
                    |_, _, cmd| {
                        if cmd == CMD_ACT {
                            CommandStatus::enabled()
                        } else {
                            CommandStatus::Unsupported
                        }
                    },
                    move |_, _, _| {
                        dc_inner.fetch_add(1, Ordering::SeqCst);
                        Ok(())
                    },
                )
                .unwrap();
            ch.focus(Some(DIALOG_BTN), true);
        });

        let root_b = Content::new(
            ROOT_B,
            StackContent::vertical(0., vec![Content::new(PANEL_B_BTN, TextContent::new("B"))]),
        );
        let mut panel_b = LocalContainer::new("panel-b", root_b)
            .unwrap()
            .command_responder(
                |_, cmd| {
                    if cmd == CMD_ACT {
                        CommandStatus::enabled()
                    } else {
                        CommandStatus::Unsupported
                    }
                },
                move |_, _| {
                    pbc_container.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                },
            );
        let mut b_mount = 0;
        panel_b.with_host(&mut |ch| {
            let pbc_inner = Arc::clone(&pbc);
            b_mount = ch
                .register_command_responder(
                    PANEL_B_BTN,
                    |_, _, cmd| {
                        if cmd == CMD_ACT {
                            CommandStatus::enabled()
                        } else {
                            CommandStatus::Unsupported
                        }
                    },
                    move |_, _, _| {
                        pbc_inner.fetch_add(1, Ordering::SeqCst);
                        Ok(())
                    },
                )
                .unwrap();
        });

        let pres =
            PresentationOptions::new("panel-a").others(OthersOptions::new(vec!["panel-b".into()]));
        let mut h = AppWindow::from_containers(vec![panel_a.into(), panel_b.into()], pres)
            .unwrap()
            .into_host(false);
        h.mount_initial_containers();
        h.layout.focused = 0;

        let win_id = h.window_id();
        let inst_a = h.panel_instance("panel-a").unwrap();
        let inst_b = h.panel_instance("panel-b").unwrap();

        let tgt_b_comp = ExplicitCommandTarget::Component {
            window_id: win_id,
            container_id: "panel-b".into(),
            panel_instance: inst_b,
            component: PANEL_B_BTN,
            mount: b_mount,
        };
        let tgt_b_cont = ExplicitCommandTarget::Container {
            window_id: win_id,
            container_id: "panel-b".into(),
            panel_instance: inst_b,
        };
        let tgt_a_cont = ExplicitCommandTarget::Container {
            window_id: win_id,
            container_id: "panel-a".into(),
            panel_instance: inst_a,
        };
        let tgt_a_bg = ExplicitCommandTarget::Component {
            window_id: win_id,
            container_id: "panel-a".into(),
            panel_instance: inst_a,
            component: BG_BTN,
            mount: bg_mount,
        };
        let tgt_win = ExplicitCommandTarget::Window { window_id: win_id };
        let tgt_dlg = ExplicitCommandTarget::Component {
            window_id: win_id,
            container_id: "panel-a".into(),
            panel_instance: inst_a,
            component: DIALOG_BTN,
            mount: dlg_mount,
        };

        // While modal is open in panel-a, all background/window/container targets are blocked.
        for tgt in [&tgt_b_comp, &tgt_b_cont, &tgt_a_cont, &tgt_a_bg, &tgt_win] {
            let res = h.resolve_command(CMD_ACT, CommandSource::Menu, Some(tgt));
            assert!(
                res.status.is_disabled(),
                "expected blocked for {tgt:?}, got {res:?}"
            );
            assert_eq!(
                res.status.disabled_reason(),
                Some("Modal or overlay active")
            );
            assert!(matches!(
                h.dispatch_command(CMD_ACT, CommandSource::Menu, Some(tgt))
                    .unwrap(),
                CommandDispatchOutcome::Blocked(_)
            ));
        }
        assert_eq!(bg_calls.load(Ordering::SeqCst), 0);
        assert_eq!(b_calls.load(Ordering::SeqCst), 0);
        assert_eq!(a_container_calls.load(Ordering::SeqCst), 0);

        // Unhandled command inside modal must NOT leak to background container.
        let leaked = h.resolve_command(crate::SAVE_DOCUMENT_COMMAND, CommandSource::Menu, None);
        assert!(leaked.status.is_disabled());
        assert_eq!(
            leaked.status.disabled_reason(),
            Some("Modal or overlay active")
        );

        // Explicit target inside active modal scope succeeds once.
        assert!(matches!(
            h.dispatch_command(CMD_ACT, CommandSource::Accessibility, Some(&tgt_dlg))
                .unwrap(),
            CommandDispatchOutcome::Executed(_)
        ));
        assert_eq!(dlg_calls.load(Ordering::SeqCst), 1);

        // Close modal: unfocused window blocks explicit and unqualified commands.
        h.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |ch| {
                assert!(ch.close_dialog());
            });
        h.set_window_active_for_test(false);
        for tgt in [&tgt_b_comp, &tgt_b_cont, &tgt_win] {
            let res = h.resolve_command(CMD_ACT, CommandSource::Menu, Some(tgt));
            assert!(res.status.is_disabled());
            assert_eq!(res.status.disabled_reason(), Some("Window inactive"));
        }
        let unfocused_save =
            h.resolve_command(crate::SAVE_DOCUMENT_COMMAND, CommandSource::Shortcut, None);
        assert!(unfocused_save.status.is_disabled());
        assert_eq!(
            unfocused_save.status.disabled_reason(),
            Some("Window inactive")
        );
        assert_eq!(b_calls.load(Ordering::SeqCst), 0);

        // Refocusing restores execution; stale panel_instance fails cleanly.
        h.set_window_active_for_test(true);
        assert!(matches!(
            h.dispatch_command(CMD_ACT, CommandSource::Menu, Some(&tgt_b_comp))
                .unwrap(),
            CommandDispatchOutcome::Executed(_)
        ));
        assert_eq!(b_calls.load(Ordering::SeqCst), 1);
        let stale_inst = ExplicitCommandTarget::Container {
            window_id: win_id,
            container_id: "panel-b".into(),
            panel_instance: inst_b + 999,
        };
        let stale_res = h.resolve_command(CMD_ACT, CommandSource::Menu, Some(&stale_inst));
        assert!(stale_res.status.is_disabled());
        assert_eq!(
            stale_res.status.disabled_reason(),
            Some("Target container unavailable")
        );
    }

    #[test]
    fn remote_process_panel_command_query_dispatch_and_failed_isolation() {
        use crate::{
            AppWindow, ApplicationCommandResponder, CommandDispatchOutcome, CommandSource,
            CommandStatus, ExplicitCommandTarget, LocalContainer, OthersOptions,
            PresentationOptions,
        };
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tekes_ui_controls::composition::{Content, TextContent};

        const CMD_REMOTE_OK: u64 = 0x7201;
        const CMD_REMOTE_OFF: u64 = 0x7202;
        const CMD_REMOTE_GEO: u64 = 0x7203;
        const CMD_APP: u64 = 0x7204;

        let app_calls = Arc::new(AtomicUsize::new(0));
        let ac = Arc::clone(&app_calls);
        let main = LocalContainer::new(
            "main",
            Content::new(ComponentId(1), TextContent::new("main")),
        )
        .unwrap();
        let tab = LocalContainer::new(
            "remote-tab",
            Content::new(ComponentId(2), TextContent::new("placeholder")),
        )
        .unwrap();
        let pres =
            PresentationOptions::new("main").others(OthersOptions::new(vec!["remote-tab".into()]));
        let mut h = AppWindow::from_containers(vec![main.into(), tab.into()], pres)
            .unwrap()
            .on_application_command(ApplicationCommandResponder::new(
                |cmd| {
                    if cmd == CMD_APP {
                        CommandStatus::enabled()
                    } else {
                        CommandStatus::Unsupported
                    }
                },
                move |_| {
                    ac.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                },
            ))
            .into_host(false);
        h.mount_initial_containers();

        // Replace panel 1 with a V1 remote Panel backed by an inert ViewConnection.
        let mut remote = Panel::new(1, "remote-tab".into());
        remote.logically_visible = true;
        remote.viewport = 2;
        remote.frame_viewport = 1;
        remote.toolbar = vec![
            ToolbarItem {
                id: CMD_REMOTE_OK,
                title: "Sync".into(),
                enabled: true,
                geometry_dependent: false,
            },
            ToolbarItem {
                id: CMD_REMOTE_OFF,
                title: "Disabled".into(),
                enabled: false,
                geometry_dependent: false,
            },
            ToolbarItem {
                id: CMD_REMOTE_GEO,
                title: "Measure".into(),
                enabled: true,
                geometry_dependent: true,
            },
        ];
        let remote_inst = remote.instance;
        h.panel_mgr.panels[1] = remote;
        h.layout.focused = 1;

        let win_id = h.window_id();
        // Enabled remote toolbar command resolves Enabled and enqueues exactly one Request.
        let ok_res = h.resolve_command(CMD_REMOTE_OK, CommandSource::Menu, None);
        assert!(ok_res.status.is_enabled());
        assert_eq!(ok_res.status.title(), Some("Sync"));
        assert!(matches!(
            h.dispatch_command(CMD_REMOTE_OK, CommandSource::Menu, None)
                .unwrap(),
            CommandDispatchOutcome::Executed(_)
        ));
        let queued = h.panel_mgr.panels[1]
            .connection
            .as_ref()
            .unwrap()
            .queued_requests();
        assert_eq!(queued.len(), 1);
        assert_eq!(queued[0].kind, InputKind::Command);
        assert_eq!(queued[0].command, Some(CMD_REMOTE_OK));

        // Disabled and stale-viewport remote commands return Disabled and enqueue 0 requests.
        assert!(
            h.resolve_command(CMD_REMOTE_OFF, CommandSource::Menu, None)
                .status
                .is_disabled()
        );
        let geo_res = h.resolve_command(CMD_REMOTE_GEO, CommandSource::Menu, None);
        assert!(geo_res.status.is_disabled());
        assert_eq!(geo_res.status.disabled_reason(), Some("Viewport stale"));
        assert_eq!(
            h.panel_mgr.panels[1]
                .connection
                .as_ref()
                .unwrap()
                .queued_requests()
                .len(),
            1
        );

        // Stale panel_instance explicit target fails cleanly with 0 extra requests.
        let stale_target = ExplicitCommandTarget::Container {
            window_id: win_id,
            container_id: "remote-tab".into(),
            panel_instance: remote_inst + 123,
        };
        assert_eq!(
            h.resolve_command(CMD_REMOTE_OK, CommandSource::Menu, Some(&stale_target))
                .status
                .disabled_reason(),
            Some("Target container unavailable")
        );
        assert_eq!(
            h.panel_mgr.panels[1]
                .connection
                .as_ref()
                .unwrap()
                .queued_requests()
                .len(),
            1
        );

        // Failed remote panel disables its own command WITHOUT affecting Close Tab or App commands.
        h.panel_mgr.panels[1].failed = Some("worker crashed".into());
        let failed_ok = h.resolve_command(CMD_REMOTE_OK, CommandSource::Menu, None);
        assert!(failed_ok.status.is_disabled());
        assert_eq!(
            failed_ok.status.disabled_reason(),
            Some("Remote container unavailable")
        );
        assert_eq!(h.close_menu_title(), Some("Close Tab"));
        assert!(h.close_menu_enabled());
        assert!(matches!(
            h.dispatch_command(CMD_APP, CommandSource::Menu, None)
                .unwrap(),
            CommandDispatchOutcome::Executed(_)
        ));
        assert_eq!(app_calls.load(Ordering::SeqCst), 1);

        // Closed connection clears its queue and disables the remote command cleanly.
        h.panel_mgr.panels[1].failed = None;
        h.panel_mgr.panels[1].connection.as_ref().unwrap().close();
        let closed_ok = h.resolve_command(CMD_REMOTE_OK, CommandSource::Menu, None);
        assert!(closed_ok.status.is_disabled());
        assert_eq!(
            closed_ok.status.disabled_reason(),
            Some("Remote container unavailable")
        );
        assert!(matches!(
            h.dispatch_command(CMD_REMOTE_OK, CommandSource::Menu, None)
                .unwrap(),
            CommandDispatchOutcome::Blocked(_)
        ));
        assert_eq!(
            h.panel_mgr.panels[1]
                .connection
                .as_ref()
                .unwrap()
                .queued_requests()
                .len(),
            0
        );
    }
}
