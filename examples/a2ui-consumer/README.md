# A2UI 1.0 离线消费端

示例使用本地模拟消息，覆盖工单表单、双向函数调用、多目录列表与错误回传。运行时只声明本地注册的目录。使用官方 Basic ID 的目标样例单独保存，用于核对协议形态，不代表已支持完整官方目录。

## 运行与导出

在仓库规定的共享构建窗口中，使用已注册的 SSD 和 `scripts/tekesui_build.py` 的 `build_lock()`、`environment()`，按以下 Cargo 参数运行。在仓库根目录执行，使用已有离线依赖。若使用已编译的消费端，可直接传递最后的程序参数。

```sh
cargo +1.95.0 test --locked --offline -p tekes-ui-a2ui-consumer
cargo +1.95.0 run --locked --offline -q -p tekes-ui-a2ui-consumer -- --verify-cpu
cargo +1.95.0 run --locked --offline -q -p tekes-ui-a2ui-consumer -- --export-official-target
```

- `--verify-cpu` 检查实际控制器、模板、动作与回执、草稿、模拟组字和滚动锚点。macOS 还检查 AppHost 内嵌路径。
- `--export-official-target` 输出 [三条目标流程](fixtures/official-target.jsonl) 的 16 条消息，保留每条的 `flow`、`schema`、`payload`。
- `--export-schema-cases` 输出独立的 31 项数组，含 7 份目录、12 个入站样本、4 份真实回执及 8 份数据模型。入站样本包括布局和目标目录拒绝探针。实际回放检查函数名、关联 ID、预期拒绝、成功值及删除后的模型。回放异常时命令失败，不输出部分数组。

## Schema 复验

将 `--export-schema-cases` 的标准输出保存为 `$CASES` 指向的 JSON 文件。以下操作只读本地文件。Python 校验沿用 [scripts/requirements-design.txt](../../scripts/requirements-design.txt)，复验环境为 Python 3.13.5、jsonschema 4.26.0 及其依赖 referencing 0.37.0。使用已有依赖环境时可直接运行 `python -B`。以下命令假定 uv 离线缓存已具备这些依赖。

```sh
uv run --offline --no-project --with-requirements scripts/requirements-design.txt python -B scripts/test-a2ui-schema.py
uv run --offline --no-project --with-requirements scripts/requirements-design.txt python -B scripts/check-a2ui-schema.py --exports "$CASES"
```

校验器总是检查 16 条目标记录。省略 `--exports` 仅查目标记录，传 `--exports -` 从标准输入读取消费端导出。校验失败时返回非零状态并报告记录编号和错误路径。示例程序和框架不依赖 Python。

[固定版官方 Schema](fixtures/official-v1/README.md) 通过本地 Registry 引用。Python 正则不支持官方使用的 Unicode 属性转义，因此读取后仅将组件 ID 和扩展名两处 XID 检查转为 Python 的 `str.isidentifier()`，采用解释器的 Unicode 版本。时间检查覆盖示例使用的带时区时间戳，不支持闰秒。目录 Schema 校验目录定义结构，组件行为另由运行时回放和 Rust 集成测试覆盖。

原生、离屏及实体输入的分层证据见[设计文档第 12 节](../../docs/design/dynamic-ui.md)。上述命令不打开窗口，也不验证真实键鼠、物理输入法或 GPU。

## macOS 实体输入法复验

在获准的原生窗口时段，使用已编译的 `tekes-ui-a2ui-consumer --native-ime`。此入口单独打开工单 AppHost 表单，不联网。只有该入口会在首次组字时注入一次本地模型更新。普通 `--native` 和离屏示例维持原行为。

1. 确认终端出现 `armed`，点击工单摘要框并确认已获得焦点。使用系统简体拼音和实体键盘输入 `pin`，先不确认候选。检查候选窗口仍在、组字没有被替换。终端应仅出现一次 `deferred`，其中 `markedIntact`、`remotePending`、`journalUnchanged`、`snapshotClean`、`outboundEmpty` 均为 `true`。此时快照只含模型更新，草稿仍是组字前的已确认值。
2. 按 Escape 取消组字，确认摘要变为“离线更新：核对工单摘要”。终端应出现 `resolved`，其中 `remoteValue` 为 `true`。再组字一次，确认不再注入更新。
3. 重启同一命令，重新组字，这次选择并确认一个中文候选。检查框内保留本地上屏文字，`resolved` 的 `remoteValue` 为 `false`。继续输入并确认第二个候选，确认没有第二次 `deferred`。
4. 两条路径的 `resolved` 均应报告 `journalAdvanced`、`snapshotMatchesEditor`、`pendingCleared`、`outboundEmpty` 为 `true`。出现 `failed`、缺少阶段或布尔值不符时保留阶段记录。探针只向标准错误输出阶段名和布尔值，不记录输入内容。

`ime_probe_programmatic_*` 单元测试通过相同的 `with_host` 路径发送程序化事件，另有普通模式对照。日志只能说明观察到了宿主组字状态，不能证明事件来自实体键盘。实体输入、候选窗表现和取消键行为须按上述步骤单独核验。
