use super::*;
use crate::gallery::text::TextEngine;
use tekes_ui_controls::composition::ContentRole;
use tekes_ui_dynamic::NodeKey;
use tekes_ui_scene::{Point, Rect, Scene};
use tekes_ui_tokens::Theme;

fn node(ui: &AppHostA2ui, key: &str) -> ComponentId {
    ui.assembly
        .runtime
        .node_component_id(&ui.session, SURFACE_ID, &NodeKey::from(key))
        .unwrap_or_else(|| panic!("missing {key} in case {}", ui.active_case))
}

fn click(ui: &mut AppHostA2ui, rect: Rect) {
    let point = Point::new(
        rect.min_x() + rect.size.width.min(24.) / 2.,
        rect.min_y() + rect.size.height / 2.,
    );
    ui.before_host_visit();
    ui.event(&ContentEvent::PointerDown(point));
    ui.event(&ContentEvent::PointerUp(point));
    ui.after_host_visit();
    assert!(
        ui.outbound_log()
            .iter()
            .all(|line| !line.contains("\"error\":")),
        "{:?}",
        ui.outbound_log()
    );
}

fn select(ui: &mut AppHostA2ui, index: usize) {
    let table = node(ui, "case_table");
    let row = ui
        .semantics()
        .into_iter()
        .find(|n| n.id == table)
        .unwrap()
        .parts
        .into_iter()
        .find(|p| p.semantics.role == ContentRole::TableRow { index })
        .unwrap();
    click(ui, row.frame);
    assert_eq!(ui.active_case, index);
}

fn frame(ui: &AppHostA2ui, key: &str) -> Rect {
    let id = node(ui, key);
    ui.semantics()
        .into_iter()
        .find(|n| n.id == id)
        .unwrap()
        .frame
}

fn contains(ui: &AppHostA2ui, text: &str) -> bool {
    ui.semantics()
        .iter()
        .any(|n| n.semantics.name.contains(text))
}

#[test]
fn gallery_a2ui_table_drives_live_cases_and_preserves_edits() {
    let mut ui = AppHostA2ui::new().unwrap();
    let mut text = TextEngine::new();
    let bounds = Rect::new(0., 0., 600., 750.);
    let mut render = |ui: &mut AppHostA2ui| {
        ui.render(
            &mut Scene::new(),
            &mut text,
            bounds,
            bounds,
            Theme::LIGHT.into(),
        )
        .unwrap();
    };
    render(&mut ui);
    macro_rules! row {
        ($idx:expr) => {{
            select(&mut ui, $idx);
            render(&mut ui);
        }};
    }
    macro_rules! press {
        ($key:expr) => {{
            let r = frame(&ui, $key);
            click(&mut ui, r);
            render(&mut ui);
        }};
    }
    macro_rules! option {
        ($label:expr) => {{
            let r = ui
                .semantics()
                .into_iter()
                .flat_map(|n| n.parts)
                .find(|n| n.semantics.name == $label)
                .unwrap_or_else(|| {
                    panic!(
                        "missing option {}: {:?}",
                        $label,
                        ui.semantics()
                            .iter()
                            .flat_map(|n| &n.parts)
                            .map(|n| &n.semantics.name)
                            .collect::<Vec<_>>()
                    )
                })
                .frame;
            click(&mut ui, r);
            render(&mut ui);
        }};
    }
    row!(1);
    assert!(frame(&ui, "problem").size.width > frame(&ui, "plan").size.width);
    press!("plan");
    ui.before_host_visit();
    ui.event(&ContentEvent::Commit {
        text: "保留下载进度".into(),
        replacement: None,
    });
    ui.after_host_visit();
    render(&mut ui);
    press!("expand");
    assert!(frame(&ui, "problem").size.width < frame(&ui, "plan").size.width);
    row!(2);
    let date = node(&ui, "room_date");
    assert_eq!(ui.text_surface(date).unwrap().text(), "2027-01-08");
    press!("room_date");
    assert_eq!(ui.focused(), Some(date));
    ui.before_host_visit();
    ui.event(&ContentEvent::Commit {
        text: "2027-01-22".into(),
        replacement: Some(0..10),
    });
    ui.after_host_visit();
    render(&mut ui);
    option!("14:00–15:00");
    press!("room_projector");
    press!("room_button");
    assert!(
        ui.semantics()
            .iter()
            .any(|n| n.semantics.name.contains("2027-01-22 14:00–15:00")
                && n.semantics.name.contains("借用投影仪"))
    );
    let sent: Value = serde_json::from_str(ui.outbound_log().last().unwrap()).unwrap();
    assert_eq!(sent["action"]["name"], "previewRoom");
    assert_eq!(
        sent["action"]["context"],
        json!({
            "date": "2027-01-22", "slot": ["afternoon"], "projector": true
        })
    );
    assert_eq!(
        ui.case_messages().2[0]["updateDataModel"]["path"],
        "/room/feedback"
    );
    option!("10:00–11:00");
    assert!(!contains(&ui, "2027-01-22 14:00"));
    row!(3);
    option!("24 包");
    press!("stock_button");
    assert!(contains(&ui, "32 包 · 合计 ¥768"));
    option!("48 包");
    assert!(!contains(&ui, "¥768"));
    press!("stock_button");
    assert!(contains(&ui, "56 包 · 合计 ¥1536"));
    row!(4);
    press!("expense_button");
    assert!(contains(&ui, "¥688 · 请先备齐"));
    press!("expense_receipt");
    press!("expense_button");
    assert!(contains(&ui, "¥688 · 凭证已备齐"));
    press!("expense_hotel");
    press!("expense_button");
    assert!(contains(&ui, "¥268 · 凭证已备齐"));
    press!("expense_hotel");
    assert!(
        !contains(&ui, "¥268 · 凭证已备齐"),
        "changed expenses must invalidate a previous total"
    );
    press!("expense_button");
    assert!(
        contains(&ui, "¥688 · 请先备齐"),
        "new charges need a new receipt confirmation"
    );
    row!(5);
    assert!(contains(&ui, "核对本次上线的版本号"));
    press!("check_next");
    assert!(!contains(&ui, "核对本次上线的版本号") && contains(&ui, "确认数据库已备份"));
    press!("check_next");
    assert!(contains(&ui, "全部完成"));
    assert!(contains(&ui, "重置清单"));
    press!("check_next");
    assert!(contains(&ui, "核对本次上线的版本号"));
    assert!(contains(&ui, "完成下一项"));
    let reset: Value = serde_json::from_str(ui.outbound_log().last().unwrap()).unwrap();
    assert_eq!(reset["action"]["name"], "resetTasks");
    assert_eq!(reset["action"]["userMessage"], "重置清单");
    row!(6);
    assert!(contains(&ui, "VALIDATION_FAILED"));
    row!(1);
    assert_eq!(
        ui.text_surface(node(&ui, "plan")).unwrap().text(),
        "保留下载进度"
    );
    assert!(frame(&ui, "problem").size.width < frame(&ui, "plan").size.width);
    press!("expand");
    assert!(frame(&ui, "problem").size.width > frame(&ui, "plan").size.width);
    row!(2);
    assert_eq!(
        ui.text_surface(node(&ui, "room_date")).unwrap().text(),
        "2027-01-22"
    );
    press!("room_button");
    assert!(contains(&ui, "2027-01-22 10:00–11:00 · 借用投影仪"));
    row!(0);
    assert!(contains(&ui, "工单摘要"));
}

#[test]
fn gallery_a2ui_room_preview_rejects_invalid_dates_and_replays_edited_v3() {
    let mut ui = AppHostA2ui::new().unwrap();
    ui.open_case(2);
    let original = ui.message_text(0);
    let edited = original.replace("2027-01-08", "2027-01-31");
    ui.edit_message(0, &edited);
    assert!(ui.message_notice(0).contains("已更新预览"));
    let date = node(&ui, "room_date");
    assert_eq!(ui.text_surface(date).unwrap().text(), "2027-01-31");
    let unsupported = edited.replace(
        BASIC_CORE_V3_CATALOG_ID,
        tekes_ui_a2ui::BASIC_CORE_V2_CATALOG_ID,
    );
    ui.edit_message(0, &unsupported);
    assert!(ui.message_notice(0).contains("校验失败"));
    assert_eq!(ui.text_surface(date).unwrap().text(), "2027-01-31");
    ui.edit_message(0, &edited);

    let bounds = Rect::new(0., 0., 600., 750.);
    let mut text = TextEngine::new();
    let mut render = |ui: &mut AppHostA2ui| {
        ui.render(
            &mut Scene::new(),
            &mut text,
            bounds,
            bounds,
            Theme::LIGHT.into(),
        )
        .unwrap();
    };
    render(&mut ui);
    let rect = frame(&ui, "room_date");
    click(&mut ui, rect);
    ui.before_host_visit();
    ui.event(&ContentEvent::Commit {
        text: "2027-02-01".into(),
        replacement: Some(0..10),
    });
    ui.after_host_visit();
    render(&mut ui);
    let date = node(&ui, "room_date");
    assert!(
        ui.semantics()
            .iter()
            .any(|n| n.id == date && n.semantics.invalid)
    );
    let rect = frame(&ui, "room_button");
    click(&mut ui, rect);
    render(&mut ui);
    assert!(contains(&ui, "请先填写有效的预约日期"));
    assert!(!contains(&ui, "2027-01-31 10:00"));
    ui.reset_example();
    assert_eq!(ui.message_text(0), original);
    assert_eq!(
        ui.text_surface(node(&ui, "room_date")).unwrap().text(),
        "2027-01-08"
    );
}

// Opt-in export, using the real Gallery window and the same row clicks as the CPU test.
#[test]
#[ignore = "requires the Gallery GPU acceptance window and an output directory"]
fn export_a2ui_case_matrix() {
    use crate::gallery::{
        apphost_workbench::{HeadlessGallery, MountedPage},
        snapshot::render_route_png,
    };
    use tekes_ui_render::Renderer;
    let output = std::path::PathBuf::from(std::env::var_os("TEKESUI_A2UI_SNAPSHOT_OUT").unwrap());
    let mut renderer = Renderer::new_headless().unwrap();
    let mut gallery = HeadlessGallery::open(ROUTE).unwrap();
    render_route_png(&mut renderer, &mut gallery, ROUTE, Theme::LIGHT, 1).unwrap();
    for (index, slug) in [
        "ticket", "layout", "room", "stock", "expense", "tasks", "errors",
    ]
    .iter()
    .enumerate()
    {
        gallery.state().borrow_mut().with_current_page(|page| {
            let MountedPage::A2ui(ui) = page else {
                panic!("expected A2UI")
            };
            select(ui, index);
        });
        for theme in Theme::ALL {
            for scale in [1, 2] {
                let (_, png) =
                    render_route_png(&mut renderer, &mut gallery, ROUTE, theme, scale).unwrap();
                let file = crate::gallery::snapshot::route_file_name(slug, theme, scale);
                std::fs::write(output.join(file), png).unwrap();
            }
        }
    }
}

#[test]
fn gallery_a2ui_document_panel_tracks_case_and_replays_each_reply() {
    use crate::gallery::apphost_workbench::{CHOOSER, HeadlessGallery, MountedPage};
    use tekes_ui_app_host::ContainerContent;
    use tekes_ui_controls::{composition::RichContent, extended::ListItemKey};
    let mut gallery = HeadlessGallery::open(ROUTE).unwrap();
    let mut panel = apphost_panels::panel_source(gallery.state().clone(), false).unwrap();
    let mut text = TextEngine::new();
    let mut read = |choice: Option<u64>| {
        if let Some(key) = choice {
            panel
                .host
                .set_keyed_list_selection(CHOOSER, Some(ListItemKey(key)))
                .unwrap();
        }
        let rect = Rect::new(0., 0., 320., 520.);
        panel.with_host(&mut |host| {
            host.render(
                &mut Scene::new(),
                &mut text,
                rect,
                rect,
                Theme::LIGHT.into(),
            )
            .unwrap()
        });
        let id = apphost_panels::DOCUMENT_READER;
        let mount = panel.host.semantic_mount(id);
        let value: Value =
            serde_json::from_str(panel.host.text_surface(id).unwrap().text()).unwrap();
        let stamp = panel.host.ax_publication_stamp();
        panel.with_host(&mut |_| {});
        assert_eq!(panel.host.semantic_mount(id), mount);
        assert_eq!(panel.host.ax_publication_stamp(), stamp);
        value
    };
    let visit = |f: &mut dyn FnMut(&mut AppHostA2ui)| {
        gallery.state().borrow_mut().with_current_page(|page| {
            let MountedPage::A2ui(ui) = page else {
                unreachable!()
            };
            f(ui);
        })
    };
    for index in 0..CASES.len() {
        let mut expected = vec![];
        visit(&mut |ui| {
            if index != 0 {
                ui.open_case(index);
            }
            expected = ui.initial_messages[index].clone();
        });
        assert_eq!(read(None), expected[0]);
        if index == 6 {
            assert_eq!(read(Some(2)), expected[1]);
            assert_eq!(read(Some(1)), expected[0]);
        }
        if index != 5 {
            continue;
        }
        // Completing the last task emits two ordered replies. Neither one may
        // be lost or combined into an invalid multi-operation envelope.
        let mut assembly = assemble_gallery_a2ui().unwrap();
        let session = SessionId::from("panel-replay");
        let mut replay = |message: Value| {
            let out = assembly.adapter.process_json(
                &mut assembly.runtime,
                &session,
                &message.to_string(),
            );
            assert!(out.is_empty(), "{out:?}");
        };
        replay(expected[0].clone());
        visit(&mut |ui| ui.complete_task(initial_tasks().as_array().unwrap()));
        let update = read(None);
        assert_eq!(
            update["updateDataModel"]["value"].as_array().unwrap().len(),
            1
        );
        replay(update);
        visit(&mut |ui| {
            ui.latest_updates.clear();
            ui.complete_task(&initial_tasks().as_array().unwrap()[1..]);
        });
        let components = read(None);
        assert!(components.get("updateComponents").is_some());
        let data = read(Some(2));
        assert_eq!(data["updateDataModel"]["value"], json!([]));
        replay(data);
        replay(components);
        assert!(
            assembly
                .runtime
                .node_component_id(&session, SURFACE_ID, &NodeKey::from("empty_title"))
                .is_some()
        );
        assert_eq!(read(Some(1)), expected[0]);
    }
    gallery.switch_route("apphost").unwrap();
    panel.with_host(&mut |host| {
        let reader = host
            .get(apphost_panels::DOCUMENT_READER)
            .unwrap()
            .component::<RichContent>()
            .unwrap();
        assert!(!reader.version().identity().starts_with("a2ui:"));
    });
}

#[test]
fn gallery_a2ui_edit_json_keeps_editor_and_last_good_preview() {
    use crate::gallery::apphost_workbench::{CHOOSER, HeadlessGallery, MountedPage};
    use tekes_ui_app_host::ContainerContent;
    use tekes_ui_controls::{
        TextEditCommand,
        composition::{RichContent, TextContent},
        extended::ListItemKey,
    };
    let gallery = HeadlessGallery::open(ROUTE).unwrap();
    let mut panel = apphost_panels::panel_source(gallery.state().clone(), false).unwrap();
    let id = apphost_panels::DOCUMENT_READER;
    let mut text = TextEngine::new();
    let render = |host: &mut ContentHost| {
        let rect = Rect::new(0., 0., 410., 680.);
        host.render(
            &mut Scene::new(),
            &mut TextEngine::new(),
            rect,
            rect,
            Theme::LIGHT.into(),
        )
        .unwrap();
    };
    let mut visit = |f: &mut dyn FnMut(&mut AppHostA2ui)| {
        gallery.state().borrow_mut().with_current_page(|page| {
            let MountedPage::A2ui(ui) = page else {
                unreachable!()
            };
            let r = Rect::new(0., 0., 720., 840.);
            ui.render(&mut Scene::new(), &mut text, r, r, Theme::LIGHT.into())
                .unwrap();
            f(ui);
        })
    };
    let edit = |panel: &mut apphost_panels::PanelContent, source: &str| {
        panel.with_host(&mut |host| {
            render(host);
            if host.focused() != Some(id) {
                assert!(host.focus(Some(id), false));
            }
            host.event(&ContentEvent::TextCommand(TextEditCommand::SelectAll));
            host.event(&ContentEvent::Commit {
                text: source.to_owned(),
                replacement: None,
            });
        });
        assert_eq!(panel.host.text_surface(id).unwrap().text(), source);
    };
    let notice = |panel: &apphost_panels::PanelContent| {
        panel
            .host
            .get(apphost_panels::DOCUMENT_NOTICE)
            .unwrap()
            .component::<TextContent>()
            .unwrap()
            .text()
            .to_owned()
    };
    panel.with_host(&mut |host| render(host));
    let original = panel.host.text_surface(id).unwrap().text().to_string();
    let mount = panel.host.semantic_mount(id);
    let changed = original.replace("新建工单", "设备报修");
    edit(&mut panel, &changed);
    assert!(notice(&panel).contains("已更新预览"), "{}", notice(&panel));
    visit(&mut |ui| assert!(contains(ui, "设备报修")));
    panel.with_host(&mut |host| {
        host.event(&ContentEvent::Preedit {
            text: "候选".into(),
            selection: 2..2,
            clauses: vec![],
            replacement: None,
        });
    });
    assert!(panel.host.is_composing());
    assert!(notice(&panel).contains("已更新预览"));
    panel.with_host(&mut |host| {
        host.event(&ContentEvent::Preedit {
            text: String::new(),
            selection: 0..0,
            clauses: vec![],
            replacement: None,
        });
    });
    edit(&mut panel, "{");
    assert!(notice(&panel).contains("第 1 行"), "{}", notice(&panel));
    visit(&mut |ui| assert!(contains(ui, "设备报修")));
    panel.with_host(&mut |host| {
        host.event(&ContentEvent::TextCommand(TextEditCommand::Undo));
    });
    assert_eq!(panel.host.text_surface(id).unwrap().text(), changed);
    assert_eq!(panel.host.focused(), Some(id));
    assert_eq!(panel.host.semantic_mount(id), mount);
    edit(&mut panel, &changed.replace("\"设备报修\"", "42"));
    assert!(notice(&panel).contains("/text"), "{}", notice(&panel));
    visit(&mut |ui| assert!(contains(ui, "设备报修")));
    edit(&mut panel, &changed);
    visit(&mut |ui| ui.toggle_read_only());
    panel.with_host(&mut |host| render(host));
    assert_eq!(
        panel
            .host
            .get(id)
            .unwrap()
            .component::<RichContent>()
            .unwrap()
            .document()
            .source(),
        changed
    );
    visit(&mut |ui| ui.toggle_read_only());
    panel.with_host(&mut |host| render(host));
    assert_eq!(panel.host.text_surface(id).unwrap().text(), changed);
    visit(&mut |ui| select(ui, 3));
    panel.with_host(&mut |host| render(host));
    let stock = panel
        .host
        .text_surface(id)
        .unwrap()
        .text()
        .replace(SURFACE_ID, "stock-demo");
    edit(&mut panel, &stock);
    visit(&mut |ui| {
        assert!(contains(ui, "A4 复印纸"));
        let r = frame(ui, "stock_button");
        click(ui, r)
    });
    panel.with_host(&mut |host| render(host));
    let reply = panel
        .host
        .text_surface(id)
        .unwrap()
        .text()
        .replace("¥384", "¥999");
    assert!(
        reply.contains("stock-demo") && reply.contains("¥999"),
        "{reply}"
    );
    edit(&mut panel, &reply);
    visit(&mut |ui| {
        assert!(contains(ui, "¥999"));
        select(ui, 0)
    });
    panel.with_host(&mut |host| render(host));
    assert_eq!(panel.host.text_surface(id).unwrap().text(), changed);
    visit(&mut |ui| {
        assert!(contains(ui, "设备报修"));
        ui.reset_example()
    });
    panel.with_host(&mut |host| render(host));
    assert_eq!(panel.host.text_surface(id).unwrap().text(), original);
    visit(&mut |ui| select(ui, 6));
    panel.with_host(&mut |host| render(host));
    panel
        .host
        .set_keyed_list_selection(CHOOSER, Some(ListItemKey(2)))
        .unwrap();
    panel.with_host(&mut |host| render(host));
    let fixed = panel
        .host
        .text_surface(id)
        .unwrap()
        .text()
        .replace("42", "\"正确的文本\"");
    edit(&mut panel, &fixed);
    visit(&mut |ui| assert!(contains(ui, "正确的文本")));
    panel
        .host
        .set_keyed_list_selection(CHOOSER, Some(ListItemKey(1)))
        .unwrap();
    panel.with_host(&mut |host| render(host));
    visit(&mut |ui| assert!(contains(ui, "安全与校验拦截")));
}
