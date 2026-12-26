# 命令响应链

实施追踪　[TekesUI #577](https://github.com/TekesApps/TekesUI/issues/577) · [TekesAgentKit #186](https://github.com/TekesApps/TekesAgentKit/issues/186) · [Tekes #117](https://github.com/TekesApps/Tekes/issues/117)

**状态**　候选设计。按下方验收表逐项记录实现和运行证据。现有 [AppHost 架构](app-host-architecture.md)、[平台边界](../platform-boundary.md) 和 [Gold7](gold7.md) 继续生效。

## 从用户操作开始

用户在搜索框里按删除，操作只涉及搜索文字。即便没有可删的字符，也不能删除背后选中的文件。用户在输入区按保存，只有当前窗口有明确的可保存文档时才执行。只读预览没有保存能力。菜单、快捷键、工具栏和辅助功能对同一目标给出的结果应一致。

采用 [UIKit 的响应者顺序](https://developer.apple.com/documentation/uikit/using-responders-and-the-responder-chain-to-handle-events) 和 [AppKit 的目标选择](https://developer.apple.com/documentation/appkit/nsapplication/target%28foraction%3Ato%3Afrom%3A%29)、[菜单校验](https://developer.apple.com/library/archive/documentation/Cocoa/Conceptual/MenuList/Articles/EnablingMenuItems.html) 思路。平台知道原生 first responder，TekesUI 补足同一原生视图内部的逻辑焦点和作用域。只解析语义命令，保持现有指针命中、拖拽捕获、焦点遍历、文本输入与滚动机制。没有全局事件总线。

## 一次操作的路径

1. **平台先处理输入。** 当前 key window 接受键盘命令。原生文本系统处理 marked text、候选、编辑 selector 和系统保留快捷键。已消费的事件到此结束。组合期间保护提交、取消、关闭和保存，菜单和快捷键相同。既有文本按键分派和防重机制继续负责文本编辑。
2. **确定作用域。** 模态层截断背景链。Esc 依次处理预编辑、最内层弹出内容、对话框和当前作用域，每次只退一层，关闭后恢复仍挂载且有效的原焦点。焦点容器按实际输入焦点确定，与布局中的 Focus 栏、键盘切换顺序、悬停或最后一次点击无关。
3. **无显式目标。** 从焦点组件沿挂载父链进入 ContentHost、所属逻辑 Container、Window、Application。没有子焦点时从最近有效作用域开始。每个节点只访问一次。Window 可以按命令委托已登记的活动文档，须同窗、可见、有效且唯一确定。歧义时禁用。不能按面板名字、显示次序、任意回调或遍历可见兄弟来猜。Application 只接收允许跨窗口使用的应用命令。
4. **有显式目标。** 行菜单和辅助功能动作绑定实际对象及其所属作用域。工具栏项声明跟随焦点、绑定所有者或由窗口负责。右键 B 时即使选中 A 也只操作 B。目标失效立即停止。常驻的“切换导航”由窗口控制可见性，导航隐藏时仍可用，搜索和分组可随容器隐藏。注册来源、显示条件和执行目标分别定义。
5. **查询后执行。** 解析命令标识、来源、窗口、有效作用域、可选目标。同一入口返回目标及状态，并可附带标题、勾选与禁用原因。查询只读、可重复，不能改变焦点、取凭据、发网络请求或同步等待子进程。依托挂载身份、焦点代次和实际活动文档校验，避免永久保存组件引用。普通原生菜单点击按当下有效上下文重新查询，已绑定对象的操作须核对原对象。执行前再次校验，发现卸载、范围变化或绑定过期就取消并刷新。一次输入最多调用一次处理器。执行失败保留原错误，不能继续向父级重试。

| 当前节点答复 | 解析行为 | 菜单与执行 |
| --- | --- | --- |
| Unsupported | 仅在允许范围内向上寻找 | 链尾无人支持时禁用 |
| Disabled | 本层拥有命令，停止 | 保留可理解的标题，灰显，程序调用也不执行 |
| Enabled | 选定本层，停止 | 按最新有效状态执行一次，成功或失败均结束 |

产品可以省略从未提供的命令。Tekes 只读工作区沿用单个 File 菜单并省略 Save，直接快捷键和程序分派仍须校验。支持文档保存的宿主保留 Save 并随状态启用或禁用。

只对声明的命令查询。未声明能力的旧通用回调仍可响应原来的定向调用，不能据此开启 Save。每次查询成本随焦点路径深度增长，不扫描 transcript。普通控件无须实现所有命令。远端 Container 仅使用现有协议已声明的能力与有效实例身份。能力未知、断线或实例替换时禁用已绑定操作，拒绝过期回执。本轮不增加 IPC 往返、传输协议或权限。

## 各层职责

| 所属层 | 负责 | 约束 |
| --- | --- | --- |
| TekesUI 平台桥 | key window、原生编辑与输入法优先级，映射菜单验证、键等价和系统动作 | 保留 AppKit first responder 和系统编辑体验，一次动作只送一路 |
| TekesUI 控件与 ContentHost | 挂载路径、焦点代次、选区、只读、局部命令及弹层边界 | 不持有产品状态，不为按键复制一套命令系统 |
| TekesUI AppHost | 通用状态和解析、有效容器、文档委托、窗口及标签页关闭、工具栏与菜单接入 | 没有 Agent、Artifact、项目、Settings 草稿等领域判断 |
| TekesAgentKit | 声明具体内容的能力和处理器。预览只读，Composer 的发送条件与 Transcript 的选区由对应组件维护 | 没有原生窗口、产品导航或文件写权限推断 |
| Tekes | 组装应用命令、活动工作区、设置返回与未保存保护、本地化和应用生命周期 | 委托当前宿主，不再按面板 id 自建分派。Kernel 和 harness 不参与 UI 路由 |

## 首批接入和验收

本轮交付通用查询和执行路径，先贯通 Save 与 Close，验证原生编辑、输入法、显式目标和模态隔离。保留旧接口兼容性。进一步迁移领域命令按实际需要逐项接入。只读预览继续只读，不引入新文件写入功能。

| 操作与状态 | 预期及证据 |
| --- | --- |
| 同一命令子级不支持、禁用、启用、执行失败 | 依次能上行、截断、执行一次、原错误一次。记录各级调用数，查询零副作用 |
| 保存菜单和 ⌘S，输入区有焦点，测试文档使用任意 id | 显式活动可写文档各保存一次。只读预览、未声明、隐藏、目标不明、非活动窗口和预编辑均无写入。换窗、卸载和重挂后旧绑定失效 |
| ⌘W 与 File 菜单 | Settings 先执行返回和草稿保护，否则按既有规则关可关闭的当前标签，再由平台关窗口。标题与动作一致，拒绝后不穿透 |
| 行菜单、工具栏、多个窗口 | 显式目标不随焦点漂移，隐藏常驻项的来源仍可重开导航。另一个窗口、已关弹层和旧远端实例均收不到命令 |
| 文字选区、中文输入、弹层与 Esc | 复制、剪切、粘贴、删除、撤销遵守原生选区和只读规则。候选确认不发送，逐层取消不关闭背景；切换回来可继续输入 |
| 长历史与重复菜单校验 | 无同步 I/O，无整树扫描或逐键重建。与输入性能用例共同回归 |

验证分别记录设计契约、代码接入和实际体验。单元测试用计数处理器覆盖失效和错误分支。接入测试贯穿当前窗口和真实消费者。macOS 用隔离数据核对原生菜单状态、快捷键、焦点恢复及实际结果。保留未验场景，模拟事件不能代替真实输入法。诊断只记命令、范围、状态、调用次数与耗时，禁止记录正文、路径和凭据。

## 候选接入指南

- **控件**通过 `ContentHost::register_command_responder` 绑定已挂载节点。保留返回的挂载身份供显式操作使用。命令支持与执行分开声明，卸载或注销时撤销绑定。结构索引只提供路径，折叠、禁用和模态状态仍须实时检查。
- **容器**用 `LocalContainer::command_responder` 声明命令。仅需在焦点离开后继续作为窗口文档时，才调用 `.document_commands([SAVE_DOCUMENT_COMMAND])`。多文档宿主由窗口维护 `HostedWindow::set_active_document`。切换文档时同步更新，关闭时清除。普通标签与只读预览不应自动成为可写文档。
- **调用方**使用 `HostedWindow::resolve_command` 查询，操作时调用 `dispatch_command`，处理 `Executed`、`Blocked` 和执行错误。显式操作用当前窗口的 `window_id()`、`panel_instance()` 和组件挂载身份构造 `ExplicitCommandTarget`。窗口或容器重建后不复用旧值。应用只通过 `AppWindow::on_application_command` 声明应用级命令。
- **原生菜单**通过显式语义入口向系统 File 菜单增加命令：`App::with_file_menu_items`、`Window::set_menu_bar_with_file_items`、`Window::update_menu_titles_with_file_items` 及 `MenuBar::validate_with_file_items` / `commands_with_file_items`。`Menu` 与 `MenuBar` 保持原有公开字段，完全兼容既有结构体字面量。安装、本地化更新和换窗均保留单一系统 File 及 New Window / Close，且**绝不**按标题匹配或重解释任何名为 `"File"` / `"文件"` 的自定义顶层菜单。

可运行回归位于 [ContentHost](../../crates/tekes-ui-controls/src/composition/host.rs) 和 [AppHost](../../crates/tekes-ui-app-host/src/window.rs)。重点核对 `command_chain_three_state_and_inactive_retained_subtree`、`explicit_target_modal_overlay_and_unfocused_window_barriers`、`save_document_disambiguates_multiple_docs_and_respects_read_only_focus`、`close_command_menu_and_shortcut_stay_unified_with_barriers` 及 `remote_process_panel_command_query_dispatch_and_failed_isolation`。各平台实测和已知缺口以关联 Issue 为准。
