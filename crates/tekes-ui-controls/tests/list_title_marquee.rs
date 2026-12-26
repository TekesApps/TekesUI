use std::rc::Rc;
use std::time::Duration;
use tekes_ui_controls::composition::{
    Button, Component, ComponentId, Content, ContentEvent, ContentHost, KeyedSelectableListContent,
    ListDisplayUpdate, ListRowAction, ListRowDisplay, ListTrailingAction, MarqueePhase,
    OverflowMarqueeSpec, SelectableListContent, StackContent, TextContent, sample_marquee,
};
use tekes_ui_controls::extended::{
    KeyedListItem, KeyedListSnapshot, ListBudget, ListDatasetKey, ListItemKey,
};
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlMotionContext, TextSurfaceHost,
    TextSurfaceTextRenderer,
};
use tekes_ui_scene::{Point, Rect, Scene, Size};
use tekes_ui_text::{
    LabelLayout, LabelOptions, LabelOverflow, Line, Paragraph, ShapedGlyph, ShapedRun, TextStyle,
};
use tekes_ui_tokens::{Palette, Rgba, Theme, proposal};

struct FakeTextHost {
    now: Duration,
    reduced_motion: bool,
    animation_requested: bool,
    last_draw_clips: Vec<Rect>,
    last_draw_origins: Vec<Point>,
}

impl FakeTextHost {
    fn new(now: Duration) -> Self {
        Self {
            now,
            reduced_motion: false,
            animation_requested: false,
            last_draw_clips: Vec::new(),
            last_draw_origins: Vec::new(),
        }
    }
    fn char_width(ch: char) -> f64 {
        if ch.is_ascii() { 7.0 } else { 14.0 }
    }
    fn text_width(s: &str) -> f64 {
        s.chars().map(Self::char_width).sum()
    }
    fn fake_paragraph(text: &str, max_w: f64, options: LabelOptions) -> LabelLayout {
        let full_w = Self::text_width(text);
        let single = options.max_lines == std::num::NonZeroUsize::new(1);
        let overflow = single && max_w.is_finite() && full_w > max_w;
        let line_w = if overflow { max_w.max(0.0) } else { full_w };
        let elided = if overflow && options.overflow == LabelOverflow::TailEllipsis {
            std::iter::once(0..text.encode_utf16().count().max(1)).collect()
        } else {
            Vec::new()
        };
        let line = Line {
            index: 0,
            utf16: 0..text.encode_utf16().count(),
            bytes: 0..text.len(),
            ascent: 12.0,
            descent: 4.0,
            leading: 0.0,
            height: 18.0,
            top: 0.0,
            baseline_y: 12.0,
            width: line_w,
            width_trimmed: line_w,
            runs: vec![ShapedRun {
                font: tekes_ui_scene::FontKey(0),
                utf16: 0..text.encode_utf16().count(),
                glyphs: vec![ShapedGlyph {
                    id: 1,
                    x: 0.0,
                    y: 0.0,
                    utf16_index: 0,
                    cluster_utf16: 0..0,
                }],
            }],
            carets: Vec::new(),
            graphemes: Vec::new(),
            has_newline: false,
        };
        let p = Paragraph {
            lines: vec![line],
            height: 18.0,
            width: line_w,
            default_line_height: 18.0,
            fonts: Vec::new(),
            utf16_len: text.encode_utf16().count(),
        };
        LabelLayout::new(text, p, line_w, 0.0, elided)
    }
}

impl ButtonTextRenderer for FakeTextHost {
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
    fn measure(&mut self, text: &str, role: proposal::TextRole, width: f32) -> Size {
        let w = Self::text_width(text) as f32;
        Size::new(w.min(width), role.style().line_height)
    }
    fn draw(
        &mut self,
        _scene: &mut Scene,
        _text: &str,
        _role: proposal::TextRole,
        rect: Rect,
        _align: ButtonTextAlign,
        _color: Rgba,
    ) {
        self.last_draw_clips.push(rect);
    }
}

impl TextSurfaceTextRenderer for FakeTextHost {
    fn push_visible(
        &mut self,
        _scene: &mut Scene,
        _paragraph: &Paragraph,
        origin: Point,
        _color: Rgba,
        clip: Rect,
    ) {
        self.last_draw_origins.push(origin);
        self.last_draw_clips.push(clip);
    }
}

impl TextSurfaceHost for FakeTextHost {
    fn type_scale(&self) -> f32 {
        1.0
    }
    fn shape_surface(
        &mut self,
        text: &str,
        _role: proposal::TextRole,
        width: Option<f32>,
    ) -> Rc<Paragraph> {
        let w = width.map_or(f64::INFINITY, |w| w as f64);
        Rc::new(
            Self::fake_paragraph(text, w, LabelOptions::default())
                .paragraph()
                .clone(),
        )
    }
    fn shape_label(
        &mut self,
        text: &str,
        _role: proposal::TextRole,
        width: f32,
        options: LabelOptions,
    ) -> Option<Rc<LabelLayout>> {
        let _ = TextStyle::default();
        Some(Rc::new(Self::fake_paragraph(text, width as f64, options)))
    }
}

fn render_host(host: &mut ContentHost, text: &mut FakeTextHost, w: f32, h: f32) -> Scene {
    text.animation_requested = false;
    text.last_draw_clips.clear();
    text.last_draw_origins.clear();
    let mut scene = Scene::new();
    let r = Rect::new(0.0, 0.0, w, h);
    host.render(&mut scene, text, r, r, Palette::from(Theme::LIGHT))
        .expect("render");
    scene
}

fn pointer_move(host: &mut ContentHost, pos: Point) {
    let _ = host.event(&ContentEvent::PointerMove(pos));
}

#[test]
fn pure_sample_marquee_timeline_covers_all_phases() {
    let spec = OverflowMarqueeSpec::default();
    let travel = 64.0_f32;
    assert_eq!(sample_marquee(0.0, 0.0, spec), (0.0, MarqueePhase::Idle));
    assert_eq!(
        sample_marquee(0.0, travel, spec),
        (0.0, MarqueePhase::Delay)
    );
    assert_eq!(
        sample_marquee(0.50, travel, spec),
        (0.0, MarqueePhase::Delay)
    );
    let (fwd, phase) = sample_marquee(0.70 + 1.0, travel, spec);
    assert_eq!(phase, MarqueePhase::Forward);
    assert!((fwd - 32.0).abs() < 0.01);
    let (end, phase) = sample_marquee(0.70 + 2.5, travel, spec);
    assert_eq!(phase, MarqueePhase::EndPause);
    assert!((end - travel).abs() < 0.01);
    let (ret, phase) = sample_marquee(0.70 + 2.0 + 1.0 + 1.0, travel, spec);
    assert_eq!(phase, MarqueePhase::Returning);
    assert!((ret - 32.0).abs() < 0.01);
    let (sp, phase) = sample_marquee(0.70 + 2.0 + 1.0 + 2.0 + 0.5, travel, spec);
    assert_eq!(phase, MarqueePhase::StartPause);
    assert_eq!(sp, 0.0);
}

#[test]
fn list_title_marquee_clips_resets_respects_reduced_motion_and_ignores_non_titles() {
    let long_title =
        "这是一个非常长的对话标题\n含换行与无空格Token_AlphaBetaGammaDelta123456🚀用于验证单行省略";
    let short_title = "Short";
    let list_id = ComponentId(10);
    let long_row_id = ComponentId(100);
    let short_row_id = ComponentId(101);
    let long_title_id = ComponentId(200);
    let short_title_id = ComponentId(201);
    let caption_id = ComponentId(202);
    let outside_title_id = ComponentId(300);
    let button_id = ComponentId(301);

    let snap = KeyedListSnapshot {
        dataset: ListDatasetKey(1),
        items: vec![
            KeyedListItem {
                key: ListItemKey(1),
                name: long_title.to_owned(),
            },
            KeyedListItem {
                key: ListItemKey(2),
                name: short_title.to_owned(),
            },
        ],
        display_items: vec![ListItemKey(1), ListItemKey(2)],
    };
    let mut rows = vec![
        ListRowDisplay {
            key: ListItemKey(1),
            row_id: long_row_id,
            display: ListDisplayUpdate::Replace(Content::new(
                ComponentId(150),
                StackContent::vertical(
                    2.0,
                    vec![
                        Content::new(long_title_id, TextContent::new(long_title))
                            .with_single_line_ellipsis(),
                        Content::new(
                            caption_id,
                            TextContent::caption(
                                "Very long caption text that must never marquee inside list rows",
                            ),
                        )
                        .with_single_line_ellipsis(),
                    ],
                ),
            )),
        },
        ListRowDisplay {
            key: ListItemKey(2),
            row_id: short_row_id,
            display: ListDisplayUpdate::Replace(
                Content::new(short_title_id, TextContent::new(short_title))
                    .with_single_line_ellipsis(),
            ),
        },
    ];
    let mut list = SelectableListContent::keyed(
        "Threads",
        &snap,
        &mut rows,
        ListBudget {
            max_items: 16,
            max_display_items: 16,
            max_utf8_bytes: 8192,
            max_staging_units: 1024,
        },
    )
    .expect("list");
    list.set_navigation_layout(true);
    list.set_trailing_context_action(Some(ListTrailingAction::new("tekes-more", "More")));
    list.set_row_auxiliary_actions(
        [(
            ListItemKey(1),
            ListRowAction::new("pin", "tekes-pin", "Pin").with_always_visible(true),
        )]
        .into_iter()
        .collect(),
    );

    let root = Content::new(
        ComponentId(1),
        StackContent::vertical(
            4.0,
            vec![
                Content::new(list_id, list),
                Content::new(outside_title_id, TextContent::new(long_title))
                    .with_single_line_ellipsis(),
                Content::new(button_id, Button::new(long_title)).with_single_line_ellipsis(),
            ],
        ),
    );
    let mut host = ContentHost::with_actions(root).expect("host");
    let t0 = Duration::from_secs(10);
    let mut text = FakeTextHost::new(t0);

    // Rest state: zero animation frames, full source text preserved intact (including \n).
    let _ = render_host(&mut host, &mut text, 224.0, 260.0);
    assert!(!text.animation_requested);
    assert_eq!(
        host.get(long_title_id)
            .and_then(|c| c.component::<TextContent>())
            .map(TextContent::text),
        Some(long_title)
    );
    let title_frame = host.get(long_title_id).unwrap().frame();
    let long_row_frame = host.get(long_row_id).unwrap().frame();
    let short_row_frame = host.get(short_row_id).unwrap().frame();
    let pin_rect = host
        .get(list_id)
        .and_then(|c| c.component::<KeyedSelectableListContent>())
        .and_then(|l| l.auxiliary_action_rect_for_row(long_row_id))
        .expect("pin rect");

    // Hover truncated row content -> Delay phase at t=0, offset=0, animation requested.
    pointer_move(&mut host, Point::new(40.0, long_row_frame.center().y));
    let _ = render_host(&mut host, &mut text, 224.0, 260.0);
    let snap0 = host
        .get(long_title_id)
        .unwrap()
        .single_line_marquee_snapshot()
        .unwrap();
    assert!(snap0.truncated);
    assert_eq!(snap0.phase, MarqueePhase::Delay);
    assert_eq!(snap0.offset_pt, 0.0);
    assert!(text.animation_requested);

    // Non-title caption, outside TextContent, and Button never marquee.
    assert_eq!(
        host.get(caption_id)
            .unwrap()
            .single_line_marquee_snapshot()
            .unwrap()
            .phase,
        MarqueePhase::Idle
    );
    assert_eq!(
        host.get(outside_title_id)
            .unwrap()
            .single_line_marquee_snapshot()
            .unwrap()
            .phase,
        MarqueePhase::Idle
    );
    assert_eq!(
        host.get(button_id)
            .unwrap()
            .single_line_marquee_snapshot()
            .unwrap()
            .phase,
        MarqueePhase::Idle
    );

    // Advance into Forward phase -> offset > 0 and draw clip strictly bounded by title_frame!
    text.now = t0 + Duration::from_secs_f32(1.4);
    let _ = render_host(&mut host, &mut text, 224.0, 260.0);
    let snap_fwd = host
        .get(long_title_id)
        .unwrap()
        .single_line_marquee_snapshot()
        .unwrap();
    assert_eq!(snap_fwd.phase, MarqueePhase::Forward);
    assert!(
        snap_fwd.offset_pt > 10.0,
        "expected positive offset, got {snap_fwd:?}"
    );
    assert!(
        text.last_draw_clips
            .iter()
            .any(|c| (c.max_x() - title_frame.max_x()).abs() <= 0.5
                && c.min_x() >= title_frame.min_x() - 0.5),
        "marquee draw clip must stay strictly inside title_frame={title_frame:?}; clips={:?}",
        text.last_draw_clips
    );
    assert!(text.animation_requested);

    // Hovering [pin] immediately resets marquee and stops animation frames!
    pointer_move(&mut host, pin_rect.center());
    let _ = render_host(&mut host, &mut text, 224.0, 260.0);
    let snap_pin = host
        .get(long_title_id)
        .unwrap()
        .single_line_marquee_snapshot()
        .unwrap();
    assert_eq!(snap_pin.phase, MarqueePhase::Idle);
    assert_eq!(snap_pin.offset_pt, 0.0);
    assert!(!text.animation_requested);

    // Hovering short title never marquees or requests sustained frames (allow one hover-fade settle).
    pointer_move(&mut host, Point::new(40.0, short_row_frame.center().y));
    text.now = t0 + Duration::from_secs_f32(3.0);
    let _ = render_host(&mut host, &mut text, 224.0, 260.0);
    text.now = t0 + Duration::from_secs_f32(3.5);
    let _ = render_host(&mut host, &mut text, 224.0, 260.0);
    let snap_short = host
        .get(short_title_id)
        .unwrap()
        .single_line_marquee_snapshot()
        .unwrap();
    assert!(!snap_short.truncated);
    assert_eq!(snap_short.phase, MarqueePhase::Idle);
    assert!(!text.animation_requested);

    // Reduce Motion: hovering truncated row stays static, zero animation frames, exposes full-title help!
    text.reduced_motion = true;
    pointer_move(&mut host, Point::new(40.0, long_row_frame.center().y));
    text.now = t0 + Duration::from_secs_f32(5.0);
    let _ = render_host(&mut host, &mut text, 224.0, 260.0);
    let snap_rm = host
        .get(long_title_id)
        .unwrap()
        .single_line_marquee_snapshot()
        .unwrap();
    assert_eq!(snap_rm.phase, MarqueePhase::Idle);
    assert_eq!(snap_rm.offset_pt, 0.0);
    assert!(!text.animation_requested);
    let list_comp = host
        .get(list_id)
        .unwrap()
        .component::<KeyedSelectableListContent>()
        .unwrap();
    let row_part = list_comp
        .semantic_part_for_key(ListItemKey(1))
        .expect("row semantic part");
    assert_eq!(
        list_comp.semantic_part_help(row_part).map(|(s, _)| s),
        Some(long_title)
    );
}
