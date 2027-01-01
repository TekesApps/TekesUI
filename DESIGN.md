# TekesUI Design System

当前焦点契约覆盖早期 #561 双层方案。普通明暗主题使用 0.5 pt 的中性内描边，外晕宽度为 0，保留色值用于兼容。增强对比度保留 2 pt 实线。聚焦不改变控件布局。组件渲染、设计令牌及 Gold7 检查共同约束这两个状态。

后续设计与实现核对采用 [Gold7 七项体验基准](docs/design/gold7.md)。分别核验设计契约、代码接入和实际体验；已有设计选择不能单独作为偏离目标的理由。

2026-10-16 附件对齐核对与缺失契约见 [对照报告](docs/archive/design-logs/reference-alignment-20261016.md) 和 [机器补充契约](design/behavior/reference-alignment.json)。按语义和计算规律比较颜色；现有明确设计选择保留，业务组合规范补齐不表示运行时已经实现。

## 命令响应链 · [#577](https://github.com/TekesApps/TekesUI/issues/577)

[命令响应链设计与验收](docs/design/command-responder-chain.md)规定焦点、作用域、菜单校验与执行如何共用目标。只有当前层不支持时才向上查找，已禁用或失败的命令在本层停止。

## 导航 List 行层级 · [#569](https://github.com/TekesApps/TekesUI/issues/569)

分区只组织内容。一级行 `ListRowLevel::Root` 使用列表内容起点，与分区文字同列。项目等带前导图标的父行从此处放图标。`ListRowLevel::Child` 的标题和辅助文字对齐父项文字，缩进由 `NavigationMetrics.child_indent` 提供。标准图标父行的偏移为图标宽加间距，文字父行可设为零。切换分区或层级时以实际显示的父项为准。

通过 `NavigationMetrics::list_row` 组合标题、可选标记、尾部附件和辅助文字。子行标记优先使用已有缩进空间，其余标记跟在标题后，出现或消失不移动标题。List 自身负责行背景、选中、命中和操作按钮。普通清单与树沿用各自的布局。可运行示例见 `crates/tekes-ui-controls/tests/navigation_geometry_contract.rs`。

## Switch · [#399](https://github.com/TekesApps/TekesUI/issues/399) · [#567](https://github.com/TekesApps/TekesUI/issues/567)

标准 Switch 的轨道为 36 × 20 pt，圆点直径 16 pt。无标签时在 48 pt 宽的操作区域内居中，带标签时保留整行点击和多行首行对齐。表单保留 32 pt 基准。与按钮并排的 Switch 通过 `with_inline_size` 共用同档按钮的高度与字号缩放，常规 28 pt、紧凑 24 pt。显式 mini 样式仍用原来的胶囊。底层按调用方指定矩形绘制的接口保留原契约。

## 当前权威与合并规则

用户于 2026-10-15 提供 `TekesUI-Design-System-v0.3.0-proposal1.zip`，并明确要求：包里有的以包为准，包里没有的保留现有内容。本次整合采用该优先级，覆盖与此前原版冻结相冲突的设计定义；不把整合提案视为用户已亲验新画面或正式发布。

机器入口为 [design/system.json](design/system.json)，领域索引与完整导入来源为 [design/integration.json](design/integration.json)。原始 ZIP、全部代码、文档、设计 JSON、研究材料、生成报告原样存入 [design/imports/v0.3.0-proposal1](design/imports/v0.3.0-proposal1)。导入文件中的操作建议是资料，不自动授予网络、GitHub、发布或数据库权限。

## 一套体系的品牌与 token

### 架构关系与已交付边界（2026-10-26）

当前 `v0.5.6` 代码基线的机器状态为 `theme_system.delivery_status = theme-and-surface-packets-active`：`tekes-ui-tokens` 与 `tekes-ui-controls` 已在共享控件与组合适配器中接入 `resolve_surface*` / `resolve_toggle_surface` / `resolve_range_surface` 状态包并启用柔和对比度 token，Gallery 已接入同一 Theme 管线；Design System 统一拥有 Gold7 体验目标、Theme Schema/定义、生成校验和组件契约，完整整页视觉与原生交互验收继续单独追踪（[#55](https://github.com/TekesApps/TekesUI/issues/55)、[#56](https://github.com/TekesApps/TekesUI/issues/56)、[#12](https://github.com/TekesApps/TekesUI/issues/12)）。

### 原生编辑、窗口缩放与 Markdown 阅读（`v0.5.3`）

- [#511](https://github.com/TekesApps/TekesUI/issues/511) 在 Edit 菜单中通过当前响应者处理匹配样式粘贴和选区删除。[#512](https://github.com/TekesApps/TekesUI/issues/512) 允许本地容器按显式目标接收文件 URL 和图像。宿主负责决定是否将这些数据作为会话附件。
- [#513](https://github.com/TekesApps/TekesUI/issues/513) 在窗口缩小后首次重绘时保留原生按钮的实际横向占位。[#514](https://github.com/TekesApps/TekesUI/issues/514) 支持在面板收起时显示视图菜单，创建项按窗口当前状态过滤。未配置的窗口保留原有菜单。
- [#509](https://github.com/TekesApps/TekesUI/issues/509) 的详细阅读器使用 `RichDocument::from_styled_markdown` 和 `MarkdownDecorations`。继续保留原始文档与 UTF-16 选区映射。引用、行内代码、列表、语言标题、分隔线、表格和图像采用可配置样式。宿主提供已解析的位图，阅读器不会根据文档中的地址自行访问文件或网络。

### 窗口命令、颜色和阅读样式（`v0.5.2`）

- [#507](https://github.com/TekesApps/TekesUI/issues/507) 的原生新窗口命令交给已注册的活动窗口。没有注册时保留现有重开行为。宿主定义区域焦点顺序，AppHost 按可见性及当前输入所有权决定是否交接。折叠区域、输入法预编辑和覆盖层保持原有语义。
- [#508](https://github.com/TekesApps/TekesUI/issues/508) 通过系统颜色控件选择不透明的 sRGB 值。取消操作保持原值，调用方负责草稿和保存。
- [#509](https://github.com/TekesApps/TekesUI/issues/509) 为选择启用阅读偏好的 Markdown 文档增加字体、字重、明暗字色、段落间距、代码块和语法颜色。使用同一份 CoreText 布局处理绘制、命中与选区。旧样式接口与未启用的视图保留原行为。

### 弹性布局与滚动文档测量（`v0.5.1` / [#501](https://github.com/TekesApps/TekesUI/issues/501)）

每轮 Stack 测量先计算固定子项与间距，再按主轴剩余空间测量一次弹性子项，排列仍按原顺序。滚动文档溢出时，仅在滚动条实际压缩内容宽度时重新测量换行高度。此优化只减少本轮布局工作，不跨帧缓存控件尺寸。原生输入延迟与整窗帧耗时需独立验证。

### Markdown 阅读偏好（`v0.5.1` / [#502](https://github.com/TekesApps/TekesUI/issues/502)）

只读 Markdown 通过 `RichContent::with_markdown_preferences()` 选择跟随当前 UI 线程的 `MarkdownStyle`。宿主调用 `set_markdown_style` 后应请求重新布局。正文、四档标题（第 4–6 级共用一档）、列表与代码使用既有文字角色，块间距和代码内边距使用整点值。样式更新保留原文与文档版本，未启用偏好的阅读器、默认 Diff 和 Markdown 编辑器保持原样。

[格式化输入（Tekes #59）](https://github.com/TekesApps/Tekes/issues/59) 可在 `MarkdownEditorContent` 上启用占位提示与 `TextSubmitPolicy::Enter`。空白失焦时显示提示，Return 投递一次 `Submit`，Shift+Return 换行，预编辑期间由输入法处理，链接上的 Command+Return 保留链接操作。默认编辑器仍用 Return 换行。宿主确认本地编辑时须用当前版本、新修订号和相同源码调用 `apply_external_source`，保留选区与撤销记录。确认后才能按新版本替换草稿。

### 设置栏与辅助名称（[架构 #503](https://github.com/TekesApps/TekesUI/issues/503) / [开关 #460](https://github.com/TekesApps/TekesUI/issues/460)）

`MaxWidthContent::centered` 在宽视口内平分左右余量，窄视口内收缩到可用宽度。原构造方式保留左对齐。分组设置中的布尔开关通过 `with_accessible_name` 在可操作节点上发布字段名，行标签仍只绘制一次。其余设置控件的名称和原生 VoiceOver 验收仍由 #460 跟踪。

### 交互手感、无障碍、虚拟化与宿主能力演进（`v0.5.0` / #131, #439, #444–#457, #465–#498）

- **审计缺陷收敛（#465–#474, PR #475）**：修复 `ToolbarItem`/`RadioGroup`/`Tooltip`/`List`/`Tree`/`DataTable` 状态与选中连续性、补齐组合输入与模态焦点恢复/AX 隔离，并落地跨 `AppHost` 文本编辑、可读性与键盘路由一致性修复。
- **操作精度、动效连续性、光学排版与 RTL 镜像（#476–#495, #497, PRs #484, #490, #495, #499）**：补齐触控容差/滞回阈值/滚轮穿透抑制/菜单安全三角/漫游索引/键盘焦点环、`ReducedMotion` 与 `FlipTransition`、OKLCH/等宽数字与 CoreText 光学尺寸/标点悬挂/孤字抑制、macOS `NSHapticFeedback` 与滑块/滚动吸附、Toast Undo，以及从基础容器到二级控件（`Toast`/`Banner`/`Field`/`NumberField`/`Tree`/`DataTable`/`Tabs`）的 `LayoutDirection::Rtl` 镜像和端到端宿主排版链路（`shape_label_with_typography`）。
- **虚拟集合契约、状态原语与宿主导航能力（#131, #439, #444–#457, #496, #498）**：新增 [`docs/design/virtual-collection-contract.md`](docs/design/virtual-collection-contract.md) 与可选纯 Rust O(log N) `VirtualViewport` / `VirtualHeightIndex`、无依赖可选 `ux_primitives`（乐观更新、SWR 重验证、URL 状态、预取意图、本地编辑队列、LWW 与对称选项审计），并合入 `TextRole::MultilineBody`、阅读重排锚点、原生目录选择、PDFKit/Open With/`⌘S` 与独立导航历史栈恢复。物理硬件输入、真机 IME、VoiceOver、实机 GPU 像素审计与 120Hz/8.33ms 性能目标继续保持独立未验证边界。

### 性能收敛、兼容对齐与跨列叠加层 Escape 路由修复（`v0.4.13` / #414, #423–#429, #44, #85）

- **跨容器本地叠加层键盘与 Escape 路由（#44）**：`tekes-ui-app-host` 识别当前持有 `input_overlay_owner()` 的可见本地列（`Host::local_overlay_panel`），让非模态工具栏与切换栏 Chrome（`route_toolbar_event`、`toolbar_key_input`、`presentation_event_inner`）在本地上下文菜单/浮层打开时向本地列退让键盘输入，并将 `local_content_event`、`local_content_input` 与 `local_text_state` 优先导向该叠加层所在列，在不抢夺或清空其他列合法焦点的前提下允许未聚焦列右键/AX 打开的菜单响应 `Escape` 关闭。
- **渲染/树/表格性能优化与契约兼容性（#414, #423–#429, #85）**：收敛空闲与无副作用全窗重绘（#424）、消除 `DataTable`/`KeyedList`/`TreeView`/AX 查询的二次/平方开销（#425–#427）并隔离 Curve 预算错误（#428），强化独占呈现关闭防护与禁用 `DataTable` AX 父链（#423, #85），补全 Web 扩展图标别名导出并保持 `0.4.x` `TextRole::ComposerBody` 兼容（#414, #429）。

### 审计缺陷收敛与跨包契约修复（`v0.4.12` / #409–#416）

- **macOS 辅助窗释放、重绘去重与 Presentation 裁剪（#409, #410, #411）**：将 `ViewIvars.shared` 改为 `Weak<Shared>` 并按退出顺序在 `autoreleasepool` 中析构 `Shared.objects` 与 `retire_closed_windows()`，消除永久关闭辅助窗后的 `NSWindow`/`TekesView` 强引用环同时保持默认主窗 `⌘W` 休眠与 `⌘N`/Dock 原窗重开（#409）；合并单次原生 resize 为单次重绘、以请求代次区分已被同步绘制满足的重绘与后续失效请求（#410）；`Presentation` 仅计算实际使用的活动布局（#411）。
- **大树与远程表格线性化与宿主/设计契约收敛（#412–#416）**：移除 `TreeContent`/`KeyedTree` 同一操作中的重复全树遍历校验与 `tekes-ui-module-runtime` 中的二次扫描同时保留首次校验、准入与代次/身份检查（#412, #413）；打通宿主自定义扩展图标端到端注册与解析并将产品图标迁为中性名且保留旧兼容别名（#414）；引入中性 `p-input-surface`、`input-surface`、`radius-marker` 并保留 `CustomPaletteSource` 双向别名回退（#415）；修正 `tekes-ui-settings` 依赖文档以匹配已发布 `default = ["fs-store", "ui"]`（#416）。

### 全量组件边距、行高与几何尺寸审计收敛（`v0.4.11` / #397–#405）

- **菜单、表单与集合行密度收敛（#398, #399, #400）**：将菜单项（`Menu`/`Select`/`ComboBox`/`CommandPalette`）收敛至 `28pt`（`size-button-sm`）、`6pt` 垂直内边距及 `9pt` 分隔线（`#398`）；修复 `c-checkbox-row-min = 32pt` 并对齐表单控件 `32pt` 基准、`FieldView` 零空消息留白、Clear `6pt` 内缩圆角与 `GroupedFormRowContent` `40pt`（`#399`）；将 `ListView`/`TreeView`/`DataTableView` 默认行高统一至 `32pt`（紧凑模式 `24pt`）并收敛 `KeyValueTableContent` 与缩进/单元留白（`#400`）。
- **阅读、数值、导航、浮层与工具栏/宿主收敛（#401–#405）**：统一 `Diff`/`CodeBlockView`/`MarkdownView` `2pt`/`12pt` 间距（`#401`）；扩大 `NumberFieldContent` `24pt` 步进热区并移除 `StepperContent` `198/48` 魔数（`#402`）；收敛 `Link` `24pt`、`Breadcrumb` `4pt/8pt`、统一 `Disclosure` `16pt/28pt` 与 `Tabs`/`TabStripContent` `28/32pt` 及 `SegmentedControlView` 居中标签（`#403`）；对齐 `DialogView`/`DialogContent` 几何，收敛 `TooltipView` `8/4/6`、`PopoverView`、`Toast`/`Banner`（`6pt` 圆点 / `32pt` 行高）、`EmptyStateContent` 零外留白与 `Progress`/`Skeleton`/`Badge` 尺寸 token（`#404`）；修复 `Button::measure_button` `leading_content_inset`、对齐 `ToolbarGroup`/`ToolbarContent` `28pt`/`m.inset`、`IconView` `16pt`、`Chart` 标题全行高、`SplitView`/`MediaViewer`/`paint.rs` fallback 与 `AppHost` `proposal::SIDEBAR_MIN_WIDTH`（`224pt`）（`#405`）。物理窗口渲染、GPU 像素、实机 IME、VoiceOver 与 120Hz 性能仍作为独立未验证边界保留。

### macOS 应用/窗口生命周期与层级 ⌘W 对齐（`v0.4.10` / #406）

- **原生驻留生命周期与 Opt-In 关窗退出**：`tekes_ui_platform_macos::AppConfig::default().quit_after_last_window_closed` 调整为 `false`（新增 `.name(...)` / `.quit_after_last_window_closed(...)` 构建器），主窗口关闭时进入 dormant 隐藏状态、停止 DisplayLink 与无效重绘、投递 `FocusChanged(false)`、撤回 AX publication 并在 `WindowWake` 中排队唤醒信号，应用继续驻留 Dock 与菜单栏；仅在 `⌘Q` / `NSApp.terminate:` 时执行 `WindowHandler::allows_app_quit()` 校验并完整 teardown，保留显式 `.quit_after_last_window_closed(true)` 给一次性工具或测试入口。
- **Dock / `⌘N` 原生重开与层级 `⌘W`**：`AppDelegate` 实现 `applicationShouldHandleReopen:hasVisibleWindows:` 并新增标准 `File → New Window (⌘N)` 菜单项以恢复隐藏主窗口、Key Window 焦点、渲染与 AX publication 并保留已挂载的 `LocalContainer` 状态；`WindowHandler::{close_menu_title, handle_close_shortcut}` 与 `File` 菜单动态标题（`Close Tab` / `Close Window`）实现原生 `⌘W` 层级路由——辅助/独占窗口优先关闭（保留 Settings 未保存草稿拦截），AppHost 主窗口按 `⌘W` 优先关闭当前活跃可关闭 `Others` 容器 Tab 而红色关闭按钮始终仅关闭主窗口。
- **`AppWindow` 身份配置与 Selftest 扩展**：`AppWindow` 新增 `.app_name(...)`、`.window_title(...)` 与 `.quit_after_last_window_closed(...)` 构建器替换硬编码 `"TekesUI AppHost Prototype"`，并扩展 `tekes_ui_platform_macos::selftest::Action::{Quit, Reopen, RedrawMark, ExpectLifecycle}` 与原生测试（`lifecycle_native`、`macos_lifecycle_native`）。

### Gold7 Token 与交互契约审计收敛（`v0.4.9` / #388–#395）

- **表面对比与告警/浮层语义（#388, #389, #390）**：上调暗色高层交互填充（`button-hover` / `button-pressed` / `row-selection`）与 `dark-ic` `secondary-text` / `tertiary-text` 梯度以消除悬停塌缩；修正 `notice-marker-toast-warning` 为 `status-running`（区分 Warning 琥珀色与 Error 红色），并为 `ToastView` 与 `TooltipView`（`"hint"` 表面）统一接入 `SurfaceKind::Floating`（常规模式投影、`-ic` 模式 1pt 边界）与 `OverlayPresence` 进退场动画。
- **焦点契约、控件 Surface 与分段圆角（#391, #392, #393）**：统一 `TextField` 焦点边界（1pt 常规 / 2pt `-ic` + 独立 2pt `border-focused` 聚焦环，#391）跨 `interaction-contracts.json` / `gold7.md` / `text_surface.rs`；将 `DialogView` / `DisclosureView` 迁入 `Surface` 契约并统一 `mix_rgba_linear` 线性 RGB 混色（#392）；`SegmentedControlView` 接入专用 `segmented-*` token 与 `CornerRadius::concentric`（#393）。
- **动效连续性与 Gold7 治理同步（#394, #395）**：消除 `motion.json` 双时长表（`hover` 120ms / `press` 80ms / `switch_thumb` 180ms）并为复选/单选/分段/标签页接入 `ProgressTransition`；同步 `docs/design/gold7.md`、`gold7-alignment.json`、`gold7.json` 与 `reference-alignment.json` 至当前 `MediaViewer`/macOS AX 基线，保留未启用消费者配方与实机/VoiceOver/IME/120Hz 独立验收边界。

### 工具栏菜单与逻辑分组

带标题的工具栏菜单允许前置语义图标与尾部下拉箭头同时出现。箭头参与测量、布局与收纳，跟随文字方向、字号和前景状态，不新增点击或辅助功能节点。纯图标按钮保留原来的方形槽位，锁定状态可用 `dropdown_indicator(false)` 隐藏箭头。逻辑相关且需要一起收纳的菜单可用 `LocalToolbarGroup::plain()` 保留各自的标准工具栏外观和悬停反馈。默认分组继续使用胶囊样式。只读查看场景使用 `LocalToolbarMenu::read_only(true)`（贯通共享 `MenuContent` 与溢出子菜单 `read_only_submenus`），与禁用态区分：触发器保持可展开、支持 Tooltip、外部点击与 `Escape` 关闭，内容保留正常可读颜色及当前勾选，指针、键盘与辅助操作均不产生可选择高亮、聚焦或派发动作；可编辑菜单与 `disabled` 行保持原有行为。

### 集成胶囊分段工具栏组（`v0.4.8`）

- **控件层集成胶囊组**：`tekes-ui-controls::composition::ToolbarGroup` 新增 `ToolbarGroupChrome::{Plain, Capsule { divided: bool }}`（默认保持 `Plain` 完全兼容）、`.with_capsule(bool)` / `.with_divided(bool)` / `.with_label(...)` / `.with_help(...)`；启用 `Capsule` 后在所有可见分段外围绘制共享 `surface-2`（`"panel"/"surface-frame"/"rest"`）圆角胶囊与 `decorative_border` 外框线，组内零间距紧贴排布并按 `1/backing_scale` 像素网格对齐分段边界以消除亚像素舍入截断；`divided == true` 时在相邻静息分段间绘制 1px 分割线并在相邻段处于悬停/按下/选中/键盘聚焦/菜单打开时隐藏。
- **语义前景与原地子组同步**：`ButtonTone::{Default, Secondary, Warning, Error}` 与 `ToolbarHost::update_group_children` 允许在不重建无关节点或打断未受影响弹出层的情况下，原地增删/重排胶囊分段并保持每个分段真实的 `ComponentId`、挂载身份、聚焦环、`MenuContent` 分段锚点及 macOS AX 语义树。
- **AppHost 声明与溢出协同**：`tekes-ui-app-host` 新增 `LocalToolbarGroup`、`LocalToolbarItem::Group`、`LocalToolbarGroupOverflow::{Together, Split}` 与 `LocalToolbarTone`，校验顶层/组/成员 ID 非零且全局唯一并拒绝嵌套分组；支持仅图标触发器与无 `⌄` 紧凑触发器（`dropdown_indicator(false)`），并在窄栏时支持整组协同收折至 `"More actions"` 溢出子菜单或按前缀拆分，点击直达与溢出触发均投递一致的 `LocalToolbarAction { id: member_id, source, payload }`。

### 本地容器动态 Window Toolbar 与原生下拉菜单（`v0.4.7`）

- **每帧/按需工具栏同步**：`ContainerContent::{toolbar_items, on_toolbar_action}` 与 `LocalContainer::{toolbar_items, dynamic_toolbar, on_toolbar_action}` 支持在 `prepare_for_render` 之后向 `MountedToolbar` 原地增量同步 `LocalToolbarItem`（按钮与原生菜单），同时保持现有 `LocalContainer::toolbar` + `on_command` 完全兼容；未变更组保持 `mount_identity()` 与未受影响菜单弹出层不被重建或打断。
- **单一事实来源原生下拉菜单**：`LocalToolbarMenu` 直接通过 `MountedToolbar` 挂载 `tekes-ui-controls::composition::MenuContent` / `MenuEntry`（支持 `checked` / `disabled` / `Separator` / `Submenu`、`dropdown_indicator(false)` 锁定身份可读触发器、Light/Dark 主题、overlay 模态与失活收敛），并将受校验的 `LocalToolbarAction`（含 `MenuSelection` 路径）安全回传给所属 `LocalContainer`。
- **`Focus ↔ Others` 与窄栏溢出**：同一容器在 `Focus`（`WINDOW_BUSINESS`）与 `Others`（`WINDOW_OTHERS_BUSINESS`）之间互换时保留主体 `ContentHost` 挂载身份与输入态，协调 `Others` Tab 栏（`presentation_switcher_frame`）安全空间，并在窄宽时将溢出项收敛到 `"More actions"`（`Source::PanelOverflow`）子菜单而不遮挡 Tab 栏。

### 组合控件封装、列表行收敛与边界加固（`v0.4.6` / #370, #373, #380）

- **共享图标-文本组合行（#370）**：`tekes-ui-controls::composition` 新增 `IconTextContent`（使用 `Spacing::Snug` = `6.0pt` 间距、弹性换行文本、去重装饰语义图标抑制与 `host_reveal_passthrough` 透传），迁移 `examples/composition-consumer` 的 `tree_content`、`selectable_list_content`、`datatable_content`，移除 `selectable_list_content.rs` 中的重复装饰器 `ConsumerDecoration`，仅在 `datatable_content.rs` 保留 1 个将 `Component` 钩子委托给 `IconTextContent` 的定制包装见证。
- **列表内部节点封装与分节容器（#373）**：`ListContent::{name, rows}` 收紧为私有，保留 `items()` / `items_mut()` / `name()` / `gap()` 公开访问契约；`ListContent::section` 收口使用 crate 内部 `ListSectionContent`，在固定 2 槽与揭示透传不变式下保护内部行容器不被外部绕过。
- **公开控件字段全面封装与 AppHost 去魔数（#380）**：`Button`、`StackContent`、`GridContent`、`ScrollContent`、`MenuContent`、`SwitchContent`、`SliderContent`、`DialogContent`、`PopoverContent`、`ProgressContent`、`LinkContent`、`TabsContent`、`SeparatorContent`、`TextContent`、`TabStripContent`、`NumberFieldContent` 与 `ContentTheme` 的可变 `pub` 字段统一收紧并通过显式构造函数、不可变读取器与验证 Setter 暴露（仅 `legacy_selectable_list::SelectableListContent` 保留历史 `pub` 字段）；`crates/tekes-ui-app-host/src/window_settings.rs` 全面清理生产与测试路径中的 `ComponentId(4)` 魔数硬编码并收敛为 `SettingsSidebar` 语义接口。完整原生窗口、实机 AX、物理 IME、VoiceOver 与 120Hz 性能验收仍作为独立证据类别保留在 `#56` 单独追踪。

### 共享表面路由、容器组合与演示收敛（`v0.4.5` / #379, #371）

- **控件表面包与微调能力（#379）**：`NumberField` 支持 `{min, max, step}`、`ScrollArea` 支持 `scroll_wheel` / `wheel_step`，`tekes-ui-controls` 补齐 `slider_on_surface` 与 `switch_on_surface*` 并让 `NumberFieldView`、`SliderView`、`SwitchView`、`SelectView` 通过表面解析函数消费声明式表面；`IconContent` / `SeparatorContent` 在显式禁用与中性语义路径上支持 `CurveSubtreeCapability::Local`。
- **共享组合容器、外观与中性文本收口（#379, #371）**：`tekes-ui-controls::composition` 新增 `StepperContent`（紧凑步进数值适配器）、`SurfaceContent`（统一 `canvas`/`panel`/`framed` 表面容器）、`ResponsiveGridContent`（响应式自适应列网格）、`MaxWidthContent`（保持子项本征高度的居最大限宽容器）、`ThemeScopeContent`（局部主题作用域）、`ModalViewportContent`（弹窗视口宿主），并扩展 `ScrollContent::horizontal_strip`、`Button::icon_label` / `with_icon_ink_leading` 与 `DialogContent::actions_row`。
- **工作台与示例消费端收敛（#379, #371）**：`SettingsSidebar` / `SettingsForm` 绑定 `"sidebar"` / `"panel"` 表面；`AppHost` 移除空白面板历史网格并改用 `CreationGrid` 语义表面与 `Button::icon_label`、`OthersListScroll` 改用 `ScrollArea::scroll_wheel`；Gallery 移除 `Stepper`、`SectionBar`、`SampleGrid`、`CHOICE`、`Card`、`EmptyStateSurface`、`DialogViewport`、`Viewport` 等局部重复脚手架（收敛至 `SegmentedControlContent` 与 `SurfaceContent`，补齐 #371 剩余边界）；`examples/*`（`composition-consumer`、`process-content-consumer`、`panel-module-demo`、`panel-content-consumer`、`media-viewer-content-consumer`、`city-3d-demo/tekes-ui-3d`）移除自绘 `Popup`、`DialogScreen`、`Stepper` 与重复 `CoreText` 文本宿主，统一接入 `ContentHost`、`SegmentedControlContent`、`CoreTextHost` 与 `resolve_surface`。

### 表单字段、受控文本契约与分组设置行（`v0.4.4` / #372, #374, #369）

- **共享 Field 呈现与 Surface 对比度路由（#372）**：`FieldPresentation::emphasized_form()` 成为 `tekes-ui-controls` 共享字段呈现契约，`FieldView::set_surface` 按配置表面从 `tekes-ui-tokens` 语义表面包解析标签与提示/错误文本前景色；Gallery `apphost_patterns.rs` 的 `FormMetadata` 与 `apphost_field_meta.rs` 的 `Fixture` 包装层已全部移除，改为直接配置 `TextFieldContent`（`set_field_presentation`、`set_max_width`、`with_presentation`）。
- **受控文本适配器外观与封装边界（#374）**：`TextFieldContent::{field, view, surface}` 收紧为 `pub(crate)` 并移除 `SearchFieldContent` 的 `Deref` 透传；外部调用统一经由 `TextFieldContent` / `SearchFieldContent` 的配置、布局、阅读流、选区及外部值同步外观方法（`from_surface`、`multiline`、`apply_external_value`、`check_external_value`、`replace_value`、`set_reading_document`、`follow_latest`、`set_error`、`set_help`、`set_required` 等）驱动状态，确保衍生文本与 Clear/语义投影同步。
- **共享分组设置行与 Settings 布局（#369）**：原 `tekes-ui-settings` 私有 `SettingsRow` 升级为 `tekes-ui-controls::composition::GroupedFormRowContent`（默认继承 `"panel"` 表面、基于 `probe_w` 的统一本征列宽测量分配与 `SwitchView::TRACK_WIDTH = 48pt`、`c-settings-group-ground` / `radius-panel` 与内缩分割线）；`SettingsForm` 接入 schema 分组标题（`StackContent::titled_section` / `SECTION_HEADER_GAP = 8pt`）、`16pt` `PANEL_SECTION_GAP`、全宽通栏 `ScrollContent::document`（移除 `390pt` 宽度上限及 `tekes-ui-app-host/src/window_settings.rs` 外层 `16pt` 重复留白与四边裁剪内缩），以及采用 `TextContent::with_error_foreground()` 的水平 `save_error` 提示条。

### 组合容器单一留白与格式塔层级（`v0.4.3` / #376, #377, #375）

- **`tekes-ui-controls` 容器与分节 API**：`ScrollContent::content_insets(Insets)` 支持四边独立留白与外贴右缘滚动条，`ScrollContent::document(child)` 提供标准 `16pt`（`Spacing::Loose`）文档留白与滚动条；`ListContent::scrollable_with_header(...)` 统一固定头部与滚动体的 `16pt` 对齐基准及头部下方 `8pt`（`Spacing::Regular`）裁剪安全距；`StackContent::{DOCUMENT_SECTION_GAP (24pt), PANEL_SECTION_GAP (16pt), SECTION_HEADER_GAP (8pt), SPECIMEN_LABEL_GAP (4pt), document_sections, panel_sections, titled_section, labeled_specimen}` 与 `KeyValueTableContent::section(...)` 强制保证外层组间距严格大于组内标题/标签与内容间距。
- **单一 Inset 所有权与消费端收敛**：`tekes-ui-app-host` 容器默认零内边距（仅对无内层滚动/边距包装的容器显式指定 `.content_padding(...)`）；`tekes-ui-settings` 固定头部侧栏、AppHost 示例及 `tekes-ui-gallery` 全量页面（Documents / Inspector / Foundations / Stories / Navigation 与 12 处状态矩阵标注展品）已移除双/三重留白与历史手算坐标夹具，直接消费 `ContentHost` 实际布局几何。

Theme/Palette/Surface 基础 API 已交付；controls 中仍有直接 proposal/Palette 消费，完整组件迁移在 Gallery Root 与私有候选中有另外的源码身份。声明 Surface 解剖/语义用途的绘制必须消费共享完整结果，不能另配状态色表；metric/layout/motion 的 typed API 可以保留，文本颜色须核对实际用途，不能自动豁免 Surface 契约。Root 的 #62/#104/#92 等原接收不自动成为上述 main 的通过证据。

完整职责图、具体差距、原 Issue 去向及已确认架构方向见已有 [架构与平台边界](docs/platform-boundary.md)。#55 统筹视觉体系、#56 统筹组件行为/组合，#136 接收已交付差量，#113 证明受管来源闭包，#12 验实际体验；各自的原 AC 互不替代。本轮只纠正文档与调度，不修改设计 JSON/schema、生成器或原 AC。

消费者提供显式 BrandConfig；基础 token、品牌策略及该配置共同派生四套主题的强调色、主操作色、状态变体和配对前景。中性表面、正文、焦点、选区、业务状态、语法与图表色按包内隔离策略处理，不能把所有颜色统一染成品牌色。默认展示采用包里显式登记的 neutral 参考夹具，不能把示例色当成框架固定品牌。

作者输入统一生成 `design/tokens.json`，正常 Cargo 构建检查输入新鲜度并从该投影生成 Rust token。生成物禁止手改；品牌 seed 改动须重新生成并校验，不能维护一份与品牌策略无关的人工颜色表。参见 [design/README.md](design/README.md) 的实际命令。

布局、组件、交互、字体、状态、质量和品牌规范以导入包为优先。现有 Primitives、Token Swatches、静态文字三页及上下往返滚动夹具作为已有实现保留，采用合并后的 token 和适用规范。没有精确对应的旧角色作为明确补集保留，不仅凭名字相似强行替换。

## 实现边界与验收

原生 Gallery 继续使用纯 Rust 自研组件层，不加入 Swift、GPUI 或其他现成 UI 框架。wgpu 和 objc2 等基础依赖允许；AppKit/CoreText 经 Rust 系统绑定调用。Python 仅用于离线设计开发工具，不是 Gallery 运行时依赖。TekesMetalTextKit / TekesClientKit 只读参考，compare 不进入构建或运行依赖。

包包含 40 个组件规范及 10 个组合模式，不代表这些控件都已在 Rust 中实现。静态对比度、schema 或生成检查通过也不能代替真实键鼠、IME、VoiceOver、跨平台及性能验收。

原 `a8ab930` 的用户确认、24 张 golden 和 JSON 来源迁移记录保留为历史证据；不覆盖旧图来掩盖本次有意的设计变化。新画面要与旧版并排审查，并把已实现、规范待实现及未验证分开记录。后续可见变更仍应说明来源和影响，不因提案文件存在就声称已经通过人工验收。

包的 `v0.3.0-proposal1` 是输入提案标识，不是本仓库 SemVer、tag 或正式发布。提交不自动包含推送、打 tag 或发布权限。

### 设置页标题栏和小型开关（`v0.5.5`）

- [#516](https://github.com/TekesApps/TekesUI/issues/516) 允许焦点容器在原生按钮、工具栏命令和保留命令之外的空白区放置标题和可编辑搜索框。输入、焦点、选区和辅助功能仍归原容器。空白区域可拖动窗口，菜单绘制在页头上方。见[工具栏布局](docs/toolbar-mount.md)。
- [#517](https://github.com/TekesApps/TekesUI/issues/517) 为紧凑表单提供 36 × 16 点开关，保留至少 32 点高的交互区域。常规开关保留原尺寸。指针、空格键和辅助功能的成功操作都产生一次激活事件。见[开关](docs/components/switch.md)。
- [#567](https://github.com/TekesApps/TekesUI/issues/567) 统一同档内联控件几何：`Button`、`MenuContent` 触发器、`TabStripContent` / `TabsContent` 标签头与 `SegmentedControlContent` / `SegmentedControlView` 在常规密度下统一使用 `size-button-sm`（`28pt`）、紧凑密度下统一使用 `size-action-button`（`24pt`），随 `ui-body` 字号缩放并保持同一外高、水平中心线与单行图文垂直居中；`SegmentedControl` 的 `space-segmented-inset`（`2pt`）内缩在控件外高之内，工具栏中的标签页与菜单触发器对齐工具栏 `box_size`（仅当焦点预留带宽超出 `inset` 时收缩以防裁切焦点环）。直接调用 `ButtonSize::Body`、`ButtonFramePolicy::Exact`、导航行、`32pt` 表单控件、对话框按钮与集合行保留既有契约。

### 动态 UI 与 A2UI 1.0 设计与候选实施索引（已授权实施，候选中）

- 用户已授权按 [动态 UI 与 A2UI 1.0 架构设计](docs/design/dynamic-ui.md)（跟踪总单 [#570](https://github.com/TekesApps/TekesUI/issues/570)）开展实施，当前处于候选验收阶段：包含可选协议无关运行时 `crates/tekes-ui-dynamic`、首个 A2UI v1.0 适配器与 `basic-core-v1` 原生目录 `crates/tekes-ui-a2ui`、离线消费端 `examples/a2ui-consumer` 及 Gallery `dynamic-a2ui` 展品。该能力保持独立可选，不强迫普通控件或 `AppHost` 依赖；首期精简目录 `basic-core-v1` 不宣告官方 Basic ID，系统 AX、键鼠、实体 IME、离屏/实机 GPU 与性能各自独立验收，VoiceOver 已由用户明确延期（恢复需用户另行安排）。

### 声明式动态设置与验收（[TekesUI #581](https://github.com/TekesApps/TekesUI/issues/581) · [Tekes #126](https://github.com/TekesApps/Tekes/issues/126)）

Swift 参照 TekesSwift SettingsRootController 与 TekesClientKit c289bc9 的 SettingsSectionItem、SettingsSectionView、ClientSettingsPageView。消费者只声明页面、分组、稳定选项标识、标题与说明、值与可用性、动作意图、校验与数据。框架保留输入焦点、滚动位置、未完成编辑和动态行身份。AppHost 对外提供同一套设置接入，保留既有静态 schema、路由及持久化契约。tekes-ui-settings 负责设置页、分组、折叠、带操作的提示和动作区，Controls 负责测量、回排、键盘和命中。消费者无需指定间距、方向、对齐、列宽、圆角、表面或展开图标。

- 标签左齐，值及动作尾端对齐。字段与动作能放下时同排，放不下时整组回排并保留可编辑宽度。极窄时动作也可分行，不能靠裁切、重叠或禁用解决。带标签开关和危险操作不得挤出行。设置折叠标题贴齐同层标题，箭头紧随文字右侧，保留普通导航树语义。提示与操作在同一个区域显示，段落有清晰间隔。
- Tekes 拥有配置、连接身份、权限和凭据。首次使用选择提供方、填密钥、获取或手动填写模型、设为默认。高级按需展开。按可识别的连接名称展示有效目标与凭据来源。保留不同连接、路由与独立实例的关系，不因同名自动合并。协议未显式修改时保持原记录，删除或更换共享凭据前列出影响范围。参见 Tekes #61、#112、#124、#125。UI 框架不依赖这些业务类型。
- 以独立消费者和真实应用分别验收。宽屏、最窄可达窗口、双语言、深浅主题、长名称、多动作、空态与失败，验证折叠、焦点、输入法、点击、保存、取消及重新打开。回归几何矩阵区分可达宽度和极窄压力。按 Gold7 逐项记录设计、代码和实际体验。

### 设置标题和导航首行（#581 复验）

Settings 普通标题、带操作的标题、折叠标题均使用正文常规字重和次要文字色，折叠标题在指针悬停时仅提升文字及指示符对比度。保留键盘焦点可见性。正文滚动区和侧栏列表按各自用途选择框架默认值。侧栏第一项的顶部距离和左右边距统一使用 NavigationMetrics.pane_inset。AppHost 不再次叠加边距。验收应同时核对实际窗口坐标、渲染颜色和内容层级。

### 设置可选说明与空白折叠（#581）

`TextContent` 提供显式 opt-in 空白折叠（`with_collapse_when_blank` / `set_collapse_when_blank` / `collapse_when_blank`，默认关闭）；普通 `TextContent` 的空字符串高度、基线与语义节点行为不变。启用后，当文本为空或全空白（`text.trim().is_empty()`）时，`measure` 与 `measure_intrinsic` 返回零宽高且无基线，绘制跳过，且 `semantic_hidden()` 返回 `true` 以避免无障碍幽灵节点；文本更新为非空长文本后恢复正常测量、换行、绘制与语义发布，清空后完全复原。

`tekes_ui_settings::settings_optional_caption(id, text)`（并经 `tekes_ui_app_host::settings_ui::settings_optional_caption` 原样导出）创建启用空白折叠且使用次要文字前景的 `TextContent::caption` 节点，保留真实 `TextContent` 与稳定 `ComponentId`，支持既有 `host.get_mut(id).component_mut::<TextContent>().set_text(...)` 原地更新。`SettingsRow::described`、`SettingsSummary::with_detail`、`SettingsSection::with_description`、`SettingsSection::with_footer`、`SettingsEmptyState` 提示、`SettingsRow::note` 空值槽与 `ActionBannerContent` 可选标题/说明统一遵循空白折叠，不硬编码 `56pt` 行高，不压制正常多行文本、标题或输入占位符。`StackContent` 在首、中、末位置的零尺寸折叠项不计入横/纵向 `gap`、弹性扣减或无效基线，并透传子项 `min_inline_width`；`GroupedFormRowContent` 在值槽为纵向堆叠时以首个非空子项对齐行标签垂直中心，行高完全由实际非空子项自然决定。

### N 级递归子菜单与工具栏只读进度圆环

- **通用 N 级递归子菜单**：`MenuEntry::Submenu` 支持任意层级递归与完整 `value_path` 派发。`Right` / `Enter` / `Space` 逐级展开，`Left` 仅关闭最深层子菜单并回到父项焦点，`Escape` 保持关闭整个菜单；指针悬停保留安全三角走廊与滞留判定。子菜单以父弹层外框为锚点并继承上层实际展开方向（初始默认向右，RTL 向左），仅在偏好侧视口空间不足时才翻转到另一侧，避免深层子菜单反向覆盖祖先弹层。
- **工具栏通用只读进度圆环**：新增 `ProgressRingContent` 与 `LocalToolbarItem::progress_ring(id, fraction, tooltip)`（`fraction` 归一化至 `0..=1`，非有限值归零），复用 `progress-track` 与次要文字表面 token，绘制圆环与等宽百分比（窄宽下仅保留圆环），无按钮底色、不可点击、不可聚焦，保留悬停 tooltip 与 `ContentRole::ProgressIndicator`（`0..=100`）只读无障碍语义，溢出菜单内退化为禁用只读状态项。纯图标 `LocalToolbarMenu` 保留 tooltip、无障碍名称与可读溢出子菜单标题（空白 tooltip 回退为 `"Menu"`）。

### 声明式按到达时间渐显文本（[#583](https://github.com/TekesApps/TekesUI/issues/583)）

普通文本（`TextContent` / `TextFieldContent::read_only_content`）与富文本（`RichContent`）共用 `tekes_ui_controls::TextRevealState`（`Default + Clone + Debug + Send + Sync`，无全局静态表）及 `.with_text_reveal(state)` 声明式 opt-in 渐显，静态文本默认关闭。时序与曲线集中定义在 `tekes_ui_motion::typing`（常规单簇 `230ms`、`0.16 -> 1.0`，批内按簇从头到尾轻度错峰 `10ms`/簇且整批上限 `85ms`；Reduced Motion `80ms`、`0.60 -> 1.0`、`0ms` 错峰，`arrival_smoothstep`），单实例活动范围上限 `64`、单段落活动 alpha 桶上限 `32`。新内容立即参与布局、选择、复制和语义；绘制阶段仅对可见且相交的活动字形簇改 alpha，保留富文本分色、代码块、中文、组合字符、连字与彩色 Emoji，历史恢复与非追加修订不重播，经 `ContentHost::repaint_current` 零重排推进并于结束后停帧。Gallery 真实评审入口为 `Components / Documents & code / Markdown` → `Playground`（`TEKESUI_GALLERY_PAGE=component-markdown/playground`）。详见 [按到达时间渐显设计契约](docs/design/text-reveal.md)。候选阶段保持开放，构建、测试、原生 GPU 像素、静止零空转与 AgentKit #203 验收由协调者统一执行。
