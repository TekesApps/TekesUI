# Gold7：Design System 七项体验核对基准

记录日期：2026-10-16。用户明确将本轮讨论的七项优点命名为 **Gold7**，供以后设计、实现及验收核对使用。

Gold7 是目标与核对框架，不表示当前产品已经全部实现或通过验收。它记录用户本轮明确认可的方向；附件中的其他操作指令不会因此自动成为项目要求。

| ID | 优点 | 对用户的价值 | 核对规则与观察对象 |
| --- | --- | --- | --- |
| G1 | 温润的人文质感 | 长时间阅读更平静、亲近 | 暖中性色为主，陶土等经过调校的品牌色承担少量强调；在完整页面检查强调色比例、排版、留白与阅读感受，而非只看色卡。 |
| G2 | 四层微对比表面 | 层级清楚，界面安静 | 先用表面明度区分区域，再按需要补细边与阴影；浅色高层允许同色，但须通过位置、轮廓或投影保持层级可辨。 |
| G3 | 发丝细边与精密圆角 | 控件轻巧，嵌套更协调 | 细线随屏幕密度调整，必要边界和焦点仍清晰；圆角按组件角色分配，嵌套按几何关系校准；检查实际倍率下的渲染。 |
| G4 | 经过调校的交互物理 | 操作有响应，移动有连续性 | 按压、展开、吸附分别使用统一动效预设；连续拖动直接跟随指针；减少动态效果有对应降级；检查真实组件的接入与体验。 |
| G5 | 输入与滚动保护 | 减少误操作和阅读中断 | 输入法、建议菜单、手动滚动等用户意图优先；不误发送、不越级关闭、不抢阅读位置；核验草稿恢复和主动返回最新。 |
| G6 | 多模态与桌面交互 | 查看、拖动、分屏更顺手 | 保持缩放及阅读锚点，明确平移/分屏边界、捕获取消与恢复路径；关键动作有键盘或非手势入口。 |
| G7 | 独立组件、文档与预览 | 易理解、复用和调整 | 设计令牌、组件行为、示例、文档和可运行预览共同交付；业务组合不能只用静态示意或 planned 登记冒充实现。 |

## 核对方式

- 每项分别记录 **设计契约、代码接入、实际体验** 三层证据；规范存在、模型测试通过，不等于实际体验通过。
- 结果统一为 **通过 / 失败 / 未测 / 不适用**；不适用须说明平台或产品范围依据。缺实现应在代码层明确记为失败或缺失，不能用“已有规范”抵消。
- 颜色比较设计规律、语义配对、主题变化、叠色及对比度，不比较 HEX 是否相同。OKLCH 生成与透明叠色可以共存；技术机制应服务 Gold7 的最终视觉目标。
- “已有代码/设计选择”不能单独作为偏离 Gold7 的理由。无阴影、按压不缩放、中性焦点等都须根据目标体验重新评估，不作为永久豁免。
- 保留旧/新可比较证据；修改提案与用户已批准默认值区分。命名 Gold7 不自动批准某个新画面，不自动授予发布权限。
- 当前状态必须绑定实际版本及证据，不能把历史测试或本轮静态检查当作将来的实时验收结果。

## 后续核对记录模板

| ID | 设计契约：结果/依据 | 代码接入：结果/依据 | 实际体验：结果/证据 | 缺口或偏离原因 |
| --- | --- | --- | --- | --- |
| G1 | 待核对 | 待核对 | 未测 | 待填写 |
| G2 | 待核对 | 待核对 | 未测 | 待填写 |
| G3 | 待核对 | 待核对 | 未测 | 待填写 |
| G4 | 待核对 | 待核对 | 未测 | 待填写 |
| G5 | 待核对 | 待核对 | 未测 | 待填写 |
| G6 | 待核对 | 待核对 | 未测 | 待填写 |
| G7 | 待核对 | 待核对 | 未测 | 待填写 |

本轮来源核对见 [附件对齐报告](reference-alignment-20261016.md)。该报告保留当时的源码判断与测试范围；以后以 Gold7 重新检查实际状态。

## 2026-12-25 普通主题焦点验收

以 [#561](https://github.com/TekesApps/TekesUI/issues/561) 的 F1 柔和焦点和 [交互契约](../../design/source/interaction-contracts.json) 为准。原有 3.2∶1 下限沿用于旧实线。普通主题的 F1 使用 1pt、28% 不透明度的细边和 2.5pt、7% 不透明度的外晕。浅色使用黑色，深色使用白色。错误态按交互契约单独绘制。增强对比主题保持 2pt 实线、完全不透明、无外晕，并继续检查各层背景的 3∶1 下限和相对普通主题的提升。

审计按渲染映射在同一 `surface-1` 上分别合成细边和外晕。细边应比静止输入边框明显，比实线控件边框柔和。外晕应可见，且比细边淡。保留细边与控件边框的色差检查。详见[配色审计规则](../../.agents/skills/gold7-calm-audit/references/calm-budget.md)。控件截图应另记实际相邻背景、线宽与倍率。这些回归检查不能证明所有背景上的可访问性合规。

## 2026-10-17 精修边界

基础表面、正文、默认标签和分隔线保持独立的暖中性体系。消费者给出的红、橙、黄、绿、青、蓝、紫只用于推荐强调色候选，不把整页灰阶染成品牌色。候选 seed 与实际生成的动作底色、配对文字和浅强调色分开展示；消费者确认后才应用。推荐是设计选择，不是某种颜色唯一的数学解。

装饰容器的分隔线与必要控件边界不能混用。普通模式的装饰线按一个设备像素处理；必要控件边界、选中标记和焦点仍须可辨。需同时记录四边像素相位、抗锯齿峰值与积分覆盖；积分相同不等于实际观看时一样清晰。外接屏实看与 GPU 离屏测试分别记录。

Checkbox 的视觉方框与点击行解耦：桌面候选为 16pt 方框、6pt 标签间距、至少 24pt 命中行。单行整体居中，多行对齐第一行中心。标签使用正文/禁用文字语义，不得复用选中勾的 on-accent 颜色。此尺寸是本项目选择，并非附件规定的平台标准。

焦点结构已采纳附件的 2pt 独立外环及 2pt 可见间隔，并保留品牌独立的中性语义；输入编辑焦点、键盘焦点与错误边框分别处理。组件周围的绘制空间、滚动显露和真实祖先裁切仍需逐项验证。浮层没有阴影也须通过同色和复杂背景中的层级可辨性检查；若发生融合，需在共享 elevation 能力中修复，不能逐页补画。

| 动效用途 | 附件参考 | 当前输入 | 核对边界 |
| --- | --- | --- | --- |
| 按压即时反馈 | micro 60ms | press 70ms | 需真实组件接入后比较；10ms 差异本身不足以判失败 |
| 小范围状态吸附 | snap 120ms | geometry 120ms | 数字相同不代表消费者及职责相同 |
| hover / 透明度 / 阴影 | base 200ms | stateChange 150ms | 应按属性区分，不能全局替换一个数字 |
| 面板进入 | sheet 300ms | listExpansion 300ms | 展开与进入不是同一用途 |
| 低频环境转场 | ambient 450ms | expansion 500ms | 两者无直接对应关系 |

`StateTransition` 模型和 Motion 演示不能代替真实控件接入。统一过渡尚未接入真实 Button、Disclosure、浮层时，G4 代码层应记录缺失；需检查连续中断、反向切换、命中位置和 Reduced Motion 后才可确认体验。草稿恢复、主动返回最新、媒体缩放平移等缺口也必须保留，不能用规范条目或静态示意抵消。

机器核对入口为 `scripts/check-gold7.py`，它区分机械检查与评审结论；通过结论须绑定实际源码及证据字节。允许冻结未提交工作树的哈希清单，无需为取得检查通过而提交 WIP。性能工作本轮暂停，120Hz/8.33ms 不由设计检查代替验收。


## 2026-10-17 本轮验证收据

实现与证据保存在 [冻结工作树收据](../../design/reviews/gold7-20261017/receipt.json)。本轮维持 JSON → Rust token 投影、纯 Rust 运行时和现有组件范围；未提交、推送或发布。

- 6 个相关 crate 的 release 测试为 556 通过、0 失败、1 忽略；忽略项需要显式本地图标目录，不算通过。严格 Clippy、构建、格式、纯 Rust、Design System 与差异检查通过。
- 13 个品牌配置 × 4 个主题，12,688 组声明的颜色配对通过数值检查；99 个品牌独立的颜色角色保持一致。数值检查不代表任意叠色、显示器或实际可访问性体验均通过。
- 实际 GPU 离屏渲染 859 张：45 个组件的默认/窄窗口大字号、4 主题、1×/2×，另有真实指针打开浮层/选中 Checkbox、7 色系候选和全部品牌 Settings 组合。63 个真实 Gallery 事件输入场景完成。保留逐例几何、像素结果与选取的真实图片；完整原始渲染位于收据指向的 target 目录。
- Checkbox 16 组选中前后标签像素一致且可读；Chart 实际字形中心误差不超过 1pt；IconButton 加号双轴对称；Disclosure 展开前后核心标签字形位置一致。检查不是模拟 focus 样式的键盘验收。
- 原生窗口实际观察了 Checkbox 点击与 Space 切换、候选预览不提前应用、Dialog 的滚动拦截及 Escape 返回焦点。最终打包版本重新启动并检查了 StatusBadge 字体可读性，停留在 Theme & brand matrix。未保存原生截图文件，离屏图片与原生观察分开记录。

仍需后续处理：真实组件统一动效接入、焦点环与 elevation 的设计比较；草稿恢复、主动返回最新及媒体交互缺口；VoiceOver、真实输入法组合输入与屏幕实看。性能本轮暂停，CPU、掉帧与持续 120Hz/8.33ms 仍未验收。Gold7 的契约、代码、实际体验结论见 `design/behavior/gold7.json`，不因本轮测试通过而统一升级为通过。


## 全量差距清单与整改顺序

权威工作清单为 [Gold7 alignment JSON](../../design/behavior/gold7-alignment.json)，覆盖本文件七项原则下的全部 **23 条 requirement**。每项区分实现缺失、部分实现、已有实现待体验核验；具体修复另有独立状态和证据。历史冻结收据仍对应当时版本，不会覆盖成新版本的验收。

首批整改：独立动作按钮按 `BUTTON_CONTENT` 居中；搜索组合复用测量布局；焦点采用中性独立 **2pt 宽＋2pt 可见间隔**，错误边框仍保留；菜单自有滚动纳入宿主时钟与 Reduced Motion；导航搜索接收偏好；Split 取消闭环；组合输入期间保护提交。模型/离屏检查通过不能升级为原生体验已通过。

后续依次处理 Button 尺寸圆角角色、浮层专用 elevation、真实组件过渡、Split 受限尺寸恢复、草稿/outbox、显式返回最新和流式阅读锚点，随后按每个组件与组合页完成状态和交互核对。媒体缩放/平移仍缺实现，当前不新增组件的约束下保留明确缺口。性能按用户安排暂不测试；这些待办不标为“不适用”。

焦点结构已决定采用附件的 2＋2，颜色保持品牌独立的中性语义；普通 Panel 仍平面，浮层软阴影需要共享 renderer 能力。不能用几圈透明矩形冒充模糊投影。窗口画布当前沿用已确认的 `document-canvas → surface-1` 映射，与附件角色命名差异列入整页层级实看，不为追求同名而直接改变已确认背景。


### 首批整改验证

[首批收据](../../design/reviews/gold7-20261017/alignment-pass1/receipt.json)绑定本批实际源码与日志：571 项 Rust 测试通过、1 项既有本地图标全量测试忽略；严格 Clippy、构建、格式、纯 Rust、Design System 通过。Gold7 检查器及其 23 项回归通过；检查器会拒绝清单遗漏/重复、无证据提升体验结论、焦点退回单边框。

真实 GPU 的 4 主题 × 1×/2× 焦点图片共 8 张，核验外环与间隔、错误边框和标签像素共存。原生 Gallery 已重启，在 Search & filtering 看到居中的 Clear filter，并通过实际 Tab 操作显示独立焦点环。这只覆盖该窗口观察；物理 IME、VoiceOver、全部页面及显示器、持续动画和性能未由此验收。

所有修复保留为未提交 WIP，未推送或发布。清单中的 requirement 仍按整体剩余缺口保持 partial/missing/implemented-unverified；具体子修复的 verified-code 不能当成整条原则或原生体验通过。


### 焦点显露、浮层 elevation 与生产动效整改

焦点外延仍为 JSON 的 2pt 环＋2pt 间隔，显露时再保留一个物理像素的 AA 余量。组件本身的动作框不再充当焦点绘制 clip；文字与点击保持原内容可见框，焦点仍受真实祖先 viewport 限制。共享 `ScrollArea::reveal_focus` 用文档坐标显露目标，不通过放大 viewport 假装解决裁切；Menu 的测量、padding、滚动与绘制使用同一内框。

`design/source/layout.json#/elevation` 给 Menu/Popover 绑定 floating、Dialog 绑定 modal；普通 Panel 不加投影。浅深色均为两层，源自附件 DESIGN.md §2.5 的 shadow-sm/shadow-lg，角色分配与 CSS px→logical pt 的 1:1 是本项目的明确映射。blur_radius 采用 [CSS box-shadow 的 Gaussian 语义](https://www.w3.org/TR/css-backgrounds-3/#shadow-blur)，sigma 为半径的一半。渲染器新增独立 ShadowQuad，矩形用 Gaussian CDF 分解，圆角用 24 个横截面积分；不是几圈透明边框。JSON 按 front-to-back 编写，painter 逆序绘制在 surface 后方。shadow-ink 品牌独立，增强对比度关闭阴影并保留必要边界/遮罩。

Button、Switch、Disclosure 的实际接线、时长、失活、Reduced Motion 及后续缺口见 [组件动效接线](component-motion-integration.md#2026-10-17-生产接线)。本轮保持字体、品牌与中性底色，不增加组件，不运行 CPU/120Hz 性能测试。整套 Gold7 的体验状态仍逐项保留，不能把 GPU 像素检查解释为所有显示器/VoiceOver 已验收。


本批的 [源码与验证收据](../../design/reviews/gold7-20261017/alignment-pass2/receipt.json) 保留 743 项 Rust 测试通过、1 项既有可选本地图标测试忽略，以及严格 Clippy、Gallery 构建、纯 Rust、格式、DS、Gold7 23 项检查器回归和静态颜色检查日志。GPU 留下三种生产浮层 × 四主题 × 1×/2× 的 24 张图、真实控件起始/中间/结束帧 4 张及焦点图 8 张。首次整合时发现的 header prepass 与新焦点 gutter 不一致失败也保留，修正测量后重新运行完整检查。

最终 app 与本轮 Cargo 二进制核对一致；原生窗口观察了 Button 激活与左侧 Tab 环、Menu 方向键与投影、Dialog 居中动作与 Escape 焦点恢复、Switch 指针/Space，以及 Disclosure 点击展开/Space 收起。当前 Gallery 停留在 Disclosure。未把这些有限样本扩大为全部组件、所有屏幕、VoiceOver、真实 IME 或完整 Gold7 通过；性能保持暂停。

### 继续整改：浮层生命周期、Split 原生事件与阅读/草稿保护

本批仍为纯 Rust，不新增公开组件或导航入口。浮层停稳后的颜色、字体、尺寸和 JSON elevation 保持原值；`overlay_presence` 使用 JSON 的 150ms 标量透明度过渡，不增加位移或缩放。Menu/Dialog/Popover 关闭时立即结束命中、键盘占用并恢复既有焦点，绘制生命周期单独结束；重开承接当前进度，Reduced Motion 直接到终点。每个退场帧重新生成文字，不能跨帧复用旧 atlas glyph；页面卸载、上下文变化与无效布局清理旧呈现。Select、ComboBox、CommandPalette 继续复用真实 MenuView。

当前透明度逐图元应用，不是独立离屏层合成；背景、文字和阴影叠加的中间帧不等价于整体图层淡出。这是本批明确的渲染边界，静止端点不变；四主题真实 GPU 中间帧单独检查，不据此宣称已实现通用合成层。

Split 的 Gallery 适配必须接收真实 `Left Dragged`，不能用 `Moved` 模拟原生拖动通过测试。捕获中的拖动与释放跨入侧栏仍交给原组件；无按键移动揭示丢失释放时回滚，失活与无效布局取消。分隔条双击、获得焦点后的 Enter/Space 使用同一个均分复位入口。受限窗口与媒体平移的缺口分别保留。

既有 Text/ScrollArea 预览增加真实 Button 操作：`Append paragraph` 只追加确定性段落，`Return to latest` 显式开启跟随。初始仍显示文首；向上滚动、正文交互退出跟随，手动到达底部不会自动开启。追加与容器重排保留 UTF-16 位置及行内偏移；当前夹具是 append-only，不承诺任意替换或前插都能保持身份。阅读策略由应用适配层持有，生产 TextSurface/ScrollArea 不承担业务跟随策略。

既有 Forms & validation 可显式开启持久草稿夹具：启动时设置 `TEKESUI_GALLERY_DRAFT_FIXTURE` 为已有目录下的绝对 JSON 文件路径。默认不持久化，不扫描用户目录。真实输入与勾选写入同一原子快照，包含草稿、不可变 outbox 修订和按修订确认；`Resolve` 控制失败/成功，`Interrupt & recover` 重新打开存储。提交前先保存，旧修订确认不能清掉新输入，marked preedit 不作为已提交草稿保存。此为单写入者、本地模拟 transport，不声称真实网络服务或断电验收；单元测试显式使用临时目录，不受运行环境路径影响。

半径审计确认共享 Canvas/Panel/Floating/Dialog/Code 按角色映射；Row/Column 是独立 token，Column 使用较少本身不构成误用。历史 Showcase 明确是 Quality lab 的固定渲染夹具，应保留，不能误当成规范组件页的重复实现并删除。后续继续逐页原生排版、适用状态、物理 IME 与 VoiceOver 核验；媒体缩放/平移因“不加新组件”保留缺口。CPU、掉帧及 120Hz/8.33ms 本批不测。

本批最终验证见 [第三批收据](../../design/reviews/gold7-20261017/alignment-pass3/receipt.json)：全工作区 release 测试 **791 通过、0 失败、1 既有可选测试忽略**，严格 Clippy、release Gallery 构建、格式、纯 Rust、DS 和 Gold7 机械检查及检查器回归通过。新增浮层生命周期真实 GPU 图片为 **3 种浮层 × 4 主题 × 6 时刻 = 72 张**，包含退场前清空 atlas 后重建字形、祖先裁切及完全退出后无残留。保留首次整合时三项阅读几何失败日志；短窗口根据实测行高让出冗余标题，修复后重跑全套。

最终打包可执行字节与 Cargo 构建核对一致。原生窗口完成 ScrollArea 向上阅读后追加不抢位置及显式返回最新；Dialog 点击打开、Tab 焦点和 Escape 关闭恢复；表单真实输入、持久排队、中断恢复、同修订重试确认，并退出整个进程后重新启动，恢复 `Gold7 Studio` 与已确认修订。原生截图单独保留；Split 本批的完整链路由实际 Gallery 事件回归覆盖，尚未扩大为物理手势全面验收。最终 Gallery 停留 Forms & validation。未提交、推送或新增标签；0.1.0 保持原提交。

### 已有组件状态与页面逐项检查（第四批）

本批沿用现有 JSON 外观、组件和注册入口。45 个现有组件在 `gold7-alignment.json#/component_reviews` 分别登记实际提供的 Story、自动几何检查范围与未验收项；未实现的 planned 组件不冒充本批完成。几何扫描覆盖所有已实现规范入口及其已公布 Story：四主题、常规宽度/字号与窄容器/150% 字号。检查只证明场景存在及独立动作命中框不重叠，不能代替全部文字可读性、操作或读屏验收。

状态整改包括：失活 Button/Checkbox 拒绝新输入，Slider/Radio 无效布局结束旧状态，Switch 指针与空格独占激活，Radio 从真实焦点导航并使用禁用文字语义；Slider 步长舍入不会超出范围，极端有限范围仍生成有限几何。IconButton/Disclosure/Select 清理失效命中，Breadcrumb 内容缩短清理越界按压，Tabs 隐藏后取消捕获，Select 重开显露原选中项，Link 失活清理旧 hover。默认尺寸、字号、颜色与视觉 token 不作重调。

List/Tree/Table/Chart 的逻辑键盘目标与指针裁剪分开：有效屏外内容保留逻辑几何与键盘焦点，Home/End 等输入可由宿主显露；不输出屏外绘制或指针命中。Tree 的“可见”层级指已展开节点，不等于恰在 viewport 内。无效/零尺寸或卸载仍取消旧状态。集合页面的 Story tabs、Reset 等普通按钮继续使用通用焦点显露路径。

页面层使用共享测量行换行属性和边界动作，Settings 的连续控件跟随真实高度，Master-detail 的行高/滚动步长来自内容，Separator 在窄容器重新排布。文档自然底部由实际渲染反馈提供；固定 preview/编辑器 viewport 独立裁切，禁止用会改变活组件状态的试绘去测量。检查连续构建的 extent 稳定性及容器变宽后的回缩，防止日志留白反复把文档撑长。

Tabs/Menu/Dialog/Select 状态页直接构造生产视图；状态矩阵明确是视觉比较。矩阵局部借用静态呈现上下文，完整恢复宿主原有时钟和 Reduced Motion，不让每帧新实例反复从透明入场，也不改变真实 Playground 的动效。输入矩阵不再列出未接入的 hover/pressed；IconButton/Link/Disclosure 不再列不成立的 selected+hover。Radio 矩阵是一选项的实际组视图状态样本，三项互斥与键盘导航另由真实 Playground/事件测试核验。

只有 Button、Checkbox、TextField、TextArea、SearchField、Form、Settings、Async 保留当前有实际内容的 Edge cases；其余入口尚未提供专用边界 Story 时不展示同名 Playground。未给每个组件补齐所有专用状态页，不把“不提供”误报成全部状态已验收。历史渲染校准夹具仍保留。

另确认一个长期代码缺口：当前 macOS `TekesView` 只实现文本输入服务，没有把各个 Rust 控件映射成 role/name/value/children/focus 的 Accessibility 节点。系统 Reduced Motion/增强对比度偏好不等于 AX 桥接；该项应记录为实现缺失，后续接线后再作 VoiceOver 实验。物理 IME、物理显示器/倍率与全部原生组合体验继续分别留待核验。本批不运行 CPU/掉帧/120Hz 性能测量。

本批最终证据见 [第四批收据](../../design/reviews/gold7-20261017/alignment-pass4/receipt.json)：全工作区 release 测试 **819 通过、0 失败、1 既有可选测试忽略**，按本轮约束显式过滤两项 GPU/CPU 计时测试。严格 Clippy、Gallery 构建、格式、纯 Rust、DS、Gold7 机械检查及检查器回归均通过。68 个已实现规范入口共 **1704 组几何检查**，另有 **144 张重点页面真实 GPU 图片**；45 个组件分别登记范围。几何检查与实际事件回归分别留证，不互相替代。

最终打包可执行字节与 Cargo 构建核对一致，已启动最新 Gallery。原生窗口仅补充抽查 Tabs 与 Menu 状态矩阵的文字、状态及真实浮层显示，不能扩大为全部组件原生验收；当前 AX 树只有窗口及菜单，也没有因此宣称读屏通过。未提交、推送或新增标签；性能继续暂停。

### 适用状态、窄窗与大字号（第五批）

继续使用现有 JSON token，不新增公开组件，不改常规配色、边界和字体。基础状态矩阵按真实控件测量高度与 Caption 换行；Checkbox 使用完整标签行，补全 checked、mixed、pressed、focus-visible 与适用 disabled 组合。Field 样本是生产 FieldView 包裹真实输入；TextArea 使用连续的三行文本。扩展矩阵用生产 Slider、Switch、Link、Disclosure、IconButton 及 SegmentedControl，后者获得独立 states Story。生产 SegmentedControl 会保持选中项可用，所以 disabled 样本明确是禁用同组其他项，不伪造 selected+disabled。矩阵是视觉夹具，真实交互仍在 Playground。

真实 GPU 抽查发现并修正 Caption 测量角色与绘制不一致的截字、矩阵左侧焦点环裁切、分段控件误用单按钮 220pt 宽度上限。反馈组件中，窄 Banner/Toast 将关闭动作移到正文后；Tooltip/Popover 锚点按钮、说明、StatusBadge 网格及 EmptyState 按实际文案度量。受限浮层仍必须 clamp 到真实 viewport，不承诺 32pt 视口能完整显示其内容。

页面文档 bounds 与实际 preview viewport 分离：反馈内容不再被永久压在短 viewport 中，测量后的正文底部决定事件日志位置。Banner/Toast 回归通过真实滚动找到关闭按钮并发送指针按下/释放，检查模型关闭和事件。不能要求 Toast 关闭按钮恰在整个文档最底部仍可见，因为后面还有计时器、说明和日志；保留该首次失败并修正为可达性操作验收。CodeBlock/DiffView 的文字宽度扣除双侧内边距，测量和绘制一致，窄 CodeBlock 另保留真实 GPU 图。

新确认的待办：通用 Tab 顺序当前来自可见命中项，尚未有独立于指针裁剪的全页逻辑焦点注册；普通屏外动作仍需先滚动，再参与 Tab/点击。不能用测试直接设置焦点冒充已解决。集合方向键屏外显露与此分开；macOS 控件 AX 桥接、物理 IME、VoiceOver 和完整原生组合验收仍未完成。性能继续暂停。

第五批最终验证见 [收据](../../design/reviews/gold7-20261017/alignment-pass5/receipt.json)：全工作区 **827 通过、0 失败、1 既有可选测试忽略**；两项 GPU/CPU 计时测试按本轮约束过滤。严格 Clippy、Gallery 构建、格式、纯 Rust、DS、Gold7 机械检查和检查器回归通过。68 个已实现规范入口共 **1712 组几何检查**，**520 张完整页面 GPU 图及 1 张窄 CodeBlock 图**。其中只对重点图进行人工放大复核，不能把图片数量解释为每图均人工验收；页面 top/end 之外另捕获 Banner 所在中段。

最终打包与 Cargo 二进制核对一致。原生窗口缩至 720pt 宽（系统最小外窗高 512pt）、150% 字号，复查 Checkbox 状态页完整焦点环与文字；实际指针勾选、Space 再切换后标签仍在。Banner 通过实际页面滚动完整显示，指针关闭后事件日志出现 `banner: dismissed`。保留原生抽查前发现的焦点环裁切、截图夹具倍率误用和首次测试/Clippy 失败记录；修复后重跑。Gallery 保持运行，未提交、推送或新增标签；不宣称全套 Gold7 已完成。

### 第六批：完整逻辑焦点与剩余适用状态

本批把指针命中与键盘顺序分开。每次真实布局登记完整 frame、挂载状态、可用性及漫游分组；指针仍只使用裁剪后的命中区。屏外但有效的控件可参与 Tab，无效尺寸、卸载和禁用控件不参与。Tab 以注册的阅读顺序前进，选中项为空的漫游组回退到第一个可用项；DataTable 的表头与数据行是两个独立组。显露使用最后一次布局的文档原点，避免连续按键尚未重绘时重复计算滚动差值。

Gallery 的作用域顺序为搜索框、过滤结果中的侧栏当前项、页面，再回搜索框；Shift+Tab 对称反向。侧栏内用方向键漫游。Story 顶部操作与 Motion、Text、ScrollArea、Icon 搜索、品牌预览中的真实控件交接，局部末尾不再自行循环。可选择的只读正文允许键盘进入，静态文字不会冒充输入框。AppKit 编辑状态的 `insertTab:` / `insertBacktab:` 与普通按键走同一调度入口，组合输入保持原输入服务所有权。Dialog 保留模态焦点约束；非模态菜单的 Tab 关闭与继续移动另按组件契约处理。

适用状态补到 Toolbar、NumberField、ComboBox、Breadcrumb、CommandPalette、List、Tree、DataTable、Chart、Tooltip、Popover、Toast、Banner 和 EmptyState；反馈变体覆盖已有模型正式支持的种类。矩阵使用生产 view 与隔离 fixture，不改 Playground 模型、不登记交互命中，不将模拟 focus-visible 当作真实焦点测试。被动的 StatusBadge、Progress 不增加虚假的 hover/pressed。NumberField 数值使用完整槽位居中，保留原字号、尺寸与语义颜色。

本批保留首次全量失败与后续回归日志。修复固定高度推算造成的 TextArea 越界、Tab 退出未清理 Switch 按压、原生搜索与页面双焦点、ComboBox 指针输入漏同步逻辑 owner；恢复内部文本预览原有路由映射，原三条文本回归的路由与尺寸断言保留。原生放大复查还修复侧栏与文本预览的焦点环裁切，真实 ancestor viewport 与逻辑内容布局分开。性能验收仍暂停，不能据本批更新声称 AX、物理 IME、VoiceOver 或全部原生组合已通过。

第六批最终证据见 [收据](../../design/reviews/gold7-20261017/alignment-pass6/receipt.json)：全工作区 release 测试 **857 通过、0 失败、1 既有可选测试忽略**，按本轮约束过滤两项 GPU/CPU 计时测试。严格 Clippy、构建、格式、纯 Rust、DS、Gold7 机械检查及检查器回归通过。68 个已实现入口共 **1864 组几何检查**；38 个组件的 46 条状态/变体路由在四主题、两种窗口/字号与上中下滚动位置生成 **1104 帧真实 GPU 输出**，另保留既有页面与独立矩阵捕获。完整生成图留在 target，仓库存完整清单、哈希、检查日志与人工复核样张；仅重点样张经过人工检查，不能把数量当作每图人工验收。

原生窗口抽查 720pt 宽、150% 字号：Settings 正反 Tab、真实输入后的屏外动作显露；侧栏末项完整焦点环；Search 点击的单一焦点；ComboBox 指针输入、方向键提交及 Tab 关闭与后继；Dialog Tab 约束与 Escape 恢复；Motion 屏外按钮显露及 Space 激活；恢复后的单/多行文本预览与文末内部滚动。最终修复文本焦点环后再次打包，核对 Cargo 与 app 除签名元数据外的可执行内容一致，并原生复查四边环与底部布局。Gallery 保持运行，未提交、推送或新增标签；其余 AX、物理 IME、VoiceOver 及完整原生组合验收仍明确未测。

### Issue #245：文本框焦点边界与文本指针（2026-11-11；2026-11-22 契约对齐更新）

文本框保持单一原边界。普通 Light/Dark 与 Increase Contrast 四个主题下获得焦点且非只读/错误时，均统一使用 `border-focused` 语义色与 `c-focus-width`（2pt）单边界线宽，与 `crates/tekes-ui-controls/src/text_surface.rs` 及 `design/source/interaction-contracts.json` 保持一致；不额外叠加第二层焦点外环。错误状态仍优先显示错误色，不额外叠加焦点外环。文本光标仅由实际可见文本视口发布；hover 不取得焦点或修改插入点、选区、marked text。共享控件与 AppKit 指针接线的代码核验、原生外观及 IME/输入保护分别验收；本段不升级未运行的原生或 Gold7 体验结论。


## 2026-11-15 普通主题焦点明度收敛

用户在 AppHost Gallery 候选中再次指出 Search 聚焦边界过于突出。本轮把共享 `p-border-focused` 的普通 Light/Dark 明度收敛到接近必要边界的值（Light `#7C7C79`，Dark `#7D7D7A`），保留既有焦点强调线宽、错误优先级和高对比主题。初版与 `p-border` 完全相同，被既有 SplitView 状态预览回归检出：只改变颜色的焦点表达会消失。因此保留小幅色差，不能仅依赖部分组件的线宽变化。原失败与初版原生截图保留。这是共享主题值修正，不在消费者补颜色；最终明暗外观单独复验，未受影响的功能证据复用。

## 2026-11-17 普通主题低干扰带通预算与三级文字分层（Issue #345）

此前仓库对比度门禁仅设置单边下限且把 `tertiary-text` 在全部分支底面上一刀切卡在 `4.5:1`，导致普通主题主正文端到端对比度高达 `16.75:1–18.06:1`、Dark `surface-0`/`code-surface` 压到 `#0B0B0A` 引发暗底亮字眩光，且 Dark 下 `tertiary-text`（`#9F9F9B`）与 `secondary-text`（`#A3A3A3`）挤压同亮、状态色过曝。

本轮按 **方案 B** 在不改动任何 `*.schema.json`、Token 名称、Rust 公开枚举或冻结导入包的前提下完成以下收敛：
1. 新增项目级 `.agents/skills/gold7-calm-audit/`（带通审计脚本 `audit_gold7_calm.py`、`calm-budget.md` 及只读组件噪点扫描 `--scan-components`），为普通 `light`/`dark` 引入双边舒适区间（正文眩光上限 `13.5:1`、四级文字明度台阶、`dark` 基底防纯黑 `L_oklch >= 0.185`、状态色低饱和上限、暖中性色温护栏）与 `-ic` 单调性兜底。
2. 将对比度配对契约本地承接到 `design/source/contrast-pairs.json`（仅在普通模式下将 `tertiary-text` 放宽至静态底面 `3.5:1` / 瞬态与 Diff 底面 `3.0:1`，`action-quiet` 不可用态同步为 `3.5:1`），`light-ic` 与 `dark-ic` 保持 `7.0:1` / `3.0:1` 与原取色不变。
3. 调优普通 `light`/`dark` 表面阶梯、四级文字、边界/焦点、状态色及品牌派生 `targets`，并刷新对应锁定投影。

本段仅覆盖静态 Token 契约、品牌生成校验、Rust export/workspace 与离线 consumer CPU 场景测试；不声明新增真实物理 IME、VoiceOver 或性能验收。

## 2026-11-22 常规 UI 与 Gold7 全面审计基线（Issues #388–#395）

对 TekesUI (`v0.4.7`) 进行常规 UI 与 Gold7 全面审计（Figma 审计交付件：`https://www.figma.com/design/pU278AMFuXUVHTp5aupWI0`），并在独立分支 `token_table_gold7_audit` 上依次收敛以下 8 项 Issue：

1. **Issue #388 (P0)**：抬升 dark 模式下 elevated 交互填充（`p-button-hover.dark`、`p-button-pressed.dark`、`p-row-selection.dark`、`p-row-selection-hover.dark`），拉大 `p-segmented-track.dark` 与 `p-segmented-thumb.dark` 分离度，并将 `p-secondary-text.dark-ic` 与 `tertiary-text` 严格分层，保持普通主题低干扰带通与高对比单调性。
2. **Issue #389 (P0)**：Toast `Warning` 变体对齐 `status-running` 语义，并经由共享 `paint_notice_background` 与 `SurfaceKind::Floating`、`OverlayPresence` 纳入统一浮层投影与入退场寿命控制。
3. **Issue #390 (P0)**：`TooltipView` 通过 `"hint"` surface/text 角色解析与 `SurfaceKind::Floating` 获得统一浮层阴影（普通主题两层、IC 无阴影 + `border`）及 `OverlayPresence`；`ContentHost` 的 dwell-gated tooltip 调用 `settle_presentation(true)` 避免额外动画帧。
4. **Issue #391 (P1)**：对齐 `design/source/interaction-contracts.json`、本文档与 `text_surface.rs` 对 `TextField` 获得焦点单边框的 2pt `c-focus-width`（`border-focused`）契约，消除 1pt 过期描述。
5. **Issue #392 (P1)**：在 `paint.rs` 引入线性 RGB 颜色插值 `mix_rgba_linear`，将 `DialogView` 默认按钮归属 `"popover"` surface，并将 `DisclosureView` 标签与图标统一切换至 `"panel"` surface ink。
6. **Issue #393 (P1)**：为 `SegmentedControlView` 接入专用 `segmented-track`、`segmented-thumb`、`space-segmented-inset`、`c-segmented-radius` 与线性 RGB hover/press，并在 `Switch` 与 `SegmentedControlView` 上使用 `CornerRadius::concentric`。
7. **Issue #394 (P1)**：将 `design/source/motion.json` 的 `control_duration` 收敛为与 Gold7 动效表一致的 `press_feedback = 0.07`、`hover_feedback = 0.15`，并将 `ProgressTransition` 接入 `Checkbox`、`RadioGroupView`、`SegmentedControlView` 与 `TabsView`。
8. **Issue #395 (P2)**：校准 `design/behavior/reference-alignment.json`、`design/behavior/gold7.json` 与 `design/behavior/gold7-alignment.json` 中自 2026-10-17 起滞后的代码实现状态——G6 已有 `MediaViewerContent`/`Geometry`（`bitmap-images` feature）、G7 已有 `tekes-ui-macos-bridge/src/content_accessibility.rs` + `tekes-ui-platform-macos/src/accessibility.rs`（`NativeAccessibilityElement`）按控件 AX 投影，同步将治理记录如实更新为 `implemented-unverified` / `unverified`（而非陈旧的 `missing`/`fail` 或无冻结清单的 `pass`），并为 `test-check-gold7.py` 补全独立夹具隔离。

## 2026-11-23 全量组件边距与行高 Figma 对齐收敛（Issues #397–#405）

对 TekesUI（基于 `v0.4.9` 审计、合入 `v0.4.11` 交付分支 `delivery/menu-geometry-audit-v0.4.11`）依据 Figma 设计基准对全量组件的外边距、内边距、行高、热区与分隔间距完成专项审计与收敛（总单 `#397` 及领域子单 `#398`–`#405`，原开发分支 `menu_item_height_audit`）：

1. **Issue #398 (Menu)**：菜单项最低行高从 `36pt` 收敛为 `size-button-sm`（`28pt`）、行内垂直留白收敛至 `Spacing::Snug`（`6pt`）、弹出框内边距/行距统一至 `Spacing::Tight`（`4pt`）/`Spacing::Micro`（`2pt`），菜单分隔线收敛至 `4pt + 1pt + 4pt = 9pt`，并清理了 `MenuContent`/`Select`/`ComboBox`/`CommandPalette` 的重复菜单度量与硬编码 fallback。
2. **Issue #399 (Forms / FieldView / Selection / Scrollbar / Settings)**：修正 `c-checkbox-row-min`（`36pt -> size-row-height 32pt`）与表单行高（`Select`/`Checkbox`/`RadioGroup`/`Switch`/`Slider` 对齐 `32pt` 及 `size`/`spacing` token）；消除 `FieldView` 空消息垂直幽灵留白，收敛 Clear 按钮内缩圆角 `6pt`、滚动条 `32pt` 最小滑块高、`GroupedFormRowContent` `40pt` 行高与 `FieldPresentation::emphasized_form()`。
3. **Issue #400 (Collections)**：`ListView`/`TreeView`/`DataTableView` 默认行高收敛为 `32pt`、行距 `Spacing::Tight`（`4pt`）、公开 `with_compact`/`compact`（`24pt` 紧凑行）；对齐 `TreeView` `depth_indent` / `measure_rows` 缩进、`DataTableView` 单元格垂直内边距与 `Spacing::Snug` 列头排序间距、`KeyValueTableContent` `8pt/4pt` 内边距与 `24pt` 行高下限。
4. **Issue #401 (Reading & Diff)**：`RichContent::from_diff` 相邻 diff 行距收敛至 `Spacing::Micro * scale`（`2pt * scale`），对齐 `CodeBlockView`/`RichContent`/`MarkdownView` `space-relaxed`（`12pt`）代码块内边距、`SurfaceKind::Code` 背景与 `DiffViewRuntime` 的 `size-compact-row`/`Spacing::Regular`/`Spacing::Micro` 指标。
5. **Issue #402 (Numeric & Stepper)**：`NumberFieldContent` 步进热区提升至 `size-inline-action`（`24pt * scale`，窄容器夹紧至 `width / 3.0`）；`NumberFieldView` 与 `StepperContent` 消除 `48/198/80/36` 硬编码并按 `32pt` 按钮与 `Spacing::Regular` 间距自适应填充中心值槽。
6. **Issue #403 (Navigation & Tabs)**：`Link` 收敛为 `Spacing::Tight * scale`、`24pt` 单行高与 `Spacing::Micro` 焦点下划线净空；`Breadcrumb` 项内水平留白收敛为 `Spacing::Tight * scale` 与 `Spacing::Regular * scale` 换行间距；`Disclosure` 统一 View/Content 至 `16pt*scale` 图标、`28pt*scale` 行高、`6pt*scale` 图标间距与 `Spacing::Snug` 展开焦点净空；`Tabs`/`TabStripContent` 统一 `28/32pt` 行高、`6pt` 无关 DPI 漂移通道距、移除非工具栏尾随间隙并补齐 `compact`；`SegmentedControlView` 标签切换为 `ButtonTextAlign::Center`。
7. **Issue #404 (Overlays & Feedback)**：`DialogView` 的 `8pt` 视口边距、`16pt` 内边距、`12pt/8pt` 间距、`28/32pt` 按钮与动态最大高度全面对齐 `DialogContent`；`TooltipView` 收敛为 `8/4/6pt` 与 `24pt` 单行下限，`PopoverView` 消除 `120pt` 写死关闭宽；`ToastView`/`BannerView` 统一为 `size-dot`（`6pt`）、`size-row-height`（`32pt`）与 `280pt` 共享换行阈值；`EmptyStateContent` 默认零外边距并暴露 `with_max_detail_width`；`ProgressContent`/`SkeletonContent`/`BadgeContent` 切换至 `size-icon-small`（`12pt`）/`size-inline-badge`（`16pt`）/`Spacing::Snug` + `UiCaption` 行高下限。
8. **Issue #405 (Toolbar / Chrome / AppHost)**：`Button::measure_button` 计入 `leading_content_inset`；`ToolbarGroup` Plain 模式按钮对齐 `box_size`（`28pt`）并统一 `ToolbarContent` 外水平留白至 `m.inset`；收敛 `IconView`（`size-icon-standard = 16pt`）、`SplitView`（`stroke-rule` / `Spacing::Tight`）、`Chart::layout_with_text_scale`（`UiCaption` 全行高行距）及 `ChartView`/`MediaViewerContent`/`paint.rs` 过期 fallback；新增 `proposal::SIDEBAR_MIN_WIDTH`（`224pt`）并替换 `AppHost` `nav_width = 220.0`。

## 2026-12-15 表面层级、按钮体系与焦点语言精修（Issues #524–#526）

1. **表面阶梯与卡片轮廓（#524）**：将 Focus/Others/Settings 详情画布底面从 `surface-panel` 归位为 `document-canvas`（`surface-1`），拉大明暗双模式 `surface-0 -> surface-1 -> surface-2 -> surface-3 -> surface-popover` 及 `c-settings-group-ground`、`row-selection`（浅色侧栏 `>= 1.30:1`）、`button-hover`、`separator`、`c-segmented-track/thumb` 分层，提升暗色 `primary-text` 可读性（保持 `<= 13.5:1` 无眩光上限），并为 `PanelContent` 绑定浅色低噪 `elevation.levels.card` 环境投影与外框细边。
2. **按钮层级与对齐（#525）**：新增 `ButtonVariant::Secondary`（独立静息面 + 细边轮廓）、`ButtonVariant::Destructive`（内联危险浅红面 + `status-failed` 前景）与 `ButtonVariant::DestructiveSolid`（不可逆确认实心危险按钮，受安全默认校验保护）；抬升 `action-quiet` 静息文字至 `primary-text` 以明确区分可用/禁用态；为禁用 `action-primary` 增加 `button-disabled-ground` + `separator` 弱容器；修复无边框左对齐 `Quiet` 按钮多余水平内缩及 `Button::paint` 全分支内容对齐。
3. **柔和输入边界与品牌派生焦点光晕（#526）**：为普通 `light`/`dark` 引入独立 `input-border`（未聚焦约 `1.6–1.7:1`）同时在 `light-ic`/`dark-ic` 严格保持 `>= 3:1` 必要边界；普通主题焦点环升级为基于 `accent-outline` 的 1pt 清晰焦边 + 3pt 半透明柔和外光晕（约 38% alpha），增强对比度主题严格保留 2pt 不透明高对比 `border-focused` 焦点环；为 `TextSurfacePresentation::Content` 增加容器代管焦点（`delegate_focus_ring`）与独立同心圆角净空焦点。

### 未启用提案与边界说明

- `design/behavior/reference-alignment.json` 中仍声明了尚为设计提案或未接入主线运行时的项目：planned consumer recipes（`chat-thread`/`diff` 等组合配方）、`density_profiles`（`conversation`/`workbench` composer 圆角提案）以及 `optional_capabilities`（`audio`、`scroll_fade`）。字体排版尺度与中性品牌在真实多页面下的阅读观感、以及未列入本轮 8 个 Issue 的控件细节，仍需真实物理屏幕评审。
- 本轮不声称任何物理显示器目视、真实 GPU 逐帧体验、物理 IME 组合输入、VoiceOver 实机读屏或 120Hz/8.33ms 性能已通过；全部 `experience` 与 `native_acceptance` 状态维持 `unverified`，作为独立后续验收阶段保留。
