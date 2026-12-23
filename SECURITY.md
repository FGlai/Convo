# 安全问题报告

如发现未确认的数据发送、跨页面数据泄露、路径或命令越界、密钥显示问题，请先私下联系 [Convo 仓库维护者](https://github.com/FGlai/Convo)。请注明受影响版本，若能在最新版本中复现也请说明。暂不承诺固定响应时限。

- 可通过维护者主页提供的私信功能联系。若无法使用私信，请仅在[仓库问题区](https://github.com/FGlai/Convo/issues)请求建立私密渠道。请勿在公开帖中发布敏感复现材料。
- 提供版本、启动模式、影响范围、重现条件和脱敏步骤。请使用临时数据目录和虚构数据。请勿提供 API 密钥、完整历史库、CLI 凭据、内部地址或含个人内容的截图。
- 如果已有密钥泄露，立即到服务商撤销、更换，检查近期调用记录和额度。删除聊天或仓库中的字符串无法使旧密钥失效。

## 使用边界

Convo 以当前用户权限运行。内置 JSON 插件只允许受控组件和本机保存动作。模型、外部 Agent 和 CLI 属于不同的信任边界。请检查确认框中实际发送的字段、工具程序路径和允许调用的工具名。请勿启用来源不明的 MCP 配置、可执行文件或网关。

程序限制远程模型使用 HTTPS，回环地址可使用 HTTP。备份与 SQLite 历史库均未加密。发布包的 SHA-256 清单可以检测文件不一致，发布来源仍需独立核实。详情见[数据、隐私与恢复](PRIVACY.md)。

## Reporting in English

Contact the [maintainer](https://github.com/FGlai/Convo) privately. If no direct channel is available, open a public issue asking for a private contact method and omit sensitive details. Include the affected version, launch mode, impact and a minimal reproduction with synthetic data. Revoke exposed credentials immediately.
