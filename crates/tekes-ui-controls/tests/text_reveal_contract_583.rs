use std::{rc::Rc, time::Duration};
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlMotionContext, TextRevealState, TextSurfaceHost,
    TextSurfaceTextRenderer,
    composition::{
        Component, ComponentId, Content, ContentEvent, ContentHost, ContentTheme, RichContent,
        RichDocument, StackContent, TextContent, TextFieldContent,
    },
};
use tekes_ui_motion::typing::MAX_ACTIVE_ARRIVAL_SPANS;
use tekes_ui_scene::{FontKey, Point, Rect, Scene, Size};
use tekes_ui_text::{
    FontInfo, GraphemeSpan, LabelForeground, LabelForegroundRun, LabelLayout, LabelOptions,
    LabelOverflow, LabelSourceVersion, Line, Paragraph, SemanticLabel, ShapedGlyph, ShapedRun,
};
use tekes_ui_tokens::{Palette, Rgba, Theme, proposal};

#[derive(Clone, Debug, PartialEq)]
struct DrawnGlyph {
    utf16_start: usize,
    utf16_end: usize,
    id: u16,
    x: f64,
    y: f64,
    color: Rgba,
}

#[derive(Default)]
struct RecordingRevealHost {
    now: Duration,
    reduced_motion: bool,
    animation_frames_allowed: bool,
    animation_requested: bool,
    shape_calls: usize,
    label_shape_calls: usize,
    drawn: Vec<DrawnGlyph>,
    fallback_draws: Vec<(String, Rgba)>,
}

impl RecordingRevealHost {
    fn new() -> Self {
        Self {
            now: Duration::ZERO,
            reduced_motion: false,
            animation_frames_allowed: true,
            animation_requested: false,
            shape_calls: 0,
            label_shape_calls: 0,
            drawn: Vec::new(),
            fallback_draws: Vec::new(),
        }
    }

    fn reset_frame(&mut self, ms: u64) {
        self.now = Duration::from_millis(ms);
        self.animation_requested = false;
        self.drawn.clear();
        self.fallback_draws.clear();
    }

    fn glyphs_at(&self, utf16_start: usize) -> Vec<&DrawnGlyph> {
        self.drawn
            .iter()
            .filter(|g| g.utf16_start <= utf16_start && utf16_start < g.utf16_end)
            .collect()
    }
}

/// Deterministic cluster tokenizer covering ASCII, CJK, `e\u{0301}` combining mark,
/// `fi` ligature, and `👩🏽‍💻` ZWJ Emoji sequence for headless verification.
fn shape_clusters(text: &str) -> Vec<(String, f64)> {
    let mut out = Vec::new();
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        let (start, ch) = chars[i];
        if ch == 'f' && chars.get(i + 1).is_some_and(|(_, next)| *next == 'i') {
            let end = chars.get(i + 2).map_or(text.len(), |(pos, _)| *pos);
            out.push((text[start..end].to_owned(), 11.0));
            i += 2;
            continue;
        }
        if ch == 'e'
            && chars
                .get(i + 1)
                .is_some_and(|(_, next)| *next == '\u{0301}')
        {
            let end = chars.get(i + 2).map_or(text.len(), |(pos, _)| *pos);
            out.push((text[start..end].to_owned(), 8.0));
            i += 2;
            continue;
        }
        if text[start..].starts_with("👩🏽‍💻") {
            let slice = "👩🏽‍💻";
            out.push((slice.to_owned(), 16.0));
            while i < chars.len() && chars[i].0 < start + slice.len() {
                i += 1;
            }
            continue;
        }
        let end = chars.get(i + 1).map_or(text.len(), |(pos, _)| *pos);
        let width = if ch == '\n' {
            0.0
        } else if ch.is_ascii() {
            8.0
        } else {
            16.0
        };
        out.push((text[start..end].to_owned(), width));
        i += 1;
    }
    out
}

fn build_paragraph(text: &str, role: proposal::TextRole, width: Option<f32>) -> Paragraph {
    let line_height = f64::from(role.style().line_height);
    let ascent = line_height * 0.8;
    let descent = line_height - ascent;
    let max_w = width.map_or(f64::INFINITY, |w| f64::from(w.max(1.0)));
    let font_key = FontKey(1);

    let mut lines = Vec::new();
    let mut y = 0.0;
    let mut utf16 = 0usize;
    let mut byte = 0usize;
    let mut widest = 0.0_f64;

    let segments: Vec<&str> = if text.is_empty() {
        vec![""]
    } else {
        text.split_inclusive('\n').collect()
    };

    for segment in segments {
        let has_nl = segment.ends_with('\n');
        let clusters = shape_clusters(segment);
        let mut line_glyphs = Vec::new();
        let mut line_carets = Vec::new();
        let mut line_graphemes = Vec::new();
        let mut x = 0.0_f64;
        let mut line_u16_start = utf16;
        let mut line_byte_start = byte;

        let flush_line = |lines: &mut Vec<Line>,
                          y: &mut f64,
                          widest: &mut f64,
                          mut carets: Vec<(usize, f64)>,
                          glyphs: Vec<ShapedGlyph>,
                          graphemes: Vec<GraphemeSpan>,
                          u16_range: std::ops::Range<usize>,
                          byte_range: std::ops::Range<usize>,
                          line_x: f64,
                          ends_nl: bool| {
            carets.push((u16_range.end, line_x));
            *widest = widest.max(line_x);
            let runs = if glyphs.is_empty() {
                Vec::new()
            } else {
                vec![ShapedRun {
                    font: font_key,
                    utf16: u16_range.clone(),
                    glyphs,
                }]
            };
            lines.push(Line {
                index: lines.len(),
                utf16: u16_range,
                bytes: byte_range,
                ascent,
                descent,
                leading: 0.0,
                height: line_height,
                top: *y,
                baseline_y: *y + ascent,
                width: line_x,
                width_trimmed: line_x,
                runs,
                carets,
                graphemes,
                has_newline: ends_nl,
            });
            *y += line_height;
        };

        for (idx, (cluster, advance)) in clusters.iter().enumerate() {
            let is_nl = cluster == "\n";
            let c_u16 = cluster.encode_utf16().count();
            let c_bytes = cluster.len();
            if !is_nl && x > 0.0 && x + advance > max_w {
                flush_line(
                    &mut lines,
                    &mut y,
                    &mut widest,
                    std::mem::take(&mut line_carets),
                    std::mem::take(&mut line_glyphs),
                    std::mem::take(&mut line_graphemes),
                    line_u16_start..utf16,
                    line_byte_start..byte,
                    x,
                    false,
                );
                line_u16_start = utf16;
                line_byte_start = byte;
                x = 0.0;
            }
            line_carets.push((utf16, x));
            if !is_nl {
                let id = cluster
                    .chars()
                    .next()
                    .map_or(1, |ch| (ch as u32 % 50000) as u16);
                line_glyphs.push(ShapedGlyph {
                    id: id.max((idx % 100) as u16),
                    x,
                    y: 0.0,
                    utf16_index: utf16,
                    cluster_utf16: utf16..utf16 + c_u16,
                });
                line_graphemes.push(GraphemeSpan {
                    start: utf16,
                    end: utf16 + c_u16,
                    x_start: x,
                    x_end: x + advance,
                });
                x += advance;
            }
            utf16 += c_u16;
            byte += c_bytes;
        }
        flush_line(
            &mut lines,
            &mut y,
            &mut widest,
            line_carets,
            line_glyphs,
            line_graphemes,
            line_u16_start..utf16,
            line_byte_start..byte,
            x,
            has_nl,
        );
    }

    if text.ends_with('\n') {
        lines.push(Line {
            index: lines.len(),
            utf16: utf16..utf16,
            bytes: byte..byte,
            ascent,
            descent,
            leading: 0.0,
            height: line_height,
            top: y,
            baseline_y: y + ascent,
            width: 0.0,
            width_trimmed: 0.0,
            runs: Vec::new(),
            carets: vec![(utf16, 0.0)],
            graphemes: Vec::new(),
            has_newline: false,
        });
        y += line_height;
    }

    Paragraph {
        lines,
        height: y.max(line_height),
        width: widest,
        default_line_height: line_height,
        fonts: vec![FontInfo {
            key: font_key,
            post_script_name: "TestFont".into(),
            size: f64::from(role.style().size),
            is_color: false,
        }],
        utf16_len: utf16,
    }
}

impl ButtonTextRenderer for RecordingRevealHost {
    fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
        Some(self)
    }
    fn motion_context(&self) -> Option<ControlMotionContext> {
        Some(ControlMotionContext {
            now: self.now,
            reduced_motion: self.reduced_motion,
        })
    }
    fn animation_frames_allowed(&self) -> bool {
        self.animation_frames_allowed
    }
    fn request_animation_frame(&mut self) {
        self.animation_requested = true;
    }
    fn measure(&mut self, text: &str, role: proposal::TextRole, max_width: f32) -> Size {
        let p = build_paragraph(text, role, max_width.is_finite().then_some(max_width));
        Size::new((p.width as f32).min(max_width), p.height as f32)
    }
    fn first_baseline(
        &mut self,
        _text: &str,
        role: proposal::TextRole,
        _max_width: f32,
    ) -> Option<f32> {
        Some(role.style().line_height * 0.8)
    }
    fn draw(
        &mut self,
        _scene: &mut Scene,
        text: &str,
        _role: proposal::TextRole,
        _rect: Rect,
        _align: ButtonTextAlign,
        ink: Rgba,
    ) {
        self.fallback_draws.push((text.to_owned(), ink));
    }
}

impl TextSurfaceHost for RecordingRevealHost {
    fn type_scale(&self) -> f32 {
        1.0
    }
    fn shape_surface(
        &mut self,
        text: &str,
        role: proposal::TextRole,
        width: Option<f32>,
    ) -> Rc<Paragraph> {
        self.shape_calls += 1;
        Rc::new(build_paragraph(text, role, width))
    }
    fn shape_label(
        &mut self,
        text: &str,
        role: proposal::TextRole,
        width: f32,
        _options: LabelOptions,
    ) -> Option<Rc<LabelLayout>> {
        self.label_shape_calls += 1;
        let p = build_paragraph(text, role, width.is_finite().then_some(width));
        let w = p.width;
        Some(Rc::new(LabelLayout::new(text, p, w, 0.0, Vec::new())))
    }
    fn shape_semantic_label(
        &mut self,
        label: &SemanticLabel,
        role: proposal::TextRole,
        width: f32,
        options: LabelOptions,
    ) -> Option<Rc<LabelLayout>> {
        self.shape_label(label.text(), role, width, options)
    }
}

impl TextSurfaceTextRenderer for RecordingRevealHost {
    fn push_visible(
        &mut self,
        _scene: &mut Scene,
        paragraph: &Paragraph,
        origin: Point,
        color: Rgba,
        clip: Rect,
    ) {
        for line in &paragraph.lines {
            let line_top = origin.y + line.top as f32;
            let line_bottom = origin.y + (line.top + line.height) as f32;
            if line_bottom < clip.min_y() || line_top > clip.max_y() {
                continue;
            }
            for run in &line.runs {
                for g in &run.glyphs {
                    self.drawn.push(DrawnGlyph {
                        utf16_start: g.cluster_utf16.start,
                        utf16_end: g.cluster_utf16.end,
                        id: g.id,
                        x: f64::from(origin.x) + g.x,
                        y: f64::from(origin.y) + line.baseline_y + g.y,
                        color,
                    });
                }
            }
        }
    }
}

fn palette() -> Palette {
    Palette::from(Theme::LIGHT)
}

fn paint_component(
    component: &mut impl Component,
    host: &mut RecordingRevealHost,
    rect: Rect,
) -> Scene {
    let mut scene = Scene::new();
    component.arrange(host, rect, rect);
    component.paint(&mut scene, host, rect, rect, ContentTheme::from(palette()));
    scene
}

#[test]
fn static_text_and_rich_content_disable_reveal_by_default() {
    let mut host = RecordingRevealHost::new();
    let frame = Rect::new(0.0, 0.0, 320.0, 120.0);

    let mut plain = TextContent::new("Static text");
    plain.paint(
        &mut Scene::new(),
        &mut host,
        frame,
        frame,
        ContentTheme::from(palette()),
    );
    assert!(!host.animation_requested);
    assert_eq!(host.fallback_draws.len(), 1);
    assert_eq!(host.fallback_draws[0].1.a, 1.0);

    host.reset_frame(0);
    let mut rich =
        RichContent::new("static-doc", 1, RichDocument::from_markdown("Static MD")).unwrap();
    paint_component(&mut rich, &mut host, frame);
    assert!(!host.animation_requested);
    assert!(!host.drawn.is_empty());
    assert!(host.drawn.iter().all(|g| g.color.a == 1.0));
}

#[test]
fn rich_content_empty_initial_arrival_and_rebuild_preserves_overlapping_timers() {
    let state = TextRevealState::new();
    let mut host = RecordingRevealHost::new();
    let frame = Rect::new(0.0, 0.0, 360.0, 160.0);

    // First non-empty batch starting from empty state animates from 16% with head-to-tail stagger.
    host.reset_frame(0);
    let mut r1 = RichContent::new("stream", 1, RichDocument::from_markdown("Hello"))
        .unwrap()
        .with_text_reveal(state.clone());
    paint_component(&mut r1, &mut host, frame);
    assert!(host.animation_requested);
    assert!(state.is_animating());
    assert!((host.glyphs_at(0)[0].color.a - 0.16).abs() < 1e-5);
    assert!((host.glyphs_at(4)[0].color.a - 0.16).abs() < 1e-5);

    // Rebuilding RichContent on batch 2 keeps batch 1's timer and starts batch 2 independently.
    host.reset_frame(80);
    let mut r2 = RichContent::new("stream", 2, RichDocument::from_markdown("Hello world"))
        .unwrap()
        .with_text_reveal(state.clone());
    paint_component(&mut r2, &mut host, frame);
    assert!(host.animation_requested);
    assert_eq!(state.active_span_count(), 2);
    let a_head = host.glyphs_at(0)[0].color.a;
    let a_tail = host.glyphs_at(4)[0].color.a;
    let a_second = host.glyphs_at(6)[0].color.a;
    assert!(a_head > 0.35 && a_head < 0.45);
    assert!(a_head > a_tail && a_tail > 0.16);
    assert!((a_second - 0.16).abs() < 1e-5);

    // At 270ms (230ms + 40ms stagger), batch 1 settles while batch 2 continues.
    host.reset_frame(270);
    let mut r3 = RichContent::new("stream", 3, RichDocument::from_markdown("Hello world"))
        .unwrap()
        .with_text_reveal(state.clone());
    paint_component(&mut r3, &mut host, frame);
    assert_eq!(host.glyphs_at(0)[0].color.a, 1.0);
    assert_eq!(host.glyphs_at(4)[0].color.a, 1.0);
    assert!(host.glyphs_at(6)[0].color.a < 1.0);
    assert!(host.animation_requested);

    // At 360ms (80 + 230 + 50ms stagger), everything is settled and stops requesting frames.
    host.reset_frame(360);
    paint_component(&mut r3, &mut host, frame);
    assert!(!host.animation_requested);
    assert!(!state.is_animating());
    assert_eq!(state.active_span_count(), 0);
    assert!(host.drawn.iter().all(|g| g.color.a == 1.0));
}

#[test]
fn rich_content_in_place_update_preserves_reveal_and_selection() {
    let state = TextRevealState::new();
    let mut host = RecordingRevealHost::new();
    let frame = Rect::new(0.0, 0.0, 360.0, 160.0);

    let mut rich = RichContent::new("inplace", 1, RichDocument::from_markdown("Start "))
        .unwrap()
        .with_text_reveal(state.clone());
    let v1 = rich.version();
    host.reset_frame(0);
    paint_component(&mut rich, &mut host, frame);

    let _v2 = rich
        .update(&v1, 2, RichDocument::from_markdown("Start tail"))
        .unwrap();
    host.reset_frame(40);
    paint_component(&mut rich, &mut host, frame);
    assert!(host.animation_requested);
    assert!(host.glyphs_at(0)[0].color.a > host.glyphs_at(6)[0].color.a);

    // New content immediately participates in layout, hit-testing, and selection.
    let layout = rich.semantic_text_layout().unwrap();
    assert_eq!(layout.input.text, "Start tail");
    let end_utf16 = layout.input.text.encode_utf16().count();
    let resp = rich.accessibility_action(
        None,
        &tekes_ui_controls::composition::AccessibilityAction::SetSelection(6..end_utf16),
    );
    assert!(resp.consumed);
    let snap = rich.text_input_snapshot().unwrap();
    assert_eq!(snap.selection, 6..end_utf16);
}

#[test]
fn rich_content_history_baseline_reflow_and_non_append_never_replay() {
    let initial = RichDocument::from_styled_markdown("History prefix");
    assert_eq!(initial.text(), "History prefix");
    let state = TextRevealState::with_baseline(initial.text());
    let mut host = RecordingRevealHost::new();
    let wide = Rect::new(0.0, 0.0, 400.0, 160.0);
    let narrow = Rect::new(0.0, 0.0, 64.0, 240.0);

    let mut rich = RichContent::new("history", 1, initial)
        .unwrap()
        .with_text_reveal(state.clone());
    let v1 = rich.version();
    host.reset_frame(0);
    paint_component(&mut rich, &mut host, wide);
    assert!(!host.animation_requested);
    assert!(host.drawn.iter().all(|g| g.color.a == 1.0));

    // Reflowing width never replays settled text.
    host.reset_frame(16);
    paint_component(&mut rich, &mut host, narrow);
    assert!(!host.animation_requested);
    assert!(host.drawn.iter().all(|g| g.color.a == 1.0));

    // Replacement never replays rewritten text.
    let v2_doc = RichDocument::from_styled_markdown("Replaced **bold");
    assert_eq!(v2_doc.text(), "Replaced **bold");
    let v2 = rich.update(&v1, 2, v2_doc).unwrap();
    host.reset_frame(32);
    paint_component(&mut rich, &mut host, wide);
    assert!(!host.animation_requested);
    assert!(host.drawn.iter().all(|g| g.color.a == 1.0));

    // Pure Markdown bold delimiter collapse (no new visible characters) never replays.
    let v3_doc = RichDocument::from_styled_markdown("Replaced **bold**");
    assert_eq!(v3_doc.text(), "Replaced bold");
    let v3 = rich.update(&v2, 3, v3_doc).unwrap();
    host.reset_frame(48);
    paint_component(&mut rich, &mut host, wide);
    assert!(!host.animation_requested);
    assert!(host.drawn.iter().all(|g| g.color.a == 1.0));

    // Deletion never replays.
    let v4_doc = RichDocument::from_styled_markdown("Replaced");
    assert_eq!(v4_doc.text(), "Replaced");
    let v4 = rich.update(&v3, 4, v4_doc).unwrap();
    host.reset_frame(64);
    paint_component(&mut rich, &mut host, wide);
    assert!(!host.animation_requested);
    assert!(host.drawn.iter().all(|g| g.color.a == 1.0));

    // Non-prefix edit (prepend / middle rewrite) never replays.
    let v5_doc = RichDocument::from_styled_markdown("Changed Replaced");
    assert_eq!(v5_doc.text(), "Changed Replaced");
    let _v5 = rich.update(&v4, 5, v5_doc).unwrap();
    host.reset_frame(80);
    paint_component(&mut rich, &mut host, wide);
    assert!(!host.animation_requested);
    assert!(host.drawn.iter().all(|g| g.color.a == 1.0));
}

#[test]
fn rich_content_closing_bold_with_new_suffix_fades_only_new_text() {
    let mut host = RecordingRevealHost::new();
    let frame = Rect::new(0.0, 0.0, 400.0, 160.0);

    // 1. Closing bold delimiter + appending a new word (via per-batch rebuild).
    let open = RichDocument::from_styled_markdown("Replaced **bold");
    assert_eq!(open.text(), "Replaced **bold");
    let state = TextRevealState::with_baseline(open.text());
    let mut r1 = RichContent::new("bold-stream", 1, open)
        .unwrap()
        .with_text_reveal(state.clone());
    host.reset_frame(0);
    paint_component(&mut r1, &mut host, frame);
    assert!(!host.animation_requested);
    assert!(host.drawn.iter().all(|g| g.color.a == 1.0));

    let closed_plus_suffix = RichDocument::from_styled_markdown("Replaced **bold** next");
    assert_eq!(closed_plus_suffix.text(), "Replaced bold next");
    let mut r2 = RichContent::new("bold-stream", 2, closed_plus_suffix)
        .unwrap()
        .with_text_reveal(state.clone());
    host.reset_frame(20);
    paint_component(&mut r2, &mut host, frame);
    assert!(host.animation_requested);
    // "Replaced bold" (0..13) stays 100% settled; "next" (14..18) fades in from 16%.
    for idx in 0..13 {
        for glyph in host.glyphs_at(idx) {
            assert_eq!(glyph.color.a, 1.0, "existing utf16 {idx} must not replay");
        }
    }
    for idx in 14..18 {
        let glyphs = host.glyphs_at(idx);
        assert!(!glyphs.is_empty(), "missing glyph at utf16 {idx}");
        assert!(
            (glyphs[0].color.a - 0.16).abs() < 1e-5,
            "new utf16 {idx} expected alpha 0.16, got {}",
            glyphs[0].color.a
        );
    }

    host.reset_frame(290);
    paint_component(&mut r2, &mut host, frame);
    assert!(!host.animation_requested);
    assert!(host.drawn.iter().all(|g| g.color.a == 1.0));

    // 2. Completing a partial word inside bold + appending a new suffix (via in-place update).
    let partial_open = RichDocument::from_styled_markdown("Hello **wor");
    assert_eq!(partial_open.text(), "Hello **wor");
    let partial_state = TextRevealState::with_baseline(partial_open.text());
    let mut rich = RichContent::new("bold-partial", 1, partial_open)
        .unwrap()
        .with_text_reveal(partial_state);
    let v1 = rich.version();
    host.reset_frame(0);
    paint_component(&mut rich, &mut host, frame);
    assert!(!host.animation_requested);

    let partial_close = RichDocument::from_styled_markdown("Hello **world** next");
    assert_eq!(partial_close.text(), "Hello world next");
    let _v2 = rich.update(&v1, 2, partial_close).unwrap();
    host.reset_frame(20);
    paint_component(&mut rich, &mut host, frame);
    assert!(host.animation_requested);
    // "Hello wor" (0..9) stays settled; "ld" (9..11) and "next" (12..16) fade in from 16%.
    for idx in 0..9 {
        for glyph in host.glyphs_at(idx) {
            assert_eq!(glyph.color.a, 1.0, "existing utf16 {idx} must not replay");
        }
    }
    for idx in [9, 10, 12, 13, 14, 15] {
        let glyphs = host.glyphs_at(idx);
        assert!(!glyphs.is_empty(), "missing glyph at utf16 {idx}");
        assert!(
            (glyphs[0].color.a - 0.16).abs() < 1e-5,
            "new utf16 {idx} expected alpha 0.16, got {}",
            glyphs[0].color.a
        );
    }

    host.reset_frame(310);
    paint_component(&mut rich, &mut host, frame);
    assert!(!host.animation_requested);
    assert!(host.drawn.iter().all(|g| g.color.a == 1.0));
}

#[test]
fn rich_content_long_pause_long_document_and_repaint_current_zero_reshape() {
    const ROOT: ComponentId = ComponentId(58301);
    const DOC: ComponentId = ComponentId(58302);

    let state = TextRevealState::new();
    let mut host = RecordingRevealHost::new();
    let frame = Rect::new(0.0, 0.0, 420.0, 180.0);

    let mut content_host = ContentHost::new(Content::new(
        ROOT,
        StackContent::vertical(
            0.0,
            vec![Content::new(
                DOC,
                RichContent::new("long", 1, RichDocument::from_markdown("Seed"))
                    .unwrap()
                    .with_text_reveal(state.clone()),
            )],
        ),
    ))
    .unwrap();

    host.reset_frame(0);
    content_host
        .render(&mut Scene::new(), &mut host, frame, frame, palette())
        .unwrap();
    assert!(host.animation_requested);

    // Long pause: after settling, no animation frame is requested.
    host.reset_frame(5_000);
    content_host
        .repaint_current(&mut Scene::new(), &mut host, frame, frame, palette())
        .unwrap();
    assert!(!host.animation_requested);
    assert_eq!(state.active_span_count(), 0);

    // Rapid burst of 200 streaming appends stays bounded.
    let mut src = String::from("Seed");
    for i in 0..200u64 {
        let rich = content_host
            .get_mut(DOC)
            .unwrap()
            .component_mut::<RichContent>()
            .unwrap();
        let ver = rich.version();
        src.push_str(&format!(" t{i}"));
        rich.update(&ver, ver.revision() + 1, RichDocument::from_markdown(&src))
            .unwrap();
        host.reset_frame(5_000 + i * 2);
        content_host
            .render(&mut Scene::new(), &mut host, frame, frame, palette())
            .unwrap();
        assert!(state.active_span_count() <= MAX_ACTIVE_ARRIVAL_SPANS);
    }

    // Subsequent animation frames via repaint_current perform zero reshaping.
    let shapes_before = host.shape_calls;
    host.reset_frame(5_440);
    assert!(content_host.can_repaint_current());
    content_host
        .repaint_current(&mut Scene::new(), &mut host, frame, frame, palette())
        .unwrap();
    assert_eq!(host.shape_calls, shapes_before);
    assert!(host.animation_requested);

    host.reset_frame(5_800);
    content_host
        .repaint_current(&mut Scene::new(), &mut host, frame, frame, palette())
        .unwrap();
    assert_eq!(host.shape_calls, shapes_before);
    assert!(!host.animation_requested);
    assert_eq!(state.active_span_count(), 0);
}

#[test]
fn rich_content_unicode_clusters_styles_and_bit_identical_glyph_positions() {
    let prefix = "# Title 中文\n\nPrefix ";
    let suffix =
        "fi e\u{0301} 👩🏽‍💻 [link](https://example.com) ~~del~~ `code`\n\n```rust\nlet x = 1;\n```";
    let full = format!("{prefix}{suffix}");
    let state = TextRevealState::with_baseline(RichDocument::from_markdown(prefix).text());
    let mut host = RecordingRevealHost::new();
    let frame = Rect::new(0.0, 0.0, 480.0, 320.0);

    let mut rich = RichContent::new("unicode", 1, RichDocument::from_markdown(prefix))
        .unwrap()
        .with_text_reveal(state.clone());
    let v1 = rich.version();
    host.reset_frame(0);
    paint_component(&mut rich, &mut host, frame);

    let _v2 = rich
        .update(&v1, 2, RichDocument::from_markdown(&full))
        .unwrap();
    host.reset_frame(20);
    let mid_scene = paint_component(&mut rich, &mut host, frame);
    let mut mid_glyphs = host.drawn.clone();
    mid_glyphs.sort_by_key(|g| (g.utf16_start, g.id));
    assert!(!mid_scene.is_empty());
    assert!(host.animation_requested);
    let emoji_pos = rich
        .document()
        .text()
        .find("👩🏽‍💻")
        .map(|b| rich.document().text()[..b].encode_utf16().count())
        .unwrap();
    let emoji_mid = host.glyphs_at(emoji_pos);
    assert!(!emoji_mid.is_empty());
    assert!(emoji_mid[0].color.a < 1.0 && emoji_mid[0].color.a >= 0.16);
    assert!(emoji_mid.iter().all(|g| g.color.a == emoji_mid[0].color.a));

    // Settled frame must place every glyph at identical (x, y) coordinates and preserve RGB.
    host.reset_frame(360);
    paint_component(&mut rich, &mut host, frame);
    let mut end_glyphs = host.drawn.clone();
    end_glyphs.sort_by_key(|g| (g.utf16_start, g.id));
    assert!(!host.animation_requested);
    assert_eq!(mid_glyphs.len(), end_glyphs.len());
    for (m, e) in mid_glyphs.iter().zip(end_glyphs.iter()) {
        assert_eq!(m.utf16_start, e.utf16_start);
        assert_eq!(m.id, e.id);
        assert_eq!(m.x, e.x);
        assert_eq!(m.y, e.y);
        assert_eq!(m.color.r, e.color.r);
        assert_eq!(m.color.g, e.color.g);
        assert_eq!(m.color.b, e.color.b);
    }
}

#[test]
fn reduced_motion_uses_80ms_60_percent_and_mid_flight_switch_never_dips() {
    let state = TextRevealState::new();
    let mut host = RecordingRevealHost::new();
    host.reduced_motion = true;
    let frame = Rect::new(0.0, 0.0, 320.0, 120.0);

    let mut rich = RichContent::new("rm", 1, RichDocument::from_markdown("Reduced"))
        .unwrap()
        .with_text_reveal(state.clone());
    host.reset_frame(0);
    paint_component(&mut rich, &mut host, frame);
    assert!(host.animation_requested);
    assert!((host.glyphs_at(0)[0].color.a - 0.60).abs() < 1e-5);

    host.reset_frame(80);
    paint_component(&mut rich, &mut host, frame);
    assert!(!host.animation_requested);
    assert!(host.drawn.iter().all(|g| g.color.a == 1.0));

    // Mid-flight normal -> reduced switch never dims backward.
    let mid_state = TextRevealState::new();
    host.reduced_motion = false;
    let mut mid = RichContent::new("rm-mid", 1, RichDocument::from_markdown("Switch"))
        .unwrap()
        .with_text_reveal(mid_state.clone());
    host.reset_frame(100);
    paint_component(&mut mid, &mut host, frame);
    let start_alpha = host.glyphs_at(0)[0].color.a;
    assert!((start_alpha - 0.16).abs() < 1e-5);

    host.reduced_motion = true;
    host.reset_frame(120);
    paint_component(&mut mid, &mut host, frame);
    let switched_alpha = host.glyphs_at(0)[0].color.a;
    assert!(switched_alpha >= start_alpha && switched_alpha >= 0.60);

    host.reset_frame(180);
    paint_component(&mut mid, &mut host, frame);
    assert!(!host.animation_requested);

    // Turning Reduced Motion back off never replays settled text.
    host.reduced_motion = false;
    host.reset_frame(200);
    paint_component(&mut mid, &mut host, frame);
    assert!(!host.animation_requested);
    assert!(host.drawn.iter().all(|g| g.color.a == 1.0));
}

#[test]
fn plain_text_content_label_layout_semantic_label_and_readonly_field_share_api() {
    let mut host = RecordingRevealHost::new();
    let frame = Rect::new(0.0, 0.0, 360.0, 200.0);

    // 1. Plain TextContent with ContentHost::repaint_current zero-reshape check.
    let plain_state = TextRevealState::new();
    let mut ch = ContentHost::new(Content::new(
        ComponentId(10),
        TextContent::new("Plain").with_text_reveal(plain_state.clone()),
    ))
    .unwrap();
    host.reset_frame(0);
    ch.render(&mut Scene::new(), &mut host, frame, frame, palette())
        .unwrap();
    assert!(host.animation_requested);
    assert!((host.glyphs_at(0)[0].color.a - 0.16).abs() < 1e-5);
    let shapes_after_first = host.shape_calls;
    host.reset_frame(270);
    assert!(ch.can_repaint_current());
    ch.repaint_current(&mut Scene::new(), &mut host, frame, frame, palette())
        .unwrap();
    assert_eq!(host.shape_calls, shapes_after_first);
    assert!(!host.animation_requested);
    assert!(host.drawn.iter().all(|g| g.color.a == 1.0));

    // 2. TextContent + LabelLayout + SemanticLabel.
    let label_state = TextRevealState::new();
    let semantic = SemanticLabel::new(
        LabelSourceVersion {
            source: 1,
            revision: 1,
        },
        "OK ready",
        vec![LabelForegroundRun {
            utf16: 0..2,
            foreground: LabelForeground::Positive,
        }],
    )
    .unwrap();
    let mut label_host = ContentHost::new(
        Content::new(
            ComponentId(11),
            TextContent::new("OK ready").with_text_reveal(label_state.clone()),
        )
        .with_semantic_label(
            semantic,
            LabelOptions::single_line(LabelOverflow::TailEllipsis),
        )
        .unwrap(),
    )
    .unwrap();
    host.reset_frame(0);
    label_host
        .render(&mut Scene::new(), &mut host, frame, frame, palette())
        .unwrap();
    assert!(host.animation_requested);
    assert!(host.glyphs_at(0)[0].color.a < 1.0);
    assert!(host.label_shape_calls >= 1);

    host.reset_frame(300);
    label_host
        .repaint_current(&mut Scene::new(), &mut host, frame, frame, palette())
        .unwrap();
    assert!(!host.animation_requested);
    assert!(host.drawn.iter().all(|g| g.color.a == 1.0));

    // 3. TextFieldContent::read_only_content shares the exact same TextRevealState API.
    let ro_state = TextRevealState::with_baseline("Hello ");
    let mut ro =
        TextFieldContent::read_only_content("Prose", "Hello reader", proposal::TextRole::UiBody)
            .with_text_reveal(ro_state.clone());
    host.reset_frame(0);
    paint_component(&mut ro, &mut host, frame);
    assert!(host.animation_requested);
    assert_eq!(host.glyphs_at(0)[0].color.a, 1.0);
    assert!((host.glyphs_at(6)[0].color.a - 0.16).abs() < 1e-5);

    host.reset_frame(280);
    paint_component(&mut ro, &mut host, frame);
    assert!(!host.animation_requested);
    assert!(host.drawn.iter().all(|g| g.color.a == 1.0));

    // Clear selection/event path remains usable with reveal attached.
    let _ = ro.event(&ContentEvent::Cancel);
}

#[test]
fn intra_batch_stagger_smooths_5_10_20_char_batches_with_cap_and_zero_backlog() {
    let mut host = RecordingRevealHost::new();
    let frame = Rect::new(0.0, 0.0, 640.0, 200.0);

    for (batch, expected_settle_ms) in [
        ("你好ABC", 270u64),
        ("你好ABC世界123", 315u64),
        ("0123456789abcdefghij", 315u64),
    ] {
        let state = TextRevealState::new();
        let mut content_host = ContentHost::new(Content::new(
            ComponentId(99),
            TextContent::new(batch).with_text_reveal(state.clone()),
        ))
        .unwrap();

        // At t = 0ms every cluster is already laid out and visible at >= 0.16.
        host.reset_frame(0);
        content_host
            .render(&mut Scene::new(), &mut host, frame, frame, palette())
            .unwrap();
        assert!(host.animation_requested);
        let len_utf16 = batch.encode_utf16().count();
        assert!((host.glyphs_at(0)[0].color.a - 0.16).abs() < 1e-5);
        assert!((host.glyphs_at(len_utf16 - 1)[0].color.a - 0.16).abs() < 1e-5);

        // At t = 85ms head is ahead of mid which is ahead of tail (via repaint_current, zero reshape).
        let shapes_before = host.shape_calls;
        host.reset_frame(85);
        assert!(content_host.can_repaint_current());
        content_host
            .repaint_current(&mut Scene::new(), &mut host, frame, frame, palette())
            .unwrap();
        assert_eq!(host.shape_calls, shapes_before);
        let head = host.glyphs_at(0)[0].color.a;
        let mid = host.glyphs_at(len_utf16 / 2)[0].color.a;
        let tail = host.glyphs_at(len_utf16 - 1)[0].color.a;
        assert!(
            head > mid && mid >= tail && tail >= 0.16,
            "expected staggered wave for {batch:?}: head={head} mid={mid} tail={tail}"
        );

        // Settles cleanly at duration + capped stagger with zero idle frames.
        host.reset_frame(expected_settle_ms);
        content_host
            .repaint_current(&mut Scene::new(), &mut host, frame, frame, palette())
            .unwrap();
        assert_eq!(host.shape_calls, shapes_before);
        assert!(!host.animation_requested);
        assert!(host.drawn.iter().all(|g| g.color.a == 1.0));
    }
}
