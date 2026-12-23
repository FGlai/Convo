# 参与 Convo

欢迎描述你在个人电脑上反复遇到的任务。比如一份按月维护的账本，哪些字段需要连续录入，跨月补记怎样处理，关掉窗口第二天希望看到什么。这样的反馈能帮助我们判断应改进哪条组件契约、哪个交互或哪份插件。

本项目采用 [GNU AGPL 第 3 版](LICENSE)（`AGPL-3.0-only`）。提交补丁前，请确认你有权以相同协议贡献这些内容，保留第三方作者署名和许可声明。引入依赖、字体、图片、模型产出或示例数据时，请说明来源、使用权限及对分发的影响。

## 提交问题前

1. 在「…」菜单底部查看版本和当前进程路径。核对打开的是哪份包、是否使用 `--workspace`、`--tool` 或其他参数。粘贴路径前隐去用户名和私人目录。
2. 用虚构资料和新的 `CONVO_DATA_DIR` 尝试复现。说明 Windows 版本、缩放比例、启动方式、操作步骤、预期和实际结果。只在相关时说明模型适配器或插件版本。
3. 到[问题区](https://gitee.com/wzheart/skyview/issues)查找已有报告。可附最小 NDJSON、插件片段或已裁切的截图。透明画布后面的应用也可能出现在截图里。
4. 不要附上密钥、整份历史库、真实表单、配置、聊天或终端日志。涉及泄露、越权或未确认发送时按[安全说明](SECURITY.md)私下联系。

## 选择改动范围

| 要解决的问题 | 从这里开始 | 验收时关注 |
| --- | --- | --- |
| 一套可以长期复用的工具 | [插件格式](docs/PLUGINS.md) | 纯 JSON 能否独立安装、复用、复制和换个人目录 |
| 多类工具缺少同一种能力 | [架构与数据流](docs/ARCHITECTURE.md) | 优先扩展通用属性、渲染或数据视图。业务字段和标题放在插件中 |
| Agent 收到旧消息或提交范围不符 | [消息协议](docs/PROTOCOL.md) | 乱序、重复、缺片、取消、迟到、确认范围和同页修复 |
| 历史记录或备份异常 | [数据边界与恢复](PRIVACY.md) | 旧库升级、写入失败回滚、重启、并发编辑、明细和汇总一致性 |

## 本地开发

从当前分支建立工作分支。确认 `git status --short --branch`，保留已有本地修改。工具链和桌面要求见[测试指南](docs/TESTING.md)。

```powershell
.\scripts\build.ps1 -Test -Lint
python scripts\pack_web.py --check
python scripts\pack_manual.py --check
python scripts\check_public.py
python tests\test_distribution.py -v
git diff --check
```

- 使用 GNU Windows 工具链可加 `-Gnu`。已有完整缓存时可加 `-Offline`。依赖版本由 `Cargo.lock` 锁定。
- 编辑浏览器预览时修改 `web/` 或共享资源，执行 `python scripts\pack_web.py` 更新 `index.html`。调整组件同时检查原生渲染、目录示例、字段校验、错误提示、窄窗口和离线预览。
- 新增消息或持久化行为时，先写能重现问题的用例，再验证成功、失败与重试。使用临时数据库及回环服务，避免依赖私人账号。可从 `tests/session.rs`、`tests/plugins.rs` 和 `tests/windows_personal.py` 找到完整流程。
- 截图、ZIP、性能报告、个人数据与本地工具链放在自己的工作目录中。只将审阅过、确实需要的示例和说明图片纳入发行清单。

## 说明改动

说明对应的问题、用户可见的变化、受影响的契约、旧数据或旧客户端兼容方式，以及执行过的命令和未测范围。界面变化请标明布局和测试 EXE 的版本及构建指纹。影响公开接口时一并更新文档、可执行示例和[变更记录](CHANGELOG.md)。发布前使用[发行检查表](docs/RELEASE.md)。

## In English

Describe a repeatable workflow, the expected outcome and the smallest example that reproduces the issue. Include your Windows build, display scale, app version and launch options. Use a fresh profile and fictional data. Keep secrets and history files out of public reports. Please [report security issues privately](SECURITY.md). Contribute only material you may license under [AGPL-3.0-only](LICENSE). Retain third-party attribution and document any new dependencies.
