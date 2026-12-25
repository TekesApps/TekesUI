//! Optional offscreen GPU 4-theme 1x/2x rendering and native window launch entrypoints.
//!
//! Strictly reuses existing `tekes_ui_render::Renderer::new_headless()` and
//! `tekes_ui_app_host::HostedWindow::render_headless_rgba8` (no second renderer).
//! These entrypoints are NOT invoked automatically during CPU-only verification.

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use anyhow::{Context, ensure};
use serde_json::{Value, json};
use tekes_ui_a2ui::{
    BasicCatalogHostPorts, BitmapAssetProvider, BitmapMediaOutcome, SessionBoundBitmapStore,
};
use tekes_ui_dynamic::SurfaceInstanceKey;
use tekes_ui_render::Renderer;
use tekes_ui_scene::Size;
use tekes_ui_tokens::Theme;

use crate::apphost_embed::{A2uiContainerSource, build_app_window, build_app_window_from_source};
use crate::fixtures::{IMAGE_PREVIEW_URL, SceneKind};

#[derive(Clone, Debug)]
struct SharedBitmapStore(Arc<Mutex<SessionBoundBitmapStore>>);

impl BitmapAssetProvider for SharedBitmapStore {
    fn request_bitmap(&mut self, surface: &SurfaceInstanceKey, url: &str) -> BitmapMediaOutcome {
        self.0
            .lock()
            .map(|mut store| store.request_bitmap(surface, url))
            .unwrap_or(BitmapMediaOutcome::Missing)
    }
}

/// Deterministic 64×64 premultiplied RGBA8 warm Gold7-tinted checkerboard bitmap.
fn build_checkerboard_64x64_premul() -> Vec<u8> {
    let mut pixels = Vec::with_capacity(64 * 64 * 4);
    for y in 0..64u32 {
        for x in 0..64u32 {
            let dark = ((x / 8) + (y / 8)) % 2 == 0;
            let (r, g, b, a) = if dark {
                (62u8, 107u8, 138u8, 255u8)
            } else {
                (232u8, 224u8, 208u8, 255u8)
            };
            pixels.extend_from_slice(&[r, g, b, a]);
        }
    }
    pixels
}

pub fn theme_slug(theme: Theme) -> &'static str {
    match theme {
        Theme::LIGHT => "light",
        Theme::DARK => "dark",
        Theme::LIGHT_INCREASED => "light-ic",
        Theme::DARK_INCREASED => "dark-ic",
    }
}

pub fn parse_theme(raw: &str) -> Option<Theme> {
    match raw {
        "light" => Some(Theme::LIGHT),
        "dark" => Some(Theme::DARK),
        "light-ic" => Some(Theme::LIGHT_INCREASED),
        "dark-ic" => Some(Theme::DARK_INCREASED),
        _ => None,
    }
}

fn encode_png(rgba: &[u8], w: u32, h: u32) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header()?;
        writer.write_image_data(rgba)?;
    }
    Ok(out)
}

/// Render selected `(scene, theme, scale)` combinations offscreen via the real `AppHost`
/// + `Renderer::new_headless()` pipeline and write PNGs plus `manifest.json`.
pub fn render_offscreen_matrix(
    out_dir: &Path,
    scenes: &[SceneKind],
    themes: &[Theme],
    scales: &[u32],
    size_pt: (u32, u32),
) -> anyhow::Result<Value> {
    ensure!(!scenes.is_empty(), "at least one scene required");
    ensure!(!themes.is_empty(), "at least one theme required");
    ensure!(!scales.is_empty(), "at least one scale required");
    fs::create_dir_all(out_dir)?;

    let mut renderer = Renderer::new_headless()
        .context("headless GPU adapter unavailable for offscreen render")?;
    let mut outputs = Vec::new();

    for &scene in scenes {
        for &theme in themes {
            let app = if scene == SceneKind::Image {
                let store = Arc::new(Mutex::new(SessionBoundBitmapStore::new()));
                let ports = BasicCatalogHostPorts {
                    bitmap_provider: Some(Arc::new(Mutex::new(Box::new(SharedBitmapStore(
                        Arc::clone(&store),
                    ))))),
                    ..BasicCatalogHostPorts::default()
                };
                let mut source = A2uiContainerSource::open_with_ports(
                    scene,
                    ports,
                    Arc::new(Mutex::new(Vec::new())),
                )?;
                let generation = source
                    .surface_generation()
                    .context("image surface generation missing")?;
                let pixels = build_checkerboard_64x64_premul();
                let lease = renderer
                    .register_bitmap_image(&pixels, 64, 64)
                    .context("register deterministic 64x64 bitmap image")?;
                store.lock().unwrap().insert(
                    source.session_id().clone(),
                    source.surface_id(),
                    generation,
                    IMAGE_PREVIEW_URL,
                    lease,
                    Size::new(64.0, 64.0),
                );
                source.refresh_image_preview()?;
                build_app_window_from_source(scene, theme, source)?
            } else {
                build_app_window(scene, theme)?
            };
            let (_, mut window) = app.into_window_handler()?;
            window.set_theme(theme);
            for &scale in scales {
                let rgba = window.render_headless_rgba8(&mut renderer, size_pt, scale)?;
                let w_px = size_pt.0 * scale;
                let h_px = size_pt.1 * scale;
                let file_name = format!("{}-{}@{scale}x.png", scene.slug(), theme_slug(theme));
                let path = out_dir.join(&file_name);
                fs::write(&path, encode_png(&rgba, w_px, h_px)?)?;
                outputs.push(json!({
                    "scene": scene.slug(),
                    "theme": theme_slug(theme),
                    "scale": scale,
                    "widthPt": size_pt.0,
                    "heightPt": size_pt.1,
                    "widthPx": w_px,
                    "heightPx": h_px,
                    "file": file_name
                }));
            }
        }
    }

    let manifest = json!({
        "renderer": "tekes_ui_render::Renderer::new_headless",
        "embedding": "tekes_ui_app_host::LocalContainer::from_source",
        "count": outputs.len(),
        "outputs": outputs
    });
    fs::write(
        out_dir.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest)?,
    )?;
    Ok(manifest)
}

/// Launch the real macOS native window backed by `LocalContainer::from_source`.
pub fn launch_native(scene: SceneKind, theme: Theme, args: &[String]) -> anyhow::Result<()> {
    let app = build_app_window(scene, theme)?;
    app.run_with_args(args)
}
