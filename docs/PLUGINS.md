# Convo 模板插件与本地数据

把经常重复的对话步骤整理成声明式工具，其他人就可以在本机运行同一套表单。可先阅读[每周复盘示例](../examples/review/review.convo.json)，再按需添加校验、按钮和数据视图。

新文件请使用 `*.convo.json`。旧的 `*.skyview.json` 仍能读取。沿用长期工具时请保留原来的插件 ID。迁移位置见[隐私与恢复](../PRIVACY.md)。

Windows 版从 UTF-8 JSON 文件加载工具。插件使用[组件协议](PROTOCOL.md)里的原生控件、布局和数据视图。宿主执行校验、渲染和本机存储，插件文件没有脚本执行权限。离线网页只提供基础组件预览。

## 打开、复用和组合

| 意图 | 操作 | 对本地数据的影响 |
| --- | --- | --- |
| 继续使用 | `Ctrl+T`、`打开工具 账本`、`--tool ledger` | 首次创建长期使用的页面，其后按插件 ID 打开同一面板。改名、重启或更新插件文件后仍保留原布局和数据 |
| 插入副本 | `Ctrl+N` 或 `使用模板 日常支出账本` | 插入当前画布，独立分配实例、节点 ID、字段路径和记录来源 |
| 使用新结构 | 在新页面插入模板副本，或为升级版指定新插件 ID | 原面板保留原结构，不在后台自动迁移记录 |
| 从模型或 Agent 引用 | 通过 `templateId` 声明一个公开模板的实例 | 相同实例 ID 对应同一份界面。重发不会重置草稿，也不会读出数据库 |

内置的九个工具全部使用下述格式。可以阅读 [personal.convo.json](../plugins/personal.convo.json) 和 [starter.convo.json](../plugins/starter.convo.json)，复制其中一份并修改 ID 后扩展。

| 文件 | 工具 ID |
| --- | --- |
| personal | `ledger` 日常支出账本、`focus` 专注日志、`reading` 阅读手记、`exercise` 运动日志 |
| starter | `homework` 双人作业、`visitors` 访客、`expenses` 费用报销、`handover` 任务交接、`registration` 活动报名 |

```powershell
.\Convo.exe --list-tools | Out-String
.\Convo.exe --workspace --tool ledger
```

第一条命令输出 `tools` 和 `skipped`。每份工具列出 `id`、`name`、`quickLabel`、`nodeCount`、`agentVisible`。这是本机清单，包含私有工具。分享前检查名称。删除整个长期面板也会删除关联记录，下一次打开会新建空白工具。

## 从已有页面制作工具

1. 让模型生成可以在本机保存的表单，或按 **Ctrl+N** 插入现有插件。需要增加统计时，在同一页继续描述要计算的指标。
2. 打开 **… → 保存页面为模板插件**，也可以按 **Ctrl+Shift+S**。输入名称后保存。名称允许 1–40 个中英文、数字、空格、短横线和下划线。已有文件会保留。
3. 默认只有本机可以选择此模板。勾选 **允许 Agent 调用此模板** 后，模型和 MCP 客户端可以发现模板名称、标识、保存按钮标识和列名。列名也可能包含敏感信息，请先检查。
4. 再按 **Ctrl+N** 选择“模板插件”，或在指令框输入 `使用模板 名称`。手动插入始终创建一份独立副本。要保留此前录入的记录，请用 **Ctrl+J** 将原面板加入工作台。

保存页面会把多个顶层组件打包在一张卡片中，重新分配内部 ID 和绑定，保留控件间的引用。输入框和开关的默认值会清空，清单恢复未勾选，选择框默认选中第一项。草稿和提交记录留在原页面。**静态文案、选项、表格行和图表数据会写入插件**，分享文件前请先检查内容。含外部动作、模拟动作或跨页引用的页面无法直接保存为插件。

## 安装和更新

加载顺序如下，遇到相同的模板 `id` 时，后加载的定义生效。

1. EXE 内嵌的 starter 和 personal 两个插件包，单独复制 EXE 时仍可用。
2. EXE 所在目录中的 `plugins\*.convo.json`。以实际程序路径为准，修改当前工作目录不会改变这个位置。
3. 个人目录 `%LOCALAPPDATA%\Convo\templates\*.convo.json`，设置 `CONVO_DATA_DIR` 时默认改为它下面的 `templates` 子目录。可用 `--templates DIR` 显式指定个人目录。页面另存也写入这个目录。建议在这里维护自己的修改，以便升级程序。

同一目录按文件名排序。每个目录最多读取 64 个插件文件，注册表合计最多 64 个模板。每个包不超过 256 KiB，含 1–64 个模板。同一包内 ID 必须唯一。校验失败的包整体跳过，其他包仍能使用。重新打开组件库或输入 `使用模板 名称` 会刷新目录。常驻 CLI 会在公开目录变化后重新建立会话。独立的 MCP 服务在启动时读取目录，更新后请重启相应实例。

已有面板保存的是展开后的组件。即使删除了插件文件，原面板仍可打开并查看数据。个人目录原有的 `.ndjson` 文件仍放在“我的模板”中，保留其共享绑定语义。

## 编写第一个插件

将下列内容保存为 `readings.convo.json`。示例根据输入记录计算均值并绘制趋势。要限制为本机手动选择，请将 `agentVisible` 改为 `false`，也可以省略该属性。

```json
{
  "schemaVersion": 1,
  "templates": [{
    "id": "readings",
    "name": "测量记录",
    "aliases": ["读数"],
    "quickLabel": "测量",
    "description": "录入本机读数，查看均值、趋势和明细。",
    "icon": "blocks",
    "agentVisible": true,
    "nodes": [
      {"id":"root","type":"card","props":{"title":"本机测量记录"}},
      {"id":"time","parentId":"root","type":"field","props":{"label":"记录时间","inputType":"datetime","bind":"/time","autoFill":"now"}},
      {"id":"value","parentId":"root","type":"field","props":{"label":"读数","inputType":"number","bind":"/value","min":0,"max":1000000}},
      {"id":"save","parentId":"root","type":"button","props":{"label":"保存读数","actionId":"save_local_form","required":["时间","读数"],"clearAfterSave":["时间","读数"],"context":{"时间":"@path:/time","读数":"@path:/value"}}},
      {"id":"mean","parentId":"root","type":"metric","props":{"label":"平均读数","sourceId":"save","scope":"all","aggregate":"average","column":"读数"}},
      {"id":"trend","parentId":"root","type":"chart","props":{"sourceId":"save","x":"时间","y":"读数","scope":"all","bucket":"day","aggregate":"average","limit":30,"legend":"日均值"}},
      {"id":"recent","parentId":"root","type":"table","props":{"sourceId":"save","columns":["时间","读数"],"limit":12}}
    ]
  }]
}
```

在发行目录用 PowerShell 校验文件。退出码 0 表示包通过校验，2 表示读取或校验失败。

```powershell
.\Convo.exe --validate-plugin .\readings.convo.json 2>&1 | Out-Host
.\Convo.exe --list-tools --templates . | Out-String
.\Convo.exe --templates . --workspace --tool readings
```

首次打开时选择时间，输入 14，点击保存并确认。再为同一天录入 26。全期均值和当日均值都应为 20，明细仍显示两笔。再录入上个月的 11，累计均值变为 17。图表按测量日期排序，明细按录入顺序显示。退出后用相同命令重开工具即可继续。

## 数据和交互约定

| 属性 | 作用 |
| --- | --- |
| `id`、`name` | 模板 ID 为 1–48 位 ASCII 字母、数字、短横线或下划线。名称为 1–48 字符。另可指定最多 12 个 `aliases`、300 字以内的 `description` 和图标名 `icon`。可选 `quickLabel` 是 1–4 字符的快捷入口名，同时可用于本机精确匹配 |
| `nodes` | 需要一个顶层 `card`。节点 ID 唯一，子节点通过 `parentId` 连接到 `card` 或 `row`。禁止嵌套模板、跨模板引用和循环 |
| `field`、`toggle` | 文本、多行、单选、数字、日期、日期时间和开关。日期为 `YYYY-MM-DD`，日期时间为本地 24 小时制 `YYYY-MM-DD HH:mm`。数字支持 `min`、`max` 和布尔属性 `integer`。`autoFill` 可设为日期的 `today` 或日期时间的 `now`，不能与 `value` 同时指定 |
| `button` | 插件只允许 `actionId: "save_local_form"`。`context` 使用可读的列名引用不同的 `@path:/字段`，`required` 按列名标记必填项，`clearAfterSave` 按列名指定保存后重置的字段。确认前校验字段，确认后追加一笔记录，按钮不会请求模型 |
| `progress` | `aggregate: "completion"` 搭配指向开关的 `context`，按打开的开关占比实时更新 |
| `metric` | `aggregate` 支持 `sum`、`average`、`min`、`max`、`count`。通过 `context` 读取当前输入，或通过 `sourceId` 和 `column` 读取记录。`precision` 取 0–8，可加 `unit` |
| `table` | 使用 `sourceId` 和 `columns` 指定来源及显示顺序，或直接提供静态 `columns` 和 `rows` |
| `chart` | 使用 `sourceId`、`x`、`y` 指定标签列和数值列，或提供静态 `data`。`chartStyle` 可选 `line`（默认）或 `bar`，支持正负值和静态 `previous` 对照序列 |

`sourceId` 只能引用同一实例内的本机保存按钮或原始静态表格。列名必须存在且能唯一识别。保存按钮的列名来自 `context` 的键。每页每个保存按钮单独统计。右侧“草稿快照”保存的整页字段不计入按钮统计。

### 时间范围和分组

| 属性 | 计算规则 |
| --- | --- |
| `scope: "recent"` 或省略 | 本机数据源取最近 120 笔，先按录入顺序截取，适合明细和近期趋势 |
| `scope: "all"` | 按保存来源扫描全期记录，适合累计或分组。仅用于本机指标和图表 |
| `scope: "thisMonth"` | 加 `dateColumn` 指定保存列名。按记录内的当地日期与系统当前年月筛选，允许补录。使用日期或日期时间字段 |
| `bucket: "day"` 或 `"month"` | 图表 `x` 对应日期列，`y` 对应度量列。按日期升序，保留最近 `limit` 个有有效值的时段，空缺日期不补零 |
| `bucket: "category"` | 按 `x` 中的非空标量分类，先聚合再按结果降序、同值按名称升序，取前 `limit` 项。最多 120 种，分类名上限 80 字，超过会显示提示 |

跨期图表需同时指定 `bucket` 和 `aggregate`。跨期指标不可设置 `limit`。例如账本的 `trend` 汇总最近 12 个有支出的月份，`breakdown` 以 `dateColumn` 筛选本月，再按分类汇总。每个保存来源在一次刷新中只扫描一次。表格和普通明细不会展开整份历史。

近期派生视图可以用 `limit` 选取最近 1–120 行。静态表格最多 200 行，未指定 `limit` 时，指标统计整张原始表，趋势和明细取末尾最多 120 行。`count` 省略 `column` 时统计行数，指定列时统计非空值。其他指标跳过非数值，缺少有效数字时显示“—”。动态结果只用于本机显示，字段草稿和统计结果不会自动加入模型对话。

### 更正记录和清理草稿

- 点击表单保存按钮先校验当前控件，确认后在本机提交。`clearAfterSave` 列出的字段按初始规则重新取值，写入期间已经编辑的字段保留新内容。未列出的输入继续沿用。
- 打开“数据”后可按任意字段搜索。用“回填”检查旧值，改好后选“更新原记录”。再次点击表单的普通保存按钮会新增一条。删除记录需再次确认。两个窗口同时修改时，旧版本无法覆盖较新的记录。
- 记录按面板、保存按钮 ID 和绑定路径隔离。需要继续读取旧记录时保持这些标识稳定。对已有工具调整结构前先[备份历史库](../PRIVACY.md)，另行保存插件文件。

## 让模型或 MCP Agent 调用

API 与 CLI 的系统指令包含公开插件目录，MCP 客户端可通过 `ui_catalog` 的 `plugins` 获取目录。每个公开模板的 `saves` 最多列出 4 个保存按钮及各自前 16 个列名。同页追问还会附上至多 32 个公开工具的实例 ID 和模板 ID，让模型可以引用手动插入或从历史恢复的工具。发送以下单行 NDJSON 即可实例化上面的工具。

```ndjson
{"id":"meter","parentId":null,"type":"card","props":{"templateId":"readings"}}
```

同一个实例 ID 再次引用同一模板会保留当前控件、草稿和附加视图。新实例请换 ID。实例 ID 与模板 ID 使用相同的字符和长度限制。实例内部的 `save` 变成 `meter.save`，绑定 `/value` 变成 `/meter/value`。下一轮可在同一个面板追加组件。

```ndjson
{"id":"peak","parentId":"meter","type":"metric","props":{"label":"最高读数","sourceId":"meter.save","scope":"all","column":"读数","aggregate":"max"}}
```

MCP 客户端主动续写时显式选 `mode: "append"`，响应指令时带回 `promptSeq`。插件入口可晚于其附加视图和子节点到达。目标为叶节点、字段冲突或超过深度限制时整份插件拒绝展开。本机保存动作不会产生 `ui_events` 提交事件。`ui_snapshot(includeNodes=true)` 可以返回展开后的静态节点及默认值，请勿把私密信息放在公开模板定义中。SQLite 和个人插件文件保存在本机，未加密。
