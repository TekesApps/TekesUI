//! Comprehensive layout matrix & interaction regression tests for TekesUI #581
//! declarative Settings composition builders (`tekes-ui-settings`).
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ButtonVariant, ControlKey,
    composition::{
        Button, Component, ComponentId, Content, ContentActionPayload, ContentEvent, ContentHost,
        ContentRole, DisclosureContent, MenuContent, RadioGroupContent, SelectContent,
        StackContent, StatusBadgeContent, TextContent, TextFieldContent,
    },
    extended::{Axis, NoticeTone, StatusBadge},
};
use tekes_ui_scene::{Rect, Scene, Size};
use tekes_ui_settings::{
    SettingsEmptyState, SettingsForm, SettingsHeader, SettingsHero, SettingsNavHeaderGap,
    SettingsPage, SettingsRow, SettingsSection, SettingsSummary, apply_group_edges,
    replace_settings_items, set_settings_row_visible, settings_action, settings_actions,
    settings_conditional_row, settings_content_max_width, settings_destructive_action,
    settings_detail_body, settings_details, settings_disclosure, settings_footer, settings_group,
    settings_inline_switch, settings_items, settings_nav_disclosure, settings_nav_group,
    settings_nav_header, settings_nav_header_with_action, settings_nav_item, settings_nav_label,
    settings_nav_shell, settings_notice, settings_notice_slot, settings_optional_caption,
    settings_panel, settings_primary_action, settings_radio, settings_results,
};
use tekes_ui_tokens::{Palette, Rgba, Theme, proposal};

struct MatrixText;
impl ButtonTextRenderer for MatrixText {
    fn text_surface_host(&mut self) -> Option<&mut dyn tekes_ui_controls::TextSurfaceHost> {
        Some(self)
    }
    fn measure(&mut self, value: &str, role: proposal::TextRole, width: f32) -> Size {
        // Match the audit probe's ~7pt EN / wider CJK estimate.
        let natural = value
            .chars()
            .map(|c| if c.is_ascii() { 7.0 } else { 13.0 })
            .sum::<f32>();
        let max_w = if width.is_finite() {
            width.max(1.0)
        } else {
            f32::MAX
        };
        let lines = if max_w < f32::MAX && natural > max_w {
            (natural / max_w).ceil().max(1.0)
        } else {
            1.0
        };
        Size::new(natural.min(max_w), lines * role.style().line_height)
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

impl tekes_ui_controls::TextSurfaceTextRenderer for MatrixText {
    fn push_visible(
        &mut self,
        _: &mut Scene,
        _: &tekes_ui_text::Paragraph,
        _: tekes_ui_scene::Point,
        _: Rgba,
        _: Rect,
    ) {
    }
}

impl tekes_ui_controls::TextSurfaceHost for MatrixText {
    fn shape_surface(
        &mut self,
        text: &str,
        role: proposal::TextRole,
        _: Option<f32>,
    ) -> std::rc::Rc<tekes_ui_text::Paragraph> {
        let len = text.encode_utf16().count();
        let h = f64::from(role.style().line_height);
        std::rc::Rc::new(tekes_ui_text::Paragraph {
            lines: vec![tekes_ui_text::Line {
                index: 0,
                utf16: 0..len,
                bytes: 0..text.len(),
                ascent: h * 0.8,
                descent: h * 0.2,
                leading: 0.0,
                height: h,
                top: 0.0,
                baseline_y: h * 0.8,
                width: len as f64 * 7.0,
                width_trimmed: len as f64 * 7.0,
                runs: vec![],
                carets: (0..=len).map(|i| (i, i as f64 * 7.0)).collect(),
                graphemes: vec![],
                has_newline: false,
            }],
            height: h,
            width: len as f64 * 7.0,
            default_line_height: h,
            fonts: vec![],
            utf16_len: len,
        })
    }
}

fn build_audit_matrix_page(zh: bool) -> (Content, Vec<ComponentId>) {
    let t = |en: &'static str, cn: &'static str| if zh { cn } else { en };
    let mut interactive = Vec::new();
    let track = |interactive: &mut Vec<ComponentId>, id: u64, content: Content| {
        interactive.push(ComponentId(id));
        content
    };

    let guard_title = t("Unsaved changes", "未保存的更改");
    let b501 = track(
        &mut interactive,
        501,
        settings_primary_action(ComponentId(501), t("Save changes", "保存更改")),
    );
    let b502 = track(
        &mut interactive,
        502,
        settings_action(ComponentId(502), t("Discard draft", "放弃草稿")),
    );
    let guard = Content::new(
        ComponentId(500),
        settings_notice(
            ComponentId(500),
            guard_title,
            NoticeTone::Warning,
            t(
                "You have unsaved changes. Save or discard before leaving this page.",
                "有未保存的更改，离开此页面前请先保存或放弃。",
            ),
            vec![b501, b502],
        )
        .unwrap()
        .with_title(Some(guard_title.into()))
        .with_dismiss(ComponentId(503), t("Dismiss", "关闭")),
    );
    interactive.push(ComponentId(503));

    let sw = settings_inline_switch(ComponentId(601), t("Enabled", "启用"), true);
    interactive.push(ComponentId(601));
    let b604 = track(
        &mut interactive,
        604,
        settings_action(ComponentId(604), t("Set as default", "设为默认")),
    );
    let b605 = track(
        &mut interactive,
        605,
        settings_action(ComponentId(605), t("Restart connection", "重新连接服务")),
    );
    let inst_row = SettingsRow::toggle_actions(
        ComponentId(600),
        ComponentId(602),
        t("Tekes Local", "Tekes 本地"),
        ComponentId(603),
        sw,
        vec![b604, b605],
    );
    let b613 = track(
        &mut interactive,
        613,
        settings_destructive_action(ComponentId(613), t("Delete", "删除")),
    );
    let del_row = SettingsRow::actions(
        ComponentId(610),
        ComponentId(611),
        t("Remove instance", "移除实例"),
        ComponentId(612),
        vec![b613],
    );
    let status_row = SettingsRow::new(
        ComponentId(620),
        ComponentId(621),
        t("Connection", "连接状态"),
        Content::new(
            ComponentId(622),
            StatusBadgeContent::new(StatusBadge::Succeeded, t("Connected", "已连接")).unwrap(),
        ),
    );
    let inst_section = SettingsSection::new(ComponentId(650), ComponentId(651))
        .with_heading(ComponentId(652), t("Instances", "实例"))
        .with_row(status_row)
        .with_row(inst_row)
        .with_row(del_row)
        .build();

    let dir_field = Content::new(
        ComponentId(701),
        TextFieldContent::new(
            "",
            "/Users/example/Library/Application Support/Tekes/runtime",
        ),
    );
    interactive.push(ComponentId(701));
    let b704 = track(
        &mut interactive,
        704,
        settings_action(ComponentId(704), t("Choose directory…", "选择目录…")),
    );
    let b705 = track(
        &mut interactive,
        705,
        settings_action(ComponentId(705), t("Clear override", "清除自定义目录")),
    );
    let dir_row = SettingsRow::field_actions(
        ComponentId(700),
        ComponentId(702),
        t("Tekes server directory", "Tekes 服务目录"),
        ComponentId(703),
        dir_field,
        vec![b704, b705],
    );

    let color_field = Content::new(ComponentId(711), TextFieldContent::new("", "#4D6BFE"));
    interactive.push(ComponentId(711));
    let b714 = track(
        &mut interactive,
        714,
        settings_action(ComponentId(714), " "),
    );
    let b715 = track(
        &mut interactive,
        715,
        settings_action(ComponentId(715), t("Save", "保存")),
    );
    let b716 = track(
        &mut interactive,
        716,
        settings_action(ComponentId(716), t("Discard", "放弃")),
    );
    let b717 = track(
        &mut interactive,
        717,
        settings_action(ComponentId(717), t("Reset", "还原")),
    );
    let color_row = SettingsRow::field_actions_with_leading(
        ComponentId(710),
        ComponentId(712),
        t("Agent color", "智能体颜色"),
        ComponentId(713),
        b714,
        color_field,
        vec![b715, b716, b717],
    );

    let b725 = track(
        &mut interactive,
        725,
        settings_action(ComponentId(725), t("Find and check Pi", "查找并检查 Pi")),
    );
    let b726 = track(
        &mut interactive,
        726,
        settings_action(
            ComponentId(726),
            t("Install or verify 0.6.1", "安装或验证 0.6.1"),
        ),
    );
    let b727 = track(
        &mut interactive,
        727,
        settings_action(ComponentId(727), t("Fill path", "填入路径")),
    );
    let pi_setup = SettingsRow::described(
        ComponentId(720),
        ComponentId(721),
        ComponentId(722),
        t("Managed Pi Setup", "Pi 安装与检测"),
        ComponentId(723),
        t(
            "Use a local Pi or download Node and Pi into Tekes storage.",
            "可使用本机 Pi，或下载 Node 和 Pi 到 Tekes 专用目录。",
        ),
        settings_actions(ComponentId(724), vec![b725, b726, b727]),
    );

    let b733 = track(
        &mut interactive,
        733,
        settings_destructive_action(
            ComponentId(733),
            t("Delete MCP Grant Key", "删除 MCP 授权密钥"),
        ),
    );
    let dsh_key_row = SettingsRow::actions(
        ComponentId(730),
        ComponentId(731),
        t("External credentials", "外部凭据"),
        ComponentId(732),
        vec![b733],
    );

    let target_label = t("Target", "目标");
    let target_radio = settings_radio(
        ComponentId(741),
        target_label,
        vec![
            t("Pi Local", "Pi 本地").into(),
            t("Pi Work", "Pi 工作").into(),
        ],
        Some(0),
    );
    interactive.push(ComponentId(741));
    let target_row = SettingsRow::new(
        ComponentId(740),
        ComponentId(742),
        target_label,
        target_radio,
    );

    let protocol = Content::new(
        ComponentId(751),
        MenuContent::new(
            t(
                "Unrecognized protocol (preserved)",
                "当前协议未识别（已保留）",
            ),
            vec!["OpenAI Responses".into(), "Anthropic Messages".into()],
        ),
    );
    interactive.push(ComponentId(751));
    let protocol_row = SettingsRow::new(
        ComponentId(750),
        ComponentId(752),
        t("Message protocol", "消息协议"),
        protocol,
    );

    let runtime_section = SettingsSection::new(ComponentId(760), ComponentId(761))
        .with_heading(
            ComponentId(762),
            t("Runtime & Credentials", "运行环境与凭据"),
        )
        .with_row(dir_row)
        .with_row(color_row)
        .with_row(pi_setup)
        .with_row(dsh_key_row)
        .with_row(target_row)
        .with_row(protocol_row)
        .build();

    let adv_inner = SettingsSection::new(ComponentId(810), ComponentId(811))
        .with_row(SettingsRow::note(
            ComponentId(812),
            ComponentId(813),
            t("Advanced options", "高级选项"),
        ))
        .build();
    let adv = settings_disclosure(
        ComponentId(800),
        ComponentId(801),
        ComponentId(802),
        t("Advanced", "高级"),
        adv_inner,
        true,
    );
    interactive.push(ComponentId(801));

    let b903 = track(
        &mut interactive,
        903,
        settings_action(ComponentId(903), t("Reset", "重置")),
    );
    let b904 = track(
        &mut interactive,
        904,
        settings_action(ComponentId(904), t("Cancel", "取消")),
    );
    let b905 = track(
        &mut interactive,
        905,
        settings_primary_action(ComponentId(905), t("Apply", "应用")),
    );
    let footer = settings_footer(
        ComponentId(900),
        Some(Content::new(
            ComponentId(901),
            tekes_ui_controls::composition::TextContent::caption(t("Ready", "就绪")),
        )),
        ComponentId(902),
        vec![b903, b904, b905],
    );

    let page = SettingsPage::new(ComponentId(1), ComponentId(2), ComponentId(3))
        .with_max_width_id(ComponentId(4))
        .with_notice(guard)
        .with_block(inst_section)
        .with_block(runtime_section)
        .with_block(adv)
        .with_footer(footer)
        .build()
        .expect("build declarative SettingsPage");
    (page, interactive)
}

#[test]
fn geometry_matrix_zero_overflow_and_no_overlap_across_widths_locales_and_themes() {
    let reachable_widths = [1100.0, 770.0, 640.0, 560.0, 496.0, 420.0];
    let stress_widths = [380.0, 340.0, 280.0];
    let mut text = MatrixText;

    for (lang, zh) in [("EN", false), ("ZH", true)] {
        for theme in Theme::ALL {
            let (page, ids) = build_audit_matrix_page(zh);
            let mut host = ContentHost::with_actions(page).unwrap();
            let palette = Palette::from(theme);
            for width in reachable_widths.into_iter().chain(stress_widths) {
                let vp = Rect::new(0.0, 0.0, width, 3600.0);
                host.render(&mut Scene::new(), &mut text, vp, vp, palette)
                    .unwrap();
                let sections_rect = host.get(ComponentId(3)).unwrap().frame();
                let footer_rect = host.get(ComponentId(900)).unwrap().frame();
                let mut rects = Vec::new();
                for &id in &ids {
                    let rect = host.get(id).unwrap().frame();
                    let bound = if id.0 >= 900 {
                        footer_rect
                    } else {
                        sections_rect
                    };
                    assert!(
                        rect.min_x() >= bound.min_x() - 0.5 && rect.max_x() <= bound.max_x() + 0.5,
                        "lang={lang} theme={theme:?} width={width} id={id:?} rect={rect:?} escaped bound={bound:?}"
                    );
                    rects.push((id, rect));
                }
                for i in 0..rects.len() {
                    for j in (i + 1)..rects.len() {
                        assert!(
                            rects[i]
                                .1
                                .intersection(&rects[j].1)
                                .is_none_or(|r| r.is_empty()),
                            "lang={lang} theme={theme:?} width={width} overlap {:?}({:?}) vs {:?}({:?})",
                            rects[i].0,
                            rects[i].1,
                            rects[j].0,
                            rects[j].1
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn nav_disclosure_and_apply_group_edges_preserve_semantics_and_card_corners() {
    let nav = settings_nav_disclosure(
        ComponentId(50),
        ComponentId(51),
        ComponentId(52),
        "Advanced",
        Content::new(
            ComponentId(53),
            tekes_ui_controls::composition::TextContent::caption("Routers"),
        ),
        false,
    );
    let host = ContentHost::with_actions(nav).unwrap();
    let sem = host
        .semantics()
        .into_iter()
        .find(|n| n.id == ComponentId(51))
        .unwrap();
    assert_eq!(sem.semantics.role, ContentRole::Button);
    assert_eq!(sem.semantics.expanded, Some(false));

    let mut rows = vec![
        SettingsRow::new(
            ComponentId(10),
            ComponentId(11),
            "First",
            Content::new(ComponentId(12), Button::new("A")),
        ),
        SettingsRow::new(
            ComponentId(20),
            ComponentId(21),
            "Middle",
            Content::new(ComponentId(22), Button::new("B")),
        ),
        SettingsRow::new(
            ComponentId(30),
            ComponentId(31),
            "Last",
            Content::new(ComponentId(32), Button::new("C")),
        ),
    ];
    apply_group_edges(&mut rows);
    let g0 = rows[0]
        .component::<tekes_ui_controls::composition::GroupedFormRowContent>()
        .unwrap()
        .group_edges();
    let g1 = rows[1]
        .component::<tekes_ui_controls::composition::GroupedFormRowContent>()
        .unwrap()
        .group_edges();
    let g2 = rows[2]
        .component::<tekes_ui_controls::composition::GroupedFormRowContent>()
        .unwrap()
        .group_edges();
    assert_eq!((g0, g1, g2), ((true, false), (false, false), (false, true)));

    // Verify pointer click on Fill path button works inside wrapped SettingsRow.
    let (page, _) = build_audit_matrix_page(false);
    let mut page_host = ContentHost::with_actions(page).unwrap();
    let mut text = MatrixText;
    let vp = Rect::new(0.0, 0.0, 496.0, 3600.0);
    page_host
        .render(
            &mut Scene::new(),
            &mut text,
            vp,
            vp,
            Palette::from(Theme::LIGHT),
        )
        .unwrap();
    let fill_pt = page_host.get(ComponentId(727)).unwrap().frame().center();
    page_host
        .event_with_text(&ContentEvent::PointerDown(fill_pt), &mut text)
        .unwrap();
    page_host
        .event_with_text(&ContentEvent::PointerUp(fill_pt), &mut text)
        .unwrap();
    assert!(
        page_host
            .drain_action_records()
            .iter()
            .any(|r| r.action.target == ComponentId(727))
    );

    // Semantic action helpers reuse ButtonVariant semantics without exposing styling to callers.
    assert_eq!(
        page_host
            .get(ComponentId(501))
            .unwrap()
            .component::<Button>()
            .unwrap()
            .variant(),
        ButtonVariant::Primary
    );
    assert_eq!(
        page_host
            .get(ComponentId(502))
            .unwrap()
            .component::<Button>()
            .unwrap()
            .variant(),
        ButtonVariant::Secondary
    );
    assert_eq!(
        page_host
            .get(ComponentId(613))
            .unwrap()
            .component::<Button>()
            .unwrap()
            .variant(),
        ButtonVariant::Destructive
    );
    // Unlabeled TextField passed to SettingsRow::field_actions inherits row title as AX name.
    assert_eq!(
        page_host
            .get(ComponentId(701))
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .semantics()
            .name,
        "Tekes server directory"
    );
}

#[test]
fn keyboard_focus_and_ime_composition_survive_disclosure_toggle_and_width_changes() {
    let mut text = MatrixText;
    let palette = Palette::from(Theme::LIGHT);

    let path_row = SettingsRow::field_actions(
        ComponentId(700),
        ComponentId(702),
        "Executable path",
        ComponentId(703),
        Content::new(ComponentId(701), TextFieldContent::new("", "")),
        vec![
            settings_action(ComponentId(704), "Choose…"),
            settings_action(ComponentId(705), "Revert"),
        ],
    );
    let toggle_row = SettingsRow::actions(
        ComponentId(600),
        ComponentId(602),
        "Auto update",
        ComponentId(603),
        vec![settings_inline_switch(ComponentId(601), "Enabled", true)],
    );
    let protocol_radio = settings_radio(
        ComponentId(741),
        "Protocol",
        vec!["OpenAI Responses".into(), "Anthropic Messages".into()],
        Some(0),
    );
    let protocol_row = SettingsRow::new(
        ComponentId(740),
        ComponentId(742),
        "Protocol",
        protocol_radio,
    );
    let main_section = SettingsSection::new(ComponentId(650), ComponentId(651))
        .with_heading(ComponentId(652), "Runtime")
        .with_row(path_row)
        .with_row(toggle_row)
        .with_row(protocol_row)
        .build();

    let adv_inner = SettingsSection::new(ComponentId(810), ComponentId(811))
        .with_row(SettingsRow::field_actions(
            ComponentId(812),
            ComponentId(813),
            "Custom endpoint",
            ComponentId(814),
            Content::new(ComponentId(815), TextFieldContent::new("", "")),
            vec![settings_action(ComponentId(816), "Verify")],
        ))
        .build();
    let adv_disclosure = settings_disclosure(
        ComponentId(800),
        ComponentId(801),
        ComponentId(802),
        "More options",
        adv_inner,
        false,
    );
    let page = SettingsPage::new(ComponentId(1), ComponentId(2), ComponentId(3))
        .with_max_width_id(ComponentId(4))
        .with_block(main_section)
        .with_block(adv_disclosure)
        .build()
        .unwrap();

    let mut host = ContentHost::with_actions(page).unwrap();
    let render_at = |host: &mut ContentHost, text: &mut MatrixText, width: f32| {
        let vp = Rect::new(0.0, 0.0, width, 2400.0);
        host.render(&mut Scene::new(), text, vp, vp, palette)
            .unwrap();
    };
    render_at(&mut host, &mut text, 1100.0);

    // 1. Real Tab traversal reaches field, switch, radio, and collapsed disclosure trigger.
    assert!(host.enter_focus(false));
    let mut visited = vec![host.focused().unwrap()];
    for _ in 0..8 {
        host.event_with_text(
            &ContentEvent::Key {
                key: ControlKey::Tab { reverse: false },
                down: true,
            },
            &mut text,
        )
        .unwrap();
        if let Some(id) = host.focused()
            && !visited.contains(&id)
        {
            visited.push(id);
        }
    }
    for expected in [
        ComponentId(701),
        ComponentId(601),
        ComponentId(741),
        ComponentId(801),
    ] {
        assert!(
            visited.contains(&expected),
            "Tab traversal missed {expected:?}; visited={visited:?}"
        );
    }

    // 2. Adaptive radio switches Horizontal (wide) <-> Vertical (narrow) and responds to arrows.
    assert!(host.focus(Some(ComponentId(741)), true));
    let radio_wide = host
        .get(ComponentId(741))
        .unwrap()
        .component::<RadioGroupContent>()
        .unwrap();
    let wide_rows = radio_wide.view().layout().rows.clone();
    assert_eq!(radio_wide.view().effective_axis(), Axis::Horizontal);
    assert!((wide_rows[0].frame().min_y() - wide_rows[1].frame().min_y()).abs() < 0.5);
    host.event_with_text(
        &ContentEvent::Key {
            key: ControlKey::Right,
            down: true,
        },
        &mut text,
    )
    .unwrap();
    assert_eq!(
        host.get(ComponentId(741))
            .unwrap()
            .component::<RadioGroupContent>()
            .unwrap()
            .model()
            .selected,
        Some(1)
    );
    render_at(&mut host, &mut text, 280.0);
    assert_eq!(
        host.focused(),
        Some(ComponentId(741)),
        "radio focus must survive resize"
    );
    let radio_narrow = host
        .get(ComponentId(741))
        .unwrap()
        .component::<RadioGroupContent>()
        .unwrap();
    let narrow_rows = radio_narrow.view().layout().rows.clone();
    assert_eq!(radio_narrow.view().effective_axis(), Axis::Vertical);
    assert!(narrow_rows[1].frame().min_y() > narrow_rows[0].frame().max_y() - 0.5);
    assert!((narrow_rows[0].frame().min_x() - narrow_rows[1].frame().min_x()).abs() < 0.5);
    host.event_with_text(
        &ContentEvent::Key {
            key: ControlKey::Up,
            down: true,
        },
        &mut text,
    )
    .unwrap();
    assert_eq!(
        host.get(ComponentId(741))
            .unwrap()
            .component::<RadioGroupContent>()
            .unwrap()
            .model()
            .selected,
        Some(0)
    );
    render_at(&mut host, &mut text, 1100.0);

    // 3. Expand disclosure via real keyboard Space and confirm its DisclosureIntent.
    assert!(host.focus(Some(ComponentId(801)), true));
    let _ = host.drain_action_records();
    host.event_with_text(
        &ContentEvent::Key {
            key: ControlKey::Space,
            down: true,
        },
        &mut text,
    )
    .unwrap();
    host.event_with_text(
        &ContentEvent::Key {
            key: ControlKey::Space,
            down: false,
        },
        &mut text,
    )
    .unwrap();
    let expand_intent = host
        .drain_action_records()
        .into_iter()
        .find_map(|r| match r.payload {
            Some(ContentActionPayload::DisclosureExpansion(intent)) => Some(intent),
            _ => None,
        })
        .expect("Space on disclosure trigger emits DisclosureIntent");
    assert!(expand_intent.expanded());
    assert!(
        host.get_mut(ComponentId(800))
            .unwrap()
            .component_mut::<DisclosureContent>()
            .unwrap()
            .confirm(&expand_intent, true)
    );
    render_at(&mut host, &mut text, 1100.0);

    // 4. Focus nested TextField inside expanded disclosure, type + start IME preedit.
    assert!(host.focus(Some(ComponentId(815)), true));
    host.event_with_text(
        &ContentEvent::Commit {
            text: "draft-".into(),
            replacement: None,
        },
        &mut text,
    )
    .unwrap();
    host.event_with_text(
        &ContentEvent::Preedit {
            text: "nihao".into(),
            selection: 0..5,
            clauses: std::iter::once(0..5).collect(),
            replacement: None,
        },
        &mut text,
    )
    .unwrap();
    assert!(host.is_composing());
    assert_eq!(
        host.get(ComponentId(815))
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .text(),
        "draft-nihao"
    );

    // Collapsing while composing must be refused so active marked text is never lost.
    assert!(
        !host
            .get_mut(ComponentId(800))
            .unwrap()
            .component_mut::<DisclosureContent>()
            .unwrap()
            .set_expanded(false)
    );
    assert!(host.is_composing());
    assert_eq!(host.focused(), Some(ComponentId(815)));

    // 5. Reflow across wide -> narrow -> ultra-narrow -> wide preserves focus, text & IME marked range.
    for width in [1100.0, 496.0, 340.0, 1100.0] {
        render_at(&mut host, &mut text, width);
        assert_eq!(host.focused(), Some(ComponentId(815)), "width={width}");
        assert!(host.is_composing(), "width={width}");
        let field = host
            .get(ComponentId(815))
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap();
        assert_eq!(field.text(), "draft-nihao", "width={width}");
        assert!(field.input().marked().is_some(), "width={width}");
        let sections = host.get(ComponentId(3)).unwrap().frame();
        let rect = host.get(ComponentId(815)).unwrap().frame();
        assert!(
            rect.min_x() >= sections.min_x() - 0.5 && rect.max_x() <= sections.max_x() + 0.5,
            "width={width} nested field {rect:?} escaped {sections:?}"
        );
    }

    // Commit IME text and verify collapse -> re-expand preserves committed input.
    host.event_with_text(
        &ContentEvent::Commit {
            text: "你好".into(),
            replacement: None,
        },
        &mut text,
    )
    .unwrap();
    assert!(!host.is_composing());
    assert_eq!(
        host.get(ComponentId(815))
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .text(),
        "draft-你好"
    );
    assert!(
        host.get_mut(ComponentId(800))
            .unwrap()
            .component_mut::<DisclosureContent>()
            .unwrap()
            .set_expanded(false)
    );
    render_at(&mut host, &mut text, 770.0);
    assert!(
        host.get_mut(ComponentId(800))
            .unwrap()
            .component_mut::<DisclosureContent>()
            .unwrap()
            .set_expanded(true)
    );
    render_at(&mut host, &mut text, 770.0);
    assert_eq!(
        host.get(ComponentId(815))
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .text(),
        "draft-你好"
    );

    // 6. FieldActionRow inline <-> wrapped reflow preserves focus, text & IME composition.
    assert!(host.focus(Some(ComponentId(701)), true));
    host.event_with_text(
        &ContentEvent::Commit {
            text: "/custom/".into(),
            replacement: None,
        },
        &mut text,
    )
    .unwrap();
    host.event_with_text(
        &ContentEvent::Preedit {
            text: "预览".into(),
            selection: 0..2,
            clauses: std::iter::once(0..2).collect(),
            replacement: None,
        },
        &mut text,
    )
    .unwrap();
    for width in [1100.0, 380.0, 1100.0] {
        render_at(&mut host, &mut text, width);
        assert_eq!(host.focused(), Some(ComponentId(701)), "width={width}");
        assert!(host.is_composing(), "width={width}");
        let field = host
            .get(ComponentId(701))
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap();
        assert_eq!(field.text(), "/custom/预览", "width={width}");
        assert!(field.input().marked().is_some(), "width={width}");
    }
    host.event_with_text(
        &ContentEvent::Commit {
            text: "路径".into(),
            replacement: None,
        },
        &mut text,
    )
    .unwrap();
    assert_eq!(
        host.get(ComponentId(701))
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .text(),
        "/custom/路径"
    );
}

#[test]
fn standalone_settings_actions_and_wrapped_inline_field_align_correctly() {
    let mut text = MatrixText;
    let palette = Palette::from(Theme::DARK);

    let dir_field = Content::new(
        ComponentId(701),
        TextFieldContent::inline("", "/Users/example/runtime", 25.0),
    );
    let dir_row = SettingsRow::field_actions(
        ComponentId(700),
        ComponentId(702),
        "Server directory",
        ComponentId(703),
        dir_field,
        vec![
            settings_action(ComponentId(704), "Choose directory…"),
            settings_action(ComponentId(705), "Clear override"),
        ],
    );
    let section = SettingsSection::new(ComponentId(650), ComponentId(651))
        .with_heading(ComponentId(652), "Runtime")
        .with_header_actions(
            ComponentId(653),
            vec![settings_action(ComponentId(654), "Refresh")],
        )
        .with_row(dir_row)
        .with_actions(
            ComponentId(655),
            vec![settings_primary_action(
                ComponentId(656),
                "Save server directory",
            )],
        )
        .build();
    let standalone_bar = settings_actions(
        ComponentId(660),
        vec![
            settings_action(ComponentId(661), "Inspect"),
            settings_action(ComponentId(662), "Install"),
        ],
    );
    let footer = settings_footer(
        ComponentId(900),
        None,
        ComponentId(901),
        vec![settings_primary_action(ComponentId(902), "Save Provider")],
    );
    let page = SettingsPage::new(ComponentId(1), ComponentId(2), ComponentId(3))
        .with_max_width_id(ComponentId(4))
        .with_block(section)
        .with_block(standalone_bar)
        .with_footer(footer)
        .build()
        .unwrap();

    let mut host = ContentHost::with_actions(page).unwrap();

    // Wide (1100pt): standalone actions, section actions, header actions, footer all flush right;
    // Server directory field and actions stay inline.
    let vp_wide = Rect::new(0.0, 0.0, 1100.0, 1600.0);
    host.render(&mut Scene::new(), &mut text, vp_wide, vp_wide, palette)
        .unwrap();
    let sections_wide = host.get(ComponentId(3)).unwrap().frame();
    for right_id in [ComponentId(654), ComponentId(656), ComponentId(662)] {
        let r = host.get(right_id).unwrap().frame();
        assert!(
            (r.max_x() - sections_wide.max_x()).abs() < 0.5,
            "wide {right_id:?} ({r:?}) must sit flush right against {sections_wide:?}"
        );
    }
    let footer_wide = host.get(ComponentId(900)).unwrap().frame();
    let save_provider_wide = host.get(ComponentId(902)).unwrap().frame();
    assert!(save_provider_wide.max_x() > footer_wide.center().x);
    let f_wide = host.get(ComponentId(701)).unwrap().frame();
    let b_wide = host.get(ComponentId(704)).unwrap().frame();
    assert!((f_wide.center().y - b_wide.center().y).abs() < 0.5);

    // Narrow (460pt): Server directory wraps cleanly; field spans FULL inner row width (no blank gap)
    // and standalone action bars stay flush right.
    let vp_narrow = Rect::new(0.0, 0.0, 460.0, 1600.0);
    host.render(&mut Scene::new(), &mut text, vp_narrow, vp_narrow, palette)
        .unwrap();
    let sections_narrow = host.get(ComponentId(3)).unwrap().frame();
    let row_inner_max_x = host.get(ComponentId(700)).unwrap().frame().max_x()
        - tekes_ui_controls::composition::GroupedFormRowContent::padding().width;
    let f_narrow = host.get(ComponentId(701)).unwrap().frame();
    let b1_narrow = host.get(ComponentId(704)).unwrap().frame();
    let b2_narrow = host.get(ComponentId(705)).unwrap().frame();
    assert!(b1_narrow.min_y() > f_narrow.max_y() - 0.5);
    assert!(
        (f_narrow.max_x() - row_inner_max_x).abs() < 0.5,
        "wrapped field ({f_narrow:?}) must fill inner row width up to {row_inner_max_x}"
    );
    assert!((b2_narrow.max_x() - row_inner_max_x).abs() < 0.5);
    for right_id in [ComponentId(654), ComponentId(656), ComponentId(662)] {
        let r = host.get(right_id).unwrap().frame();
        assert!(
            (r.max_x() - sections_narrow.max_x()).abs() < 0.5,
            "narrow {right_id:?} ({r:?}) must sit flush right against {sections_narrow:?}"
        );
    }
    let heading_narrow = host.get(ComponentId(652)).unwrap().frame();
    let refresh_narrow = host.get(ComponentId(654)).unwrap().frame();
    assert!(
        heading_narrow.size.width >= 48.0
            && refresh_narrow.min_x() - heading_narrow.max_x() > 100.0,
        "heading starved or Refresh not trailing: heading={heading_narrow:?} refresh={refresh_narrow:?}"
    );
}

#[test]
fn semantic_builders_group_replace_summary_hero_details_and_empty_state() {
    let mut text = MatrixText;
    let palette = Palette::from(Theme::LIGHT);

    let badge = Content::new(
        ComponentId(102),
        StatusBadgeContent::new(StatusBadge::Running, "Running").unwrap(),
    );
    let summary = SettingsSummary::new(ComponentId(103), ComponentId(104), "Tekes")
        .with_heading_title()
        .with_badge(ComponentId(105), badge)
        .with_detail(ComponentId(106), "Version 1.0")
        .build();
    let hero = SettingsHero::new(
        ComponentId(100),
        ComponentId(101),
        ComponentId(107),
        summary,
    )
    .with_leading(settings_action(ComponentId(108), "Icon"))
    .with_actions(
        ComponentId(109),
        vec![settings_primary_action(ComponentId(110), "Primary")],
    )
    .build();

    let group_a = settings_group(
        ComponentId(200),
        vec![
            SettingsRow::new(
                ComponentId(201),
                ComponentId(202),
                "First",
                settings_inline_switch(ComponentId(203), "On", true),
            ),
            SettingsRow::new(
                ComponentId(204),
                ComponentId(205),
                "Second",
                settings_inline_switch(ComponentId(206), "Off", false),
            ),
        ],
    );
    let sec_badge = Content::new(
        ComponentId(212),
        StatusBadgeContent::new(StatusBadge::Info, "Stopped").unwrap(),
    );
    let section = SettingsSection::new(ComponentId(210), ComponentId(211))
        .with_heading(ComponentId(213), "Service")
        .with_heading_badge(ComponentId(214), sec_badge)
        .with_block(group_a)
        .with_block(settings_items(ComponentId(220), Vec::new()))
        .build();

    let panel = settings_panel(
        ComponentId(300),
        ComponentId(301),
        vec![settings_items(ComponentId(302), Vec::new())],
    );
    let details = settings_details(
        ComponentId(310),
        ComponentId(311),
        ComponentId(312),
        "Diagnostics",
        ComponentId(313),
        vec![panel],
        true,
    );

    let page = SettingsPage::new(ComponentId(1), ComponentId(2), ComponentId(3))
        .with_max_width_id(ComponentId(4))
        .with_block(hero)
        .with_block(section)
        .with_block(details)
        .build()
        .unwrap();

    let mut host = ContentHost::with_actions(page).unwrap();

    // Dynamic replacement recomputes contiguous card edges automatically.
    replace_settings_items(
        &mut host,
        ComponentId(200),
        vec![
            SettingsRow::new(
                ComponentId(251),
                ComponentId(252),
                "A",
                settings_action(ComponentId(253), "Run"),
            ),
            SettingsRow::new(
                ComponentId(254),
                ComponentId(255),
                "B",
                settings_action(ComponentId(256), "Run"),
            ),
            SettingsRow::new(
                ComponentId(257),
                ComponentId(258),
                "C",
                settings_action(ComponentId(259), "Run"),
            ),
        ],
    )
    .unwrap();
    let edges = |host: &ContentHost, id: u64| {
        host.get(ComponentId(id))
            .unwrap()
            .component::<tekes_ui_controls::composition::GroupedFormRowContent>()
            .unwrap()
            .group_edges()
    };
    assert_eq!(
        (edges(&host, 251), edges(&host, 254), edges(&host, 257)),
        ((true, false), (false, false), (false, true))
    );

    // Dynamic empty state insertion + clearing works cleanly.
    let empty = SettingsEmptyState::new(ComponentId(221), ComponentId(222), "No entries yet.")
        .with_title(ComponentId(223), "Empty")
        .with_actions(
            ComponentId(224),
            vec![settings_action(ComponentId(225), "Add")],
        )
        .build();
    replace_settings_items(&mut host, ComponentId(220), vec![empty]).unwrap();
    assert!(host.get(ComponentId(225)).is_some());
    replace_settings_items(
        &mut host,
        ComponentId(302),
        vec![Content::new(
            ComponentId(303),
            tekes_ui_controls::composition::TextContent::caption("dep-a 1.0"),
        )],
    )
    .unwrap();

    for width in [1100.0, 280.0] {
        let vp = Rect::new(0.0, 0.0, width, 2000.0);
        host.render(&mut Scene::new(), &mut text, vp, vp, palette)
            .unwrap();
        let sections = host.get(ComponentId(3)).unwrap().frame();
        for id in [104, 102, 110, 212, 225, 303] {
            let r = host.get(ComponentId(id)).unwrap().frame();
            assert!(
                r.min_x() >= sections.min_x() - 0.5 && r.max_x() <= sections.max_x() + 0.5,
                "width={width} id={id} rect={r:?} escaped {sections:?}"
            );
        }
    }
    // Clear replaceable slot cleanly.
    replace_settings_items(&mut host, ComponentId(220), Vec::new()).unwrap();
    assert!(host.get(ComponentId(225)).is_none());
}

struct ScaledText {
    scale: f32,
}

impl ButtonTextRenderer for ScaledText {
    fn resolved_font_size(&mut self, role: proposal::TextRole) -> f32 {
        role.style().size * self.scale
    }
    fn text_surface_host(&mut self) -> Option<&mut dyn tekes_ui_controls::TextSurfaceHost> {
        None
    }
    fn measure(&mut self, value: &str, role: proposal::TextRole, width: f32) -> Size {
        let natural = value.chars().count() as f32 * 7.0 * self.scale;
        let max_w = if width.is_finite() {
            width.max(1.0)
        } else {
            f32::MAX
        };
        let lines = if max_w < f32::MAX && natural > max_w {
            (natural / max_w).ceil().max(1.0)
        } else {
            1.0
        };
        Size::new(
            natural.min(max_w),
            lines * role.style().line_height * self.scale,
        )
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

#[test]
fn readable_column_scales_consistently_at_1x_and_1_5x_across_page_results_and_notice_slot() {
    let palette = Palette::from(Theme::LIGHT);

    for (scale, expected_max) in [(1.0_f32, 560.0_f32), (1.5_f32, 840.0_f32)] {
        let mut text = ScaledText { scale };
        let vp_wide = Rect::new(0.0, 0.0, 1100.0, 1200.0);
        let form_body = SettingsForm::body_rect(&mut text, vp_wide);
        assert!(
            (settings_content_max_width(&mut text) - expected_max).abs() < 0.5
                && (form_body.size.width - expected_max).abs() < 0.5,
            "scale={scale} form_body={form_body:?} expected={expected_max}"
        );

        // 1. SettingsPage keeps full-width scroll viewport & scales centered readable column.
        let page = SettingsPage::new(ComponentId(1), ComponentId(2), ComponentId(3))
            .with_max_width_id(ComponentId(4))
            .with_block(
                SettingsSection::new(ComponentId(10), ComponentId(11))
                    .with_heading(ComponentId(12), "General")
                    .with_row(SettingsRow::note(ComponentId(13), ComponentId(14), "Note"))
                    .build(),
            )
            .build()
            .unwrap();
        let mut page_host = ContentHost::with_actions(page).unwrap();
        page_host
            .render(&mut Scene::new(), &mut text, vp_wide, vp_wide, palette)
            .unwrap();
        let scroll_rect = page_host.get(ComponentId(2)).unwrap().frame();
        let sections_rect = page_host.get(ComponentId(3)).unwrap().frame();
        assert!((scroll_rect.size.width - vp_wide.size.width).abs() < 0.5);
        assert!(
            (sections_rect.size.width - expected_max).abs() < 0.5,
            "scale={scale} sections={sections_rect:?} expected={expected_max}"
        );
        assert!(
            ((sections_rect.min_x() - vp_wide.min_x()) - (vp_wide.max_x() - sections_rect.max_x()))
                .abs()
                < 1.0,
            "scale={scale} sections not centered: {sections_rect:?}"
        );

        // 2. settings_results matches SettingsForm::body_rect and preserves ScrollContent & IDs.
        let scroll = Content::new(
            ComponentId(22),
            tekes_ui_controls::composition::ScrollContent::new(
                tekes_ui_controls::ScrollArea::default(),
                Content::new(
                    ComponentId(23),
                    tekes_ui_controls::composition::TextContent::caption("Result"),
                ),
            )
            .with_viewport_height(Some(64.0)),
        );
        let results = settings_results(ComponentId(20), ComponentId(21), scroll);
        let mut res_host = ContentHost::with_actions(results).unwrap();
        res_host
            .render(&mut Scene::new(), &mut text, vp_wide, vp_wide, palette)
            .unwrap();
        let res_scroll = res_host.get(ComponentId(22)).unwrap().frame();
        assert!(
            (res_scroll.size.width - expected_max).abs() < 0.5,
            "scale={scale} results={res_scroll:?} expected={expected_max}"
        );
        assert!(
            ((res_scroll.min_x() - vp_wide.min_x()) - (vp_wide.max_x() - res_scroll.max_x())).abs()
                < 1.0
        );

        // 3. settings_notice_slot matches readable column width, insets (16pt X / 8pt top).
        let banner = Content::new(
            ComponentId(31),
            settings_notice(
                ComponentId(31),
                "Notice",
                NoticeTone::Warning,
                "Unsaved draft.",
                vec![settings_primary_action(ComponentId(32), "Save")],
            )
            .unwrap(),
        );
        let notice_slot = settings_notice_slot(ComponentId(30), banner);
        let mut notice_host = ContentHost::with_actions(notice_slot).unwrap();
        notice_host
            .render(&mut Scene::new(), &mut text, vp_wide, vp_wide, palette)
            .unwrap();
        let banner_rect = notice_host.get(ComponentId(31)).unwrap().frame();
        assert!(
            (banner_rect.size.width - expected_max).abs() < 0.5,
            "scale={scale} banner={banner_rect:?} expected={expected_max}"
        );
        assert!((banner_rect.min_y() - 8.0).abs() < 0.5);
        assert!(
            ((banner_rect.min_x() - vp_wide.min_x()) - (vp_wide.max_x() - banner_rect.max_x()))
                .abs()
                < 1.0
        );

        // Narrow viewport (460pt) clamps cleanly with 16pt horizontal insets (428pt).
        let vp_narrow = Rect::new(0.0, 0.0, 460.0, 1200.0);
        res_host
            .render(&mut Scene::new(), &mut text, vp_narrow, vp_narrow, palette)
            .unwrap();
        notice_host
            .render(&mut Scene::new(), &mut text, vp_narrow, vp_narrow, palette)
            .unwrap();
        assert!((res_host.get(ComponentId(22)).unwrap().frame().size.width - 428.0).abs() < 0.5);
        assert!((notice_host.get(ComponentId(31)).unwrap().frame().size.width - 428.0).abs() < 0.5);
    }

    // Hidden/inactive notice inside a vertical stack collapses to zero height
    // (no phantom 8pt top gap pushing sibling content downward).
    let mut text = ScaledText { scale: 1.0 };
    let hidden_banner = Content::new(
        ComponentId(41),
        settings_notice(
            ComponentId(41),
            "Hidden",
            NoticeTone::Info,
            "Hidden notice",
            vec![],
        )
        .unwrap()
        .with_visible(false),
    );
    let hidden_root = Content::new(
        ComponentId(39),
        tekes_ui_controls::composition::StackContent::vertical(
            0.0,
            vec![
                settings_notice_slot(ComponentId(40), hidden_banner),
                Content::new(
                    ComponentId(42),
                    tekes_ui_controls::composition::TextContent::caption("Body"),
                ),
            ],
        ),
    );
    let mut hidden_host = ContentHost::with_actions(hidden_root).unwrap();
    let vp = Rect::new(0.0, 0.0, 1100.0, 400.0);
    hidden_host
        .render(&mut Scene::new(), &mut text, vp, vp, palette)
        .unwrap();
    assert!(
        hidden_host
            .get(ComponentId(40))
            .unwrap()
            .frame()
            .size
            .height
            .abs()
            < 0.5
            && hidden_host
                .get(ComponentId(42))
                .unwrap()
                .frame()
                .min_y()
                .abs()
                < 0.5,
        "hidden notice slot must collapse to zero height"
    );
}

#[test]
fn nav_sidebar_header_and_responsive_search_preserve_ids_focus_and_bounds() {
    use tekes_ui_controls::composition::{IconImage, IconRenderError, WithIconRenderer};
    use tekes_ui_controls::layout_view::IconRenderer;
    use tekes_ui_scene::ImageId;
    struct StubIcons(usize);
    impl IconRenderer for StubIcons {
        fn prepare_icon(
            &mut self,
            _: &str,
            _: f32,
            _: f32,
            _: Rgba,
        ) -> Result<IconImage, IconRenderError> {
            self.0 += 1;
            Ok(IconImage::new(ImageId(self.0 as u32), std::rc::Rc::new(())))
        }
        fn draw_icon(&mut self, _: &mut Scene, _: &str, _: Rect, _: Rgba) {}
    }

    let palette = Palette::from(Theme::DARK);
    let mut text = MatrixText;
    let mut icons = StubIcons(0);
    let mut renderer = WithIconRenderer::new(&mut text, &mut icons);

    // 1. Sidebar shell + replaceable rows (item, label with leading image slot + badge,
    // header with `+` action, collapsible group).
    let nav_root = settings_nav_shell(ComponentId(1), ComponentId(2), ComponentId(3));
    let mut nav_host = ContentHost::with_actions(nav_root).unwrap();

    let mut custom_btn = Button::new("").with_accessible_name("Primary Host");
    let label = settings_nav_label(
        ComponentId(20),
        Content::new(
            ComponentId(21),
            tekes_ui_controls::composition::TextContent::new("●"),
        ),
        ComponentId(22),
        "Primary Host",
        Some(Content::new(
            ComponentId(23),
            StatusBadgeContent::decorative(StatusBadge::Succeeded, "Connected"),
        )),
    );
    custom_btn.set_contents(label);

    let add_btn = Button::new("+").with_accessible_name("Add provider");
    let rows = vec![
        settings_nav_header(
            ComponentId(10),
            ComponentId(11),
            "General",
            SettingsNavHeaderGap::First,
            1.0,
        ),
        settings_nav_item(ComponentId(12), ComponentId(13), custom_btn, 1.0),
        settings_nav_header_with_action(
            ComponentId(14),
            ComponentId(15),
            ComponentId(16),
            "Providers",
            ComponentId(17),
            add_btn,
            SettingsNavHeaderGap::Regular,
            1.0,
        ),
        settings_nav_group(
            ComponentId(30),
            ComponentId(31),
            ComponentId(32),
            ComponentId(33),
            "Advanced",
            ComponentId(34),
            vec![settings_nav_item(
                ComponentId(35),
                ComponentId(36),
                Button::new("Diagnostics"),
                1.0,
            )],
            false,
            1.0,
        ),
    ];
    replace_settings_items(&mut nav_host, ComponentId(3), rows).unwrap();

    let nav_vp = Rect::new(0.0, 0.0, 240.0, 600.0);
    nav_host
        .render(&mut Scene::new(), &mut renderer, nav_vp, nav_vp, palette)
        .unwrap();
    // Image/leading slot ID preserved inside button; header `+` sits flush right.
    assert!(nav_host.get(ComponentId(21)).is_some());
    assert!(nav_host.get(ComponentId(23)).is_some());
    let list_rect = nav_host.get(ComponentId(3)).unwrap().frame();
    let add_rect = nav_host.get(ComponentId(17)).unwrap().frame();
    assert!(
        (add_rect.max_x() - list_rect.max_x()).abs() < 1.0 && add_rect.max_x() <= nav_vp.max_x(),
        "add={add_rect:?} list={list_rect:?}"
    );
    let adv_sem = nav_host
        .semantics()
        .into_iter()
        .find(|n| n.id == ComponentId(32))
        .unwrap();
    assert_eq!(adv_sem.semantics.role, ContentRole::Button);
    assert_eq!(adv_sem.semantics.expanded, Some(false));

    // Confirming disclosure expands nested sidebar row.
    nav_host
        .get_mut(ComponentId(31))
        .unwrap()
        .component_mut::<DisclosureContent>()
        .unwrap()
        .set_expanded(true);
    nav_host
        .render(&mut Scene::new(), &mut renderer, nav_vp, nav_vp, palette)
        .unwrap();
    assert!(nav_host.get(ComponentId(36)).unwrap().frame().size.height >= 28.0);

    // 2. Detail header + responsive search + body slot.
    let header = SettingsHeader::new(ComponentId(100), ComponentId(101))
        .with_breadcrumb(
            ComponentId(102),
            Some(Content::new(
                ComponentId(103),
                tekes_ui_controls::composition::StackContent::horizontal(0.0, Vec::new()),
            )),
            ComponentId(104),
            Content::new(
                ComponentId(105),
                tekes_ui_controls::composition::TextContent::label("Settings"),
            ),
        )
        .with_search(ComponentId(106), ComponentId(107), "Search settings")
        .build();
    let body = settings_detail_body(ComponentId(200), ComponentId(201), ComponentId(202));
    let root = Content::new(
        ComponentId(99),
        tekes_ui_controls::composition::StackContent::vertical(0.0, vec![header, body]),
    );
    let mut hdr_host = ContentHost::with_actions(root).unwrap();

    // Wide (1100pt): search caps at 240pt flush right; narrow (420pt): shrinks within 136..=240.
    let mut text = MatrixText;
    hdr_host
        .render(
            &mut Scene::new(),
            &mut text,
            Rect::new(0.0, 0.0, 1100.0, 400.0),
            Rect::new(0.0, 0.0, 1100.0, 400.0),
            palette,
        )
        .unwrap();
    let search_wide = hdr_host.get(ComponentId(107)).unwrap().frame();
    assert!(
        search_wide.size.width <= 240.5 && search_wide.size.width >= 135.5,
        "wide search={search_wide:?}"
    );
    assert!((search_wide.max_x() - (1100.0 - 16.0)).abs() < 1.0);

    // Search retains focus & IME preedit across resize to narrow width (420pt).
    assert!(hdr_host.focus(Some(ComponentId(107)), true));
    hdr_host
        .event_with_text(
            &ContentEvent::Preedit {
                text: "模型".into(),
                selection: 0..2,
                clauses: std::iter::once(0..2).collect(),
                replacement: None,
            },
            &mut text,
        )
        .unwrap();
    hdr_host
        .render(
            &mut Scene::new(),
            &mut text,
            Rect::new(0.0, 0.0, 420.0, 400.0),
            Rect::new(0.0, 0.0, 420.0, 400.0),
            palette,
        )
        .unwrap();
    assert_eq!(hdr_host.focused(), Some(ComponentId(107)));
    assert!(hdr_host.is_composing());
    let search_narrow = hdr_host.get(ComponentId(107)).unwrap().frame();
    assert!(search_narrow.size.width <= 240.5 && search_narrow.max_x() <= 420.0 - 15.0);
    assert!(hdr_host.get(ComponentId(201)).is_some());
}

#[test]
fn conditional_row_preserves_group_edges_and_isolates_nested_groups() {
    let mut text = MatrixText;
    let palette = Palette::from(Theme::LIGHT);
    let edges = |host: &ContentHost, id: u64| {
        host.get(ComponentId(id))
            .unwrap()
            .component::<tekes_ui_controls::composition::GroupedFormRowContent>()
            .unwrap()
            .group_edges()
    };

    let row_first = settings_conditional_row(
        ComponentId(10),
        SettingsRow::new(
            ComponentId(11),
            ComponentId(12),
            "Name",
            settings_action(ComponentId(13), "Edit"),
        ),
        true,
    );
    let row_mid = settings_conditional_row(
        ComponentId(20),
        SettingsRow::new(
            ComponentId(21),
            ComponentId(22),
            "Middle option",
            settings_action(ComponentId(23), "Select"),
        ),
        true,
    );
    let row_last = settings_conditional_row(
        ComponentId(30),
        SettingsRow::new(
            ComponentId(31),
            ComponentId(32),
            "Credential",
            settings_action(ComponentId(33), "Set"),
        ),
        true,
    );
    let nested_group = settings_conditional_row(
        ComponentId(40),
        settings_group(
            ComponentId(41),
            vec![
                SettingsRow::new(
                    ComponentId(42),
                    ComponentId(43),
                    "Nested A",
                    settings_action(ComponentId(44), "A"),
                ),
                SettingsRow::new(
                    ComponentId(45),
                    ComponentId(46),
                    "Nested B",
                    settings_action(ComponentId(47), "B"),
                ),
            ],
        ),
        true,
    );
    let group = settings_group(
        ComponentId(1),
        vec![row_first, row_mid, row_last, nested_group],
    );
    let mut host = ContentHost::with_actions(group).unwrap();
    let vp = Rect::new(0.0, 0.0, 560.0, 600.0);

    // All three outer rows visible: top / middle (square!) / bottom; nested group untouched.
    assert_eq!(
        (edges(&host, 11), edges(&host, 21), edges(&host, 31)),
        ((true, false), (false, false), (false, true))
    );
    assert_eq!(
        (edges(&host, 42), edges(&host, 45)),
        ((true, false), (false, true))
    );

    // Hide middle row: collapses to 0pt height, neighbors stay top/bottom contiguous.
    set_settings_row_visible(&mut host, ComponentId(1), ComponentId(20), false).unwrap();
    host.render(&mut Scene::new(), &mut text, vp, vp, palette)
        .unwrap();
    assert_eq!(
        (edges(&host, 11), edges(&host, 31)),
        ((true, false), (false, true))
    );
    let first_r = host.get(ComponentId(11)).unwrap().frame();
    let mid_r = host.get(ComponentId(20)).unwrap().frame();
    let last_r = host.get(ComponentId(31)).unwrap().frame();
    assert!(mid_r.size.height.abs() < 0.5);
    assert!((last_r.min_y() - first_r.max_y()).abs() < 0.5);

    // Re-show middle row: restores square middle edges and height.
    set_settings_row_visible(&mut host, ComponentId(1), ComponentId(20), true).unwrap();
    host.render(&mut Scene::new(), &mut text, vp, vp, palette)
        .unwrap();
    assert_eq!(
        (edges(&host, 11), edges(&host, 21), edges(&host, 31)),
        ((true, false), (false, false), (false, true))
    );
    assert!(host.get(ComponentId(21)).unwrap().frame().size.height > 20.0);

    // Hide first and last rows: middle becomes standalone 4-rounded-corner card; nested group untouched.
    set_settings_row_visible(&mut host, ComponentId(1), ComponentId(10), false).unwrap();
    assert_eq!(
        (edges(&host, 21), edges(&host, 31)),
        ((true, false), (false, true))
    );
    set_settings_row_visible(&mut host, ComponentId(1), ComponentId(30), false).unwrap();
    assert_eq!(edges(&host, 21), (true, true));
    assert_eq!(
        (edges(&host, 42), edges(&host, 45)),
        ((true, false), (false, true))
    );
}

#[test]
fn optional_caption_protocol_and_server_directory_unchanged_changed_restored_and_narrow() {
    let mut text = MatrixText;
    let palette = Palette::from(Theme::LIGHT);
    let gap = StackContent::SECTION_HEADER_GAP;
    let caption_h = proposal::TextRole::UiCaption.style().line_height;

    let proto_row = SettingsRow::new(
        ComponentId(20),
        ComponentId(21),
        "Protocol",
        settings_items(
            ComponentId(22),
            vec![
                Content::new(
                    ComponentId(23),
                    SelectContent::new("Protocol", vec!["Responses".into(), "Messages".into()]),
                ),
                settings_optional_caption(ComponentId(24), ""),
            ],
        ),
    );
    let plain_select_row = SettingsRow::new(
        ComponentId(30),
        ComponentId(31),
        "Protocol",
        Content::new(
            ComponentId(32),
            SelectContent::new("Protocol", vec!["Responses".into(), "Messages".into()]),
        ),
    );
    let mut dir_field = TextFieldContent::new("", "");
    dir_field.set_placeholder(Some("Leave blank to use the default server".into()));
    let dir_row = SettingsRow::field_actions(
        ComponentId(40),
        ComponentId(41),
        "Tekes server directory",
        ComponentId(42),
        Content::new(ComponentId(43), dir_field),
        vec![settings_action(ComponentId(44), "Choose…")],
    );
    let dir_block = settings_items(
        ComponentId(39),
        vec![
            dir_row,
            settings_optional_caption(ComponentId(45), ""),
            settings_actions(
                ComponentId(46),
                vec![settings_primary_action(ComponentId(47), "Save")],
            ),
        ],
    );
    let section = SettingsSection::new(ComponentId(10), ComponentId(11))
        .with_heading(ComponentId(12), "API & routing")
        .with_row(proto_row)
        .with_row(plain_select_row)
        .with_block(dir_block)
        .build();
    let page = SettingsPage::new(ComponentId(1), ComponentId(2), ComponentId(3))
        .with_max_width_id(ComponentId(4))
        .with_block(section)
        .build()
        .unwrap();
    let mut host = ContentHost::with_actions(page).unwrap();

    // Real TextContent with stable mount identity.
    let proto_mount = host.get(ComponentId(24)).unwrap().mount_identity();
    let dir_mount = host.get(ComponentId(45)).unwrap().mount_identity();
    assert!(
        host.get(ComponentId(24))
            .unwrap()
            .component::<TextContent>()
            .is_some()
    );
    assert!(
        host.get(ComponentId(45))
            .unwrap()
            .component::<TextContent>()
            .is_some()
    );

    let wide = Rect::new(0.0, 0.0, 1100.0, 1600.0);
    for blank in ["", "  \t\n"] {
        host.get_mut(ComponentId(24))
            .unwrap()
            .component_mut::<TextContent>()
            .unwrap()
            .set_text(blank);
        host.get_mut(ComponentId(45))
            .unwrap()
            .component_mut::<TextContent>()
            .unwrap()
            .set_text(blank);
        host.render(&mut Scene::new(), &mut text, wide, wide, palette)
            .unwrap();
        let proto_f = host.get(ComponentId(20)).unwrap().frame();
        let plain_f = host.get(ComponentId(30)).unwrap().frame();
        let proto_label = host.get(ComponentId(21)).unwrap().frame();
        let proto_sel = host.get(ComponentId(23)).unwrap().frame();
        assert!(
            (proto_f.size.height - plain_f.size.height).abs() < 0.01,
            "blank={blank:?} proto={proto_f:?} plain={plain_f:?}"
        );
        assert!((proto_label.center().y - proto_sel.center().y).abs() < 0.5);
        assert!(host.get(ComponentId(24)).unwrap().frame().is_empty());

        let dir_row_f = host.get(ComponentId(40)).unwrap().frame();
        let dir_note_f = host.get(ComponentId(45)).unwrap().frame();
        let dir_actions_f = host.get(ComponentId(46)).unwrap().frame();
        assert!(dir_note_f.is_empty());
        assert!(
            (dir_actions_f.min_y() - dir_row_f.max_y() - gap).abs() < 0.5,
            "blank={blank:?} gap={} expected={gap}",
            dir_actions_f.min_y() - dir_row_f.max_y()
        );
        let sem = host.semantics();
        assert!(!sem.iter().any(|n| n.id == ComponentId(24)));
        assert!(!sem.iter().any(|n| n.id == ComponentId(45)));
    }

    // Dynamic update with long EN and ZH wrapping text at wide and narrow widths.
    let messages = [
        "Protocol will switch to Anthropic Messages. Custom model profiles stay unchanged; Discard reverts this draft.",
        "协议将切换为 Anthropic Messages，自定义模型配置保持不变；放弃更改会恢复当前草稿内容，且不会自动合并或覆盖其他独立连接。",
    ];
    for msg in messages {
        host.get_mut(ComponentId(24))
            .unwrap()
            .component_mut::<TextContent>()
            .unwrap()
            .set_text(msg);
        host.get_mut(ComponentId(45))
            .unwrap()
            .component_mut::<TextContent>()
            .unwrap()
            .set_text(msg);
        for width in [1100.0, 340.0, 280.0] {
            let vp = Rect::new(0.0, 0.0, width, 2400.0);
            host.render(&mut Scene::new(), &mut text, vp, vp, palette)
                .unwrap();
            let sections_f = host.get(ComponentId(3)).unwrap().frame();
            let proto_f = host.get(ComponentId(20)).unwrap().frame();
            let plain_f = host.get(ComponentId(30)).unwrap().frame();
            let proto_label = host.get(ComponentId(21)).unwrap().frame();
            let proto_sel = host.get(ComponentId(23)).unwrap().frame();
            let proto_note = host.get(ComponentId(24)).unwrap().frame();
            assert!(proto_f.size.height > plain_f.size.height + caption_h);
            assert!(proto_note.size.height >= caption_h * 2.0 - 0.01);
            assert!(
                proto_note.min_x() >= sections_f.min_x() - 0.5
                    && proto_note.max_x() <= sections_f.max_x() + 0.5
            );
            assert!(
                proto_sel
                    .intersection(&proto_note)
                    .is_none_or(|r| r.is_empty())
            );
            assert!(
                proto_label
                    .intersection(&proto_note)
                    .is_none_or(|r| r.is_empty())
            );
            if !host
                .get(ComponentId(20))
                .unwrap()
                .component::<tekes_ui_controls::composition::GroupedFormRowContent>()
                .unwrap()
                .is_stacked()
            {
                assert!((proto_label.center().y - proto_sel.center().y).abs() < 0.5);
            }

            let dir_row_f = host.get(ComponentId(40)).unwrap().frame();
            let dir_note_f = host.get(ComponentId(45)).unwrap().frame();
            let dir_actions_f = host.get(ComponentId(46)).unwrap().frame();
            assert!(dir_note_f.size.height >= caption_h * 2.0 - 0.01);
            assert!((dir_note_f.min_y() - dir_row_f.max_y() - gap).abs() < 0.5);
            assert!((dir_actions_f.min_y() - dir_note_f.max_y() - gap).abs() < 0.5);
            assert!(
                dir_note_f.min_x() >= sections_f.min_x() - 0.5
                    && dir_note_f.max_x() <= sections_f.max_x() + 0.5
            );
            let sem = host.semantics();
            assert!(sem.iter().any(|n| n.id == ComponentId(24)));
            assert!(sem.iter().any(|n| n.id == ComponentId(45)));
        }
    }

    // Restore back to empty: exact parity and stable mount identity.
    host.get_mut(ComponentId(24))
        .unwrap()
        .component_mut::<TextContent>()
        .unwrap()
        .set_text("");
    host.get_mut(ComponentId(45))
        .unwrap()
        .component_mut::<TextContent>()
        .unwrap()
        .set_text("");
    host.render(&mut Scene::new(), &mut text, wide, wide, palette)
        .unwrap();
    assert_eq!(
        host.get(ComponentId(24)).unwrap().mount_identity(),
        proto_mount
    );
    assert_eq!(
        host.get(ComponentId(45)).unwrap().mount_identity(),
        dir_mount
    );
    assert!(
        (host.get(ComponentId(20)).unwrap().frame().size.height
            - host.get(ComponentId(30)).unwrap().frame().size.height)
            .abs()
            < 0.01
    );
    assert!(
        (host.get(ComponentId(46)).unwrap().frame().min_y()
            - host.get(ComponentId(40)).unwrap().frame().max_y()
            - gap)
            .abs()
            < 0.5
    );
    let sem = host.semantics();
    assert!(!sem.iter().any(|n| n.id == ComponentId(24)));
    assert!(!sem.iter().any(|n| n.id == ComponentId(45)));
}

#[test]
fn all_settings_optional_descriptions_collapse_when_blank_and_preserve_nonempty_and_placeholders() {
    let mut text = MatrixText;
    let palette = Palette::from(Theme::LIGHT);
    let gap = StackContent::SECTION_HEADER_GAP;
    let caption_h = proposal::TextRole::UiCaption.style().line_height;

    let described = SettingsRow::described(
        ComponentId(20),
        ComponentId(21),
        ComponentId(22),
        "Endpoint",
        ComponentId(23),
        "",
        settings_action(ComponentId(24), "Edit"),
    );
    let plain_row = SettingsRow::new(
        ComponentId(30),
        ComponentId(31),
        "Endpoint",
        settings_action(ComponentId(32), "Edit"),
    );
    let note_row = SettingsRow::note(ComponentId(35), ComponentId(36), "Note body");
    let section = SettingsSection::new(ComponentId(10), ComponentId(11))
        .with_heading(ComponentId(12), "General")
        .with_description(ComponentId(13), "   ")
        .with_row(described)
        .with_row(plain_row)
        .with_row(note_row)
        .with_footer(ComponentId(14), "")
        .with_actions(
            ComponentId(15),
            vec![settings_action(ComponentId(16), "Save")],
        )
        .build();

    let summary = SettingsSummary::new(ComponentId(40), ComponentId(41), "Tekes")
        .with_detail(ComponentId(42), "")
        .with_detail(ComponentId(43), "Line 1")
        .with_detail(ComponentId(44), "  \t ")
        .build();

    let empty_state = SettingsEmptyState::new(ComponentId(50), ComponentId(51), "   ")
        .with_title(ComponentId(52), "Nothing here")
        .with_actions(
            ComponentId(53),
            vec![settings_action(ComponentId(54), "Add")],
        )
        .build();

    let mut placeholder_field = TextFieldContent::new("API Base URL", "");
    placeholder_field.set_placeholder(Some("https://api.example.com".into()));
    let ordinary_empty = Content::new(ComponentId(61), TextContent::caption(""));
    let protected_multiline = settings_optional_caption(
        ComponentId(62),
        "This non-empty multiline description must keep its full wrapped height without truncation.",
    );

    let root = StackContent::panel_sections(
        ComponentId(1),
        vec![
            section,
            summary,
            empty_state,
            Content::new(ComponentId(60), placeholder_field),
            ordinary_empty,
            protected_multiline,
        ],
    );
    let mut host = ContentHost::with_actions(root).unwrap();
    let vp = Rect::new(0.0, 0.0, 320.0, 2400.0);
    host.render(&mut Scene::new(), &mut text, vp, vp, palette)
        .unwrap();

    // 1. Section description & footer collapse cleanly with no phantom gaps.
    let heading_f = host.get(ComponentId(12)).unwrap().frame();
    let rows_f = host.get(ComponentId(11)).unwrap().frame();
    let actions_f = host.get(ComponentId(15)).unwrap().frame();
    assert!((rows_f.min_y() - heading_f.max_y() - gap).abs() < 0.5);
    assert!((actions_f.min_y() - rows_f.max_y() - gap).abs() < 0.5);
    assert!(host.get(ComponentId(13)).unwrap().frame().is_empty());
    assert!(host.get(ComponentId(14)).unwrap().frame().is_empty());

    // 2. SettingsRow::described matches SettingsRow::new when description is blank.
    assert!(
        (host.get(ComponentId(20)).unwrap().frame().size.height
            - host.get(ComponentId(30)).unwrap().frame().size.height)
            .abs()
            < 0.01
    );
    assert!(host.get(ComponentId(23)).unwrap().frame().is_empty());

    // 3. SettingsSummary blank details collapse at first and last positions around non-empty line.
    let title_f = host.get(ComponentId(41)).unwrap().frame();
    let mid_f = host.get(ComponentId(43)).unwrap().frame();
    assert!(
        (mid_f.min_y() - title_f.max_y() - tekes_ui_tokens::Spacing::Micro.value()).abs() < 0.5
    );
    assert!(host.get(ComponentId(42)).unwrap().frame().is_empty());
    assert!(host.get(ComponentId(44)).unwrap().frame().is_empty());

    // 4. SettingsEmptyState blank message collapses without phantom gap before actions.
    let es_title = host.get(ComponentId(52)).unwrap().frame();
    let es_actions = host.get(ComponentId(53)).unwrap().frame();
    assert!(
        (es_actions.min_y() - es_title.max_y() - tekes_ui_tokens::Spacing::Tight.value()).abs()
            < 0.5
    );
    assert!(host.get(ComponentId(51)).unwrap().frame().is_empty());

    // 5. Internal empty value slot in SettingsRow::note emits no empty StaticText AX ghost.
    let sem = host.semantics();
    let note_internal_id = ComponentId(36_u64.wrapping_add(0x3000_0000_0000_0000));
    assert!(!sem.iter().any(|n| n.id == note_internal_id));
    for hidden_id in [13, 14, 23, 42, 44, 51] {
        assert!(!sem.iter().any(|n| n.id == ComponentId(hidden_id)));
    }

    // 6. Placeholder field, ordinary empty TextContent, and non-empty multiline remain protected.
    let ph_f = host.get(ComponentId(60)).unwrap().frame();
    assert!(
        ph_f.size.height >= 32.0,
        "placeholder field shrank: {ph_f:?}"
    );
    assert_eq!(
        host.get(ComponentId(60))
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .semantics()
            .name,
        "API Base URL"
    );
    let ord_f = host.get(ComponentId(61)).unwrap().frame();
    assert!(
        (ord_f.size.height - caption_h).abs() < 0.01,
        "ordinary TextContent::caption(\"\") semantics must stay unchanged: {ord_f:?}"
    );
    assert!(sem.iter().any(|n| n.id == ComponentId(61)));
    let multi_f = host.get(ComponentId(62)).unwrap().frame();
    assert!(
        multi_f.size.height >= caption_h * 2.0 - 0.01,
        "non-empty multiline optional caption must not squash: {multi_f:?}"
    );
    assert!(sem.iter().any(|n| n.id == ComponentId(62)));

    // 7. Dynamically populate and restore optional description/footer/detail/empty state.
    let long = "Dynamic description line that wraps onto multiple lines inside a narrow pane.";
    for id in [13, 14, 23, 42, 44, 51] {
        host.get_mut(ComponentId(id))
            .unwrap()
            .component_mut::<TextContent>()
            .unwrap()
            .set_text(long);
    }
    host.render(&mut Scene::new(), &mut text, vp, vp, palette)
        .unwrap();
    let sem_after = host.semantics();
    for id in [13, 14, 23, 42, 44, 51] {
        assert!(
            host.get(ComponentId(id)).unwrap().frame().size.height >= caption_h * 2.0 - 0.01,
            "id={id} failed to expand"
        );
        assert!(sem_after.iter().any(|n| n.id == ComponentId(id)));
    }
    for id in [13, 14, 23, 42, 44, 51] {
        host.get_mut(ComponentId(id))
            .unwrap()
            .component_mut::<TextContent>()
            .unwrap()
            .set_text("");
    }
    host.render(&mut Scene::new(), &mut text, vp, vp, palette)
        .unwrap();
    let sem_restored = host.semantics();
    for id in [13, 14, 23, 42, 44, 51] {
        assert!(host.get(ComponentId(id)).unwrap().frame().is_empty());
        assert!(!sem_restored.iter().any(|n| n.id == ComponentId(id)));
    }
}

#[test]
fn settings_flow_row_action_survives_redraw_frames_and_cancels_on_hide() {
    let mut text = MatrixText;
    let palette = Palette::from(Theme::LIGHT);
    let vp = Rect::new(0.0, 0.0, 760.0, 500.0);

    let row = SettingsRow::new(
        ComponentId(20),
        ComponentId(21),
        "Dedicated key",
        settings_actions(
            ComponentId(25),
            vec![
                settings_optional_caption(ComponentId(26), ""),
                settings_action(ComponentId(30), "Set dedicated key"),
            ],
        ),
    );
    let section = SettingsSection::new(ComponentId(10), ComponentId(11))
        .with_row(settings_conditional_row(ComponentId(22), row, true))
        .build();
    let page = SettingsPage::new(ComponentId(1), ComponentId(2), ComponentId(3))
        .with_max_width_id(ComponentId(4))
        .with_block(section)
        .build()
        .unwrap();
    let mut host = ContentHost::with_actions(page).unwrap();

    host.render(&mut Scene::new(), &mut text, vp, vp, palette)
        .unwrap();
    assert!(host.get(ComponentId(26)).unwrap().frame().is_empty());
    let center = host.get(ComponentId(30)).unwrap().frame().center();

    host.event(&ContentEvent::PointerMove(center));
    host.render(&mut Scene::new(), &mut text, vp, vp, palette)
        .unwrap();
    let down = host.event(&ContentEvent::PointerDown(center));
    assert!(down.consumed && down.capture_pointer);
    for _ in 0..2 {
        host.render(&mut Scene::new(), &mut text, vp, vp, palette)
            .unwrap();
        let btn = host
            .get(ComponentId(30))
            .unwrap()
            .component::<Button>()
            .unwrap();
        assert!(btn.is_pressed());
        assert!(btn.is_hovered());
        assert!(btn.is_focused());
        assert_eq!(
            host.pointer_capture().map(|(id, _)| id),
            Some(ComponentId(30))
        );
        assert!(host.get(ComponentId(26)).unwrap().frame().is_empty());
    }
    assert!(host.event(&ContentEvent::PointerUp(center)).activated);
    assert_eq!(
        host.get(ComponentId(30))
            .unwrap()
            .component::<Button>()
            .unwrap()
            .activations(),
        1
    );

    // Genuinely hiding the ConditionalRowContent cancels active press and capture.
    host.event(&ContentEvent::PointerDown(center));
    assert_eq!(
        host.pointer_capture().map(|(id, _)| id),
        Some(ComponentId(30))
    );
    set_settings_row_visible(&mut host, ComponentId(11), ComponentId(22), false).unwrap();
    host.render(&mut Scene::new(), &mut text, vp, vp, palette)
        .unwrap();
    assert!(host.pointer_capture().is_none());
    let btn = host
        .get(ComponentId(30))
        .unwrap()
        .component::<Button>()
        .unwrap();
    assert!(!btn.is_pressed());
    assert!(!btn.is_focused());
    assert!(host.get(ComponentId(30)).unwrap().frame().is_empty());
    assert!(!host.event(&ContentEvent::PointerUp(center)).activated);
    assert_eq!(
        host.get(ComponentId(30))
            .unwrap()
            .component::<Button>()
            .unwrap()
            .activations(),
        1
    );
}
