//! Thin `impl ContainerContent` adapter proving `AppHost` embeds dynamic A2UI surfaces
//! via `LocalContainer::from_source` with zero reverse dependency in `tekes-ui-app-host`,
//! while routing every borrowed-host input through `DynamicRuntime::sync_after_host_event`.

mod ime;
pub use ime::launch_native_ime;

use std::rc::Rc;
use std::sync::{Arc, Mutex};

use anyhow::{Context, ensure};
use serde_json::{Value, json};
use tekes_ui_a2ui::{A2UI_PROTOCOL_VERSION, BasicCatalogHostPorts, BasicCoreAssembly};
use tekes_ui_app_host::{AppWindow, ContainerContent, LocalContainer};
use tekes_ui_controls::composition::{Button, ComponentId, ContentEvent, ContentHost};
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlKey, TextSurfaceHost, TextSurfaceTextRenderer,
};
use tekes_ui_dynamic::{NodeKey, SessionId, SurfaceGeneration};
use tekes_ui_scene::{Point, Rect, Scene, Size};
use tekes_ui_text::{Line, Paragraph};
use tekes_ui_tokens::{Palette, Rgba, Spacing, Theme, proposal};

use crate::fixtures::{
    IMAGE_PREVIEW_URL, LAYOUT_SURFACE_ID, SceneKind, apply_layout_feedback,
    apply_ticket_outbound_feedback, assemble_consumer_with_ports, default_strict_config,
    mount_scene,
};

/// Minimal CPU layout shaper used only to prime `ContentHost` geometry before focusing
/// `summary_input` / `submit_btn` in headless CPU verification and `FormFocused`/`FormValid` scenes.
struct LayoutStub;

impl TextSurfaceTextRenderer for LayoutStub {
    fn push_visible(
        &mut self,
        _scene: &mut Scene,
        _paragraph: &Paragraph,
        _origin: Point,
        _color: Rgba,
        _clip: Rect,
    ) {
    }
}

impl TextSurfaceHost for LayoutStub {
    fn shape_surface(
        &mut self,
        text: &str,
        _role: proposal::TextRole,
        _width: Option<f32>,
    ) -> Rc<Paragraph> {
        let len = text.encode_utf16().count();
        let width = (len as f64 * 8.0).max(8.0);
        Rc::new(Paragraph {
            lines: vec![Line {
                index: 0,
                utf16: 0..len,
                bytes: 0..text.len(),
                ascent: 14.0,
                descent: 4.0,
                leading: 0.0,
                height: 20.0,
                top: 0.0,
                baseline_y: 14.0,
                width,
                width_trimmed: width,
                runs: Vec::new(),
                carets: (0..=len).map(|i| (i, i as f64 * 8.0)).collect(),
                graphemes: Vec::new(),
                has_newline: false,
            }],
            width,
            height: 20.0,
            default_line_height: 20.0,
            fonts: Vec::new(),
            utf16_len: len,
        })
    }
}

impl ButtonTextRenderer for LayoutStub {
    fn measure(&mut self, text: &str, _role: proposal::TextRole, max_width: f32) -> Size {
        Size::new((text.len() as f32 * 8.0).min(max_width).max(16.0), 20.0)
    }

    fn draw(
        &mut self,
        _scene: &mut Scene,
        _text: &str,
        _role: proposal::TextRole,
        _rect: Rect,
        _align: ButtonTextAlign,
        _color: Rgba,
    ) {
    }

    fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
        Some(self)
    }
}

/// Shared outbound frame log inspectable across `LocalContainer::from_source` ownership.
pub type SharedOutboundLog = Arc<Mutex<Vec<String>>>;

/// Owns the real live A2UI runtime and exposes its mounted `ContentHost` directly to `AppHost`.
///
/// Every `with_host` borrow captures active IME compositions before invoking `visit(host)` and
/// runs `A2uiAdapter::sync_borrowed_host_json` afterwards so local edits, `@checks`, and `action`
/// frames never bypass `DynamicRuntime`.
#[derive(Debug)]
pub struct A2uiContainerSource {
    assembly: BasicCoreAssembly,
    session: SessionId,
    surface_id: String,
    outbound_log: SharedOutboundLog,
    ime: Option<ime::Probe>,
}

impl A2uiContainerSource {
    pub fn open(scene: SceneKind) -> anyhow::Result<Self> {
        Self::open_with_ports(
            scene,
            BasicCatalogHostPorts::default(),
            Arc::new(Mutex::new(Vec::new())),
        )
    }

    pub fn open_with_ports(
        scene: SceneKind,
        ports: BasicCatalogHostPorts,
        outbound_log: SharedOutboundLog,
    ) -> anyhow::Result<Self> {
        let mut assembly = if scene == SceneKind::Layout {
            tekes_ui_a2ui::assemble_basic_core_v2(
                default_strict_config(),
                Default::default(),
                ports,
            )?
        } else {
            assemble_consumer_with_ports(default_strict_config(), ports)?
        };
        let session_str = format!("apphost-a2ui-{}", scene.slug());
        let session = SessionId::from(session_str.as_str());
        let surface_id = mount_scene(&mut assembly, &session, scene)?;
        let mut src = Self {
            assembly,
            session,
            surface_id,
            outbound_log,
            ime: None,
        };
        match scene {
            SceneKind::FormFocused => {
                src.prime_layout();
                src.focus_node("summary_input");
            }
            SceneKind::FormValid => {
                src.prime_layout();
                src.focus_node("summary_input");
                src.with_host(&mut |host| {
                    host.event(&ContentEvent::Commit {
                        text: "滚动锚点异常".to_owned(),
                        replacement: None,
                    });
                });
                let _ = src.assembly.adapter.process_json(
                    &mut src.assembly.runtime,
                    &src.session,
                    &json!({
                        "version": A2UI_PROTOCOL_VERSION,
                        "updateDataModel": {
                            "surfaceId": src.surface_id,
                            "path": "/ticket/priority",
                            "value": ["high"]
                        }
                    })
                    .to_string(),
                );
                let _ = src.assembly.adapter.process_json(
                    &mut src.assembly.runtime,
                    &src.session,
                    &json!({
                        "version": A2UI_PROTOCOL_VERSION,
                        "updateDataModel": {
                            "surfaceId": src.surface_id,
                            "path": "/ticket/urgent",
                            "value": true
                        }
                    })
                    .to_string(),
                );
                src.focus_node("submit_btn");
            }
            _ => {}
        }
        Ok(src)
    }

    pub fn session_id(&self) -> &SessionId {
        &self.session
    }

    pub fn surface_id(&self) -> &str {
        &self.surface_id
    }

    pub fn surface_generation(&self) -> Option<SurfaceGeneration> {
        self.assembly
            .runtime
            .surface_instance(&self.session, &self.surface_id)
            .map(|inst| inst.generation)
    }

    pub fn node_component_id(&self, key: &str) -> Option<ComponentId> {
        self.assembly.runtime.node_component_id(
            &self.session,
            &self.surface_id,
            &NodeKey::from(key),
        )
    }

    pub fn outbound_log(&self) -> SharedOutboundLog {
        Arc::clone(&self.outbound_log)
    }

    pub fn refresh_image_preview(&mut self) -> anyhow::Result<()> {
        let out = self.assembly.adapter.process_json(
            &mut self.assembly.runtime,
            &self.session,
            &json!({
                "version": A2UI_PROTOCOL_VERSION,
                "updateComponents": {
                    "surfaceId": self.surface_id,
                    "components": [
                        {
                            "id": "preview_img",
                            "component": "Image",
                            "url": IMAGE_PREVIEW_URL,
                            "variant": "smallFeature",
                            "fit": "cover",
                            "description": "宿主注册 64×64 位图租约"
                        }
                    ]
                }
            })
            .to_string(),
        );
        anyhow::ensure!(out.is_empty(), "refresh_image_preview errors: {out:?}");
        Ok(())
    }

    pub fn prime_layout(&mut self) {
        let mut text = LayoutStub;
        let frame = Rect::new(0.0, 0.0, 740.0, 600.0);
        let _ = self.assembly.runtime.render_surface(
            &self.session,
            &self.surface_id,
            &mut Scene::new(),
            &mut text,
            frame,
            frame,
            Palette::from(Theme::LIGHT),
        );
    }

    pub fn focus_node(&mut self, key: &str) -> bool {
        let Some(id) = self.node_component_id(key) else {
            return false;
        };
        let mut focused = false;
        if let Some(host) = self
            .assembly
            .runtime
            .surface_host_mut(&self.session, &self.surface_id)
        {
            focused = host.focus(Some(id), true);
        }
        focused
    }
}

impl ContainerContent for A2uiContainerSource {
    fn with_host(&mut self, visit: &mut dyn FnMut(&mut ContentHost)) {
        let was_composing = self
            .assembly
            .runtime
            .capture_composing_snapshot(&self.session, &self.surface_id);
        let has_host = {
            if let Some(host) = self
                .assembly
                .runtime
                .surface_host_mut(&self.session, &self.surface_id)
            {
                visit(host);
                true
            } else {
                false
            }
        };
        if !has_host {
            return;
        }
        let marked = self.ime.and_then(|probe| probe.first_marked(self));
        let frames = self.assembly.adapter.sync_borrowed_host_json(
            &mut self.assembly.runtime,
            &self.session,
            &self.surface_id,
            &was_composing,
            true,
            Vec::new(),
        );
        if let Some(mut probe) = self.ime {
            probe.after_sync(self, marked, frames.is_empty());
            self.ime = Some(probe);
        }
        if !frames.is_empty() {
            if let Ok(mut log) = self.outbound_log.lock() {
                log.extend(frames.iter().cloned());
            }
            if self.surface_id == LAYOUT_SURFACE_ID {
                let errors = apply_layout_feedback(&mut self.assembly, &self.session, &frames);
                if let Ok(mut log) = self.outbound_log.lock() {
                    log.extend(errors);
                }
                return;
            }
            apply_ticket_outbound_feedback(
                &mut self.assembly,
                &self.session,
                &self.surface_id,
                &frames,
            );
        }
    }
}

pub fn build_local_container_with_log(
    id: &str,
    scene: SceneKind,
    ports: BasicCatalogHostPorts,
) -> anyhow::Result<(LocalContainer, SharedOutboundLog)> {
    let log = Arc::new(Mutex::new(Vec::new()));
    let source = A2uiContainerSource::open_with_ports(scene, ports, Arc::clone(&log))?;
    let container = LocalContainer::from_source(id, source)
        .title(format!("A2UI 1.0 · {}", scene.slug()))
        .content_padding(Spacing::Loose.value());
    Ok((container, log))
}

pub fn build_local_container(id: &str, scene: SceneKind) -> anyhow::Result<LocalContainer> {
    Ok(build_local_container_with_log(id, scene, BasicCatalogHostPorts::default())?.0)
}

pub fn build_app_window_from_source(
    scene: SceneKind,
    theme: Theme,
    source: A2uiContainerSource,
) -> anyhow::Result<AppWindow> {
    let container = LocalContainer::from_source(format!("a2ui-{}", scene.slug()), source)
        .title(format!("A2UI 1.0 · {}", scene.slug()))
        .content_padding(Spacing::Loose.value());
    AppWindow::from_columns(vec![container.into()])?
        .app_name("TekesUI A2UI Consumer")
        .window_title(format!("TekesUI A2UI 1.0 · {}", scene.slug()))
        .theme(theme)
        .pipe_ok()
}

pub fn build_app_window(scene: SceneKind, theme: Theme) -> anyhow::Result<AppWindow> {
    let source = A2uiContainerSource::open(scene)?;
    build_app_window_from_source(scene, theme, source)
}

trait PipeOk: Sized {
    fn pipe_ok(self) -> anyhow::Result<Self> {
        Ok(self)
    }
}
impl PipeOk for AppWindow {}

/// Pure-CPU smoke + borrowed-host closed-loop check proving `LocalContainer::from_source`
/// wraps the live A2UI `ContentHost`, routes borrowed-host edits through `DynamicRuntime`,
/// enables `submit_btn`, emits exactly one `submitTicket` action, and updates visible feedback
/// without ever calling `adapter.dispatch_event_json`.
pub fn verify_apphost_local_container_cpu() -> anyhow::Result<Value> {
    let mut verified_scenes = Vec::new();
    for scene in SceneKind::ALL {
        let mut container = build_local_container(&format!("verify-{}", scene.slug()), scene)?;
        let mut host_seen = false;
        container.with_host(&mut |host| {
            host_seen = host.focused().is_none() || host.focused().is_some();
        });
        ensure!(
            host_seen,
            "LocalContainer::from_source must borrow live A2UI ContentHost for {:?}",
            scene
        );
        let window = build_app_window(scene, Theme::LIGHT)
            .with_context(|| format!("AppWindow assembly failed for {:?}", scene))?;
        drop(window);
        verified_scenes.push(scene.slug());
    }

    // Real borrowed-host closed loop via LocalContainer::from_source (zero dispatch_event_json).
    let log: SharedOutboundLog = Arc::new(Mutex::new(Vec::new()));
    let mut source = A2uiContainerSource::open_with_ports(
        SceneKind::Form,
        BasicCatalogHostPorts::default(),
        Arc::clone(&log),
    )?;
    source.prime_layout();
    let summary_id = source
        .node_component_id("summary_input")
        .context("summary_input missing")?;
    let submit_id = source
        .node_component_id("submit_btn")
        .context("submit_btn missing")?;

    let mut container = LocalContainer::from_source("loop-check", source)
        .title("A2UI Closed Loop")
        .content_padding(Spacing::Loose.value());

    let mut initially_disabled = false;
    container.with_host(&mut |host| {
        initially_disabled = host
            .get(submit_id)
            .and_then(|n| n.component::<Button>())
            .is_some_and(Button::is_disabled);
    });
    ensure!(initially_disabled, "submit_btn must start disabled");

    // 1. Commit summary directly through borrowed ContentHost.
    container.with_host(&mut |host| {
        assert!(host.focus(Some(summary_id), true));
        host.event(&ContentEvent::Commit {
            text: "滚动锚点异常".to_owned(),
            replacement: None,
        });
    });

    let mut enabled_after_input = false;
    container.with_host(&mut |host| {
        enabled_after_input = host
            .get(submit_id)
            .and_then(|n| n.component::<Button>())
            .is_some_and(|b| !b.is_disabled());
    });
    ensure!(
        enabled_after_input,
        "submit_btn must become enabled after real borrowed-host input"
    );

    // 2. Activate submit_btn via Enter down/up directly through borrowed ContentHost.
    container.with_host(&mut |host| {
        assert!(host.focus(Some(submit_id), true));
        host.event(&ContentEvent::Key {
            key: ControlKey::Enter,
            down: true,
        });
        host.event(&ContentEvent::Key {
            key: ControlKey::Enter,
            down: false,
        });
    });

    let frames = log.lock().unwrap().clone();
    ensure!(
        frames.len() == 1,
        "expected exactly 1 outbound action frame, got {}: {frames:?}",
        frames.len()
    );
    let parsed: Value = serde_json::from_str(&frames[0])?;
    ensure!(
        parsed["action"]["name"].as_str() == Some("submitTicket"),
        "expected submitTicket action, got {parsed}"
    );
    ensure!(
        parsed["action"]["context"]["summary"].as_str() == Some("滚动锚点异常"),
        "expected committed summary in action context, got {parsed}"
    );

    let mut feedback_visible = false;
    container.with_host(&mut |host| {
        let mut text = LayoutStub;
        let frame = Rect::new(0.0, 0.0, 740.0, 600.0);
        let _ = host.render(
            &mut Scene::new(),
            &mut text,
            frame,
            frame,
            Palette::from(Theme::LIGHT),
        );
        feedback_visible = host
            .semantics()
            .iter()
            .any(|n| n.semantics.name.contains("已提交工单：滚动锚点异常"));
    });
    ensure!(
        feedback_visible,
        "visible submit confirmation feedback must appear in ContentHost semantics"
    );

    Ok(json!({
        "status": "passed",
        "mode": "LocalContainer::from_source",
        "borrowedHostClosedLoop": true,
        "actionCount": frames.len(),
        "scenes": verified_scenes
    }))
}

/// Verifies that repeated read-only `LocalContainer::with_host` visits keep geometry,
/// input lease, `can_repaint_current`, and `ax_publication_stamp` valid, and that the
/// real user pointer hit-test + click path focuses `summary_input` and submits `submit_btn`.
pub fn verify_apphost_with_host_ax_and_pointer_click_cpu() -> anyhow::Result<Value> {
    let log: SharedOutboundLog = Arc::new(Mutex::new(Vec::new()));
    let source = A2uiContainerSource::open_with_ports(
        SceneKind::Form,
        BasicCatalogHostPorts::default(),
        Arc::clone(&log),
    )?;
    let summary_id = source
        .node_component_id("summary_input")
        .context("summary_input missing")?;
    let submit_id = source
        .node_component_id("submit_btn")
        .context("submit_btn missing")?;

    let mut container = LocalContainer::from_source("ax-pointer-check", source)
        .title("A2UI AX + Pointer")
        .content_padding(Spacing::Loose.value());
    let frame = Rect::new(0.0, 0.0, 740.0, 600.0);

    // 1. Render once through with_host.
    container.with_host(&mut |host| {
        host.set_window_active(true);
        let mut text = LayoutStub;
        host.render(
            &mut Scene::new(),
            &mut text,
            frame,
            frame,
            Palette::from(Theme::LIGHT),
        )
        .expect("initial render");
    });

    // 2. Subsequent read-only with_host must see current geometry & valid repaint state.
    let mut stamp1 = 0u64;
    let mut summary_center = Point::new(0.0, 0.0);
    container.with_host(&mut |host| {
        assert!(
            host.semantic_scope().has_current_geometry(),
            "geometry must stay current after render with_host"
        );
        assert!(
            host.geometry_snapshot().is_some_and(|g| g.is_current()),
            "geometry snapshot must stay current after render with_host"
        );
        assert!(
            host.can_repaint_current(),
            "can_repaint_current must stay true after render with_host"
        );
        assert!(!host.needs_render(), "needs_render must stay false");
        stamp1 = host.ax_publication_stamp();
        let summary_node = host
            .semantics()
            .into_iter()
            .find(|n| n.id == summary_id)
            .expect("summary_input in semantics");
        summary_center = Point::new(
            summary_node.frame.min_x() + summary_node.frame.size.width * 0.5,
            summary_node.frame.min_y() + summary_node.frame.size.height * 0.5,
        );
        assert_eq!(
            host.pointer_hit_test(summary_center),
            Some(summary_id),
            "pointer_hit_test must resolve summary_input"
        );
    });

    // 3. Second read-only with_host must preserve ax_publication_stamp and geometry validity.
    let mut stamp2 = 0u64;
    container.with_host(&mut |host| {
        let _ = host.semantics();
        stamp2 = host.ax_publication_stamp();
        assert!(host.semantic_scope().has_current_geometry());
        assert!(host.can_repaint_current());
        assert!(!host.needs_render());
    });
    ensure!(
        stamp1 == stamp2,
        "read-only with_host changed ax_publication_stamp: {stamp1} != {stamp2}"
    );

    // 4. Real pointer click focuses summary_input, then commit enables submit_btn.
    container.with_host(&mut |host| {
        host.event(&ContentEvent::PointerDown(summary_center));
        host.event(&ContentEvent::PointerUp(summary_center));
        assert_eq!(
            host.focused(),
            Some(summary_id),
            "pointer click must focus summary_input"
        );
        host.event(&ContentEvent::Commit {
            text: "滚动锚点异常".to_owned(),
            replacement: None,
        });
    });

    // 5. Render enabled submit_btn and click it via real PointerDown/PointerUp.
    let mut submit_center = Point::new(0.0, 0.0);
    container.with_host(&mut |host| {
        let mut text = LayoutStub;
        host.render(
            &mut Scene::new(),
            &mut text,
            frame,
            frame,
            Palette::from(Theme::LIGHT),
        )
        .expect("render after commit");
        let submit_node = host
            .semantics()
            .into_iter()
            .find(|n| n.id == submit_id)
            .expect("submit_btn in semantics");
        submit_center = Point::new(
            submit_node.frame.min_x() + submit_node.frame.size.width * 0.5,
            submit_node.frame.min_y() + submit_node.frame.size.height * 0.5,
        );
        assert_eq!(
            host.pointer_hit_test(submit_center),
            Some(submit_id),
            "pointer_hit_test must resolve enabled submit_btn"
        );
        host.event(&ContentEvent::PointerDown(submit_center));
        host.event(&ContentEvent::PointerUp(submit_center));
    });

    let frames = log.lock().unwrap().clone();
    ensure!(
        frames.len() == 1,
        "expected exactly 1 outbound action from pointer click, got {}: {frames:?}",
        frames.len()
    );
    let parsed: Value = serde_json::from_str(&frames[0])?;
    ensure!(
        parsed["action"]["name"].as_str() == Some("submitTicket"),
        "expected submitTicket, got {parsed}"
    );
    ensure!(
        parsed["action"]["context"]["summary"].as_str() == Some("滚动锚点异常"),
        "expected summary in action context, got {parsed}"
    );

    // 6. Post-submit render + read-only visit keeps feedback visible and AX stamp stable.
    let mut stamp_after = 0u64;
    container.with_host(&mut |host| {
        let mut text = LayoutStub;
        host.render(
            &mut Scene::new(),
            &mut text,
            frame,
            frame,
            Palette::from(Theme::LIGHT),
        )
        .expect("post-submit render");
        assert!(
            host.semantics()
                .iter()
                .any(|n| n.semantics.name.contains("已提交工单：滚动锚点异常")),
            "feedback must be visible after pointer click submit"
        );
        stamp_after = host.ax_publication_stamp();
    });
    container.with_host(&mut |host| {
        assert!(host.semantic_scope().has_current_geometry());
        assert_eq!(host.ax_publication_stamp(), stamp_after);
    });

    Ok(json!({
        "status": "passed",
        "geometryCurrentAfterReadOnly": true,
        "axStampStable": true,
        "pointerClickSubmitted": true,
        "actionCount": frames.len()
    }))
}
