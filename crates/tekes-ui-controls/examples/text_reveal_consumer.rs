//! Runnable public consumer example for TekesUI #583 arrival-based text reveal.
//! Run with:
//! `cargo +1.95.0 --locked --offline run -p tekes-ui-controls --example text_reveal_consumer`
use std::{rc::Rc, time::Duration};
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlMotionContext, TextRevealState, TextSurfaceHost,
    TextSurfaceTextRenderer,
    composition::{
        ComponentId, Content, ContentHost, RichContent, RichDocument, StackContent, TextContent,
        TextFieldContent,
    },
};
use tekes_ui_scene::{FontKey, Point, Rect, Scene, Size};
use tekes_ui_text::{FontInfo, GraphemeSpan, Line, Paragraph, ShapedGlyph, ShapedRun};
use tekes_ui_tokens::{Palette, Rgba, Theme, proposal};

struct ExampleTextHost {
    now: Duration,
    reduced_motion: bool,
    animation_requested: bool,
    shape_calls: usize,
    sample_alphas: Vec<(usize, f32)>,
}

impl ExampleTextHost {
    fn new() -> Self {
        Self {
            now: Duration::ZERO,
            reduced_motion: false,
            animation_requested: false,
            shape_calls: 0,
            sample_alphas: Vec::new(),
        }
    }

    fn begin_step(&mut self, ms: u64, reduced_motion: bool) {
        self.now = Duration::from_millis(ms);
        self.reduced_motion = reduced_motion;
        self.animation_requested = false;
        self.sample_alphas.clear();
    }
}

impl ButtonTextRenderer for ExampleTextHost {
    fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
        Some(self)
    }
    fn motion_context(&self) -> Option<ControlMotionContext> {
        Some(ControlMotionContext {
            now: self.now,
            reduced_motion: self.reduced_motion,
        })
    }
    fn request_animation_frame(&mut self) {
        self.animation_requested = true;
    }
    fn measure(&mut self, text: &str, role: proposal::TextRole, max_width: f32) -> Size {
        let w = (text.chars().count() as f32 * 8.0).min(max_width);
        Size::new(w, role.style().line_height)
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

impl TextSurfaceHost for ExampleTextHost {
    fn type_scale(&self) -> f32 {
        1.0
    }
    fn shape_surface(
        &mut self,
        text: &str,
        role: proposal::TextRole,
        _width: Option<f32>,
    ) -> Rc<Paragraph> {
        self.shape_calls += 1;
        let line_height = f64::from(role.style().line_height);
        let ascent = line_height * 0.8;
        let descent = line_height - ascent;
        let mut glyphs = Vec::new();
        let mut carets = Vec::new();
        let mut graphemes = Vec::new();
        let mut x = 0.0_f64;
        let mut utf16 = 0usize;
        for ch in text.chars() {
            let len = ch.len_utf16();
            let adv = if ch.is_ascii() { 8.0 } else { 16.0 };
            carets.push((utf16, x));
            if ch != '\n' {
                glyphs.push(ShapedGlyph {
                    id: (ch as u32 % 50000) as u16,
                    x,
                    y: 0.0,
                    utf16_index: utf16,
                    cluster_utf16: utf16..utf16 + len,
                });
                graphemes.push(GraphemeSpan {
                    start: utf16,
                    end: utf16 + len,
                    x_start: x,
                    x_end: x + adv,
                });
                x += adv;
            }
            utf16 += len;
        }
        carets.push((utf16, x));
        Rc::new(Paragraph {
            lines: vec![Line {
                index: 0,
                utf16: 0..utf16,
                bytes: 0..text.len(),
                ascent,
                descent,
                leading: 0.0,
                height: line_height,
                top: 0.0,
                baseline_y: ascent,
                width: x,
                width_trimmed: x,
                runs: if glyphs.is_empty() {
                    Vec::new()
                } else {
                    vec![ShapedRun {
                        font: FontKey(1),
                        utf16: 0..utf16,
                        glyphs,
                    }]
                },
                carets,
                graphemes,
                has_newline: false,
            }],
            height: line_height,
            width: x,
            default_line_height: line_height,
            fonts: vec![FontInfo {
                key: FontKey(1),
                post_script_name: "ExampleFont".into(),
                size: f64::from(role.style().size),
                is_color: false,
            }],
            utf16_len: utf16,
        })
    }
}

impl TextSurfaceTextRenderer for ExampleTextHost {
    fn push_visible(
        &mut self,
        _: &mut Scene,
        paragraph: &Paragraph,
        _: Point,
        color: Rgba,
        _: Rect,
    ) {
        for line in &paragraph.lines {
            for run in &line.runs {
                for g in &run.glyphs {
                    self.sample_alphas.push((g.cluster_utf16.start, color.a));
                }
            }
        }
    }
}

fn main() {
    const ROOT: ComponentId = ComponentId(1);
    const PLAIN: ComponentId = ComponentId(2);
    const READONLY: ComponentId = ComponentId(3);
    const RICH: ComponentId = ComponentId(4);

    let cfg = TextRevealState::config();
    let plain_state = TextRevealState::new();
    let readonly_state = TextRevealState::with_baseline("History: ");
    let rich_state = TextRevealState::new();

    let mut host = ContentHost::new(Content::new(
        ROOT,
        StackContent::vertical(
            8.0,
            vec![
                Content::new(
                    PLAIN,
                    TextContent::new("Streaming").with_text_reveal(plain_state.clone()),
                ),
                Content::new(
                    READONLY,
                    TextFieldContent::read_only_content(
                        "Summary",
                        "History: new",
                        proposal::TextRole::UiBody,
                    )
                    .with_text_reveal(readonly_state.clone()),
                ),
                Content::new(
                    RICH,
                    RichContent::new("msg", 1, RichDocument::from_markdown("# Title 中文"))
                        .unwrap()
                        .with_text_reveal(rich_state.clone()),
                ),
            ],
        ),
    ))
    .unwrap();

    let mut text = ExampleTextHost::new();
    let bounds = Rect::new(0.0, 0.0, 480.0, 240.0);
    let palette = Palette::from(Theme::LIGHT);

    text.begin_step(0, false);
    host.render(&mut Scene::new(), &mut text, bounds, bounds, palette)
        .unwrap();
    assert!(text.animation_requested);
    println!(
        "t=0ms: active_spans=(plain={}, readonly={}, rich={}) frames_requested={}",
        plain_state.active_span_count(),
        readonly_state.active_span_count(),
        rich_state.active_span_count(),
        text.animation_requested
    );

    // Stream an overlapping Markdown batch at t=80ms without resetting batch 1.
    let rich = host
        .get_mut(RICH)
        .unwrap()
        .component_mut::<RichContent>()
        .unwrap();
    let ver = rich.version();
    rich.update(
        &ver,
        2,
        RichDocument::from_markdown("# Title 中文\n\nNext 👩🏽‍💻"),
    )
    .unwrap();
    text.begin_step(80, false);
    host.render(&mut Scene::new(), &mut text, bounds, bounds, palette)
        .unwrap();
    let shapes_after_append = text.shape_calls;
    assert_eq!(rich_state.active_span_count(), 2);
    println!(
        "t=80ms (overlap): rich_spans={} shapes={}",
        rich_state.active_span_count(),
        shapes_after_append
    );

    // Advance via repaint_current: zero extra text shaping.
    text.begin_step(160, false);
    host.repaint_current(&mut Scene::new(), &mut text, bounds, bounds, palette)
        .unwrap();
    assert_eq!(text.shape_calls, shapes_after_append);
    assert!(text.animation_requested);
    println!(
        "t=160ms (repaint_current): rich_spans={} shapes={} frames_requested={}",
        rich_state.active_span_count(),
        text.shape_calls,
        text.animation_requested
    );

    // Settle after batch 2 duration + capped stagger and verify zero idle frames.
    let settle_ms = 80 + (cfg.duration + cfg.stagger_cap).as_millis() as u64 + 5;
    text.begin_step(settle_ms, false);
    host.repaint_current(&mut Scene::new(), &mut text, bounds, bounds, palette)
        .unwrap();
    assert!(!text.animation_requested);
    assert_eq!(plain_state.active_span_count(), 0);
    assert_eq!(readonly_state.active_span_count(), 0);
    assert_eq!(rich_state.active_span_count(), 0);

    // Reduced motion check: 80ms duration starting at 60%, zero sweeping stagger.
    let rm_state = TextRevealState::new();
    let mut rm_rich = RichContent::new("rm", 1, RichDocument::from_markdown("Quiet fade"))
        .unwrap()
        .with_text_reveal(rm_state.clone());
    text.begin_step(0, true);
    let mut scene = Scene::new();
    tekes_ui_controls::composition::Component::arrange(&mut rm_rich, &mut text, bounds, bounds);
    tekes_ui_controls::composition::Component::paint(
        &mut rm_rich,
        &mut scene,
        &mut text,
        bounds,
        bounds,
        palette.into(),
    );
    assert!(text.animation_requested);
    assert!((text.sample_alphas[0].1 - cfg.reduced_initial_opacity).abs() < 1e-5);
    text.begin_step(
        (cfg.reduced_duration + cfg.reduced_stagger_cap).as_millis() as u64,
        true,
    );
    tekes_ui_controls::composition::Component::paint(
        &mut rm_rich,
        &mut scene,
        &mut text,
        bounds,
        bounds,
        palette.into(),
    );
    assert!(!text.animation_requested);

    println!(
        "OK: normal={}ms + stagger<={}ms ({:.0}%->100%), reduced={}ms + stagger<={}ms ({:.0}%->100%), idle_frames_after_settle=false",
        cfg.duration.as_millis(),
        cfg.stagger_cap.as_millis(),
        cfg.initial_opacity * 100.0,
        cfg.reduced_duration.as_millis(),
        cfg.reduced_stagger_cap.as_millis(),
        cfg.reduced_initial_opacity * 100.0
    );
}
