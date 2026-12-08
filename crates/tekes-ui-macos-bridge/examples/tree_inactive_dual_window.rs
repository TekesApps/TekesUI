//! Opt-in dual-window probe for Issue #463 (TreeContent inactive-window rendering).
//! Build-checked only in worker runs; native launch belongs to the coordinator.

#[cfg(not(all(target_os = "macos", feature = "selftest")))]
fn main() {
    panic!("tree_inactive_dual_window requires macOS and feature selftest");
}

#[cfg(all(target_os = "macos", feature = "selftest"))]
fn main() {
    native::run();
}

#[cfg(all(target_os = "macos", feature = "selftest"))]
mod native {
    use objc2::runtime::AnyObject;
    use objc2_app_kit::NSApplication;
    use objc2_core_graphics::{
        CGBitmapContextCreateImage, CGColorSpace, CGContext, kCGColorSpaceSRGB,
    };
    use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize};
    use objc2_quartz_core::{CALayer, CATransaction};
    use std::{
        cell::{Cell, RefCell},
        collections::HashMap,
        ffi::{CString, c_void},
        path::{Path, PathBuf},
        process::Command,
        rc::Rc,
        time::Duration,
    };
    use tekes_ui_controls::{
        ControlKey,
        composition::{
            Button, Content, ContentEvent, ContentHost, IconImage, IconRenderError, ListContent,
            TextContent, TreeContent, TreeContentNode, TreeDisplayUpdate, WithIconRenderer,
        },
        extended::{KeyedTreeNode, TreeDatasetKey, TreeNodeKey},
        layout_view::IconRenderer,
    };
    use tekes_ui_macos_bridge::coretext_host::CoreTextHost;
    use tekes_ui_platform_macos::{
        App, AppConfig, Event, MenuBar, Size as WinSize, Window, WindowConfig, WindowHandle,
        WindowHandler,
    };
    use tekes_ui_scene::{ImageId, Primitive, Quad, Rect, Scene};
    use tekes_ui_tokens::{Palette, Rgba, Theme};

    const WIN1_ID: tekes_ui_controls::composition::ComponentId =
        tekes_ui_controls::composition::ComponentId(1);
    const TREE_ID: tekes_ui_controls::composition::ComponentId =
        tekes_ui_controls::composition::ComponentId(10);
    const CUSTOM_ID: tekes_ui_controls::composition::ComponentId =
        tekes_ui_controls::composition::ComponentId(200);
    const BTN_ID: tekes_ui_controls::composition::ComponentId =
        tekes_ui_controls::composition::ComponentId(20);

    unsafe extern "C" {
        fn CGBitmapContextCreate(
            data: *mut c_void,
            width: usize,
            height: usize,
            bits_per_component: usize,
            bytes_per_row: usize,
            space: *const c_void,
            bitmap_info: u32,
        ) -> *mut c_void;
        fn CGContextRelease(c: *mut c_void);
        fn CGDataProviderCreateWithFilename(filename: *const i8) -> *mut c_void;
        fn CGDataProviderRelease(provider: *mut c_void);
        fn CGImageCreateWithPNGDataProvider(
            source: *mut c_void,
            decode: *const f64,
            should_interpolate: bool,
            intent: i32,
        ) -> *mut c_void;
        fn CGImageGetWidth(image: *const c_void) -> usize;
        fn CGImageGetHeight(image: *const c_void) -> usize;
        fn CGContextDrawImage(c: *mut c_void, rect: NSRect, image: *mut c_void);
        fn CGImageRelease(image: *mut c_void);
    }

    #[derive(Default)]
    struct IconTable {
        next: u32,
        tints: HashMap<ImageId, Rgba>,
    }

    impl IconRenderer for IconTable {
        fn draw_icon(&mut self, _: &mut Scene, _: &str, _: Rect, _: Rgba) {}
        fn prepare_icon(
            &mut self,
            _: &str,
            _: f32,
            _: f32,
            tint: Rgba,
        ) -> Result<IconImage, IconRenderError> {
            self.next = self.next.saturating_add(1);
            let id = ImageId(self.next);
            self.tints.insert(id, tint);
            Ok(IconImage::new(id, Rc::new(())))
        }
    }

    fn blend_pixel(dst: &mut [u8], src_r: f32, src_g: f32, src_b: f32, src_a: f32) {
        if src_a <= 0. {
            return;
        }
        let inv = 1. - src_a.clamp(0., 1.);
        let db = dst[0] as f32 / 255.;
        let dg = dst[1] as f32 / 255.;
        let dr = dst[2] as f32 / 255.;
        let da = dst[3] as f32 / 255.;
        let out_r = (src_r * src_a + dr * inv).clamp(0., 1.);
        let out_g = (src_g * src_a + dg * inv).clamp(0., 1.);
        let out_b = (src_b * src_a + db * inv).clamp(0., 1.);
        let out_a = (src_a + da * inv).clamp(0., 1.);
        dst[0] = (out_b * 255.).round() as u8;
        dst[1] = (out_g * 255.).round() as u8;
        dst[2] = (out_r * 255.).round() as u8;
        dst[3] = (out_a * 255.).round() as u8;
    }

    fn fill_rect(
        buf: &mut [u8],
        w: usize,
        h: usize,
        clip: (i32, i32, i32, i32),
        rect: (i32, i32, i32, i32),
        color: Rgba,
    ) {
        let x0 = rect.0.max(clip.0).max(0);
        let y0 = rect.1.max(clip.1).max(0);
        let x1 = rect.2.min(clip.2).min(w as i32);
        let y1 = rect.3.min(clip.3).min(h as i32);
        for py in y0..y1 {
            for px in x0..x1 {
                let idx = (py as usize * w + px as usize) * 4;
                blend_pixel(&mut buf[idx..idx + 4], color.r, color.g, color.b, color.a);
            }
        }
    }

    fn rasterize_quad(
        buf: &mut [u8],
        w: usize,
        h: usize,
        scale: f32,
        clip: (i32, i32, i32, i32),
        q: &Quad,
    ) {
        let x0 = (q.rect.min_x() * scale).round() as i32;
        let y0 = (q.rect.min_y() * scale).round() as i32;
        let x1 = (q.rect.max_x() * scale).round() as i32;
        let y1 = (q.rect.max_y() * scale).round() as i32;
        if q.fill.a > 0. {
            fill_rect(buf, w, h, clip, (x0, y0, x1, y1), q.fill);
        }
        if q.border_width > 0. && q.border_color.a > 0. {
            let bw = (q.border_width * scale).round().max(1.) as i32;
            fill_rect(buf, w, h, clip, (x0, y0, x1, y0 + bw), q.border_color);
            fill_rect(buf, w, h, clip, (x0, y1 - bw, x1, y1), q.border_color);
            fill_rect(
                buf,
                w,
                h,
                clip,
                (x0, y0 + bw, x0 + bw, y1 - bw),
                q.border_color,
            );
            fill_rect(
                buf,
                w,
                h,
                clip,
                (x1 - bw, y0 + bw, x1, y1 - bw),
                q.border_color,
            );
        }
    }

    fn rasterize_scene(
        scene: &Scene,
        text: &CoreTextHost,
        icons: &IconTable,
        width_px: usize,
        height_px: usize,
        scale: f32,
        bg: Rgba,
    ) -> Vec<u8> {
        let mut buf = vec![0u8; width_px * height_px * 4];
        for px in buf.chunks_exact_mut(4) {
            px[0] = (bg.b * 255.).round() as u8;
            px[1] = (bg.g * 255.).round() as u8;
            px[2] = (bg.r * 255.).round() as u8;
            px[3] = 255;
        }
        let mut clips = vec![(0, 0, width_px as i32, height_px as i32)];
        let page_size = text.atlas.page_size() as usize;
        for prim in scene.primitives() {
            let clip = *clips
                .last()
                .unwrap_or(&(0, 0, width_px as i32, height_px as i32));
            match prim {
                Primitive::PushClip(r) => {
                    let next = (
                        (r.min_x() * scale).floor() as i32,
                        (r.min_y() * scale).floor() as i32,
                        (r.max_x() * scale).ceil() as i32,
                        (r.max_y() * scale).ceil() as i32,
                    );
                    clips.push((
                        clip.0.max(next.0),
                        clip.1.max(next.1),
                        clip.2.min(next.2),
                        clip.3.min(next.3),
                    ));
                }
                Primitive::PopClip if clips.len() > 1 => {
                    clips.pop();
                }
                Primitive::Quad(q) | Primitive::KeyedQuad { quad: q, .. } => {
                    rasterize_quad(&mut buf, width_px, height_px, scale, clip, q);
                }
                Primitive::Glyphs(run) => {
                    for g in &run.glyphs {
                        let Some(page) = text.atlas.page_pixels(g.glyph.page) else {
                            continue;
                        };
                        let ox = (g.origin.x * scale).round() as i32 + g.glyph.left;
                        let oy = (g.origin.y * scale).round() as i32 + g.glyph.top;
                        for gy in 0..g.glyph.height as i32 {
                            let py = oy + gy;
                            if py < clip.1 || py >= clip.3 || py < 0 || py >= height_px as i32 {
                                continue;
                            }
                            for gx in 0..g.glyph.width as i32 {
                                let px = ox + gx;
                                if px < clip.0 || px >= clip.2 || px < 0 || px >= width_px as i32 {
                                    continue;
                                }
                                let src_idx = ((g.glyph.y as usize + gy as usize) * page_size
                                    + g.glyph.x as usize
                                    + gx as usize)
                                    * 4;
                                let alpha = (page[src_idx + 3] as f32 / 255.) * run.color.a;
                                let dst_idx = (py as usize * width_px + px as usize) * 4;
                                blend_pixel(
                                    &mut buf[dst_idx..dst_idx + 4],
                                    run.color.r,
                                    run.color.g,
                                    run.color.b,
                                    alpha,
                                );
                            }
                        }
                    }
                }
                Primitive::Image(img) => {
                    let tint = icons
                        .tints
                        .get(&img.image)
                        .copied()
                        .unwrap_or(Rgba::new(0.2, 0.2, 0.2, 1.0));
                    let x0 = (img.rect.min_x() * scale).round() as i32;
                    let y0 = (img.rect.min_y() * scale).round() as i32;
                    let x1 = (img.rect.max_x() * scale).round() as i32;
                    let y1 = (img.rect.max_y() * scale).round() as i32;
                    let inset = ((x1 - x0) / 4).max(1);
                    fill_rect(
                        &mut buf,
                        width_px,
                        height_px,
                        clip,
                        (x0 + inset, y0 + inset, x1 - inset, y1 - inset),
                        tint,
                    );
                }
                _ => {}
            }
        }
        buf
    }

    fn present_buffer(window: &Window, mut buf: Vec<u8>, width_px: usize, height_px: usize) {
        let Some(space) = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })) else {
            return;
        };
        // SAFETY: `buf` is valid for `width_px * height_px * 4` bytes during image creation.
        let ctx = unsafe {
            CGBitmapContextCreate(
                buf.as_mut_ptr().cast(),
                width_px,
                height_px,
                8,
                width_px * 4,
                (&*space as *const CGColorSpace).cast(),
                0x2002,
            )
        };
        if ctx.is_null() {
            return;
        }
        // SAFETY: `ctx` is a valid `CGContext` from `CGBitmapContextCreate`.
        let cg_ctx = unsafe { ctx.cast::<CGContext>().as_ref() };
        if let Some(img) = CGBitmapContextCreateImage(cg_ctx) {
            // SAFETY: `window.metal_layer()` is a valid `CAMetalLayer` (`CALayer` subclass).
            let layer = unsafe { window.metal_layer().cast::<CALayer>().as_ref() };
            let obj: &AnyObject = unsafe { &*(&*img as *const _ as *const AnyObject) };
            CATransaction::begin();
            CATransaction::setDisableActions(true);
            // SAFETY: `obj` is a valid `CGImage`.
            unsafe { layer.setContents(Some(obj)) };
            CATransaction::commit();
        }
        // SAFETY: `ctx` was created above and is released once.
        unsafe { CGContextRelease(ctx) };
    }

    fn capture_window(window_number: isize, out_path: &Path) {
        let status = Command::new("screencapture")
            .args(["-o", "-l", &window_number.to_string(), "-x"])
            .arg(out_path)
            .status()
            .expect("invoke screencapture");
        assert!(status.success(), "screencapture failed: {status}");
    }

    fn load_png_bgra(path: &Path) -> (usize, usize, Vec<u8>) {
        let c_path = CString::new(path.to_str().expect("utf8 path")).expect("cstr path");
        // SAFETY: `c_path` is NUL-terminated.
        let provider = unsafe { CGDataProviderCreateWithFilename(c_path.as_ptr()) };
        assert!(!provider.is_null(), "open png provider");
        // SAFETY: `provider` is valid.
        let img_ptr =
            unsafe { CGImageCreateWithPNGDataProvider(provider, std::ptr::null(), false, 0) };
        // SAFETY: release provider after creating image.
        unsafe { CGDataProviderRelease(provider) };
        assert!(!img_ptr.is_null(), "decode png image");
        // SAFETY: `img_ptr` is a valid `CGImage`.
        let w = unsafe { CGImageGetWidth(img_ptr) };
        // SAFETY: `img_ptr` is a valid `CGImage`.
        let h = unsafe { CGImageGetHeight(img_ptr) };
        let mut buf = vec![0u8; w * h * 4];
        let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).unwrap();
        // SAFETY: `buf` matches `w * h * 4`.
        let ctx = unsafe {
            CGBitmapContextCreate(
                buf.as_mut_ptr().cast(),
                w,
                h,
                8,
                w * 4,
                (&*space as *const CGColorSpace).cast(),
                0x2002,
            )
        };
        assert!(!ctx.is_null(), "bitmap context for png decode");
        // SAFETY: `ctx` and `img_ptr` are valid.
        unsafe {
            CGContextDrawImage(
                ctx,
                NSRect::new(NSPoint::new(0., 0.), NSSize::new(w as f64, h as f64)),
                img_ptr,
            );
            CGContextRelease(ctx);
            CGImageRelease(img_ptr);
        }
        (w, h, buf)
    }

    fn verify_row_band_ink(path: &Path, band: Rect, scale: f32, bg: Rgba, label: &str) {
        let (w, h, buf) = load_png_bgra(path);
        let x0 = ((band.min_x() * scale).floor() as usize).min(w);
        let x1 = ((band.max_x() * scale).ceil() as usize).min(w);
        let y0 = ((band.min_y() * scale).floor() as usize).min(h);
        let y1 = ((band.max_y() * scale).ceil() as usize).min(h);
        let bg_b = (bg.b * 255.).round() as i32;
        let bg_g = (bg.g * 255.).round() as i32;
        let bg_r = (bg.r * 255.).round() as i32;
        let mut diff_pixels = 0usize;
        for py in y0..y1 {
            for px in x0..x1 {
                let idx = (py * w + px) * 4;
                let db = (buf[idx] as i32 - bg_b).abs();
                let dg = (buf[idx + 1] as i32 - bg_g).abs();
                let dr = (buf[idx + 2] as i32 - bg_r).abs();
                if db.max(dg).max(dr) > 8 {
                    diff_pixels += 1;
                }
            }
        }
        assert!(
            diff_pixels > 0,
            "{label} in {}: expected visible ink in band {band:?}",
            path.display()
        );
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Phase {
        InitialActive,
        OpenedSecondary,
        InactiveCaptured,
        Done,
    }

    fn build_host() -> ContentHost {
        let nodes = vec![
            TreeContentNode {
                row_id: tekes_ui_controls::composition::ComponentId(1001),
                node: KeyedTreeNode {
                    key: TreeNodeKey(1),
                    parent: None,
                    label: "Branch".into(),
                    disabled: false,
                    initially_expanded: true,
                },
                display: TreeDisplayUpdate::DefaultLabel,
            },
            TreeContentNode {
                row_id: tekes_ui_controls::composition::ComponentId(1002),
                node: KeyedTreeNode {
                    key: TreeNodeKey(2),
                    parent: Some(TreeNodeKey(1)),
                    label: "Child".into(),
                    disabled: false,
                    initially_expanded: false,
                },
                display: TreeDisplayUpdate::DefaultLabel,
            },
            TreeContentNode {
                row_id: tekes_ui_controls::composition::ComponentId(1003),
                node: KeyedTreeNode {
                    key: TreeNodeKey(3),
                    parent: None,
                    label: "Leaf".into(),
                    disabled: false,
                    initially_expanded: false,
                },
                display: TreeDisplayUpdate::DefaultLabel,
            },
            TreeContentNode {
                row_id: tekes_ui_controls::composition::ComponentId(1004),
                node: KeyedTreeNode {
                    key: TreeNodeKey(4),
                    parent: None,
                    label: "CustomIgnored".into(),
                    disabled: false,
                    initially_expanded: false,
                },
                display: TreeDisplayUpdate::Replace(Content::new(
                    CUSTOM_ID,
                    TextContent::new("CustomRow"),
                )),
            },
        ];
        let tree = TreeContent::new("Tree", TreeDatasetKey(1), nodes).unwrap();
        let mut host = ContentHost::new(Content::new(
            WIN1_ID,
            ListContent::new(
                "root",
                vec![
                    Content::new(TREE_ID, tree),
                    Content::new(BTN_ID, Button::new("Neighbor")),
                ],
            ),
        ))
        .unwrap();
        assert!(host.focus(Some(TREE_ID), true));
        assert!(
            host.event(&ContentEvent::Key {
                key: ControlKey::Down,
                down: true,
            })
            .consumed
        );
        assert!(
            host.event(&ContentEvent::Key {
                key: ControlKey::Down,
                down: true,
            })
            .consumed
        );
        host
    }

    struct SecondaryWindowHandler {
        ready: Rc<Cell<bool>>,
    }

    impl WindowHandler for SecondaryWindowHandler {
        fn handle(&mut self, event: Event, window: &mut Window) {
            if matches!(event, Event::Redraw) {
                self.ready.set(true);
                let (w, h) = window.drawable_size();
                if w > 0 && h > 0 {
                    let bg = Palette::from(Theme::LIGHT).color("canvas").unwrap();
                    let buf = rasterize_scene(
                        &Scene::new(),
                        &CoreTextHost::new(),
                        &IconTable::default(),
                        w as usize,
                        h as usize,
                        window.scale() as f32,
                        bg,
                    );
                    present_buffer(window, buf, w as usize, h as usize);
                }
            }
        }
    }

    struct PrimaryWindowHandler {
        host: ContentHost,
        text: CoreTextHost,
        icons: IconTable,
        out_dir: PathBuf,
        phase: Phase,
        secondary: Option<WindowHandle>,
        secondary_ready: Rc<Cell<bool>>,
        bands: RefCell<Vec<(String, Rect)>>,
    }

    impl PrimaryWindowHandler {
        fn render_frame(&mut self, window: &Window) {
            let size = window.size();
            let scale = window.scale() as f32;
            let (w_px, h_px) = window.drawable_size();
            if w_px == 0 || h_px == 0 {
                return;
            }
            self.text = CoreTextHost::new().with_backing_scale(scale);
            self.text.begin_frame(Duration::ZERO, true);
            self.text.atlas.begin_frame();
            self.icons = IconTable::default();
            let mut scene = Scene::new();
            let rect = Rect::new(0., 0., size.width as f32, size.height as f32);
            {
                let mut renderer = WithIconRenderer::new(&mut self.text, &mut self.icons);
                self.host
                    .render(&mut scene, &mut renderer, rect, rect, Theme::LIGHT.into())
                    .unwrap();
            }
            let bg = Palette::from(Theme::LIGHT).color("canvas").unwrap();
            let buf = rasterize_scene(
                &scene,
                &self.text,
                &self.icons,
                w_px as usize,
                h_px as usize,
                scale,
                bg,
            );
            present_buffer(window, buf, w_px as usize, h_px as usize);

            if self.bands.borrow().is_empty() {
                let mut collected = Vec::new();
                if let Some(tree_node) = self.host.semantics().into_iter().find(|n| n.id == TREE_ID)
                {
                    for (i, part) in tree_node.parts.iter().enumerate() {
                        collected.push((format!("tree-row-{i}"), part.frame));
                    }
                }
                if let Some(custom) = self.host.get(CUSTOM_ID) {
                    collected.push(("custom-row".into(), custom.frame()));
                }
                if let Some(btn) = self.host.get(BTN_ID) {
                    collected.push(("neighbor-btn".into(), btn.frame()));
                }
                *self.bands.borrow_mut() = collected;
            }
        }
    }

    impl WindowHandler for PrimaryWindowHandler {
        fn handle(&mut self, event: Event, window: &mut Window) {
            match event {
                Event::Focus(active) => {
                    self.host.set_window_active(active);
                    window.request_redraw();
                }
                Event::Redraw => {
                    self.render_frame(window);
                    let scale = window.scale() as f32;
                    let bg = Palette::from(Theme::LIGHT).color("canvas").unwrap();
                    match self.phase {
                        Phase::InitialActive if window.is_active() => {
                            let f1 = self.out_dir.join("frame1_active.png");
                            capture_window(window.native_window_number(), &f1);
                            for (label, band) in self.bands.borrow().iter() {
                                verify_row_band_ink(&f1, *band, scale, bg, label);
                            }
                            self.phase = Phase::OpenedSecondary;
                            let handle = window.open_window(
                                WindowConfig {
                                    title: "Tree #463 Window 2".into(),
                                    size: WinSize {
                                        width: 320.,
                                        height: 200.,
                                    },
                                    ..Default::default()
                                },
                                SecondaryWindowHandler {
                                    ready: self.secondary_ready.clone(),
                                },
                            );
                            handle.show();
                            self.secondary = Some(handle);
                        }
                        Phase::OpenedSecondary if !window.is_active() => {
                            let f2 = self.out_dir.join("frame2_inactive.png");
                            capture_window(window.native_window_number(), &f2);
                            for (label, band) in self.bands.borrow().iter() {
                                verify_row_band_ink(&f2, *band, scale, bg, label);
                            }
                            self.phase = Phase::InactiveCaptured;
                            self.secondary.take();
                            let mtm = MainThreadMarker::new().unwrap();
                            let windows = NSApplication::sharedApplication(mtm).windows();
                            if let Some(w1) = windows
                                .iter()
                                .find(|w| w.windowNumber() == window.native_window_number())
                            {
                                w1.makeKeyAndOrderFront(None);
                            }
                        }
                        Phase::InactiveCaptured if window.is_active() => {
                            let f3 = self.out_dir.join("frame3_reactivated.png");
                            capture_window(window.native_window_number(), &f3);
                            for (label, band) in self.bands.borrow().iter() {
                                verify_row_band_ink(&f3, *band, scale, bg, label);
                            }
                            self.phase = Phase::Done;
                            let mtm = MainThreadMarker::new().unwrap();
                            NSApplication::sharedApplication(mtm).terminate(None);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    pub fn run() {
        let out_dir = PathBuf::from(
            std::env::var("TEKESUI_TREE463_OUT")
                .expect("TEKESUI_TREE463_OUT directory path is required"),
        );
        std::fs::create_dir_all(&out_dir).expect("create output directory");
        let handler = PrimaryWindowHandler {
            host: build_host(),
            text: CoreTextHost::new(),
            icons: IconTable::default(),
            out_dir,
            phase: Phase::InitialActive,
            secondary: None,
            secondary_ready: Rc::new(Cell::new(false)),
            bands: RefCell::new(Vec::new()),
        };
        App::new(AppConfig {
            quit_after_last_window_closed: true,
            ..AppConfig::default()
        })
        .run(
            WindowConfig {
                title: "Tree #463 Window 1".into(),
                size: WinSize {
                    width: 420.,
                    height: 320.,
                },
                ..Default::default()
            },
            MenuBar::default(),
            handler,
        );
    }
}
