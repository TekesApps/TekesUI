use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlKey, ScrollArea,
    composition::{
        Button, Component, ComponentId, Content, ContentEvent, ContentHost, IconImage,
        IconRenderError, MenuContent, ScrollContent, SegmentedControlContent, StackContent,
        TabItem, TabStripContent, TabStripItem, TabsContent, TextContent, ToolbarCommandBinding,
        ToolbarGroup, ToolbarHost, ToolbarPlacement, ToolbarRegion, ToolbarRegistration,
    },
    extended::FocusRingMetrics,
    layout_view::IconRenderer,
};
use tekes_ui_scene::{ImageId, Rect, Scene, Size};
use tekes_ui_tokens::{Rgba, Theme, proposal, proposal::TextRole};

#[derive(Default)]
struct NoopIcons;
impl IconRenderer for NoopIcons {
    fn prepare_icon(
        &mut self,
        _: &str,
        _: f32,
        _: f32,
        _: Rgba,
    ) -> Result<IconImage, IconRenderError> {
        Ok(IconImage::new(ImageId(1), std::rc::Rc::new(())))
    }
    fn draw_icon(&mut self, _: &mut Scene, _: &str, _: Rect, _: Rgba) {}
}

struct ScaledText {
    scale: f32,
    line_height_override: Option<f32>,
    backing: f32,
    icons: NoopIcons,
    draws: Vec<(String, Rect)>,
}

impl ScaledText {
    fn new(scale: f32) -> Self {
        Self {
            scale,
            line_height_override: None,
            backing: 2.0,
            icons: NoopIcons,
            draws: Vec::new(),
        }
    }
    fn with_line_height(mut self, lh: f32) -> Self {
        self.line_height_override = Some(lh);
        self
    }
}

impl ButtonTextRenderer for ScaledText {
    fn icon_renderer(&mut self) -> Option<&mut dyn IconRenderer> {
        Some(&mut self.icons)
    }
    fn resolved_font_size(&mut self, role: TextRole) -> f32 {
        role.style().size * self.scale
    }
    fn backing_scale(&self) -> f32 {
        self.backing
    }
    fn measure(&mut self, text: &str, role: TextRole, max_width: f32) -> Size {
        let lh = self
            .line_height_override
            .unwrap_or_else(|| role.style().line_height * self.scale);
        Size::new(
            (text.chars().count() as f32 * 7.0 * self.scale).min(max_width.max(0.0)),
            lh,
        )
    }
    fn draw(
        &mut self,
        _: &mut Scene,
        text: &str,
        _: TextRole,
        rect: Rect,
        _: ButtonTextAlign,
        _: Rgba,
    ) {
        self.draws.push((text.to_owned(), rect));
    }
}

fn near(a: f32, b: f32, label: &str) {
    assert!(
        (a - b).abs() <= 0.05,
        "{label}: expected {a} ≈ {b} (diff={})",
        (a - b).abs()
    );
}

#[test]
fn inline_controls_share_height_centerline_and_inset_across_locales_scales_and_densities() {
    let inset = proposal::metric("spacing", "space-segmented-inset").unwrap_or(2.0);
    for locale in ["en", "zh"] {
        let (btn_label, menu_label, items) = if locale == "en" {
            (
                "New Branch",
                "Review scope",
                vec![
                    "Unified".to_owned(),
                    "Split".to_owned(),
                    "Stacked".to_owned(),
                ],
            )
        } else {
            (
                "新建分支",
                "审阅范围",
                vec![
                    "统一视图".to_owned(),
                    "双栏对比".to_owned(),
                    "上下堆叠".to_owned(),
                ],
            )
        };
        for scale in [1.0_f32, 1.2, 1.5, 2.0] {
            for compact in [false, true] {
                let expected_h = if compact { 24.0 * scale } else { 28.0 * scale };
                let mut text = ScaledText::new(scale);
                let row = StackContent::horizontal(
                    8.0,
                    vec![
                        Content::new(ComponentId(1), Button::new(btn_label).with_compact(compact)),
                        Content::new(
                            ComponentId(2),
                            Button::new(ImageId(1))
                                .with_accessible_name("Refresh")
                                .with_compact(compact),
                        ),
                        Content::new(
                            ComponentId(3),
                            MenuContent::new(menu_label, items.clone()).with_compact(compact),
                        ),
                        Content::new(
                            ComponentId(4),
                            TabStripContent::new(
                                items
                                    .iter()
                                    .enumerate()
                                    .map(|(i, title)| TabStripItem {
                                        label: Content::new(
                                            ComponentId(10 + i as u64),
                                            TextContent::new(title),
                                        ),
                                        name: title.clone(),
                                        closable: true,
                                    })
                                    .collect(),
                                0,
                            )
                            .with_compact(compact),
                        ),
                        Content::new(
                            ComponentId(5),
                            SegmentedControlContent::new("view", items.clone())
                                .with_compact(compact),
                        ),
                    ],
                );
                let mut host = ContentHost::new(Content::new(ComponentId(100), row)).unwrap();
                let frame = Rect::new(0.0, 0.0, 1600.0 * scale, 120.0 * scale);
                let mut scene = Scene::new();
                host.render(&mut scene, &mut text, frame, frame, Theme::LIGHT.into())
                    .unwrap();

                let f_btn = host.get(ComponentId(1)).unwrap().frame();
                let f_img = host.get(ComponentId(2)).unwrap().frame();
                let f_menu = host.get(ComponentId(3)).unwrap().frame();
                let f_tabs = host.get(ComponentId(4)).unwrap().frame();
                let f_seg = host.get(ComponentId(5)).unwrap().frame();
                println!(
                    "AFTER {locale} {scale} compact={compact} button/img/menu/tabs/segment [{:.2}, {:.2}, {:.2}, {:.2}, {:.2}]",
                    f_btn.size.height,
                    f_img.size.height,
                    f_menu.size.height,
                    f_tabs.size.height,
                    f_seg.size.height,
                );
                for (name, f) in [
                    ("button", f_btn),
                    ("img_button", f_img),
                    ("menu", f_menu),
                    ("tab_strip", f_tabs),
                    ("segmented", f_seg),
                ] {
                    near(
                        f.size.height,
                        expected_h,
                        &format!("{locale} {scale} compact={compact} {name} height"),
                    );
                    near(
                        f.center().y,
                        f_btn.center().y,
                        &format!("{locale} {scale} compact={compact} {name} centerline"),
                    );
                }
                // Regular > Compact
                if !compact {
                    assert!(f_btn.size.height > 24.0 * scale);
                }
                // Segmented inner segment/thumb inset stays inside outer height and centered,
                // while semantic parts & pointer hit boxes span the full outer control height.
                let seg = host
                    .get(ComponentId(5))
                    .unwrap()
                    .component::<SegmentedControlContent>()
                    .unwrap();
                let seg_layout = seg.view().layout();
                let seg_parts = seg.semantic_parts();
                near(seg_layout.frame.size.height, expected_h, "seg track height");
                for (idx, item) in seg_layout.items.iter().enumerate() {
                    near(
                        item.frame.size.height,
                        (expected_h - inset * 2.0).max(0.0),
                        &format!("seg[{idx}] inner height"),
                    );
                    near(
                        item.frame.center().y,
                        f_seg.center().y,
                        &format!("seg[{idx}] frame center"),
                    );
                    near(
                        item.content.center().y,
                        f_seg.center().y,
                        &format!("seg[{idx}] text center"),
                    );
                    let part_f = seg_parts[idx].frame;
                    near(
                        part_f.min_y(),
                        f_seg.min_y(),
                        &format!("seg[{idx}] semantic min_y"),
                    );
                    near(
                        part_f.size.height,
                        expected_h,
                        &format!("seg[{idx}] semantic outer height"),
                    );
                    if idx > 0 {
                        assert!(
                            part_f.min_x() >= seg_parts[idx - 1].frame.max_x() - 0.001,
                            "seg[{idx}] hit box must not overlap neighbor"
                        );
                    }
                }
                // Actual top/bottom edge clicks (inside outer 2pt band, outside visual inset rect) hit cleanly.
                let seg0_center = seg_layout.items[0].frame.center();
                let seg1_pt = seg_layout.items[1].frame.center();
                let seg1_top_edge = tekes_ui_scene::Point::new(seg1_pt.x, f_seg.min_y() + 1.0);
                let seg2_bottom_edge = tekes_ui_scene::Point::new(
                    seg_layout.items[2].frame.center().x,
                    f_seg.max_y() - 1.0,
                );
                assert!(
                    host.event(&ContentEvent::PointerDown(seg1_top_edge))
                        .consumed
                );
                assert!(host.event(&ContentEvent::PointerUp(seg1_top_edge)).changed);
                assert_eq!(
                    host.get(ComponentId(5))
                        .unwrap()
                        .component::<SegmentedControlContent>()
                        .unwrap()
                        .model()
                        .selected,
                    1
                );
                assert!(
                    host.event(&ContentEvent::PointerDown(seg2_bottom_edge))
                        .consumed
                );
                assert!(
                    host.event(&ContentEvent::PointerUp(seg2_bottom_edge))
                        .changed
                );
                assert_eq!(
                    host.get(ComponentId(5))
                        .unwrap()
                        .component::<SegmentedControlContent>()
                        .unwrap()
                        .model()
                        .selected,
                    2
                );
                assert!(host.event(&ContentEvent::PointerDown(seg0_center)).consumed);
                assert!(host.event(&ContentEvent::PointerUp(seg0_center)).changed);
                // Closable tab close button height matches tab height.
                let tab_parts = host
                    .get(ComponentId(4))
                    .unwrap()
                    .component::<TabStripContent>()
                    .unwrap()
                    .semantic_parts();
                let tab0 = tab_parts.iter().find(|p| p.index == 0).unwrap().frame;
                let close0 = tab_parts.iter().find(|p| p.index == 3).unwrap().frame;
                near(tab0.size.height, expected_h, "tab0 height");
                near(close0.size.height, tab0.size.height, "tab0 close height");
                near(close0.center().y, tab0.center().y, "tab0 close center");

                // TabsContent header matches the same tier height.
                let tabs_content = TabsContent::new(
                    items
                        .iter()
                        .enumerate()
                        .map(|(i, t)| {
                            TabItem::new(
                                Content::new(ComponentId(20 + i as u64), TextContent::new(t)),
                                Content::new(ComponentId(30 + i as u64), TextContent::new("")),
                            )
                        })
                        .collect(),
                    0,
                )
                .with_compact(compact);
                let mut tc_host =
                    ContentHost::new(Content::new(ComponentId(200), tabs_content)).unwrap();
                tc_host
                    .render(
                        &mut Scene::new(),
                        &mut text,
                        frame,
                        frame,
                        Theme::LIGHT.into(),
                    )
                    .unwrap();
                let tc_parts = tc_host
                    .get(ComponentId(200))
                    .unwrap()
                    .component::<TabsContent>()
                    .unwrap()
                    .semantic_parts();
                let tc_tab0 = tc_parts.iter().find(|p| p.index == 0).unwrap().frame;
                near(
                    tc_tab0.size.height,
                    expected_h,
                    &format!("{locale} {scale} compact={compact} TabsContent header height"),
                );

                // Real pointer interaction on SegmentedControl + Button works in both densities.
                assert!(host.event(&ContentEvent::PointerDown(seg1_pt)).consumed);
                assert!(host.event(&ContentEvent::PointerUp(seg1_pt)).changed);
                assert_eq!(
                    host.get(ComponentId(5))
                        .unwrap()
                        .component::<SegmentedControlContent>()
                        .unwrap()
                        .model()
                        .selected,
                    1
                );
                let btn_pt = f_btn.center();
                assert!(host.event(&ContentEvent::PointerDown(btn_pt)).consumed);
                assert!(host.event(&ContentEvent::PointerUp(btn_pt)).activated);
                // Keyboard focus & navigation on SegmentedControl.
                assert!(host.focus(Some(ComponentId(5)), true));
                assert!(
                    host.event(&ContentEvent::Key {
                        key: ControlKey::Right,
                        down: true,
                    })
                    .changed
                );
                assert_eq!(
                    host.get(ComponentId(5))
                        .unwrap()
                        .component::<SegmentedControlContent>()
                        .unwrap()
                        .model()
                        .selected,
                    2
                );
            }
        }
    }
}

#[test]
fn taller_cjk_line_height_expands_all_peer_controls_equally() {
    for scale in [1.0_f32, 1.5] {
        let taller_lh = 24.0 * scale;
        let mut text = ScaledText::new(scale).with_line_height(taller_lh);
        let items = vec!["统一".to_owned(), "对比".to_owned()];
        let mut btn = Button::new("新建");
        let mut menu = MenuContent::new("范围", items.clone());
        let mut tabs = TabStripContent::new(
            items
                .iter()
                .enumerate()
                .map(|(i, t)| TabStripItem {
                    label: Content::new(ComponentId(1 + i as u64), TextContent::new(t)),
                    name: t.clone(),
                    closable: true,
                })
                .collect(),
            0,
        );
        let mut seg = SegmentedControlContent::new("view", items);
        let avail = Size::new(640.0 * scale, 200.0 * scale);
        let h_btn = btn.measure(&mut text, avail).size.height;
        let h_menu = menu.measure(&mut text, avail).size.height;
        let h_tabs = tabs.measure(&mut text, avail).size.height;
        let h_seg = seg.measure(&mut text, avail).size.height;
        assert!(h_btn >= taller_lh, "button expanded for taller line height");
        near(h_menu, h_btn, "menu taller lh");
        near(h_tabs, h_btn, "tabs taller lh");
        near(h_seg, h_btn, "segmented taller lh");
    }
}

#[test]
fn toolbar_tabs_buttons_and_menus_share_box_size_and_centerline() {
    for scale in [0.5_f32, 1.0, 1.2, 1.5] {
        let mut text = ScaledText::new(scale);
        let row_h = tekes_ui_controls::ToolbarControl::window().row_height(&mut text);
        let box_size = 28.0 * scale;
        let focus_band = FocusRingMetrics::new(text.backing).reserved_band();
        let (h_pad, v_pad) = TabStripContent::toolbar_tab_insets(&mut text);

        let mut strip = TabStripContent::new(
            vec![
                TabStripItem {
                    label: Content::new(ComponentId(11), TextContent::new("Summary")),
                    name: "Summary".into(),
                    closable: true,
                },
                TabStripItem {
                    label: Content::new(
                        ComponentId(12),
                        TextContent::new("Very Long Review Tab Title"),
                    ),
                    name: "Very Long Review Tab Title".into(),
                    closable: true,
                },
            ],
            1,
        );
        strip.set_toolbar_presentation(true);

        let viewport = Rect::new(0.0, 0.0, 800.0 * scale, 600.0 * scale);
        let region_frame = Rect::new(0.0, 0.0, 800.0 * scale, row_h);
        let mut toolbar_host = ToolbarHost::new(ComponentId(99), 1, viewport).unwrap();
        toolbar_host
            .set_regions(
                1,
                viewport,
                vec![ToolbarRegion::new(ComponentId(100), region_frame)],
            )
            .unwrap();
        toolbar_host
            .register(ToolbarRegistration {
                region: ComponentId(100),
                order: 0,
                group: Content::new(
                    ComponentId(101),
                    ToolbarGroup::new(
                        ToolbarPlacement::Navigation,
                        vec![Content::new(
                            ComponentId(1010),
                            StackContent::horizontal(
                                0.0,
                                vec![
                                    Content::new(
                                        ComponentId(102),
                                        ScrollContent::new(
                                            ScrollArea::default(),
                                            Content::new(ComponentId(103), strip),
                                        )
                                        .horizontal(true),
                                    ),
                                    Content::new(
                                        ComponentId(104),
                                        ToolbarGroup::new(
                                            ToolbarPlacement::PrimaryAction,
                                            vec![
                                                Content::new(
                                                    ComponentId(105),
                                                    Button::new("Hide Others"),
                                                ),
                                                Content::new(
                                                    ComponentId(106),
                                                    MenuContent::new("Tekes", vec!["Tekes".into()]),
                                                ),
                                            ],
                                        ),
                                    ),
                                ],
                            )
                            .with_flexible_child(ComponentId(102)),
                        )],
                    ),
                ),
                bindings: vec![ToolbarCommandBinding {
                    target: ComponentId(103),
                    action: None,
                    command: 0,
                    source: (),
                }],
            })
            .unwrap();
        toolbar_host
            .render(&mut Scene::new(), &mut text, Theme::LIGHT.into())
            .unwrap();

        let ch = toolbar_host.content_host();
        let btn_f = ch.get(ComponentId(105)).unwrap().frame();
        let menu_f = ch.get(ComponentId(106)).unwrap().frame();
        let parts = ch
            .get(ComponentId(103))
            .unwrap()
            .component::<TabStripContent>()
            .unwrap()
            .semantic_parts();
        let tab_f = parts.iter().find(|p| p.index == 1).unwrap().frame;
        let close_f = parts.iter().find(|p| p.index == 3).unwrap().frame;

        near(
            btn_f.size.height,
            box_size,
            &format!("scale={scale} toolbar button h"),
        );
        near(
            menu_f.size.height,
            box_size,
            &format!("scale={scale} toolbar menu h"),
        );
        near(
            btn_f.center().y,
            row_h * 0.5,
            &format!("scale={scale} toolbar button cy"),
        );
        near(
            menu_f.center().y,
            row_h * 0.5,
            &format!("scale={scale} toolbar menu cy"),
        );
        near(
            tab_f.center().y,
            row_h * 0.5,
            &format!("scale={scale} toolbar tab cy"),
        );
        near(
            close_f.size.height,
            tab_f.size.height,
            &format!("scale={scale} close h"),
        );
        if 7.0 * scale >= focus_band {
            near(
                tab_f.size.height,
                box_size,
                &format!("scale={scale} toolbar tab h == box_size"),
            );
        } else {
            assert!(
                h_pad >= focus_band && v_pad >= focus_band,
                "focus band preserved at scale={scale}"
            );
            let focus_rect = tekes_ui_controls::extended::ControlFrame::new(tab_f, None)
                .focus_bounds(text.backing);
            assert!(
                focus_rect.min_y() >= region_frame.min_y() - 0.01
                    && focus_rect.max_y() <= region_frame.max_y() + 0.01,
                "focus ring unclipped at scale={scale}"
            );
        }
    }
}

#[test]
fn navigation_row_and_icon_label_buttons_match_measured_and_painted_heights() {
    use tekes_ui_scene::Primitive;

    for theme in [Theme::LIGHT, Theme::DARK] {
        for scale in [1.0_f32, 1.5] {
            let mut text = ScaledText::new(scale);
            let btn = Button::icon_label("tekes-expand", "Advanced")
                .unwrap()
                .with_navigation_row();
            let root = Content::new(
                ComponentId(99),
                StackContent::vertical(0.0, vec![Content::new(ComponentId(1), btn)]),
            );
            let mut host = ContentHost::with_actions(root).unwrap();
            let vp = Rect::new(0.0, 0.0, 224.0 * scale, 120.0 * scale);
            let mut scene = Scene::new();
            host.render(&mut scene, &mut text, vp, vp, theme.into())
                .unwrap();
            let frame = host.get(ComponentId(1)).unwrap().frame();
            let expected_h = 28.0_f32.max(16.0 * scale + 8.0);
            near(
                frame.size.height,
                expected_h,
                &format!("nav row frame h theme={theme:?} scale={scale}"),
            );
            let _ = host.event(&ContentEvent::PointerMove(frame.center()));
            let mut hover_scene = Scene::new();
            host.render(&mut hover_scene, &mut text, vp, vp, theme.into())
                .unwrap();
            let row_radius = proposal::metric("radius", "radius-row").unwrap_or(6.0);
            let hover_quad = hover_scene
                .primitives()
                .iter()
                .find_map(|p| match p {
                    Primitive::Quad(q)
                        if q.fill.a > 0.0
                            && (q.corner_radii.top_left - row_radius).abs() <= 0.01 =>
                    {
                        Some(*q)
                    }
                    _ => None,
                })
                .expect("expected navigation row hover quad");
            near(
                hover_quad.rect.size.height,
                frame.size.height,
                &format!("nav row painted hover h == frame h theme={theme:?} scale={scale}"),
            );
            near(
                hover_quad.rect.min_y(),
                frame.min_y(),
                &format!(
                    "nav row painted hover min_y == frame min_y theme={theme:?} scale={scale}"
                ),
            );
        }
    }

    for scale in [1.0_f32, 1.2, 1.5, 2.0] {
        let mut text = ScaledText::new(scale);
        let avail = Size::new(400.0 * scale, 100.0 * scale);
        for (compact, expected) in [(false, 28.0 * scale), (true, 24.0 * scale)] {
            let mut icon_btn = Button::icon_label("tekes-new", "Add")
                .unwrap()
                .with_compact(compact);
            let mut text_btn = Button::new("Save").with_compact(compact);
            let h_icon = icon_btn.measure(&mut text, avail).size.height;
            let h_text = text_btn.measure(&mut text, avail).size.height;
            near(
                h_icon,
                expected,
                &format!("icon_label compact={compact} scale={scale} h"),
            );
            near(
                h_icon,
                h_text,
                &format!("icon_label == text button compact={compact} scale={scale}"),
            );
        }
    }
}
