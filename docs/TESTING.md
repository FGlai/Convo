# Convo 构建、验证与性能

## 在源码目录运行

下载 Windows 便携版后可直接运行。以下步骤适合从源码构建和参与测试。请在 Windows x64 的项目根目录打开 PowerShell。需要稳定版 Rust（含 rustfmt 与 Clippy）、对应的 C++ 工具链、带 `fxc.exe` 的 Windows SDK 和 Python 3.11+。默认可使用 Visual Studio Build Tools 的「使用 C++ 的桌面开发」工作负载与 MSVC Rust。若脚本未找到 SDK，可设置 `GPUI_FXC_PATH` 指向编译器文件。

```powershell
.\scripts\build.ps1 -Test -Lint -RefreshWeb
python scripts\pack_web.py --check
python scripts\pack_manual.py --check
python scripts\check_public.py
python tests\test_distribution.py -v
.\target\release\convo.exe --build-info | Out-String
```

使用 MinGW-w64 时，在 PowerShell 中预先配置 `gcc.exe`、`dlltool.exe`、`windres.exe` 等工具，安装 `stable-x86_64-pc-windows-gnu`，给构建命令加 `-Gnu`。已有完整 Cargo 缓存时可加 `-Offline`。构建脚本固定使用 `Cargo.lock`，在编译期间替换本机路径前缀，并在结束时恢复进程的环境设置。Windows GNU 目标的链接器会省略当前时间戳，便于在相同环境中比较两份构建。工具链、依赖或参数变化仍可能影响二进制哈希。

离线演示由 `web/`、`assets/` 和 `index.html` 中保留的依赖生成。默认重新打包无需下载浏览器库。要从 npm 重新取库，请将 `react@18.3.1`、`react-dom@18.3.1`、`htm@3.1.1` 和 `zod@3.23.8` 安装在独立目录，然后运行 `python scripts\pack_web.py --modules 该目录\node_modules`。检查网页库版权说明。手册由 `docs/MANUAL.md`、`docs/HELP.md`、`PRIVACY.md`、`docs/LICENSING.md` 和本地图片生成，运行 `python scripts\pack_manual.py` 刷新。

## 准备完整验证环境

完整套件另需 Node.js、npm 和 Chromium。安装测试依赖会联网。

```powershell
python -m venv .local\testenv
.\.local\testenv\Scripts\python.exe -m pip install -r tests\requirements.txt
npm install --no-save --package-lock=false playwright-core@1.66.1
.\node_modules\.bin\playwright-core.cmd install chromium
.\.local\testenv\Scripts\python.exe scripts\verify.py
```

网页测试也可以通过 `NODE_PATH` 使用已有的 `playwright-core`，浏览器版本需与之匹配。完整桌面验证期间会启动测试窗口并移动鼠标。请在已登录、未锁屏的 Windows 交互桌面运行，确保全局热键可用，建议可用区域至少 1,400 × 930 逻辑像素。桌面套件请串行执行。验证脚本为每组程序使用临时 `CONVO_DATA_DIR`，避免写入日常使用的历史库。

### 分组运行

```powershell
.\.local\testenv\Scripts\python.exe tests\windows_canvas.py
.\.local\testenv\Scripts\python.exe tests\windows_cli.py
.\.local\testenv\Scripts\python.exe tests\windows_history.py
.\.local\testenv\Scripts\python.exe tests\windows_organizer.py
.\.local\testenv\Scripts\python.exe scripts\verify.py --suite window
.\.local\testenv\Scripts\python.exe scripts\verify.py --suite protocol
.\.local\testenv\Scripts\python.exe scripts\verify.py --suite desktop
.\.local\testenv\Scripts\python.exe scripts\verify.py --suite web
.\.local\testenv\Scripts\python.exe scripts\verify.py --suite performance --runs 7
```

`--suite window` 将消息定向发送给测试 EXE 创建的窗口，运行有窗口的 MCP、CLI 和个人工作台测试。该组会实际创建窗口、调整其大小、查询原生点击区域，并检查临时数据库。它不移动系统鼠标。跨应用实际点击、全局热键、文件选择器和系统拖放仍需要在交互式桌面上单独检查。

可以用 `--exe PATH` 指定要测试的程序。默认对照本仓库的 `target\release\convo.exe`，用其他工具链或自定义输出目录时请显式传入 `--match-build PATH`。`--out PATH` 设置验收记录，默认为 `target/verification.json`。性能明细写入 `target/performance.json`。截图在 `target/screens`，只用于本机诊断。截图可能包含透明区域背后的内容，请先检查再分享。

### 避免启动旧版

1. 用 `git status --short --branch` 和 `git rev-parse HEAD` 核对分支和基线，按上面的命令从当前源码编译。打包和验收脚本先读取 Windows 文件版本，检查参考 EXE 是否早于源码、Cargo 文件、嵌入资源或内置插件。检查失败时先重新构建。
2. 验收脚本在启动前比较待测文件与参考构建的 SHA-256。窗口测试同时检查指定的绝对路径，并使用 Windows `QueryFullProcessImageNameW` 核对进程映像路径。单文件便携性测试会把该 EXE 复制到独立目录，并单独校验副本哈希。
3. 双击 EXE 默认进入透明桌面。双击 `start-workspace.cmd` 以 `--workspace` 参数打开同一份 EXE，使用左右分栏。两种布局都会测试。无参数测试将工作目录设为 EXE 所在目录，使用临时 SQLite 数据库，验证插件录入、模型选择、同页追问与显式新建页面。“…”菜单底部可查看版本并复制实际运行路径。

## 发布与解压验收

```powershell
python scripts\release.py
.\.local\testenv\Scripts\python.exe scripts\verify.py --bundle .\dist\Convo-Windows-x64.zip --suite all --runs 7 --out .\target\release-check.json
```

完整步骤见[发布检查表](RELEASE.md)。脚本将 ZIP 解压到临时中文路径，检查清单、源码、程序指纹、协议、插件、网页和手册，再运行包内程序及示例。若三个下载和校验表放在一起，还会核对外部校验和、内外两份源码及依赖归档。结束前再次检查程序和清单。脚本用非零退出码报告失败。

`target/release-check.json` 记录参考构建与待测程序的路径、进程路径、启动方式、哈希、分项退出码和用时。`target/performance.json` 保存性能测量。报告中包含本机路径和硬件信息，分享前请去除私人内容。

## 覆盖矩阵

| 层级 | 主要验证 |
| --- | --- |
| Rust 解析及状态机 | UTF-8 分片、120 组随机切块、256 种字节扰动、末行、乱序、重挂、循环、深度、容量、重复 ID、半行中插入、错误隔离 |
| 交互与模板 | 内置场景、基础模板、随包插件、绑定兼容、快照、确认、重试、并发编辑、100 轮连续采样、模板重启复用、文档示例 |
| 插件与分析 | 外部插件扩展、私有目录隔离、别名、重复引用、必填和日期校验、页面另存、独立副本、最近 120 条本地记录、指标/趋势/明细、追加后的引用映射 |
| 传输协议 | JSON-RPC 帧检查、过期请求与流、事件游标、SSE 分片、普通 JSON、原始 NDJSON、本机 HTTP、超时、中断、密钥策略 |
| 官方 MCP SDK | Python SDK 作为客户端，分别测试有窗口及无窗口模式的八个工具。作为独立服务端验证确认、环境隔离、工具失败、坏行恢复、中断、超时和子进程退出 |
| 透明桌面 | 在独立 Win32 测试窗口上启动，验证焦点、透明空隙的实际点击、中文指令、收起、拖动、弹层、整窗穿透和切换分栏后恢复 |
| 模型选择与文字流 | 使用临时 CLI 程序测试自动发现、标准输入、增量事件、片段去重、普通回答、常驻进程复用、Codex 回退、进程回收、选择来源和展开文字流 |
| 月度天气 | Rust 固定输入覆盖城市识别、跨年与闰月、缺失与重复日期、天气分类、二次刷新和失败后重试。联网实测可输入“统计上海本月的天气”，也可先输入“本月天气统计”，再填上海并确认 |
| 本地历史 | SQLite 升级、原子回滚、立即关窗、跨面板隔离、分页和内存回退。Windows 真实点击找回、二次删除、草稿回填、任务勾选和发票表单，检查历史加载不启动 CLI、同名模型不同接口不可交叉提交 |
| 个人工作台 | 面板改名、分组与解散、书签与快捷菜单、本地备注、同 ID 表单追加、单卡与整面板删除、千条历史下的分页与字面搜索 |
| 卡片与背景 | 连续拖动、隐藏和重启恢复、归位、排序、嵌套显示、删除末张卡片后再追加、四种图片解码、背景层的非激活及穿透样式、收起和展开、436 像素窄窗、本地图片丢失时恢复透明 |
| 模式切换 | `python tests/windows_desktop.py --case modes` 验证窗口、悬浮指令栏与透明桌面之间的按钮切换、输入焦点、草稿、最大化还原和收起后的返回入口。`--case bar` 另测拖动后的位置和小窗展开 |
| 分栏与小窗 | 实际 HWND、图钉、穿透命中、显隐、悬浮条拖动、中文输入、数据作用域、防重复、选项、提示、模板、六种启动器及退出 |
| 长日志 | 1,262 条记录，核对半行与错误像素、滚动保持、回到最新、窗口缩放、尾行增长与 EOF |
| 模型与 Agent | 命令行和图形配置、DeepSeek 根地址补全和临时密钥、同页追问和新页面隔离。回环模拟 SSE 返回表单，再响应动作并调用工具。HTTP 503 重试不覆盖新草稿。独立 Python Agent 处理清单和进度 |
| 复用与升级 | 对话增删与重排、换控件、多个标签、旧数据库和插件目录、复盘和成绩登记启动器 |
| 离线手册 | 搜索、键盘与目录导航、宽窄屏、打印、图片解码、内部链接和离线访问 |
| 网页 | 断网 Chromium 直接打开文件，覆盖主视图与窄桌面预览、动画帧时间回退、各场景动作、Portal、动态组合、18 个跨端异常节点、零外部请求 |

## 如何读性能数据

`--diagnostics` 输出不含表单内容、指令、密钥或工具参数的 stderr JSON。实际结果会受硬件、窗口大小、刷新率、驱动和后台负载影响。以验收记录为准。

- `processToVisibleHwndMs` 从 Python 创建进程前计到 Windows 枚举出该进程的可见窗口。`gpuiFirstFrameMs` 从 Rust 程序入口计到 GPUI 首帧回调。计时起点不同。
- `normalGenerationMs` 是分栏工作台的营收场景（20 节点、2,779 字符）的演示播放时长。`fast` 和 `instant` 调整本地节奏。即时模式可在首次渲染准备好全部节点。测量不包含真实模型推理。
- `mcp1000` 通过 72 次调用传入 1,000 个文本节点、146,780 字符。`throughFinalRenderStartMs` 截止到完整节点数第一次出现在渲染回调开始处。它不包含最后一帧的全部排版、合成和显示过程。
- `updateToObservedPixelMs` 在已有 1,000 节点的画布上更新首个进度条。`mcpSingleUpdateToObservedPixelMs` 只保留这个进度条。每组预热一次，测量 24 次红绿交替。从调用 ui_push 前计到 Windows 桌面设备上下文读到新颜色。该值包含进程通信、刷新等待和像素读取开销。它无法测量显示器的物理响应延迟。

- `history.releaseToRestoredRegionMs` 在临时库生成 1,000 张面板，预热两次，再交替点击最近的任务卡和单行卡 20 次。从鼠标松开到 Windows 命中区域更新，包含从 SQLite 读取、校验和切换界面的过程。该值不含模型生成或显示器扫描时间。

工作台测试还会打印临时库中 1,000 张面板的切换时延。它从向测试窗口发送 `WM_LBUTTONUP` 计时，到 `GetWindowRgn` 读出目标面板的点击区域为止。预热 2 次，采样 20 次。该结果仅用于排查本地恢复延迟，物理输入和桌面合成使用独立的交互式测试。

### 手工检查背景

拖动本地图片到 UI 栏或工作台的图片按钮，再通过菜单选择另一张图片。确认空白处仍可操作下层应用，收起面板后背景消失，展开后恢复。切到分栏再返回，检查背景跟随主窗口。最后选择“透明 · 移除背景”并重启验证。

### 已知验证范围

模型和工具测试使用临时 CLI、回环模拟 API 和独立 MCP 进程。自动化测试无需个人模型密钥，无法覆盖真实云端推理质量、服务延迟或账号额度。天气联网查询可另行手工检查。多屏混合缩放、独占全屏、不同显卡驱动和真实业务系统需在相应环境中补充验证。浏览器窄屏验证只覆盖 HTML 文档或演示页面，原生程序面向 Windows x64。
