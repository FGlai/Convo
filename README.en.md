# Convo · Personal conversation workspace

**Convo — Chat once. Reuse always**

**聊一次，反复用**

Convo turns a useful conversation into a tool you can open again. Keep the prompt, the steps and the result with the form you use each week. Next time, open the same page, enter what changed and pick up where you left off.

[简体中文](README.md) · [Release notes](docs/RELEASE_NOTES.md) · [User manual](docs/MANUAL.md) · [Troubleshooting](docs/HELP.md) · [Data and recovery](PRIVACY.md) · [License](LICENSE)

![Convo workspace with built-in tools on the left and recently used pages on the right](docs/workbench.png)

## Try it on Windows

Extract `Convo-Windows-x64.zip` into a writable folder. The interface is in Simplified Chinese. The native Windows x64 app and built-in tools run without a model account, Python, Node.js or WebView.

1. Start `Convo.exe` for a transparent desktop canvas, or `start-workspace.cmd` for a two-pane window. Clicks in empty desktop areas reach other applications. Click **窗口** on the desktop dock to open the window. In the top left, **桌面** returns to the desktop and **指令栏** opens the floating command bar. Click **窗口模式** on the bar to return to the window with your draft intact.
2. For a ready-made example, run [examples/review/start.cmd](examples/review/start.cmd). Enter a weekly goal, what you finished, a lesson and one next step. Click **保存本周复盘** and confirm.
3. Close the app, then run the same launcher. Check the last action in the table. To pin the page, press **Ctrl+Shift+H**, find **每周复盘** and add it to your workspace. Use **Ctrl+J** to open it again.
4. In history, use **追加** to keep the useful prompt and decisions as a local note. To start a separate project, save a compatible page as a personal plugin with **Ctrl+Shift+S** and insert a copy in a new tab.

![A weekly review and a saved record loaded back into its fields](docs/review.png)

For an offline browser tour, open [index.html](index.html) locally. Click **Convo** for help and the full license. The [illustrated manual](使用手册.html) is searchable offline in Simplified Chinese. The desktop app provides saved pages, model connections, plugins and SQLite history.

## Design a tool in conversation

Choose a provider on the left of the command box. Select an installed CLI that you have signed into or configure a Chat Completions API. Try this request.

> Make a reading journal. Let me enter a book title, date, three takeaways and one action. Save entries locally. Show the ten most recent entries below the form.

Follow up with “Combine the takeaways into a multiline field” or “Remove the introductory text and move the action under the title.” You can undo the latest structural edit. A full redesign switches to an independent page after validation and keeps the original in history.

![Editing a weekly review in a separate tab with a local mock provider](docs/tabs.png)

| Task | Shortcut or entry point |
| --- | --- |
| In-app help and license | **F1** |
| Reopen a built-in tool with its data | **Ctrl+T** or `Convo.exe --tool ledger` |
| Add a component or insert a template copy | **Ctrl+N** |
| New tab, next tab, previous tab | **Ctrl+Shift+N**, **Ctrl+Tab**, **Ctrl+Shift+Tab** |
| Close a tab or reopen it | **Ctrl+W**, **Ctrl+Shift+T** |
| Open the conversation, raw stream or local records | **Ctrl+B** |
| Find saved pages or manage cards | **Ctrl+Shift+H**, **Ctrl+Shift+L** |
| Toggle click-through or window visibility | **Ctrl+Alt+X**, **Ctrl+Alt+Space** |
| Cancel generation or dismiss a dialog | **Esc** |

## Data and integrations

- Pages, drafts and records are stored in a local, unencrypted SQLite database. Back it up with **… → 备份本地历史库**. Copy personal templates and backgrounds separately. Open tabs and provider conversations are kept in memory for this session.
- New profiles use `%LOCALAPPDATA%\Convo`. Set `CONVO_DATA_DIR` to isolate a profile. If no new database exists, Convo can reuse a previous Skyview database in place. Back up before upgrading. See [storage details](PRIVACY.md).
- **CLI** supports Codex CLI, Qwen Code, Claude Code, Gemini CLI and Ollama. Check the program path and account first. A local executable can still contact a remote service.
- **API** accepts a Chat Completions endpoint, a model ID and a temporary key or the name of an environment variable. Use HTTPS for remote providers. See [example configuration](examples/model.remote.json).
- **MCP** uses standard input and output. Use `--mcp-config` to generate a client entry. Review every external program, allowlist and confirmation. [Protocol](docs/PROTOCOL.md) · [Python example](examples/agent.py)
- **Plugins** are declarative JSON. Copy a `*.convo.json` file into the personal `templates` directory or point `--templates` at a separate folder. Existing pages retain saved definitions. [Plugin guide](docs/PLUGINS.md)

Local saves stay on the machine. Sending a prompt shares the prompt and relevant context with the provider. Weather queries use Open-Meteo. Review static content before sharing a plugin. Convo does not provide cross-device sync or a general background scheduler.

## Build and contribute

Use Windows x64, stable Rust with rustfmt and Clippy, a matching C++ toolchain, the Windows SDK with `fxc.exe` and Python 3.11 or later. Run these commands in PowerShell from the project root.

```powershell
.\scripts\build.ps1 -Test -Lint
.\target\release\convo.exe --workspace
python scripts\release.py
```

Use `-Gnu` for GNU Rust and MinGW-w64. For the full suite, see [testing](docs/TESTING.md) and the [release checklist](docs/RELEASE.md).

[Architecture](docs/ARCHITECTURE.md) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) · [Issues](https://gitee.com/wzheart/skyview/issues)

## License

Copyright © 2026 Convo contributors.

Convo's original code, documentation and examples are licensed under the [GNU Affero General Public License version 3 only](LICENSE) (`AGPL-3.0-only`), without warranty. The Windows package includes `Convo-source.zip`. See the [licensing guide](docs/LICENSING.md) and [third-party notices](notices/README.md). Thanks to [Argus](https://github.com/Ray-lea/Argus) for inspiration on desktop interaction and documentation, and to the Rust, GPUI, gpui-kit, SQLite and Lucide communities.
