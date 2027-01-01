//! Standalone consumer using only `tekes_ui_settings` declarative builders on
//! an ordinary `ContentHost` (zero custom spacing, direction, alignment, surface,
//! button variant, or Stack assembly). Validates layout bounds across reachable &
//! stress widths in both English and Chinese without launching a GUI window.
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer,
    composition::{
        ComponentId, Content, ContentHost, ContentRole, IconImage, IconRenderError, MenuContent,
        SelectContent, StackContent, StatusBadgeContent, TextContent, TextFieldContent,
        WithIconRenderer,
    },
    extended::{NoticeTone, StatusBadge},
    layout_view::IconRenderer,
};
use tekes_ui_scene::{ImageId, Rect, Scene, Size};
use tekes_ui_settings::{
    SettingsPage, SettingsRow, SettingsSection, SettingsSummary, settings_action, settings_actions,
    settings_destructive_action, settings_disclosure, settings_inline_switch, settings_items,
    settings_nav_disclosure, settings_notice, settings_optional_caption, settings_primary_action,
    settings_radio,
};
use tekes_ui_tokens::{Palette, Rgba, Theme, proposal};

struct HeadlessText;

impl ButtonTextRenderer for HeadlessText {
    fn text_surface_host(&mut self) -> Option<&mut dyn tekes_ui_controls::TextSurfaceHost> {
        Some(self)
    }
    fn measure(&mut self, value: &str, role: proposal::TextRole, width: f32) -> Size {
        let char_w = role.style().size * 0.55;
        let natural = value
            .chars()
            .map(|c| if c.is_ascii() { char_w } else { char_w * 1.8 })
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

impl tekes_ui_controls::TextSurfaceTextRenderer for HeadlessText {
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

impl tekes_ui_controls::TextSurfaceHost for HeadlessText {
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

fn build_demo_page(zh: bool) -> (Content, Vec<ComponentId>) {
    let t = |en: &'static str, cn: &'static str| if zh { cn } else { en };
    let mut ids = Vec::new();
    let track = |ids: &mut Vec<ComponentId>, id: u64, content: Content| {
        ids.push(ComponentId(id));
        content
    };

    let guard_title = t("Unsaved changes", "未保存的更改");
    let b101 = track(
        &mut ids,
        101,
        settings_primary_action(ComponentId(101), t("Save changes", "保存更改")),
    );
    let b102 = track(
        &mut ids,
        102,
        settings_action(ComponentId(102), t("Discard draft", "放弃草稿")),
    );
    let guard = Content::new(
        ComponentId(100),
        settings_notice(
            ComponentId(100),
            guard_title,
            NoticeTone::Warning,
            t(
                "You have unsaved changes in this provider profile.",
                "当前提供方配置有未保存的更改。",
            ),
            vec![b101, b102],
        )
        .expect("valid notice")
        .with_title(Some(guard_title.into()))
        .with_detail(Some(
            t(
                "Saving updates this connection only.",
                "保存仅更新当前连接。",
            )
            .into(),
        ))
        .with_dismiss(ComponentId(103), t("Dismiss", "关闭")),
    );
    ids.push(ComponentId(103));

    let instance_sw = settings_inline_switch(ComponentId(201), t("Enabled", "启用"), true);
    ids.push(ComponentId(201));
    let b204 = track(
        &mut ids,
        204,
        settings_action(ComponentId(204), t("Default", "默认")),
    );
    let b205 = track(
        &mut ids,
        205,
        settings_action(ComponentId(205), t("Restart connection", "重新连接服务")),
    );
    let instance_row = SettingsRow::toggle_actions(
        ComponentId(200),
        ComponentId(202),
        t("Tekes Local", "Tekes 本地"),
        ComponentId(203),
        instance_sw,
        vec![b204, b205],
    );
    let b213 = track(
        &mut ids,
        213,
        settings_destructive_action(ComponentId(213), t("Delete", "删除")),
    );
    let delete_row = SettingsRow::actions(
        ComponentId(210),
        ComponentId(211),
        t("Remove instance", "移除实例"),
        ComponentId(212),
        vec![b213],
    );
    let status_row = SettingsRow::new(
        ComponentId(220),
        ComponentId(221),
        t("Connection", "连接状态"),
        Content::new(
            ComponentId(222),
            StatusBadgeContent::new(StatusBadge::Succeeded, t("Connected", "已连接")).unwrap(),
        ),
    );
    let instances_section = SettingsSection::new(ComponentId(250), ComponentId(251))
        .with_heading(ComponentId(252), t("Instances", "实例"))
        .with_row(status_row)
        .with_row(instance_row)
        .with_row(delete_row)
        .build();

    let exe_field = Content::new(
        ComponentId(301),
        TextFieldContent::new("", "/opt/homebrew/bin/pi"),
    );
    ids.push(ComponentId(301));
    let b304 = track(
        &mut ids,
        304,
        settings_action(ComponentId(304), t("Choose directory…", "选择目录…")),
    );
    let b305 = track(
        &mut ids,
        305,
        settings_action(ComponentId(305), t("Revert path", "还原路径")),
    );
    let path_row = SettingsRow::field_actions(
        ComponentId(300),
        ComponentId(302),
        t("Executable path", "可执行文件路径"),
        ComponentId(303),
        exe_field,
        vec![b304, b305],
    );
    let b315 = track(
        &mut ids,
        315,
        settings_action(ComponentId(315), t("Find and check Pi", "查找并检查 Pi")),
    );
    let b316 = track(
        &mut ids,
        316,
        settings_action(
            ComponentId(316),
            t("Install or verify 0.6.1", "安装或验证 0.6.1"),
        ),
    );
    let b317 = track(
        &mut ids,
        317,
        settings_action(ComponentId(317), t("Fill path", "填入路径")),
    );
    let setup_row = SettingsRow::described(
        ComponentId(310),
        ComponentId(311),
        ComponentId(312),
        t("Managed Pi Setup", "Pi 安装与检测"),
        ComponentId(313),
        t(
            "Use a local Pi or verify managed runtime.",
            "使用本机 Pi 或验证托管运行环境。",
        ),
        settings_actions(ComponentId(314), vec![b315, b316, b317]),
    );
    let target_label = t("Target", "目标");
    let target_radio = settings_radio(
        ComponentId(321),
        target_label,
        vec![
            t("Pi Local", "Pi 本地").into(),
            t("Pi Work", "Pi 工作").into(),
        ],
        Some(0),
    );
    ids.push(ComponentId(321));
    let target_row = SettingsRow::new(
        ComponentId(320),
        ComponentId(322),
        target_label,
        target_radio,
    );
    let protocol = Content::new(
        ComponentId(331),
        MenuContent::new(
            t("Anthropic Messages", "Anthropic Messages"),
            vec![
                "OpenAI Responses".into(),
                "Chat Completions".into(),
                "Anthropic Messages".into(),
            ],
        ),
    );
    ids.push(ComponentId(331));
    let protocol_row = SettingsRow::new(
        ComponentId(330),
        ComponentId(332),
        t("Message protocol", "消息协议"),
        protocol,
    );

    let runtime_section = SettingsSection::new(ComponentId(350), ComponentId(351))
        .with_heading(ComponentId(352), t("Runtime", "运行环境"))
        .with_row(path_row)
        .with_row(setup_row)
        .with_row(target_row)
        .with_row(protocol_row)
        .build();

    let more_inner = SettingsSection::new(ComponentId(410), ComponentId(411))
        .with_row(SettingsRow::note(
            ComponentId(412),
            ComponentId(413),
            t(
                "Extra diagnostics stay collapsed until requested.",
                "附加诊断默认折叠。",
            ),
        ))
        .build();
    let more = settings_disclosure(
        ComponentId(400),
        ComponentId(401),
        ComponentId(402),
        t("More options", "更多选项"),
        more_inner,
        true,
    );
    ids.push(ComponentId(401));

    let nav_adv = settings_nav_disclosure(
        ComponentId(420),
        ComponentId(421),
        ComponentId(422),
        t("Advanced", "高级"),
        Content::new(
            ComponentId(423),
            tekes_ui_controls::composition::TextContent::caption(t(
                "Routers · Pi · MCP",
                "路由器 · Pi · MCP",
            )),
        ),
        false,
    );
    ids.push(ComponentId(421));

    // Optional captions & descriptions section (IDs 500..=599).
    let proto_select = Content::new(
        ComponentId(503),
        SelectContent::new(
            t("Protocol", "协议"),
            vec!["OpenAI Responses".into(), "Anthropic Messages".into()],
        ),
    );
    ids.push(ComponentId(503));
    let proto_with_hint = SettingsRow::new(
        ComponentId(500),
        ComponentId(501),
        t("Protocol", "协议"),
        settings_items(
            ComponentId(502),
            vec![
                proto_select,
                settings_optional_caption(ComponentId(504), ""),
            ],
        ),
    );
    let plain_select = Content::new(
        ComponentId(512),
        SelectContent::new(
            t("Protocol", "协议"),
            vec!["OpenAI Responses".into(), "Anthropic Messages".into()],
        ),
    );
    ids.push(ComponentId(512));
    let proto_plain = SettingsRow::new(
        ComponentId(510),
        ComponentId(511),
        t("Protocol", "协议"),
        plain_select,
    );
    let described_blank = SettingsRow::described(
        ComponentId(520),
        ComponentId(521),
        ComponentId(522),
        t("Connection mode", "连接模式"),
        ComponentId(523),
        "",
        track(
            &mut ids,
            524,
            settings_action(ComponentId(524), t("Inspect", "查看")),
        ),
    );
    let mut dir_input = TextFieldContent::new("", "");
    dir_input.set_placeholder(Some(
        t("Leave blank to use the default server", "留空使用默认服务").into(),
    ));
    ids.push(ComponentId(533));
    let dir_field_row = SettingsRow::field_actions(
        ComponentId(530),
        ComponentId(531),
        t("Server directory", "服务目录"),
        ComponentId(532),
        Content::new(ComponentId(533), dir_input),
        vec![track(
            &mut ids,
            534,
            settings_action(ComponentId(534), t("Choose…", "选择…")),
        )],
    );
    let dir_save_btn = track(
        &mut ids,
        537,
        settings_primary_action(ComponentId(537), t("Save", "保存")),
    );
    let dir_block = settings_items(
        ComponentId(529),
        vec![
            dir_field_row,
            settings_optional_caption(ComponentId(535), ""),
            settings_actions(ComponentId(536), vec![dir_save_btn]),
        ],
    );
    let summary_block = SettingsSummary::new(
        ComponentId(540),
        ComponentId(541),
        t("Active connection", "当前连接"),
    )
    .with_detail(ComponentId(542), "")
    .with_detail(
        ComponentId(543),
        t("Direct · Shared key", "直连 · 共享密钥"),
    )
    .build();
    let optional_section = SettingsSection::new(ComponentId(550), ComponentId(551))
        .with_heading(ComponentId(552), t("Optional hints", "可选提示"))
        .with_description(ComponentId(553), "")
        .with_row(proto_with_hint)
        .with_row(proto_plain)
        .with_row(described_blank)
        .with_block(dir_block)
        .with_block(summary_block)
        .with_footer(ComponentId(554), "")
        .build();

    let page = SettingsPage::new(ComponentId(1), ComponentId(2), ComponentId(3))
        .with_max_width_id(ComponentId(4))
        .with_notice(guard)
        .with_block(instances_section)
        .with_block(runtime_section)
        .with_block(more)
        .with_block(nav_adv)
        .with_block(optional_section)
        .build()
        .expect("SettingsPage builds");
    (page, ids)
}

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

fn main() {
    let mut text = HeadlessText;
    let mut icons = StubIcons(0);
    let mut renderer = WithIconRenderer::new(&mut text, &mut icons);
    let palette = Palette::from(Theme::LIGHT);
    let optional_ids = [
        ComponentId(504),
        ComponentId(523),
        ComponentId(535),
        ComponentId(542),
        ComponentId(553),
        ComponentId(554),
    ];
    let gap = StackContent::SECTION_HEADER_GAP;
    for (lang, zh) in [("EN", false), ("ZH", true)] {
        let (page, ids) = build_demo_page(zh);
        let mut host = ContentHost::with_actions(page).expect("mount ContentHost");
        let long_hint = if zh {
            "更改协议仅影响当前选中连接，其他自定义配置保持不变；此说明在窄屏与宽屏下都会自然换行，清空说明后应完全恢复默认行高、垂直居中与标准间距。"
        } else {
            "Protocol changes apply only to the selected connection while preserving every custom profile; clearing this optional note restores default row height, centering, and spacing."
        };
        for width in [1100.0, 770.0, 640.0, 496.0, 380.0, 340.0] {
            let viewport = Rect::new(0.0, 0.0, width, 3200.0);
            // Unchanged ("" and whitespace-only).
            for blank in ["", "   "] {
                for id in optional_ids {
                    host.get_mut(id)
                        .expect("optional caption mounted")
                        .component_mut::<TextContent>()
                        .expect("real TextContent")
                        .set_text(blank);
                }
                host.render(
                    &mut Scene::new(),
                    &mut renderer,
                    viewport,
                    viewport,
                    palette,
                )
                .expect("render unchanged settings page");
                let sections = host.get(ComponentId(3)).expect("sections frame").frame();
                for id in &ids {
                    let rect = host.get(*id).expect("control mounted").frame();
                    assert!(
                        rect.min_x() >= sections.min_x() - 0.5
                            && rect.max_x() <= sections.max_x() + 0.5,
                        "{lang} width={width} id={id:?} rect={rect:?} escaped sections={sections:?}"
                    );
                }
                let proto_h = host
                    .get(ComponentId(500))
                    .expect("proto row")
                    .frame()
                    .size
                    .height;
                let plain_h = host
                    .get(ComponentId(510))
                    .expect("plain row")
                    .frame()
                    .size
                    .height;
                assert!(
                    (proto_h - plain_h).abs() < 0.01,
                    "{lang} width={width} blank={blank:?} proto_h={proto_h} != plain_h={plain_h}"
                );
                let proto_label = host.get(ComponentId(501)).expect("proto label").frame();
                let proto_sel = host.get(ComponentId(503)).expect("proto select").frame();
                assert!((proto_label.center().y - proto_sel.center().y).abs() < 0.5);
                let dir_row_f = host.get(ComponentId(530)).expect("dir row").frame();
                let dir_actions_f = host.get(ComponentId(536)).expect("dir actions").frame();
                assert!(
                    (dir_actions_f.min_y() - dir_row_f.max_y() - gap).abs() < 0.5,
                    "{lang} width={width} blank={blank:?} unexpected dir gap={}",
                    dir_actions_f.min_y() - dir_row_f.max_y()
                );
                let sem = host.semantics();
                assert!(
                    !sem.iter().any(|n| n.semantics.role == ContentRole::Text
                        && n.semantics.name.trim().is_empty()),
                    "{lang} width={width} blank={blank:?} emitted empty StaticText AX ghost"
                );
            }
            // Modified (long EN/ZH wrapping text).
            for id in optional_ids {
                host.get_mut(id)
                    .expect("optional caption mounted")
                    .component_mut::<TextContent>()
                    .expect("real TextContent")
                    .set_text(long_hint);
            }
            host.render(
                &mut Scene::new(),
                &mut renderer,
                viewport,
                viewport,
                palette,
            )
            .expect("render modified settings page");
            let sections = host.get(ComponentId(3)).expect("sections frame").frame();
            let sem_mod = host.semantics();
            for id in optional_ids {
                let rect = host.get(id).expect("optional caption mounted").frame();
                assert!(
                    rect.size.height
                        >= proposal::TextRole::UiCaption.style().line_height * 2.0 - 0.01,
                    "{lang} width={width} id={id:?} did not wrap: {rect:?}"
                );
                assert!(
                    rect.min_x() >= sections.min_x() - 0.5
                        && rect.max_x() <= sections.max_x() + 0.5,
                    "{lang} width={width} id={id:?} rect={rect:?} escaped sections={sections:?}"
                );
                assert!(sem_mod.iter().any(|n| n.id == id));
            }
            // Restored ("").
            for id in optional_ids {
                host.get_mut(id)
                    .expect("optional caption mounted")
                    .component_mut::<TextContent>()
                    .expect("real TextContent")
                    .set_text("");
            }
            host.render(
                &mut Scene::new(),
                &mut renderer,
                viewport,
                viewport,
                palette,
            )
            .expect("render restored settings page");
            let proto_h = host
                .get(ComponentId(500))
                .expect("proto row")
                .frame()
                .size
                .height;
            let plain_h = host
                .get(ComponentId(510))
                .expect("plain row")
                .frame()
                .size
                .height;
            assert!((proto_h - plain_h).abs() < 0.01);
            let dir_row_f = host.get(ComponentId(530)).expect("dir row").frame();
            let dir_actions_f = host.get(ComponentId(536)).expect("dir actions").frame();
            assert!((dir_actions_f.min_y() - dir_row_f.max_y() - gap).abs() < 0.5);
            let sem_restored = host.semantics();
            for id in optional_ids {
                assert!(host.get(id).expect("mounted").frame().is_empty());
                assert!(!sem_restored.iter().any(|n| n.id == id));
            }
        }
    }
    println!(
        "declarative_settings_consumer: PASS (EN/ZH x 6 widths, optional captions unchanged/modified/restored, zero overflows)"
    );
}
