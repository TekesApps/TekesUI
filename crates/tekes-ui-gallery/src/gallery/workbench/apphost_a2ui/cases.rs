//! Offline Gallery cases. The host owns the shared surface and switches its root.
use serde_json::{Value, json};
use tekes_ui_a2ui::A2UI_PROTOCOL_VERSION;

use super::SURFACE_ID;

const ON_HAND: u32 = 8;
const UNIT_PRICE: u32 = 32;
const RAIL: u32 = 268;
const HOTEL: u32 = 420;

pub(super) fn initial_data() -> Value {
    json!({
        "problem": "导出月报时，下载到一半就中断。",
        "plan": "",
        "room": {
            "date": "2027-01-08", "slot": ["morning"], "projector": false,
            "feedback": "选择日期、时段和设备，预览预约明细。"
        },
        "stock": {
            "quantity": ["12"],
            "feedback": "选择补货数量，查看到货后的库存和采购金额。"
        },
        "expense": {
            "rail": true, "hotel": true, "receipt": false,
            "feedback": "勾选本次费用，核对金额和凭证。"
        }
    })
}

// updateComponents replaces entire node definitions. Keep both editors bound to
// the same draft paths while the button switches the wide column.
fn note_components(plan_wide: bool) -> [Value; 4] {
    let (label, event) = if plan_wide {
        ("加宽问题描述", "expandProblem")
    } else {
        ("加宽处理方案", "expandPlan")
    };
    [
        json!({
            "id": "problem", "component": "TextField", "label": "问题描述",
            "variant": "longText", "value": {"@path": "/problem"},
            "placeholder": "记录复现步骤", "weight": if plan_wide { 1 } else { 2 }
        }),
        json!({
            "id": "plan", "component": "TextField", "label": "处理方案",
            "variant": "longText", "value": {"@path": "/plan"},
            "placeholder": "填写下一步安排", "weight": if plan_wide { 2 } else { 1 }
        }),
        json!({"id": "expand_label", "component": "Text", "text": label}),
        json!({
            "id": "expand", "component": "Button", "child": "expand_label",
            "@accessibility": {"label": label},
            "action": {"event": {"name": event, "userMessage": label}}
        }),
    ]
}

fn footer(prefix: &str, label: &str, event: &str, context: Value) -> [Value; 4] {
    let button = format!("{prefix}_button");
    let text = format!("{prefix}_label");
    let feedback = format!("{prefix}_feedback");
    [
        json!({
            "id": format!("{prefix}_footer"), "component": "Row", "align": "center",
            "children": [feedback, button]
        }),
        json!({
            "id": feedback, "component": "Text", "weight": 1,
            "text": {"@path": format!("/{prefix}/feedback")}
        }),
        json!({"id": text, "component": "Text", "text": label}),
        json!({
            "id": button, "component": "Button", "child": text, "variant": "primary",
            "action": {"event": {"name": event, "userMessage": label, "context": context}}
        }),
    ]
}

pub(super) fn components() -> Vec<Value> {
    let mut nodes = vec![
        json!({"id": "layout_card", "component": "Card", "child": "layout_body"}),
        json!({
            "id": "layout_body", "component": "Column",
            "children": ["layout_title", "layout_details", "layout_notes", "layout_tools"]
        }),
        json!({"id": "layout_title", "component": "Text", "variant": "h3", "text": "导出报表时下载中断"}),
        json!({
            "id": "layout_details", "component": "Row", "justify": "spaceEvenly",
            "children": ["layout_number", "layout_owner", "layout_due"]
        }),
        json!({"id": "layout_number", "component": "Text", "variant": "caption", "text": "工单 #1842"}),
        json!({"id": "layout_owner", "component": "Text", "variant": "caption", "text": "负责人 林澄"}),
        json!({"id": "layout_due", "component": "Text", "variant": "caption", "text": "今日 17:00 前"}),
        json!({"id": "layout_notes", "component": "Row", "children": ["problem", "plan"]}),
        json!({"id": "layout_tools", "component": "Row", "justify": "end", "children": ["expand"]}),
    ];
    nodes.extend(note_components(false));
    nodes.extend([
        json!({"id": "room_card", "component": "Card", "child": "room_body"}),
        json!({
            "id": "room_body", "component": "Column",
            "children": ["room_title", "room_schedule", "room_projector", "room_footer"]
        }),
        json!({"id": "room_title", "component": "Text", "variant": "h3", "text": "青竹会议室 · 3 层 · 8 人"}),
        json!({
            "id": "room_schedule", "component": "Row", "align": "start",
            "children": ["room_date", "room_slot"]
        }),
        json!({
            "id": "room_date", "component": "DateTimeInput", "label": "预约日期（2027 年 1 月）",
            "enableDate": true, "min": "2027-01-01", "max": "2027-01-31",
            "value": {"@path": "/room/date"}, "weight": 2
        }),
        json!({
            "id": "room_slot", "component": "ChoicePicker", "label": "可预约时段",
            "variant": "mutuallyExclusive", "displayStyle": "chips", "weight": 3,
            "options": [
                {"label": "10:00–11:00", "value": "morning"},
                {"label": "14:00–15:00", "value": "afternoon"}
            ],
            "value": {"@path": "/room/slot"}
        }),
        json!({
            "id": "room_projector", "component": "CheckBox", "label": "借用投影仪",
            "value": {"@path": "/room/projector"}
        }),
    ]);
    nodes.extend(footer(
        "room",
        "预览预约",
        "previewRoom",
        json!({
            "date": {"@path": "/room/date"}, "slot": {"@path": "/room/slot"}, "projector": {"@path": "/room/projector"}
        }),
    ));
    nodes.extend([
        json!({"id": "stock_card", "component": "Card", "child": "stock_body"}),
        json!({
            "id": "stock_body", "component": "Column",
            "children": ["stock_title", "stock_quantity", "stock_footer"]
        }),
        json!({
            "id": "stock_title", "component": "Text", "variant": "h3",
            "text": format!("A4 复印纸 · 现有 {ON_HAND} 包 · 每包 ¥{UNIT_PRICE}")
        }),
        json!({
            "id": "stock_quantity", "component": "ChoicePicker", "label": "补货数量",
            "variant": "mutuallyExclusive", "displayStyle": "checkbox",
            "options": [
                {"label": "12 包", "value": "12"},
                {"label": "24 包", "value": "24"},
                {"label": "48 包", "value": "48"}
            ],
            "value": {"@path": "/stock/quantity"}
        }),
    ]);
    nodes.extend(footer(
        "stock",
        "计算补货",
        "calculateStock",
        json!({
            "quantity": {"@path": "/stock/quantity"}
        }),
    ));
    nodes.extend([
        json!({"id": "expense_card", "component": "Card", "child": "expense_body"}),
        json!({
            "id": "expense_body", "component": "Column",
            "children": ["expense_title", "expense_rail", "expense_hotel", "expense_receipt", "expense_footer"]
        }),
        json!({"id": "expense_title", "component": "Text", "variant": "h3", "text": "杭州出差 · 两天一晚"}),
        json!({
            "id": "expense_rail", "component": "CheckBox", "label": format!("往返高铁票  ¥{RAIL}"),
            "value": {"@path": "/expense/rail"}
        }),
        json!({
            "id": "expense_hotel", "component": "CheckBox", "label": format!("住宿一晚  ¥{HOTEL}"),
            "value": {"@path": "/expense/hotel"}
        }),
        json!({
            "id": "expense_receipt", "component": "CheckBox", "label": "已备齐所选费用的凭证",
            "value": {"@path": "/expense/receipt"}
        }),
    ]);
    nodes.extend(footer(
        "expense",
        "核对报销",
        "checkExpense",
        json!({
            "rail": {"@path": "/expense/rail"}, "hotel": {"@path": "/expense/hotel"},
            "receipt": {"@path": "/expense/receipt"}
        }),
    ));
    nodes
}

fn result(path: &str, message: String) -> Value {
    json!({
        "version": A2UI_PROTOCOL_VERSION,
        "updateDataModel": {"surfaceId": SURFACE_ID, "path": path, "value": message}
    })
}

pub(super) fn feedback(action: &Value) -> Option<Value> {
    let ctx = &action["context"];
    let event = action["name"].as_str()?;
    match event {
        "expandPlan" | "expandProblem" => Some(json!({
            "version": A2UI_PROTOCOL_VERSION,
            "updateComponents": {
                "surfaceId": SURFACE_ID,
                "components": note_components(event == "expandPlan")
            }
        })),
        "previewRoom" => {
            let date = ctx["date"].as_str()?;
            let time = match ctx["slot"].as_array()?.as_slice() {
                [slot] if slot == "morning" => "10:00–11:00",
                [slot] if slot == "afternoon" => "14:00–15:00",
                _ => return Some(result("/room/feedback", "请选择一个预约时段。".into())),
            };
            let equipment = if ctx["projector"].as_bool()? {
                "借用投影仪"
            } else {
                "无需投影仪"
            };
            Some(result(
                "/room/feedback",
                format!("青竹会议室 · {date} {time} · {equipment}"),
            ))
        }
        "calculateStock" => {
            let quantity = match ctx["quantity"].as_array()?.as_slice() {
                [n] if n == "12" => 12,
                [n] if n == "24" => 24,
                [n] if n == "48" => 48,
                _ => return Some(result("/stock/feedback", "请选择一个补货数量。".into())),
            };
            Some(result(
                "/stock/feedback",
                format!(
                    "补 {quantity} 包 · 到货后 {} 包 · 合计 ¥{}",
                    ON_HAND + quantity,
                    UNIT_PRICE * quantity
                ),
            ))
        }
        "checkExpense" => {
            let total = u32::from(ctx["rail"].as_bool()?) * RAIL
                + u32::from(ctx["hotel"].as_bool()?) * HOTEL;
            let message = if total == 0 {
                "请至少选择一项报销费用。".into()
            } else if ctx["receipt"].as_bool()? {
                format!("合计 ¥{total} · 凭证已备齐，可申请报销。")
            } else {
                format!("合计 ¥{total} · 请先备齐所选费用的凭证。")
            };
            Some(result("/expense/feedback", message))
        }
        _ => None,
    }
}

pub(super) fn inputs_changed(
    key: &str,
    before: &tekes_ui_dynamic::DynamicValue,
    after: &Value,
) -> Option<Value> {
    let before = before.as_object()?;
    after.as_object()?;
    let mut value = after.clone();
    value["feedback"] = initial_data()[key]["feedback"].clone();
    if key == "expense"
        && ["rail", "hotel"].iter().any(|&item| {
            before.get(item).and_then(|v| v.as_bool()) == Some(false)
                && after[item].as_bool() == Some(true)
        })
    {
        value["receipt"] = Value::Bool(false);
    }
    if &value == after {
        return None;
    }
    Some(json!({
        "version": A2UI_PROTOCOL_VERSION,
        "updateDataModel": {"surfaceId": SURFACE_ID, "path": format!("/{key}"), "value": value}
    }))
}
