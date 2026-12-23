# Convo 交互协议 v2

Convo 把对话中的步骤、输入和结果做成可反复打开的工具。本文说明 Windows 版 0.3.0 怎样接收组件、处理对话中的页面修改，以及怎样通过 MCP 和模型接口交互。先看[工作流程](ARCHITECTURE.md)或直接运行 [Python Agent](../examples/agent.py)。

## 一个可交互的画布

一行一个 UTF-8 JSON 对象，建议每行末尾加 LF。以下内容可以直接粘贴到 Ctrl+N 的“粘贴 NDJSON”输入区。也可存为 `form.ndjson`，拖到 Convo.exe 上打开。文件模式用本地 `echo` 动作。Agent 模式将同一个动作交给连接的客户端。

```ndjson
{"id":"card","parentId":null,"type":"card","props":{"title":"项目登记"}}
{"id":"name","parentId":"card","type":"field","props":{"label":"项目名称","bind":"/project","placeholder":"输入名称"}}
{"id":"notes","parentId":"card","type":"field","props":{"label":"仅本地备注","inputType":"textarea","bind":"/note"}}
{"id":"send","parentId":"card","type":"button","props":{"label":"提交","actionId":"echo","confirm":"提交项目名称？","context":{"project":"@path:/project"}}}
```

1. 解码器保存不完整的字节和行。它接受跨 UTF-8 字符的分片、BOM、CRLF 以及末尾无换行的完整对象。空行忽略。半行只显示在文字流中，正常结束时才冲刷尾行。
2. 节点的 `id` 为非空字符串，最多 128 个 UTF-8 字节，`~` 前缀为引擎保留。`parentId` 为容器 ID、null 或省略。子节点可先到。结束时仍找不到父级的节点会提升到根并附上错误。循环引用、超深嵌套和把容器改成叶节点导致子树丢失的更新会被拒绝。
3. 每个有效 ID 对应一个节点。重复发送时以完整新定义替换，未发送的属性不会合并。保留同父级顺序和原子树。若要移动，发送新的 `parentId`。单行解析失败、类型未注册或属性错误会产生 `error` 占位，后续行继续。
4. `bind` 是本地扁平键，`/a/b` 与 `/a` 互相独立。推荐 `/project`，兼容 `@command:project`、`@command:/project`。单行文本、多行文本和下拉框都编辑文本，可以共用同一路径。用相同的 ID 和绑定切换为数字、日期或日期时间时，当前值须为空或符合目标格式，其他共用此路径的控件也须兼容。把数字改为开关等不兼容的更新会保留原节点和草稿并报告错误。
5. `context` 顶层的 `"@path:/project"` 在点击时解析，普通值作为常量。原生动作要求被引用的控件已经挂载。孤立节点、悬空引用和已移除字段不能发起提交。确认框展示此次快照。编辑、选择和勾选均只修改本地数据。用户确认后按钮进入忙碌态，动作完成或中断后恢复。响应继续走相同解码器。

### 在追问中修改表单

假设成绩卡片下已有手填的考试名称和科目。追问时只需发这两行，保留原来的 `id`、`parentId` 和 `bind`，写出完整的新 `props`。

```ndjson
{"id":"exam_name","parentId":"exam","type":"field","props":{"label":"考试名称","bind":"/exam_name","inputType":"select","options":["月考","期中","期末"]}}
{"id":"subject","parentId":"exam","type":"field","props":{"label":"科目","bind":"/subject","inputType":"select","options":["语文","数学","英语"],"value":"数学"}}
```

- 原 ID 在原位置替换。新增 ID 并共用相同绑定会多出一个同步编辑的控件。换成独立字段时使用新的绑定。
- 下拉框遇到空字符串或 null 时，使用指定的默认值。未指定时选第一项。默认值必须在选项中。已有非空值优先，即使它来自手填、旧版选项或历史回填。菜单用「保留原值」标记列表外的当前值，用户改选后标记消失。原值可直接确认保存，不会写入控件定义、选项或模板。
- 保留本机保存按钮的 ID、`context` 列名和路径、`required`、`clearAfterSave` 以及视图的 `sourceId`，以便继续读取原记录。修改控件本身不会重写历史记录。
- 增加需要保存的字段时，同时更新保存按钮的 `context` 和相关视图。已有记录不会被新字段的默认值改写。
- 本轮结束后检查组件引用。如果部分修改未通过，已通过的组件仍可用。桌面对话会列出错误，可点「修复本轮」或直接追问。下一轮会收到此前的指令和最多 8 条针对模型输出的校验提示，每条最多 180 个字符。修正相同 ID 后，画布会移除对应错误卡。模型在同一轮内修正时，最终校验会排除已修好的错误。原始流保留历史错误计数。未完全生效时，对话会标注模型原文和实际校验结果。

### 同页删改

在模型普通追问中，宿主用 `CURRENT PAGE` 提供当前页的部分结构。模型生成过的组件可带简短标题，手工内容、插件展开和历史快照默认不附加。历史页可经「附页面结构」授权提供 ID、类型和父级，或经「附表单结构」提供本机表单地址。字段值和记录不属于这些附件。用户询问现有工具时应直接以纯文字回答，回答留在对话区。

同 ID 节点仍是完整替换。要求移除或调整布局时可使用两种操作。以下示例将预警框从板块区移到大盘走势前，再移除原板块和剩余子组件。

```jsonl
{"id":"alert","parentId":"market","type":"move","props":{"beforeId":"trend"}}
{"id":"sectors","parentId":null,"type":"remove","props":{}}
```

- `move` 保留原属性和子树，必须指定 `parentId`。移至顶层时用 `null`，省略 `beforeId` 时排在目标容器末尾。可以先创建新容器。
- `remove` 移除整个子树。用户要求精简文字时，将已有文本节点的 `text` 改为空也可移除。无需用空节点占位。后续完整定义同 ID 节点会取消此前对它的移除。
- 宿主先处理移动，再执行移除。这组操作在响应结束时一起校验。错误、取消、断流、引用失效、越界操作或试图清空全页时不提交这组操作。普通节点仍按行更新。已保存记录保留。
- 最近一次成功删改可在对话区或「…」中撤销。新一轮修改后撤销入口可能失效。整页重设计、独立生成追加、按钮动作、MCP、粘贴和插件导入不解析这两种操作。

### 清空与重新设计

连接模型后，在当前页面输入「先清空这个报表重新设计」，或用「… → 重新设计本页…」补充要求后发送。模型收到 `FULL PAGE REDESIGN` 时应输出完整的新页面，包括父节点、所需字段、保存按钮和数据视图。新页面从空白结构开始，旧组件地址只供参考。宿主在校验结束后切换，原页面、草稿和已保存的记录可从历史打开。新页面使用独立的本机数据。重设计中断、仅收到文字说明、节点错误或引用无效时保留原页。

只输入「清空这个报表」会在本机打开空白页。以上操作均不删除 SQLite 记录。局部调整如「清空报表中的得分」或「重新设计科目选项」仍是普通追问。模型输出、按钮动作、粘贴内容和独立追加不会触发整页切换。

### 白名单

原生端通过 Rust 枚举和属性校验，网页端通过 Zod。显示内容按文本处理。`ui_catalog` 返回 26 个基础组件模板、向 Agent 开放的插件目录和生成约定。下表列出 20 个基础类型。插件、本机保存动作和数据联动由 Windows 原生引擎提供。

| 类型 | 常用 props |
| --- | --- |
| `card` | `title`、`subtitle`、`tag`，可接收子节点 |
| `row` | `cols` 取 1–4，可接收子节点 |
| `divider` | 可选 `label` |
| `text` | `text`，`variant` 可取 body、h1、h2、agent、muted。h1 支持 `subtitle`、`actionLabel`、`actionId` 和 `context` |
| `metric` | `label`、`value`，可加 `delta`、`tone` 及数字数组 `spark`。使用 `aggregate` 时可从 `context` 或 `sourceId` 和 `column` 计算数值 |
| `chart` | 1–120 个 `data` 点，每个点含 `label` 和数值 `value`，可加 `previous`。`chartStyle` 为 `line`（默认）或 `bar`。支持 `unit`、`legend`、`compare`，整个序列均带 `previous` 才显示对照。也可用 `sourceId`、`x`、`y` 读取已有数据 |
| `table` | 1–100 个文本列名。静态表的 `rows` 最多 200 行，每行标量单元格数量须与 `columns` 一致。原生端引用 `sourceId` 时列名须匹配数据源，省略 `rows` 或传入空数组 |
| `list` | 最多 200 个 `items`，文本或 `{"text":"复核","done":false}`。指定 `bind` 后可勾选 |
| `kv` | 最多 100 个 `{"k":"姓名","v":"张三"}` 组成的 `items` |
| `progress` | 0–100 的 `value`，可加 `label`、`tone`。`aggregate: "completion"` 和指向开关的 `context` 可实时计算完成度 |
| `badge` | `text` 和可选的 `tone` |
| `avatar` | `name`，可加 `subtitle`、`badge` |
| `alert` | `message`，可加 `tone`，如 success、warn、danger |
| `quote` | `text`，可加 `author` |
| `timeline` | 最多 100 个 `items`，含 `title`，可加 `time` 和 `desc` |
| `field` | `label`、`bind`，`inputType` 支持 input、text、textarea、number、select、date、datetime。可加 `value`、`placeholder`、`tooltip`。select 需 1–80 个字符串 `options`，number 支持 `min`、`max`、`integer`。日期可设 `autoFill: "today"`，日期时间可设 `autoFill: "now"`，与 `value` 互斥。兼容 `type: "input"` |
| `toggle` | `label`、`bind`，布尔默认值 `value` |
| `button` | `label`、`actionId`，可选 `context` 和 `confirm`（布尔值或文本） |
| `tooltip` | `text`，可加 `label` |
| `error` | `message`。显式 error 组件为有效节点，解析错误计数单独统计 |

### 动态组件与限制

- 同页优先复用 ID，更新时发送该节点的完整属性，新增组件使用新的 ID。可用 `{"id":"tool1","type":"card","props":{"templateId":"expenses"}}` 直接调用公开模板。通过 `tool1.save` 引用其保存按钮。相同模板与实例 ID 的重复声明保留已有组件和草稿。
- `save_local_form` 在确认后把 `context` 引用的字段写入本机 SQLite。`required` 和 `clearAfterSave` 按 `context` 列名指定必填项与保存成功后重置的字段。此动作不经模型或 `ui_events`。同页的 `sourceId` 可引用保存按钮或原始静态表格。`scope` 可取 `recent`、`thisMonth` 或 `all`。按日、月或类别汇总的图表使用 `bucket` 和 `aggregate`，具体字段与完整示例见[模板插件](PLUGINS.md)。
- 通过“添加组件”选择模板和父容器，也可粘贴多行定义。重复 ID 可以原位编辑。插入动作使用独立行边界，保留模型正在发送的半行。
- “存为模板”保存组件定义以及定义里显式填写的默认值。默认目录为 `%LOCALAPPDATA%\Convo\templates`。设置 `CONVO_DATA_DIR` 后默认使用该目录下的 `templates`，显式 `--templates DIR` 优先。手动添加 UTF-8 `.ndjson` 文件后重开编辑器。模板要求非空、ID 唯一、父子完整，文件上限 256 KiB，最多加载 64 个。遇到 ID 冲突会为整份模板分配新 ID 并改写父引用，保留绑定路径。需要两份独立表单时也要修改 `bind` 和 `context`。
- 每行最多 64 KiB，每张画布最多 1024 个业务节点、1024 个绑定，树深最多 16。超限后共用一个额外的错误占位。原始流保留最近 600 行且最多 2 MiB，顶部计数为累计值。编辑器单次粘贴限制 1 MiB，CLI 文件上限 16 MiB。单个动作最多 100 个参数。
- `--file view.ndjson --validate` 只检查，不创建窗口。退出码 0 表示通过，1 表示发现无效节点或跨节点引用问题，2 表示启动参数或配置有误。Windows GUI 程序的标准输出请用管道接收。

## 方向一　Agent 控制桌面

用右上角“…”里的“复制 MCP 配置”生成配置，或在 PowerShell 中运行 `.\Convo.exe --mcp-config | Out-String`。客户端配置的常见结构如下。合并到现有配置时只增加 `convo` 项，保留已有服务器。

```json
{
  "mcpServers": {
    "convo": {
      "command": "D:\\Apps\\Convo\\Convo.exe",
      "args": ["--mcp"]
    }
  }
}
```

每个客户端启动的子进程拥有一张独立画布。`--mcp --compact` 启动小窗，`--mcp --bar` 启动指令条，`--mcp --headless` 仅用于无窗口校验。stdin / stdout 使用 UTF-8、每行一条 JSON-RPC 2.0 消息，单条输入上限 2 MiB，节点文本中的换行通过 JSON 字符串转义。关闭 stdin 会结束该实例。支持 initialize、notifications/initialized、ping、tools/list 和 tools/call。协议版本支持 2025-11-25、2025-06-18、2025-03-26、2024-11-05。

| MCP 工具 | 关键参数 | 行为 |
| --- | --- | --- |
| `ui_catalog` | 无 | 读取基础组件、公开插件 `plugins`、节点约定与生成指南 |
| `ui_begin` | `title?`、`mode?`、`ordered?`、`ifEpoch?`、`promptSeq?`、`requestId?` | 创建流，返回数值 `streamId`。主动展示默认 replace，回复指令或动作默认 append |
| `ui_push` | `streamId`、`chunk`、`seq?` | 追加 NDJSON 文本分片，可包含半行或多行 |
| `ui_end` | `streamId`、`lastSeq?`、`ok?`、`message?` | 正常结束时处理最后一行，失败时丢弃截断尾部。可附反馈文案 |
| `ui_present` | `ndjson`，可选 `title`、`mode`、`ifEpoch`、`promptSeq`、`requestId`、`ok`、`message` | 在一次调用内完成一批节点 |
| `ui_snapshot` | `includeNodes?` | 返回状态、计数、可选节点与本轮结束后的 `issues`。不返回运行时草稿 |
| `ui_events` | `after?` | 按序号查询最近 64 条显式操作。下一次传回 `cursor`，按 `oldest`、`missed`、`reset` 判断是否需要重新同步 |
| `ui_cancel` | `streamId`、`requestId` 或 `promptSeq` | 取消指定流、动作或等待首包的指令。至少一个 ID，所给 ID 均须匹配 |

工具成功时从 `structuredContent` 读取 JSON，也提供 `content[0].text`。先检查 `isError`。节点级问题通过 `errors`、`state` 和错误占位体现。`nodeCount` 为已挂载节点数量，`pendingNodes` 为尚未挂载的节点数，`received` 统计已处理的非空记录，插件按展开后的行数计算，`partial` 表示有半行。请把大批次分为较小的 `chunk`，避免超过 RPC 帧限制。

### 最小调用顺序

下表每行对应一次 `tools/call` 的 `name` 和 `arguments`。假设 `ui_begin` 返回的 streamId 为 1。

| name | arguments |
| --- | --- |
| `ui_begin` | `{"title":"本周自学计划","ifEpoch":0,"ordered":true}` |
| `ui_push` | `{"streamId":1,"seq":1,"chunk":"{\"id\":\"p\",\"parentId\":null,\"type\":\"progress\","}` |
| `ui_push` | `{"streamId":1,"seq":2,"chunk":"\"props\":{\"label\":\"本周进度\",\"value\":35}}\n"}` |
| `ui_end` | `{"streamId":1,"lastSeq":2}` |
| `ui_present` | `{"mode":"append","ifEpoch":1,"ndjson":"{\"id\":\"p\",\"parentId\":null,\"type\":\"progress\",\"props\":{\"label\":\"本周进度\",\"value\":85}}\n"}` |

可持续保持同一条流，并按相同 ID 发送曲线、文本、进度等更新。新一轮响应使用服务返回的新 ID。一次只允许一条外部流。生成中用户点击已经出现的按钮时，旧流让出控制权。Agent 应处理过期流返回的错误并停止生产。

用户确认提交表单后，`ui_events` 可能返回以下内容。

```json
{
  "cursor": 1,
  "oldest": 1,
  "missed": 0,
  "reset": false,
  "events": [{
    "seq": 1,
    "epoch": 1,
    "revision": 1,
    "event": "action",
    "request": {"requestId":1,"nodeId":"send","actionId":"echo","payload":{"project":"示例"}}
  }]
}
```

使用 `ui_begin({"mode":"append","requestId":1})` 接收新的 streamId，再 push 和 end。也可用 `ui_present` 带相同的 requestId。动作没有结果节点时可直接 begin 后 end，必要时传 `ok:false` 和错误文案。`prompt` 事件提供新指令 `text`。`cancel` 事件携带关联的 streamId 或 requestId。取消后旧请求和分片都会被拒绝。查看 [agent.py](../examples/agent.py) 中的完整循环。MCP 服务模式把动作交给宿主，宿主负责工具调度。

### 状态、关联和消息顺序

| 场景 | 可观察状态 | 接收方应做什么 |
| --- | --- | --- |
| 空白页或等待首次展示 | `ready` | 读取 `ui_catalog` 和 `ui_snapshot`，选择主动展示或响应指令 |
| 用户发起指令 | `waiting`，`waitingFor=prompt` | 回应最新未处理 `prompt` 的 `seq`，将其作为 `promptSeq`。旧值、漏传和重复使用均被拒绝 |
| 生成中 | `streaming`，`streamId` 非空 | 同时只持有一条流。按返回的 ID 和 `nextSeq` 续传。`paused` 仅用于本机模拟播放 |
| 用户正在确认 | `awaitingConfirmation=true`，`waitingFor=confirmation` | 请求还没发出，保留之前的页面状态。确认或取消前不能覆盖页面 |
| 等待外部动作 | `waiting`，`waitingFor=action` | 以 `requestId` 回应当前动作，仅允许 `append`。开始传输后状态转为 `streaming` |
| 正在本机落盘 | `waiting`，`waitingFor=localSave` | 未公开 `requestId`。外部客户端无法确认、取消或接管本机写入 |
| 完成、失败或中断 | `done`、`failed`、`stopped` | 原流 ID 立即失效。检查 `errors` 和 `issues`，按需原位修复，不自动重复外部动作 |

`revision` 区分画布的重建与同页更新。`epoch` 用于识别一次生成的生命周期，在开始新生成、中断或清空页面时变化。它不随每次按键增加。`cursor` 只表示已产生的事件序号。启动新进程后应重新读取状态，这些数字均不作为跨进程标识。

1. **拿到输入。** 按 `ui_events(after=上次cursor)` 读取 `prompt`、`action`、`cancel`。每条事件附带 `seq`、`epoch` 和 `revision`。`prompt.text` 是用户主动输入的指令，`action.request.payload` 来自按钮显式指定的字段或常量。本机编辑、取消未确认表单和本机保存不会生成动作事件。
2. **关联响应。** 以事件的 `epoch` 填 `ifEpoch`，再带上匹配的 `promptSeq` 或 `requestId`，两者互斥。普通指令默认更新同页。明确开始新页面时可以对指令指定 `mode: "replace"`。主动呈现新界面默认替换，续写请显式指定 `append`。同 ID 更新是整个节点的替换。
3. **按序发送。** 建议 `ui_begin(ordered=true)`，首片 `seq=1`。服务返回下一片 `nextSeq`。丢失确认时只可重送最近已接收的同序号、同内容分片。相同序号不同内容、跳号、旧片和缺少序号均被拒绝，已接收内容不变。`ui_end.lastSeq` 必须等于最后接收序号，无分片时为 0。未启用有序模式时请同时省略 `seq` 和 `lastSeq`。`ui_present` 无需分片参数。
4. **中断与失败。** `Esc` 可在首片之前中断。`cancel` 包含当时的 `streamId`、`requestId` 或 `promptSeq`，无关项为 null。停止本地生产并丢弃在途尾包。正常结束接受没有 LF 的尾行。`ok=false` 保留完整 JSON，丢弃不完整尾部。取消只保留已提交的完整行。已展示的有效节点继续可用。若第三方程序已产生副作用，先核对结果再决定后续操作。
5. **补齐事件。** `missed` 为游标落后于事件缓冲的条数。`reset=true` 表示请求游标超过当前进程序号。此时先从 `after=0` 读取现存事件，结合 `ui_snapshot` 核对未处理的指令、请求或流。仅处理仍匹配的事件，不从旧记录推断新的动作。

### 节点诊断和修复

`ui_snapshot(includeNodes=true)` 在一轮结束后返回 `issues`。仍在流入时省略它，允许子先父后、视图先于来源。列表为每个已挂载节点报告首个问题，结构为 `{nodeId,code,message}`，不求值字段。`--file FILE --validate` 和插件校验复用相同规则。

| code | 检查与修复 |
| --- | --- |
| `missing_field` | 为 `context` 引用补充已挂载控件，或移除悬空参数 |
| `expected_toggle` | 完成度应指向开关 |
| `missing_source` | 补充 `sourceId` 对应的表格或本机保存按钮 |
| `invalid_projection` | 修正不存在、重名的列或无法直接读取的来源 |
| `expected_date` | 月份过滤和按日、月分组需要 `date` 或 `datetime` 控件 |

例如，先收到 `sourceId: "book.save"` 的指标，稍后收到 `book` 模板入口，流结束时引用已解析，诊断为空。若没有入口，则用 `append` 补发该实例即可。修复完成后再次读取快照。`errors` 累计行级错误及孤立节点修复次数，`issues` 表示当前结构，修复成功后可恢复为空。未声明的草稿、SQLite 记录和派生值不在快照里，静态文字与默认值会随节点返回。

## 方向二　桌面调用工具

`python examples/run_tools.py` 会生成一个临时配置，调用 [mock_tools.py](../examples/mock_tools.py)。独立运行可使用以下配置，按实际安装位置替换路径。

```json
{
  "command": "C:\\Python313\\python.exe",
  "args": ["-I", "D:\\Apps\\Convo\\examples\\mock_tools.py"],
  "allowedTools": ["project_status"],
  "passEnv": [],
  "timeoutSeconds": 10
}
```

```powershell
.\Convo.exe --file .\examples\tool-form.ndjson --tools .\tools.json
```

- 仅接受操作方指定的绝对 EXE 路径。每次确认后启动一个进程，工作目录为配置文件所在目录。请先核对路径、服务行为和固定参数。工具拥有本机用户权限，请只运行可信程序。
- 节点仅能声明 `actionId: "mcp:project_status"`，通过 `context` 指定参数。程序校验白名单并要求二次确认。仅传递系统运行所需的环境变量和 `passEnv` 显式列出的名称。超时范围 1–300 秒。中断会关闭直接启动的服务进程，已产生的外部副作用需由服务处理。
- 按 initialize、tools/list、tools/call 完成 stdio 调用。`structuredContent.ndjson` 字符串按节点校验。普通工具文本按纯文本展示，不解析其中的代码或伪造节点。工具结果不会自动转发给模型。
- `--tools` 可以与 `--file`、`--cli` 或 `--model` 同用。与 `--mcp` 互斥。当前每个窗口可指定一个可信工具服务。

## 本机 CLI

点指令框左侧的来源，选“本机 CLI”。自动发现会检查 PATH 和常见安装目录，每种 CLI 只列出优先级最高的程序。扫描不运行程序。可通过“重新扫描”刷新列表。若安装程序修改了系统 PATH，请重新启动 Convo 以继承新环境。

```powershell
.\Convo.exe --list-clis | Out-String
.\Convo.exe --cli codex
.\Convo.exe --cli qwen --prompt "生成本周任务清单"
.\Convo.exe --cli ollama --cli-model qwen3:8b
```

`--cli` 接受 `codex`、`qwen`、`claude`、`gemini` 和 `ollama`，与 `--model`、`--mcp`、`--file` 互斥。`--cli-model` 为可选模型 ID，使用 Ollama 时必填。先在终端配置该 CLI，选择前检查程序路径。CLI 及其启动脚本使用当前用户的权限和环境，可能调用已配置的云服务。

启用 Codex 或 Qwen 后预热子进程。指令通过标准输入传入。同一页面连续发问可复用进程和上下文。切换标签会释放旧 CLI 进程。每个标签保留最多 6 轮、合计 48 KiB 的模型对话，供 CLI 重新启动或单次调用时补充上下文。有校验问题的普通回复只保留用户指令和失败标记。遇到校验问题或完成整页重设计后，下次请求会重建 CLI 会话，避免继续引用已被拒绝或替换的节点。常驻会话内部的历史由 CLI 自行管理。单次请求超时为 180 秒。按 Esc 中断后，Windows 会回收该进程组。

| 来源 | 增量输出 |
| --- | --- |
| Codex | 通过 `app-server --stdio` 建立短期只读会话，消费 `item/agentMessage/delta`。握手不可用时回退到 `exec --json`，按完整消息显示 |
| Qwen Code | 使用双向 `stream-json` 与 `--include-partial-messages`。提示模型用 NDJSON 代码围栏包裹界面，减少 CLI 对以左花括号开头的输出的缓冲 |
| Claude Code、Gemini CLI | 解析助手事件，跳过用户、工具和重复的完整回答 |
| Ollama | 直接按 UTF-8 片段读取标准输出，保留跨片段的多字节字符 |

简单问题可直接返回文字。Convo 会对内容转义，再生成文本节点。结构化界面仍按单行 JSON 校验。文字流同时保留本轮已接收的段落、字段标签、表头与正在生成的文字。同 ID 多次变更只显示最终内容。对话在当前会话内保留最近 96 条消息，每条正文最多约 16,000 字。只有完整、有效的节点才能进入画布。具体分片取决于 CLI 和模型提供商。侧栏只显示可见回答和阶段状态。

## 天气数据源

在非 MCP 模式中，输入“统计上海本月的天气”会直接使用 [Open-Meteo](https://open-meteo.com/)。输入“本月天气统计”时先显示城市框，填写后确认，也可在指令框回复城市名。按钮使用 `actionId` 为 `stats_weather`，上下文接受 `name` 或 `city`，以及可选的 `period` 字段，默认“本月”，也可填“近30天”、“上月”或 `YYYY-MM`。按按钮时始终要求确认。MCP 模式由连接的客户端处理其动作。

“上海的天气，图表显示，一个月的”与“上海近30天气温趋势图”都取当地昨天及之前的 29 个自然日。已有天气面板上继续查询会按稳定 ID 刷新。最高和最低气温按日期配对、排重并升序绘制。缺测不补零，图表上方显示有效天数。没有有效配对时显示说明，替换掉较早查询的曲线。

城市名交给地理编码服务，匹配地点的坐标用于日值查询。统计在本机完成，时间范围为当地月初至昨天或历史月末。数据来自 Open-Meteo 的天气模型或历史归档，与气象站逐日实测可能有差异。各指标分别排除缺失值。降水日按日降水量至少 0.1 mm 计算，包含降雪。晴雨分类使用每日天气代码，因此雨及雷暴天数可能与降水日不同。地点未匹配、无可用日值、网络中断时显示错误。

## 本地历史与 SQLite

原生应用内置 SQLite，默认位置为 `%LOCALAPPDATA%\Convo\convo.sqlite3`，可通过环境变量 `CONVO_DATA_DIR` 另选目录。非 Windows 环境的存储模块默认使用 `XDG_DATA_HOME` 或 `~/.local/share` 下的 Convo 子目录。数据按当前用户保存在本机，未加密。面板可能包含敏感业务信息，尤其是未提交的输入，请保护好本地目录。备份请用“备份本地历史库”或 `--backup NEW_FILE.sqlite3`。恢复前请阅读[备份和恢复](../PRIVACY.md)。程序不保存 API 密钥、连接配置或 CLI 登录凭据。

每张新画布使用独立 ID。非空界面写入历史，中断时保留已解析的有效内容。“打开工具”按插件 ID 继续原面板。“使用模板”在当前页插入独立副本。同一模型的普通追问、追加组件、同 ID 更新、表单提交和后续结果属于当前面板。切换回历史时，程序会在后台加载并重新校验完整的树和字段。恢复不会重连旧 CLI、重发模型请求或恢复原模型对话上下文。选回原模型可以保留已打开的普通模型页面。对含本机保存按钮的历史页，可在指令框点「附表单结构」后继续修改。需要发送到模型的表单需在相同来源下重新打开才可继续提交。本机保存和回填独立于模型。MCP 托管窗口只展示当前客户端的画布，生成的面板可在普通桌面窗口中找回。

| 数据表 | 保存方式和读取入口 |
| --- | --- |
| `panels` | 标题、摘要、时间、来源标识、场景和最新 NDJSON。唯一的可空 `tool_id` 关联用“打开工具”创建的页面。卡片按更新时间翻页，按可用宽度每页 1 至 8 张。列表不读取 NDJSON，点击后才读取选中的面板 |
| `panel_data` | 按面板 ID 和绑定路径隔离的草稿，保留数字、布尔值、文本和数组。输入连续变化时按路径合并，约 160 毫秒写一批，下一次查询和正常关闭前会先写完 |
| `panel_records` | 草稿快照、表单提交和动作结果。`source_id` 关联本机保存按钮，`version` 防止并发修改覆盖。展开“数据”页可翻页、查看、回填。结果按动作实际更新的节点 ID 保存，重复更新保留该次最终值 |
| `workbench` | 按顺序引用已有面板 ID。移除快捷入口仅删除该引用，删除面板会级联删除引用 |
| `preferences` | 当前桌面背景样式。本机图片仅保存路径，原图片由用户管理 |

`panels.group_name` 记录分组，默认“未分组”。历史面板的搜索按标题、摘要和分组进行字面子串匹配，分页与顶部小卡片互相独立。重命名、移动分组、调整快捷入口和更新 `layout_json` 中的可见性或位置均不修改面板生成时间。旧数据库首次打开时在事务中补齐新增列和索引。

卡片移动不会改变节点 ID。调整同级顺序时，新的顺序写入面板快照。删除一张卡片会删除它的子树，清理只由该子树绑定的草稿，保留其他节点也在绑定的字段及已保存的历史记录。删除最后一张卡片后可打开空面板继续追加。隐藏卡片只影响本地显示，原始节点仍包含在导出和协议快照中。

个人工作台的“追加备注”插入本地文本节点。“生成追加”要求连接原模型，向它发送追加指令。每次生成独立映射节点 ID、父引用、`sourceId`、字段绑定和 `@path:` 引用，保留同一次追加内的更新关系。后续追问使用映射后的组件 ID。程序不会把本地面板快照和未提交字段自动拼进追加指令。当前 CLI 会话可能继续使用已有对话上下文。普通动作响应以及 MCP 的 `append` 仍按原有 ID 更新。

面板快照和字段在一个事务中提交，成功响应的结果记录也在同一事务中写入。SQLite 使用独立工作线程、WAL 和 `synchronous=NORMAL`。本地数据库无法打开时会提示并退回本次会话的内存库。历史保留至用户自行删除，删除一个面板也会移除其字段和记录。

“查看”展示该次快照。“回填”仅写入当前面板中仍存在的绑定，保留后续新增字段，不重新执行动作或覆盖已生成的计算结果。点击按钮并按要求确认后才会重新计算或发送指定的 `context`。本地历史不会随 `ui_snapshot` 或模型对话自动传出。

## 模型连接

双击 `start-model.cmd` 可在本机完整演示 SSE → 表单 → 确认 → 模型返回工具按钮 → 确认 → MCP 进度卡片。模拟服务在回环地址按固定规则响应，示例无需账号。

在“模型 API”中填写完整的 Chat Completions 地址和模型 ID，或点击“DeepSeek”填入官方接口。DeepSeek 可用模型 `deepseek-flash` 和官方根地址 `https://api.deepseek.com`，程序会补全 `/chat/completions`。官方 `/v1` 基址同样支持，第三方网关请核对完整地址。可直接输入仅供本次运行使用的 API 密钥，也可指定由启动程序继承的密钥环境变量名。通过命令行配置时，复制 [model.local.json](../examples/model.local.json) 或 [model.remote.json](../examples/model.remote.json)，填写接口地址、模型 ID、可选的密钥环境变量名及 1–600 秒超时。

```powershell
.\Convo.exe --model .\my-model.json --prompt "生成一个项目登记表，确认提交后继续显示进度"
```

仅本机 localhost、127.0.0.1、[::1] 可用 HTTP。远程必须使用 HTTPS，禁用重定向。地址不能包含凭据、查询参数或片段。当前适配器请求体含 `model`、`stream:true` 和 `messages`。支持标准 SSE 的 `choices[0].delta.content`、普通 JSON 的 `choices[0].message.content` 和 `application/x-ndjson`。SSE 需要 `[DONE]` 或正常 stop 标志。SSE 和普通 JSON 可以返回直接文字回答。结构化界面和 `application/x-ndjson` 响应需遵守逐行 JSON 协议。模型响应总量上限 16 MiB，单个 SSE 事件上限 1 MiB。

在同一模型来源下，普通指令默认更新当前画布。点“新页面”或按 Ctrl+Shift+N 可清空对话上下文并从空白页开始。切换来源、进入独立天气查询或离开不匹配的历史来源时会另开页面。API 的普通追问与动作都会带上本页最多 6 轮、合计 48 KiB 的成功对话。模型动作使用 `{"event":"action","request":…}`。同页追问可附上该模型生成且仍然匹配的表单结构，含组件与父节点 ID、类型、字段名和绑定、本机保存列与重置规则、视图来源，最多 8 KiB。结构提示独立于六轮对话，不含选项和默认值。手动粘贴组件、字段草稿、本机保存记录和工具输出不会被自动附加。历史页的「附表单结构」默认关闭，开启后追问会额外附上本页本机保存表单及关联视图的上述结构信息。再次点击可关闭，重新打开页面也会重置。独立生成追加不附上这些结构。模型可能指定任意绑定路径，确认前请看清参数。模型指令失败时可检查错误、编辑并重新发送。引擎不会自动重试已提交动作。
