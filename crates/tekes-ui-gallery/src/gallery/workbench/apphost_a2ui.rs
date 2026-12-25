//! The Gallery case table hosts one live A2UI example at a time. Switching
//! cases updates the root's children without replacing the shared data model.
mod case_payload;
mod case_table;
#[cfg(test)]
mod case_tests;
mod cases;
mod editor;
mod live_preview;

use std::collections::BTreeSet;

use crate::gallery::apphost_panels;
use serde_json::{Value, json};
use tekes_ui_a2ui::{
    A2UI_PROTOCOL_VERSION, A2uiAdapter, A2uiConfig, BASIC_CORE_V1_CATALOG_ID,
    BASIC_CORE_V3_CATALOG_ID, BasicCatalogHostPorts, BasicCoreAssembly,
    basic_core_v1_catalog_definition, basic_core_v2_catalog_definition,
    basic_core_v3_catalog_definition, build_basic_core_v1_catalog, build_basic_core_v2_catalog,
    build_basic_core_v3_catalog, validate_catalog_definition,
};
use tekes_ui_controls::composition::{
    ComponentId, Content, ContentEvent, ContentHost, StatusBadgeContent, StatusBadgePresentation,
};
use tekes_ui_controls::extended::StatusBadge;
use tekes_ui_dynamic::{
    BuildContext, CatalogComponentAdapter, DynamicRuntime, DynamicValue, LocalCatalog,
    LocalCatalogRegistry, ResourceQuota, RuntimeError, RuntimeErrorKind, SessionId, UpdateOutcome,
};

pub(crate) const ROUTE: &str = "dynamic-a2ui";
const CASES: [(&str, &str, &str); 7] = [
    ("新建工单", "摘要、优先级与加急标记", "填写摘要并提交"),
    ("工单处理", "#1842  月报下载中断", "切换两栏宽度"),
    ("会议室预约", "青竹会议室 · 8 人", "选日期和时段，预览预约"),
    ("库存补货", "A4 纸 · 8 包 · ¥32/包", "计算到货量与总价"),
    ("差旅报销", "高铁 ¥268 · 住宿 ¥420", "核对报销金额"),
    ("上线清单", "版本核对与数据备份", "完成并重置清单"),
    ("输入校验", "密码框与文本类型错误", "查看拒绝原因"),
];

fn initial_tasks() -> Value {
    json!([{"title":"核对本次上线的版本号"},{"title":"确认数据库已备份"}])
}

fn task_button(empty: bool) -> [Value; 2] {
    let (label, name) = if empty {
        ("重置清单", "resetTasks")
    } else {
        ("完成下一项", "completeTask")
    };
    [
        json!({
            "id":"check_next","component":"Button","child":"check_label",
            "@accessibility":{"label":label},
            "action":{"event":{"name":name,"userMessage":label,"context":{"items":{"@path":"/items"}}}}
        }),
        json!({"id":"check_label","component":"Text","text":label}),
    ]
}

const GALLERY_CHROME_NODES: usize = 3;

fn gallery_chrome() -> [Value; GALLERY_CHROME_NODES] {
    [
        json!({"id":"intro","component":"Text","variant":"h2","text":"A2UI 1.0 · 业务案例"}),
        json!({"id":"scope_caption","component":"Text","variant":"caption","text":"点击表格中的一行切换案例。所有操作仅在本地演示。"}),
        json!({"id":"case_table","component":"GalleryCaseTable","@catalogId":OPS_CATALOG_ID}),
    ]
}

fn case_root(index: usize) -> Value {
    let card = [
        "form_card",
        "layout_card",
        "room_card",
        "stock_card",
        "expense_card",
        "list_card",
        "error_card",
    ][index];
    json!({"id":"root","component":"Column","children":["intro","scope_caption","case_table",card]})
}

const DOCS: &str = "# A2UI 1.0 案例

点击表格中的一行，或用方向键定位后按回车，在表格下方试用。示例数据只保存在当前窗口中，提交不会发送到外部系统。

## 编辑模型返回的 JSON

右侧 Documents 展示当前案例可独立发送的 createSurface，去掉了 Gallery 的表格和其他案例。操作后可在上方选择首次创建或最近一次操作的各条更新。更新必须发送到同一个 surfaceId。输入校验展示两条会被拒绝的原始消息。

直接修改右侧 JSON，校验通过后会实时预览。试着把标题中的“新建工单”换成“设备报修”。语法或协议有误时保留上次有效预览。编辑时自动按 JSON 语法着色。可以切换到只读查看，或还原当前示例。编辑创建消息会按定义重新创建界面，更新消息在同一案例中按顺序回放。

## 工单录入与处理

工单摘要使用 @checks 校验必填项。填好摘要后，选择优先级并提交。切换到工单处理，在右栏填写方案，点击加宽按钮，检查两栏互换宽度后草稿是否保留。

## 预约、补货与报销

输入 2027 年 1 月的日期，选择会议时段和设备，预览预约明细。调整补货量，核对入库后的库存和采购总额。勾选差旅费用与凭证，查看报销结果。

## 清单与校验

完成上线清单里的任务，观察列表进入空态。输入校验展示适配器拒绝密码明文降级和错误文本类型的实际回执。

## 目录与消息

会议室预约使用 basic-core-v3 的日期输入和时段选项。其他可运行示例的独立消息使用 basic-core-v2，扩展了 basic-core-v1 的行列布局。表格和 OpsStatusBadge 来自 Gallery 本地目录。切换行通过 updateComponents 更换详情，控件值由同一份数据模型保留。";
const SURFACE_ID: &str = "gallery_a2ui";
const OPS_CATALOG_ID: &str = "https://example.com/catalogs/ops/v1/catalog.json";

#[derive(Debug)]
struct GalleryOpsBadgeAdapter;

impl CatalogComponentAdapter for GalleryOpsBadgeAdapter {
    fn component_type(&self) -> &str {
        "OpsStatusBadge"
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
            .unwrap_or("在线");
        let badge = StatusBadgeContent::new(StatusBadge::Succeeded, label)
            .map_err(|e| {
                RuntimeError::new(
                    RuntimeErrorKind::CompositionViolation,
                    format!("OpsStatusBadge: {e:?}"),
                )
            })?
            .with_presentation(StatusBadgePresentation::Dot);
        Ok(Content::new(id, badge))
    }

    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        let label = ctx
            .props
            .get("label")
            .and_then(DynamicValue::as_str)
            .unwrap_or("在线");
        if let Some(badge) = content.component_mut::<StatusBadgeContent>() {
            badge
                .update(StatusBadge::Succeeded, label, None, None, false)
                .map_err(|e| {
                    RuntimeError::new(
                        RuntimeErrorKind::CompositionViolation,
                        format!("OpsStatusBadge update: {e:?}"),
                    )
                })?;
            Ok(UpdateOutcome::Applied)
        } else {
            Ok(UpdateOutcome::NeedsRebuild)
        }
    }
}

fn ops_catalog_definition() -> Value {
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": OPS_CATALOG_ID,
        "protocolVersion": A2UI_PROTOCOL_VERSION,
        "catalogId": OPS_CATALOG_ID,
        "title": "Gallery Ops v1 Catalog",
        "components": {
            "GalleryCaseTable": {
                "type": "object",
                "properties": { "component": { "const": "GalleryCaseTable" } },
                "required": ["component"]
            },
            "OpsStatusBadge": {
                "type": "object",
                "properties": {
                    "component": { "const": "OpsStatusBadge" },
                    "label": { "$ref": "common_types.json#/$defs/DynamicString" }
                },
                "required": ["component", "label"]
            }
        }
    })
}

fn assemble_gallery_a2ui() -> anyhow::Result<BasicCoreAssembly> {
    assemble_gallery_with_limits(A2uiConfig::default(), ResourceQuota::default())
}

fn assemble_gallery_with_limits(
    config: A2uiConfig,
    quota: ResourceQuota,
) -> anyhow::Result<BasicCoreAssembly> {
    let ports = BasicCatalogHostPorts::default();
    let blocked_urls = std::sync::Arc::clone(&ports.blocked_urls);
    let basic_cat = build_basic_core_v1_catalog(&ports)
        .map_err(|e| anyhow::anyhow!("basic-core-v1 catalog: {e}"))?;

    let mut ops_cat = LocalCatalog::new(OPS_CATALOG_ID, A2UI_PROTOCOL_VERSION);
    ops_cat.register_component(GalleryOpsBadgeAdapter);
    ops_cat.register_component(case_table::CaseTableAdapter);

    let mut registry = LocalCatalogRegistry::new();
    registry
        .register_catalog(basic_cat)
        .map_err(|e| anyhow::anyhow!("register basic-core-v1: {e}"))?;
    registry
        .register_catalog(build_basic_core_v2_catalog(&ports)?)
        .map_err(|e| anyhow::anyhow!("register basic-core-v2: {e}"))?;
    registry
        .register_catalog(build_basic_core_v3_catalog(&ports)?)
        .map_err(|e| anyhow::anyhow!("register basic-core-v3: {e}"))?;
    registry
        .register_catalog(ops_cat)
        .map_err(|e| anyhow::anyhow!("register ops/v1: {e}"))?;

    let mut adapter = A2uiAdapter::new(config);
    adapter
        .register_catalog_metadata(validate_catalog_definition(
            &basic_core_v1_catalog_definition(),
        )?)
        .map_err(|e| anyhow::anyhow!("basic-core-v1 metadata: {e}"))?;
    adapter.register_catalog_metadata(validate_catalog_definition(
        &basic_core_v2_catalog_definition(),
    )?)?;
    adapter.register_catalog_metadata(validate_catalog_definition(
        &basic_core_v3_catalog_definition(),
    )?)?;
    adapter
        .register_catalog_metadata(validate_catalog_definition(&ops_catalog_definition())?)
        .map_err(|e| anyhow::anyhow!("ops/v1 metadata: {e}"))?;

    Ok(BasicCoreAssembly {
        adapter,
        runtime: DynamicRuntime::new(registry, quota),
        blocked_urls,
    })
}

/// Live Gallery exhibit owning a real A2UI v1.0 runtime and exposing its mounted `ContentHost`.
#[derive(Debug)]
pub(crate) struct AppHostA2ui {
    assembly: BasicCoreAssembly,
    session: SessionId,
    #[cfg(test)]
    captured_error_json: String,
    docs: ContentHost,
    showing_docs: bool,
    active_case: usize,
    initial_messages: Vec<Vec<Value>>,
    editor: editor::Editor,
    latest_updates: Vec<Value>,
    message_revision: u64,
    pending_composing: Option<BTreeSet<ComponentId>>,
    outbound_log: Vec<String>,
}

fn summarize_error_receipt(raw: &str) -> (String, String) {
    let parsed: Value = serde_json::from_str(raw).unwrap_or(Value::Null);
    let err = &parsed["error"];
    let code = err["code"].as_str().unwrap_or("UNKNOWN");
    let path = err["path"].as_str().unwrap_or("-");
    (code.to_owned(), path.to_owned())
}

impl AppHostA2ui {
    pub(crate) fn new() -> anyhow::Result<Self> {
        let mut assembly = assemble_gallery_a2ui()?;
        let session = SessionId::from("gallery-a2ui");

        // Capture real rejection receipts directly from adapter.process_json (no fake error JSON).
        let bad_obscured = json!({
            "version": A2UI_PROTOCOL_VERSION,
            "createSurface": {
                "surfaceId": "gallery_probe_obscured",
                "catalogId": BASIC_CORE_V1_CATALOG_ID,
                "components": [{
                    "id": "root",
                    "component": "TextField",
                    "label": "Password",
                    "value": "",
                    "variant": "obscured"
                }]
            }
        });
        let obscured_err = assembly.adapter.process_json(
            &mut assembly.runtime,
            &session,
            &bad_obscured.to_string(),
        );
        let bad_text = json!({
            "version": A2UI_PROTOCOL_VERSION,
            "createSurface": {
                "surfaceId": "gallery_probe_text",
                "catalogId": BASIC_CORE_V1_CATALOG_ID,
                "components": [{ "id": "root", "component": "Text", "text": 42 }]
            }
        });
        let text_err =
            assembly
                .adapter
                .process_json(&mut assembly.runtime, &session, &bad_text.to_string());
        let captured_error_json = obscured_err.first().cloned().unwrap_or_default();
        let validation_error_json = text_err.first().cloned().unwrap_or_default();
        let (obs_code, obs_path) = summarize_error_receipt(&captured_error_json);
        let (txt_code, txt_path) = summarize_error_receipt(&validation_error_json);

        let mut components = vec![case_root(0)];
        components.extend(gallery_chrome());
        components.extend(cases::components());
        components.extend(task_button(false));
        components.extend([
            json!({
                "id": "form_card",
                "component": "Card",
                "child": "form_col"
            }),
            json!({
                "id": "form_col",
                "component": "Column",
                "children": ["form_title", "summary_input", "priority_picker", "urgent_check", "submit_btn", "submit_feedback"]
            }),
            json!({
                "id": "form_title",
                "component": "Text",
                "variant": "h2",
                "text": "新建工单"
            }),
            json!({
                "id": "summary_input",
                "component": "TextField",
                "label": "工单摘要",
                "placeholder": "简述问题现象",
                "variant": "shortText",
                "value": { "@path": "/ticket/summary" },
                "@accessibility": {
                    "label": "工单摘要",
                    "description": "必填项，提交前会进行非空校验"
                },
                "@checks": [
                    {
                        "condition": {
                            "@call": "or",
                            "args": {
                                "values": [
                                    {
                                        "@call": "not",
                                        "args": { "value": { "@path": "/ticket/touched" } }
                                    },
                                    {
                                        "@call": "required",
                                        "args": { "value": { "@path": "/ticket/summary" } }
                                    }
                                ]
                            }
                        },
                        "message": "请填写工单摘要。"
                    }
                ]
            }),
            json!({
                "id": "priority_picker",
                "component": "ChoicePicker",
                "label": "优先级",
                "variant": "mutuallyExclusive",
                "displayStyle": "checkbox",
                "options": [
                    { "label": "普通", "value": "normal" },
                    { "label": "高", "value": "high" }
                ],
                "value": { "@path": "/ticket/priority" }
            }),
            json!({
                "id": "urgent_check",
                "component": "CheckBox",
                "label": "标记为加急处理",
                "value": { "@path": "/ticket/urgent" }
            }),
            json!({
                "id": "submit_label",
                "component": "Text",
                "text": "提交工单"
            }),
            json!({
                "id": "submit_btn",
                "component": "Button",
                "child": "submit_label",
                "variant": "primary",
                "action": {
                    "event": {
                        "name": "submitTicket",
                        "userMessage": "提交工单",
                        "context": {
                            "summary": { "@path": "/ticket/summary" },
                            "priority": { "@path": "/ticket/priority" },
                            "urgent": { "@path": "/ticket/urgent" }
                        }
                    }
                },
                "@checks": [
                    {
                        "condition": {
                            "@call": "required",
                            "args": { "value": { "@path": "/ticket/summary" } }
                        },
                        "message": "提交前需填写摘要。"
                    }
                ]
            }),
            json!({
                "id": "submit_feedback",
                "component": "Text",
                "variant": "caption",
                "text": { "@path": "/ticket/feedback" }
            }),
        ]);
        components.extend([
            json!({
                "id": "list_card",
                "component": "Card",
                "child": "list_col"
            }),
            json!({
                "id": "list_col",
                "component": "Column",
                "children": ["list_title", "task_list", "status_badge", "check_next"]
            }),
            json!({
                "id": "list_title",
                "component": "Text",
                "variant": "h2",
                "text": "上线前检查"
            }),
            json!({
                "id": "task_list",
                "component": "List",
                "direction": "vertical",
                "children": {
                    "componentId": "task_row_tpl",
                    "path": "/items"
                }
            }),
            json!({
                "id": "task_row_tpl",
                "component": "Row",
                "children": ["task_idx", "task_title"]
            }),
            json!({
                "id": "task_idx",
                "component": "Text",
                "variant": "caption",
                "text": {
                    "@call": "formatString",
                    "args": { "value": "#${@index(offset: 1)}" }
                }
            }),
            json!({
                "id": "task_title",
                "component": "Text",
                "text": { "@path": "title" }
            }),
            json!({
                "id": "status_badge",
                "component": "OpsStatusBadge",
                "@catalogId": OPS_CATALOG_ID,
                "label": "在线"
            }),
        ]);
        components.extend([
            json!({
                "id": "error_card",
                "component": "Card",
                "child": "error_col"
            }),
            json!({
                "id": "error_col",
                "component": "Column",
                "children": [
                    "err_heading",
                    "err_obscured",
                    "err_obscured_diag",
                    "err_validation",
                    "err_validation_diag"
                ]
            }),
            json!({
                "id": "empty_title",
                "component": "Text",
                "variant": "caption",
                "text": { "@path": "/emptyNotice" }
            }),
            json!({
                "id": "empty_list",
                "component": "List",
                "direction": "vertical",
                "children": {
                    "componentId": "empty_tpl",
                    "path": "/emptyItems"
                }
            }),
            json!({
                "id": "empty_tpl",
                "component": "Text",
                "text": { "@path": "title" }
            }),
            json!({
                "id": "err_heading",
                "component": "Text",
                "variant": "h2",
                "text": "安全与校验拦截"
            }),
            json!({
                "id": "err_obscured",
                "component": "Text",
                "text": { "@path": "/lastErrorSummary" }
            }),
            json!({
                "id": "err_obscured_diag",
                "component": "Text",
                "variant": "caption",
                "text": { "@path": "/lastErrorDiag" }
            }),
            json!({
                "id": "err_validation",
                "component": "Text",
                "text": { "@path": "/validationErrorSummary" }
            }),
            json!({
                "id": "err_validation_diag",
                "component": "Text",
                "variant": "caption",
                "text": { "@path": "/validationErrorDiag" }
            }),
        ]);
        let mut surface = json!({
            "version": A2UI_PROTOCOL_VERSION,
            "createSurface": {
                "surfaceId": SURFACE_ID,
                "catalogId": BASIC_CORE_V3_CATALOG_ID,
                "sendDataModel": true,
                "dataModel": {
                    "ticket": {
                        "summary": "",
                        "priority": ["normal"],
                        "urgent": false,
                        "touched": false,
                        "feedback": "填写摘要后即可提交。"
                    },
                    "items": initial_tasks(),
                    "emptyItems": [],
                    "emptyNotice": "全部完成，暂无待处理项。",
                    "lastErrorSummary": "已拦截不安全的密码明文降级（TextField.variant=obscured 暂不支持）",
                    "lastErrorDiag": format!("诊断码：{obs_code} · 路径：{obs_path}"),
                    "validationErrorSummary": "已拦截类型不匹配的组件属性（Text.text 必须为字符串）",
                    "validationErrorDiag": format!("诊断码：{txt_code} · 路径：{txt_path}")
                },
                "components": components
            }
        });
        surface["createSurface"]["dataModel"]
            .as_object_mut()
            .unwrap()
            .extend(cases::initial_data().as_object().unwrap().clone());
        let out =
            assembly
                .adapter
                .process_json(&mut assembly.runtime, &session, &surface.to_string());
        anyhow::ensure!(out.is_empty(), "Gallery A2UI exhibit errors: {out:?}");

        // The picker and the other six cards are Gallery chrome. Each positive
        // example carries the catalog version required by that case.
        let mut initial_messages: Vec<_> = (0..CASES.len() - 1)
            .map(|index| vec![case_payload::standalone(&surface, index)])
            .collect();
        initial_messages.push(vec![bad_obscured, bad_text]);
        let mut docs = ContentHost::new(apphost_panels::document_scroll("dynamic-a2ui/docs", DOCS))
            .map_err(|error| anyhow::anyhow!("Gallery A2UI documentation: {error:?}"))?;
        docs.set_window_active(false);
        Ok(Self {
            assembly,
            session,
            #[cfg(test)]
            captured_error_json,
            docs,
            showing_docs: false,
            active_case: 0,
            initial_messages,
            editor: editor::Editor::default(),
            latest_updates: Vec::new(),
            message_revision: 0,
            pending_composing: None,
            outbound_log: Vec::new(),
        })
    }

    #[cfg(test)]
    pub(crate) fn outbound_log(&self) -> &[String] {
        &self.outbound_log
    }

    pub(crate) fn message_revision(&self) -> u64 {
        self.message_revision
    }

    pub(crate) fn case_messages(&self) -> (&'static str, &[Value], &[Value]) {
        (
            CASES[self.active_case].0,
            &self.initial_messages[self.active_case],
            &self.latest_updates,
        )
    }

    fn send(&mut self, message: &Value) -> bool {
        let errors = self.assembly.adapter.process_json(
            &mut self.assembly.runtime,
            &self.session,
            &message.to_string(),
        );
        let ok = errors.is_empty();
        self.outbound_log.extend(errors);
        ok
    }

    // Capture only successful model-to-renderer replies, never outgoing user
    // actions, client-only preview resets or the Gallery's own navigation.
    fn apply(&mut self, mut message: Value) -> bool {
        if !self.send(&message) {
            return false;
        }
        // The editor can give its surface a different wire ID. Only the
        // internal, decorated preview uses the Gallery's stable ID.
        if let Some(base) = &self.editor.reply_base {
            let op = if message.get("updateComponents").is_some() {
                "updateComponents"
            } else {
                "updateDataModel"
            };
            message[op]["surfaceId"] = base["createSurface"]["surfaceId"].clone();
        }
        self.latest_updates.push(message);
        self.message_revision += 1;
        true
    }

    fn update_components(&mut self, components: Value) -> bool {
        self.apply(json!({
            "version": A2UI_PROTOCOL_VERSION,
            "updateComponents": { "surfaceId": SURFACE_ID, "components": components }
        }))
    }

    fn update_data(&mut self, path: &str, value: Value) -> bool {
        self.apply(json!({
            "version": A2UI_PROTOCOL_VERSION,
            "updateDataModel": { "surfaceId": SURFACE_ID, "path": path, "value": value }
        }))
    }

    fn open_case(&mut self, index: usize) {
        self.leave_preview();
        if self.send(&json!({
            "version": A2UI_PROTOCOL_VERSION,
            "updateComponents": {"surfaceId": SURFACE_ID,"components":[case_root(index)]}
        })) {
            self.active_case = index;
            self.enter_case();
            self.latest_updates.clear();
            self.message_revision += 1;
        }
    }

    fn complete_task(&mut self, items: &[Value]) {
        let remaining = match items.split_first() {
            Some((_, rest)) => json!(rest),
            None => initial_tasks(),
        };
        if !self.update_data("/items", remaining) {
            return;
        }
        if items.len() > 1 {
            return;
        }
        let empty = items.len() == 1;
        let list = if empty {
            json!(["list_title", "empty_title", "empty_list", "check_next"])
        } else {
            json!(["list_title", "task_list", "status_badge", "check_next"])
        };
        let [button, label] = task_button(empty);
        self.update_components(json!([
            {"id":"list_col", "component":"Column", "children":list}, button, label
        ]));
    }

    fn preview_data(&self, key: &str) -> Option<&DynamicValue> {
        self.assembly
            .runtime
            .surface_data(&self.session, SURFACE_ID)?
            .root()
            .as_object()?
            .get(key)
    }

    pub(crate) fn select_section(&mut self, section: usize) {
        let showing_docs = section == 0;
        if showing_docs == self.showing_docs {
            return;
        }
        // Blur finalizes marked text. Cancel conversion before deactivating the editor.
        if self.is_composing() {
            self.event(&ContentEvent::Preedit {
                text: String::new(),
                selection: 0..0,
                replacement: None,
                clauses: Vec::new(),
            });
        }
        self.set_window_active(false);
        // LocalContainer projects its current activity on the next host visit.
        self.showing_docs = showing_docs;
    }

    pub(crate) fn before_host_visit(&mut self) {
        self.pending_composing = (!self.showing_docs).then(|| {
            self.assembly
                .runtime
                .capture_composing_snapshot(&self.session, SURFACE_ID)
        });
    }

    pub(crate) fn after_host_visit(&mut self) {
        // A queued history command can switch sections before this callback.
        let Some(was_composing) = self.pending_composing.take() else {
            return;
        };
        // Only these three cases derive a preview from a small set of editable values.
        let preview = match self.active_case {
            2 => Some("room"),
            3 => Some("stock"),
            4 => Some("expense"),
            _ => None,
        }
        .and_then(|key| self.preview_data(key).map(|data| (key, data.clone())));
        let frames = self.assembly.adapter.sync_borrowed_host_json(
            &mut self.assembly.runtime,
            &self.session,
            SURFACE_ID,
            &was_composing,
            true,
            Vec::new(),
        );
        if let Some((key, before)) = preview
            && self.preview_data(key) != Some(&before)
        {
            let model = self
                .assembly
                .adapter
                .renderer_data_model_json(&self.assembly.runtime, &self.session);
            if let Some(message) =
                cases::inputs_changed(key, &before, &model["surfaces"][SURFACE_ID][key])
            {
                self.send(&message);
            }
        }
        if !self.showing_docs
            && let Some(id) = self.assembly.runtime.node_component_id(
                &self.session,
                SURFACE_ID,
                &tekes_ui_dynamic::NodeKey::from("case_table"),
            )
            && let Some(index) = case_table::selection(self, id)
            && index != self.active_case
        {
            self.open_case(index);
        }
        self.outbound_log.extend(frames.iter().cloned());
        for frame in &frames {
            let Ok(v) = serde_json::from_str::<Value>(frame) else {
                continue;
            };
            let Some(action) = v.get("action") else {
                continue;
            };
            // Local example handlers only own actions from their own scenario.
            if !matches!(
                (self.active_case, action["name"].as_str()),
                (0, Some("submitTicket"))
                    | (1, Some("expandPlan" | "expandProblem"))
                    | (2, Some("previewRoom"))
                    | (3, Some("calculateStock"))
                    | (4, Some("checkExpense"))
                    | (5, Some("completeTask" | "resetTasks"))
            ) {
                continue;
            }
            self.start_reply();
            self.latest_updates.clear();
            // DateTimeInput keeps incomplete edits local. Do not preview the
            // last valid model date while a different draft is visible.
            if self.active_case == 2
                && let Some(date) = self.assembly.runtime.node_component_id(
                    &self.session,
                    SURFACE_ID,
                    &tekes_ui_dynamic::NodeKey::from("room_date"),
                )
                && let Some(field) = self.text_surface(date)
                && (field.text().is_empty() || action["context"]["date"] != field.text())
            {
                self.update_data("/room/feedback", json!("请先填写有效的预约日期。"));
                continue;
            }
            if let Some(message) = cases::feedback(action) {
                self.apply(message);
                continue;
            }
            if matches!(action["name"].as_str(), Some("completeTask" | "resetTasks")) {
                if let Some(items) = action["context"]["items"].as_array() {
                    self.complete_task(items);
                }
                continue;
            }
            if action["name"].as_str() != Some("submitTicket") {
                continue;
            }
            let summary = action["context"]["summary"].as_str().unwrap_or("");
            let priority = action["context"]["priority"]
                .as_array()
                .and_then(|arr| arr.first())
                .and_then(Value::as_str)
                .unwrap_or("normal");
            let priority = if priority == "high" { "高" } else { "普通" };
            let urgent = action["context"]["urgent"].as_bool().unwrap_or(false);
            let feedback = if urgent {
                format!("已提交工单：{summary}（优先级：{priority}，加急）")
            } else {
                format!("已提交工单：{summary}（优先级：{priority}）")
            };
            self.update_data("/ticket/touched", json!(true));
            self.update_data("/ticket/feedback", json!(feedback));
        }
    }
}

impl std::ops::Deref for AppHostA2ui {
    type Target = ContentHost;

    fn deref(&self) -> &Self::Target {
        if self.showing_docs {
            return &self.docs;
        }
        self.assembly
            .runtime
            .surface_host(&self.session, SURFACE_ID)
            .expect("Gallery A2UI surface mounted")
    }
}

impl std::ops::DerefMut for AppHostA2ui {
    fn deref_mut(&mut self) -> &mut Self::Target {
        if self.showing_docs {
            return &mut self.docs;
        }
        self.assembly
            .runtime
            .surface_host_mut(&self.session, SURFACE_ID)
            .expect("Gallery A2UI surface mounted")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gallery::text::TextEngine;
    use tekes_ui_controls::composition::Button;
    use tekes_ui_dynamic::NodeKey;
    use tekes_ui_scene::{Rect, Scene};
    use tekes_ui_tokens::{Palette, Theme};

    #[test]
    fn gallery_a2ui_mounts_real_form_list_empty_and_error_states() {
        let mut exhibit = AppHostA2ui::new().expect("create Gallery A2UI exhibit");
        assert!(
            exhibit.captured_error_json.contains("VALIDATION_FAILED"),
            "error receipt must come from real adapter rejection: {}",
            exhibit.captured_error_json
        );
        let submit_id = exhibit
            .assembly
            .runtime
            .node_component_id(&exhibit.session, SURFACE_ID, &NodeKey::from("submit_btn"))
            .expect("submit_btn mounted");
        assert!(
            exhibit
                .get(submit_id)
                .unwrap()
                .component::<Button>()
                .unwrap()
                .is_disabled()
        );
        exhibit.open_case(5);
        let badge_id = exhibit
            .assembly
            .runtime
            .node_component_id(&exhibit.session, SURFACE_ID, &NodeKey::from("status_badge"))
            .expect("status_badge mounted");
        assert_eq!(
            exhibit
                .get(badge_id)
                .unwrap()
                .component::<StatusBadgeContent>()
                .unwrap()
                .label(),
            "在线"
        );
        let mut text = TextEngine::new();
        let frame = Rect::new(0.0, 0.0, 740.0, 900.0);
        exhibit
            .render(
                &mut Scene::new(),
                &mut text,
                frame,
                frame,
                Palette::from(Theme::LIGHT),
            )
            .expect("CPU layout/paint");
        let sem = exhibit.semantics();
        assert!(sem.iter().any(|n| n.semantics.name == "#1"));
        assert!(sem.iter().any(|n| n.semantics.name == "#2"));
    }

    #[test]
    fn gallery_a2ui_section_switch_cancels_preedit_before_blur() {
        let mut exhibit = AppHostA2ui::new().unwrap();
        let summary = exhibit
            .assembly
            .runtime
            .node_component_id(
                &exhibit.session,
                SURFACE_ID,
                &NodeKey::from("summary_input"),
            )
            .unwrap();
        let path = tekes_ui_dynamic::AbsolutePath::parse("/ticket/summary").unwrap();
        let assert_model = |story: &AppHostA2ui| {
            let data = story
                .assembly
                .runtime
                .surface_data(&story.session, SURFACE_ID)
                .unwrap();
            assert_eq!(data.get(&path).and_then(DynamicValue::as_str), Some("草稿"));
        };
        let frame = Rect::new(0., 0., 740., 900.);
        exhibit
            .render(
                &mut Scene::new(),
                &mut TextEngine::new(),
                frame,
                frame,
                Theme::LIGHT.into(),
            )
            .unwrap();
        exhibit.before_host_visit();
        assert!(exhibit.focus(Some(summary), true));
        exhibit.event(&ContentEvent::Commit {
            text: "草稿".into(),
            replacement: None,
        });
        exhibit.after_host_visit();
        assert_model(&exhibit);

        exhibit.before_host_visit();
        exhibit.event(&ContentEvent::Preedit {
            text: "候选".into(),
            selection: 2..2,
            replacement: None,
            clauses: vec![],
        });
        exhibit.after_host_visit();
        assert!(exhibit.is_composing());
        assert_model(&exhibit);
        exhibit.before_host_visit();
        exhibit.select_section(1);
        assert!(exhibit.is_composing());
        assert!(exhibit.is_window_active());
        exhibit.select_section(0);
        exhibit.after_host_visit();
        let old = exhibit
            .assembly
            .runtime
            .surface_host(&exhibit.session, SURFACE_ID)
            .unwrap();
        assert!(!old.is_window_active());
        assert!(old.pointer_capture().is_none());
        assert!(old.focused().is_none());
        let input = old.text_surface(summary).unwrap();
        assert!(input.marked().is_none());
        assert_eq!(input.text(), "草稿");
        assert_model(&exhibit);

        exhibit.set_window_active(true);
        exhibit.select_section(1);
        assert!(!exhibit.docs.is_window_active());
        assert!(!exhibit.is_window_active());
        assert_eq!(exhibit.text_surface(summary).unwrap().text(), "草稿");
        assert_model(&exhibit);
    }

    #[test]
    fn gallery_a2ui_renders_all_four_themes_on_cpu() {
        let mut exhibit = AppHostA2ui::new().expect("create Gallery A2UI exhibit");
        let mut text = TextEngine::new();
        let frame = Rect::new(0.0, 0.0, 740.0, 900.0);
        for theme in Theme::ALL {
            exhibit
                .render(
                    &mut Scene::new(),
                    &mut text,
                    frame,
                    frame,
                    Palette::from(theme),
                )
                .unwrap_or_else(|e| panic!("Gallery A2UI render failed for {theme:?}: {e}"));
        }
    }

    #[test]
    fn gallery_a2ui_route_resolves_and_launches_from_apphost_page() {
        let (slug, section) = crate::gallery::apphost_workbench::resolve_route(ROUTE).unwrap();
        assert_eq!(slug, ROUTE);
        assert_eq!(section, 1);
        let (docs_slug, docs_section) =
            crate::gallery::apphost_workbench::resolve_route(&format!("{ROUTE}/docs")).unwrap();
        assert_eq!(docs_slug, ROUTE);
        assert_eq!(docs_section, 0);
    }

    #[test]
    fn gallery_a2ui_borrowed_host_input_enables_submit_and_emits_single_action() {
        use tekes_ui_controls::ControlKey;
        use tekes_ui_controls::composition::ContentEvent;

        let mut exhibit = AppHostA2ui::new().expect("create Gallery A2UI exhibit");
        let mut text = TextEngine::new();
        let frame = Rect::new(0.0, 0.0, 740.0, 900.0);
        exhibit
            .render(
                &mut Scene::new(),
                &mut text,
                frame,
                frame,
                Palette::from(Theme::LIGHT),
            )
            .expect("initial layout");

        let summary_id = exhibit
            .assembly
            .runtime
            .node_component_id(
                &exhibit.session,
                SURFACE_ID,
                &NodeKey::from("summary_input"),
            )
            .expect("summary_input");
        let submit_id = exhibit
            .assembly
            .runtime
            .node_component_id(&exhibit.session, SURFACE_ID, &NodeKey::from("submit_btn"))
            .expect("submit_btn");
        assert!(
            exhibit
                .get(submit_id)
                .unwrap()
                .component::<Button>()
                .unwrap()
                .is_disabled()
        );

        // Simulate AppHost FocusContent::with_host borrow cycle (zero dispatch_event_json).
        exhibit.before_host_visit();
        assert!(exhibit.focus(Some(summary_id), true));
        exhibit.event(&ContentEvent::Commit {
            text: "Gallery 闭环校验".to_owned(),
            replacement: None,
        });
        exhibit.after_host_visit();

        assert!(
            !exhibit
                .get(submit_id)
                .unwrap()
                .component::<Button>()
                .unwrap()
                .is_disabled(),
            "submit_btn must enable after borrowed-host commit"
        );

        exhibit.before_host_visit();
        assert!(exhibit.focus(Some(submit_id), true));
        exhibit.event(&ContentEvent::Key {
            key: ControlKey::Enter,
            down: true,
        });
        exhibit.event(&ContentEvent::Key {
            key: ControlKey::Enter,
            down: false,
        });
        exhibit.after_host_visit();

        assert_eq!(
            exhibit.outbound_log().len(),
            1,
            "{:?}",
            exhibit.outbound_log()
        );
        let parsed: Value = serde_json::from_str(&exhibit.outbound_log()[0]).unwrap();
        assert_eq!(parsed["action"]["name"], "submitTicket");
        assert_eq!(parsed["action"]["context"]["summary"], "Gallery 闭环校验");

        exhibit
            .render(
                &mut Scene::new(),
                &mut text,
                frame,
                frame,
                Palette::from(Theme::LIGHT),
            )
            .expect("post-submit layout");
        assert!(
            exhibit
                .semantics()
                .iter()
                .any(|n| n.semantics.name.contains("已提交工单：Gallery 闭环校验")),
            "visible confirmation feedback missing after submit"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn gallery_a2ui_with_host_preserves_geometry_and_macos_ax_snapshot() {
        use tekes_ui_controls::composition::ContentEvent;
        use tekes_ui_macos_bridge::content_accessibility::ContentAccessibilitySnapshot;
        use tekes_ui_scene::Point;

        let mut exhibit = AppHostA2ui::new().expect("create Gallery A2UI exhibit");
        let mut text = TextEngine::new();
        let frame = Rect::new(0.0, 0.0, 740.0, 900.0);

        exhibit.before_host_visit();
        exhibit.set_window_active(true);
        exhibit
            .render(
                &mut Scene::new(),
                &mut text,
                frame,
                frame,
                Palette::from(Theme::LIGHT),
            )
            .expect("initial render");
        exhibit.after_host_visit();

        assert!(
            exhibit.semantic_scope().has_current_geometry(),
            "geometry must stay current after Gallery render + after_host_visit"
        );
        assert!(exhibit.can_repaint_current());
        assert!(!exhibit.needs_render());
        let stamp1 = exhibit.ax_publication_stamp();

        let snap = ContentAccessibilitySnapshot::from_host(&exhibit)
            .expect("ContentAccessibilitySnapshot::from_host must succeed");
        let labels: Vec<&str> = snap.nodes().iter().map(|n| n.label.as_str()).collect();
        for expected in ["工单摘要", "优先级", "标记为加急处理", "提交工单"] {
            assert!(
                labels.iter().any(|l| l.contains(expected)),
                "missing AX node '{expected}' in {labels:?}"
            );
        }

        // Second read-only visit must keep AX stamp and snapshot valid.
        exhibit.before_host_visit();
        let _ = exhibit.semantics();
        exhibit.after_host_visit();
        assert_eq!(exhibit.ax_publication_stamp(), stamp1);
        assert!(ContentAccessibilitySnapshot::from_host(&exhibit).is_some());

        // Real pointer click focuses summary_input, commit enables submit_btn, pointer click submits.
        let summary_id = exhibit
            .assembly
            .runtime
            .node_component_id(
                &exhibit.session,
                SURFACE_ID,
                &NodeKey::from("summary_input"),
            )
            .unwrap();
        let submit_id = exhibit
            .assembly
            .runtime
            .node_component_id(&exhibit.session, SURFACE_ID, &NodeKey::from("submit_btn"))
            .unwrap();
        let summary_frame = exhibit
            .semantics()
            .into_iter()
            .find(|n| n.id == summary_id)
            .unwrap()
            .frame;
        let summary_pt = Point::new(
            summary_frame.min_x() + summary_frame.size.width * 0.5,
            summary_frame.min_y() + summary_frame.size.height * 0.5,
        );
        assert_eq!(exhibit.pointer_hit_test(summary_pt), Some(summary_id));

        exhibit.before_host_visit();
        exhibit.event(&ContentEvent::PointerDown(summary_pt));
        exhibit.event(&ContentEvent::PointerUp(summary_pt));
        assert_eq!(exhibit.focused(), Some(summary_id));
        exhibit.event(&ContentEvent::Commit {
            text: "AX 点击提报".to_owned(),
            replacement: None,
        });
        exhibit.after_host_visit();

        exhibit.before_host_visit();
        exhibit
            .render(
                &mut Scene::new(),
                &mut text,
                frame,
                frame,
                Palette::from(Theme::LIGHT),
            )
            .expect("post-commit render");
        let submit_frame = exhibit
            .semantics()
            .into_iter()
            .find(|n| n.id == submit_id)
            .unwrap()
            .frame;
        let submit_pt = Point::new(
            submit_frame.min_x() + submit_frame.size.width * 0.5,
            submit_frame.min_y() + submit_frame.size.height * 0.5,
        );
        assert_eq!(exhibit.pointer_hit_test(submit_pt), Some(submit_id));
        exhibit.event(&ContentEvent::PointerDown(submit_pt));
        exhibit.event(&ContentEvent::PointerUp(submit_pt));
        exhibit.after_host_visit();

        assert_eq!(exhibit.outbound_log().len(), 1);
        let parsed: Value = serde_json::from_str(&exhibit.outbound_log()[0]).unwrap();
        assert_eq!(parsed["action"]["name"], "submitTicket");
        assert_eq!(parsed["action"]["context"]["summary"], "AX 点击提报");
    }
}
