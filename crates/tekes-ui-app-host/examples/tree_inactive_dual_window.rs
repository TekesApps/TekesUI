//! Opt-in Metal dual-window probe for Issue #463 (TreeContent inactive-window rendering).
//! Opens two real macOS Metal windows, triggers active -> inactive -> active via real
//! NSWindow focus changes, captures each frame with `screencapture -o -l`, and checks
//! row-band pixels across all three frames.

#[cfg(not(all(target_os = "macos", feature = "window-acceptance")))]
fn main() {
    panic!("tree_inactive_dual_window requires macOS and feature window-acceptance");
}

#[cfg(all(target_os = "macos", feature = "window-acceptance"))]
fn main() {
    native::run();
}

#[cfg(all(target_os = "macos", feature = "window-acceptance"))]
mod native {
    use std::{
        cell::RefCell,
        ffi::{CString, c_void},
        path::{Path, PathBuf},
        process::Command,
        rc::Rc,
        sync::Arc,
        time::Duration,
    };
    use tekes_ui_controls::{
        ControlKey,
        composition::{
            AccessibilityAction, Button, ComponentId, Content, ContentEvent, ContentHost,
            ListContent, SvgIconCache, TextContent, TreeContent, TreeContentNode,
            TreeDisplayUpdate, WithIconRenderer,
        },
        extended::{KeyedTreeNode, TreeDatasetKey, TreeNodeKey},
    };
    use tekes_ui_macos_bridge::coretext_host::CoreTextHost;
    use tekes_ui_platform_macos::{
        App, AppConfig, Event, MenuBar, Size as WinSize, Window, WindowConfig, WindowHandle,
        WindowHandler, selftest,
    };
    use tekes_ui_render::Renderer;
    use tekes_ui_scene::{Rect, Scene};
    use tekes_ui_tokens::{Palette, Rgba, Theme};

    const WIN1_ID: ComponentId = ComponentId(1);
    const TREE_ID: ComponentId = ComponentId(10);
    const CUSTOM_ID: ComponentId = ComponentId(200);
    const BTN_ID: ComponentId = ComponentId(20);
    const WIN2_TITLE: &str = "Tree #463 Window 2";

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint {
        x: f64,
        y: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGSize {
        width: f64,
        height: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGColorSpaceCreateDeviceRGB() -> *mut c_void;
        fn CGColorSpaceRelease(space: *mut c_void);
        fn CGBitmapContextCreate(
            data: *mut c_void,
            width: usize,
            height: usize,
            bits_per_component: usize,
            bytes_per_row: usize,
            space: *mut c_void,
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
        fn CGContextDrawImage(c: *mut c_void, rect: CGRect, image: *mut c_void);
        fn CGImageRelease(image: *mut c_void);
    }

    fn canvas_bg() -> Rgba {
        tekes_ui_tokens::surface_palette::resolve_surface(
            Palette::from(Theme::LIGHT),
            "canvas",
            "content",
            "rest",
        )
        .expect("canvas surface")
        .background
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
        // SAFETY: `c_path` is a NUL-terminated UTF-8 path.
        let provider = unsafe { CGDataProviderCreateWithFilename(c_path.as_ptr()) };
        assert!(!provider.is_null(), "open png provider: {}", path.display());
        // SAFETY: `provider` is valid.
        let img_ptr =
            unsafe { CGImageCreateWithPNGDataProvider(provider, std::ptr::null(), false, 0) };
        // SAFETY: release provider once image is created.
        unsafe { CGDataProviderRelease(provider) };
        assert!(!img_ptr.is_null(), "decode png image: {}", path.display());
        // SAFETY: `img_ptr` is a valid `CGImage`.
        let w = unsafe { CGImageGetWidth(img_ptr) };
        // SAFETY: `img_ptr` is a valid `CGImage`.
        let h = unsafe { CGImageGetHeight(img_ptr) };
        let mut buf = vec![0u8; w * h * 4];
        // SAFETY: allocates a device RGB color space released below.
        let space = unsafe { CGColorSpaceCreateDeviceRGB() };
        assert!(!space.is_null(), "device RGB color space");
        // SAFETY: `buf` holds `w * h * 4` bytes.
        let ctx = unsafe {
            CGBitmapContextCreate(buf.as_mut_ptr().cast(), w, h, 8, w * 4, space, 0x2002)
        };
        // SAFETY: `space` is retained by `ctx`.
        unsafe { CGColorSpaceRelease(space) };
        assert!(!ctx.is_null(), "bitmap context for png decode");
        // SAFETY: `ctx` and `img_ptr` are valid.
        unsafe {
            CGContextDrawImage(
                ctx,
                CGRect {
                    origin: CGPoint { x: 0., y: 0. },
                    size: CGSize {
                        width: w as f64,
                        height: h as f64,
                    },
                },
                img_ptr,
            );
            CGContextRelease(ctx);
            CGImageRelease(img_ptr);
        }
        (w, h, buf)
    }

    fn verify_row_band_ink(
        path: &Path,
        band: Rect,
        drawable_height: usize,
        scale: f32,
        label: &str,
    ) {
        let (w, h, buf) = load_png_bgra(path);
        assert!(w > 8 && h > 8, "unexpected PNG dimensions {w}x{h}");
        let bg_idx = (h.saturating_sub(8) * w + w.saturating_sub(8)) * 4;
        let bg_b = buf[bg_idx] as i32;
        let bg_g = buf[bg_idx + 1] as i32;
        let bg_r = buf[bg_idx + 2] as i32;
        let titlebar_px = h.saturating_sub(drawable_height);
        let x0 = ((band.min_x() * scale).floor() as usize).min(w);
        let x1 = ((band.max_x() * scale).ceil() as usize).min(w);
        let y0 = (titlebar_px + (band.min_y() * scale).floor() as usize).min(h);
        let y1 = (titlebar_px + (band.max_y() * scale).ceil() as usize).min(h);
        let mut diff_pixels = 0usize;
        for py in y0..y1 {
            for px in x0..x1 {
                let idx = (py * w + px) * 4;
                let db = (buf[idx] as i32 - bg_b).abs();
                let dg = (buf[idx + 1] as i32 - bg_g).abs();
                let dr = (buf[idx + 2] as i32 - bg_r).abs();
                if db.max(dg).max(dr) > 16 {
                    diff_pixels += 1;
                }
            }
        }
        assert!(
            diff_pixels > 20,
            "{label} in {}: expected >20 visible ink pixels in band {band:?} (titlebar_px={titlebar_px}, y={y0}..{y1}, diff_pixels={diff_pixels})",
            path.display()
        );
    }

    fn build_host() -> ContentHost {
        let nodes = vec![
            TreeContentNode {
                row_id: ComponentId(1001),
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
                row_id: ComponentId(1002),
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
                row_id: ComponentId(1003),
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
                row_id: ComponentId(1004),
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
        let mut tree = TreeContent::new("Tree", TreeDatasetKey(1), nodes).unwrap();
        assert!(tree.select_key(TreeNodeKey(2)));
        ContentHost::new(Content::new(
            WIN1_ID,
            ListContent::new(
                "root",
                vec![
                    Content::new(TREE_ID, tree),
                    Content::new(BTN_ID, Button::new("Neighbor")),
                ],
            ),
        ))
        .unwrap()
    }

    struct SecondaryWindowHandler {
        state: Rc<RefCell<ProbeState>>,
        renderer: Option<Renderer>,
        text: CoreTextHost,
    }

    impl WindowHandler for SecondaryWindowHandler {
        fn handle(&mut self, event: Event, window: &mut Window) {
            match event {
                Event::Created => {
                    let renderer = unsafe {
                        Renderer::new_for_metal_layer(
                            window.metal_layer(),
                            window.drawable_size(),
                            window.scale() as f32,
                        )
                    }
                    .expect("secondary Metal renderer");
                    self.renderer = Some(renderer);
                    self.state.borrow_mut().secondary_wake = Some(window.wake_proxy());
                    window.request_redraw();
                }
                Event::Wake => {
                    let should_close = self.state.borrow().close_secondary_requested;
                    if should_close {
                        window.close();
                    }
                }
                Event::Redraw => {
                    let Some(renderer) = self.renderer.as_mut() else {
                        return;
                    };
                    let (w_px, h_px) = window.drawable_size();
                    if w_px == 0 || h_px == 0 {
                        return;
                    }
                    let scale = window.scale() as f32;
                    self.text.scale = scale;
                    self.text.begin_frame(Duration::ZERO, true);
                    self.text.atlas.begin_frame();
                    renderer.resize((w_px, h_px), scale);
                    renderer
                        .render(&Scene::new(), &mut self.text.atlas, canvas_bg())
                        .expect("secondary Metal render");
                }
                _ => {}
            }
        }
    }

    struct ProbeState {
        host: ContentHost,
        text: CoreTextHost,
        icons: SvgIconCache,
        renderer: Option<Renderer>,
        out_dir: PathBuf,
        secondary: Option<WindowHandle>,
        secondary_wake: Option<tekes_ui_platform_macos::WindowWake>,
        close_secondary_requested: bool,
        wake: Option<tekes_ui_platform_macos::WindowWake>,
        open_secondary_requested: bool,
        bands: Vec<(String, Rect)>,
        focused_once: bool,
        window_number: isize,
        drawable_height: usize,
        scale: f32,
        active_renders: usize,
        inactive_renders: usize,
        reactivated_renders: usize,
        saw_inactive_phase: bool,
        completed: bool,
    }

    impl ProbeState {
        fn render_frame(&mut self, window: &Window) {
            let Some(renderer) = self.renderer.as_mut() else {
                return;
            };
            let (w_px, h_px) = window.drawable_size();
            if w_px == 0 || h_px == 0 {
                return;
            }
            let size = window.size();
            let scale = window.scale() as f32;
            self.window_number = window.native_window_number();
            self.drawable_height = h_px as usize;
            self.scale = scale;

            let rect = Rect::new(0., 0., size.width as f32, size.height as f32);
            let palette = Palette::from(Theme::LIGHT);

            if !self.focused_once {
                self.text.scale = scale;
                self.text.begin_frame(Duration::ZERO, true);
                self.text.atlas.begin_frame();
                let mut warmup = Scene::new();
                {
                    let mut service = self.icons.renderer(renderer, scale);
                    let mut with_icons = WithIconRenderer::new(&mut self.text, &mut service);
                    self.host
                        .render(&mut warmup, &mut with_icons, rect, rect, palette)
                        .unwrap();
                }
                if self.host.is_window_active() {
                    assert!(self.host.focus(Some(TREE_ID), true));
                    self.focused_once = true;
                }
            }

            self.text.scale = scale;
            self.text.begin_frame(Duration::ZERO, true);
            self.text.atlas.begin_frame();
            let mut scene = Scene::new();
            {
                let mut service = self.icons.renderer(renderer, scale);
                let mut with_icons = WithIconRenderer::new(&mut self.text, &mut service);
                self.host
                    .render(&mut scene, &mut with_icons, rect, rect, palette)
                    .unwrap();
            }

            renderer.resize((w_px, h_px), scale);
            renderer
                .render(&scene, &mut self.text.atlas, canvas_bg())
                .expect("primary Metal render");

            if self.bands.is_empty() && self.host.is_window_active() {
                let mut collected = Vec::new();
                if let Some(tree_node) = self.host.semantics().into_iter().find(|n| n.id == TREE_ID)
                {
                    if let Some(row0) = tree_node.parts.first() {
                        collected.push((
                            "branch-chevron".into(),
                            Rect::new(
                                row0.frame.min_x(),
                                row0.frame.min_y(),
                                28.0_f32.min(row0.frame.size.width),
                                row0.frame.size.height,
                            ),
                        ));
                    }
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
                assert!(
                    collected.len() >= 6,
                    "expected branch-chevron + 3 default tree parts + custom row + neighbor button, got {collected:?}"
                );
                self.bands = collected;
            }

            if !self.host.is_window_active() {
                if self.active_renders >= 1 {
                    self.inactive_renders += 1;
                    self.saw_inactive_phase = true;
                }
            } else if self.saw_inactive_phase {
                self.reactivated_renders += 1;
            } else {
                self.active_renders += 1;
            }
        }
    }

    thread_local! {
        static PROBE_STATE: RefCell<Option<Rc<RefCell<ProbeState>>>> = const { RefCell::new(None) };
    }

    struct PrimaryWindowHandler {
        state: Rc<RefCell<ProbeState>>,
    }

    impl WindowHandler for PrimaryWindowHandler {
        fn handle(&mut self, event: Event, window: &mut Window) {
            match event {
                Event::Created => {
                    let renderer = unsafe {
                        Renderer::new_for_metal_layer(
                            window.metal_layer(),
                            window.drawable_size(),
                            window.scale() as f32,
                        )
                    }
                    .expect("primary Metal renderer");
                    {
                        let mut state = self.state.borrow_mut();
                        state.renderer = Some(renderer);
                        state.window_number = window.native_window_number();
                        state.wake = Some(window.wake_proxy());
                    }
                    window.request_redraw();

                    selftest::run_script(vec![
                        (
                            400,
                            selftest::Action::Hook(selftest::SelftestHook(Arc::new(|| {
                                PROBE_STATE.with(|slot| {
                                    let guard = slot.borrow();
                                    let mut state = guard.as_ref().unwrap().borrow_mut();
                                    assert!(
                                        state.active_renders >= 1,
                                        "expected initial active Metal render"
                                    );
                                    assert!(state.host.is_window_active());
                                    let f1 = state.out_dir.join("frame1_active.png");
                                    capture_window(state.window_number, &f1);
                                    for (label, band) in &state.bands {
                                        verify_row_band_ink(
                                            &f1,
                                            *band,
                                            state.drawable_height,
                                            state.scale,
                                            label,
                                        );
                                    }
                                    state.open_secondary_requested = true;
                                    if let Some(wake) = &state.wake {
                                        wake.wake();
                                    }
                                });
                            }))),
                        ),
                        (
                            900,
                            selftest::Action::Hook(selftest::SelftestHook(Arc::new(|| {
                                PROBE_STATE.with(|slot| {
                                    let guard = slot.borrow();
                                    let mut state = guard.as_ref().unwrap().borrow_mut();
                                    assert!(
                                        !state.host.is_window_active(),
                                        "expected Window 1 to become inactive after Window 2 opened"
                                    );
                                    assert!(
                                        state.inactive_renders >= 1,
                                        "expected background inactive Metal redraw"
                                    );
                                    // Background interaction must remain rejected while inactive.
                                    assert!(
                                        !state
                                            .host
                                            .event(&ContentEvent::Key {
                                                key: ControlKey::Down,
                                                down: true,
                                            })
                                            .consumed
                                    );
                                    assert!(
                                        !state
                                            .host
                                            .accessibility_action(
                                                TREE_ID,
                                                None,
                                                AccessibilityAction::Focus,
                                            )
                                            .consumed
                                    );
                                    let f2 = state.out_dir.join("frame2_inactive.png");
                                    capture_window(state.window_number, &f2);
                                    for (label, band) in &state.bands {
                                        verify_row_band_ink(
                                            &f2,
                                            *band,
                                            state.drawable_height,
                                            state.scale,
                                            label,
                                        );
                                    }
                                    state.close_secondary_requested = true;
                                    let wake = state.secondary_wake.take();
                                    state.secondary.take();
                                    if let Some(wake) = wake {
                                        wake.wake();
                                    }
                                });
                            }))),
                        ),
                        (
                            1400,
                            selftest::Action::Hook(selftest::SelftestHook(Arc::new(|| {
                                PROBE_STATE.with(|slot| {
                                    let guard = slot.borrow();
                                    let mut state = guard.as_ref().unwrap().borrow_mut();
                                    assert!(
                                        state.host.is_window_active(),
                                        "expected Window 1 to reactivate after closing Window 2"
                                    );
                                    assert!(
                                        state.reactivated_renders >= 1,
                                        "expected reactivated Metal redraw"
                                    );
                                    let f3 = state.out_dir.join("frame3_reactivated.png");
                                    capture_window(state.window_number, &f3);
                                    for (label, band) in &state.bands {
                                        verify_row_band_ink(
                                            &f3,
                                            *band,
                                            state.drawable_height,
                                            state.scale,
                                            label,
                                        );
                                    }
                                    state.completed = true;
                                });
                            }))),
                        ),
                        (1450, selftest::Action::Quit),
                    ]);
                }
                Event::Wake => {
                    let should_open = {
                        let mut state = self.state.borrow_mut();
                        if state.open_secondary_requested && state.secondary.is_none() {
                            state.open_secondary_requested = false;
                            true
                        } else {
                            false
                        }
                    };
                    if should_open {
                        let handle = window.open_window(
                            WindowConfig {
                                title: WIN2_TITLE.into(),
                                size: WinSize {
                                    width: 320.,
                                    height: 200.,
                                },
                                ..Default::default()
                            },
                            SecondaryWindowHandler {
                                state: self.state.clone(),
                                renderer: None,
                                text: CoreTextHost::new(),
                            },
                        );
                        handle.show();
                        self.state.borrow_mut().secondary = Some(handle);
                    }
                }
                Event::Focus(active) => {
                    let mut state = self.state.borrow_mut();
                    state.host.set_window_active(active);
                    window.request_redraw();
                }
                Event::Redraw | Event::Resized { .. } => {
                    let mut state = self.state.borrow_mut();
                    state.render_frame(window);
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
        let state = Rc::new(RefCell::new(ProbeState {
            host: build_host(),
            text: CoreTextHost::new(),
            icons: SvgIconCache::default(),
            renderer: None,
            out_dir,
            secondary: None,
            secondary_wake: None,
            close_secondary_requested: false,
            wake: None,
            open_secondary_requested: false,
            bands: Vec::new(),
            focused_once: false,
            window_number: 0,
            drawable_height: 0,
            scale: 1.,
            active_renders: 0,
            inactive_renders: 0,
            reactivated_renders: 0,
            saw_inactive_phase: false,
            completed: false,
        }));
        PROBE_STATE.with(|slot| *slot.borrow_mut() = Some(state.clone()));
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
            PrimaryWindowHandler {
                state: state.clone(),
            },
        );
        PROBE_STATE.with(|slot| *slot.borrow_mut() = None);
        let state = state.borrow();
        assert!(state.completed, "dual-window probe did not complete");
        println!(
            "TREE463_DUAL_WINDOW_OK windows=2 active_frames={} inactive_frames={} reactivated_frames={} gpu_backend=metal",
            state.active_renders, state.inactive_renders, state.reactivated_renders
        );
    }
}
