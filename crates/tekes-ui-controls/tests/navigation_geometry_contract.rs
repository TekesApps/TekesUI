use std::rc::Rc;
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlKey, ScrollArea, TextSurfaceHost,
    TextSurfaceTextRenderer,
    composition::{
        Button, ComponentId, Content, ContentEvent, ContentHost, DisclosureContent, IconImage,
        IconRenderError, MenuContent, NavigationMetrics, ScrollContent, SearchFieldContent,
        StackContent, TextContent,
    },
    layout::Insets,
    layout_view::IconRenderer,
};
use tekes_ui_scene::{ImageId, Point, Primitive, Rect, Scene, Size};
use tekes_ui_text::{FontInfo, Line, Paragraph, ShapedGlyph, ShapedRun};
use tekes_ui_tokens::{Rgba, Theme, proposal, proposal::layout::MainAxisDistribution};

struct StubIcons;

impl IconRenderer for StubIcons {
    fn draw_icon(&mut self, _: &mut Scene, _: &str, _: Rect, _: Rgba) {}
    fn prepare_icon(
        &mut self,
        _: &str,
        _: f32,
        _: f32,
        _: Rgba,
    ) -> Result<IconImage, IconRenderError> {
        Ok(IconImage::new(ImageId(1), Rc::new(())))
    }
}

struct ScaledText {
    scale: f32,
    icons: StubIcons,
}

impl ScaledText {
    fn new(scale: f32) -> Self {
        Self {
            scale,
            icons: StubIcons,
        }
    }
}

impl ButtonTextRenderer for ScaledText {
    fn icon_renderer(&mut self) -> Option<&mut dyn IconRenderer> {
        Some(&mut self.icons)
    }
    fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
        Some(self)
    }
    fn backing_scale(&self) -> f32 {
        2.0
    }
    fn resolved_font_size(&mut self, role: proposal::TextRole) -> f32 {
        role.style().size * self.scale
    }
    fn measure(&mut self, text: &str, role: proposal::TextRole, _max_width: f32) -> Size {
        Size::new(
            text.chars().count() as f32 * role.style().size * 0.55 * self.scale,
            role.style().line_height * self.scale,
        )
    }
    fn draw(
        &mut self,
        _scene: &mut Scene,
        _text: &str,
        _role: proposal::TextRole,
        _frame: Rect,
        _align: ButtonTextAlign,
        _color: Rgba,
    ) {
    }
}

impl TextSurfaceHost for ScaledText {
    fn shape_surface(
        &mut self,
        text: &str,
        role: proposal::TextRole,
        _width: Option<f32>,
    ) -> Rc<Paragraph> {
        let line_h = f64::from(role.style().line_height * self.scale);
        let ascent = line_h * 0.78;
        let descent = line_h - ascent;
        let len_u16 = text.encode_utf16().count();
        let mut glyphs = Vec::new();
        let mut carets = Vec::new();
        let mut x = 0.0;
        let mut cur = 0;
        for ch in text.chars() {
            carets.push((cur, x));
            glyphs.push(ShapedGlyph {
                id: ch as u16,
                x,
                y: 0.0,
                utf16_index: cur,
                cluster_utf16: cur..cur + ch.len_utf16(),
            });
            x += 8.0 * f64::from(self.scale);
            cur += ch.len_utf16();
        }
        carets.push((len_u16, x));
        Rc::new(Paragraph {
            lines: vec![Line {
                index: 0,
                utf16: 0..len_u16,
                bytes: 0..text.len(),
                ascent,
                descent,
                leading: 0.0,
                height: line_h,
                top: 0.0,
                baseline_y: ascent,
                width: x,
                width_trimmed: x,
                runs: if glyphs.is_empty() {
                    vec![]
                } else {
                    vec![ShapedRun {
                        font: tekes_ui_scene::FontKey(1),
                        utf16: 0..len_u16,
                        glyphs,
                    }]
                },
                carets,
                graphemes: vec![],
                has_newline: false,
            }],
            height: line_h,
            width: x,
            default_line_height: line_h,
            fonts: vec![FontInfo {
                key: tekes_ui_scene::FontKey(1),
                post_script_name: "Mock".into(),
                size: f64::from(role.style().size * self.scale),
                is_color: false,
            }],
            utf16_len: len_u16,
        })
    }
    fn shape_label(
        &mut self,
        value: &str,
        role: proposal::TextRole,
        width: f32,
        options: tekes_ui_text::LabelOptions,
    ) -> Option<Rc<tekes_ui_text::LabelLayout>> {
        let p = self.shape_surface(value, role, Some(width));
        let truncated =
            if options.max_lines.map(|n| n.get()) == Some(1) && p.width > f64::from(width) {
                let max_chars = ((width / (8.0 * self.scale)).floor() as usize).saturating_sub(1);
                let mut s: String = value.chars().take(max_chars).collect();
                s.push('…');
                let tp = self.shape_surface(&s, role, Some(width));
                return Some(Rc::new(tekes_ui_text::LabelLayout::new(
                    value,
                    (*tp).clone(),
                    f64::from(width),
                    0.0,
                    Vec::new(),
                )));
            } else {
                p
            };
        Some(Rc::new(tekes_ui_text::LabelLayout::new(
            value,
            (*truncated).clone(),
            f64::from(width),
            0.0,
            Vec::new(),
        )))
    }
}

impl TextSurfaceTextRenderer for ScaledText {
    fn push_visible(&mut self, _: &mut Scene, _: &Paragraph, _: Point, _: Rgba, _: Rect) {}
}

fn build_overflow_nav_host(pane_w: f32, scale: f32, theme: Theme) -> (ContentHost, Scene) {
    let m = NavigationMetrics::current();
    let mut view_menu = MenuContent::new("View options", Vec::new())
        .with_trigger_content(
            "Group and sort",
            Content::new(ComponentId(12), TextContent::caption("v")),
        )
        .expect("menu");
    view_menu.set_trigger_navigation_trailing_slot(Some(m.section_trailing_slot_height));

    let sec_header = StackContent::horizontal(
        0.0,
        vec![
            Content::new(ComponentId(10), TextContent::caption("PROJECTS")),
            Content::new(ComponentId(11), view_menu),
        ],
    )
    .with_flexible_child(ComponentId(10))
    .into_content_with_distribution(ComponentId(9), MainAxisDistribution::SpaceBetween);

    let header_wrap = StackContent::vertical(0.0, vec![sec_header]).into_content_with_padding(
        ComponentId(8),
        Insets::new(0.0, m.pane_inset, 0.0, m.pane_inset),
    );

    let mut plus_btn = Button::new("+")
        .with_accessible_name("New thread in Project")
        .with_navigation_trailing_slot(m.row_height);
    plus_btn.set_help(None);

    let disc = DisclosureContent::new(
        ComponentId(21),
        Content::new(ComponentId(22), TextContent::label("Project")),
        Content::new(ComponentId(23), StackContent::vertical(0.0, Vec::new())),
        true,
    )
    .with_group_row_layout()
    .with_trigger_focusable(false);

    let proj_row = StackContent::horizontal(
        0.0,
        vec![
            Content::new(ComponentId(20), disc),
            Content::new(ComponentId(24), plus_btn),
        ],
    )
    .with_flexible_child(ComponentId(20))
    .into_content_with_distribution(ComponentId(19), MainAxisDistribution::SpaceBetween);

    let mut filler = Vec::with_capacity(14);
    for i in 0..14u64 {
        filler.push(Content::new(
            ComponentId(100 + i),
            Button::new(format!("Row {i}"))
                .with_navigation_row()
                .with_accessible_name(format!("Row {i}")),
        ));
    }

    let mut group_children = vec![proj_row];
    group_children.extend(filler);
    let list_stack = Content::new(
        ComponentId(18),
        StackContent::vertical(m.row_gap, group_children),
    );
    let scroll = Content::new(
        ComponentId(17),
        ScrollContent::new(ScrollArea::default(), list_stack)
            .scrollbar(true)
            .navigation_gutter(m.pane_inset),
    );

    let root = StackContent::vertical(0.0, vec![header_wrap, scroll])
        .with_flexible_child(ComponentId(17))
        .into_content_with_padding(ComponentId(1), Insets::ZERO)
        .with_surface("sidebar")
        .unwrap();

    let mut host = ContentHost::with_actions(root).unwrap();
    host.set_window_active(true);
    let bounds = Rect::new(0.0, 0.0, pane_w, 260.0);
    let mut scene = Scene::new();
    host.render(
        &mut scene,
        &mut ScaledText::new(scale),
        bounds,
        bounds,
        theme.into(),
    )
    .unwrap();
    (host, scene)
}

#[test]
fn navigation_metrics_match_page8_grid() {
    let m = NavigationMetrics::current();
    assert_eq!(m.pane_inset, 8.0);
    assert_eq!(m.row_inset, 8.0);
    assert_eq!(m.icon_size, 16.0);
    assert_eq!(m.icon_gap, 8.0);
    assert_eq!(m.leading_axis(), 16.0);
    assert_eq!(m.text_axis(), 40.0);
    assert_eq!(m.primary_action_height, 32.0);
    assert_eq!(m.row_height, 28.0);
    assert_eq!(m.section_header_height, 24.0);
    assert_eq!(m.search_height, 28.0);
    assert_eq!(m.trailing_slot_width, 28.0);
    assert_eq!(m.row_gap, 2.0);
    assert_eq!(m.action_gap, 4.0);
    assert_eq!(m.zone_gap, 8.0);
    assert_eq!(m.group_gap, 8.0);
    assert_eq!(m.tree_indent_step, 16.0);
    assert_eq!(m.trailing_center(240.0), 218.0);
    assert_eq!(m.trailing_center(224.0), 202.0);
    assert_eq!(m.list_trailing_inset, 6.0);
    assert_eq!(m.scroll_top_bleed, 2.0);
}

#[test]
fn navigation_gutter_scroll_eliminates_trailing_drift_and_header_void() {
    let m = NavigationMetrics::current();
    for (pane_w, scale) in [
        (240.0_f32, 1.0_f32),
        (240.0, 1.1),
        (224.0, 1.0),
        (224.0, 1.1),
    ] {
        let (host, _) = build_overflow_nav_host(pane_w, scale, Theme::DARK);

        let sort_frame = host.get(ComponentId(11)).unwrap().frame();
        let plus_frame = host.get(ComponentId(24)).unwrap().frame();
        let header_frame = host.get(ComponentId(8)).unwrap().frame();
        let proj_frame = host.get(ComponentId(19)).unwrap().frame();
        let cta_row = host.get(ComponentId(100)).unwrap().frame();
        let scroll = host
            .get(ComponentId(17))
            .unwrap()
            .component::<ScrollContent>()
            .unwrap();
        assert!(scroll.scroll().scrollbar_visible(true));

        assert!(
            (sort_frame.center().x - m.trailing_center(pane_w)).abs() < 0.01,
            "sort center mismatch at w={pane_w}, scale={scale}: got {}, expected {}",
            sort_frame.center().x,
            m.trailing_center(pane_w)
        );
        assert!(
            (sort_frame.center().x - plus_frame.center().x).abs() < 0.01,
            "trailing drift at w={pane_w}, scale={scale}: sort={} vs plus={}",
            sort_frame.center().x,
            plus_frame.center().x
        );
        assert_eq!(proj_frame.min_x(), m.pane_inset);
        assert_eq!(proj_frame.max_x(), pane_w - m.pane_inset);
        assert_eq!(header_frame.size.height, m.section_header_height);
        assert_eq!(proj_frame.size.height, m.row_height);
        assert_eq!(cta_row.size.height, m.row_height);
        let center_delta = proj_frame.center().y - header_frame.center().y;
        assert!(
            (center_delta - 28.0).abs() < 0.01,
            "header->first row center delta must be 28pt at w={pane_w}, scale={scale}; got {center_delta}"
        );
    }
}

#[test]
fn overflowing_navigation_scroll_does_not_clip_first_row_plus_keyboard_focus_ring() {
    let m = NavigationMetrics::current();
    for theme in [Theme::LIGHT, Theme::DARK, Theme::DARK_INCREASED] {
        for (pane_w, scale) in [(240.0_f32, 1.0_f32), (224.0, 1.1)] {
            let (mut host, _) = build_overflow_nav_host(pane_w, scale, theme);
            // Enter keyboard focus modality and focus the first row's trailing '+' button.
            host.event(&ContentEvent::Key {
                key: ControlKey::Tab { reverse: false },
                down: true,
            });
            host.focus(Some(ComponentId(24)), true);
            assert_eq!(host.focused(), Some(ComponentId(24)));

            let bounds = Rect::new(0.0, 0.0, pane_w, 260.0);
            let mut scene = Scene::new();
            host.render(
                &mut scene,
                &mut ScaledText::new(scale),
                bounds,
                bounds,
                theme.into(),
            )
            .unwrap();

            let scroll = host
                .get(ComponentId(17))
                .unwrap()
                .component::<ScrollContent>()
                .unwrap();
            assert!(scroll.scroll().scrollbar_visible(true));
            let plus_frame = host.get(ComponentId(24)).unwrap().frame();
            assert!(
                (plus_frame.center().x - m.trailing_center(pane_w)).abs() < 0.01,
                "trailing drift while focused"
            );

            // Inspect painted focus border quads around plus_frame and their active clip rects.
            let mut clip_stack: Vec<Rect> = vec![bounds];
            let mut found_ring = false;
            for prim in scene.primitives() {
                match prim {
                    Primitive::PushClip(r) => {
                        let next = clip_stack
                            .last()
                            .and_then(|c| c.intersection(r))
                            .unwrap_or_default();
                        clip_stack.push(next);
                    }
                    Primitive::PopClip => {
                        clip_stack.pop();
                    }
                    Primitive::Quad(q) if q.border_width > 0.0 => {
                        let is_plus_ring = q.rect.min_x() < plus_frame.min_x()
                            && q.rect.max_x() > plus_frame.max_x()
                            && q.rect.min_y() < plus_frame.min_y()
                            && q.rect.max_y() > plus_frame.max_y();
                        if is_plus_ring {
                            found_ring = true;
                            let active_clip = *clip_stack.last().unwrap();
                            assert!(
                                active_clip.max_x() >= q.rect.max_x() - 0.01,
                                "right focus ring clipped at theme={theme:?} w={pane_w} scale={scale}: ring={:?} clip={:?}",
                                q.rect,
                                active_clip
                            );
                            assert!(
                                active_clip.min_y() <= q.rect.min_y() + 0.01,
                                "top focus ring clipped at theme={theme:?} w={pane_w} scale={scale}: ring={:?} clip={:?}",
                                q.rect,
                                active_clip
                            );
                            assert!(
                                active_clip.min_x() <= q.rect.min_x() + 0.01,
                                "left focus ring clipped at theme={theme:?} w={pane_w} scale={scale}: ring={:?} clip={:?}",
                                q.rect,
                                active_clip
                            );
                        }
                    }
                    _ => {}
                }
            }
            assert!(
                found_ring,
                "expected keyboard focus ring quad for first-row '+' at theme={theme:?} w={pane_w} scale={scale}"
            );
        }
    }
}

#[test]
fn navigation_primary_action_and_search_keep_exact_heights_and_non_nav_unchanged() {
    let m = NavigationMetrics::current();
    let cta = Button::new("New thread")
        .with_accessible_name("New thread")
        .with_navigation_primary_action();
    let row = Button::new("Open project")
        .with_accessible_name("Open project")
        .with_navigation_row();
    let ordinary = Button::new("Ordinary").with_accessible_name("Ordinary");

    let search_nav = SearchFieldContent::new("Search threads", "").with_navigation_layout(true);
    let search_plain = SearchFieldContent::new("Search plain", "");
    assert!(search_nav.navigation_layout());
    assert!(!search_plain.navigation_layout());

    let root = StackContent::vertical(
        m.action_gap,
        vec![
            Content::new(ComponentId(2), cta),
            Content::new(ComponentId(3), row),
            Content::new(ComponentId(4), ordinary),
            Content::new(ComponentId(5), search_nav),
        ],
    )
    .into_content_with_padding(ComponentId(1), Insets::new(8.0, 8.0, 8.0, 8.0));

    let mut host = ContentHost::with_actions(root).unwrap();
    let bounds = Rect::new(0.0, 0.0, 240.0, 320.0);
    let mut scene = Scene::new();
    host.render(
        &mut scene,
        &mut ScaledText::new(1.1),
        bounds,
        bounds,
        Theme::LIGHT.into(),
    )
    .unwrap();

    assert_eq!(host.get(ComponentId(2)).unwrap().frame().size.height, 32.0);
    assert_eq!(host.get(ComponentId(2)).unwrap().frame().size.width, 224.0);
    assert_eq!(host.get(ComponentId(3)).unwrap().frame().size.height, 28.0);
    assert_eq!(host.get(ComponentId(3)).unwrap().frame().size.width, 224.0);
    assert!(host.get(ComponentId(4)).unwrap().frame().size.width < 224.0);
    let sf = host.get(ComponentId(5)).unwrap().frame();
    assert_eq!(sf.size.width, 224.0);
    assert_eq!(sf.size.height, 28.0);
    let search_comp = host
        .get(ComponentId(5))
        .unwrap()
        .component::<SearchFieldContent>()
        .unwrap();
    assert_eq!(
        search_comp.surface().inner().min_x(),
        m.text_axis(),
        "navigation search placeholder/text must align to L2=40pt"
    );
}

#[test]
fn navigation_buttons_are_transparent_at_rest_and_keep_states_and_override() {
    use tekes_ui_controls::ButtonVariant;
    use tekes_ui_controls::composition::ContentEvent;
    use tekes_ui_scene::{Point, Primitive};

    let m = NavigationMetrics::current();
    for theme in [Theme::LIGHT, Theme::DARK] {
        let cta = Button::new("New thread")
            .with_accessible_name("New thread")
            .with_navigation_primary_action();
        let row = Button::new("New project")
            .with_accessible_name("New project")
            .with_navigation_row();
        let mut custom = Button::new("Custom")
            .with_accessible_name("Custom")
            .with_navigation_primary_action();
        custom.set_variant(ButtonVariant::Secondary);
        let pre_primary = Button::new("PrePrimary")
            .with_accessible_name("PrePrimary")
            .with_variant(ButtonVariant::Secondary)
            .with_navigation_primary_action();
        let pre_row = Button::new("PreRow")
            .with_accessible_name("PreRow")
            .with_variant(ButtonVariant::Secondary)
            .with_navigation_row();

        let root = StackContent::vertical(
            m.action_gap,
            vec![
                Content::new(ComponentId(2), cta),
                Content::new(ComponentId(3), row),
                Content::new(ComponentId(4), custom),
                Content::new(ComponentId(5), pre_primary),
                Content::new(ComponentId(6), pre_row),
            ],
        )
        .into_content_with_padding(ComponentId(1), Insets::new(8.0, 8.0, 8.0, 8.0));

        let mut host = ContentHost::with_actions(root).unwrap();
        let bounds = Rect::new(0.0, 0.0, 240.0, 240.0);
        let render = |h: &mut ContentHost| {
            let mut scene = Scene::new();
            h.render(
                &mut scene,
                &mut ScaledText::new(1.0),
                bounds,
                bounds,
                theme.into(),
            )
            .unwrap();
            scene
        };
        let quads_for = |scene: &Scene, target: Rect| -> Vec<(Rect, f32, f32)> {
            scene
                .primitives()
                .iter()
                .filter_map(|p| match p {
                    Primitive::Quad(q)
                        if (q.rect.min_x() - target.min_x()).abs() <= 2.5
                            && (q.rect.min_y() - target.min_y()).abs() <= 2.5
                            && (q.rect.size.width - target.size.width).abs() <= 5.0
                            && (q.rect.size.height - target.size.height).abs() <= 5.0 =>
                    {
                        Some((q.rect, q.fill.a, q.border_width))
                    }
                    _ => None,
                })
                .collect()
        };

        let rest_scene = render(&mut host);
        let cta_f = host.get(ComponentId(2)).unwrap().frame();
        let row_f = host.get(ComponentId(3)).unwrap().frame();
        let custom_f = host.get(ComponentId(4)).unwrap().frame();
        let pre_primary_f = host.get(ComponentId(5)).unwrap().frame();
        let pre_row_f = host.get(ComponentId(6)).unwrap().frame();
        assert_eq!(cta_f.size.height, 32.0);
        assert_eq!(row_f.size.height, 28.0);
        assert_eq!(custom_f.size.height, 32.0);
        assert_eq!(pre_primary_f.size.height, 32.0);
        assert_eq!(pre_row_f.size.height, 28.0);
        assert!(
            quads_for(&rest_scene, cta_f)
                .iter()
                .all(|(_, a, bw)| *a <= 0.001 && *bw <= 0.0),
            "navigation primary action must have no resting fill or border at theme={theme:?}: {:?}",
            quads_for(&rest_scene, cta_f)
        );
        assert!(
            quads_for(&rest_scene, row_f)
                .iter()
                .all(|(_, a, bw)| *a <= 0.001 && *bw <= 0.0),
            "navigation row must have no resting fill or border at theme={theme:?}: {:?}",
            quads_for(&rest_scene, row_f)
        );
        assert!(
            quads_for(&rest_scene, custom_f)
                .iter()
                .any(|(_, a, bw)| *a > 0.01 || *bw > 0.0),
            "explicit Secondary override on navigation primary action must keep rest chrome at theme={theme:?}"
        );
        assert!(
            quads_for(&rest_scene, pre_primary_f)
                .iter()
                .any(|(_, a, bw)| *a > 0.01 || *bw > 0.0),
            "pre-set Secondary variant must survive with_navigation_primary_action() at theme={theme:?}"
        );
        assert!(
            quads_for(&rest_scene, pre_row_f)
                .iter()
                .any(|(_, a, bw)| *a > 0.01 || *bw > 0.0),
            "pre-set Secondary variant must survive with_navigation_row() at theme={theme:?}"
        );

        // Hover on primary action produces visible feedback while row stays clear.
        let cta_pt = Point::new(cta_f.min_x() + 16.0, cta_f.min_y() + 16.0);
        host.event(&ContentEvent::PointerMove(cta_pt));
        let hover_scene = render(&mut host);
        assert!(
            quads_for(&hover_scene, cta_f)
                .iter()
                .any(|(_, a, _)| *a > 0.01),
            "hovered navigation primary action must render hover fill at theme={theme:?}"
        );
        assert!(
            quads_for(&hover_scene, row_f)
                .iter()
                .all(|(_, a, bw)| *a <= 0.001 && *bw <= 0.0),
            "unhovered navigation row must remain clear at theme={theme:?}"
        );

        // Pressed state on primary action produces visible press fill.
        host.event(&ContentEvent::PointerDown(cta_pt));
        let pressed_scene = render(&mut host);
        assert!(
            quads_for(&pressed_scene, cta_f)
                .iter()
                .any(|(_, a, _)| *a > 0.01),
            "pressed navigation primary action must render press fill at theme={theme:?}"
        );
        host.event(&ContentEvent::PointerUp(cta_pt));

        // Keyboard focus ring on primary action remains visible.
        host.event(&ContentEvent::PointerMove(Point::new(900.0, 900.0)));
        let _ = host.focus(Some(ComponentId(2)), true);
        let focus_scene = render(&mut host);
        assert!(
            quads_for(&focus_scene, cta_f)
                .iter()
                .any(|(_, _, bw)| *bw > 0.0),
            "focused navigation primary action must render focus ring at theme={theme:?}"
        );
    }
}

#[test]
fn single_line_ellipsis_text_in_navigation_list_row_stays_28pt_and_pins_trailing_icon() {
    use tekes_ui_controls::{
        composition::{KeyedSelectableListContent, ListDisplayUpdate, ListRowDisplay},
        extended::{KeyedListItem, KeyedListSnapshot, ListBudget, ListDatasetKey, ListItemKey},
    };
    let m = NavigationMetrics::current();
    let long_title = "超长虚构会话标题用于验证窄栏单行尾省略截断后仍不换行且不挤压右侧状态图标 with extra English tail words beyond width";
    let key = ListItemKey(1);
    let snap = KeyedListSnapshot {
        dataset: ListDatasetKey(1),
        items: vec![KeyedListItem {
            key,
            name: long_title.to_owned(),
        }],
        display_items: vec![key],
    };
    let title_node =
        Content::new(ComponentId(31), TextContent::new(long_title)).with_single_line_ellipsis();
    let trailing = Content::new(ComponentId(32), TextContent::caption("●"));
    let row = StackContent::horizontal(4.0, vec![title_node, trailing])
        .with_flexible_child(ComponentId(31))
        .into_content_with_distribution(ComponentId(30), MainAxisDistribution::SpaceBetween);
    let mut rows = vec![ListRowDisplay {
        key,
        row_id: ComponentId(29),
        display: ListDisplayUpdate::Replace(row),
    }];
    let mut list = KeyedSelectableListContent::new(
        "Alpha",
        &snap,
        &mut rows,
        ListBudget {
            max_items: 8,
            max_display_items: 8,
            max_utf8_bytes: 4096,
            max_staging_units: 512,
        },
    )
    .unwrap();
    list.set_navigation_layout(true);
    let root = StackContent::vertical(0.0, vec![Content::new(ComponentId(2), list)])
        .into_content_with_padding(
            ComponentId(1),
            Insets::new(0.0, m.pane_inset, 0.0, m.pane_inset),
        );
    let mut host = ContentHost::with_actions(root).unwrap();
    let bounds = Rect::new(0.0, 0.0, 224.0, 120.0);
    host.render(
        &mut Scene::new(),
        &mut ScaledText::new(1.1),
        bounds,
        bounds,
        Theme::DARK.into(),
    )
    .unwrap();
    let row_f = host.get(ComponentId(29)).unwrap().frame();
    assert_eq!(
        row_f.size.height, m.row_height,
        "single-line ellipsis row must stay 28pt tall even at 110% scale and 224pt width"
    );
    let trail_f = host.get(ComponentId(32)).unwrap().frame();
    assert!(
        (trail_f.max_x() - (224.0 - m.pane_inset - m.list_trailing_inset)).abs() < 0.01,
        "trailing slot must stay flush right at W-14 (got {})",
        trail_f.max_x()
    );
}

#[test]
fn section_header_always_paints_trailing_chevron_on_r_center_and_reserves_width() {
    let m = NavigationMetrics::current();
    for (pane_w, open) in [
        (240.0_f32, true),
        (240.0, false),
        (224.0, true),
        (224.0, false),
    ] {
        let sec = DisclosureContent::new(
            ComponentId(2),
            Content::new(
                ComponentId(3),
                TextContent::caption(
                    "Pinned section with very long title to verify trailing reservation",
                ),
            ),
            Content::new(ComponentId(4), StackContent::vertical(0.0, Vec::new())),
            open,
        )
        .with_navigation_section_header_layout()
        .with_trigger_focusable(false);
        let root = StackContent::vertical(0.0, vec![Content::new(ComponentId(5), sec)])
            .into_content_with_padding(
                ComponentId(1),
                Insets::new(0.0, m.pane_inset, 0.0, m.pane_inset),
            )
            .with_surface("sidebar")
            .unwrap();
        let mut host = ContentHost::with_actions(root).unwrap();
        host.set_window_active(true);
        let bounds = Rect::new(0.0, 0.0, pane_w, 60.0);
        let mut scene = Scene::new();
        host.render(
            &mut scene,
            &mut ScaledText::new(1.0),
            bounds,
            bounds,
            Theme::LIGHT.into(),
        )
        .unwrap();

        let chevrons: Vec<Rect> = scene
            .primitives()
            .iter()
            .filter_map(|p| match p {
                Primitive::Image(img) => Some(img.rect),
                _ => None,
            })
            .collect();
        assert_eq!(
            chevrons.len(),
            1,
            "SectionHeader must always paint trailing chevron (w={pane_w}, open={open})"
        );
        let chev = chevrons[0];
        assert!(
            (chev.center().x - m.trailing_center(pane_w)).abs() < 0.01,
            "chevron center mismatch at w={pane_w}: got {}, expected {}",
            chev.center().x,
            m.trailing_center(pane_w)
        );
        let title_frame = host.get(ComponentId(3)).unwrap().frame();
        assert!(
            title_frame.max_x() <= chev.min_x() + 0.01,
            "title frame {:?} overlaps trailing chevron {:?}",
            title_frame,
            chev
        );
        assert_eq!(
            scene
                .primitives()
                .iter()
                .filter(|p| matches!(p, Primitive::Quad(_)))
                .count(),
            0,
            "NavigationSectionHeader must remain transparent at rest"
        );
    }

    // Legacy plain SectionHeader stays iconless & paints zero chevrons when expanded at rest.
    let plain = DisclosureContent::new(
        ComponentId(2),
        Content::new(ComponentId(3), TextContent::caption("Plain")),
        Content::new(ComponentId(4), StackContent::vertical(0.0, Vec::new())),
        true,
    )
    .with_section_header_layout()
    .with_trigger_focusable(false);
    let root = StackContent::vertical(0.0, vec![Content::new(ComponentId(5), plain)])
        .into_content_with_padding(
            ComponentId(1),
            Insets::new(0.0, m.pane_inset, 0.0, m.pane_inset),
        )
        .with_surface("sidebar")
        .unwrap();
    let mut host = ContentHost::with_actions(root).unwrap();
    host.set_window_active(true);
    let bounds = Rect::new(0.0, 0.0, 240.0, 60.0);
    let mut scene = Scene::new();
    host.render(
        &mut scene,
        &mut ScaledText::new(1.0),
        bounds,
        bounds,
        Theme::LIGHT.into(),
    )
    .unwrap();
    assert_eq!(
        scene
            .primitives()
            .iter()
            .filter(|p| matches!(p, Primitive::Image(_)))
            .count(),
        0,
        "legacy SectionHeader must not paint chevron when expanded at rest"
    );
}

#[test]
fn search_field_escape_dismiss_is_opt_in_ime_safe_and_menu_safe() {
    let bounds = Rect::new(0.0, 0.0, 240.0, 120.0);
    let render = |host: &mut ContentHost| {
        host.render(
            &mut Scene::new(),
            &mut ScaledText::new(1.0),
            bounds,
            bounds,
            Theme::LIGHT.into(),
        )
        .unwrap();
    };

    // 1. Default SearchFieldContent ignores Escape.
    let plain = SearchFieldContent::new("Plain", "abc");
    let mut h = ContentHost::with_actions(Content::new(ComponentId(1), plain)).unwrap();
    h.set_window_active(true);
    render(&mut h);
    h.focus(Some(ComponentId(1)), true);
    h.event(&ContentEvent::Key {
        key: ControlKey::Escape,
        down: true,
    });
    let sf = h
        .get_mut(ComponentId(1))
        .unwrap()
        .component_mut::<SearchFieldContent>()
        .unwrap();
    assert!(!sf.take_escape_dismissed());
    assert_eq!(sf.query(), "abc");

    // 2. Opt-in with query clears text and signals dismiss once with zero Clear action.
    let opt = SearchFieldContent::new("Nav", "hello").with_dismiss_on_escape(true);
    let mut h = ContentHost::with_actions(Content::new(ComponentId(1), opt)).unwrap();
    h.set_window_active(true);
    render(&mut h);
    h.focus(Some(ComponentId(1)), true);
    h.event(&ContentEvent::Key {
        key: ControlKey::Escape,
        down: true,
    });
    assert!(h.drain_action_records().is_empty());
    let sf = h
        .get_mut(ComponentId(1))
        .unwrap()
        .component_mut::<SearchFieldContent>()
        .unwrap();
    assert_eq!(sf.query(), "");
    assert!(sf.take_escape_dismissed());
    assert!(!sf.take_escape_dismissed());

    // 3. Opt-in with empty query still signals dismiss.
    h.event(&ContentEvent::Key {
        key: ControlKey::Escape,
        down: true,
    });
    let sf = h
        .get_mut(ComponentId(1))
        .unwrap()
        .component_mut::<SearchFieldContent>()
        .unwrap();
    assert!(sf.take_escape_dismissed());

    // 4. IME preedit consumes Escape without dismissing.
    h.event(&ContentEvent::Preedit {
        text: "ni".into(),
        selection: 2..2,
        clauses: Vec::new(),
        replacement: None,
    });
    h.event(&ContentEvent::Key {
        key: ControlKey::Escape,
        down: true,
    });
    let sf = h
        .get_mut(ComponentId(1))
        .unwrap()
        .component_mut::<SearchFieldContent>()
        .unwrap();
    assert!(sf.input().marked().is_none());
    assert!(!sf.take_escape_dismissed());

    // 5. Open MenuContent overlay consumes Escape before focused SearchFieldContent.
    let sf_node = Content::new(
        ComponentId(2),
        SearchFieldContent::new("Nav", "keep").with_dismiss_on_escape(true),
    );
    let mut menu = MenuContent::new("View", vec!["Projects".into(), "Status".into()]);
    menu.open();
    let root = StackContent::vertical(4.0, vec![sf_node, Content::new(ComponentId(3), menu)]);
    let mut h = ContentHost::with_actions(Content::new(ComponentId(1), root)).unwrap();
    h.set_window_active(true);
    render(&mut h);
    h.focus(Some(ComponentId(2)), true);
    h.event(&ContentEvent::Key {
        key: ControlKey::Escape,
        down: true,
    });
    let menu_open = h
        .get(ComponentId(3))
        .unwrap()
        .component::<MenuContent>()
        .unwrap()
        .is_open();
    assert!(!menu_open, "Escape must close open menu");
    let sf = h
        .get_mut(ComponentId(2))
        .unwrap()
        .component_mut::<SearchFieldContent>()
        .unwrap();
    assert_eq!(sf.query(), "keep");
    assert!(!sf.take_escape_dismissed());
}

#[test]
fn navigation_list_levels_align_titles_and_details_with_and_without_markers() {
    use tekes_ui_controls::composition::{IconContent, ListRowLevel, NavigationListRow};
    for (width, scale, theme) in [(224., 1., Theme::LIGHT), (240., 1.25, Theme::DARK)] {
        for (level, parent_offset) in [
            (ListRowLevel::Root, 24.),
            (ListRowLevel::Child, 24.),
            (ListRowLevel::Child, 0.),
            (ListRowLevel::Child, 32.),
        ] {
            for marked in [false, true] {
                let mut m = NavigationMetrics::current();
                m.child_indent = parent_offset;
                let row = m.list_row(
                    ComponentId(1),
                    ComponentId(2),
                    ComponentId(3),
                    NavigationListRow {
                        level,
                        title: Content::new(ComponentId(4), TextContent::new("Title")),
                        marker: marked.then(|| {
                            Content::new(
                                ComponentId(5),
                                IconContent::new("tekes-file-generic").unwrap(),
                            )
                        }),
                        accessories: vec![Content::new(
                            ComponentId(6),
                            TextContent::caption("Info"),
                        )],
                        details: vec![Content::new(
                            ComponentId(7),
                            TextContent::caption("Preview"),
                        )],
                    },
                );
                let mut host = ContentHost::with_actions(row).unwrap();
                let bounds = Rect::new(m.leading_axis(), 0., width - 2. * m.leading_axis(), 72.);
                host.render(
                    &mut Scene::new(),
                    &mut ScaledText::new(scale),
                    bounds,
                    bounds,
                    theme.into(),
                )
                .unwrap();
                let frame = |i| host.get(ComponentId(i)).unwrap().frame();
                let indent = if level == ListRowLevel::Child {
                    parent_offset
                } else {
                    0.
                };
                for id in [4, 7] {
                    assert_eq!(frame(id).min_x(), m.leading_axis() + indent);
                }
                assert!(frame(4).max_x() <= frame(6).min_x());
                if marked {
                    if indent == 0. {
                        assert!(frame(5).min_x() >= frame(4).max_x());
                        assert!(frame(5).max_x() <= frame(6).min_x());
                    } else {
                        assert!(frame(5).max_x() <= frame(4).min_x());
                    }
                }
            }
        }
    }
}

#[test]
fn inline_switches_match_adjacent_buttons_at_regular_and_large_type() {
    use tekes_ui_controls::composition::{Component, SwitchContent};
    for scale in [1.0, 1.25] {
        for (compact, height) in [(false, 28.0), (true, 24.0)] {
            for name in ["启用", "Enabled"] {
                let mut text = ScaledText::new(scale);
                let mut switch = SwitchContent::new("", true)
                    .with_inline_size(compact)
                    .with_accessible_name(name);
                let mut button = Button::new(name).with_compact(compact);
                let available = Size::new(224., 100.);
                let button_size = button.measure(&mut text, available).size;
                let switch_size = switch.measure(&mut text, available).size;
                assert_eq!(button_size.height, height * scale);
                assert_eq!(switch_size.height, button_size.height);
            }
        }
    }
}
