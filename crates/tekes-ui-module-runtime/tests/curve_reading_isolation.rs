//! Issue #446: Isolate invalid, unconfigured, and stale Curve `ReadingState`
//! targets to that single request so the worker, session, last valid frame,
//! and sibling containers stay alive.
#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() -> anyhow::Result<()> {
    use anyhow::{Context, Result, bail, ensure};
    use serde_json::{Value, json};
    use std::time::{Duration, Instant};
    use tekes_ui_app_protocol::{
        Request,
        component::curve::{self, CurveErrorCode, CurveReply},
    };
    use tekes_ui_controls::{ButtonTextAlign, ButtonTextRenderer, ScrollArea, composition::*};
    use tekes_ui_module_runtime::{component::*, *};
    use tekes_ui_scene::{GlyphAtlas, ImageId, Primitive, Rect, Scene, Size};
    use tekes_ui_tokens::{Rgba, Theme, proposal};

    const ROOT_STACK_ID: ComponentId = ComponentId(1);
    const READER_ID: ComponentId = ComponentId(2);
    const ITEM_1_ID: ComponentId = ComponentId(3);
    const PLAIN_TEXT_ID: ComponentId = ComponentId(4);
    const UNCONFIGURED_SCROLL_ID: ComponentId = ComponentId(5);
    const UNCONFIGURED_CHILD_ID: ComponentId = ComponentId(6);
    const CAPS: ViewCapabilities = ViewCapabilities {
        accessibility: true,
        primary_pointer: false,
        content_pointer: false,
        keyboard: false,
        scroll: true,
        text_ime: false,
        independent_toolbar: false,
    };

    struct Text;
    impl ButtonTextRenderer for Text {
        fn measure(&mut self, s: &str, _: proposal::TextRole, w: f32) -> Size {
            Size::new((s.len() as f32 * 8.).min(w), 20.)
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

    struct Child {
        host: ContentHost,
        text: Text,
        revision: u64,
    }
    impl PanelModule for Child {
        fn update(
            &mut self,
            r: &Request,
            s: &mut Scene,
            _: &mut GlyphAtlas,
        ) -> Result<ModuleState> {
            let f = Rect::new(0., 0., r.width as f32, r.height as f32);
            self.host
                .render(s, &mut self.text, f, f, Theme::LIGHT.into())?;
            Ok(ModuleState {
                revision: self.revision,
                toolbar: vec![],
            })
        }
    }
    impl ProcessModule for Child {
        fn view(&mut self) -> Option<&mut dyn PanelModule> {
            Some(self)
        }
        fn content(&mut self) -> Option<(&mut ContentHost, &mut dyn ButtonTextRenderer)> {
            Some((&mut self.host, &mut self.text))
        }
        fn view_capabilities(&self) -> ViewCapabilities {
            CAPS
        }
        fn handle(&mut self, r: RequestBody, _: &ComponentEmitter) -> Result<Value> {
            let RequestBody::Message { topic, .. } = r else {
                bail!("unsupported")
            };
            match topic.as_str() {
                "inspect" => Ok(json!({ "pid": std::process::id() })),
                other => bail!("unknown topic {other}"),
            }
        }
    }

    fn create_primary() -> Box<dyn ProcessModule> {
        let mut reader = ScrollContent::new(
            ScrollArea::default(),
            Content::new(ITEM_1_ID, TextContent::new("reading-item-1")),
        );
        reader
            .initialize_reading_document("doc:1", 1, vec![ITEM_1_ID])
            .expect("init reading");
        let unconfigured = ScrollContent::new(
            ScrollArea::default(),
            Content::new(
                UNCONFIGURED_CHILD_ID,
                TextContent::new("unconfigured-child"),
            ),
        );
        let stack = StackContent::vertical(
            4.0,
            vec![
                Content::new(READER_ID, reader),
                Content::new(PLAIN_TEXT_ID, TextContent::new("plain-text-node")),
                Content::new(UNCONFIGURED_SCROLL_ID, unconfigured),
            ],
        );
        let host = ContentHost::new(Content::new(ROOT_STACK_ID, stack)).expect("host");
        Box::new(Child {
            host,
            text: Text,
            revision: 1,
        })
    }

    fn create_neighbor() -> Box<dyn ProcessModule> {
        let host = ContentHost::new(Content::new(
            ComponentId(10),
            TextContent::new("neighbor-ok"),
        ))
        .expect("neighbor host");
        Box::new(Child {
            host,
            text: Text,
            revision: 1,
        })
    }

    let args = std::env::args().collect::<Vec<_>>();
    let caps = Capabilities {
        view: true,
        ..Capabilities::HEADLESS
    };
    let defs = [
        ComponentDefinition {
            id: "curve-reading-primary",
            capabilities: caps,
            create: create_primary,
        },
        ComponentDefinition {
            id: "curve-reading-neighbor",
            capabilities: caps,
            create: create_neighbor,
        },
    ];
    if run_component_worker_from_args(&defs, &args)? {
        return Ok(());
    }

    fn container(h: &ContentHost, id: ComponentId) -> &ProcessContainer {
        h.get(id).unwrap().component::<ProcessContainer>().unwrap()
    }
    fn container_mut(h: &mut ContentHost, id: ComponentId) -> &mut ProcessContainer {
        h.get_mut(id)
            .unwrap()
            .component_mut::<ProcessContainer>()
            .unwrap()
    }
    fn message(c: &ProcessContainer, topic: &str) -> Result<Value> {
        let id = c.request(RequestBody::Message {
            topic: topic.into(),
            payload: Value::Null,
        })?;
        let end = Instant::now() + Duration::from_secs(15);
        loop {
            for p in c.drain_events() {
                if let Output::Response { request, result } = p.output
                    && request == id
                {
                    return result.map_err(anyhow::Error::msg);
                }
            }
            ensure!(Instant::now() < end, "message deadline");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    const PRIMARY_ID: ComponentId = ComponentId(50);
    const NEIGHBOR_ID: ComponentId = ComponentId(51);

    let mut gpu = tekes_ui_render::Renderer::new_headless()?;
    let mut primary_init = ProcessContainer::new_view(
        ProcessComponentOptions::new("curve-reading-primary", 76).with_view(76, 1, CAPS),
        || {},
    )?;
    let mut neighbor_init = ProcessContainer::new_view(
        ProcessComponentOptions::new("curve-reading-neighbor", 76).with_view(76, 2, CAPS),
        || {},
    )?;
    primary_init.begin_curve_preflight()?;
    neighbor_init.begin_curve_preflight()?;
    let end = Instant::now() + Duration::from_secs(15);
    while !(primary_init.curve_preflight_ready()? && neighbor_init.curve_preflight_ready()?) {
        ensure!(Instant::now() < end, "curve preflight deadline");
        std::thread::sleep(Duration::from_millis(5));
    }
    let primary_panel = PanelContent::new(Content::new(PRIMARY_ID, primary_init))?;
    let neighbor_panel = PanelContent::new(Content::new(NEIGHBOR_ID, neighbor_init))?;
    let mut host = ContentHost::new(Content::new(ComponentId(100), primary_panel))?;
    let mut neighbor_host = ContentHost::new(Content::new(ComponentId(101), neighbor_panel))?;
    let frame = Rect::new(0., 0., 300., 220.);
    let mut need_primary_layout = true;
    let mut need_neighbor_layout = true;
    loop {
        for (h, cid, need_layout) in [
            (&mut host, PRIMARY_ID, &mut need_primary_layout),
            (&mut neighbor_host, NEIGHBOR_ID, &mut need_neighbor_layout),
        ] {
            let events = container(h, cid).drain_curve_host_events();
            let req = !events.is_empty() || container(h, cid).curve_requires_host_update();
            if req {
                container_mut(h, cid).prepare_curve_host_update()?;
                *need_layout = true;
            }
            if *need_layout || h.needs_render() {
                h.render(
                    &mut Scene::new(),
                    &mut Text,
                    frame,
                    frame,
                    Theme::LIGHT.into(),
                )?;
                *need_layout = false;
            }
            if container(h, cid)
                .frame_resource_handle()?
                .prepare_current_frame(&mut gpu)?
            {
                h.repaint_current(
                    &mut Scene::new(),
                    &mut Text,
                    frame,
                    frame,
                    Theme::LIGHT.into(),
                )?;
            }
            if let Some(err) = container(h, cid).error() {
                bail!("container {cid:?} error before ready: {err}");
            }
        }
        if container(&host, PRIMARY_ID).input_ready()
            && container(&neighbor_host, NEIGHBOR_ID).input_ready()
        {
            break;
        }
        ensure!(Instant::now() < end, "curve ready deadline");
        std::thread::sleep(Duration::from_millis(5));
    }

    let pid_primary = message(container(&host, PRIMARY_ID), "inspect")?["pid"]
        .as_u64()
        .context("missing primary pid")?;
    let pid_neighbor = message(container(&neighbor_host, NEIGHBOR_ID), "inspect")?["pid"]
        .as_u64()
        .context("missing neighbor pid")?;
    ensure!(pid_primary != pid_neighbor);
    let session_primary = container(&host, PRIMARY_ID)
        .session()
        .cloned()
        .context("missing session")?;
    let revision_before = container(&host, PRIMARY_ID)
        .revision()
        .context("missing revision")?;

    let primary_image = |h: &mut ContentHost| -> Result<ImageId> {
        let mut scene = Scene::new();
        h.repaint_current(&mut scene, &mut Text, frame, frame, Theme::LIGHT.into())?;
        scene
            .primitives()
            .iter()
            .find_map(|p| match p {
                Primitive::Image(q) => Some(q.image),
                _ => None,
            })
            .context("missing ImageQuad")
    };
    let image_before = primary_image(&mut host)?;

    // 1. Valid snapshot + valid reader_id succeeds.
    let snap = container(&host, PRIMARY_ID)
        .native_content_bridge(Duration::from_secs(2))?
        .snapshot()?;
    let ok1 = container(&host, PRIMARY_ID)
        .native_content_bridge(Duration::from_secs(2))?
        .reading_state(&snap, READER_ID.0)?;
    let reader_state = ok1
        .reply()
        .reading
        .as_ref()
        .context("missing reading")?
        .clone();
    ensure!(reader_state.document.key == "doc:1" && reader_state.items.len() == 1);
    let stamp = snap.curve_stamp().cloned().context("missing curve stamp")?;

    // 2. Plain TextContent ID from the SAME valid snapshot is isolated to OwnerMismatch.
    let err_plain = container(&host, PRIMARY_ID)
        .native_content_bridge(Duration::from_secs(2))?
        .reading_state(&snap, PLAIN_TEXT_ID.0)
        .expect_err("plain text node must be rejected")
        .to_string();
    ensure!(
        err_plain.contains("OwnerMismatch"),
        "expected OwnerMismatch for plain TextContent, got: {err_plain}"
    );
    ensure!(container(&host, PRIMARY_ID).error().is_none());
    ensure!(matches!(
        container(&host, PRIMARY_ID).status(),
        Some(ProcessStatus::Ready { pid, .. }) if pid as u64 == pid_primary
    ));
    ensure!(container(&host, PRIMARY_ID).session() == Some(&session_primary));
    ensure!(container(&host, PRIMARY_ID).revision() == Some(revision_before));
    ensure!(primary_image(&mut host)? == image_before);
    let ok2 = container(&host, PRIMARY_ID)
        .native_content_bridge(Duration::from_secs(2))?
        .reading_state(&snap, READER_ID.0)?;
    ensure!(ok2.reply().reading.as_ref().unwrap().document.key == "doc:1");

    // 3. Unconfigured ScrollContent from the SAME valid snapshot is isolated to OwnerMismatch.
    let err_unconfigured = container(&host, PRIMARY_ID)
        .native_content_bridge(Duration::from_secs(2))?
        .reading_state(&snap, UNCONFIGURED_SCROLL_ID.0)
        .expect_err("unconfigured ScrollContent must be rejected")
        .to_string();
    ensure!(
        err_unconfigured.contains("OwnerMismatch"),
        "expected OwnerMismatch for unconfigured ScrollContent, got: {err_unconfigured}"
    );
    let ok3 = container(&host, PRIMARY_ID)
        .native_content_bridge(Duration::from_secs(2))?
        .reading_state(&snap, READER_ID.0)?;
    ensure!(ok3.reply().reading.as_ref().unwrap().document.key == "doc:1");

    fn curve_reply(c: &ProcessContainer, req: u64) -> Result<CurveReply> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            for pkt in c.drain_events() {
                if let Output::CurveReplyV1 { request, reply, .. } = pkt.output
                    && request == req
                {
                    return Ok(reply);
                }
            }
            ensure!(Instant::now() < deadline, "curve reply timeout");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    // 4. Reachable stale reader_mount with valid stamp on the Curve wire returns StaleFrame.
    let stale_req =
        container(&host, PRIMARY_ID).request(RequestBody::CurveV1(curve::Envelope {
            protocol_major: 1,
            wire_revision: 1,
            view: 1,
            transaction_id: 0,
            ttl_ms: 0,
            body: curve::RequestBodyV1::ContentQuery {
                query: curve::ReadOnlyQueryWire::ReadingState {
                    stamp: stamp.clone(),
                    reader_id: READER_ID.0,
                    reader_mount: reader_state.reader.mount.wrapping_add(999),
                },
            },
        }))?;
    let stale_reply = curve_reply(container(&host, PRIMARY_ID), stale_req)?;
    ensure!(
        matches!(
            stale_reply,
            CurveReply::Rejected {
                transaction_id: 0,
                code: CurveErrorCode::StaleFrame,
            }
        ),
        "expected CurveErrorCode::StaleFrame, got: {:?}",
        stale_reply
    );

    // 5. Public entrypoint pre-checks (absent ID & stale Curve stamp) still reject cleanly.
    let absent_err = container(&host, PRIMARY_ID)
        .native_content_bridge(Duration::from_secs(2))?
        .reading_state(&snap, 999_999)
        .expect_err("absent ID must reject at public entrypoint")
        .to_string();
    ensure!(absent_err.contains("absent from original semantic snapshot"));

    let mut wrong_stamp = stamp.clone();
    wrong_stamp.published_frame_seq = wrong_stamp.published_frame_seq.wrapping_add(1);
    let stale_stamp_req =
        container(&host, PRIMARY_ID).request(RequestBody::CurveV1(curve::Envelope {
            protocol_major: 1,
            wire_revision: 1,
            view: 1,
            transaction_id: 0,
            ttl_ms: 0,
            body: curve::RequestBodyV1::ContentQuery {
                query: curve::ReadOnlyQueryWire::ReadingState {
                    stamp: wrong_stamp,
                    reader_id: READER_ID.0,
                    reader_mount: reader_state.reader.mount,
                },
            },
        }))?;
    let stale_stamp_reply = curve_reply(container(&host, PRIMARY_ID), stale_stamp_req)?;
    ensure!(matches!(
        stale_stamp_reply,
        CurveReply::Rejected {
            transaction_id: 0,
            code: CurveErrorCode::NotReady,
        }
    ));

    // Same PID, same session, same frame, live neighbor, and subsequent valid reading_state succeed.
    ensure!(container(&host, PRIMARY_ID).session() == Some(&session_primary));
    ensure!(message(container(&host, PRIMARY_ID), "inspect")?["pid"].as_u64() == Some(pid_primary));
    ensure!(
        message(container(&neighbor_host, NEIGHBOR_ID), "inspect")?["pid"].as_u64()
            == Some(pid_neighbor)
    );
    let ok4 = container(&host, PRIMARY_ID)
        .native_content_bridge(Duration::from_secs(2))?
        .reading_state(&snap, READER_ID.0)?;
    ensure!(ok4.reply().reading.as_ref().unwrap().items.len() == 1);

    println!(
        "CURVE_READING_ISOLATION_OK primary_pid={pid_primary} neighbor_pid={pid_neighbor} \
         plain_err={err_plain:?} unconfigured_err={err_unconfigured:?} absent_err={absent_err:?}"
    );
    Ok(())
}
