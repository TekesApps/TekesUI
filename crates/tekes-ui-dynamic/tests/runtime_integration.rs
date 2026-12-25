//! CPU integration tests driving real `ContentHost` and production TekesUI controls.
//!
//! Uses a custom test catalog ID (never the official A2UI Basic Catalog ID) and a
//! simplified protocol adapter with completely different wire keys to prove
//! protocol independence without implementing a second real protocol.

use std::collections::BTreeMap;
use std::rc::Rc;

use tekes_ui_controls::composition::{
    Button, ComponentId, Content, ContentEvent, PanelContent, ScrollContent, StackContent,
    TextContent, TextFieldContent,
};
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlKey, ScrollArea, TextEditBaseline, TextSurfaceHost,
    TextSurfaceTextRenderer,
};
use tekes_ui_dynamic::{
    ActionSpec, ApplyOutcome, BuildContext, CallId, CatalogComponentAdapter,
    CatalogFunctionAdapter, CatalogId, CheckSpec, ChildrenSpec, DataOp, DataStore, DraftSyncState,
    DynamicNodeSpec, DynamicOutboundEvent, DynamicRuntime, DynamicSurfaceMutation, DynamicValue,
    EvalExpr, FunctionEvalContext, InvocationPolicy, LocalCatalog, LocalCatalogRegistry, NodeKey,
    ProtocolAdapter, RecordingSink, RemoteTextOutcome, ResourceQuota, RuntimeError,
    RuntimeErrorKind, SessionId, SurfaceGeneration, UpdateOutcome,
};
use tekes_ui_scene::{Point, Rect, Scene, Size};
use tekes_ui_text::{Line, Paragraph};
use tekes_ui_tokens::{Palette, Rgba, Theme, proposal};

const TEST_CATALOG_ID: &str = "https://tekes.example/test/dynamic-core/v1";

struct CpuTextHost;

impl TextSurfaceTextRenderer for CpuTextHost {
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

impl TextSurfaceHost for CpuTextHost {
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

impl ButtonTextRenderer for CpuTextHost {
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

#[derive(Debug)]
struct VStackAdapter;

impl CatalogComponentAdapter for VStackAdapter {
    fn component_type(&self) -> &str {
        "VStack"
    }

    fn build(
        &self,
        _ctx: &BuildContext<'_>,
        id: ComponentId,
        children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        Ok(Content::new(id, StackContent::vertical(4.0, children)))
    }

    fn update(
        &self,
        _ctx: &BuildContext<'_>,
        _content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        Ok(UpdateOutcome::Applied)
    }
}

#[derive(Debug)]
struct ScrollAdapter;

impl CatalogComponentAdapter for ScrollAdapter {
    fn component_type(&self) -> &str {
        "ScrollBox"
    }

    fn is_fixed_slot(&self) -> bool {
        true
    }

    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        mut children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        let child = children.pop().ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::InvalidNodeSpec,
                "ScrollBox requires one child",
            )
        })?;
        let mut scroll = ScrollContent::new(ScrollArea::default(), child).scrollbar(true);
        if let Some(h) = ctx.props.get("height").and_then(DynamicValue::as_f64) {
            scroll.set_viewport_height(Some(h as f32));
        }
        Ok(Content::new(id, scroll))
    }

    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        if let Some(scroll) = content.component_mut::<ScrollContent>()
            && let Some(h) = ctx.props.get("height").and_then(DynamicValue::as_f64)
        {
            scroll.set_viewport_height(Some(h as f32));
        }
        Ok(UpdateOutcome::Applied)
    }
}

#[derive(Debug)]
struct PanelAdapter;

impl CatalogComponentAdapter for PanelAdapter {
    fn component_type(&self) -> &str {
        "Panel"
    }

    fn is_fixed_slot(&self) -> bool {
        true
    }

    fn build(
        &self,
        _ctx: &BuildContext<'_>,
        id: ComponentId,
        mut children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        let child = children.pop().ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::InvalidNodeSpec,
                "Panel requires one child",
            )
        })?;
        let panel = PanelContent::new(child).map_err(|err| {
            RuntimeError::new(RuntimeErrorKind::CompositionViolation, format!("{err}"))
        })?;
        Ok(Content::new(id, panel))
    }

    fn update(
        &self,
        _ctx: &BuildContext<'_>,
        _content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        Ok(UpdateOutcome::Applied)
    }
}

#[derive(Debug)]
struct LabelAdapter;

impl CatalogComponentAdapter for LabelAdapter {
    fn component_type(&self) -> &str {
        "Label"
    }

    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        _children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        let text = match ctx.props.get("text") {
            Some(DynamicValue::String(s)) => s.clone(),
            Some(DynamicValue::Number(n)) => format!("{n}"),
            Some(DynamicValue::Bool(b)) => b.to_string(),
            _ => String::new(),
        };
        Ok(Content::new(id, TextContent::new(text)))
    }

    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        if let Some(label) = content.component_mut::<TextContent>() {
            let text = match ctx.props.get("text") {
                Some(DynamicValue::String(s)) => s.clone(),
                Some(DynamicValue::Number(n)) => format!("{n}"),
                Some(DynamicValue::Bool(b)) => b.to_string(),
                _ => String::new(),
            };
            label.set_text(text);
        }
        Ok(UpdateOutcome::Applied)
    }
}

#[derive(Debug)]
struct InputAdapter;

impl CatalogComponentAdapter for InputAdapter {
    fn component_type(&self) -> &str {
        "Input"
    }

    fn is_interactive(&self) -> bool {
        true
    }

    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        _children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        let label = ctx
            .accessibility
            .label
            .as_deref()
            .or_else(|| ctx.props.get("label").and_then(DynamicValue::as_str))
            .unwrap_or("Input");
        let value = ctx
            .props
            .get("value")
            .and_then(DynamicValue::as_str)
            .unwrap_or("");
        Ok(Content::new(id, TextFieldContent::new(label, value)))
    }

    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        if let Some(field) = content.component_mut::<TextFieldContent>() {
            if let Some(label) = ctx
                .accessibility
                .label
                .as_deref()
                .or_else(|| ctx.props.get("label").and_then(DynamicValue::as_str))
            {
                field.set_label(label);
            }
            let first_err = ctx
                .checks
                .iter()
                .find(|c| !c.valid)
                .and_then(|c| c.message.clone());
            field.set_error(first_err);
        }
        Ok(UpdateOutcome::Applied)
    }

    fn text_edit_baseline(&self, content: &Content) -> Option<TextEditBaseline> {
        content
            .component::<TextFieldContent>()
            .map(|f| f.input().external_baseline())
    }

    fn is_composing(&self, content: &Content) -> bool {
        content
            .component::<TextFieldContent>()
            .is_some_and(|f| f.input().marked().is_some())
    }

    fn read_committed_input(&self, content: &Content) -> Option<DynamicValue> {
        let field = content.component::<TextFieldContent>()?;
        if field.input().marked().is_some() {
            return None;
        }
        Some(DynamicValue::String(field.text().to_owned()))
    }

    fn apply_controlled_text(
        &self,
        content: &mut Content,
        draft: &mut DraftSyncState,
        generation: SurfaceGeneration,
        text: String,
    ) -> Option<RemoteTextOutcome> {
        let field = content.component_mut::<TextFieldContent>()?;
        Some(draft.apply_remote_value(field, generation, text))
    }

    fn flush_controlled_text(
        &self,
        content: &mut Content,
        draft: &mut DraftSyncState,
        generation: SurfaceGeneration,
    ) -> Option<RemoteTextOutcome> {
        let field = content.component_mut::<TextFieldContent>()?;
        draft.flush_pending(field, generation)
    }

    fn flush_cancelled_composition(
        &self,
        content: &mut Content,
        draft: &mut DraftSyncState,
        generation: SurfaceGeneration,
    ) -> Option<RemoteTextOutcome> {
        let field = content.component_mut::<TextFieldContent>()?;
        draft.flush_after_composition_cancel(field, generation)
    }

    fn sync_editor_to_draft(
        &self,
        content: &Content,
        draft: &mut DraftSyncState,
    ) -> Option<String> {
        let field = content.component::<TextFieldContent>()?;
        draft.sync_from_editor(field, |_| Ok(())).ok().flatten()
    }
}

#[derive(Debug)]
struct ButtonAdapter;

impl CatalogComponentAdapter for ButtonAdapter {
    fn component_type(&self) -> &str {
        "ActionButton"
    }

    fn is_interactive(&self) -> bool {
        true
    }

    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        _children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        let label = ctx
            .props
            .get("label")
            .and_then(DynamicValue::as_str)
            .unwrap_or("Run");
        let disabled = ctx.checks.iter().any(|c| !c.valid);
        Ok(Content::new(id, Button::new(label).with_disabled(disabled)))
    }

    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        if let Some(btn) = content.component_mut::<Button>() {
            if let Some(label) = ctx.props.get("label").and_then(DynamicValue::as_str) {
                btn.set_label(label);
            }
            btn.set_disabled(ctx.checks.iter().any(|c| !c.valid));
        }
        Ok(UpdateOutcome::Applied)
    }
}

#[derive(Debug)]
struct LocalOnlyEcho;

impl CatalogFunctionAdapter for LocalOnlyEcho {
    fn name(&self) -> &str {
        "localEcho"
    }

    fn policy(&self) -> InvocationPolicy {
        InvocationPolicy::local_only()
    }

    fn call(
        &self,
        _ctx: &FunctionEvalContext<'_>,
        args: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError> {
        Ok(args.get("v").cloned().unwrap_or(DynamicValue::Null))
    }
}

#[derive(Debug)]
struct ReadRootTitle;

impl CatalogFunctionAdapter for ReadRootTitle {
    fn name(&self) -> &str {
        "readTitle"
    }

    fn policy(&self) -> InvocationPolicy {
        InvocationPolicy::local_or_remote()
    }

    fn call(
        &self,
        ctx: &FunctionEvalContext<'_>,
        _args: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError> {
        let p = tekes_ui_dynamic::AbsolutePath::parse("/title")?;
        Ok(ctx.data.get(&p).cloned().unwrap_or(DynamicValue::Null))
    }
}

#[derive(Debug)]
struct ActivatedOnlyFn;

impl CatalogFunctionAdapter for ActivatedOnlyFn {
    fn name(&self) -> &str {
        "openExternal"
    }

    fn policy(&self) -> InvocationPolicy {
        InvocationPolicy::local_user_activated()
    }

    fn call(
        &self,
        _ctx: &FunctionEvalContext<'_>,
        _args: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError> {
        Ok(DynamicValue::Bool(true))
    }
}

#[derive(Debug)]
struct RemoteOnlyFn;

impl CatalogFunctionAdapter for RemoteOnlyFn {
    fn name(&self) -> &str {
        "serverCheck"
    }

    fn policy(&self) -> InvocationPolicy {
        InvocationPolicy::remote_only()
    }

    fn call(
        &self,
        _ctx: &FunctionEvalContext<'_>,
        _args: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError> {
        Ok(DynamicValue::Bool(true))
    }
}

fn build_registry() -> LocalCatalogRegistry {
    let mut cat = LocalCatalog::new(TEST_CATALOG_ID, "1.0.0");
    cat.register_component(VStackAdapter);
    cat.register_component(ScrollAdapter);
    cat.register_component(PanelAdapter);
    cat.register_component(LabelAdapter);
    cat.register_component(InputAdapter);
    cat.register_component(ButtonAdapter);
    cat.register_function(LocalOnlyEcho).unwrap();
    cat.register_function(ReadRootTitle).unwrap();
    cat.register_function(ActivatedOnlyFn).unwrap();
    cat.register_function(RemoteOnlyFn).unwrap();

    let mut reg = LocalCatalogRegistry::new();
    reg.register_catalog(cat).unwrap();
    reg
}

fn obj(pairs: Vec<(&str, DynamicValue)>) -> DynamicValue {
    let mut map = BTreeMap::new();
    for (k, v) in pairs {
        map.insert(k.to_owned(), v);
    }
    DynamicValue::Object(map)
}

fn label_spec(key: &str, expr: EvalExpr) -> DynamicNodeSpec {
    let mut spec = DynamicNodeSpec::new(key, "Label");
    spec.props.insert("text".to_owned(), expr);
    spec
}

// ---------------------------------------------------------------------------
// 1. Protocol swappability via a simplified non-A2UI test adapter
// ---------------------------------------------------------------------------
#[derive(Debug)]
enum MiniWireIn {
    Mount {
        surf: String,
        cat: String,
        root: String,
        nodes: Vec<DynamicNodeSpec>,
        state: DynamicValue,
    },
    PatchSet {
        surf: String,
        target: String,
        val: DynamicValue,
    },
    PatchRemove {
        surf: String,
        target: String,
    },
}

#[derive(Debug, PartialEq)]
enum MiniWireOut {
    Emit {
        surf: String,
        epoch: u64,
        evt: String,
        ctx: BTreeMap<String, DynamicValue>,
    },
    Other(String),
}

#[derive(Debug)]
struct MinimalTestAdapter;

impl ProtocolAdapter for MinimalTestAdapter {
    type Inbound = MiniWireIn;
    type Outbound = MiniWireOut;
    type CodecError = String;

    fn decode(
        &mut self,
        inbound: Self::Inbound,
    ) -> Result<DynamicSurfaceMutation, Self::CodecError> {
        match inbound {
            MiniWireIn::Mount {
                surf,
                cat,
                root,
                nodes,
                state,
            } => Ok(DynamicSurfaceMutation::CreateSurface {
                surface_id: surf,
                default_catalog: Some(CatalogId(cat)),
                root_key: Some(NodeKey(root)),
                initial_data: Some(state),
                initial_nodes: nodes,
            }),
            MiniWireIn::PatchSet { surf, target, val } => {
                Ok(DynamicSurfaceMutation::ApplyDataOps {
                    surface_id: surf,
                    ops: vec![DataOp::Set {
                        path: target,
                        value: val,
                    }],
                })
            }
            MiniWireIn::PatchRemove { surf, target } => Ok(DynamicSurfaceMutation::ApplyDataOps {
                surface_id: surf,
                ops: vec![DataOp::Delete { path: target }],
            }),
        }
    }

    fn encode(
        &mut self,
        outbound: DynamicOutboundEvent,
    ) -> Result<Self::Outbound, Self::CodecError> {
        match outbound {
            DynamicOutboundEvent::UserAction {
                surface,
                action_name,
                context,
                ..
            } => Ok(MiniWireOut::Emit {
                surf: surface.surface_id,
                epoch: surface.generation.0,
                evt: action_name,
                ctx: context,
            }),
            other => Ok(MiniWireOut::Other(format!("{other:?}"))),
        }
    }
}

#[test]
fn protocol_swappability_with_minimal_test_adapter() {
    let mut rt = DynamicRuntime::new(build_registry(), ResourceQuota::default());
    let mut adapter = MinimalTestAdapter;
    let session = SessionId::from("s_proto");

    let mut root = DynamicNodeSpec::new("entry", "VStack");
    root.children = Some(ChildrenSpec::Static(vec![
        NodeKey::from("list_box"),
        NodeKey::from("btn_go"),
    ]));

    let mut list = DynamicNodeSpec::new("list_box", "VStack");
    list.children = Some(ChildrenSpec::Template {
        template_node: NodeKey::from("row_lbl"),
        data_path: "/rows".to_owned(),
        stable_key_field: Some("uid".to_owned()),
    });
    let row_lbl = label_spec("row_lbl", EvalExpr::CollectionIndex { offset: 1 });

    let mut btn = DynamicNodeSpec::new("btn_go", "ActionButton");
    btn.props
        .insert("label".to_owned(), EvalExpr::Literal("Go".into()));
    let mut payload = BTreeMap::new();
    payload.insert("note".to_owned(), EvalExpr::DataRef("/note".to_owned()));
    btn.action = Some(ActionSpec::EmitEvent {
        name: "trigger".to_owned(),
        payload,
    });

    rt.apply_with_adapter(
        &session,
        &mut adapter,
        MiniWireIn::Mount {
            surf: "main".to_owned(),
            cat: TEST_CATALOG_ID.to_owned(),
            root: "entry".to_owned(),
            nodes: vec![root, list, row_lbl, btn],
            state: obj(vec![
                ("note", DynamicValue::String("hello".to_owned())),
                (
                    "rows",
                    DynamicValue::Array(vec![
                        obj(vec![("uid", "a".into())]),
                        obj(vec![("uid", "b".into())]),
                    ]),
                ),
            ]),
        },
    )
    .unwrap();

    let btn_id = rt
        .node_component_id(&session, "main", &NodeKey::from("btn_go"))
        .unwrap();
    let button_mount = rt
        .surface_host(&session, "main")
        .unwrap()
        .semantic_mount(btn_id)
        .unwrap();
    let check_rows = |rt: &DynamicRuntime, expected: &[&str]| {
        let list_id = rt
            .node_component_id(&session, "main", &"list_box".into())
            .unwrap();
        let rows = rt
            .surface_host(&session, "main")
            .unwrap()
            .get(list_id)
            .unwrap()
            .component::<StackContent>()
            .unwrap()
            .children();
        assert_eq!(rows.len(), expected.len());
        for (row, text) in rows.iter().zip(expected) {
            assert_eq!(row.component::<TextContent>().unwrap().text(), *text);
        }
        rows.iter().map(Content::id).collect::<Vec<_>>()
    };
    let original = check_rows(&rt, &["1", "2"]);
    rt.apply_with_adapter(
        &session,
        &mut adapter,
        MiniWireIn::PatchSet {
            surf: "main".into(),
            target: "/rows".into(),
            val: DynamicValue::Array(vec![
                obj(vec![("uid", "x".into())]),
                obj(vec![("uid", "a".into())]),
                obj(vec![("uid", "b".into())]),
            ]),
        },
    )
    .unwrap();
    let updated = check_rows(&rt, &["1", "2", "3"]);
    assert!(!original.contains(&updated[0]));
    assert_eq!(&updated[1..], original.as_slice());
    assert_eq!(
        rt.surface_host(&session, "main")
            .unwrap()
            .semantic_mount(btn_id),
        Some(button_mount)
    );

    // Explicit Null via PatchSet preserves the key; PatchRemove deletes it.
    rt.apply_with_adapter(
        &session,
        &mut adapter,
        MiniWireIn::PatchSet {
            surf: "main".to_owned(),
            target: "/note".to_owned(),
            val: DynamicValue::Null,
        },
    )
    .unwrap();
    let note_path = tekes_ui_dynamic::AbsolutePath::parse("/note").unwrap();
    assert_eq!(
        rt.surface_data(&session, "main").unwrap().get(&note_path),
        Some(&DynamicValue::Null)
    );

    rt.apply_with_adapter(
        &session,
        &mut adapter,
        MiniWireIn::PatchRemove {
            surf: "main".to_owned(),
            target: "/note".to_owned(),
        },
    )
    .unwrap();
    assert_eq!(
        rt.surface_data(&session, "main").unwrap().get(&note_path),
        None
    );

    // Trigger real ContentHost button activation and encode through MinimalTestAdapter.
    let mut text = CpuTextHost;
    let frame = Rect::new(0.0, 0.0, 320.0, 240.0);
    rt.render_surface(
        &session,
        "main",
        &mut Scene::new(),
        &mut text,
        frame,
        frame,
        Palette::from(Theme::LIGHT),
    )
    .unwrap();
    assert!(
        rt.surface_host_mut(&session, "main")
            .unwrap()
            .focus(Some(btn_id), true)
    );
    let mut sink = RecordingSink::default();
    rt.dispatch_event(
        &session,
        "main",
        &ContentEvent::Key {
            key: ControlKey::Enter,
            down: true,
        },
        &mut sink,
    )
    .unwrap();
    rt.dispatch_event(
        &session,
        "main",
        &ContentEvent::Key {
            key: ControlKey::Enter,
            down: false,
        },
        &mut sink,
    )
    .unwrap();
    assert_eq!(sink.events.len(), 1);
    let out = adapter.encode(sink.events.pop().unwrap()).unwrap();
    assert!(matches!(out, MiniWireOut::Emit { evt, .. } if evt == "trigger"));
}

// ---------------------------------------------------------------------------
// 2. Null vs Delete & atomic quota rollback
// ---------------------------------------------------------------------------
#[test]
fn null_value_distinct_from_delete_and_atomic_quota_rollback() {
    let quota = ResourceQuota {
        max_data_bytes: 96,
        max_surfaces_per_session: 1,
        ..ResourceQuota::default()
    };
    let mut store = DataStore::new();
    store
        .apply_ops(
            &[
                DataOp::Set {
                    path: "/k".to_owned(),
                    value: DynamicValue::Null,
                },
                DataOp::Set {
                    path: "/ok".to_owned(),
                    value: "v".into(),
                },
            ],
            &quota,
        )
        .unwrap();
    let k = tekes_ui_dynamic::AbsolutePath::parse("/k").unwrap();
    assert!(store.contains(&k));
    assert_eq!(store.get(&k), Some(&DynamicValue::Null));

    // Batch with valid op followed by quota-exceeding op must roll back completely.
    let before = store.clone();
    let err = store
        .apply_ops(
            &[
                DataOp::Delete {
                    path: "/k".to_owned(),
                },
                DataOp::Set {
                    path: "/huge".to_owned(),
                    value: DynamicValue::String("x".repeat(200)),
                },
            ],
            &quota,
        )
        .unwrap_err();
    assert!(matches!(err.kind, RuntimeErrorKind::QuotaExceeded { .. }));
    assert_eq!(store, before);

    // Runtime surface quota check.
    let mut rt = DynamicRuntime::new(build_registry(), quota);
    let mut sink = RecordingSink::default();
    let session = SessionId::from("s_q");
    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::CreateSurface {
            surface_id: "a".to_owned(),
            default_catalog: Some(TEST_CATALOG_ID.into()),
            root_key: None,
            initial_data: None,
            initial_nodes: vec![label_spec("root", EvalExpr::Literal("hi".into()))],
        },
        &mut sink,
    )
    .unwrap();
    let err = rt
        .apply_mutation(
            &session,
            DynamicSurfaceMutation::CreateSurface {
                surface_id: "b".to_owned(),
                default_catalog: Some(TEST_CATALOG_ID.into()),
                root_key: None,
                initial_data: None,
                initial_nodes: vec![label_spec("root", EvalExpr::Literal("hi".into()))],
            },
            &mut sink,
        )
        .unwrap_err();
    assert!(matches!(err.kind, RuntimeErrorKind::QuotaExceeded { .. }));

    // CollectionIndex in root scope fails with ScopeViolation and leaves existing surface intact.
    let err = rt
        .apply_mutation(
            &session,
            DynamicSurfaceMutation::UpsertNodes {
                surface_id: "a".to_owned(),
                nodes: vec![label_spec("root", EvalExpr::CollectionIndex { offset: 0 })],
            },
            &mut sink,
        )
        .unwrap_err();
    assert_eq!(err.kind, RuntimeErrorKind::ScopeViolation);
}

// ---------------------------------------------------------------------------
// 3. Session & SurfaceGeneration isolation + function caller policy gates
// ---------------------------------------------------------------------------
#[test]
fn session_and_surface_generation_isolation_drops_stale_responses() {
    let mut rt = DynamicRuntime::new(build_registry(), ResourceQuota::default());
    let mut sink = RecordingSink::default();
    let s1 = SessionId::from("sess_1");
    let s2 = SessionId::from("sess_2");

    // Same surfaceId allowed in different sessions.
    for s in [&s1, &s2] {
        rt.apply_mutation(
            s,
            DynamicSurfaceMutation::CreateSurface {
                surface_id: "shared".to_owned(),
                default_catalog: Some(TEST_CATALOG_ID.into()),
                root_key: None,
                initial_data: Some(obj(vec![("title", format!("from-{s}").into())])),
                initial_nodes: vec![label_spec(
                    "root",
                    EvalExpr::FunctionCall {
                        catalog_id: None,
                        name: "missingRemoteFn".to_owned(),
                        args: BTreeMap::new(),
                    },
                )],
            },
            &mut sink,
        )
        .unwrap();
    }
    let old_gen = rt.surface_instance(&s1, "shared").unwrap().generation;
    let old_call_id = sink
        .events
        .iter()
        .find_map(|e| match e {
            DynamicOutboundEvent::RemoteFunctionCall {
                surface, call_id, ..
            } if surface.session_id == s1 => Some(call_id.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(rt.in_flight_rpc_count(&s1, "shared"), 1);

    // Delete & recreate same surfaceId in s1 -> generation advances; old RPC receipt is dropped.
    assert_eq!(
        rt.apply_mutation(
            &s1,
            DynamicSurfaceMutation::DeleteSurface {
                surface_id: "shared".to_owned(),
            },
            &mut sink,
        )
        .unwrap(),
        ApplyOutcome::Applied
    );
    assert_eq!(
        rt.apply_mutation(
            &s1,
            DynamicSurfaceMutation::DeleteSurface {
                surface_id: "shared".to_owned(),
            },
            &mut sink,
        )
        .unwrap(),
        ApplyOutcome::NoOp
    );
    rt.apply_mutation(
        &s1,
        DynamicSurfaceMutation::CreateSurface {
            surface_id: "shared".to_owned(),
            default_catalog: Some(TEST_CATALOG_ID.into()),
            root_key: None,
            initial_data: Some(obj(vec![("title", "new-gen".into())])),
            initial_nodes: vec![label_spec("root", EvalExpr::Literal("fresh".into()))],
        },
        &mut sink,
    )
    .unwrap();
    let new_gen = rt.surface_instance(&s1, "shared").unwrap().generation;
    assert!(new_gen > old_gen);
    assert_eq!(
        rt.apply_mutation(
            &s1,
            DynamicSurfaceMutation::ResolveRemoteCall {
                call_id: old_call_id,
                outcome: Ok(DynamicValue::String("stale".to_owned())),
            },
            &mut sink,
        )
        .unwrap(),
        ApplyOutcome::StaleDropped
    );

    // Remote invocation of LocalOnly and activation-required functions must be rejected.
    sink.events.clear();
    rt.apply_mutation(
        &s1,
        DynamicSurfaceMutation::InvokeLocalFunction {
            surface_id: Some("shared".to_owned()),
            call_id: "c1".into(),
            catalog_id: TEST_CATALOG_ID.into(),
            function_name: "localEcho".to_owned(),
            args: BTreeMap::new(),
        },
        &mut sink,
    )
    .unwrap();
    assert!(matches!(
        &sink.events[0],
        DynamicOutboundEvent::LocalFunctionResponse { outcome: Err(e), .. }
            if e.kind == RuntimeErrorKind::PermissionDenied
    ));

    rt.apply_mutation(
        &s1,
        DynamicSurfaceMutation::InvokeLocalFunction {
            surface_id: Some("shared".to_owned()),
            call_id: "c2".into(),
            catalog_id: TEST_CATALOG_ID.into(),
            function_name: "openExternal".to_owned(),
            args: BTreeMap::new(),
        },
        &mut sink,
    )
    .unwrap();
    assert!(matches!(
        &sink.events[1],
        DynamicOutboundEvent::LocalFunctionResponse { outcome: Err(e), .. }
            if e.kind == RuntimeErrorKind::UserActivationRequired
    ));

    // Omitting surface_id evaluates against an isolated empty root model, never leaking s1 data.
    rt.apply_mutation(
        &s1,
        DynamicSurfaceMutation::InvokeLocalFunction {
            surface_id: None,
            call_id: "c3".into(),
            catalog_id: TEST_CATALOG_ID.into(),
            function_name: "readTitle".to_owned(),
            args: BTreeMap::new(),
        },
        &mut sink,
    )
    .unwrap();
    assert!(matches!(
        &sink.events[2],
        DynamicOutboundEvent::LocalFunctionResponse {
            surface: None,
            outcome: Ok(DynamicValue::Null),
            ..
        }
    ));

    // RemoteOnly function cannot be evaluated inside a UI property binding.
    let err = rt
        .apply_mutation(
            &s1,
            DynamicSurfaceMutation::UpsertNodes {
                surface_id: "shared".to_owned(),
                nodes: vec![label_spec(
                    "root",
                    EvalExpr::FunctionCall {
                        catalog_id: None,
                        name: "serverCheck".to_owned(),
                        args: BTreeMap::new(),
                    },
                )],
            },
            &mut sink,
        )
        .unwrap_err();
    assert_eq!(err.kind, RuntimeErrorKind::PermissionDenied);
}

// ---------------------------------------------------------------------------
// 4. Incremental updates preserve real ContentHost mount, focus & scroll
// ---------------------------------------------------------------------------
#[test]
fn incremental_updates_preserve_real_content_host_mount_focus_and_scroll() {
    let mut rt = DynamicRuntime::new(build_registry(), ResourceQuota::default());
    let mut sink = RecordingSink::default();
    let session = SessionId::from("s_inc");

    let mut scroll = DynamicNodeSpec::new("root", "ScrollBox");
    scroll
        .props
        .insert("height".to_owned(), EvalExpr::Literal(40.0.into()));
    scroll.single_child = Some(NodeKey::from("col"));

    let mut col = DynamicNodeSpec::new("col", "VStack");
    let mut ids = vec![NodeKey::from("hdr"), NodeKey::from("inp")];
    for i in 0..8 {
        ids.push(NodeKey::from(format!("pad_{i}").as_str()));
    }
    col.children = Some(ChildrenSpec::Static(ids));

    let hdr = label_spec("hdr", EvalExpr::DataRef("/hdr".to_owned()));
    let mut inp = DynamicNodeSpec::new("inp", "Input");
    inp.props
        .insert("label".to_owned(), EvalExpr::Literal("Name".into()));
    inp.props
        .insert("value".to_owned(), EvalExpr::Literal("seed".into()));
    inp.two_way_binding = Some("/name".to_owned());

    let mut nodes = vec![scroll, col, hdr, inp];
    for i in 0..8 {
        nodes.push(label_spec(
            &format!("pad_{i}"),
            EvalExpr::Literal(format!("row-{i}").into()),
        ));
    }

    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::CreateSurface {
            surface_id: "s".to_owned(),
            default_catalog: Some(TEST_CATALOG_ID.into()),
            root_key: None,
            initial_data: Some(obj(vec![("hdr", "v1".into()), ("name", "seed".into())])),
            initial_nodes: nodes,
        },
        &mut sink,
    )
    .unwrap();

    let mut text = CpuTextHost;
    let frame = Rect::new(0.0, 0.0, 240.0, 40.0);
    rt.render_surface(
        &session,
        "s",
        &mut Scene::new(),
        &mut text,
        frame,
        frame,
        Palette::from(Theme::LIGHT),
    )
    .unwrap();

    let scroll_cid = rt
        .node_component_id(&session, "s", &NodeKey::from("root"))
        .unwrap();
    let inp_cid = rt
        .node_component_id(&session, "s", &NodeKey::from("inp"))
        .unwrap();
    let hdr_cid = rt
        .node_component_id(&session, "s", &NodeKey::from("hdr"))
        .unwrap();

    let host = rt.surface_host_mut(&session, "s").unwrap();
    let scroll_mount_before = host.semantic_mount(scroll_cid).unwrap();
    let inp_mount_before = host.semantic_mount(inp_cid).unwrap();
    assert!(host.focus(Some(inp_cid), true));
    let sc = host
        .get_mut(scroll_cid)
        .unwrap()
        .component_mut::<ScrollContent>()
        .unwrap();
    assert!(sc.scroll_to(0.0, 24.0));
    let offset_before = sc.offset();
    assert!(offset_before.y > 0.0);

    // Update header data and reorder trailing siblings.
    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::ApplyDataOps {
            surface_id: "s".to_owned(),
            ops: vec![DataOp::Set {
                path: "/hdr".to_owned(),
                value: "v2".into(),
            }],
        },
        &mut sink,
    )
    .unwrap();
    let mut updated_col = DynamicNodeSpec::new("col", "VStack");
    let mut new_ids = vec![NodeKey::from("hdr"), NodeKey::from("inp")];
    for i in (0..8).rev() {
        new_ids.push(NodeKey::from(format!("pad_{i}").as_str()));
    }
    updated_col.children = Some(ChildrenSpec::Static(new_ids));
    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::UpsertNodes {
            surface_id: "s".to_owned(),
            nodes: vec![updated_col],
        },
        &mut sink,
    )
    .unwrap();

    let host = rt.surface_host(&session, "s").unwrap();
    assert_eq!(host.semantic_mount(scroll_cid), Some(scroll_mount_before));
    assert_eq!(host.semantic_mount(inp_cid), Some(inp_mount_before));
    assert_eq!(host.focused(), Some(inp_cid));
    assert_eq!(
        host.get(scroll_cid)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .offset(),
        offset_before
    );
    assert_eq!(
        host.get(hdr_cid)
            .unwrap()
            .component::<TextContent>()
            .unwrap()
            .text(),
        "v2"
    );
}

// ---------------------------------------------------------------------------
// 5. Real IME preedit & DraftJournal protection
// ---------------------------------------------------------------------------
#[test]
fn real_ime_preedit_and_draft_journal_protection() {
    let mut rt = DynamicRuntime::new(build_registry(), ResourceQuota::default());
    let mut sink = RecordingSink::default();
    let session = SessionId::from("s_ime");

    let mut inp = DynamicNodeSpec::new("root", "Input");
    inp.props
        .insert("label".to_owned(), EvalExpr::Literal("Bio".into()));
    inp.props
        .insert("value".to_owned(), EvalExpr::Literal("abc".into()));
    inp.two_way_binding = Some("/bio".to_owned());

    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::CreateSurface {
            surface_id: "s".to_owned(),
            default_catalog: Some(TEST_CATALOG_ID.into()),
            root_key: None,
            initial_data: Some(obj(vec![("bio", "abc".into())])),
            initial_nodes: vec![inp],
        },
        &mut sink,
    )
    .unwrap();

    let inp_cid = rt
        .node_component_id(&session, "s", &NodeKey::from("root"))
        .unwrap();
    rt.surface_host_mut(&session, "s")
        .unwrap()
        .focus(Some(inp_cid), true);

    // Start real IME composition.
    rt.dispatch_event(
        &session,
        "s",
        &ContentEvent::Preedit {
            text: "zhong".to_owned(),
            selection: 5..5,
            clauses: std::iter::once(0..5).collect(),
            replacement: None,
        },
        &mut sink,
    )
    .unwrap();
    assert!(rt.surface_host(&session, "s").unwrap().is_composing());
    let bio_path = tekes_ui_dynamic::AbsolutePath::parse("/bio").unwrap();
    // Uncommitted preedit must never leak into DataStore or DraftJournal.
    assert_eq!(
        rt.surface_data(&session, "s").unwrap().get(&bio_path),
        Some(&DynamicValue::String("abc".to_owned()))
    );
    assert_eq!(
        rt.draft_state(&session, "s", inp_cid)
            .unwrap()
            .journal()
            .current()
            .payload,
        "abc"
    );

    // Remote update arrives during preedit -> deferred without disturbing marked text.
    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::ApplyDataOps {
            surface_id: "s".to_owned(),
            ops: vec![DataOp::Set {
                path: "/bio".to_owned(),
                value: "remote".into(),
            }],
        },
        &mut sink,
    )
    .unwrap();
    assert!(rt.surface_host(&session, "s").unwrap().is_composing());
    assert!(
        rt.draft_state(&session, "s", inp_cid)
            .unwrap()
            .pending_external()
            .is_some()
    );

    // Unmark commits "zhongabc" -> StaleBaseline must preserve user's committed text,
    // clear the pending patch, and sync "zhongabc" into DataStore & DraftJournal.
    rt.dispatch_event(&session, "s", &ContentEvent::Unmark, &mut sink)
        .unwrap();
    assert!(!rt.surface_host(&session, "s").unwrap().is_composing());
    assert_eq!(
        rt.surface_host(&session, "s")
            .unwrap()
            .get(inp_cid)
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .text(),
        "zhongabc"
    );
    assert!(
        rt.draft_state(&session, "s", inp_cid)
            .unwrap()
            .pending_external()
            .is_none()
    );
    assert_eq!(
        rt.surface_data(&session, "s").unwrap().get(&bio_path),
        Some(&DynamicValue::String("zhongabc".to_owned()))
    );
    assert_eq!(
        rt.draft_state(&session, "s", inp_cid)
            .unwrap()
            .journal()
            .current()
            .payload,
        "zhongabc"
    );

    // Clean remote update when idle and baseline matches applies normally.
    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::ApplyDataOps {
            surface_id: "s".to_owned(),
            ops: vec![DataOp::Set {
                path: "/bio".to_owned(),
                value: "synced-from-remote".into(),
            }],
        },
        &mut sink,
    )
    .unwrap();
    assert_eq!(
        rt.surface_host(&session, "s")
            .unwrap()
            .get(inp_cid)
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .text(),
        "synced-from-remote"
    );

    // New user commit protects local draft from stale remote overwrite.
    rt.dispatch_event(
        &session,
        "s",
        &ContentEvent::Preedit {
            text: "pin".to_owned(),
            selection: 3..3,
            clauses: std::iter::once(0..3).collect(),
            replacement: None,
        },
        &mut sink,
    )
    .unwrap();
    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::ApplyDataOps {
            surface_id: "s".to_owned(),
            ops: vec![DataOp::Set {
                path: "/bio".to_owned(),
                value: "stale-remote".into(),
            }],
        },
        &mut sink,
    )
    .unwrap();
    rt.dispatch_event(
        &session,
        "s",
        &ContentEvent::Commit {
            text: "中文".to_owned(),
            replacement: None,
        },
        &mut sink,
    )
    .unwrap();
    let final_text = rt
        .surface_host(&session, "s")
        .unwrap()
        .get(inp_cid)
        .unwrap()
        .component::<TextFieldContent>()
        .unwrap()
        .text()
        .to_owned();
    assert!(final_text.contains("中文"));
    assert_ne!(final_text, "stale-remote");

    // Deferred patch from an older SurfaceGeneration is dropped on flush.
    let mut field = TextFieldContent::new("Draft", "base");
    let mut draft = DraftSyncState::new("d1", "base", field.input().external_baseline()).unwrap();
    field.set_composition_preview("pre", 3..3, None, std::iter::once(0..3).collect());
    assert_eq!(
        draft.apply_remote_value(&mut field, SurfaceGeneration(1), "old-gen".to_owned()),
        RemoteTextOutcome::DeferredComposition
    );
    field.unmark();
    assert_eq!(
        draft.flush_pending(&mut field, SurfaceGeneration(2)),
        Some(RemoteTextOutcome::StaleGenerationDropped)
    );
}

#[test]
fn paths_policies_and_strict_catalog_resolution() {
    // RFC 6901 unescaping and invalid escape rejection.
    let p = tekes_ui_dynamic::AbsolutePath::parse("//a~1b//c~0d/").unwrap();
    assert_eq!(p.segments(), &["a/b", "c~d"]);
    assert_eq!(p.as_pointer(), "/a~1b/c~0d");
    assert_eq!(
        tekes_ui_dynamic::AbsolutePath::parse("/bad~2esc")
            .unwrap_err()
            .kind,
        RuntimeErrorKind::InvalidDataPath
    );

    // InvocationPolicy forbids activation_required combined with remote caller access.
    let bad_policy = InvocationPolicy {
        callers: tekes_ui_dynamic::CallerScope::LocalOrRemote,
        activation_required: true,
    };
    assert_eq!(
        bad_policy.validate("unsafeFn").unwrap_err().kind,
        RuntimeErrorKind::PermissionDenied
    );

    // LocalCatalogRegistry never falls back to an unrelated registered catalog.
    let reg = build_registry();
    assert_eq!(
        reg.resolve(None, None).unwrap_err().kind,
        RuntimeErrorKind::CatalogNotFound
    );
    assert_eq!(
        reg.resolve(Some(&CatalogId::from("missing")), None)
            .unwrap_err()
            .kind,
        RuntimeErrorKind::CatalogNotFound
    );
}

// ---------------------------------------------------------------------------
// 6. Keyless template misbinding protection vs keyed template identity retention
// ---------------------------------------------------------------------------
#[test]
fn keyless_template_prevents_misbinding_while_keyed_template_preserves_identity() {
    let mut rt = DynamicRuntime::new(build_registry(), ResourceQuota::default());
    let mut sink = RecordingSink::default();
    let session = SessionId::from("s_tpl");

    // Keyless template
    let mut list = DynamicNodeSpec::new("root", "VStack");
    list.children = Some(ChildrenSpec::Template {
        template_node: NodeKey::from("row"),
        data_path: "/items".to_owned(),
        stable_key_field: None,
    });
    let mut row = DynamicNodeSpec::new("row", "Input");
    row.props
        .insert("value".to_owned(), EvalExpr::DataRef("text".to_owned()));
    row.two_way_binding = Some("text".to_owned());

    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::CreateSurface {
            surface_id: "keyless".to_owned(),
            default_catalog: Some(TEST_CATALOG_ID.into()),
            root_key: None,
            initial_data: Some(obj(vec![(
                "items",
                DynamicValue::Array(vec![
                    obj(vec![("text", "A".into())]),
                    obj(vec![("text", "B".into())]),
                ]),
            )])),
            initial_nodes: vec![list, row],
        },
        &mut sink,
    )
    .unwrap();

    let children_before: Vec<(ComponentId, u64)> = {
        let host = rt.surface_host(&session, "keyless").unwrap();
        let root_id = rt
            .node_component_id(&session, "keyless", &NodeKey::from("root"))
            .unwrap();
        host.get(root_id)
            .unwrap()
            .component::<StackContent>()
            .unwrap()
            .children()
            .iter()
            .map(|c| (c.id(), c.mount_identity()))
            .collect()
    };
    assert_eq!(children_before.len(), 2);

    // Pure tail append preserves prefix identities.
    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::ApplyDataOps {
            surface_id: "keyless".to_owned(),
            ops: vec![DataOp::Set {
                path: "/items".to_owned(),
                value: DynamicValue::Array(vec![
                    obj(vec![("text", "A".into())]),
                    obj(vec![("text", "B".into())]),
                    obj(vec![("text", "C".into())]),
                ]),
            }],
        },
        &mut sink,
    )
    .unwrap();
    let children_after_append: Vec<(ComponentId, u64)> = {
        let host = rt.surface_host(&session, "keyless").unwrap();
        let root_id = rt
            .node_component_id(&session, "keyless", &NodeKey::from("root"))
            .unwrap();
        host.get(root_id)
            .unwrap()
            .component::<StackContent>()
            .unwrap()
            .children()
            .iter()
            .map(|c| (c.id(), c.mount_identity()))
            .collect()
    };
    assert_eq!(&children_after_append[..2], &children_before[..2]);

    // Reorder without stable key must allocate fresh ComponentId/mount (never reuse old index).
    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::ApplyDataOps {
            surface_id: "keyless".to_owned(),
            ops: vec![DataOp::Set {
                path: "/items".to_owned(),
                value: DynamicValue::Array(vec![
                    obj(vec![("text", "C".into())]),
                    obj(vec![("text", "B".into())]),
                    obj(vec![("text", "A".into())]),
                ]),
            }],
        },
        &mut sink,
    )
    .unwrap();
    let children_after_reorder: Vec<(ComponentId, u64)> = {
        let host = rt.surface_host(&session, "keyless").unwrap();
        let root_id = rt
            .node_component_id(&session, "keyless", &NodeKey::from("root"))
            .unwrap();
        host.get(root_id)
            .unwrap()
            .component::<StackContent>()
            .unwrap()
            .children()
            .iter()
            .map(|c| (c.id(), c.mount_identity()))
            .collect()
    };
    for (old_id, old_mount) in &children_after_append {
        assert!(
            children_after_reorder
                .iter()
                .all(|(id, mount)| id != old_id && mount != old_mount)
        );
    }

    // Keyed template retains exact ComponentId and mount identity across reorder.
    let mut klist = DynamicNodeSpec::new("root", "VStack");
    klist.children = Some(ChildrenSpec::Template {
        template_node: NodeKey::from("row"),
        data_path: "/items".to_owned(),
        stable_key_field: Some("id".to_owned()),
    });
    let mut krow = DynamicNodeSpec::new("row", "Input");
    krow.props
        .insert("value".to_owned(), EvalExpr::DataRef("text".to_owned()));
    krow.two_way_binding = Some("text".to_owned());

    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::CreateSurface {
            surface_id: "keyed".to_owned(),
            default_catalog: Some(TEST_CATALOG_ID.into()),
            root_key: None,
            initial_data: Some(obj(vec![(
                "items",
                DynamicValue::Array(vec![
                    obj(vec![("id", "k1".into()), ("text", "one".into())]),
                    obj(vec![("id", "k2".into()), ("text", "two".into())]),
                ]),
            )])),
            initial_nodes: vec![klist, krow],
        },
        &mut sink,
    )
    .unwrap();
    let keyed_before: Vec<(ComponentId, u64)> = {
        let host = rt.surface_host(&session, "keyed").unwrap();
        let root_id = rt
            .node_component_id(&session, "keyed", &NodeKey::from("root"))
            .unwrap();
        host.get(root_id)
            .unwrap()
            .component::<StackContent>()
            .unwrap()
            .children()
            .iter()
            .map(|c| (c.id(), c.mount_identity()))
            .collect()
    };
    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::ApplyDataOps {
            surface_id: "keyed".to_owned(),
            ops: vec![DataOp::Set {
                path: "/items".to_owned(),
                value: DynamicValue::Array(vec![
                    obj(vec![("id", "k2".into()), ("text", "two".into())]),
                    obj(vec![("id", "k1".into()), ("text", "one".into())]),
                ]),
            }],
        },
        &mut sink,
    )
    .unwrap();
    let keyed_after: Vec<(ComponentId, u64)> = {
        let host = rt.surface_host(&session, "keyed").unwrap();
        let root_id = rt
            .node_component_id(&session, "keyed", &NodeKey::from("root"))
            .unwrap();
        host.get(root_id)
            .unwrap()
            .component::<StackContent>()
            .unwrap()
            .children()
            .iter()
            .map(|c| (c.id(), c.mount_identity()))
            .collect()
    };
    assert_eq!(keyed_after[0], keyed_before[1]);
    assert_eq!(keyed_after[1], keyed_before[0]);
}

// ---------------------------------------------------------------------------
// 7. NestedInteractive rejection & fixed-slot container updates
// ---------------------------------------------------------------------------
#[test]
fn nested_interactive_and_fixed_slot_guards() {
    let mut rt = DynamicRuntime::new(build_registry(), ResourceQuota::default());
    let mut sink = RecordingSink::default();
    let session = SessionId::from("s_guard");

    let mut outer = DynamicNodeSpec::new("root", "ActionButton");
    outer.single_child = Some(NodeKey::from("inner"));
    let inner = DynamicNodeSpec::new("inner", "Input");
    let err = rt
        .apply_mutation(
            &session,
            DynamicSurfaceMutation::CreateSurface {
                surface_id: "bad".to_owned(),
                default_catalog: Some(TEST_CATALOG_ID.into()),
                root_key: None,
                initial_data: None,
                initial_nodes: vec![outer, inner],
            },
            &mut sink,
        )
        .unwrap_err();
    assert_eq!(err.kind, RuntimeErrorKind::NestedInteractive);
    assert!(rt.surface_instance(&session, "bad").is_none());

    // PanelContent (fixed_slots) wraps a mutable VStack safely across incremental updates.
    let mut panel = DynamicNodeSpec::new("root", "Panel");
    panel.single_child = Some(NodeKey::from("body"));
    let mut body = DynamicNodeSpec::new("body", "VStack");
    body.children = Some(ChildrenSpec::Static(vec![NodeKey::from("lbl")]));
    let lbl = label_spec("lbl", EvalExpr::DataRef("/msg".to_owned()));
    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::CreateSurface {
            surface_id: "ok".to_owned(),
            default_catalog: Some(TEST_CATALOG_ID.into()),
            root_key: None,
            initial_data: Some(obj(vec![("msg", "hello".into())])),
            initial_nodes: vec![panel, body, lbl],
        },
        &mut sink,
    )
    .unwrap();
    let panel_cid = rt
        .node_component_id(&session, "ok", &NodeKey::from("root"))
        .unwrap();
    let panel_mount = rt
        .surface_host(&session, "ok")
        .unwrap()
        .semantic_mount(panel_cid)
        .unwrap();
    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::ApplyDataOps {
            surface_id: "ok".to_owned(),
            ops: vec![DataOp::Set {
                path: "/msg".to_owned(),
                value: "updated".into(),
            }],
        },
        &mut sink,
    )
    .unwrap();
    assert_eq!(
        rt.surface_host(&session, "ok")
            .unwrap()
            .semantic_mount(panel_cid),
        Some(panel_mount)
    );
}

// ---------------------------------------------------------------------------
// 8. Independent acceptance regression suite (#571 repair)
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct StrictCell(&'static str);

fn strict_cell_value<'a>(c: &'a BuildContext<'_>) -> &'a str {
    c.props
        .get("s")
        .and_then(DynamicValue::as_str)
        .unwrap_or("pending")
}

impl CatalogComponentAdapter for StrictCell {
    fn component_type(&self) -> &str {
        self.0
    }

    fn build(
        &self,
        c: &BuildContext<'_>,
        id: ComponentId,
        ch: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        if strict_cell_value(c) == "bad" {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidNodeSpec,
                "bad initial",
            ));
        }
        Ok(if self.0 == "group" {
            Content::new(id, StackContent::vertical(4.0, ch))
        } else {
            Content::new(id, TextContent::new(strict_cell_value(c)))
        })
    }

    fn update(
        &self,
        c: &BuildContext<'_>,
        node: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        if strict_cell_value(c) == "bad" {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidNodeSpec,
                "bad update",
            ));
        }
        if self.0 == "group" {
            return Ok(UpdateOutcome::Applied);
        }
        if node.component::<TextContent>().unwrap().text() == strict_cell_value(c) {
            return Ok(UpdateOutcome::Applied);
        }
        Ok(UpdateOutcome::NeedsRebuild)
    }
}

#[derive(Debug)]
struct FixedFrame;

impl CatalogComponentAdapter for FixedFrame {
    fn component_type(&self) -> &str {
        "fixed"
    }

    fn is_fixed_slot(&self) -> bool {
        true
    }

    fn build(
        &self,
        _ctx: &BuildContext<'_>,
        id: ComponentId,
        mut children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        let child = children.pop().ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::InvalidNodeSpec,
                "fixed requires one child",
            )
        })?;
        PanelContent::new(child)
            .map(|p| Content::new(id, p))
            .map_err(|err| {
                RuntimeError::new(RuntimeErrorKind::CompositionViolation, format!("{err}"))
            })
    }

    fn update(
        &self,
        _ctx: &BuildContext<'_>,
        _content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        Ok(UpdateOutcome::Applied)
    }
}

#[derive(Debug)]
struct StrictLabel;

impl CatalogComponentAdapter for StrictLabel {
    fn component_type(&self) -> &str {
        "slabel"
    }

    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        _children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        let text = ctx
            .props
            .get("s")
            .and_then(DynamicValue::as_str)
            .unwrap_or("");
        if text == "bad" {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidNodeSpec,
                "bad slabel build",
            ));
        }
        Ok(Content::new(id, TextContent::new(text)))
    }

    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        let text = ctx
            .props
            .get("s")
            .and_then(DynamicValue::as_str)
            .unwrap_or("");
        if text == "bad" {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidNodeSpec,
                "bad slabel update",
            ));
        }
        if let Some(lbl) = content.component_mut::<TextContent>() {
            lbl.set_text(text);
        }
        Ok(UpdateOutcome::Applied)
    }
}

fn make_mini_runtime() -> DynamicRuntime {
    let mut r = LocalCatalogRegistry::new();
    let mut c = LocalCatalog::new("mini", "1");
    c.register_component(StrictCell("label"));
    c.register_component(StrictCell("group"));
    c.register_component(StrictLabel);
    c.register_component(FixedFrame);
    c.register_component(InputAdapter);
    c.register_component(ButtonAdapter);
    r.register_catalog(c).unwrap();
    DynamicRuntime::new(r, ResourceQuota::default())
}

fn mini_session() -> SessionId {
    "test".into()
}

fn mini_set(path: &str, v: &str) -> DynamicSurfaceMutation {
    DynamicSurfaceMutation::ApplyDataOps {
        surface_id: "one".into(),
        ops: vec![DataOp::Set {
            path: path.into(),
            value: DynamicValue::String(v.into()),
        }],
    }
}

fn mini_start(nodes: Vec<DynamicNodeSpec>, data: DynamicValue) -> DynamicSurfaceMutation {
    DynamicSurfaceMutation::CreateSurface {
        surface_id: "one".into(),
        root_key: Some("r".into()),
        initial_nodes: nodes,
        default_catalog: Some("mini".into()),
        initial_data: Some(data),
    }
}

fn mini_label(k: &str, path: &str) -> DynamicNodeSpec {
    let mut n = DynamicNodeSpec::new(k, "label");
    n.props.insert("s".into(), EvalExpr::DataRef(path.into()));
    n
}

fn mini_remote(k: &str, key_expr: EvalExpr) -> DynamicNodeSpec {
    let mut n = DynamicNodeSpec::new(k, "label");
    n.props.insert(
        "s".into(),
        EvalExpr::FunctionCall {
            catalog_id: Some("mini".into()),
            name: "lookup".into(),
            args: [("k".into(), key_expr)].into(),
        },
    );
    n
}

fn mini_display(r: &DynamicRuntime, k: &str) -> String {
    let id = r
        .node_component_id(&mini_session(), "one", &k.into())
        .unwrap();
    r.surface_host(&mini_session(), "one")
        .unwrap()
        .get(id)
        .unwrap()
        .component::<TextContent>()
        .unwrap()
        .text()
        .to_owned()
}

fn mini_rpc_ids(log: &RecordingSink) -> Vec<CallId> {
    log.events
        .iter()
        .filter_map(|e| {
            if let DynamicOutboundEvent::RemoteFunctionCall { call_id, .. } = e {
                Some(call_id.clone())
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn failed_update_keeps_model_and_view_and_rolls_back_earlier_siblings() {
    // 1. Exact reproduction of independent probe failure.
    let mut r = make_mini_runtime();
    let mut log = RecordingSink::default();
    r.apply_mutation(
        &mini_session(),
        mini_start(
            vec![mini_label("r", "/v")],
            obj(vec![("v", "original".into())]),
        ),
        &mut log,
    )
    .unwrap();
    let old = r.surface_data(&mini_session(), "one").unwrap().clone();
    assert_eq!(mini_display(&r, "r"), "original");
    assert!(
        r.apply_mutation(&mini_session(), mini_set("/v", "bad"), &mut log)
            .is_err()
    );
    assert_eq!(r.surface_data(&mini_session(), "one"), Some(&old));
    assert_eq!(mini_display(&r, "r"), "original");

    // 2. Multi-sibling partial failure: sibling 1 Applied, sibling 2 NeedsRebuild, sibling 3 fails.
    let mut r2 = make_mini_runtime();
    let mut log2 = RecordingSink::default();
    let mut root = DynamicNodeSpec::new("r", "group");
    root.children = Some(ChildrenSpec::Static(vec![
        "a".into(),
        "b".into(),
        "c".into(),
    ]));
    let mut sib_a = DynamicNodeSpec::new("a", "slabel");
    sib_a
        .props
        .insert("s".into(), EvalExpr::DataRef("/a".into()));
    let sib_b = mini_label("b", "/b");
    let sib_c = mini_label("c", "/c");
    r2.apply_mutation(
        &mini_session(),
        mini_start(
            vec![root, sib_a, sib_b, sib_c],
            obj(vec![
                ("a", "old-a".into()),
                ("b", "old-b".into()),
                ("c", "old-c".into()),
            ]),
        ),
        &mut log2,
    )
    .unwrap();
    let old_data = r2.surface_data(&mini_session(), "one").unwrap().clone();
    let b_cid = r2
        .node_component_id(&mini_session(), "one", &"b".into())
        .unwrap();
    let b_mount = r2
        .surface_host(&mini_session(), "one")
        .unwrap()
        .semantic_mount(b_cid)
        .unwrap();
    let err = r2
        .apply_mutation(
            &mini_session(),
            DynamicSurfaceMutation::ApplyDataOps {
                surface_id: "one".into(),
                ops: vec![
                    DataOp::Set {
                        path: "/a".into(),
                        value: "new-a".into(),
                    },
                    DataOp::Set {
                        path: "/b".into(),
                        value: "new-b".into(),
                    },
                    DataOp::Set {
                        path: "/c".into(),
                        value: "bad".into(),
                    },
                ],
            },
            &mut log2,
        )
        .unwrap_err();
    assert_eq!(err.kind, RuntimeErrorKind::InvalidNodeSpec);
    assert_eq!(r2.surface_data(&mini_session(), "one"), Some(&old_data));
    assert_eq!(mini_display(&r2, "a"), "old-a");
    assert_eq!(mini_display(&r2, "b"), "old-b");
    assert_eq!(mini_display(&r2, "c"), "old-c");
    assert_eq!(
        r2.surface_host(&mini_session(), "one")
            .unwrap()
            .semantic_mount(b_cid),
        Some(b_mount)
    );

    // 3. UpsertNodes failure must leave prior specs and view completely intact.
    let mut bad_a = DynamicNodeSpec::new("a", "slabel");
    bad_a
        .props
        .insert("s".into(), EvalExpr::Literal("bad".into()));
    assert!(
        r2.apply_mutation(
            &mini_session(),
            DynamicSurfaceMutation::UpsertNodes {
                surface_id: "one".into(),
                nodes: vec![bad_a],
            },
            &mut log2,
        )
        .is_err()
    );
    assert_eq!(mini_display(&r2, "a"), "old-a");
    // Prior spec for "a" (bound to /a) must still drive updates.
    r2.apply_mutation(&mini_session(), mini_set("/a", "good-a"), &mut log2)
        .unwrap();
    assert_eq!(mini_display(&r2, "a"), "good-a");
}

#[test]
fn requested_rebuild_and_fixed_slot_updates_are_not_ignored() {
    // 1. Direct NeedsRebuild updates visible value.
    let mut r = make_mini_runtime();
    let mut log = RecordingSink::default();
    r.apply_mutation(
        &mini_session(),
        mini_start(
            vec![mini_label("r", "/v")],
            obj(vec![("v", "original".into())]),
        ),
        &mut log,
    )
    .unwrap();
    r.apply_mutation(&mini_session(), mini_set("/v", "new"), &mut log)
        .unwrap();
    assert_eq!(mini_display(&r, "r"), "new");

    // 2. Fixed-slot container wrapping a NeedsRebuild child must propagate rebuild cleanly.
    let mut r2 = make_mini_runtime();
    let mut log2 = RecordingSink::default();
    let mut root = DynamicNodeSpec::new("r", "group");
    root.children = Some(ChildrenSpec::Static(vec!["sib".into(), "box".into()]));
    let mut sib = DynamicNodeSpec::new("sib", "slabel");
    sib.props.insert("s".into(), EvalExpr::DataRef("/s".into()));
    let mut fixed = DynamicNodeSpec::new("box", "fixed");
    fixed.single_child = Some("inner".into());
    let inner = mini_label("inner", "/v");
    let alt = DynamicNodeSpec::new("alt", "slabel");
    let mut alt_node = alt;
    alt_node
        .props
        .insert("s".into(), EvalExpr::Literal("switched".into()));

    r2.apply_mutation(
        &mini_session(),
        mini_start(
            vec![root, sib, fixed, inner, alt_node],
            obj(vec![("s", "s1".into()), ("v", "original".into())]),
        ),
        &mut log2,
    )
    .unwrap();
    r2.apply_mutation(&mini_session(), mini_set("/v", "rebuilt"), &mut log2)
        .unwrap();
    assert_eq!(mini_display(&r2, "inner"), "rebuilt");

    // 3. Fixed-slot switching single_child to another node key/type must take effect.
    let mut fixed_switch = DynamicNodeSpec::new("box", "fixed");
    fixed_switch.single_child = Some("alt".into());
    r2.apply_mutation(
        &mini_session(),
        DynamicSurfaceMutation::UpsertNodes {
            surface_id: "one".into(),
            nodes: vec![fixed_switch],
        },
        &mut log2,
    )
    .unwrap();
    assert_eq!(mini_display(&r2, "alt"), "switched");

    // 4. Fixed-slot arity drop (0 children -> build error) must roll back earlier sibling.
    let mut sib_fail = DynamicNodeSpec::new("sib", "slabel");
    sib_fail
        .props
        .insert("s".into(), EvalExpr::Literal("should-rollback".into()));
    let fixed_empty = DynamicNodeSpec::new("box", "fixed");
    assert!(
        r2.apply_mutation(
            &mini_session(),
            DynamicSurfaceMutation::UpsertNodes {
                surface_id: "one".into(),
                nodes: vec![sib_fail, fixed_empty],
            },
            &mut log2,
        )
        .is_err()
    );
    assert_eq!(mini_display(&r2, "sib"), "s1");
    assert_eq!(mini_display(&r2, "alt"), "switched");
}

#[test]
fn remote_rpc_result_error_dependency_refresh_stale_and_duplicate() {
    // 1. Accepted result updates bound text & duplicate receipt is StaleDropped.
    let mut r = make_mini_runtime();
    let mut log = RecordingSink::default();
    r.apply_mutation(
        &mini_session(),
        mini_start(
            vec![mini_remote("r", EvalExpr::Literal("r".into()))],
            obj(vec![("v", "original".into())]),
        ),
        &mut log,
    )
    .unwrap();
    assert_eq!(mini_display(&r, "r"), "pending");
    let call_id = mini_rpc_ids(&log)[0].clone();
    assert_eq!(
        r.apply_mutation(
            &mini_session(),
            DynamicSurfaceMutation::ResolveRemoteCall {
                call_id: call_id.clone(),
                outcome: Ok(DynamicValue::String("result".into())),
            },
            &mut log,
        )
        .unwrap(),
        ApplyOutcome::Applied
    );
    assert_eq!(mini_display(&r, "r"), "result");
    assert_eq!(
        r.apply_mutation(
            &mini_session(),
            DynamicSurfaceMutation::ResolveRemoteCall {
                call_id,
                outcome: Ok(DynamicValue::String("duplicate".into())),
            },
            &mut log,
        )
        .unwrap(),
        ApplyOutcome::StaleDropped
    );
    assert_eq!(mini_display(&r, "r"), "result");

    // 2. Rejected result value rolls back cleanly and keeps prior view.
    let mut r_rej = make_mini_runtime();
    let mut log_rej = RecordingSink::default();
    r_rej
        .apply_mutation(
            &mini_session(),
            mini_start(
                vec![mini_remote("r", EvalExpr::Literal("r".into()))],
                obj(vec![]),
            ),
            &mut log_rej,
        )
        .unwrap();
    let bad_call = mini_rpc_ids(&log_rej)[0].clone();
    assert!(
        r_rej
            .apply_mutation(
                &mini_session(),
                DynamicSurfaceMutation::ResolveRemoteCall {
                    call_id: bad_call.clone(),
                    outcome: Ok(DynamicValue::String("bad".into())),
                },
                &mut log_rej,
            )
            .is_err()
    );
    assert_eq!(mini_display(&r_rej, "r"), "pending");
    assert_eq!(r_rej.in_flight_rpc_count(&mini_session(), "one"), 1);

    // 3. Error outcome emits RuntimeError, keeps binding null, disables check-gated button,
    //    and does not retry on unrelated data updates.
    let mut r_err = make_mini_runtime();
    let mut log_err = RecordingSink::default();
    let mut root = DynamicNodeSpec::new("r", "group");
    root.children = Some(ChildrenSpec::Static(vec!["lbl".into(), "btn".into()]));
    let lbl = mini_remote("lbl", EvalExpr::Literal("errkey".into()));
    let mut btn = DynamicNodeSpec::new("btn", "ActionButton");
    btn.props
        .insert("label".into(), EvalExpr::Literal("Send".into()));
    btn.checks.push(CheckSpec {
        condition: EvalExpr::FunctionCall {
            catalog_id: Some("mini".into()),
            name: "remoteCheck".into(),
            args: BTreeMap::new(),
        },
        message: Some("remote check failed".into()),
    });
    r_err
        .apply_mutation(
            &mini_session(),
            mini_start(vec![root, lbl, btn], obj(vec![("other", "1".into())])),
            &mut log_err,
        )
        .unwrap();
    let ids = mini_rpc_ids(&log_err);
    assert_eq!(ids.len(), 2);
    log_err.events.clear();
    assert_eq!(
        r_err
            .apply_mutation(
                &mini_session(),
                DynamicSurfaceMutation::ResolveRemoteCall {
                    call_id: ids[0].clone(),
                    outcome: Err(RuntimeError::new(
                        RuntimeErrorKind::ExpressionFailed,
                        "boom"
                    )),
                },
                &mut log_err,
            )
            .unwrap(),
        ApplyOutcome::Applied
    );
    assert_eq!(mini_display(&r_err, "lbl"), "pending");
    assert!(log_err.events.iter().any(|e| matches!(
        e,
        DynamicOutboundEvent::RuntimeError { error, .. }
            if error.call_id() == Some(ids[0].0.as_str())
    )));
    r_err
        .apply_mutation(
            &mini_session(),
            DynamicSurfaceMutation::ResolveRemoteCall {
                call_id: ids[1].clone(),
                outcome: Err(RuntimeError::new(
                    RuntimeErrorKind::ExpressionFailed,
                    "denied",
                )),
            },
            &mut log_err,
        )
        .unwrap();
    let btn_id = r_err
        .node_component_id(&mini_session(), "one", &"btn".into())
        .unwrap();
    assert!(
        r_err
            .surface_host(&mini_session(), "one")
            .unwrap()
            .get(btn_id)
            .unwrap()
            .component::<Button>()
            .unwrap()
            .is_disabled()
    );
    log_err.events.clear();
    r_err
        .apply_mutation(&mini_session(), mini_set("/other", "2"), &mut log_err)
        .unwrap();
    assert!(mini_rpc_ids(&log_err).is_empty());

    // 4. Dependency refresh issues a new monotonic CallId; stale receipt cannot overwrite or consume it.
    let mut r_dep = make_mini_runtime();
    let mut log_dep = RecordingSink::default();
    r_dep
        .apply_mutation(
            &mini_session(),
            mini_start(
                vec![mini_remote("r", EvalExpr::DataRef("/q".into()))],
                obj(vec![("q", "a".into()), ("other", "0".into())]),
            ),
            &mut log_dep,
        )
        .unwrap();
    let call_1 = mini_rpc_ids(&log_dep)[0].clone();
    // Unrelated update must NOT re-issue lookup.
    r_dep
        .apply_mutation(&mini_session(), mini_set("/other", "1"), &mut log_dep)
        .unwrap();
    assert_eq!(mini_rpc_ids(&log_dep).len(), 1);
    // Changing /q supersedes call_1 with a fresh monotonic call_2.
    r_dep
        .apply_mutation(&mini_session(), mini_set("/q", "b"), &mut log_dep)
        .unwrap();
    let all_ids = mini_rpc_ids(&log_dep);
    assert_eq!(all_ids.len(), 2);
    let call_2 = all_ids[1].clone();
    assert_ne!(call_1, call_2);
    // Late receipt for call_1 must be dropped without affecting call_2.
    assert_eq!(
        r_dep
            .apply_mutation(
                &mini_session(),
                DynamicSurfaceMutation::ResolveRemoteCall {
                    call_id: call_1,
                    outcome: Ok(DynamicValue::String("stale-a".into())),
                },
                &mut log_dep,
            )
            .unwrap(),
        ApplyOutcome::StaleDropped
    );
    assert_eq!(mini_display(&r_dep, "r"), "pending");
    assert_eq!(r_dep.in_flight_rpc_count(&mini_session(), "one"), 1);
    // Valid receipt for call_2 updates the bound text.
    assert_eq!(
        r_dep
            .apply_mutation(
                &mini_session(),
                DynamicSurfaceMutation::ResolveRemoteCall {
                    call_id: call_2,
                    outcome: Ok(DynamicValue::String("res-b".into())),
                },
                &mut log_dep,
            )
            .unwrap(),
        ApplyOutcome::Applied
    );
    assert_eq!(mini_display(&r_dep, "r"), "res-b");
}

#[test]
fn inflight_ids_are_unique_across_out_of_order_completion() {
    let mut r = make_mini_runtime();
    let mut log = RecordingSink::default();
    let mut root = DynamicNodeSpec::new("r", "group");
    root.children = Some(ChildrenSpec::Static(vec!["a".into(), "b".into()]));
    r.apply_mutation(
        &mini_session(),
        mini_start(
            vec![
                root,
                mini_remote("a", EvalExpr::Literal("a".into())),
                mini_remote("b", EvalExpr::Literal("b".into())),
            ],
            obj(vec![("v", "original".into())]),
        ),
        &mut log,
    )
    .unwrap();
    let calls = mini_rpc_ids(&log);
    assert_eq!(calls.len(), 2);
    assert_eq!(
        r.apply_mutation(
            &mini_session(),
            DynamicSurfaceMutation::ResolveRemoteCall {
                call_id: calls[0].clone(),
                outcome: Ok(DynamicValue::String("result".into())),
            },
            &mut log,
        )
        .unwrap(),
        ApplyOutcome::Applied
    );
    // Unrelated update must NOT re-issue settled 'a' or in-flight 'b'.
    r.apply_mutation(&mini_session(), mini_set("/v", "unrelated"), &mut log)
        .unwrap();
    assert_eq!(mini_rpc_ids(&log).len(), 2);

    // Adding a brand new remote child 'c' must allocate a strictly monotonic ID (never reusing calls[1]).
    let mut root2 = DynamicNodeSpec::new("r", "group");
    root2.children = Some(ChildrenSpec::Static(vec![
        "a".into(),
        "b".into(),
        "c".into(),
    ]));
    r.apply_mutation(
        &mini_session(),
        DynamicSurfaceMutation::UpsertNodes {
            surface_id: "one".into(),
            nodes: vec![root2, mini_remote("c", EvalExpr::Literal("c".into()))],
        },
        &mut log,
    )
    .unwrap();
    let ids = mini_rpc_ids(&log);
    assert_eq!(ids.len(), 3);
    let unique: std::collections::BTreeSet<_> = ids.iter().collect();
    assert_eq!(ids.len(), unique.len(), "{ids:?}");
    assert_eq!(ids[2], CallId("one:1:3".into()));
}

#[test]
fn local_input_quota_validation_and_reconcile_errors_block_stale_actions() {
    // 1. Quota exceeded during local input blocks both the edit sync and a subsequent button action.
    let quota = ResourceQuota {
        max_data_bytes: 32,
        ..ResourceQuota::default()
    };
    let mut r = LocalCatalogRegistry::new();
    let mut c = LocalCatalog::new("mini", "1");
    c.register_component(StrictCell("group"));
    c.register_component(StrictCell("label"));
    c.register_component(InputAdapter);
    c.register_component(ButtonAdapter);
    r.register_catalog(c).unwrap();
    let mut rt = DynamicRuntime::new(r, quota);
    let mut log = RecordingSink::default();

    let mut root = DynamicNodeSpec::new("r", "group");
    root.children = Some(ChildrenSpec::Static(vec!["inp".into(), "btn".into()]));
    let mut inp = DynamicNodeSpec::new("inp", "Input");
    inp.props
        .insert("label".into(), EvalExpr::Literal("Note".into()));
    inp.two_way_binding = Some("/n".into());
    let mut btn = DynamicNodeSpec::new("btn", "ActionButton");
    btn.props
        .insert("label".into(), EvalExpr::Literal("Save".into()));
    btn.action = Some(ActionSpec::EmitEvent {
        name: "save".into(),
        payload: [("n".into(), EvalExpr::DataRef("/n".into()))].into(),
    });

    rt.apply_mutation(
        &mini_session(),
        mini_start(vec![root, inp, btn], obj(vec![("n", "ok".into())])),
        &mut log,
    )
    .unwrap();
    let inp_id = rt
        .node_component_id(&mini_session(), "one", &"inp".into())
        .unwrap();
    let btn_id = rt
        .node_component_id(&mini_session(), "one", &"btn".into())
        .unwrap();
    let n_path = tekes_ui_dynamic::AbsolutePath::parse("/n").unwrap();

    rt.surface_host_mut(&mini_session(), "one")
        .unwrap()
        .focus(Some(inp_id), true);
    let err = rt
        .dispatch_event(
            &mini_session(),
            "one",
            &ContentEvent::Commit {
                text: "this-string-definitely-exceeds-quota-32-bytes".into(),
                replacement: None,
            },
            &mut log,
        )
        .unwrap_err();
    assert!(matches!(err.kind, RuntimeErrorKind::QuotaExceeded { .. }));
    assert_eq!(
        rt.surface_data(&mini_session(), "one")
            .unwrap()
            .get(&n_path),
        Some(&DynamicValue::String("ok".into()))
    );
    assert!(log.events.iter().any(|e| matches!(
        e,
        DynamicOutboundEvent::RuntimeError { error, .. }
            if matches!(error.kind, RuntimeErrorKind::QuotaExceeded { .. })
    )));

    // Attempting to click Save while input is still over quota must NOT emit a stale UserAction.
    log.events.clear();
    rt.surface_host_mut(&mini_session(), "one")
        .unwrap()
        .focus(Some(btn_id), true);
    let err = rt
        .dispatch_event(
            &mini_session(),
            "one",
            &ContentEvent::Key {
                key: ControlKey::Enter,
                down: true,
            },
            &mut log,
        )
        .unwrap_err();
    assert!(matches!(err.kind, RuntimeErrorKind::QuotaExceeded { .. }));
    assert!(
        !log.events
            .iter()
            .any(|e| matches!(e, DynamicOutboundEvent::UserAction { .. }))
    );

    // Shortening the input back inside quota allows Save to succeed with the real new value.
    log.events.clear();
    rt.surface_host_mut(&mini_session(), "one")
        .unwrap()
        .focus(Some(inp_id), true);
    rt.surface_host_mut(&mini_session(), "one")
        .unwrap()
        .get_mut(inp_id)
        .unwrap()
        .component_mut::<TextFieldContent>()
        .unwrap()
        .replace_value(
            "hi",
            tekes_ui_controls::ExternalSelection::Reset,
            tekes_ui_controls::ExternalUndo::Preserve,
        );
    rt.surface_host_mut(&mini_session(), "one")
        .unwrap()
        .focus(Some(btn_id), true);
    rt.dispatch_event(
        &mini_session(),
        "one",
        &ContentEvent::Key {
            key: ControlKey::Enter,
            down: true,
        },
        &mut log,
    )
    .unwrap();
    rt.dispatch_event(
        &mini_session(),
        "one",
        &ContentEvent::Key {
            key: ControlKey::Enter,
            down: false,
        },
        &mut log,
    )
    .unwrap();
    assert!(log.events.iter().any(|e| matches!(
        e,
        DynamicOutboundEvent::UserAction { action_name, context, .. }
            if action_name == "save"
                && context.get("n") == Some(&DynamicValue::String("hi".into()))
    )));

    // 2. Local input triggering sibling reconcile failure must emit error and roll back.
    let mut rt2 = make_mini_runtime();
    let mut log2 = RecordingSink::default();
    let mut root2 = DynamicNodeSpec::new("r", "group");
    root2.children = Some(ChildrenSpec::Static(vec![
        "inp".into(),
        "mirror_ok".into(),
        "mirror_bad".into(),
    ]));
    let mut inp2 = DynamicNodeSpec::new("inp", "Input");
    inp2.two_way_binding = Some("/x".into());
    let mut mirror_ok = DynamicNodeSpec::new("mirror_ok", "slabel");
    mirror_ok
        .props
        .insert("s".into(), EvalExpr::DataRef("/x".into()));
    let mirror_bad = mini_label("mirror_bad", "/x");
    rt2.apply_mutation(
        &mini_session(),
        mini_start(
            vec![root2, inp2, mirror_ok, mirror_bad],
            obj(vec![("x", "".into())]),
        ),
        &mut log2,
    )
    .unwrap();
    let inp2_id = rt2
        .node_component_id(&mini_session(), "one", &"inp".into())
        .unwrap();
    rt2.surface_host_mut(&mini_session(), "one")
        .unwrap()
        .focus(Some(inp2_id), true);
    let err = rt2
        .dispatch_event(
            &mini_session(),
            "one",
            &ContentEvent::Commit {
                text: "bad".into(),
                replacement: None,
            },
            &mut log2,
        )
        .unwrap_err();
    assert_eq!(err.kind, RuntimeErrorKind::InvalidNodeSpec);
    assert_eq!(mini_display(&rt2, "mirror_ok"), "");
    assert_eq!(mini_display(&rt2, "mirror_bad"), "");
    assert!(log2.events.iter().any(|e| matches!(
        e,
        DynamicOutboundEvent::RuntimeError { error, .. }
            if error.kind == RuntimeErrorKind::InvalidNodeSpec
    )));

    // 3. Invalid node check blocks direct action dispatch even when a control still activates.
    #[derive(Debug)]
    struct UncheckedButton;
    impl CatalogComponentAdapter for UncheckedButton {
        fn component_type(&self) -> &str {
            "raw_btn"
        }
        fn is_interactive(&self) -> bool {
            true
        }
        fn build(
            &self,
            _ctx: &BuildContext<'_>,
            id: ComponentId,
            _children: Vec<Content>,
        ) -> Result<Content, RuntimeError> {
            Ok(Content::new(id, Button::new("Force")))
        }
        fn update(
            &self,
            _ctx: &BuildContext<'_>,
            _content: &mut Content,
        ) -> Result<UpdateOutcome, RuntimeError> {
            Ok(UpdateOutcome::Applied)
        }
    }
    let mut reg3 = LocalCatalogRegistry::new();
    let mut cat3 = LocalCatalog::new("mini", "1");
    cat3.register_component(UncheckedButton);
    reg3.register_catalog(cat3).unwrap();
    let mut rt3 = DynamicRuntime::new(reg3, ResourceQuota::default());
    let mut log3 = RecordingSink::default();
    let mut checked_btn = DynamicNodeSpec::new("r", "raw_btn");
    checked_btn.checks.push(CheckSpec {
        condition: EvalExpr::Literal(DynamicValue::Bool(false)),
        message: Some("invalid field".into()),
    });
    checked_btn.action = Some(ActionSpec::EmitEvent {
        name: "submit".into(),
        payload: [("v".into(), EvalExpr::DataRef("/v".into()))].into(),
    });
    rt3.apply_mutation(
        &mini_session(),
        mini_start(vec![checked_btn], obj(vec![("v", "a".into())])),
        &mut log3,
    )
    .unwrap();
    let cid = rt3
        .node_component_id(&mini_session(), "one", &"r".into())
        .unwrap();
    let mut text = CpuTextHost;
    let frame = Rect::new(0.0, 0.0, 200.0, 60.0);
    rt3.render_surface(
        &mini_session(),
        "one",
        &mut Scene::new(),
        &mut text,
        frame,
        frame,
        Palette::from(Theme::LIGHT),
    )
    .unwrap();
    rt3.surface_host_mut(&mini_session(), "one")
        .unwrap()
        .focus(Some(cid), true);
    let err = rt3
        .dispatch_event(
            &mini_session(),
            "one",
            &ContentEvent::Key {
                key: ControlKey::Enter,
                down: true,
            },
            &mut log3,
        )
        .unwrap_err();
    assert_eq!(err.kind, RuntimeErrorKind::ExpressionFailed);
    assert!(
        !log3
            .events
            .iter()
            .any(|e| matches!(e, DynamicOutboundEvent::UserAction { .. }))
    );
    assert!(log3.events.iter().any(|e| matches!(
        e,
        DynamicOutboundEvent::RuntimeError { error, .. }
            if error.kind == RuntimeErrorKind::ExpressionFailed
    )));
}

#[test]
fn ime_escape_cancel_vs_local_commit_paths() {
    let mut rt = DynamicRuntime::new(build_registry(), ResourceQuota::default());
    let mut sink = RecordingSink::default();
    let session = SessionId::from("s_ime_escape");
    let bio_path = tekes_ui_dynamic::AbsolutePath::parse("/bio").unwrap();

    let mut root = DynamicNodeSpec::new("root", "VStack");
    root.children = Some(ChildrenSpec::Static(vec!["inp".into(), "mirror".into()]));
    let mut inp = DynamicNodeSpec::new("inp", "Input");
    inp.props
        .insert("label".to_owned(), EvalExpr::Literal("Bio".into()));
    inp.props
        .insert("value".to_owned(), EvalExpr::Literal("abc".into()));
    inp.two_way_binding = Some("/bio".to_owned());
    let mirror = label_spec("mirror", EvalExpr::DataRef("/bio".to_owned()));

    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::CreateSurface {
            surface_id: "s".to_owned(),
            default_catalog: Some(TEST_CATALOG_ID.into()),
            root_key: None,
            initial_data: Some(obj(vec![("bio", "abc".into())])),
            initial_nodes: vec![root, inp, mirror],
        },
        &mut sink,
    )
    .unwrap();
    let inp_cid = rt
        .node_component_id(&session, "s", &NodeKey::from("inp"))
        .unwrap();
    let mirror_cid = rt
        .node_component_id(&session, "s", &NodeKey::from("mirror"))
        .unwrap();
    rt.surface_host_mut(&session, "s")
        .unwrap()
        .focus(Some(inp_cid), true);

    // Path A: Escape cancels IME preedit -> deferred remote patch applies cleanly.
    rt.dispatch_event(
        &session,
        "s",
        &ContentEvent::Preedit {
            text: "zhong".to_owned(),
            selection: 5..5,
            clauses: std::iter::once(0..5).collect(),
            replacement: None,
        },
        &mut sink,
    )
    .unwrap();
    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::ApplyDataOps {
            surface_id: "s".to_owned(),
            ops: vec![DataOp::Set {
                path: "/bio".to_owned(),
                value: "remote".into(),
            }],
        },
        &mut sink,
    )
    .unwrap();
    assert!(
        rt.draft_state(&session, "s", inp_cid)
            .unwrap()
            .pending_external()
            .is_some()
    );
    rt.dispatch_event(
        &session,
        "s",
        &ContentEvent::Key {
            key: ControlKey::Escape,
            down: true,
        },
        &mut sink,
    )
    .unwrap();
    assert!(!rt.surface_host(&session, "s").unwrap().is_composing());
    assert_eq!(
        rt.surface_host(&session, "s")
            .unwrap()
            .get(inp_cid)
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .text(),
        "remote"
    );
    assert_eq!(
        rt.draft_state(&session, "s", inp_cid)
            .unwrap()
            .journal()
            .current()
            .payload,
        "remote"
    );
    assert_eq!(
        rt.surface_data(&session, "s").unwrap().get(&bio_path),
        Some(&DynamicValue::String("remote".to_owned()))
    );
    assert!(
        rt.draft_state(&session, "s", inp_cid)
            .unwrap()
            .pending_external()
            .is_none()
    );

    // Subsequent remote patch after Escape (even without pending patch) must also apply.
    rt.dispatch_event(
        &session,
        "s",
        &ContentEvent::Preedit {
            text: "tmp".to_owned(),
            selection: 3..3,
            clauses: std::iter::once(0..3).collect(),
            replacement: None,
        },
        &mut sink,
    )
    .unwrap();
    rt.dispatch_event(
        &session,
        "s",
        &ContentEvent::Key {
            key: ControlKey::Escape,
            down: true,
        },
        &mut sink,
    )
    .unwrap();
    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::ApplyDataOps {
            surface_id: "s".to_owned(),
            ops: vec![DataOp::Set {
                path: "/bio".to_owned(),
                value: "remote-2".into(),
            }],
        },
        &mut sink,
    )
    .unwrap();
    assert_eq!(
        rt.surface_host(&session, "s")
            .unwrap()
            .get(inp_cid)
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .text(),
        "remote-2"
    );

    // Path B: Local Commit during preedit preserves user's committed text and updates mirror label.
    rt.dispatch_event(
        &session,
        "s",
        &ContentEvent::Preedit {
            text: "pin".to_owned(),
            selection: 3..3,
            clauses: std::iter::once(0..3).collect(),
            replacement: None,
        },
        &mut sink,
    )
    .unwrap();
    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::ApplyDataOps {
            surface_id: "s".to_owned(),
            ops: vec![DataOp::Set {
                path: "/bio".to_owned(),
                value: "stale-remote".into(),
            }],
        },
        &mut sink,
    )
    .unwrap();
    rt.dispatch_event(
        &session,
        "s",
        &ContentEvent::Commit {
            text: "中文".to_owned(),
            replacement: None,
        },
        &mut sink,
    )
    .unwrap();
    let committed = rt
        .surface_host(&session, "s")
        .unwrap()
        .get(inp_cid)
        .unwrap()
        .component::<TextFieldContent>()
        .unwrap()
        .text()
        .to_owned();
    assert!(committed.contains("中文"));
    assert_ne!(committed, "stale-remote");
    assert_eq!(
        rt.surface_data(&session, "s").unwrap().get(&bio_path),
        Some(&DynamicValue::String(committed.clone()))
    );
    assert_eq!(
        rt.draft_state(&session, "s", inp_cid)
            .unwrap()
            .journal()
            .current()
            .payload,
        committed
    );
    assert_eq!(
        rt.surface_host(&session, "s")
            .unwrap()
            .get(mirror_cid)
            .unwrap()
            .component::<TextContent>()
            .unwrap()
            .text(),
        committed
    );
}

#[test]
fn template_rows_isolate_descendants_and_preserve_mounts_across_updates_and_reorder() {
    let mut r = make_mini_runtime();
    let mut log = RecordingSink::default();

    let rows = |items: Vec<(&str, &str)>| -> DynamicValue {
        DynamicValue::Array(
            items
                .into_iter()
                .map(|(k, v)| obj(vec![("key", k.into()), ("v", v.into())]))
                .collect(),
        )
    };
    let read_rows = |rt: &DynamicRuntime| -> Vec<(u64, String)> {
        let id = rt
            .node_component_id(&mini_session(), "one", &"r".into())
            .unwrap();
        let root = rt
            .surface_host(&mini_session(), "one")
            .unwrap()
            .get(id)
            .unwrap()
            .component::<StackContent>()
            .unwrap();
        root.children()
            .iter()
            .map(|row| {
                let text = &row.component::<StackContent>().unwrap().children()[0];
                (
                    text.mount_identity(),
                    text.component::<TextContent>().unwrap().text().to_owned(),
                )
            })
            .collect()
    };

    // 1. Keyed multi-node template: update row 2 preserves row 1 mount & value; reorder keeps both mounts.
    let mut col = DynamicNodeSpec::new("r", "group");
    col.children = Some(ChildrenSpec::Template {
        template_node: "row".into(),
        data_path: "/items".into(),
        stable_key_field: Some("key".into()),
    });
    let mut row = DynamicNodeSpec::new("row", "group");
    row.children = Some(ChildrenSpec::Static(vec!["title".into()]));
    let title = mini_label("title", "v");

    r.apply_mutation(
        &mini_session(),
        mini_start(
            vec![col, row, title],
            obj(vec![("items", rows(vec![("keya", "A"), ("keyb", "B")]))]),
        ),
        &mut log,
    )
    .unwrap();
    let before = read_rows(&r);
    assert_eq!((before[0].1.as_str(), before[1].1.as_str()), ("A", "B"));
    assert_ne!(before[0].0, before[1].0);

    r.apply_mutation(&mini_session(), mini_set("/items/1/v", "BB"), &mut log)
        .unwrap();
    let after_update = read_rows(&r);
    assert_eq!(before[0], after_update[0]);
    assert_eq!(after_update[1].1, "BB");

    r.apply_mutation(
        &mini_session(),
        DynamicSurfaceMutation::ApplyDataOps {
            surface_id: "one".into(),
            ops: vec![DataOp::Set {
                path: "/items".into(),
                value: rows(vec![("keyb", "BB"), ("keya", "A")]),
            }],
        },
        &mut log,
    )
    .unwrap();
    let after_reorder = read_rows(&r);
    assert_eq!(after_reorder[0].1, "BB");
    assert_eq!(after_reorder[1].1, "A");
    assert_eq!(after_reorder[0].0, after_update[1].0);
    assert_eq!(after_reorder[1].0, after_update[0].0);

    // 2. Nested template + single_child fixed slot inside each template row.
    let mut rn = make_mini_runtime();
    let mut logn = RecordingSink::default();
    let mut outer = DynamicNodeSpec::new("r", "group");
    outer.children = Some(ChildrenSpec::Template {
        template_node: "gcard".into(),
        data_path: "/groups".into(),
        stable_key_field: Some("gid".into()),
    });
    let mut gcard = DynamicNodeSpec::new("gcard", "fixed");
    gcard.single_child = Some("glist".into());
    let mut glist = DynamicNodeSpec::new("glist", "group");
    glist.children = Some(ChildrenSpec::Template {
        template_node: "leaf".into(),
        data_path: "entries".into(),
        stable_key_field: Some("eid".into()),
    });
    let mut leaf = DynamicNodeSpec::new("leaf", "group");
    leaf.children = Some(ChildrenSpec::Static(vec!["ltxt".into()]));
    let ltxt = mini_label("ltxt", "label");
    rn.apply_mutation(
        &mini_session(),
        mini_start(
            vec![outer, gcard, glist, leaf, ltxt],
            obj(vec![(
                "groups",
                DynamicValue::Array(vec![
                    obj(vec![
                        ("gid", "g1".into()),
                        (
                            "entries",
                            DynamicValue::Array(vec![
                                obj(vec![("eid", "e1".into()), ("label", "G1E1".into())]),
                                obj(vec![("eid", "e2".into()), ("label", "G1E2".into())]),
                            ]),
                        ),
                    ]),
                    obj(vec![
                        ("gid", "g2".into()),
                        (
                            "entries",
                            DynamicValue::Array(vec![obj(vec![
                                ("eid", "e1".into()),
                                ("label", "G2E1".into()),
                            ])]),
                        ),
                    ]),
                ]),
            )]),
        ),
        &mut logn,
    )
    .unwrap();
    let root_id = rn
        .node_component_id(&mini_session(), "one", &"r".into())
        .unwrap();
    let nested_texts: Vec<Vec<String>> = rn
        .surface_host(&mini_session(), "one")
        .unwrap()
        .get(root_id)
        .unwrap()
        .component::<StackContent>()
        .unwrap()
        .children()
        .iter()
        .map(|panel| {
            panel
                .component::<PanelContent>()
                .unwrap()
                .child()
                .component::<StackContent>()
                .unwrap()
                .children()
                .iter()
                .map(|leaf_box| {
                    leaf_box.component::<StackContent>().unwrap().children()[0]
                        .component::<TextContent>()
                        .unwrap()
                        .text()
                        .to_owned()
                })
                .collect()
        })
        .collect();
    assert_eq!(nested_texts, vec![vec!["G1E1", "G1E2"], vec!["G2E1"]]);

    // 3. Keyless structured template: tail append keeps prefix descendant mounts; reorder replaces all.
    let mut rk = make_mini_runtime();
    let mut logk = RecordingSink::default();
    let mut kcol = DynamicNodeSpec::new("r", "group");
    kcol.children = Some(ChildrenSpec::Template {
        template_node: "krow".into(),
        data_path: "/items".into(),
        stable_key_field: None,
    });
    let mut krow = DynamicNodeSpec::new("krow", "group");
    krow.children = Some(ChildrenSpec::Static(vec!["ktitle".into()]));
    let ktitle = mini_label("ktitle", "v");
    let kitems = |vals: &[&str]| {
        DynamicValue::Array(vals.iter().map(|v| obj(vec![("v", (*v).into())])).collect())
    };
    rk.apply_mutation(
        &mini_session(),
        mini_start(
            vec![kcol, krow, ktitle],
            obj(vec![("items", kitems(&["A", "B"]))]),
        ),
        &mut logk,
    )
    .unwrap();
    let kbefore = read_rows(&rk);
    rk.apply_mutation(
        &mini_session(),
        DynamicSurfaceMutation::ApplyDataOps {
            surface_id: "one".into(),
            ops: vec![DataOp::Set {
                path: "/items".into(),
                value: kitems(&["A", "B", "C"]),
            }],
        },
        &mut logk,
    )
    .unwrap();
    let kappend = read_rows(&rk);
    assert_eq!(&kappend[..2], &kbefore[..2]);
    assert_eq!(kappend[2].1, "C");

    rk.apply_mutation(
        &mini_session(),
        DynamicSurfaceMutation::ApplyDataOps {
            surface_id: "one".into(),
            ops: vec![DataOp::Set {
                path: "/items".into(),
                value: kitems(&["C", "B", "A"]),
            }],
        },
        &mut logk,
    )
    .unwrap();
    let kreorder = read_rows(&rk);
    for (old_mount, _) in &kappend {
        assert!(kreorder.iter().all(|(m, _)| m != old_mount));
    }

    // 4. Duplicate descendants inside the SAME template row instance and real cycles are still rejected.
    let mut r_dup = make_mini_runtime();
    let mut log_dup = RecordingSink::default();
    let mut dcol = DynamicNodeSpec::new("r", "group");
    dcol.children = Some(ChildrenSpec::Template {
        template_node: "drow".into(),
        data_path: "/items".into(),
        stable_key_field: Some("key".into()),
    });
    let mut drow = DynamicNodeSpec::new("drow", "group");
    drow.children = Some(ChildrenSpec::Static(vec!["dup".into(), "dup".into()]));
    let dup = mini_label("dup", "v");
    let err = r_dup
        .apply_mutation(
            &mini_session(),
            mini_start(
                vec![dcol, drow, dup],
                obj(vec![("items", rows(vec![("k1", "A")]))]),
            ),
            &mut log_dup,
        )
        .unwrap_err();
    assert_eq!(err.kind, RuntimeErrorKind::InvalidNodeSpec);

    let mut r_cyc = make_mini_runtime();
    let mut log_cyc = RecordingSink::default();
    let mut ccol = DynamicNodeSpec::new("r", "group");
    ccol.children = Some(ChildrenSpec::Template {
        template_node: "crow".into(),
        data_path: "/items".into(),
        stable_key_field: Some("key".into()),
    });
    let mut crow = DynamicNodeSpec::new("crow", "group");
    crow.children = Some(ChildrenSpec::Static(vec!["ca".into()]));
    let mut ca = DynamicNodeSpec::new("ca", "group");
    ca.children = Some(ChildrenSpec::Static(vec!["crow".into()]));
    let err = r_cyc
        .apply_mutation(
            &mini_session(),
            mini_start(
                vec![ccol, crow, ca],
                obj(vec![("items", rows(vec![("k1", "A")]))]),
            ),
            &mut log_cyc,
        )
        .unwrap_err();
    assert_eq!(err.kind, RuntimeErrorKind::InvalidNodeSpec);
}

#[test]
fn borrowed_host_sync_after_event_preserves_ime_and_emits_action() {
    #[derive(Debug)]
    struct NonEmptyCheck;
    impl CatalogFunctionAdapter for NonEmptyCheck {
        fn name(&self) -> &str {
            "nonEmpty"
        }
        fn policy(&self) -> InvocationPolicy {
            InvocationPolicy {
                callers: tekes_ui_dynamic::CallerScope::LocalOnly,
                activation_required: false,
            }
        }
        fn call(
            &self,
            _ctx: &FunctionEvalContext<'_>,
            args: &BTreeMap<String, DynamicValue>,
        ) -> Result<DynamicValue, RuntimeError> {
            let ok = args
                .get("value")
                .and_then(DynamicValue::as_str)
                .is_some_and(|s| !s.trim().is_empty());
            Ok(DynamicValue::Bool(ok))
        }
    }

    let mut reg = build_registry();
    let mut check_cat = LocalCatalog::new("local-check", "1.0");
    check_cat.register_function(NonEmptyCheck).unwrap();
    reg.register_catalog(check_cat).unwrap();
    let mut rt = DynamicRuntime::new(reg, ResourceQuota::default());
    let mut sink = RecordingSink::default();
    let session = SessionId::from("borrowed");

    let mut root = DynamicNodeSpec::new("root", "VStack");
    root.children = Some(ChildrenSpec::Static(vec![
        NodeKey::from("inp"),
        NodeKey::from("btn"),
    ]));
    let mut inp = DynamicNodeSpec::new("inp", "Input");
    inp.props
        .insert("label".to_owned(), EvalExpr::Literal("Summary".into()));
    inp.props
        .insert("value".to_owned(), EvalExpr::DataRef("/summary".to_owned()));
    inp.two_way_binding = Some("/summary".to_owned());

    let mut btn = DynamicNodeSpec::new("btn", "ActionButton");
    btn.props
        .insert("label".to_owned(), EvalExpr::Literal("Submit".into()));
    btn.checks.push(CheckSpec {
        condition: EvalExpr::FunctionCall {
            catalog_id: Some("local-check".into()),
            name: "nonEmpty".to_owned(),
            args: BTreeMap::from([("value".to_owned(), EvalExpr::DataRef("/summary".to_owned()))]),
        },
        message: Some("required".to_owned()),
    });
    btn.action = Some(ActionSpec::EmitEvent {
        name: "submit".to_owned(),
        payload: BTreeMap::from([(
            "summary".to_owned(),
            EvalExpr::DataRef("/summary".to_owned()),
        )]),
    });

    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::CreateSurface {
            surface_id: "sf".to_owned(),
            default_catalog: Some(TEST_CATALOG_ID.into()),
            root_key: None,
            initial_data: Some(obj(vec![("summary", "".into())])),
            initial_nodes: vec![root, inp, btn],
        },
        &mut sink,
    )
    .unwrap();

    let mut text = CpuTextHost;
    let frame = Rect::new(0.0, 0.0, 320.0, 200.0);
    rt.render_surface(
        &session,
        "sf",
        &mut Scene::new(),
        &mut text,
        frame,
        frame,
        Palette::from(Theme::LIGHT),
    )
    .unwrap();

    let inp_cid = rt
        .node_component_id(&session, "sf", &NodeKey::from("inp"))
        .unwrap();
    let btn_cid = rt
        .node_component_id(&session, "sf", &NodeKey::from("btn"))
        .unwrap();
    assert!(
        rt.surface_host(&session, "sf")
            .unwrap()
            .get(btn_cid)
            .unwrap()
            .component::<Button>()
            .unwrap()
            .is_disabled()
    );

    // 1. IME preedit + remote patch -> deferred while composing, then flushed on Escape cancel.
    let snap = rt.capture_composing_snapshot(&session, "sf");
    {
        let host = rt.surface_host_mut(&session, "sf").unwrap();
        assert!(host.focus(Some(inp_cid), true));
        host.event(&ContentEvent::Preedit {
            text: "zhong".to_owned(),
            selection: 5..5,
            clauses: std::iter::once(0..5).collect(),
            replacement: None,
        });
    }
    rt.sync_after_host_event(&session, "sf", &snap, false, Vec::new(), &mut sink)
        .unwrap();
    let summary_path = tekes_ui_dynamic::AbsolutePath::parse("/summary").unwrap();
    assert_eq!(
        rt.surface_data(&session, "sf").unwrap().get(&summary_path),
        Some(&DynamicValue::String(String::new())),
        "IME preedit must not commit to data model"
    );

    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::ApplyDataOps {
            surface_id: "sf".to_owned(),
            ops: vec![DataOp::Set {
                path: "/summary".to_owned(),
                value: "remote-seed".into(),
            }],
        },
        &mut sink,
    )
    .unwrap();
    let snap_composing = rt.capture_composing_snapshot(&session, "sf");
    assert!(snap_composing.contains(&inp_cid));
    rt.surface_host_mut(&session, "sf")
        .unwrap()
        .event(&ContentEvent::Key {
            key: ControlKey::Escape,
            down: true,
        });
    rt.sync_after_host_event(&session, "sf", &snap_composing, true, Vec::new(), &mut sink)
        .unwrap();
    assert_eq!(
        rt.surface_host(&session, "sf")
            .unwrap()
            .get(inp_cid)
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .text(),
        "remote-seed",
        "cancelled composition must flush deferred remote patch"
    );

    // 2. Direct borrowed-host commit enables Submit, then Enter emits a single action.
    let snap = rt.capture_composing_snapshot(&session, "sf");
    rt.surface_host_mut(&session, "sf")
        .unwrap()
        .event(&ContentEvent::Commit {
            text: "!".to_owned(),
            replacement: None,
        });
    rt.sync_after_host_event(&session, "sf", &snap, false, Vec::new(), &mut sink)
        .unwrap();
    assert!(
        !rt.surface_host(&session, "sf")
            .unwrap()
            .get(btn_cid)
            .unwrap()
            .component::<Button>()
            .unwrap()
            .is_disabled()
    );

    sink.events.clear();
    let snap = rt.capture_composing_snapshot(&session, "sf");
    let extra = {
        let host = rt.surface_host_mut(&session, "sf").unwrap();
        assert!(host.focus(Some(btn_cid), true));
        host.event(&ContentEvent::Key {
            key: ControlKey::Enter,
            down: true,
        });
        host.event(&ContentEvent::Key {
            key: ControlKey::Enter,
            down: false,
        });
        host.drain_action_records()
    };
    rt.sync_after_host_event(&session, "sf", &snap, false, extra, &mut sink)
        .unwrap();
    assert_eq!(sink.events.len(), 1, "{:?}", sink.events);
    match &sink.events[0] {
        DynamicOutboundEvent::UserAction { action_name, .. } => {
            assert_eq!(action_name, "submit");
        }
        other => panic!("expected UserAction, got {other:?}"),
    }
}

#[test]
fn sync_after_host_event_noop_preserves_geometry_ax_and_avoids_phantom_writeback() {
    #[derive(Debug)]
    struct ToggleAdapter;
    impl CatalogComponentAdapter for ToggleAdapter {
        fn component_type(&self) -> &str {
            "Toggle"
        }
        fn is_interactive(&self) -> bool {
            true
        }
        fn build(
            &self,
            ctx: &BuildContext<'_>,
            id: ComponentId,
            _children: Vec<Content>,
        ) -> Result<Content, RuntimeError> {
            let checked = ctx
                .props
                .get("value")
                .and_then(DynamicValue::as_bool)
                .unwrap_or(false);
            let st = if checked {
                tekes_ui_controls::CheckState::Checked
            } else {
                tekes_ui_controls::CheckState::Unchecked
            };
            Ok(Content::new(
                id,
                tekes_ui_controls::composition::CheckboxContent::new("Flag", st),
            ))
        }
        fn update(
            &self,
            ctx: &BuildContext<'_>,
            content: &mut Content,
        ) -> Result<UpdateOutcome, RuntimeError> {
            if let Some(cb) =
                content.component_mut::<tekes_ui_controls::composition::CheckboxContent>()
            {
                let checked = ctx
                    .props
                    .get("value")
                    .and_then(DynamicValue::as_bool)
                    .unwrap_or(false);
                cb.set_checked(if checked {
                    tekes_ui_controls::CheckState::Checked
                } else {
                    tekes_ui_controls::CheckState::Unchecked
                });
            }
            Ok(UpdateOutcome::Applied)
        }
        fn read_committed_input(&self, content: &Content) -> Option<DynamicValue> {
            let cb = content.component::<tekes_ui_controls::composition::CheckboxContent>()?;
            Some(DynamicValue::Bool(
                cb.model().checked == tekes_ui_controls::CheckState::Checked,
            ))
        }
    }

    let mut reg = build_registry();
    let mut extra_cat = LocalCatalog::new("noop-test", "1.0");
    extra_cat.register_component(ToggleAdapter);
    reg.register_catalog(extra_cat).unwrap();
    let mut rt = DynamicRuntime::new(reg, ResourceQuota::default());
    let mut sink = RecordingSink::default();
    let session = SessionId::from("noop-sess");

    let mut root = DynamicNodeSpec::new("root", "VStack");
    root.children = Some(ChildrenSpec::Static(vec![
        NodeKey::from("inp"),
        NodeKey::from("tog"),
    ]));
    let mut inp = DynamicNodeSpec::new("inp", "Input");
    inp.props
        .insert("label".to_owned(), EvalExpr::Literal("Name".into()));
    inp.props
        .insert("value".to_owned(), EvalExpr::DataRef("/name".to_owned()));
    inp.two_way_binding = Some("/name".to_owned());

    let mut tog = DynamicNodeSpec::new("tog", "Toggle");
    tog.catalog_id = Some("noop-test".into());
    tog.props.insert(
        "value".to_owned(),
        EvalExpr::DataRef("/opt/flag".to_owned()),
    );
    tog.two_way_binding = Some("/opt/flag".to_owned());

    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::CreateSurface {
            surface_id: "sf".to_owned(),
            default_catalog: Some(TEST_CATALOG_ID.into()),
            root_key: None,
            initial_data: Some(obj(vec![("name", "seed".into())])),
            initial_nodes: vec![root, inp, tog],
        },
        &mut sink,
    )
    .unwrap();

    rt.surface_host_mut(&session, "sf")
        .unwrap()
        .set_window_active(true);
    let mut text = CpuTextHost;
    let frame = Rect::new(0.0, 0.0, 320.0, 200.0);
    rt.render_surface(
        &session,
        "sf",
        &mut Scene::new(),
        &mut text,
        frame,
        frame,
        Palette::from(Theme::LIGHT),
    )
    .unwrap();

    let stamp_before = rt
        .surface_host(&session, "sf")
        .unwrap()
        .ax_publication_stamp();

    // No-op borrow + sync must NOT call get_mut, invalidate geometry/AX, or write default /opt/flag.
    let snap = rt.capture_composing_snapshot(&session, "sf");
    rt.sync_after_host_event(&session, "sf", &snap, true, Vec::new(), &mut sink)
        .unwrap();

    let host = rt.surface_host(&session, "sf").unwrap();
    assert!(
        host.semantic_scope().has_current_geometry(),
        "no-op sync must preserve current geometry"
    );
    assert!(
        host.geometry_snapshot().is_some_and(|g| g.is_current()),
        "no-op sync must preserve geometry snapshot validity"
    );
    assert!(
        host.can_repaint_current(),
        "no-op sync must preserve can_repaint_current"
    );
    assert!(!host.needs_render(), "no-op sync must not mark host dirty");
    assert_eq!(
        host.ax_publication_stamp(),
        stamp_before,
        "no-op sync must not bump ax_publication_stamp"
    );

    let flag_path = tekes_ui_dynamic::AbsolutePath::parse("/opt/flag").unwrap();
    assert_eq!(
        rt.surface_data(&session, "sf").unwrap().get(&flag_path),
        None,
        "no-op sync must not write default unedited value into absent dataModel path"
    );

    // Real toggle edit via borrowed host MUST write /opt/flag = true.
    let tog_cid = rt
        .node_component_id(&session, "sf", &NodeKey::from("tog"))
        .unwrap();
    let snap = rt.capture_composing_snapshot(&session, "sf");
    {
        let host = rt.surface_host_mut(&session, "sf").unwrap();
        assert!(host.focus(Some(tog_cid), true));
        host.event(&ContentEvent::Key {
            key: ControlKey::Space,
            down: true,
        });
        host.event(&ContentEvent::Key {
            key: ControlKey::Space,
            down: false,
        });
    }
    rt.sync_after_host_event(&session, "sf", &snap, false, Vec::new(), &mut sink)
        .unwrap();
    assert_eq!(
        rt.surface_data(&session, "sf").unwrap().get(&flag_path),
        Some(&DynamicValue::Bool(true)),
        "real toggle must commit /opt/flag = true"
    );
}

fn template_fixture(row: DynamicNodeSpec, keyed: bool) -> (DynamicRuntime, RecordingSink) {
    let mut runtime = make_mini_runtime();
    let mut log = RecordingSink::default();
    let mut list = DynamicNodeSpec::new("r", "group");
    list.children = Some(ChildrenSpec::Template {
        template_node: row.key.clone(),
        data_path: "/items".into(),
        stable_key_field: keyed.then(|| "id".into()),
    });
    let items = template_items(&["a", "b", "c"]);
    runtime
        .apply_mutation(
            &mini_session(),
            mini_start(vec![list, row], obj(vec![("items", items)])),
            &mut log,
        )
        .unwrap();
    (runtime, log)
}

fn template_items(ids: &[&str]) -> DynamicValue {
    DynamicValue::Array(
        ids.iter()
            .map(|id| obj(vec![("id", (*id).into()), ("text", (*id).into())]))
            .collect(),
    )
}

fn template_ids(runtime: &DynamicRuntime) -> Vec<ComponentId> {
    let root = runtime
        .node_component_id(&mini_session(), "one", &"r".into())
        .unwrap();
    runtime
        .surface_host(&mini_session(), "one")
        .unwrap()
        .get(root)
        .unwrap()
        .component::<StackContent>()
        .unwrap()
        .children()
        .iter()
        .map(Content::id)
        .collect()
}

fn replace_items(ids: &[&str]) -> DynamicSurfaceMutation {
    DynamicSurfaceMutation::ApplyDataOps {
        surface_id: "one".into(),
        ops: vec![DataOp::Set {
            path: "/items".into(),
            value: template_items(ids),
        }],
    }
}

#[test]
fn reordered_keyed_action_reads_current_row_and_current_index() {
    let mut row = DynamicNodeSpec::new("row", "ActionButton");
    row.action = Some(ActionSpec::EmitEvent {
        name: "choose".into(),
        payload: [
            ("id".into(), EvalExpr::DataRef("id".into())),
            ("index".into(), EvalExpr::CollectionIndex { offset: 0 }),
        ]
        .into(),
    });
    let (mut rt, mut log) = template_fixture(row, true);
    let session = mini_session();
    let first = template_ids(&rt)[0];
    rt.apply_mutation(&session, replace_items(&["c", "a", "b"]), &mut log)
        .unwrap();
    assert_eq!(template_ids(&rt)[1], first);
    let frame = Rect::new(0.0, 0.0, 320.0, 240.0);
    rt.render_surface(
        &session,
        "one",
        &mut Scene::new(),
        &mut CpuTextHost,
        frame,
        frame,
        Palette::from(Theme::LIGHT),
    )
    .unwrap();
    assert!(
        rt.surface_host_mut(&session, "one")
            .unwrap()
            .focus(Some(first), true)
    );
    for down in [true, false] {
        rt.dispatch_event(
            &session,
            "one",
            &ContentEvent::Key {
                key: ControlKey::Enter,
                down,
            },
            &mut log,
        )
        .unwrap();
    }
    let [DynamicOutboundEvent::UserAction { context, .. }] = log.events.as_slice() else {
        panic!("expected one action, got {:?}", log.events);
    };
    assert_eq!(context["id"], DynamicValue::from("a"));
    assert_eq!(context["index"], DynamicValue::Number(1.0));
}

#[test]
fn keyless_field_patch_and_local_commit_keep_editor_but_row_moves_invalidate_it() {
    let mut row = DynamicNodeSpec::new("row", "Input");
    row.props
        .insert("value".into(), EvalExpr::DataRef("text".into()));
    row.two_way_binding = Some("text".into());
    let (mut rt, mut log) = template_fixture(row, false);
    let session = mini_session();
    let ids = template_ids(&rt);
    let editor = ids[1];
    let host = rt.surface_host_mut(&session, "one").unwrap();
    assert!(host.focus(Some(editor), true));
    let mount = host.semantic_mount(editor).unwrap();
    rt.dispatch_event(
        &session,
        "one",
        &ContentEvent::Preedit {
            text: "zhong".into(),
            selection: 5..5,
            clauses: std::iter::once(0..5).collect(),
            replacement: None,
        },
        &mut log,
    )
    .unwrap();
    rt.apply_mutation(&session, mini_set("/items/1/text", "server"), &mut log)
        .unwrap();
    assert_eq!(template_ids(&rt), ids);
    assert!(rt.surface_host(&session, "one").unwrap().is_composing());
    let draft = rt.draft_state(&session, "one", editor).unwrap();
    assert_eq!(draft.pending_external().unwrap().payload, "server");
    assert_eq!(draft.journal().current().payload, "b");

    // Replacing a composing row cannot safely transfer the marked text to another item.
    let err = rt
        .apply_mutation(&session, replace_items(&["x", "a", "b", "c"]), &mut log)
        .unwrap_err();
    assert_eq!(err.kind, RuntimeErrorKind::CompositionViolation);
    assert_eq!(template_ids(&rt), ids);
    assert!(rt.surface_host(&session, "one").unwrap().is_composing());
    rt.dispatch_event(&session, "one", &ContentEvent::Unmark, &mut log)
        .unwrap();
    let host = rt.surface_host(&session, "one").unwrap();
    assert_eq!(host.focused(), Some(editor));
    assert_eq!(host.semantic_mount(editor), Some(mount));
    let draft = rt.draft_state(&session, "one", editor).unwrap();
    assert_eq!(draft.journal().current().payload, "zhongb");
    assert!(draft.pending_external().is_none());
    let path = tekes_ui_dynamic::AbsolutePath::parse("/items/1/text").unwrap();
    assert_eq!(
        rt.surface_data(&session, "one").unwrap().get(&path),
        Some(&DynamicValue::from("zhongb"))
    );

    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::ApplyDataOps {
            surface_id: "one".into(),
            ops: vec![DataOp::Delete {
                path: "/items/1".into(),
            }],
        },
        &mut log,
    )
    .unwrap();
    let after = template_ids(&rt);
    assert_eq!(after[0], ids[0]);
    assert!(!ids.contains(&after[1]));
    assert!(rt.draft_state(&session, "one", editor).is_none());
    rt.apply_mutation(&session, replace_items(&["x", "a", "c"]), &mut log)
        .unwrap();
    assert!(template_ids(&rt).iter().all(|id| !after.contains(id)));
}

#[test]
fn zero_surface_budget_applies_to_first_creation_in_a_new_session() {
    let mut rt = DynamicRuntime::new(
        build_registry(),
        ResourceQuota {
            max_surfaces_per_session: 0,
            ..ResourceQuota::default()
        },
    );
    let session = mini_session();
    let err = rt
        .apply_mutation(
            &session,
            DynamicSurfaceMutation::CreateSurface {
                surface_id: "s".into(),
                default_catalog: None,
                root_key: None,
                initial_data: None,
                initial_nodes: vec![],
            },
            &mut RecordingSink::default(),
        )
        .unwrap_err();
    assert_eq!(
        err.kind,
        RuntimeErrorKind::QuotaExceeded {
            resource: "surfaces_per_session",
            limit: 0,
            actual: 1
        }
    );
    assert!(rt.surface_instance(&session, "s").is_none());
}

#[test]
fn dynamic_index_offset_observes_dependencies_types_and_expression_budget() {
    let session = mini_session();
    let mut log = RecordingSink::default();
    let mut list = DynamicNodeSpec::new("root", "VStack");
    list.children = Some(ChildrenSpec::Template {
        template_node: "index".into(),
        data_path: "/items".into(),
        stable_key_field: None,
    });
    let index = label_spec(
        "index",
        EvalExpr::CollectionIndexWithOffset {
            offset: Box::new(EvalExpr::DataRef("/offset".into())),
        },
    );
    let mount = DynamicSurfaceMutation::CreateSurface {
        surface_id: "one".into(),
        root_key: None,
        default_catalog: Some(TEST_CATALOG_ID.into()),
        initial_nodes: vec![list, index],
        initial_data: Some(obj(vec![
            ("items", template_items(&["a", "b"])),
            ("offset", 0.25.into()),
        ])),
    };
    let mut limited = DynamicRuntime::new(
        build_registry(),
        ResourceQuota {
            max_expr_depth: 0,
            ..ResourceQuota::default()
        },
    );
    assert_eq!(
        limited
            .apply_mutation(&session, mount.clone(), &mut log)
            .unwrap_err()
            .kind,
        RuntimeErrorKind::RecursionLimitExceeded { limit: 0 }
    );
    assert!(limited.surface_instance(&session, "one").is_none());
    let mut rt = DynamicRuntime::new(build_registry(), ResourceQuota::default());
    rt.apply_mutation(&session, mount, &mut log).unwrap();
    let root = rt
        .node_component_id(&session, "one", &"root".into())
        .unwrap();
    let second = |rt: &DynamicRuntime| {
        rt.surface_host(&session, "one")
            .unwrap()
            .get(root)
            .unwrap()
            .component::<StackContent>()
            .unwrap()
            .children()[1]
            .component::<TextContent>()
            .unwrap()
            .text()
            .to_owned()
    };
    assert_eq!(second(&rt), "1.25");
    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::ApplyDataOps {
            surface_id: "one".into(),
            ops: vec![DataOp::Set {
                path: "/offset".into(),
                value: (-0.5).into(),
            }],
        },
        &mut log,
    )
    .unwrap();
    assert_eq!(second(&rt), "0.5");
    let err = rt
        .apply_mutation(&session, mini_set("/offset", "wrong"), &mut log)
        .unwrap_err();
    assert_eq!(err.kind, RuntimeErrorKind::ExpressionFailed);
    assert_eq!(second(&rt), "0.5");
    assert!(log.events.is_empty());
}

#[test]
fn unrelated_patch_preserves_geometry_and_array_delete_refreshes_shifted_subscriber() {
    let mut rt = make_mini_runtime();
    let mut log = RecordingSink::default();
    let session = mini_session();
    rt.apply_mutation(
        &session,
        mini_start(
            vec![mini_label("r", "/items/1/text")],
            obj(vec![("items", template_items(&["a", "b", "c"]))]),
        ),
        &mut log,
    )
    .unwrap();
    let frame = Rect::new(0.0, 0.0, 240.0, 80.0);
    rt.render_surface(
        &session,
        "one",
        &mut Scene::new(),
        &mut CpuTextHost,
        frame,
        frame,
        Palette::from(Theme::LIGHT),
    )
    .unwrap();
    let stamp = rt
        .surface_host(&session, "one")
        .unwrap()
        .ax_publication_stamp();
    rt.apply_mutation(&session, mini_set("/other", "not a dependency"), &mut log)
        .unwrap();
    let host = rt.surface_host(&session, "one").unwrap();
    assert_eq!(host.ax_publication_stamp(), stamp);
    assert!(host.semantic_scope().has_current_geometry());
    assert_eq!(mini_display(&rt, "r"), "b");
    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::ApplyDataOps {
            surface_id: "one".into(),
            ops: vec![DataOp::Delete {
                path: "/items/0".into(),
            }],
        },
        &mut log,
    )
    .unwrap();
    assert_eq!(mini_display(&rt, "r"), "c");
}

#[test]
fn draft_acknowledgement_keeps_newer_payload_and_remote_sync_preserves_undo() {
    let mut field = TextFieldContent::new("notes", "seed");
    let mut draft =
        DraftSyncState::new("notes", "seed", field.input().external_baseline()).unwrap();
    let submission = draft
        .journal_mut()
        .begin_submission("request", |_| Ok(()))
        .unwrap();
    assert!(field.insert_text("new ", None));
    draft.sync_from_editor(&field, |_| Ok(())).unwrap();
    assert!(
        draft
            .journal_mut()
            .acknowledge("notes", submission.draft.version, "request", |_| Ok(()))
            .unwrap()
    );
    assert!(!draft.journal().is_acknowledged());
    assert_eq!(draft.journal().current().payload, "new seed");
    assert!(matches!(
        draft.apply_remote_value(&mut field, SurfaceGeneration(1), "server".into()),
        RemoteTextOutcome::Applied { changed: true }
    ));
    assert!(field.undo());
    assert_ne!(field.text(), "server");
}

#[test]
fn host_reading_checkpoint_keeps_history_during_incremental_append() {
    use tekes_ui_controls::composition::ContentReadingPosition;

    let session = mini_session();
    let mut rt = DynamicRuntime::new(build_registry(), ResourceQuota::default());
    let mut log = RecordingSink::default();
    let mut scroll = DynamicNodeSpec::new("root", "ScrollBox");
    scroll.single_child = Some("r".into());
    scroll
        .props
        .insert("height".into(), EvalExpr::Literal(60.0.into()));
    let mut rows = DynamicNodeSpec::new("r", "VStack");
    rows.children = Some(ChildrenSpec::Template {
        template_node: "label".into(),
        data_path: "/items".into(),
        stable_key_field: Some("id".into()),
    });
    let ids = ["a", "b", "c", "d", "e", "f", "g", "h", "i"];
    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::CreateSurface {
            surface_id: "one".into(),
            default_catalog: Some(TEST_CATALOG_ID.into()),
            root_key: None,
            initial_nodes: vec![
                scroll,
                rows,
                label_spec("label", EvalExpr::DataRef("text".into())),
            ],
            initial_data: Some(obj(vec![("items", template_items(&ids[..8]))])),
        },
        &mut log,
    )
    .unwrap();
    let owner = rt
        .node_component_id(&session, "one", &"root".into())
        .unwrap();
    let render = |rt: &mut DynamicRuntime| {
        let frame = Rect::new(0.0, 0.0, 240.0, 60.0);
        rt.render_surface(
            &session,
            "one",
            &mut Scene::new(),
            &mut CpuTextHost,
            frame,
            frame,
            Palette::from(Theme::LIGHT),
        )
        .unwrap();
    };
    let keys = |rt: &DynamicRuntime| {
        ids.iter()
            .map(|s| s.to_string())
            .zip(template_ids(rt))
            .collect::<Vec<_>>()
    };
    let before = keys(&rt);
    let (version, ()) = rt
        .surface_host_mut(&session, "one")
        .unwrap()
        .set_scroll_reading_document(
            owner,
            "feed",
            1,
            before.iter().map(|v| v.1).collect(),
            |_| (),
        )
        .unwrap();
    render(&mut rt);
    let scroll = rt
        .surface_host_mut(&session, "one")
        .unwrap()
        .get_mut(owner)
        .unwrap()
        .component_mut::<ScrollContent>()
        .unwrap();
    scroll.stop_following();
    assert!(scroll.scroll_to(0.0, 40.0));
    render(&mut rt);
    let prior = rt
        .surface_host(&session, "one")
        .unwrap()
        .capture_scroll_reading_checkpoint(owner, &version, &before)
        .unwrap();
    let ContentReadingPosition::History { item, screen_y, .. } = prior.position else {
        panic!("history was lost")
    };
    rt.apply_mutation(&session, replace_items(&ids), &mut log)
        .unwrap();
    let after = keys(&rt);
    assert_eq!(&after[..8], before.as_slice());
    let (next, ()) = rt
        .surface_host_mut(&session, "one")
        .unwrap()
        .update_scroll_reading_document(
            owner,
            &version,
            2,
            after.iter().map(|v| v.1).collect(),
            |_| (),
        )
        .unwrap();
    render(&mut rt);
    let current = rt
        .surface_host(&session, "one")
        .unwrap()
        .capture_scroll_reading_checkpoint(owner, &next, &after)
        .unwrap();
    let ContentReadingPosition::History {
        item: actual,
        screen_y: y,
        ..
    } = current.position
    else {
        panic!("append forced following latest")
    };
    assert_eq!(actual, item);
    assert!((y - screen_y).abs() < 0.001);
}

#[test]
fn tree_expression_node_and_template_limits_reject_before_publication() {
    let check = |quota, nodes: Vec<DynamicNodeSpec>, expected| {
        let mut rt = DynamicRuntime::new(build_registry(), quota);
        let mut log = RecordingSink::default();
        let session = mini_session();
        let result = rt.apply_mutation(
            &session,
            DynamicSurfaceMutation::CreateSurface {
                surface_id: "one".into(),
                default_catalog: Some(TEST_CATALOG_ID.into()),
                root_key: None,
                initial_nodes: nodes,
                initial_data: Some(obj(vec![("items", template_items(&["a", "b", "c"]))])),
            },
            &mut log,
        );
        assert_eq!(result.unwrap_err().kind, expected);
        assert!(rt.surface_instance(&session, "one").is_none());
        assert!(log.events.is_empty());
    };
    let quota = ResourceQuota::default();
    let mut tree = Vec::new();
    for i in 0..=quota.max_tree_depth {
        let key = if i == 0 {
            "root".to_string()
        } else {
            i.to_string()
        };
        let mut node = DynamicNodeSpec::new(key.as_str(), "VStack");
        node.single_child = Some(NodeKey((i + 1).to_string()));
        tree.push(node);
    }
    tree.push(label_spec(
        &(quota.max_tree_depth + 1).to_string(),
        EvalExpr::Literal("x".into()),
    ));
    check(
        quota,
        tree,
        RuntimeErrorKind::RecursionLimitExceeded {
            limit: quota.max_tree_depth,
        },
    );
    let mut expr = EvalExpr::Literal("x".into());
    for _ in 0..=quota.max_expr_depth {
        expr = EvalExpr::FunctionCall {
            catalog_id: None,
            name: "localEcho".into(),
            args: [("v".into(), expr)].into(),
        };
    }
    check(
        quota,
        vec![label_spec("root", expr)],
        RuntimeErrorKind::RecursionLimitExceeded {
            limit: quota.max_expr_depth,
        },
    );
    let mut list = DynamicNodeSpec::new("root", "VStack");
    list.children = Some(ChildrenSpec::Template {
        template_node: "row".into(),
        data_path: "/items".into(),
        stable_key_field: None,
    });
    let nodes = vec![list, label_spec("row", EvalExpr::DataRef("text".into()))];
    check(
        ResourceQuota {
            max_nodes_per_surface: 3,
            ..quota
        },
        nodes.clone(),
        RuntimeErrorKind::QuotaExceeded {
            resource: "nodes_per_surface",
            limit: 3,
            actual: 4,
        },
    );
    check(
        ResourceQuota {
            max_template_items: 2,
            ..quota
        },
        nodes,
        RuntimeErrorKind::QuotaExceeded {
            resource: "template_items",
            limit: 2,
            actual: 3,
        },
    );
}

#[test]
fn deferred_ime_patch_is_discarded_when_a_composing_surface_is_recreated() {
    let mut rt = make_mini_runtime();
    let mut log = RecordingSink::default();
    let session = mini_session();
    let path = tekes_ui_dynamic::AbsolutePath::parse("/text").unwrap();
    let mount = |rt: &mut DynamicRuntime, log: &mut RecordingSink, initial: &str| {
        let mut input = DynamicNodeSpec::new("r", "Input");
        input
            .props
            .insert("value".into(), EvalExpr::DataRef("/text".into()));
        input.two_way_binding = Some("/text".into());
        rt.apply_mutation(
            &session,
            mini_start(vec![input], obj(vec![("text", initial.into())])),
            log,
        )
        .unwrap();
        let id = rt.node_component_id(&session, "one", &"r".into()).unwrap();
        assert!(
            rt.surface_host_mut(&session, "one")
                .unwrap()
                .focus(Some(id), true)
        );
        id
    };
    let preedit = ContentEvent::Preedit {
        text: "pin".into(),
        selection: 3..3,
        clauses: std::iter::once(0..3).collect(),
        replacement: None,
    };
    let old = mount(&mut rt, &mut log, "original");
    let generation = rt.surface_instance(&session, "one").unwrap().generation;
    rt.dispatch_event(&session, "one", &preedit, &mut log)
        .unwrap();
    rt.apply_mutation(&session, mini_set("/text", "late"), &mut log)
        .unwrap();
    assert!(rt.surface_host(&session, "one").unwrap().is_composing());
    let draft = rt.draft_state(&session, "one", old).unwrap();
    assert_eq!(draft.journal().current().payload, "original");
    let pending = draft.pending_external().unwrap();
    assert_eq!(pending.generation, generation);
    assert_eq!(pending.payload, "late");

    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::DeleteSurface {
            surface_id: "one".into(),
        },
        &mut log,
    )
    .unwrap();
    let current = mount(&mut rt, &mut log, "");
    assert_ne!(
        rt.surface_instance(&session, "one").unwrap().generation,
        generation
    );
    assert!(rt.draft_state(&session, "one", old).is_none());
    let check = |rt: &DynamicRuntime, expected: &str| {
        let host = rt.surface_host(&session, "one").unwrap();
        assert!(!host.is_composing());
        assert_eq!(
            host.get(current)
                .unwrap()
                .component::<TextFieldContent>()
                .unwrap()
                .text(),
            expected
        );
        let draft = rt.draft_state(&session, "one", current).unwrap();
        assert!(draft.pending_external().is_none());
        assert_eq!(draft.journal().current().payload, expected);
        assert_eq!(
            rt.surface_data(&session, "one").unwrap().get(&path),
            Some(&DynamicValue::from(expected))
        );
    };
    check(&rt, "");
    rt.dispatch_event(&session, "one", &preedit, &mut log)
        .unwrap();
    assert!(rt.surface_host(&session, "one").unwrap().is_composing());
    rt.dispatch_event(
        &session,
        "one",
        &ContentEvent::Key {
            key: ControlKey::Escape,
            down: true,
        },
        &mut log,
    )
    .unwrap();
    check(&rt, "");
    rt.dispatch_event(
        &session,
        "one",
        &ContentEvent::Commit {
            text: "new".into(),
            replacement: None,
        },
        &mut log,
    )
    .unwrap();
    check(&rt, "new");
}

#[test]
fn drained_actions_cannot_cross_recreated_surface_generation() {
    let mut rt = make_mini_runtime();
    let mut log = RecordingSink::default();
    let session = mini_session();
    let mut button = DynamicNodeSpec::new("r", "ActionButton");
    button.action = Some(ActionSpec::EmitEvent {
        name: "activate".into(),
        payload: BTreeMap::new(),
    });
    let mount = mini_start(vec![button], obj(vec![]));
    rt.apply_mutation(&session, mount.clone(), &mut log)
        .unwrap();
    let old = rt.node_component_id(&session, "one", &"r".into()).unwrap();
    let frame = Rect::new(0.0, 0.0, 240.0, 60.0);
    rt.render_surface(
        &session,
        "one",
        &mut Scene::new(),
        &mut CpuTextHost,
        frame,
        frame,
        Palette::from(Theme::LIGHT),
    )
    .unwrap();
    let host = rt.surface_host_mut(&session, "one").unwrap();
    assert!(host.focus(Some(old), true));
    for down in [true, false] {
        host.event(&ContentEvent::Key {
            key: ControlKey::Enter,
            down,
        });
    }
    let queued = host.drain_action_records();
    assert!(!queued.is_empty());
    rt.apply_mutation(
        &session,
        DynamicSurfaceMutation::DeleteSurface {
            surface_id: "one".into(),
        },
        &mut log,
    )
    .unwrap();
    rt.apply_mutation(&session, mount, &mut log).unwrap();
    assert_ne!(
        rt.node_component_id(&session, "one", &"r".into()),
        Some(old)
    );
    rt.sync_after_host_event(
        &session,
        "one",
        &Default::default(),
        false,
        queued,
        &mut log,
    )
    .unwrap();
    assert!(log.events.is_empty());
}

#[derive(Debug)]
struct CatalogProbe;

impl CatalogFunctionAdapter for CatalogProbe {
    fn name(&self) -> &str {
        "probe"
    }

    fn policy(&self) -> InvocationPolicy {
        InvocationPolicy::local_or_remote()
    }

    fn call(
        &self,
        _ctx: &FunctionEvalContext<'_>,
        _args: &BTreeMap<String, DynamicValue>,
    ) -> Result<DynamicValue, RuntimeError> {
        panic!("runtime bypassed the catalog-aware override")
    }

    fn call_in_catalog(
        &self,
        ctx: &FunctionEvalContext<'_>,
        _args: &BTreeMap<String, DynamicValue>,
        catalog: &LocalCatalog,
        remaining_depth: usize,
    ) -> Result<DynamicValue, RuntimeError> {
        assert!(catalog.function("readTitle").is_some());
        Ok(format!("{}:{remaining_depth}:{}", catalog.id(), ctx.user_activated).into())
    }
}

fn catalog_probe_runtime() -> DynamicRuntime {
    let mut registry = LocalCatalogRegistry::new();
    let mut local = LocalCatalog::new("mini", "1");
    local.register_component(StrictCell("label"));
    local.register_component(ButtonAdapter);
    local.register_function(LocalOnlyEcho).unwrap();
    registry.register_catalog(local).unwrap();
    let mut other = LocalCatalog::new("other", "2");
    other.register_function(CatalogProbe).unwrap();
    other.register_function(ReadRootTitle).unwrap();
    registry.register_catalog(other).unwrap();
    DynamicRuntime::new(
        registry,
        ResourceQuota {
            max_expr_depth: 1,
            ..ResourceQuota::default()
        },
    )
}

fn probe_call() -> EvalExpr {
    EvalExpr::FunctionCall {
        catalog_id: Some("other".into()),
        name: "probe".into(),
        args: BTreeMap::new(),
    }
}

#[test]
fn nested_binding_uses_resolved_catalog_and_remaining_depth_at_limit() {
    let mut rt = catalog_probe_runtime();
    let session = mini_session();
    let mut log = RecordingSink::default();
    let echo = |value| EvalExpr::FunctionCall {
        catalog_id: None,
        name: "localEcho".into(),
        args: [("v".into(), value)].into(),
    };
    let mut root = DynamicNodeSpec::new("r", "label");
    root.props.insert("s".into(), echo(probe_call()));
    rt.apply_mutation(
        &session,
        mini_start(vec![root.clone()], obj(vec![("title", "hello".into())])),
        &mut log,
    )
    .unwrap();
    assert_eq!(mini_display(&rt, "r"), "other:0:false");

    root.props.insert("s".into(), echo(echo(probe_call())));
    let err = rt
        .apply_mutation(
            &session,
            DynamicSurfaceMutation::UpsertNodes {
                surface_id: "one".into(),
                nodes: vec![root],
            },
            &mut log,
        )
        .unwrap_err();
    assert_eq!(
        err.kind,
        RuntimeErrorKind::RecursionLimitExceeded { limit: 1 }
    );
    assert_eq!(mini_display(&rt, "r"), "other:0:false");
    assert!(log.events.is_empty());
}

#[test]
fn rpc_dispatches_default_and_override_after_authorization() {
    let mut rt = catalog_probe_runtime();
    let session = mini_session();
    let mut log = RecordingSink::default();
    rt.apply_mutation(
        &session,
        mini_start(vec![], obj(vec![("title", "hello".into())])),
        &mut log,
    )
    .unwrap();
    let mut invoke = |catalog: &str, name: &str| {
        rt.apply_mutation(
            &session,
            DynamicSurfaceMutation::InvokeLocalFunction {
                surface_id: Some("one".into()),
                call_id: name.into(),
                catalog_id: catalog.into(),
                function_name: name.into(),
                args: BTreeMap::new(),
            },
            &mut log,
        )
        .unwrap();
        let Some(DynamicOutboundEvent::LocalFunctionResponse {
            outcome, call_id, ..
        }) = log.events.pop()
        else {
            panic!("missing function response");
        };
        assert_eq!(call_id.0, name);
        outcome
    };
    assert_eq!(
        invoke("other", "readTitle").unwrap(),
        DynamicValue::from("hello")
    );
    assert_eq!(
        invoke("other", "probe").unwrap(),
        DynamicValue::from("other:1:false")
    );
    assert_eq!(
        invoke("mini", "localEcho").unwrap_err().kind,
        RuntimeErrorKind::PermissionDenied
    );
}

#[test]
fn activated_action_passes_catalog_and_root_depth_to_override() {
    let mut rt = catalog_probe_runtime();
    let session = mini_session();
    let mut log = RecordingSink::default();
    let mut button = DynamicNodeSpec::new("r", "ActionButton");
    button.action = Some(ActionSpec::EmitEvent {
        name: "inspect".into(),
        payload: [("result".into(), probe_call())].into(),
    });
    rt.apply_mutation(&session, mini_start(vec![button], obj(vec![])), &mut log)
        .unwrap();
    let id = rt.node_component_id(&session, "one", &"r".into()).unwrap();
    let frame = Rect::new(0.0, 0.0, 240.0, 60.0);
    rt.render_surface(
        &session,
        "one",
        &mut Scene::new(),
        &mut CpuTextHost,
        frame,
        frame,
        Palette::from(Theme::LIGHT),
    )
    .unwrap();
    assert!(
        rt.surface_host_mut(&session, "one")
            .unwrap()
            .focus(Some(id), true)
    );
    for down in [true, false] {
        rt.dispatch_event(
            &session,
            "one",
            &ContentEvent::Key {
                key: ControlKey::Enter,
                down,
            },
            &mut log,
        )
        .unwrap();
    }
    let [DynamicOutboundEvent::UserAction { context, .. }] = log.events.as_slice() else {
        panic!("expected a single activated event");
    };
    assert_eq!(context["result"], DynamicValue::from("other:1:true"));
}
