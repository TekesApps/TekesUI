# 按到达时间渐显文本（Text Reveal · #583）

普通文本（`TextContent` / `TextFieldContent::read_only_content`）与富文本（`RichContent`）共用同一套声明式 opt-in API 按到达时间渐显。静态文本默认关闭，不引入逐字队列或全局静态状态表。

## 目标与职责边界

- **时序层（`tekes-ui-motion::typing`）**：复用 `TypingMode::Arrivals` 与集中定义的 `arrival_smoothstep` 曲线，新增 `ArrivalRevealConfig`、`ArrivalSpan`、`ArrivalTimeline` 与 `MAX_ACTIVE_ARRIVAL_SPANS`（`64`）。不持有字符串、排版、定时器或平台时钟。
- **控件层（`tekes-ui-controls`）**：提供 `TextRevealState`（`Default + Clone + Debug + Send + Sync`，内部 `Arc<Mutex<_>>`）与布局无关的 `push_paragraph_revealed` 字形簇 alpha 绘制辅助。不包含会话协议、AgentKit 或产品业务概念。
- **宿主层**：沿用既有 `ControlMotionContext`、`animation_frames_allowed()`、`request_animation_frame()` 与 `ContentHost::repaint_current`（`AppHost` 仅在 `w.set_animating(animate)` 为真时驱动显示链路），完结后自动停帧。

## 集中时序契约

| 模式 | 单簇时长 | 批内错峰（head → tail） | 不透明度区间 | 曲线 |
| --- | --- | --- | --- | --- |
| 常规 | `230ms` | 每簇 `10ms`，整批上限 `85ms` | `0.16 -> 1.00` | `arrival_smoothstep(t) = t²(3 - 2t)` |
| 减弱动态效果（Reduced Motion） | `80ms` | `0ms`（统一柔和淡入，避免扫光） | `0.60 -> 1.00` | `arrival_smoothstep(t) = t²(3 - 2t)` |

- 批内所有新到达文本在首帧（`t = 0`）均立即完成排版并至少以 `initial_opacity` 可见；错峰仅延迟各簇从 `initial_opacity` 开始亮起的起点（5 簇 `40ms`、10 簇与 20 簇及长粘贴均封顶 `85ms`），不形成字符释放队列或长块积压。
- 途中切换至 Reduced Motion 时保留当前最高簇不透明度不回退（取 `max(head_current, 0.60)`），并将总剩余时长收紧到 `reduced_duration - elapsed`（`reduced_stagger_cap = 0ms`）；切回常规不会重播已完成文字。
- `motion_context()` 缺失或 `animation_frames_allowed() == false`（如非活动窗口或静态快照）时，直接收敛至 100% 且不留半透明残影。

## 公共 API

```rust
use tekes_ui_controls::{
    TextRevealState,
    composition::{RichContent, RichDocument, TextContent, TextFieldContent},
};
use tekes_ui_tokens::proposal::TextRole;

// 首次空基线：第一批非空正文也会渐显
let state = TextRevealState::new();
// 历史恢复 / 重新挂载：标记既有显示文本立即 100% 可见（Markdown 传 doc.text()）
let history = TextRevealState::with_baseline(existing_doc.text());
// 或原地重置
history.set_baseline(existing_doc.text());

let rich = RichContent::new("msg", 1, RichDocument::from_markdown(src))?
    .with_text_reveal(state.clone());
let label = TextContent::new("Status").with_text_reveal(state.clone());
let prose = TextFieldContent::read_only_content("Body", "Selectable", TextRole::UiBody)
    .with_text_reveal(state.clone());
```

- `RichContent`、`TextContent`、`TextFieldContent` 均额外提供 `set_text_reveal(&mut self, Option<TextRevealState>)` 与 `text_reveal(&self) -> Option<&TextRevealState>`。
- `TextRevealState::clone()` 共享同一动效状态：调用方既可每批重建 `RichContent::new(...).with_text_reveal(state.clone())`，也可使用 `RichContent::update(...)` 原地更新；两种方式都不会重置已计时批次。最后一批结束时请继续保持绑定，以便最后一批完成收尾。
- `TextContent` 与 `Content::with_label_layout` / `with_single_line_ellipsis` / `with_typography` / `with_semantic_label` 组合时，`Content` 会自动将 `TextRevealState` 透传给 `LabelRenderer`（不重复排版）。

## 行为与性能不变式

1. **立即参与布局、选择、复制和语义**：新文本不进入逐字释放队列，排版、命中、选区、复制与 AX 节点始终看到完整正文。
2. **纯追加与非追加区分**：
   - 同批到达的连续区间在同一时间戳合并为一个 `ArrivalSpan` 并保持整批错峰封顶（`<= 85ms`）；交叠批次各自保留独立计时，不会使前批亮度回退。
   - 非追加截断（`truncate_to`）按比例缩放被裁剪区间的 `stagger`，保证保留簇不回退变暗。
   - 纯空白追加不开启空转动画。
   - 替换、删除、中段修订或纯 Markdown 定界符收拢（如 `from_styled_markdown("Replaced **bold")` → `"Replaced **bold**"`，无新增可见字符）绝不重播；同批若既闭合 Markdown 定界符又追加新可见后缀（如 `"Replaced **bold"` → `"Replaced **bold** next"`），`RichDocument::appended_display_range` 按源码映射仅对真正新增的显示区间（`" next"`）渐显，原有词保持稳态。
   - 历史基线、重挂载 `set_baseline` 与宽度重排（reflow）均不重播。
3. **字形簇与富文本保真**：
   - 仅在绘制阶段按 `cluster_utf16.start`（空簇退回 `utf16_index`）分桶乘以 alpha（单段落活动桶上限 `32`，超出时均匀量化避免大量克隆且保持簇不拆分），不改变 `line.top`、`line.baseline_y`、`glyph.x`、`glyph.y`；完整保护中文、组合字符（如 `e\u{0301}`）、连字（如 `fi`）与多码元彩色 Emoji（如 `👩🏽‍💻`，沿用 `glyph.wgsl` 的 `s * in.color.a` 通道透明度）。
   - `RichRenderer` 分色批次、代码块行号、Diff `+/-` 标记、链接下划线与删除线均同步乘以对应区间 alpha，保留原始 RGB 色值。
   - `TextFieldContent` 启用 `syntax-highlighting` 时，基础着色遍与选区重绘遍均同步保留 alpha。
4. **长文与空转收尾**：
   - 单实例最多保留 `64` 个活动 `ArrivalSpan`；超出时合并时间戳最接近的相邻区间并保留较早起点，避免亮度回退和全文计时器分配。
   - 可见行全部位于首个活动区间之前时直接直通 `host.push_visible`，零克隆。
   - 动画仅在 `paint` 阶段请求帧，`layout_animation_frame_requested` 保持为 `false`，因此 `ContentHost::repaint_current` 期间零 `measure` / `arrange` / `shape_surface`；完结后自动清空活动区间并停止请求帧。

## 可运行示例与回归用例

- Gallery 原生评审入口：`Components / Documents & code / Markdown` → `Playground`（首屏顶部 `流式文本渐显` 面板；直接启动环境变量 `TEKESUI_GALLERY_PAGE=component-markdown/playground`），默认展示主角 `RichContent`（`from_styled_markdown`），含约 5.5s 自然中英文+加粗+代码流式短回答、静态标题与副标题、稳态最小高度防跳动、`重播` / `下一批` 控件及 `Markdown` / `只读正文` / `纯文本` 单视图切换。
- 公共消费示例：`crates/tekes-ui-controls/examples/text_reveal_consumer.rs`（`cargo +1.95.0 --locked --offline run -p tekes-ui-controls --example text_reveal_consumer`）
- 消费端夹具：`examples/composition-consumer/src/text_reveal.rs`
- 时序单元测试：`crates/tekes-ui-motion/tests/typing.rs`
- 控件集成测试：`crates/tekes-ui-controls/tests/text_reveal_contract_583.rs`

## Gold7 三层证据记录（#583 候选阶段）

| ID | 设计契约 | 代码接入 | 实际体验（原生/GPU/AgentKit） | 缺口或说明 |
| --- | --- | --- | --- | --- |
| G1 | 保留前景色，只改变透明度 | 通过，按字形簇合成 | 浅色实测通过 | Gallery 的首行稳定后像素未变，未单独测量深色 RGB |
| G2 | 不适用（不新增表面层级或阴影） | 不适用 | 不适用 | 文本渐显保持现有表面层次 |
| G3 | 不适用（不改变描边、圆角与几何） | 不适用 | 不适用 | 字形坐标与稳态一致 |
| G4 | 常规 230 ms，批内最多相差 85 ms，初始 16%。减少动态效果时 80 ms，初始 60%，同时渐显 | 时序、控件及演示测试通过 | 外接屏 30 Hz 下实测常规模式 | 连续输出区间每秒约 30 次正文变化。减少动态效果仅做自动测试，最终节奏待用户确认 |
| G5 | 保留选区和阅读位置，历史及重排不重播 | 基线、重排、非追加和组合字符回归通过 | 观察到重播时已有段落保持原位 | 本轮未更新已安装的消费端 |
| G6 | 不适用（不涉及缩放平移或分屏边界） | 不适用 | 不适用 | — |
| G7 | 文档、公共 API、演示使用同一组默认值 | Gallery 在可见布局阶段请求下一批，最后一批由正文绘制收尾 | 已在 Markdown Playground 操作重播、下一批和三种文字模式 | 用户确认前仅供预览 |
