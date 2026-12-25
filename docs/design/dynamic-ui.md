# TekesUI 动态 UI 与 A2UI 1.0 架构设计

| 字段 | 内容 |
| --- | --- |
| 文档状态 | 已接入 v1、v2、v3 和可选目录。当前能力边界见 §4.1，分层实测见 §12。未宣告完整官方 Basic Catalog。 |
| 仓库基线 | `4997ba54c3490f9f9eff62648c6a160f3a9000f4`（隔离开发起点，workspace `v0.5.20`） |
| 协议基准 | [A2UI v1.0 Protocol Specification](https://a2ui.org/specification/v1.0-a2ui/)、[Catalogs](https://a2ui.org/concepts/catalogs/)、`catalogs/basic/v1/catalog.json` |
| 官方 Schema | `agent_to_renderer.json`、`renderer_to_agent.json`、`common_types.json`、`catalog_definition.json`、`renderer_capabilities.json`、`agent_capabilities.json`、`renderer_data_model.json`（均取自 `specification/v1_0/json/`） |
| 跟踪总单 | [#570](https://github.com/TekesApps/TekesUI/issues/570) |
| 交付子单 | [#571](https://github.com/TekesApps/TekesUI/issues/571) · [#572](https://github.com/TekesApps/TekesUI/issues/572) · [#573](https://github.com/TekesApps/TekesUI/issues/573) · [#574](https://github.com/TekesApps/TekesUI/issues/574) |
| 体验核对基准 | [Gold7 七项体验基准](gold7.md)（G1–G7）与 [架构与平台边界](../platform-boundary.md) |

> §12 的各批记录反映当时的隔离候选。集成与发布状态以总单 [#570](https://github.com/TekesApps/TekesUI/issues/570) 和对应发布记录为准。

---

## 1. 文档定位、用户决定与设计建议边界

本文定义 TekesUI 的**可选动态 UI 架构**及首个协议适配目标 **A2UI v1.0**。TekesUI 不发明平行外部协议，所有线上传输信封、校验规则、目录结构与错误码均严格以 A2UI v1.0 官方 Schema 为准，**严禁混用 v0.8 / v0.9 废弃格式**（例如 `server_to_client`、`beginRendering`、`surfaceUpdate`、`version: "v0.9"`、`createSurface.theme`、`Text.usageHint`，以及动态绑定对象与组件信封混入上的旧版无 `@` 写法，如用 `{"path": ...}` / `{"call": ...}` 替代 `{"@path": ...}` / `{"@call": ...}`，或用组件级 `checks` / `accessibility` / `catalogId` / `metadata` 替代带 `@` 混入；而 `updateDataModel.path`、`ChildList` 模板对象的 `path` 及校验错误 `error.path` 在 v1.0 Schema 中本身是合法的无 `@` 字符串字段）。

为避免把架构提案误读为已批准约束，下文严格区分**用户已明确决定**、**范围解释与项目既有约束**和**本文设计建议**：

### 1.1 用户已明确决定与范围/项目约束

**用户已明确决定（D1–D3）**

| 编号 | 决定内容 | 约束效力 |
| --- | --- | --- |
| D1 | 首个支持的动态 UI 协议为 **A2UI v1.0** | 硬约束 |
| D2 | 架构须保持协议无关抽象，预留未来支持其他动态 UI 协议的能力 | 硬约束 |
| D3 | 本轮先完成设计文档与 GitHub Issues 建单，**暂不修改代码**（首轮设计建单已完成；随后用户授权实施并进入隔离候选验收） | 硬约束 |

**范围解释与项目既有约束（C1–C2）**

| 编号 | 约束内容 | 性质 |
| --- | --- | --- |
| C1 | **A2UI MCP 扩展、MCP Apps 与其他协议**本阶段暂不实施 | 范围解释 |
| C2 | 设计与验收须遵循 TekesUI 现有设计边界、`AGENTS.md` 与 **Gold7 G1–G7** | 项目既有约束 |

### 1.2 本文设计建议（首期候选已按此落地）

| 编号 | 设计建议 | 备选方案与取舍理由 |
| --- | --- | --- |
| P1 | 新增两个独立可选 crate：`tekes-ui-dynamic`（协议无关运行时）与 `tekes-ui-a2ui`（A2UI v1.0 适配器） | 相比塞进 `tekes-ui-controls` feature，独立 crate 可避免给 `tekes-ui-controls` 的普通运行依赖（`[dependencies]`）引入 `serde_json` 与协议解析/正则依赖（当前 `serde_json` 仅存在于其 `build-dependencies` / `dev-dependencies`），并确保零反向依赖 |
| P2 | `BasicCatalogV1` 按现有源码能力分三期交付；`obscured` 密码输入在安全掩码就绪前**拒绝渲染，绝不明文降级**；**首期（P1/P2）使用独立的精简目录版本 ID 宣告真实能力，仅在完整能力验证通过后才宣告官方 Basic Catalog ID** | 安全语义与诚实协商优先于“表面全覆盖” |
| P3 | 布局间距采用 Gold7 / `Spacing` 统一刻度（`0/2/4/6/8/12/16/24/32/48`）与单一 Inset 所有权，不机械套用 Basic Catalog 指南的叶节点外边距 `8dp` | 避免与 TekesUI 现有容器 `StackContent`/`ScrollContent` 叠加产生双倍留白 |
| P4 | `Icon.name.svgPath` 默认关闭，仅在宿主显式启用安全路径子集策略时开放；`Image` 仅通过宿主 `MediaAssetProvider` 注入 `BitmapImageLease` | 与 `RichDocument` / `ImageContent` “控件零自主 I/O”现有契约一致 |
| P5 | 默认资源配额（见第 10 节）与 Strict 校验模式作为生产默认，Relaxed 仅用于显式兼容调试 | 默认 fail-closed，降低未受控流与旧版字段静默误解析风险 |
| P6 | 通过独立 `examples/a2ui-consumer`（离线模拟流）与 Gallery 独立展品页完成分层验收 | 不强迫 `AppHost` 或基础库耦合动态协议 |

---

## 2. 五层架构与零反向依赖边界

### 2.1 总体分层图

```mermaid
flowchart TD
    Host["1. 宿主 Agent / 传输 / 授权层（TekesUI 外部）<br/>LLM · SSE/WS/HTTP · 会话鉴权 · URL/媒体策略"]
    Adapter["2. 协议适配器层（可选，首个实现）<br/>tekes-ui-a2ui（A2UI v1.0 信封 · 语法归一化：<br/>@index / null 删键 / @metadata / allowedCallers · RPC · URL 策略）"]
    Future["2'. 未来协议适配器（预留）<br/>其他声明式 UI 协议适配器"]
    Runtime["3. 协议无关动态内容运行时（可选）<br/>tekes-ui-dynamic<br/>Surface 生命周期 · 归一化数据模型 · Reconciler · 配额守卫 · IME/草稿保护"]
    Catalog["4. 本地注册组件目录 / 能力层<br/>BasicCatalogV1 + 宿主自定义领域目录<br/>组件映射 · 函数实现 · 归一化权限策略 · 无障碍映射"]
    Controls["5. 现有 tekes-ui-controls / ContentHost<br/>（及 tekes-ui-tokens / scene / text / icons / motion）"]
    AppHost["可选挂接：tekes-ui-app-host<br/>消费方薄包装 ContainerContent → LocalContainer::from_source"]

    Host -->|消息流 / 元数据 / 授权决策| Adapter
    Host -.->|未来| Future
    Adapter -->|DynamicSurfaceMutation| Runtime
    Future -.->|DynamicSurfaceMutation| Runtime
    Runtime -->|动作 / RPC / 错误 / 数据快照| Adapter
    Runtime --> Catalog
    Runtime --> Controls
    Catalog --> Controls
    AppHost -.->|消费方薄包装，无反向依赖| Runtime
```

### 2.2 依赖方向与零侵入证明

| 现有组件 / Crate | 当前基线事实（`v0.5.20`） | 对动态 UI / A2UI 的依赖 |
| --- | --- | --- |
| `tekes-ui-controls` | `default = []`，普通运行依赖（`[dependencies]`）不含 `serde`/`serde_json`（`serde_json` 仅用于 `build-dependencies` / `dev-dependencies`）；`svg-icons` 与 `bitmap-images` 为可选 feature | **零依赖** |
| `tekes-ui-tokens` / `scene` / `text` / `motion` / `icons` / `render` | 基础视觉、绘制、排版、动效、图标与渲染内核 | **零依赖** |
| `tekes-ui-platform-macos` / `macos-bridge` | 原生窗口、输入法与 AX 适配 | **零依赖** |
| `tekes-ui-app-host` | 仅提供 `LocalContainer::from_source(id, impl ContainerContent)` 挂接点 | **零依赖**（消费方薄包装注入） |
| `tekes-ui-dynamic`（建议新增） | 仅依赖 `tekes-ui-controls`、`tekes-ui-tokens`、`tekes-ui-scene`、`tekes-ui-text` | 协议无关，不引入网络/HTTP/LLM |
| `tekes-ui-a2ui`（建议新增） | 依赖 `tekes-ui-dynamic`、`serde`、`serde_json` 及便携正则/格式化依赖 | 仅承担 A2UI v1.0 线协议语义 |

> 即使应用完全不启用动态 UI，`tekes-ui-controls` 与 `AppHost` 的编译体积、依赖图和运行行为均保持零变化。

### 2.3 协议无关核心抽象与未来协议复用机制

**A2UI 专有语法全部收敛在 `#572`（`tekes-ui-a2ui`）**，包括 `@index`、`updateDataModel` 中用 `value: null` 删除键、`@metadata.extensions`、`@catalogId`、`@accessibility`、`allowedCallers` 与 `requiresUserActivation` 等线字段；`tekes-ui-dynamic`（`#571`）**只接收已归一化的协议无关原语**：

- **`ProtocolAdapter` trait**：将协议入站帧解码为统一的 `DynamicSurfaceMutation`（`CreateSurface` / `UpsertNodes` / `ApplyDataOps` / `DeleteSurface` / `InvokeLocalFunction` / `ResolveRemoteCall`），并将运行期事件 `DynamicOutboundEvent`（`UserAction` / `RemoteFunctionCall` / `LocalFunctionResponse` / `RuntimeError`）编码为协议出站帧。
- **`DataOp`（值 `null` 与删除语义分离）**：核心数据存储显式区分 `DataOp::Set { path, value }`（保留显式 `null` 值）与 `DataOp::Delete { path }`（删除目标键）；A2UI 适配器在解析 `updateDataModel` 时自行把 `value: null` 翻译为 `DataOp::Delete`。
- **归一化 `EvalScope` / `DynamicNodeSpec` / `InvocationPolicy`**：
  - `EvalScope` 仅表达根作用域 / 集合项作用域（0-based `item_index` 与相对路径基址），核心不识别 `@index` 语法；
  - `DynamicNodeSpec` 携带稳定外部 `NodeKey`、所属 `CatalogId`、组件类型名、已分类属性/绑定/校验/动作、`AccessibilityOverride` 以及不透明 `opaque_metadata` 袋（不绑定 `@metadata` 结构）；
  - `InvocationPolicy` 以协议无关枚举表达调用域（`LocalOnly | RemoteOnly | LocalOrRemote`）与 `activation_required: bool`，不绑定 A2UI `allowedCallers` 字符串字段。
- **`LocalCatalogRegistry`**：按 `(CatalogId, version)` 注册本地组件构建/更新器与函数实现（附带 `InvocationPolicy`）。
- **宿主能力端口（`HostCapabilityPorts`）**：
  - `ActionSink`：接收已校验的用户动作；
  - `AgentRpcSink`：转发远程函数调用并接收异步响应；
  - `UrlOpenerPolicy`：执行导航 URL 二次授权与外部打开；
  - `MediaAssetProvider`：由宿主异步解析媒体并返回 `BitmapImageLease`（控件绝不自行访问网络或文件系统）。

**扩展边界声明**：**不能假定任何未来协议都能无损适配**。若未来新协议存在与上述归一化模型不匹配的状态机、交互或布局语义，须按 §2.4 四级策略裁剪、拒绝、有损映射并诊断，或在协议层扩展，不强行污染核心 IR。

**无需实现第二个真实协议的可检验方法**：在 `#571` 中内置仅用于测试的简化适配器（如 `TestMinimalAdapter`，采用与 A2UI 完全不同的字段名及显式 `set`/`remove` 操作），在不修改 `tekes-ui-dynamic` 与 `tekes-ui-controls` 的前提下，验证同一套增量建树、值 `null` 与显式删键区分、集合作用域求值及动作回传闭环。

未来若引入其他动态 UI 协议，只需编写新的薄适配器实现 `ProtocolAdapter`，即可复用 Surface 状态机、稳定 `ComponentId` 增量协调器、IME/草稿/焦点/滚动保护、资源配额守卫、Gold7 主题/表面映射与现有组件目录实现。

### 2.4 不可映射功能的四级处理策略

1. **协商期诚实宣告**：未实现或宿主未授权的组件/目录/能力，绝不写入 `supportedCatalogIds`，从源头避免 Agent 下发无法承接的 UI。
2. **安全与语义硬约束拒绝**：涉及安全边界或用户隐私的能力（如 `TextField(variant="obscured")` 缺少掩码输入、`rendererOnly` 被 Agent 越权调用、`agentOnly` 绑定 UI、非法 URL）**拒绝执行/渲染**，并返回规范错误码或脱敏告警。
3. **非安全视觉提示确定性映射并诊断**：如 `Button.variant`、`Row.justify`、部分 `Image.fit` 等在目标平台缺乏 1:1 语义时，按文档固定规则映射到最近似 Gold7 角色并记录结构化诊断。
4. **未知扩展隔离透传**：`metadata.extensions` 中不认识的合法 UAX #31 扩展键按规范忽略而不报错，也不注入组件私有状态。

---

## 3. A2UI 1.0 完整目标与分期支持矩阵

### 3.1 协议信封、元数据与扩展支持矩阵

| 类别 | A2UI v1.0 项 | 官方 Schema | 方向 / 作用 | 分期 | 说明 |
| --- | --- | --- | --- | --- | --- |
| 入站信封 | `createSurface` | `agent_to_renderer.json` | Agent → Renderer | Phase 1 | 含单消息 `components` + `dataModel`（先应用 `dataModel`）；重复活跃 ID → `INTEGRITY_ERROR` |
| 入站信封 | `updateComponents` | `agent_to_renderer.json` | Agent → Renderer | Phase 1 | 扁平邻接表、缺失引用缓冲、`root` 挂载、全量替换含 `@metadata` |
| 入站信封 | `updateDataModel` | `agent_to_renderer.json` | Agent → Renderer | Phase 1 | RFC 6901 JSON Pointer，upsert，`value: null` 删除键，`path` 默认 `/` |
| 入站信封 | `deleteSurface` | `agent_to_renderer.json` | Agent → Renderer | Phase 1 | 未知/已删 ID 幂等 no-op；删除后可复用 `surfaceId` |
| 入站信封 | `callRendererFunction` | `agent_to_renderer.json` | Agent → Renderer | Phase 1 | 必带 `callFunction.catalogId`；无 `surfaceId` 时空 `{}` 上下文；执行 `allowedCallers` 检查 |
| 入站信封 | `agentFunctionResponse` | `agent_to_renderer.json` | Agent → Renderer | Phase 1 | `functionCallId` 关联，`value` 与 `error` 互斥 |
| 出站信封 | `action` | `renderer_to_agent.json` | Renderer → Agent | Phase 1 | 必带 `name`/`surfaceId`/`sourceComponentId`/`timestamp`/`context`；跨目录时附 `catalogId` |
| 出站信封 | `callAgentFunction` | `renderer_to_agent.json` | Renderer → Agent | Phase 1 | `@call` 禁 `@` 前缀；强制填已解析 `catalogId`；响应式可去重缓存，命令式每次新发 |
| 出站信封 | `rendererFunctionResponse` | `renderer_to_agent.json` | Renderer → Agent | Phase 1 | 对应每次 `callRendererFunction`，`void` 成功返回 `"value": null` |
| 出站信封 | `error` | `renderer_to_agent.json` | Renderer → Agent | Phase 1 | 两分支 `oneOf`：校验类（必带 `path`）与通用类（`surfaceId` XOR `functionCallId`） |
| 元数据 | `a2uiRendererCapabilities` | `renderer_capabilities.json` | Renderer → Agent | Phase 1 | `{"1.0": {"supportedCatalogIds": [...], "inlineCatalogs"?: [...]}}` |
| 元数据 | `agent_capabilities` | `agent_capabilities.json` | Agent → Renderer | Phase 1 | `{"1.0": {"supportedCatalogIds"?: [...], "acceptsInlineCatalogs"?: bool}}` |
| 元数据 | `a2uiRendererDataModel` | `renderer_data_model.json` | Renderer → Agent | Phase 1 | `{"version": "1.0", "surfaces": {...}}`，仅 `sendDataModel: true` 且仅发给创建 Agent |
| 扩展容器 | 5 作用域 `metadata.extensions` | `common_types.json` / `catalog_definition.json` | Catalog/Surface/Component/ComponentDef/Action | Phase 1 | UAX #31 校验，`a2ui_` 官方保留，未知键忽略不报错 |
| 传输绑定 | A2UI MCP 扩展、MCP Apps、AG-UI、A2A | 独立规范 | 外部传输协议 | **本阶段不实施** | 按范围解释 C1 明确排除 |

### 3.2 Basic Catalog v1.0（18 组件）完整映射与分期表

官方 Catalog ID：`https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json`

| 分类 | A2UI 组件 | 关键属性与枚举（v1.0 核准） | 映射 TekesUI 控件 | Gold7 契约要点 | 当前源码核对缺口（`v0.5.20`） | 分期 |
| --- | --- | --- | --- | --- | --- | --- |
| 布局 | `Row` | `children`, `justify`, `align`, `weight` | `A2uiStackContent`（基于 `layout_measured_children_with_direction`） | `Spacing::Regular`（8 pt）基础间距、单一 Inset | v1 支持主轴 `start/center/end/spaceBetween` 与单个弹性子项。v2 增加多个正权重和主轴 `spaceAround/spaceEvenly/stretch`。两版均支持容器交叉轴 `start/center/end/stretch`。v3 子项可使用 §4.1 的跨轴扩展 | P1 基础 / P2 完整 flex |
| 布局 | `Column` | `children`, `justify`, `align`, `weight` | `A2uiStackContent`（纵向） | 同上 | 同 `Row` | P1 基础 / P2 完整 flex |
| 布局 | `List` | `children`（数组或模板）, `direction`, `align` | `ListContent` + `ScrollContent`（大列表协同 `VirtualViewport`） | 保持单一滚动条与阅读锚点 | 模板增量回收与虚拟化协同 `#131` | P1 |
| 布局 | `Card` | `child`（单子槽） | `SurfaceContent` / `PanelContent` | G2 四层表面、G3 细边与圆角 | 无阻断缺口 | P1 |
| 布局 | `Tabs` | `tabs: [{title, child}]` | `TabsContent` + `TabItem` | 保持面板挂载与 `subtree_composing` 保护 | 面板动态增删需原地更新防失焦 | P1 |
| 布局 | `Modal` | `trigger`, `content` | `ModalViewportContent` + `DialogContent` | G5 Escape 恢复、模态遮罩 | `AppHost` 跨面板模态隔离存在既有 `#465` | P1（受 `#465` 边界约束） |
| 布局 | `Divider` | `axis`: `horizontal \| vertical` | `SeparatorContent` | G3 1 设备像素发丝线 | 无阻断缺口 | P1 |
| 展示 | `Text` | `text`, `variant`: `body`、`caption` | `TextContent`（`DocH1`/`DocH2`/`DocH3`/`UiBody`/`UiCaption`） / 净化 `RichContent` | G1 温润正文/次级分层、带通对比 | 官方目录仅有正文和说明文字。标题 `h1`、`h2`、`h3` 是 TekesUI 自有目录 v1/v2/v3 的扩展，仅可在协商相应目录后使用 | P1 |
| 展示 | `Image` | `url`, `description`, `fit`: `contain\|cover\|fill\|none\|scaleDown`, `variant`: `icon\|avatar\|smallFeature\|mediumFeature\|largeFeature\|header` | `ImageContent`（`bitmap-images` feature）+ `SessionBoundBitmapStore` | Gold7 占位框、零自主 I/O、按 `(SessionId, surfaceId, SurfaceGeneration, url)` 绑定租约 | 保留既有 `ImageFit` 接口。v3 通过 `ImageObjectFit` 支持五种适配和圆形头像 | P1 基础 / P2 补齐 |
| 展示 | `Icon` | `name`（59 个标准 camelCase 名 / `{svgPath}` / `DataBinding`） | `IconContent`（`svg-icons` feature） | 16/24pt 清晰描边、继承前景 | v3 的 59 名显式映射含 16 个扩展图形。`svgPath` 默认关闭 | P1 映射 / P2 补缺 |
| 展示 | `Video` | `url`, `posterUrl` | 无内建播放器（可选宿主槽） | 媒体 URL 白名单与空态 | 纯 Rust 控件无视频解码/播放能力 | P3（宿主扩展） |
| 展示 | `AudioPlayer` | `url`, `description` | 无内建播放器（可选宿主槽） | 同上（`reference-alignment.json` 标注 `audio` 未实现） | 纯 Rust 控件无音频解码/播放能力 | P3（宿主扩展） |
| 输入 | `Button` | `child`, `variant`: `default\|primary\|borderless`, `action`, `@checks` | `Button`（`Secondary`/`Primary`/`Quiet`） | G3/G4 状态包与动效、拒 `NestedInteractive` | `@checks` 失败自动禁用 | P1 |
| 输入 | `TextField` | `label`, `value`, `placeholder`, `variant`: `shortText\|longText\|number\|obscured`, `@checks` | `TextFieldContent`（`new`/`multiline`）+ `NumberFieldContent` | G5 IME/草稿保护、2pt 焦框语义 | `obscured` 仅在独立安全目录本地掩码输入。普通目录拒绝，不允许明文降级 | P1 三变体 / P2 `obscured` |
| 输入 | `CheckBox` | `label`, `value`, `@checks` | `CheckboxContent` | 16pt 方框、正文标签色不复用 `on-accent` | 无阻断缺口 | P1 |
| 输入 | `ChoicePicker` | `label`, `variant`: `mutuallyExclusive\|multipleSelection`, `options`, `value`（数组）, `displayStyle`: `checkbox\|chips`, `filterable`, `@checks` | `RadioGroupContent` / `CheckboxContent` 列表 + 可选 `SearchFieldContent` | 统一 32pt 表单行、可见分组标签与焦点环 | 已实现 `filterable` 搜索过滤并保留隐藏选项已选值、动态 `options` 刷新与 `@checks` 错误提示；v3 增加自动折行 `chips` | P1 `checkbox` / P2 `chips` |
| 输入 | `Slider` | `label`, `min`, `max`, `value`, `steps`, `@checks` | `SliderContent` | G4/G6 吸附与键盘步进 | 离散 `steps` 对齐浮点边界校验 | P1 |
| 输入 | `DateTimeInput` | `value`（ISO 8601）, `enableDate`, `enableTime`, `min`, `max`, `label`, `@checks` | v3 内联日期时间输入 | 键盘编辑、ISO 值和范围校验 | 未提供弹出日历或时钟 | P2 |

### 3.3 Basic Catalog v1.0（14+1 函数）支持矩阵

| 函数名 | `returnType` | `allowedCallers` | `requiresUserActivation` | 关键契约与安全约束 | 分期 |
| --- | --- | --- | --- | --- | --- |
| `@index` | `number` | 系统内置 | `false` | 仅 Collection Scope 可用，支持可选 `offset`（默认 `0`）；Root Scope 静态报 `VALIDATION_FAILED`、动态 `${@index()}` 报 `EXPRESSION_ERROR`、`callRendererFunction` 报 `EXECUTION_ERROR` | Phase 1 |
| `required` | `validationResult` | `rendererOnly`（默认） | `false` | 拒 `null`/`undefined`/`""`/`[]` | Phase 1 |
| `regex` | `validationResult` | `rendererOnly`（默认） | `false` | 见下方 **A2UI 正则方言与静态 ReDoS 拦截**（不满足即报 `EXPRESSION_ERROR`） | Phase 1 |
| `length` | `validationResult` | `rendererOnly`（默认） | `false` | 字符串字符数 / 数组元素数，校验 `min`/`max`（至少其一） | Phase 1 |
| `numeric` | `validationResult` | `rendererOnly`（默认） | `false` | 数值解析与 `min`/`max` 范围校验 | Phase 1 |
| `email` | `validationResult` | `rendererOnly`（默认） | `false` | 标准邮箱格式校验 | Phase 1 |
| `formatString` | `string` | `rendererOnly`（默认） | `false` | 解析 `${...}`（`\${` 转义）、命名参数、嵌套插值；内部非系统函数沿用外层 `formatString` 目录 | Phase 1 |
| `formatNumber` | `string` | `rendererOnly`（默认） | `false` | 按区域格式化、`decimals`、`grouping`（默认 `true`） | Phase 1 |
| `formatCurrency` | `string` | `rendererOnly`（默认） | `false` | ISO 4217 货币代码 + `decimals`/`grouping` | Phase 1 |
| `formatDate` | `string` | `rendererOnly`（默认） | `false` | Unicode TR35 模式串格式化日期/时间 | Phase 1 |
| `pluralize` | `string` | `rendererOnly`（默认） | `false` | 显式 `zero`/`one`/`two` 优先，否则走 CLDR，保留显式 `""` | Phase 1 |
| `and` / `or` | `boolean` | `rendererOnly`（默认） | `false` | `values` 至少 2 项（`minItems: 2`），参数经 `DynamicBoolean` 强转 | Phase 1 |
| `not` | `boolean` | `rendererOnly`（默认） | `false` | 对 `DynamicBoolean` 执行逻辑非 | Phase 1 |
| `openUrl` | `void` | `rendererOnly`（强制） | `true` | 仅真实用户手势可触发；走导航 URL 白名单策略，失败报脱敏 `URL_BLOCKED`；`callRendererFunction` 远程调用必拒 | Phase 1 |

#### 函数解析和本地化

静态模板在加载时检查权限。模板来自绑定或嵌套函数时，执行阶段使用外层 `formatString` 实际所属的本地目录，先核对目录声明与注册实现双方的权限，按参数签名验证求值结果，再调用宿主函数。未注册的名称报 `UNKNOWN_FUNCTION`，不会搜索其他目录。插值不传递手势权限。宿主自定义目录应将同一份已验证的元数据传给 `register_format_string` 和 `register_catalog_metadata`。独立工具函数 `evaluate_format_string` 仅用于内置 Basic 函数。新增的 `CatalogFunctionAdapter::call_in_catalog` 默认转交既有 `call`，其他协议无需实现 A2UI 语法。

`assemble_basic_core_v1/v2/v3` 取协议配置和运行时配额中的较小表达式深度，模板继续扣减剩余层数。自行组装多目录时须向运行时设置相应配额。协议配置中的非默认 `locale` 优先，默认值 `en-US` 时沿用宿主端口的区域设置。macOS 用 Foundation 的时区、日历和数字货币格式化，单次求值独立实例。日期采用公历，保留 ISO 输入的显式偏移，未指定时区和纪元毫秒使用 UTC。模式参照 [Unicode TR35](https://unicode.org/reports/tr35/tr35-dates.html#Date_Format_Patterns)，支持受限字段组合，偏移绝对值不超过 18 小时，精确到毫秒。非 macOS 的纯 Rust 回退未取得同等区域覆盖的验收证据。

复数分支按显式 `zero/one/two`、[CLDR 基数类别](https://unicode.org/reports/tr35/tr35-numbers.html#Language_Plural_Rules)、`other` 顺序选择，显式空串保留。规则和测试从 [Unicode CLDR 48.0.0 的 plurals.json](https://github.com/unicode-org/cldr-json/blob/48.0.0/cldr-json/cldr-core/supplemental/plurals.json) 生成，重放命令和文件散列见 `scripts/generate-a2ui-plurals.py`，许可随 `crates/tekes-ui-a2ui/LICENSE-UNICODE` 分发。运行时没有网络或文件读取。数值模型使用 f64，不保存原始小数末尾零或紧凑计数法指数。

**A2UI `regex` 方言与 4 条静态 ReDoS 安全规则**：
- 方言：便携 ECMAScript `u` 子集（区分大小写、`.` 不含换行与 U+2028/U+2029、`^`/`$` 仅匹配全文首尾、ASCII `\d`/`\w`/`\b`、搜索语义）。禁止反向引用、lookbehind、嵌套 lookahead、命名分组、`\p{}`/`\P{}`、`\cX`、八进制转义与内联 flags。
- 静态拦截（匹配前执行，违规报 `EXPRESSION_ERROR`）：① 模式长度 > 256 码点；② 上界 > 1 的量词包裹无界量词、可空耗字子式、零宽重复（无界或 > 16 次）或内部回溯放大超过 4,096；③ 分支首字符重叠的选择出现在无界量词内或有界量词累计分支因子 > 4,096；④ 相邻/链式量词在 4,096 码点输入下最坏回溯超过 4,096 次。
- 输入值长度 > 4,096 码点时不匹配，直接返回 `{"valid": false}` 且不报错。

**`DynamicBoolean` 与 `CheckRule` 三条强转规则**：
1. `ValidationResult → boolean`（在 `DynamicBoolean` 求值时提取 `result.valid`）；其他值按规范表强转（`"true"`/`"false"` 大小写不敏感、非零数字为 `true`、`0`/`null`/空串/普通对象数组为 `false`）。
2. `boolean → ValidationResult`（在 `CheckRule.condition` 求值时：`true` → `{"valid": true}`；`false` → `{"valid": false, "message": CheckRule.message, "severity": "error"}`）。
3. `message` 优先级：若 `condition` 是 `FunctionCall` 且声明了 `CheckRule.message`，以 `CheckRule.message` 覆盖；若为 `@path` 绑定，`ValidationResult.message` 优先，`CheckRule.message` 兜底；`severity` 默认 `"error"`。

---

## 4. Catalog ID、多目录混合与能力协商

1. **标识符与版本**：`catalogId` 是唯一字符串标识（推荐与 `$id` 一致并采用 URI 形式，**但不是可下载资源 URI**）。所有 v1.0 目录必须声明 `"protocolVersion": "1.0"`。
2. **会话能力协商与部分能力策略（独立精简目录版本 ID）**：
   - `supportedCatalogIds` 是**目录级**协商而非逐组件/逐变体协商。由于普通目录不含安全输入和宿主播放器，且官方完整能力尚未通过验证，**首期绝不得在 `supportedCatalogIds` 中冒充宣告官方 Basic Catalog ID（`https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json`）**。
   - **首期可执行方案**：为真实支持并验证过的子集分配独立版本化精简目录 ID（建议：`https://tekes.app/a2ui/v1_0/catalogs/basic-core-v1/catalog.json`）；当 Agent 宣告 `acceptsInlineCatalogs: true` 时可配合 `inlineCatalogs` 下发其裁剪 Schema，或由 Agent 预置同 ID Schema。后续每批补齐能力后递增独立版本 ID（如 `basic-core-v2`），不静默改写既有 ID 契约。
   - **第二期布局目录** `https://tekes.app/a2ui/v1_0/catalogs/basic-core-v2/catalog.json` 沿用 15 个组件与 14 个函数。两版均为 TekesUI 自有目录，含标题样式扩展，不能将组件定义直接换成官方目录 ID。宿主通过 `assemble_basic_core_v2` 选择该目录，或将 `build_basic_core_v2_catalog` 和 `basic_core_v2_catalog_definition` 配对注册。仅注册 v1 的宿主仍拒绝 v2。两版共存时，以父容器解析后的目录决定布局规则。
   - **可分配空间** 先扣除固定子项与标准间距，再按正权重比例分给直接子项。模板展开后每个实例使用同一模板权重。未设置权重时，`spaceAround` 在两端各留半份额外间距，`spaceEvenly` 在两端和项间均分额外间距，`stretch` 将余量均摊到各项尺寸。只替换子项定义也会重新计算父容器分配。
   - **跨轴边界** [官方 Basic Catalog](https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json) 的 `align` 定义在容器上。v3 用元数据扩展实现逐子项覆盖，未在 A2UI 1.0 中自行添加 `alignSelf`。
   - **仅当官方 Basic Catalog v1.0 完整能力与对应验收全部通过后**，渲染端才在 `supportedCatalogIds` 中宣告官方 Basic Catalog ID。
   - 渲染端通过传输元数据 `a2uiRendererCapabilities` 发布偏好排序的 `supportedCatalogIds`（及上述满足条件时的 `inlineCatalogs`）；Agent 通过 `agent_capabilities` 声明可生成的 `supportedCatalogIds` 与 `acceptsInlineCatalogs`。
   - `inlineCatalogs` 载入时须通过 `catalog_definition.json` 校验，禁止任何非 `common_types.json#/$defs/...`（随版本固定的 21 个标准定义）的外部 `$ref`，**严禁网络下载外部 Schema**；若 `requiresUserActivation: true` 但 `allowedCallers != "rendererOnly"` 则在加载期直接拒绝。
3. **多目录混合严格解析顺序（严禁隐式回退）**：
   - 第 1 优先级：组件显式 `@catalogId`（或函数调用显式 `catalogId`）。
   - 第 2 优先级：Surface 在 `createSurface` 中声明的默认 `catalogId`。
   - 均缺失时：**立即报错**（组件拒渲染 / 函数报错 `CATALOG_ERROR`），**严禁回退到 `supportedCatalogIds`（即便列表只有一项）**。
   - 同一 Surface 混用的所有目录必须均为 `protocolVersion: "1.0"`。
   - `formatString` 的 `${...}` 内无法写 `catalogId`，其中非系统函数严格沿用外层 `formatString` 所解析到的目录；`@index` 等 `@` 前缀系统函数属于无目录系统函数。
4. **命名、保留字与转义**：
   - 所有组件名、函数名、属性名、`ComponentId` 与扩展键均须满足 UAX #31：`^[\p{XID_Start}_][\p{XID_Continue}]*$`（禁连字符、数字开头、空格）。
   - `"Surface"` 为协议保留根容器名，目录禁止定义同名组件。
   - 动态对象中匹配 `^@([^@]|$)` 的未知单 `@` 键一律报 `INVALID_RESERVED_KEY`；字面量 `@` 键须双写 `@@` 转义。
   - `metadata.extensions` 中 `a2ui_` 前缀由官方保留；TekesUI 第三方扩展使用 `org_tekes_` 前缀。

---

### 4.1 新增目录和宿主能力边界（Refs #570–#574）

A2UI 信封继续使用 `1.0`。已交付的自有目录 ID 固定原有行为，新能力仅按显式注册和协商结果使用。以下是实施约定，实测范围另见 §12。

- `basic-core-v3` 继承 v2 行列分布，增加 `DateTimeInput`、可折行的 `ChoicePicker.displayStyle=chips` 和图片适配。新目录中图片默认 `fill`，支持 `contain`、`cover`、`none`、`scaleDown` 和圆形 `avatar`。v1、v2 的默认值保持不变。普通 Bitmap 消费方继续使用原有入口。
- v3 的 `Row` 和 `Column` 允许每个子项通过 `@metadata.extensions.org_tekes_cross_axis_align` 指定 `start`、`center`、`end` 或 `stretch`，省略时继承父级。该键是 TekesUI 扩展，模板逐实例生效。v1/v2 忽略它。没有给 A2UI 核心消息增加字段。
- v3 图标覆盖 59 个标准名。宿主将 `BASIC_V3_ICON_EXTENSIONS` 追加到窗口的扩展图标集，Gallery 已注册，v1/v2 保留原映射。可选的 `approved-icon-paths-v1` 还须开启 `allow_svg_path`，由宿主通过 `IconPathCatalog::new` 注册预审图形、路径和扩展缓存。协议只允许逐字匹配的路径字面量，默认不接受路径、XML 或网络图形。
- `@accessibility.live` 转为动态节点语义，宿主通过 `ContentHost::semantic_scope().live_region(id)` 查询三种优先级。隐藏、已移除和未声明的节点返回 `Off`。保持原有 `ContentSemantics` 结构体兼容。平台播报和 VoiceOver 验收归 #5。
- `basic-media-v1` 是独立的可选目录。仅当宿主显式提供播放控件工厂时，才允许通过组件级 `@catalogId` 引用 `Video` 或 `AudioPlayer`。静态和动态 URL 均先过媒体策略，再由宿主按会话和 Surface 代次授权。宿主负责播放、授权和销毁，控件层不下载、不解码、不自动播放媒体。
- 普通目录与 Gallery 继续拒绝密码框。只有受信宿主通过 `build_secure_input_catalog` 注入 `SecureSubmitSink` 并注册 `secure-input-v1` 才可创建本地掩码编辑器。初值必须为空串，禁止绑定、动作、检查及同 ID 跨安全域替换。每个字素显示一个圆点。按 Return 同步交付本地宿主，失焦、窗口停用、卸载、取消或提交时清空。禁止复制、剪切、辅助功能写值与预编辑，不支持依赖输入法的组字。普通输入不受这个限制。键盘、文本和辅助输入事件的 Debug 全局脱敏。宿主仍需保护回调、系统剪贴板及事件临时副本，不承诺操作系统级安全键盘或全部内存清零。
- 数据导出要求每个 Surface 对应一个对象。对 `sendDataModel=true` 的当前代次，整根更新为数组或标量时返回 `VALIDATION_FAILED`，原值不动。删根仍用 null。未要求回传的模型可以接受非对象根。宿主若绕过适配器写入不可导出的根，回传时省略该 Surface，不额外发明包装字段。
- Strict 与 Relaxed 都拒绝旧信封和被废弃的组件键。兼容性判断须区分拒绝名单、负例与可执行的正向消息。#572 AC6 于 2026-12-25 经用户确认。不得生成旧消息，也不得把旧字段解释为旧协议指令。旧字段名仅用于拒绝名单和负例。保留 1.0 规定的路径字段以及业务数据中同名的普通属性。
- 新目录和组件须分别验证能力协商、旧目录拒绝、受控更新、可访问语义和失效路径。测试覆盖以实际输入清单为准，单个示例成功不代表宣告完整官方目录。

## 5. Surface 生命周期、增量树协调与响应式数据绑定

### 5.1 Surface 状态机

- **`createSurface` 与会话/代次隔离**：每个宿主/Agent 会话拥有独立 `SessionId`，`surfaceId`、数据模型、在途 RPC 与 `a2uiRendererDataModel` 严格隔离于 `SessionId` 内。每次 `createSurface` 分配单调递增的 `SurfaceGeneration(u64)`，以 `(SessionId, surfaceId, SurfaceGeneration)` 唯一标识一次生命周期；所有出站动作、异步 RPC、媒体加载请求（`ImageLoadRequest`）与挂起补丁均绑定该代次。创建时隐式实例化不可变的 `Surface` 根容器（`child: "root"`）；重复创建活跃 ID 报 `INTEGRITY_ERROR`；若单条 `createSurface` 同时携带 `dataModel` 与 `components`，**必须先应用 `dataModel`，再构建与首次求值 `components`**。`surfaceId` 与默认 `catalogId` 在 Surface 存活期内不可变更。
- **`updateComponents`**：写入扁平邻接表；缺失的子引用与暂未到达的数据允许缓冲并渲染占位（渐进渲染），直到 `id: "root"` 出现才挂载整棵子树。运行期检查 `allowedParents` / `allowedChildren`，违例分别报 `UNALLOWED_PARENT` / `UNALLOWED_CHILD`。**组件定义全量替换**（若新定义省略 `@metadata`，须清除旧 `@metadata`）。
- **`updateDataModel`**：基于 RFC 6901 JSON Pointer（规范化连续斜杠与尾斜杠，空串与 `.` 表示当前作用域）执行 upsert；`path` 省略或为 `/` 时替换整棵数据模型；在 A2UI 适配器（`#572`）中将显式 `"value": null` 翻译为 `DataOp::Delete` 删除目标键，其他值翻译为 `DataOp::Set`。
- **`deleteSurface`**：移除 Surface、取消在途关联 RPC/挂起补丁并释放全部 `ContentHost` 节点；删除不存在或已删 `surfaceId` 为**幂等 no-op**，不得报错；删除后允许复用该 `surfaceId`，但新实例获得更高 `SurfaceGeneration`，**旧代次的迟到 RPC 回执、延迟媒体回调、过时补丁与未消费动作一律丢弃**，绝不污染新 Surface。

### 5.2 稳定 `ComponentId` 增量协调器（Reconciler）

- 为每个 `(SessionId, surfaceId, SurfaceGeneration, external_component_id)` 分配唯一且单调稳定的 `ComponentId(u64)`，绝不因无关数据更新而重建整棵树。
- **模板行身份与无稳定键防护**：仅当存在显式且经校验的稳定行键（例如自定义目录/扩展提供）时，按稳定键复用 `ComponentId` 与编辑态。**当模板无稳定键时（标准 A2UI v1.0 `ChildList` 模板默认情况）**：仅在纯尾部追加或已证实前序项未重排时保留前序行；一旦发生前插、中删、重排或整表替换，**严禁按旧 `index` 将原行的编辑器草稿、选区、焦点或 `PendingExternalPatch` 错配给移动到该位置的新行**，必须为受影响行分配新 `ComponentId` 并重置本地编辑态（若某行正在 IME 组字，则按 §8 保护策略隔离/挂起）。
- **可变容器**（`StackContent`、`ListContent` 等）：复用 `ContentHost::insert`、`remove`、`reparent`、`reorder`，保持未变更兄弟节点的 `mount` 身份、焦点与滚动偏移。
- **固定槽位容器**（`fixed_slots() == true`，如 `PanelContent`、`DialogContent`、`TabsContent`、`ScrollContent`）：禁止调用 `insert`/`remove` 破坏不变式，改用组件公开的受控更新入口原地同步属性与子内容。
- **结构防护**：在提交前校验 `NestedInteractive`（如 `Button` 内嵌可交互控件），拒绝非法组合并上报错误。

### 5.3 作用域与响应式依赖图

- **Root Scope**：`/` 开头的绝对路径解析自 Surface 根数据模型。
- **Collection Scope**：`ChildList` 模板（`{ "componentId": "...", "path": "/items" }`，注意 `path` 是纯字符串而非 `{"@path": ...}`）为每个数组元素创建子作用域；子项内相对路径解析为 `/items/<i>/...`，仍可用绝对路径读取全局数据，并可通过 `@index` 获取 0-based 索引。
- **双向绑定**：输入控件（`TextField`、`CheckBox`、`Slider`、`ChoicePicker`、`DateTimeInput`）在用户修改后**仅即时写入本地数据模型**（若路径不存在则创建），触发订阅该路径的只读控件局部重求值；**不会因每次按键自动触发网络请求**。
- **`sendDataModel` 收敛**：仅当 `createSurface.sendDataModel == true` 且触发出站消息（如 `action`）时，随传输元数据 `a2uiRendererDataModel` 附带当前快照，且**严格仅发给创建该 Surface 的 Agent**。

---

## 6. 交互回传、双向函数 RPC 与 `@checks` 校验

### 6.1 动作采集与回传

- `ContentHost` 开启 `set_action_events(true)`，统一通过 `drain_action_records()` 消费带 `mount` 新鲜度校验的一次性 `ContentActionRecord`，绝不轮询控件状态或重放已卸载节点的过期动作。
- `action.event`：在触发时刻解析 `userMessage` 与 `context` 动态绑定，输出 `action` 信封；若源组件来自非 Surface 默认目录，必附 `catalogId`。
- `action.functionCall`：携带 `user_activated = true` 上下文，先查本地目录实现，无实现则按规则回退 `callAgentFunction`。

### 6.2 双向函数 RPC 调度

- **入站 `callRendererFunction`**：
  - 信封按到达序派发，前面同步状态变更先于 RPC 生效；异步 RPC 不阻塞后续信封。
  - 若指定 `surfaceId` 但不存在，返回 `rendererFunctionResponse.error(INVALID_FUNCTION_CALL)`；若省略 `surfaceId`，在**隔离的空 `{}` 根上下文**求值，严禁读取任何活跃 Surface 数据。
  - 必回 `rendererFunctionResponse`（`returnType: "void"` 成功时返回 `"value": null`）。
- **出站 `callAgentFunction`**：
  - 仅在目录解析成功、非 `@` 系统函数且本地无可执行实现时回退 Agent RPC。
  - 若目录已声明该函数但标为 `agentOnly`，或标为 `requiresUserActivation: true` 而当前非用户激活，**严禁发往 Agent**，直接报 `EXPRESSION_ERROR`。
  - 强制在出站 `callFunction.catalogId` 填入已解析目录 ID，参数先完成 schema 校验与默认值填充。
  - 响应式求值（属性绑定/`@checks`）允许按 `(surfaceId, catalogId, name, args)` 共享在途请求与结果缓存；**命令式 `action` 调用每次必须新发**。
  - 等待响应期间受影响绑定保持 Pending 状态（不清空已有有效值或显示轻占位）。

### 6.3 `@checks` 与表单体验衔接

- 组件 `@checks` 实时计算为 `ValidationResult`；`Button` 任一检查为 `valid: false` 时自动进入禁用态。
- 输入控件结合 TekesUI 现有 `FieldView` 提示与 Gold7“早奖励晚惩罚”原则，避免在用户刚聚焦空表单时立即大面积报红。

---

## 7. 错误恢复与降级策略

### 7.1 官方 14 个错误码速查表

| 错误码 | 触发条件 | 上报通道 | 关键字段约束 | 本地恢复动作 |
| --- | --- | --- | --- | --- |
| `VALIDATION_FAILED` | Schema/结构校验失败、Root Scope 静态 `@index`、`agentOnly` 静态绑定 | `error` | 必带 `surfaceId` + `path` | 拒绝该无效变更，保留先前合法状态 |
| `UNALLOWED_PARENT` | 违反 `allowedParents` | `error` | 必带 `surfaceId` + `path` | 拒挂载该节点，兄弟节点保持运行 |
| `UNALLOWED_CHILD` | 违反 `allowedChildren` | `error` | 必带 `surfaceId` + `path` | 拒挂载该子节点，父容器保持运行 |
| `INTEGRITY_ERROR` | 重复创建活跃 `surfaceId` 或更新未知 Surface | `error` | `surfaceId`（无 `functionCallId`） | 拒绝变更，不破坏现有活跃 Surface |
| `CATALOG_NOT_FOUND` | 消息/Surface 级引用未注册 `catalogId` | `error` | `surfaceId` | 拒创建/更新受影响组件，保留可用界面 |
| `CATALOG_ERROR` | 表达式运行期无法解析目录 | `error` | `surfaceId` | 绑定回退 `null`，其余绑定继续工作 |
| `EXPRESSION_ERROR` | 表达式/正则方言/ReDoS/动态 `requiresUserActivation` 越权/远程函数失败 | `error` | `surfaceId` XOR `functionCallId` | 绑定回退 `null`、`@checks` 回退 `valid: false` |
| `EXECUTION_ERROR` | 本地函数运行期故障或 `callRendererFunction` 参数越深/`@index` 越界 | `rendererFunctionResponse.error` 或 `error` | 对应 `functionCallId` / `surfaceId` | 终止当前动作后续步，保留已执行副作用 |
| `INVALID_FUNCTION_CALL` | `callRendererFunction` 调 `rendererOnly`/未知函数/参数无效/未知目录 | `rendererFunctionResponse.error` 或 `error` | 必带 `functionCallId` | 拒绝执行并保持 Surface 存活 |
| `UNKNOWN_FUNCTION` | Agent 返回不识别函数名 | `agentFunctionResponse.error`（入站） | `functionCallId` | 按绑定/校验/动作三类失败规则隔离 |
| `RECURSION_LIMIT_EXCEEDED` | 结构遍历超 50 层或表达式嵌套超 100 层 | `error` | `surfaceId` | fail-closed 停止递归，隔离受影响求值 |
| `DATA_ERROR` | 非法 JSON Pointer 或数据变更错误 | `error` | `surfaceId` | 拒绝该数据补丁，数据模型原子回滚 |
| `INVALID_ACTION` | 畸形或无法解析的动作派发 | `error` | `surfaceId` | 丢弃无效动作，不发送畸形报文 |
| `INVALID_RESERVED_KEY` | 未知/错置的单 `@` 保留键 | `error` | `surfaceId` | 拒绝对应组件或动态对象 |

### 7.2 Strict / Relaxed 模式与流中断恢复

- **Strict 模式（默认）**：拒绝未知字段、拒绝已移除的 `createSurface.theme`、拒绝非法 `metadata.extensions` 键名。
- **Relaxed 模式（显式 opt-in）**：对前向兼容未知字段和误带 `createSurface.theme` 仅丢弃并记录本地警告，**绝不应用任何硬编码品牌色**；对安全边界（`allowedCallers`、`requiresUserActivation`、URL 白名单、ReDoS、递归上限）仍保持 Strict fail-closed。
- **三类运行期失败隔离**：① 动态绑定失败 → 解析为 `null` + `EXPRESSION_ERROR`，兄弟节点保持挂载；② 校验失败 → `valid: false`（`severity: "error"`）；③ 动作流水线失败 → 中止后续步、保留已生效步、Surface 不崩溃。
- **断线重连**：挂起异步 RPC 超时后按上述失败规则结算；重连后依赖宿主重新下发 `deleteSurface` + `createSurface` 或新基线快照收敛，绝不重放已卸载 `mount` 的过期动作。

---

## 8. 用户草稿、IME 组合输入、焦点、滚动与无障碍保护（Gold7 G5 / G6 / #5）

1. **IME 预编辑硬护栏**：
   - 当焦点文本组件 `ContentHost::is_composing()` 或 `TextSurface::input.marked.is_some()` 时：
     - **严禁**将未提交 preedit 写入 Data Model、`DraftJournal` 或 `sendDataModel` 快照；
     - 若远端 `updateDataModel` 触及该字段，通过 `TextInput::apply_external_value` 检测 `ExternalValueConflict::Composition`，将远端补丁挂入 `PendingExternalPatch`，待 `Unmark`/提交完成后再按 `TextEditBaseline` 重新核对合入；
     - 复用 `TabsContent::subtree_composing` 逻辑，禁止远端切换或关闭正在组字的面板。
2. **草稿、选区与撤销保护**：
   - 表单草稿持久化与提交确认由宿主复用 `DraftJournal` / `DraftRevision` / `DraftSubmission`（`draft.rs`）；过时确认不覆盖新编辑。
   - 远端合法数据同步默认采用 `ExternalSelection::Preserve` 与可配置的 `ExternalUndo`，避免粗暴重置光标和撤销栈。
   - 敏感/掩码字段（`obscured`）强制排除在持久化草稿、日志与非授权快照之外。
3. **焦点连续性与模态栈**：
   - 增量更新与兄弟重排保持 `ContentHost::focused()`、`focus_modality()` 与软焦点环状态；若当前聚焦节点被删除，按确定性规则回退至最近可用邻居或容器锚点，不丢焦点到虚空。
   - `Modal` 复用 `DialogContent`、`show_dialog`/`close_dialog` 与 `Escape` 焦点恢复；注明跨面板隔离现受 `#465` 约束。
4. **滚动锚点保护**：
   - 局部属性/数据更新不重置 `ScrollContent` 滚动偏移；流式列表结合 `ReadingController` 与 `ContentReadingCheckpoint`（及大规模虚拟集合 `#131`），用户向上阅读时追加内容不抢位置，仅在用户显式点击“返回最新”时恢复跟随。
5. **无障碍映射与当前缺口**：
   - `@accessibility.label` / `description` / `hidden` 由适配器归一化后映射到 `ContentSemantics`（显式声明优先于可见文本推导名称）。
   - **区域语义与验收边界**。为兼容现有公开结构体，宿主可通过 `SemanticScope::live_region` 查询 `off`、`polite`、`assertive`。平台播报仍由 #5 跟踪；**VoiceOver 验收已由用户明确延期，恢复须用户另行安排**（不作为 `#574` 当前交付前置）。AX 语义树查询、真实键鼠与实体输入法（物理 IME）分别独立验收，且**拖动/移动窗口时系统 IME 候选窗不跟随属 Apple macOS 系统既有行为，不判为 TekesUI 缺陷**。

---

## 9. 信任边界与安全模型

1. **声明式零脚本边界**：只渲染本地注册目录组件，绝不执行 HTML、CSS、JavaScript 或动态下发代码。
2. **函数权限双层门禁**：
   - 加载期校验目录定义（`requiresUserActivation: true` 必搭配 `allowedCallers: "rendererOnly"`）。
   - 运行期执行 `allowedCallers`（拒 Agent 经 `callRendererFunction` 调用 `rendererOnly` 及其嵌套 `@call`/`${...}`）与 `requiresUserActivation`（仅主动用户手势允许执行），且禁止 `agentOnly` 出现在 UI 绑定、`@checks` 或动作中。
3. **URL 安全双上下文策略（Block, Never Clean Up）**：
   - 校验前**禁止 trim 或清洗**；只要为空、含空白、控制/格式字符或反斜杠立即拦截。
   - **媒体上下文**（`Image.url`、`Video.url`、`Video.posterUrl`、`AudioPlayer.url`）：仅允许 `http:`/`https:`（含 `//` + 非空主机 + 无 userinfo）、`data:`（仅 `image/*`/`audio/*`/`video/*`，**明确拒绝 `image/svg+xml`**）及同源相对路径（拒 `//host`）。拦截后渲染空态并记本地脱敏 `URL_BLOCKED` 告警。
   - **导航上下文**（`openUrl`）：仅允许 `https:`/`http:`（含 `//` + 非空主机 + 无 userinfo）、`mailto:`、`tel:`；默认拒绝对/相对路径与 `//host`。拦截后中止动作并记脱敏 `URL_BLOCKED`，绝不调用系统 URL 处理器。
   - 所有通过静态规则的 URL 仍须经宿主 `UrlOpenerPolicy` / `MediaAssetProvider` 二次授权。
4. **图标 SVG 与位图零自主 I/O**：`Icon.name.svgPath` 默认禁用；`ImageContent` 只消费宿主解码注册后的 `BitmapImageLease`，不在 UI 库发起磁盘或网络访问。
5. **跨 Agent 数据隔离**：`a2uiRendererDataModel` 严格按 `surfaceId` 绑定创建者 Agent，禁止跨会话广播。
6. **视觉防伪装与进程隔离**：禁止通过动态消息或旧版 `theme` 字段篡改宿主品牌色、弱化 `-ic` 高对比或伪造系统 chrome；可选与 `ProcessContainer`（`#48`）组合实现故障隔离，但不是普通本地动态面板的前提条件。

---

## 10. 资源限制与反 DoS 预算（默认建议值）

| 资源维度 | 默认上限 | 对齐来源 | 超限行为 |
| --- | --- | --- | --- |
| 单会话活跃 Surface 数 | `16` | 设计建议 P5 | 拒绝新建并返回 `INTEGRITY_ERROR` |
| 单 Surface 最大组件数 | `1,000` | 设计建议 P5 | 拒绝追加并上报结构化错误 |
| 组件树最大结构遍历深度 | `50` | A2UI v1.0 默认规范 | 停止遍历，报 `RECURSION_LIMIT_EXCEEDED` |
| 表达式最大嵌套深度 | `100` | A2UI v1.0 默认规范 | fail-closed，报 `RECURSION_LIMIT_EXCEEDED` |
| 单条 JSON 信封最大字节 | `1 MiB` | 设计建议 P5 | 拒绝解析并上报信封级 `VALIDATION_FAILED` |
| 单 Surface Data Model 上限 | `2 MiB` / 深度 `32` | 设计建议 P5 | 拒绝补丁，报 `DATA_ERROR` / `RECURSION_LIMIT_EXCEEDED` |
| `ChildList` 单模板最大展开项 | `500`（超量建议虚拟化 `#131`） | 设计建议 P5 | 截断/拒绝超限项并记诊断 |
| `regex` 模式 / 输入 / 回溯预算 | `256` / `4,096` / `4,096` | A2UI v1.0 官方规范 | 模式/回溯报 `EXPRESSION_ERROR`；超长输入返回 `valid: false` |
| 单 Surface 在途异步 RPC 数 / 超时 | `16` / `15s`（宿主可配） | 设计建议 P5 | 超限/超时按绑定或动作失败隔离结算 |
| 位图解码与缓存预算 | 宿主 `MediaAssetProvider` 强制配额 | 现有控件边界 | 拒绝超限纹理并显示空态 |
| 单帧增量更新合批预算 | 按帧合并脏路径与布局重算 | Gold7 / 性能原则 | 合并同帧多次 `updateDataModel`，避免重排风暴 |

---

## 11. 端到端示例流程（已对照 A2UI v1.0 官方 Schema 核准）

> **目标形态说明**：本节全部 16 个 JSON 示例均采用官方 Basic Catalog ID（`https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json`）展示**完整目标形态**。按 §4 部分能力协商策略，**首期（P1/P2）能力未齐全前不得冒充宣告该官方 ID**，应宣告独立版本化的精简目录 ID（如 `https://tekes.app/a2ui/v1_0/catalogs/basic-core-v1/catalog.json`）。

### 流程 A：能力协商 → 单消息 `createSurface` → 增量更新 → `action` → `deleteSurface`

```mermaid
sequenceDiagram
    participant R as TekesUI Renderer
    participant A as Agent
    R->>A: 元数据 a2uiRendererCapabilities (1.0)
    A->>R: createSurface (单消息含 dataModel + components)
    A->>R: updateDataModel (/ticket/priority = "high")
    Note over R: 用户填写摘要、勾选确认并点击 Submit
    R->>A: action (name: submitTicket, 附元数据 a2uiRendererDataModel)
    A->>R: deleteSurface (ticket_form_1)
```

渲染端能力元数据（`renderer_capabilities.json`）：

```json
{
  "1.0": {
    "supportedCatalogIds": [
      "https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json"
    ]
  }
}
```

Agent 能力元数据（`agent_capabilities.json`）：

```json
{
  "1.0": {
    "supportedCatalogIds": [
      "https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json"
    ],
    "acceptsInlineCatalogs": false
  }
}
```

单消息创建工单表单（先应用 `dataModel`，再求值 `components`）：

```json
{
  "version": "1.0",
  "createSurface": {
    "surfaceId": "ticket_form_1",
    "catalogId": "https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json",
    "sendDataModel": true,
    "dataModel": {
      "ticket": {
        "summary": "",
        "priority": ["normal"],
        "urgent": false
      }
    },
    "components": [
      {
        "id": "root",
        "component": "Card",
        "child": "form_col"
      },
      {
        "id": "form_col",
        "component": "Column",
        "children": ["heading_txt", "summary_input", "priority_picker", "urgent_check", "submit_btn"]
      },
      {
        "id": "heading_txt",
        "component": "Text",
        "text": "新建问题工单",
        "variant": "caption"
      },
      {
        "id": "summary_input",
        "component": "TextField",
        "label": "摘要",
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
              "@call": "required",
              "args": { "value": { "@path": "/ticket/summary" } }
            },
            "message": "请填写工单摘要。"
          }
        ]
      },
      {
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
      },
      {
        "id": "urgent_check",
        "component": "CheckBox",
        "label": "标记为加急处理",
        "value": { "@path": "/ticket/urgent" }
      },
      {
        "id": "submit_label",
        "component": "Text",
        "text": "提交工单"
      },
      {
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
      }
    ]
  }
}
```

增量数据更新、动作回传、数据模型快照与删除：

```json
{
  "version": "1.0",
  "updateDataModel": {
    "surfaceId": "ticket_form_1",
    "path": "/ticket/priority",
    "value": ["high"]
  }
}
```

```json
{
  "version": "1.0",
  "action": {
    "name": "submitTicket",
    "surfaceId": "ticket_form_1",
    "sourceComponentId": "submit_btn",
    "timestamp": "2026-12-23T10:15:00Z",
    "userMessage": "提交工单",
    "context": {
      "summary": "滚动锚点异常",
      "priority": ["high"],
      "urgent": true
    }
  }
}
```

```json
{
  "version": "1.0",
  "surfaces": {
    "ticket_form_1": {
      "ticket": {
        "summary": "滚动锚点异常",
        "priority": ["high"],
        "urgent": true
      }
    }
  }
}
```

```json
{
  "version": "1.0",
  "deleteSurface": {
    "surfaceId": "ticket_form_1"
  }
}
```

### 流程 B：双向函数 RPC 与 `rendererOnly` 越权拦截

本流程在已创建的活动 Surface 上独立演示。Basic 的 `formatNumber` 缺省为 `rendererOnly`，即使请求符合 JSON Schema，Agent 也无权直接调用。成功分支改用示例业务目录显式声明 `rendererOrAgent` 的 `formatMetric`，保留越权调用的负例。

```mermaid
sequenceDiagram
    participant R as TekesUI Renderer
    participant A as Agent
    R->>A: callAgentFunction (verifyAsset, 已解析 catalogId)
    A->>R: agentFunctionResponse (value)
    A->>R: callRendererFunction (越权调用 openUrl)
    R->>A: rendererFunctionResponse (error: INVALID_FUNCTION_CALL)
    A->>R: callRendererFunction (合法调用 ops.formatMetric)
    R->>A: rendererFunctionResponse (value: "1,234.50")
```

```json
{
  "version": "1.0",
  "callAgentFunction": {
    "surfaceId": "ticket_form_1",
    "functionCallId": "rpc_verify_01",
    "callFunction": {
      "@call": "verifyAsset",
      "catalogId": "https://example.com/catalogs/ops/v1/catalog.json",
      "args": { "assetId": "AST_42" }
    }
  }
}
```

```json
{
  "version": "1.0",
  "agentFunctionResponse": {
    "functionCallId": "rpc_verify_01",
    "value": { "exists": true, "owner": "desktop" }
  }
}
```

```json
{
  "version": "1.0",
  "callRendererFunction": {
    "functionCallId": "rpc_bad_open_01",
    "callFunction": {
      "@call": "openUrl",
      "catalogId": "https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json",
      "args": { "url": "https://example.com" }
    }
  }
}
```

```json
{
  "version": "1.0",
  "rendererFunctionResponse": {
    "functionCallId": "rpc_bad_open_01",
    "error": {
      "code": "INVALID_FUNCTION_CALL",
      "message": "Function 'openUrl' cannot be called by agent (allowedCallers is rendererOnly and requiresUserActivation is true)."
    }
  }
}
```

```json
{
  "version": "1.0",
  "callRendererFunction": {
    "surfaceId": "ticket_form_1",
    "functionCallId": "rpc_fmt_01",
    "callFunction": {
      "@call": "formatMetric",
      "catalogId": "https://example.com/catalogs/ops/v1/catalog.json",
      "args": { "value": 1234.5, "decimals": 2 }
    }
  }
}
```

```json
{
  "version": "1.0",
  "rendererFunctionResponse": {
    "functionCallId": "rpc_fmt_01",
    "value": "1,234.50"
  }
}
```

### 流程 C：多目录混合、`List` 模板（`${@index(offset: 1)}`）与标准错误回传

```json
{
  "version": "1.0",
  "createSurface": {
    "surfaceId": "ops_board",
    "catalogId": "https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json",
    "dataModel": {
      "header": "待办巡检",
      "items": [
        { "title": "检查主题带通" },
        { "title": "核验焦点显露" }
      ]
    },
    "components": [
      {
        "id": "root",
        "component": "Column",
        "children": ["board_title", "task_list", "status_badge"]
      },
      {
        "id": "board_title",
        "component": "Text",
        "text": { "@path": "/header" }
      },
      {
        "id": "task_list",
        "component": "List",
        "direction": "vertical",
        "children": {
          "componentId": "task_row_tpl",
          "path": "/items"
        }
      },
      {
        "id": "task_row_tpl",
        "component": "Row",
        "children": ["task_idx", "task_title"]
      },
      {
        "id": "task_idx",
        "component": "Text",
        "variant": "caption",
        "text": {
          "@call": "formatString",
          "args": { "value": "#${@index(offset: 1)}" }
        }
      },
      {
        "id": "task_title",
        "component": "Text",
        "text": { "@path": "title" }
      },
      {
        "id": "status_badge",
        "component": "OpsStatusBadge",
        "@catalogId": "https://example.com/catalogs/ops/v1/catalog.json",
        "label": "在线"
      }
    ]
  }
}
```

校验失败错误回传（含 `path`）与完整性错误回传（`surfaceId` 与 `functionCallId` 互斥）：

```json
{
  "version": "1.0",
  "error": {
    "code": "VALIDATION_FAILED",
    "surfaceId": "ops_board",
    "path": "/components/1/text",
    "message": "Expected string, DataBinding, or FunctionCall, got integer."
  }
}
```

```json
{
  "version": "1.0",
  "error": {
    "code": "INTEGRITY_ERROR",
    "surfaceId": "ops_board",
    "message": "Surface 'ops_board' is already active; delete it before recreating."
  }
}
```

---

## 12. 离线与原生分层验收策略

严格遵循仓库分层证据规则，**任何低层测试通过都不得替代高层体验验收**：

| 层级 | 范围与手段 | 可证明什么 | 不能证明什么 |
| --- | --- | --- | --- |
| Layer 1 离线协议与安全 | `cargo +1.95.0 --locked --offline` 单元测试、JSON Schema 负例、14 错误码、ReDoS 与 URL 白名单、UAX #31、配额守卫 | 信封合规、安全拦截、无旧版字段污染 | 控件布局、像素、输入法、读屏 |
| Layer 2 离线运行时与离屏 GPU | `examples/a2ui-consumer`（CPU `ContentHost` 行为回归 + `AppHost` 薄包装验证）+ 四主题 × 1×/2× 离屏渲染图 | 增量 `mount`/焦点/滚动稳定、IME 模拟冲突挂起、带通与 `-ic` 对比度 | 物理 CJK 候选窗、真实 VoiceOver、外接屏观感、120Hz |
| Layer 3 原生窗口实机验收 | macOS 真机窗口：**AX 语义树查询、真实键鼠、实体输入法（物理 IME preedit 期间远端数据到达）各自独立验收**，另含缩放/滚动锚点与 `#12` 整页核验（注：移窗时系统 IME 候选窗不跟随属 Apple 系统行为） | 实际桌面体验与交互保护闭环（**VoiceOver 验收已由用户明确延期，恢复须用户另行安排**） | 跨平台（Windows/Linux）、未执行的 VoiceOver 或性能指标 |

Gold7 三层证据记录（基于隔离候选，基线 `4997ba54`，文档外输入已冻结为 `570-verified-input`；未提交/合并）：

| 维次 | 当前状态 | 依据 |
| --- | --- | --- |
| 设计契约 | 已完成并同步候选限制 | `docs/design/dynamic-ui.md`、`#570` |
| 代码接入 | 隔离候选（未提交/合并） | `crates/tekes-ui-dynamic`、`crates/tekes-ui-a2ui`、`examples/a2ui-consumer`、Gallery `dynamic-a2ui`；独立消费端的 `layout` 与 Gallery 案例表使用 v2，消费端其他场景保留 v1 |
| 实际体验 | 部分留证（其余未测/延期） | 协调方已验 GPU 租约、消费端 56 张常规宽度与 8 张窄窗口离屏图、原生系统 AX 程序化闭环；实体键鼠、物理 IME、真屏像素、显示缩放、原生滚动、性能未测；VoiceOver 由用户延期 |

### 12.1 候选分层验收记录（基线 `4997ba54`，隔离候选未合并）

2026-12-24 在 `4997ba54` 的隔离候选上复验。证据目录为 `issue-570/codex-20261224-1934`。首期使用 `basic-core-v1`，完整 Basic Catalog 和后续阶段的验收条件保持不变。

| 验收范围 | 实测结果 | 证据 |
| --- | --- | --- |
| 协议和运行时回归 | 旧候选的 4 个新用例均失败，修复后通过。写入前检查路径和子树的合计深度，避免后续删除掩盖越界。普通 JSON 函数未指定目录时采用 Surface 默认目录。 | `193709-redgreen` |
| 定向 CPU 与 Clippy | 运行时 18、协议 12、控件 11、消费端 7、Gallery 10，共 58 项通过。四个包的测试目标通过 Clippy 严格检查。 | `194352`、`194410`、`194440` |
| 独立消费者 | 21 项通过，包含多目录下的实际格式化与数据更新。2 份目录、11 条入站、8 份数据模型、5 条出站消息通过官方 Schema 校验。 | `194228` 至 `194250` |
| 离屏 GPU | 宿主图像租约显示 288 个预期色像素，重建后旧代次为 0。四主题、两倍率、六场景共 48 图通过基本边界、焦点变化及倍率检查。Gallery 文档与交互展品另有 16 图，两个入口呈现不同内容。 | `194308-1798112588981459000-lease2`、`194419-1798112659015356000-gallery`、`194441-1798112681748961000-gpu` |
| macOS 系统 AX | 通过程序化事件编辑工单。窗口宽度依次为 600、860、1100 pt 时，摘要和焦点均保留。使用 AXPress 勾选加急并提交，系统 AX 读回成功反馈。 | `194457-1798112697153160000-ax/inspect.log` |
| Gallery 切换 | 文档与交互展品往返保留已提交草稿。控件事件测试确认离开表单时撤销预编辑并释放输入。 | `194352-1798112632462660000-test.log` |

实体键鼠、物理 IME、实屏像素、显示缩放、原生滚动与性能尚未实测。VoiceOver 按原决定延期。组合审计保留基线 32 条过期记录，Gold7 焦点对比度仍有 3 项既有冲突。未执行整仓 CI。

### 12.2 示例与展品运行入口

- 离线示例 `tekes-ui-a2ui-consumer`（`examples/a2ui-consumer`）：
  - 纯 CPU 全流程校验：`--verify-cpu`
  - 离屏 GPU 矩阵：`--render-offscreen <out_dir> --scene all|form|form-focused|form-valid|list|error|image|layout --themes all --scales 1,2`
  - macOS 原生窗口：`--native --scene form --theme light`
  - 布局交互：`--native --scene layout --theme light`。在右栏输入处理方案，点击“加宽处理方案”，再点击“加宽问题描述”。两栏通过 `action` 和 `updateComponents` 在 2∶1 与 1∶2 间切换，输入内容保留。
- Gallery 展品路由：`dynamic-a2ui`（文档页 `dynamic-a2ui/docs`）

### 12.3 第二期行列布局验收（Refs #570、#572、#573、#574）

2026-12-24，隔离基线 `4997ba54`，留档 `issue-570/codex-20261224-1959`。首期记录按原始输入保留。这一批的独立消费端只在 `layout` 场景启用 v2。Gallery 后续接入见 §12.4。

| 范围 | 结果 | 留档前缀 |
| --- | --- | --- |
| 行列与投影 | 首次分布测试首项坐标为 0，预期 30 pt。修正根列按内容高度测量、没有余量可分的问题，原断言与嵌套卡片双宽度测试通过。覆盖静态权重、模板增减、乱序到达、权重撤销及非法更新回滚。 | `200402`、`200521` |
| 定向回归 | 运行时 18、协议 18、原生映射 16、示例 9、Gallery 10，共 71 项通过。四包严格 Clippy 和示例 CPU 回放通过。 | `200521` 至 `200616` |
| 独立验证 | 23 项行为探针通过。640 pt 行内只替换左栏权重，右栏由 474 缩到 158 pt，焦点、挂载实例、草稿保持。3 份目录定义、14 条入站、8 份数据模型、5 条出站通过官方 Schema 校验。原 v1 与业务目录的导出内容不变。 | `200623`、`200644` 至 `200651` |
| 图像与离屏 | 图像租约旧代次仍从 288 个预期像素降至 0。四主题、双倍率下，840 pt 七场景 56 图和 600 pt 新场景 8 图通过非空、边界与倍率检查。上轮 48 张消费端图和 16 张 Gallery 图的文件摘要逐一相同。 | `200537`、`200547`、`200654`、`200706` |
| macOS 程序化交互 | 在原生窗口填写处理方案，依次调整至 600、860、1100 pt，每档通过系统 AXPress 来回切换，读回草稿与两栏尺寸。600 pt 时由 352/176 变为 176/352 再恢复，间距始终为 8 pt。 | `200628` |

没有宣告官方完整目录。逐子项交叉轴覆盖及 #573 其他后续能力仍开放。§12.1 的实体输入、实屏、性能、延期项和两项基线审计限制继续适用。未执行整仓 CI。

### 12.4 Gallery 交互案例表（Refs #574）

打开 Gallery → AppHost → Open Dynamic UI / A2UI 1.0 exhibit，或指定 `TEKESUI_GALLERY_PAGE=dynamic-a2ui/playground`。选择表格行后，详情显示在同一页。初次进入默认显示新建工单，原生表格在用户首次选择后显示行高亮。可以点击表头排序，也可用方向键定位后回车选择。

表格使用 Gallery 本地目录 `ops/v1` 注册的 `GalleryCaseTable`，复用原生 `DataTableContent`。它是 Gallery 演示用的扩展，不向官方 Basic Catalog 添加组件。按稳定行键切换详情，会议室预约使用 `basic-core-v3`，其余可运行案例的独立消息使用 `basic-core-v2`，通过 `updateComponents` 更新根容器子项，数据模型和表格保留。所有案例使用本地示例数据，提交不会写入外部业务系统。

| 案例 | 操作与可见结果 |
| --- | --- |
| 新建工单 | 填写必填摘要后启用提交，回显优先级和加急状态。 |
| 工单处理 | 在 #1842 的处理方案中输入草稿，加宽右栏后切到其他行再回来，草稿和比例保留。 |
| 会议室预约 | 选择明日 14:00–15:00，勾选投影仪，预览青竹会议室预约。 |
| 库存补货 | A4 纸库存 8 包，每包 ¥32。补 24 包后为 32 包，合计 ¥768。 |
| 差旅报销 | 高铁与住宿合计 ¥688。新增报销费用会清除原凭证确认。 |
| 上线清单 | 逐项完成版本与备份检查，进入空态再重置。 |
| 输入校验 | 读取适配器拒绝不支持的密码框和非字符串正文的错误码与属性路径。 |

右侧 Documents 随表格选中行切换，展示模型发给客户端的 A2UI 1.0 JSON。前六项从渲染所用的同一份组件定义和初始数据提取单个案例，保留它需要的目录、组件、模板和绑定，省略 Gallery 表格和其他案例。选择「首次创建」可查看可独立发送的 `createSurface`。业务按钮触发本地模拟后，面板按发送顺序列出最近一次操作中成功应用的 `updateDataModel` 和 `updateComponents`，默认显示最后一条。每条消息单独发送到同一 `surfaceId`。面板不记录完整会话、用户发出的 `action`、本地清理或切换案例的消息。

「输入校验」演示客户端校验传入的 UI 定义。右栏可分别选择两条实际被拒绝的原始消息，核对 `TextField.variant = "obscured"` 和 `Text.text = 42` 的错误路径。用户填写内容的必填校验见「新建工单」。

#### JSON 实时编辑（Refs #574）

Documents 默认使用支持语法高亮的多行代码文本框，保留「只读查看」和「还原示例」。首次创建和最近一次回复都可以直接编辑。输入法预编辑阶段暂不应用。用户提交文本后，客户端先解析原始 JSON，再由独立 A2UI 适配器校验目录、组件、引用和数据。编辑器要求完整可挂载的组件树，仅接受创建消息和同一 Surface 的组件或数据更新。解析错误显示行列，协议校验错误显示路径。出错时保留输入、光标和最近一次成功的画面。

预览沿用当前表格的行选择与排序。创建定义按修改后的初始数据重新渲染。每次模拟业务回复均保留提交时的数据供该组更新回放。原始 Gallery 表单与编辑预览隔离，「还原示例」清除本行 JSON 草稿并回到原始表单。切换案例后，创建草稿只在本窗口保留，上一条回复随案例或操作切换而清除。切换只读查看后，返回编辑会保留源码。全部操作在本地进行，预览不请求外部资源。

**框架边界**。Gallery 只提供语言标记、当前消息、工具栏、案例与预览外框。编辑使用 `TextFieldContent::with_code_language("json")`，保留原生多行编辑器；只读使用 `CodeBlock`、`RichDocument::from_code` 和 `RichContent`。两条路径复用 `tekes-ui-controls` 的可选 `syntax-highlighting` 与主题代码色。Markdown 编辑器也使用同一语法服务。AppHost 容器只负责承载面板。高亮无需模型提供颜色或额外字段，也不对原文插入 Markdown 标记。结构和语义校验由 `tekes-ui-a2ui` 处理，框架控件不解析 A2UI，不依赖 Schema 文件。

编辑增量隔离验收见 `issue-570/codex-20261224-2351`。19 项定向测试（`235850`）和严格 Clippy（`235858`）通过。程序化输入覆盖修改标题、预编辑、语法和类型错误、撤销、修正反例、更新消息、切换与还原。四主题双倍率 16 + 56 图见 `235902`、`235912`。原生实窗和 AX 可写多行框核对见 `235937`。未向用户正在使用的桌面注入按键，物理输入和系统输入法未验。两项既有审计输出与前批完全相同。

右栏增量验收位于 `issue-570/codex-20261224-2341`。16 项定向测试通过，覆盖六份独立创建消息、两份反例、切换选择和清单多条回复按序回放（`234650`）。严格 Clippy 通过（`234832`）。文档和默认页 16 图、七个案例 56 图分别见 `234837`、`234846`。原生窗口首次创建与右栏同屏见 `234917`。本轮未用系统 AX 操作右栏，未接入在线模型。

2026-12-24 隔离验收记录位于 `issue-570/codex-20261224-2233`。12 项定向测试与 Gallery 严格 Clippy 通过（`224214`、`224221`）。四主题双倍率覆盖七个案例，共 56 张图，另有文档与默认展品 16 张（`224248`、`224225`）。原生 macOS 系统 AX 逐行打开七项，验证加宽、预约预览、库存计算、费用变动、清单重置及返回表单（`224234`）。保留报销旧金额测试失败（`224012`）和清单空态按钮辅助名称未变（`224135`）的修复前记录。§12.1 的其余实测边界和基线审计问题保持不变。

---

### 12.5 v3 与可选目录验收（Refs #570–#574）

2026-12-25，隔离起点 `4997ba54`，证据目录 `issue-570/codex-20261225-0716`。三次候选快照保留为 `batch-1` 至 `batch-3`。最后一批仅改独立消费端空态说明字号和本文档，复验受影响项。尚未提交、合并、打包或发布。

| 维度 | 结果 | 原始依据与边界 |
| --- | --- | --- |
| 设计契约与依赖 | 定向通过 | §4.1。离线 metadata 核对 7 个基础包无动态 UI 普通依赖，AppHost 依赖树亦未引入。普通控件不需要 JSON 运行依赖。 |
| 运行时与适配器 | 定向通过 | `cpu3.log` 中运行时 27 项，协议和目录 69 项，独立消费端 9 项。包含简化适配器、作用域、无键行、焦点、模拟组字、过时确认、回滚、迟到 RPC、权限与 URL 脱敏。#572 AC6 的最新验收口径见 §4.1。 |
| 普通控件和平台 | 定向通过 | 位图 4、输入相关 13、桥接 4、平台事件及辅助功能 26、模块语义往返 1 项，见 `control3`、`controls-input3`、`bridge3`、`platform3`、`mod3`。安全字段输入为程序化事件。 |
| Gallery 与消费端 | 定向通过 | Gallery 20 项，四包严格 Clippy，消费端调整后 9 项及严格 Clippy 重验。官方目标 3 流程 16 条记录和实际导出 31 份对象分开校验，包括 7 份目录。见 `target_schema_final.log`、`schema4.log`。该批临时 Schema 校验器对 Unicode 属性正则使用 Node，仓库内复验入口见 §12.9。未接入网络或模型。 |
| 离屏 GPU | 定向通过 | 头像与图标两项独占测试通过，见 `073600`、`073608`。Gallery 文档及首页 16 图、7 案例 56 图，见 `073508`、`073526`。消费端 56 图和窄窗 8 图，见 `073837`、`073623`。检查四主题双倍率尺寸、边缘、焦框差异、典型文字区域、空态和错误态。空列表说明改用正文后仅 8 张错误场景图改变。局部像素检查不证明全页所有文字和焦点合规。 |
| 原生 macOS 系统 AX | 定向通过 | `073545` 编辑 JSON、语法和类型错误保留有效预览、切换高亮与还原。`073636` 和 `073702` 七行逐项操作，预约日期改为 2027-01-13 后正确预览。初次 `073550` 将右栏历史 JSON 的 ¥268 当作左栏结果。按控件角色复核确认左栏清空旧金额、凭证重置，再算为 ¥688。 |
| 审计 | 部分失败 | 纯 Rust 和 Gallery 品牌检查通过。组合审计 32 个历史源摘要过期，Gold7 既有普通明暗焦点上限和浅色增强对比单调性冲突 3 项，输出与此前一致。仅重新审阅并绑定本批涉及的条目，未放宽阈值。 |
| 实体键鼠、物理 IME、实屏像素与缩放、原生滚动、性能 | 未测 | 系统 AX 操作不替代物理输入。移窗时系统候选窗不跟随属 Apple 系统行为。120Hz 验收仍暂停。VoiceOver 已由用户延期，待另行安排。 |

本批不证明完整官方目录的互操作性、多语言 CLDR 和全部日期格式、宿主真实音视频后端、系统级安全输入或跨平台可用性。整仓 CI 留给授权后的集成批次。

---

### 12.6 目录调用和本地化复验（Refs #570–#574）

2026-12-25 的下一批隔离证据位于 `issue-570/codex-20261225-0743`。基于 §12.5 候选，协议仍为 1.0。修改范围为动态函数分派、A2UI 函数、对应依赖和测试。

- `finalcpu.log` 共 119 项，包含运行时 30、协议及组件 80、消费端 9 项。`finalgallery.log` 另有 Gallery 20 项。`lint3.log` 为四包严格 Clippy。三者及 `deps.log` 的源码输入一致。7 个基础包未增加动态运行时普通依赖。
- CLDR 224 个地区标识、40 组规则、12,396 个带操作数的官方样本。另测 19 个实际数值的直接与插值调用，并覆盖多地区货币精度、日期偏移、周历和动态模板。初版生成规则在严格 Clippy 下失败，按完整谓词化简并重新生成，见 `clippy1.log` 和 `lint3.log`。未关闭检查。另保留内联参数测试的初次编译失败 `args1.log`。
- `finaltarget.log` 与 `finalschema.log` 分别记录 16 条官方目标消息和 31 份实际导出。保留 §12.5 的离屏和原生记录，其输入为上一批源码。该批两个 GPU 专项在 CPU 套件中按约定跳过。
- **焦点对比度更正**。§12.5 的 3 项是分支旧脚本对未合成色的报告。沿用 [#565](https://github.com/TekesApps/TekesUI/issues/565) 的合成方法，对本候选的实际 token 与透明度重算，普通浅色 1.989∶1、深色 2.536∶1，均低于 3.2∶1 下限。见 `focus-branch.log`、`focus-composited.log` 与 `audit-inputs.sha256`。这是细边合成估算，未计外圈光晕。按既有决定保留 28% 描边和阈值。组合审计过期仍为既有问题。

---

### 12.7 Gallery 公开接口复验（Refs #570、#574）

本批在 §12.6 的证据目录下另存 `api-candidate`。按既有 Gallery 分类登记实时区域语义 `ContentLiveRegion` 和图片适配 `ImageObjectFit`，后者从属于启用 `bitmap-images` 的 `ImageContent`。同时补齐原有的浮层、渐隐、悬停显示与锚点四个布局类型。重新生成清单和 Rust 绑定测试，保留 45 个组件、5 个模式和 2 个示例。这六个辅助类型均不新增独立展品。

- `capability.log` 记录初始漏登，`api-unit.log` 记录可选图片类型归属列表遗漏。补齐归属后 56 项测试通过，见 `api-unit2.log` 和 `api-checked.log`。默认、图片与 SVG 组合两种配置各通过 3 项公开绑定测试，见 `api-default.log` 和 `api-bitmap.log`。
- Gallery 编译时嵌入清单。更新后重新运行 20 项定向测试、四包严格 Clippy 和 Gallery 调试构建，见 `api-gallery.log`、`api-lint.log` 和 `api-build.log`。纯 Rust 边界和品牌检查通过。
- `api-anchors2.log` 核对 95 条已登记绑定。复核并定位 10 条组件证据和 2 条因本候选插入方法而移动的共享证据。组合审计仍失败，过期文件与基线同为 32 个，其中 4 个也有本候选改动。失效位置由基线的 36 处减到 26 处，无新增失效位置。保留原有过期摘要及原生验收状态，见 `api-composition2.log`。

---

### 12.8 表达式预算与校验反馈（Refs #570–#574）

本批基于 §12.7 冻结的隔离候选，证据目录为 `issue-570/codex-20261225-0802`。此前的原生和离屏结果仍绑定各自原始输入。

- **嵌套调用**。适配器与运行时使用两者中较小的表达式深度上限。静态结构在宿主函数执行前整体检查。嵌套 RPC 在分派时扣除已消耗的层级，动态内插继续使用剩余额度。新建 Surface 时保留有效上限，避免数据更新、输入或回执重新取得完整额度。自定义目录必须遵守传入的剩余预算。宿主函数本身产生的外部副作用不会因后续参数求值失败自动回滚。
- **接入方式**。`A2uiAdapter::process_json` 支持有状态会话和双向消息。`DynamicRuntime::apply_with_adapter` 使用 `ProtocolAdapter::max_expr_depth` 的可选限制。旧适配器默认沿用宿主上限。手动拆开 `decode` 和应用的宿主需显式使用 `apply_mutation_with_expr_limit` 才能同时保留适配器上限。原始反例见 `rpc-red.log` 和 `generic-red.log`，复验见 `rpc-green.log` 和 `generic-green.log`。覆盖默认 100 层、小额度、超限零分派、不同会话及回滚。
- **错误消息优先级**。数据绑定返回的结构化消息优先，规则文字兜底。函数条件使用规则文字覆盖默认提示。共同的 `ValidationOutcome` 保留错误代码和最终提示。实际表单在有效性不变时也刷新文案，并在恢复有效时清空。见 `first.log` 与 `second.log`。
- **既有图补证**。`measured.json` 复核 §12.5 留存的表单焦态和空态错误页，使用原像素摘要比对。16 张图共 88 个隔离文字区域。以重复出现至少 5 × 倍率² 个像素的最深对比颜色对比区域主背景，普通主题最低 4.5428∶1，增强对比最低 7.7871∶1。采样边缘至少留白 3pt。8 对表单焦态与非焦态图在四条直边的差异连续，差异带宽 2–4pt，包含光晕。这是区域峰值和焦态像素变化，无法证明全部字形对比度、实际描边厚度或任意长文本无截断。§12.6 的焦点对比冲突仍保留。
- **独立消费端**。在 600pt 和 840pt 两档宽度核对切换前后的 8pt 栏间距。四主题分别检查空列表无模板行、两条真实拒绝回执对应的错误码和路径、语义节点顺序与可见边界。上述几何检查使用 CPU 文本宿主。
- **输入控件**。数字框、滑杆、复选框、普通选择器显示首个失败提示，切换、恢复或移除规则时保留原控件、编辑和筛选焦点。复选框通过现有委托接口发布原始控件，保留挂载及捕获校验，提示文字不触发勾选。首轮数字框未标无效、首次加提示后复选框不能切换的记录分别在 `native-red.log` 和 `native-green.log`，后者仍有两项失败。修复后表单和选项 17 项、基础复选框 15 项通过，见 `repair4.log` 和 `controls-checkbox1.log`。这些键鼠事件由程序派发。
- **集成复验**。运行时 30、协议和组件 87、独立消费端 10，合计 127 项。Gallery 另 20 项。四包严格 Clippy 及 Gallery 调试构建通过，见 `finalcpu.log`、`finalgallery.log`、`final-lint.log`、`final-build.log` 和 `verified.log`。两个 GPU 专项在 CPU 运行中跳过。旧窗口仍为上一批，未替换。实体输入、实屏、原生滚动和性能边界同 §12.5。
- **离线校验**。7 份 Schema 与上批输入摘要一致，留在本批证据目录的 `schemas/`。三条目标流程 16 条记录、实际导出 31 份对象分别通过，另验错误信封互斥、路径缺失、无效时间戳、元数据类型和 Unicode 标识符正反例。当前离线环境的 JSON Schema 工具未安装可选日期插件，对样本时间戳另用带时区的日期时间格式检查，覆盖不存在的日历日期。见 `finaltarget.log`、`finalschema.log`、`negative.log`。
- **Gallery 清单**。刷新源码摘要，公开分类与 Rust 绑定保持不变，56 项清单测试通过。两组公开绑定各 3 项通过，独立示例 `--verify-cpu` 通过，见 `registry.log`、`registry-opt.log`、`example.log`。组合审计仍为同一组 32 个历史过期文件，95 条登记绑定均与实际代码一致。见 `api-unit.log`、`api-check.log`、`comp.log` 和 `comp-diff.log`。

---

### 12.9 可复现的离线 Schema 校验（Refs #572、#574）

消费端新增 `--export-schema-cases`，将原来外置脚本采集的 31 项校验对象直接从 Rust 回放导出。输出与 §12.8 的 31 份独立记录逐项一致。原有 `--export-official-target` 仍是独立的 16 条目标记录，两组不可相互替代。命令与依赖见[消费端说明](../../examples/a2ui-consumer/README.md)。

[七份官方 Schema](../../examples/a2ui-consumer/fixtures/official-v1/README.md) 与 §12.8 的原始输入逐字节一致。仓库内的 `scripts/check-a2ui-schema.py` 使用本地注册表和现有 Python 依赖，不依赖临时目录、Node 或外部服务。负例覆盖错误标识互斥、缺失路径、无效日历日期、目录定义、模型类型及两处 Unicode 标识符。不同解释器的 Unicode 版本可能不同。未更改 Gallery 或框架运行时。证据留存在 `issue-570/codex-20261225-0816` 的 `upstream.sha256`、`replay.log`、`schema-tests.log` 与 `schema-report.log`。

---

### 12.10 可编辑代码着色和消息边界（Refs #570、#572、#574）

编辑 JSON 时，Gallery 只给原有 `TextFieldContent` 设置 `with_code_language("json")`，继续使用同一段落、选区、光标、撤销和预编辑状态。开启 `syntax-highlighting` 时，框架的 Markdown 代码块、只读代码文档和可编辑代码使用同一套语法解析与主题色。JSON 键、字符串和数字或布尔字面量分别使用 `c-code-keyword`、`c-code-string`、`c-code-number`。关闭功能或语言不受支持时仍可编辑纯文本。内容变化后重新解析全文，大文件的键入延迟尚未量测。

`tekes-ui-a2ui::decode_envelope_json` 统一检查消息字节上限、JSON 语法和任意层级的重复字段。Strict 与 Relaxed 均在构造普通对象前按转义还原后的键检查，错误不回显原始键值。重复键按字符列定位，语法错误沿用 serde_json 的字节列。此步骤不代替协议适配器对目录、属性和行为的检查。模型只需发送原始 A2UI 消息。离线 Schema 复验沿用 §12.9。

Gallery 只在原始创建和同一 Surface 的更新全部通过后，才为表格和外框组装私有预览。第二次组装按包装后实际最长字节数、四个附加节点和一层容器补足展示空间。原始消息沿用 1 MiB、1,000 个节点和 50 层限制。新增测试覆盖三个临界值和分别超出一个单位时的拒绝。

本批证据在 `issue-570/codex-20261225-0856`，候选源自 `4997ba54`。未合并或发布。

| 范围 | 观察结果 |
| --- | --- |
| 框架和协议 | `cpu.log` 运行时 30 项、协议与组件 89 项、独立消费端 11 项。代码着色及文本编辑启用和关闭高亮分别通过 17 和 14 项，另跑富文本 15 项，筛选集合有重叠。见 `control-ink.log`、`control-plain.log`、`rich.log`。8 个基础包无动态 UI 的普通依赖路径，见 `checked-deps.log`。 |
| Gallery 和复验工具 | `gallery-tests3.log` 22 项、`lint3.log` 四包严格 Clippy、`replay.log` 16 条目标记录和 31 份实导数据、`schema-tests.log` 4 组负例通过。能力清单 56 项和两组公开绑定各 3 项通过。外框修复后清单中两个文件摘要发生变化，`gencheck2.log` 记录过期，重新生成后 `gencheck3.log` 通过。 |
| 编辑颜色 | 四主题各 1× 和 2×，对照前批等宽单色图，取编辑区 createSurface 和 catalogId 地址的重复峰值像素。键名与字符串在 8 张图中均为不同颜色，普通主题样本最低 5.695，增强主题样本最低 10.027。见 `prior.json` 和 `ink.json`。不能据此推断所有文本区域均合格。 |
| 离屏 GPU | Gallery 文档与默认页 16 图、七案例 56 图，独立消费端 56 图及 8 张窄窗图，共 136 图。头像及图标专项另行通过。16 张消费端图复核 88 处文字边距和重复峰值对比度，普通最低 4.5428、增强最低 7.7871，焦态四条直边变化连续。见 `native-results.log`、`measured.json`。 |
| macOS 原生 AX | `090538` 编辑标题，确认语法、类型及重复字段三类错误均保留有效预览，切换只读后返回编辑、还原示例。成功编辑和还原均检查原文。顺序复验七个案例，见 `090543`。重新打开经核验的同一程序，`090633` 确认 7 行和可写 AXTextArea。 |
| 证据边界 | `verified.log` 对照 1,047 个最终输入，Gallery 的最终定向测试、严格 Clippy、离屏与交互程序一致。先前控件和协议测试的差异仅在 Gallery 外框与能力清单摘要，详见该日志。`stale.log` 与原基线同为 32 份过期摘要，95 处绑定无新增失效锚点，组合审计仍未过。#565 两项普通焦点对比偏低按原决定保留，未改变阈值。 |
| 未测与延期 | 实体键鼠、物理输入法、系统滚动、实屏像素及缩放、性能未测。系统候选窗移窗时不跟随按 Apple 行为记录。VoiceOver 由用户延期。未重启 120Hz 验收，未跑整仓 CI。 |

### 12.11 代次隔离、元数据与流式阅读复核（Refs #570–#574）

**动作和回执的所属实例**。使用 `A2uiAdapter::process_json` 首次成功跟踪 Surface 后，编码前必须找到仍存活的会话、Surface 和代次。即使最后一个 Surface 已删除，也不会自动放弃这一检查。来自旧实例的动作、函数调用和关联实例的失败结果都会被拒绝。没有关联实例的合法响应保持原有路径。采用独立 `decode` / `apply_with_adapter` 的宿主需使用单独的适配器，由宿主管理实例身份。不得用无状态实例重新编码被拒绝的事件。

**扩展数据的边界**。只在目录和组件定义两个明确位置跳过 `metadata.extensions` 内部的数据引用。Schema 里名为 metadata 的普通属性继续受外部引用限制。拒绝非法扩展名时，错误路径按 JSON Pointer 转义。组件的 `opaque_metadata` 使用协议无关的 `MetadataValue`，为非负整数、负整数、浮点数分别保留 u64、i64、f64。该改动仅适用于尚未发布的动态 UI 接口。表达式和普通数据模型仍用 `DynamicValue`，不承诺对超出其精度范围的数值进行无损算术。

**阅读历史与返回最新**。独立消费端的 480 × 220 pt 示例将编辑器下方剩余高度分配给滚动区。进入 History 后从 40 行追加到 50 行，日志条目 13 的挂载、屏幕位置和 388 pt 阅读偏移保持不变。显式调用 `follow_latest()` 后到达 1,250 pt，再从 50 行追加至 60 行，不发第二次滚动指令，自动跟随到 1,530 pt。两次均验证 FollowingLatest 检查点和完整尾行可见。原来的手动滚到底仅验证偏移；加强断言后曾发现滚动区被上方编辑器挤出视口。保留失败 `follow.log` 和复验 `follow2.log`、`verify-cpu.json`。

2026-12-25 隔离证据在 `issue-570/codex-20261225-0909`。以 0856 原始编码方法重放时，删除最后一个 Surface 后仍能生成旧动作，见 `stale-red.log`。修复后两个延迟编码、四个元数据和五个子项对齐测试均通过，见 `changed.log`。最终运行时 30 项、协议和组件 95 项、消费端 11 项，另有 Gallery 22 项及四包严格 Clippy 通过。31 份导出和 16 条目标记录与前版一致且通过离线 Schema 校验。核对 10 个基础包无普通动态 UI 依赖路径。详见 `allcpu.log`、`gallery-tests.log`、`lint.log`、`replay.log`、`checked-deps.log` 和 `verified.log`。

本批收敛组合审计。28 个此前过期的源文件与 #565 已审文件逐字节一致。另 4 个在已审版本上复核事件诊断脱敏、委托复选框、敏感输入和 live 区域查询。重核 3 个组件及 23 个共享入口的行号和所有者，没有改变组件分类或原生状态。组合审计 45 项、脚本回归 8 项及清单校验通过，见 `matrix-review.json`、`matrix-final.log`、`matrix-unit.log`、`gencheck.log`。#565 焦点对比冲突仍保留。§12.10 的原生和 GPU 记录只对应 0856 程序，本批未重测原生、GPU、实体输入或性能。

### 12.12 原生窗口缩放、辅助功能与组字冲突（Refs #570–#574）

隔离候选基线 `4997ba54`。2026-12-25 的自动验收记录保存在 `issue-570/codex-20261225-0932`。下表按验证方式区分结果。此前失败的窗口、截图与诊断日志保存在同级 `codex-20261225-0918`。

**缩放后辅助功能树消失。** 独立消费端的双栏布局中，输入草稿、切换栏宽再调整窗口大小，画面完整，但 macOS 查不到两个文本框和按钮。原失败截图见 `0918/092510-1798161910724789000-ax/failed.png`（目录简写）。诊断构建的 `trace2` 记录发布后的几何失效，`trace3` 定位到未显示的提示被取消。该事件不改变内容、焦点和画面，也不触发重绘。控件库的被动事件快照现在只记录已经显示的提示，继续使待提交的滚动定位计划过期。已显示提示的消失仍触发重绘。独立回归测试在旧逻辑失败，修复后通过，见 `repair/red.log` 和 `repair/green.log`。诊断插桩未进入候选。

| 验收层及入口 | 结果 | 范围与证据 |
| --- | --- | --- |
| 1 · 协议与离线 Schema | 通过 | 协议与组件 95 项。三条目标流程 16 条消息与 31 份生成样本离线复验，另测 4 组负例，见 `cpu2.log`、`replay.log`、`schema-tests.log`。 |
| 2 · CPU 与程序化输入 | 通过 | 运行时 30 项集成和 1 项深度回归、独立消费端 14 项、Gallery 22 项、控件库 650 项、AppHost 两项。开启语法高亮后另测 32 项，含重叠，见 `control-ink.log`。覆盖组字期间重建同名 Surface 后丢弃旧补丁、取消和上屏，以及 §12.11 的阅读锚点。见 `lifecycle2.log`、`depth.log`、`example2.log`、`gallery-tests.log`、`controls.log`、`apphost.log`。 |
| 2 · 依赖与登记 | 通过 | 10 个基础包默认依赖未引入动态 UI 运行时、协议或消费端。四包严格 Clippy、45 个组件的组合审计、8 项审计脚本和 56 项能力清单测试通过。见 `checked-deps.log`、`lint.log`、`matrix-final.log`、`matrix-tests.log`、`inventory-tests.log`。 |
| 2 · 离屏 GPU | 通过 | 四主题各 1×、2×。消费端 64 张、Gallery 72 张与 §12.10 逐图相同，见 `comparison.log`。88 处消费端文字、焦点边界及编辑区取色见 `measured.json` 和 `ink.json`。另有头像和图标测试。 |
| 2 · Gold7 普通焦点对比 | 未通过 | #565 的合成表面口径下，浅色 1.989、深色 2.536，均低于下限 3.2。见前批 `gold7-composited.log`。按原决定保留视觉与阈值。 |
| 3 · macOS AX 查询与操作 | 通过 | Gallery 切换七个案例，修改 JSON 更新预览，语法错误、类型错误和重复键保留最后一次有效结果，切换只读并还原。消费端按两种顺序在 600、860、1100 pt 窗宽切换栏宽，两轮各 11 个检查点均保留两个文本框和按钮，编辑后草稿不丢。双栏间距为 8 pt。 |
| 3 · 原生窗口图像 | 有限通过 | 在外接屏 U2790B 上检查本次验收进程的 WindowServer 2× 窗口截图。未测物理屏幕读数、跨屏倍率切换和原生滚动锚点。 |
| 3 · 实体键鼠与系统输入法 | 用户另行安排 | 只核验独立入口 `--native-ime` 启动和 AX 设置焦点。使用者需先点击摘要框。详见 `examples/a2ui-consumer/README.md`。移窗时系统候选窗口不跟随按 Apple 系统行为记录。 |
| 3 · VoiceOver 与性能 | 延期或未测 | VoiceOver 由用户另行安排。未测实机性能，未重启 120 Hz 验收。 |

原生证据见 `final-external/native-summary.log` 和 `verified-external.log`。核对 1,050 个输入和各自的程序摘要。外接屏复测记录为 `094336` 和 `094347` 两种布局顺序、`094506` 编辑、`094515` 七案例、`094533` 设置焦点。外接屏和内置屏共享前台焦点。另有中断记录，`trace5` 显示窗口失焦时按既有约定撤回 AX 发布，与早先的隐藏提示取消导致几何过期分开记录。最终验证仅计入前台查询完整的轮次，未通过更改失焦行为或关闭几何检查来放宽验收。

### 12.13 分项验收与共享视觉依赖（Refs #570–#574）

> 以下保留当时使用旧实线规则的测量与结论。当前 F1 细边按 §12.14 验收。

2026-12-25 按用户决定，保留共享焦点外观和原有门槛。普通主题的焦点对比度仍未通过，由 [#565](https://github.com/TekesApps/TekesUI/issues/565) 跟踪。A2UI 其他项目独立验收。实体键鼠、系统中文输入法和 VoiceOver 由用户另行安排。本节是隔离候选的验收结论，不代表合并、发布或通过完整 Gold7。

下列证据位于 §12.12 同一批次。复核时只增加了简化协议的测试断言和说明文档。运行时整包离线测试及严格 Clippy 重新执行，见 `audit/runtime/runtime.log`、`audit/runtime/strict.log`。其余程序源码、配置、依赖和资源与 §12.12 的受测输入一致，沿用原证据。

| 子单与条件 | 可复核的行为与证据 |
| --- | --- |
| #571 AC1–2 | `checked-deps.log` 核对 10 个基础包，controls 的 serde_json 只在构建与开发依赖。简化适配器把两行 1、2 前插成 1、2、3，按稳定键保留原两行身份和旁侧按钮挂载。另验显式 null、删键和按钮动作。见 `protocol_swappability_with_minimal_test_adapter`。 |
| #571 AC3–6 | 运行时集成测试分别覆盖旧 RPC、旧组字补丁、已出队动作、无键行移位、草稿确认与撤销。另见 `image_v3.rs` 的旧图片晚到回归和 `av.log`。在同名 Surface 重建后，旧代次缓存写入不会让新 Surface 显示旧图片。 |
| #571 AC7–8 | 固定槽位、嵌套交互、节点、树深、求值、数据及模板额度均有离线回归。运行时共 31 项通过，含超深写入后立即删除的反例。 |
| #572 AC1–3 | `a2ui_v1_integration.rs` 核对六进四出、三种元数据、初始化和删除顺序、目录协商、14 个错误码触发与信封字段。`metadata_extensions.rs` 补验五处扩展数据。 |
| #572 AC4–7 | Strict 与 Relaxed、标识符、保留键、外引、正则预算、调用权限、URL 与旧版拒绝见 `a2ui_v1_integration.rs`、`protocol_contract.rs`、`rpc_depth.rs`。按 §4.1 保留合法业务键。协议与组件计 95 项，另有四组 Schema 负例。 |
| #573 AC1–2 | 自有目录能力和组件分期见 §4.1。四主题复用框架控件，表面契约检查通过。普通焦点对比度单列 #565，数值见下表。 |
| #573 AC3–6 | `basic_catalog_native.rs`、`secure_input.rs`、`image_v3.rs`、`icons_v3.rs`、`icon_path.rs` 和 `live_region.rs` 核验密码拒绝和可选掩码、受控图像、禁用态、图标及语义覆盖。 |
| #573 AC7–8 | v1、v2、v3 与可选目录独立协商。组件回归计入上述 95 项，头像与图标两项 GPU 测试另行通过。 |
| #574 AC1–5 | §12.12 分层列出三条流程、离线 Schema、两种嵌入、Gallery 登记、GPU 图像、原生 AX 以及延期和未测范围。 |

**入站顺序与代次边界。** A2UI 的普通更新消息只有 Surface 名称，按会话内的接收顺序立即处理。宿主若自行排队或延迟提交解码后的更改，应在入队时保存 `surface_instance` 的完整标识，在同一运行时的可变借用中重新比对后再提交。不得将上一实例的无代次消息当作新消息重放。运行时持有的待提交草稿补丁和媒体请求自带代次。

**焦点像素实测。** 在消费端 `form-focused` 的 8 张离屏图中，沿摘要框四条直边读取描边中心与向外 5 pt 的背景色。排除圆角，1× 每图 1,504 对、2× 每图 3,008 对。使用 sRGB 相对亮度比。各边和两种倍率结果一致，原图摘要、颜色和样本数见 `audit/edges.json`，计算见 `audit/edges.py`。本次背景为表单的实际外侧填充，和 §12.12 中按 surface-1 估算的数值分开报告。

| 主题 | 离屏直边对比度 | 判定 |
| --- | ---: | --- |
| light | 1.9005∶1 | 低于普通主题下限 3.2，依赖 #565 |
| dark | 2.6886∶1 | 低于普通主题下限 3.2，依赖 #565 |
| light-ic | 18.8831∶1 | 高于增强主题下限 3.0 和对应普通主题 |
| dark-ic | 17.9515∶1 | 高于增强主题下限 3.0 和对应普通主题 |

### 12.14 共享 F1 焦点复核（Refs #565、#573）

2026-12-25 确认沿用现有外观，按 [Gold7 的 F1 规则](gold7.md) 更新共享审计。旧脚本将不透明的黑白基色直接与背景比较，忽略了渲染透明度。旧实线的 3.2∶1 下限也不适用于新版双层焦点。保留 §12.13 的历史测量和原失败记录。

按渲染映射在标准画布上合成，浅色、深色细边分别为 1.989∶1、2.536∶1。两者均通过 F1 的图层、明暗层级与色差检查。§12.13 的表单像素取自实际相邻背景，分别为 1.9005∶1、2.6886∶1。两种测量分列，外晕不计入细边对比度。未改动运行时、视觉资源和增强主题。本次复核不覆盖延期的实体输入、中文输入法或 VoiceOver。

## 13. Gold7 G1–G7 与现有设计契约核对映射

| Gold7 准则 | 动态 UI / A2UI 1.0 落地映射 | 当前边界与缺口 |
| --- | --- | --- |
| G1 温润的人文质感 | 拒绝 A2UI 旧版 `theme`，全部经由 `ContentTheme` 与品牌独立暖中性色；通过 `gold7-calm-audit` 带通预算 | 无硬编码色；消费端 64 图离屏基本边界、倍率及表单焦点变化已验（不代表全量视觉/对比度通过）；分支旧算法报三项，#565 合成表面口径仍有两项普通焦点对比度未过，见 §12.12 |
| G2 四层微对比表面 | `Card` / `Modal` / `SurfaceContent` / `PanelContent` 严格走 `resolve_surface*` | 禁止按嵌套深度私自写死灰阶 |
| G3 发丝细边与精密圆角 | `Divider` → `SeparatorContent`；表单/按钮复用既有圆角与 4pt 刻度单一 Inset | 避免照搬指南叶节点 8dp 造成双重留白 |
| G4 经过调校的交互物理 | 复用控件自带动效预设与 `ReducedMotion` 降级 | 不在协议层新增独立动画时钟 |
| G5 输入与滚动保护 | `is_composing()` 挂起远端补丁、`DraftJournal` 防覆写、`ReadingController` 锁阅读锚点 | 真机 IME 与草稿恢复须在 Layer 3 实测 |
| G6 多模态与桌面交互 | 键盘可达、Escape 恢复、`Modal` 沿用 `DialogContent`、非手势动作入口 | `AppHost` 跨面板模态隔离追踪于 `#465` |
| G7 独立组件、文档与预览 | 设计稿 + 独立离线示例 `examples/a2ui-consumer` + Gallery 登记页 | 已完成 `examples/a2ui-consumer` 与 Gallery `dynamic-a2ui` 候选接入（追踪于 `#574`，未合并） |

---

## 14. GitHub Issues 追踪索引

| 编号 | 角色 | 标题 | 依赖 | 状态 |
| --- | --- | --- | --- | --- |
| [#570](https://github.com/TekesApps/TekesUI/issues/570) | 跟踪总单 | `[Planning][DynamicUI] 可选动态 UI 运行时与 A2UI 1.0 支持总规划` | —（内嵌完整设计稿） | open |
| [#571](https://github.com/TekesApps/TekesUI/issues/571) | 子单 1 | `[DynamicUI] 可选协议无关动态内容运行时、数据模型与本地目录注册层` | `#570` | open |
| [#572](https://github.com/TekesApps/TekesUI/issues/572) | 子单 2 | `[DynamicUI][A2UI] A2UI 1.0 协议适配器、表达式/函数引擎与安全信任边界` | `#570`, `#571` | open |
| [#573](https://github.com/TekesApps/TekesUI/issues/573) | 子单 3 | `[DynamicUI][A2UI] Basic Catalog 1.0 到 TekesUI 控件映射、Gold7 契约与缺口分期收敛` | `#570`, `#571`, `#572` | open |
| [#574](https://github.com/TekesApps/TekesUI/issues/574) | 子单 4 | `[DynamicUI][Verification] 离线示例消费端、Gallery 展品与离线/原生分层验收` | `#570`, `#571`, `#572`, `#573` | open |

**外部协同边界单（不改动、不吞并原 AC）**：`#5`（真实控件语义树与 VoiceOver 桥接；其中 VoiceOver 实测已由用户明确延期，仅在用户另行安排后恢复）、`#12`（整页视觉与原生交互验收）、`#48`（ProcessContainer 远端交互与故障隔离）、`#131`（虚拟文档与大规模集合契约）、`#465`（AppHost 本地面板模态隔离）、`#565`（Gold7 默认样式与消费端回归）。
