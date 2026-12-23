# 个人工作台（Convo）

**Convo — Chat once. Reuse always**

**聊一次，反复用**

Convo 是你的个人对话工作台。把一次有价值的对话，整理成下次能直接打开的工具。好用的提示词、操作步骤、填写模板和结论都可以留在同一页。下次点开，填入新数据，就能接着做。

[English](README.en.md) · [本版下载说明](docs/RELEASE_NOTES.md) · [使用手册](docs/MANUAL.md) · [常见问题](docs/HELP.md) · [隐私与备份](PRIVACY.md) · [更新记录](CHANGELOG.md) · [AGPL-3.0](LICENSE)

![Convo 分栏工作台，左侧打开本机工具，右侧继续最近使用的页面](docs/workbench.png)

## 先用一次，再打开看看

在 Windows x64 上解压 `Convo-Windows-x64.zip`，双击 `Convo.exe`。默认是透明桌面，卡片之间可以点击下方应用。使用内置工具无需模型账号，也无需安装 Python 或 Node.js。

点桌面指令栏的「窗口」进入分栏工作台，也可以用 `start-workspace.cmd` 直接启动。点窗口左上角的「指令栏」只保留悬浮输入框，点「窗口模式」返回。想回到透明桌面，点「桌面」。切换时会保留当前页面和未发送的指令。

**试试每周复盘。** 双击 [examples/review/start.cmd](examples/review/start.cmd)，填入本周目标、完成情况、卡点和下周行动，点「保存本周复盘」并确认。关闭程序再运行同一脚本，就能看到上次写下的行动。

| 下次想做什么 | 在 Convo 里这样做 |
| --- | --- |
| 继续用同一页 | 按 `Ctrl + Shift + H` 找到「每周复盘」，加入个人工作台。以后按 `Ctrl + J` 直接打开 |
| 留下当时的做法 | 在历史中点「追加」，写下提示词、步骤或结论，选择「追加备注」保存在本机 |
| 给另一个项目用同样的结构 | 按 `Ctrl + Shift + S` 将符合条件的页面保存为个人插件。新建标签后用「使用模板 名称」插入独立副本 |
| 对照多个任务 | 用 `Ctrl + Shift + N` 新建标签，`Ctrl + Tab` 切换。关闭标签后，已保存页面仍在历史中 |

![每周复盘中回填的一条示例记录](docs/review.png)

## 用对话做自己的工具

点指令框左侧，选择已登录的本机 CLI，或配置兼容 Chat Completions 的模型 API。可以从一个经常重复的问题开始。

> 每次读完一本书，我都想整理三个收获。做一个阅读手记，能填写书名、阅读日期、三个要点和一个准备尝试的行动。记录保存在本机，下面列出最近十次手记。

继续说「把三个要点合并成多行输入」「删掉说明，把行动放到书名下面」。后续对话可以直接增删、移动和修改原页组件。满意后把它加入工作台。保存本机插件时，历史记录留在原页，静态文字、选项和图表可能保留，请在分享前检查。

![同一窗口里的两个标签，左侧为复盘工具，右侧为修改过程。画面使用本机模拟模型](docs/tabs.png)

**也可以直接用现成的工具。** 按 `Ctrl + T` 打开账本、专注日志、阅读手记、运动日志等九个本机工具。另有[考试成绩登记](examples/grades/start.cmd)示例，支持按科目录入、回填和汇总。完整操作和快捷键见[使用手册](docs/MANUAL.md)。

## 选择合适的入口

| 要做的事 | 从这里开始 |
| --- | --- |
| 第一次使用 | [快速上手](开始使用.txt) · 解压后打开[离线图文手册](使用手册.html) · 程序内按 `F1` |
| 试试交互界面 | 本地打开 [index.html](index.html) 体验离线演示，点击左上角的 Convo 查看帮助和协议。保存工具和历史请使用 Windows 版 |
| 连接 CLI 或 API | [连接与故障排查](docs/HELP.md) · [模型配置与消息格式](docs/PROTOCOL.md) |
| 开发自己的工具 | [插件指南](docs/PLUGINS.md) · [内置工具定义](plugins/personal.convo.json) · [复盘示例](examples/review/review.convo.json) |
| 接入 Agent | 在「…」里复制 MCP 配置。参阅 [MCP 协议](docs/PROTOCOL.md) 和 [Python 示例](examples/agent.py) |
| 升级、备份、换电脑 | [数据位置、导出与恢复](PRIVACY.md) · [升级说明](CHANGELOG.md) |

## 数据与连接

- 个人工具、草稿和历史存放在本机。SQLite 数据库和备份默认未加密。升级前请备份历史库和个人插件。
- 发送指令会把指令和必要的上下文交给所选模型。本机 CLI 也可能联网。确认动作前请检查接收方和字段。天气查询使用 Open-Meteo。
- 关闭标签不会删除记录。已打开的标签、未发送指令和模型对话上下文只在当前进程中保留。重启后可以从历史找回保存过的工具。
- 当前版本没有跨设备同步或通用后台定时刷新。模型生成的行情页面需要真实数据源才能更新。

## 从源码构建

需要 Windows x64、稳定版 Rust 及配套 C++ 工具链、含 `fxc.exe` 的 Windows SDK 和 Python 3.11+。安装 rustfmt 和 Clippy 后，在项目根目录打开 PowerShell。

```powershell
.\scripts\build.ps1 -Test -Lint
.\target\release\convo.exe --workspace
```

使用 MinGW-w64 和 GNU Rust 时加 `-Gnu`。完整步骤见[构建与测试](docs/TESTING.md)。发布工具会生成带对应源码、协议、帮助和校验清单的 Windows 压缩包。

[项目架构](docs/ARCHITECTURE.md) · [贡献指南](CONTRIBUTING.md) · [报告安全问题](SECURITY.md) · [发布检查表](docs/RELEASE.md) · [代码仓库](https://gitee.com/wzheart/skyview) · [问题反馈](https://gitee.com/wzheart/skyview/issues)

## 开源协议与致谢

Copyright © 2026 Convo contributors.

Convo 的原创代码、文档和示例采用 [GNU Affero General Public License 第 3 版](LICENSE)（`AGPL-3.0-only`）。发布包附带 `Convo-source.zip`。分发或通过网络提供修改版时，请先阅读[许可说明](docs/LICENSING.md)。

感谢 [Argus](https://github.com/Ray-lea/Argus) 提供桌面交互与项目资料组织的参考。感谢 Rust、GPUI、gpui-kit、SQLite 和 Lucide 等项目的贡献者。第三方材料与数据来源见[声明清单](notices/README.md)。
