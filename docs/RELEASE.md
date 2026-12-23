# Convo 开源发布检查表

这份清单供维护者在 Windows x64 上准备和核对发布材料。下载后怎样打开、怎样找回上次用过的工具，请看[使用手册](MANUAL.md)。

可将[本版发布说明](RELEASE_NOTES.md)用作下载页正文。上传前再次核对版本、签名状态、文件名和适用平台。

## 1. 确认公开范围

- [ ] 核对项目名、仓库地址、问题反馈入口和授权范围。检查根目录 [LICENSE](../LICENSE)、[第三方材料](../notices/README.md)、[数据说明](../PRIVACY.md)和[安全报告方式](../SECURITY.md)。
- [ ] 确认有权公开提交的代码、原有版本、截图、图标、示例数据和文档。若从已有仓库直接开放访问，单独审阅完整 Git 历史、分支、标签、远端附件和提交者信息。清理工作区不会移除旧提交中的文件。发现已暴露的凭据应先撤销或轮换。
- [ ] 核对 `Cargo.toml`、`Cargo.lock`、`assets/convo.rc` 和[变更记录](../CHANGELOG.md)中的版本、日期及升级说明。维护的下载地址或仓库若发生变化，更新中英文首页、贡献指南、安全说明、许可说明和 Cargo 元数据。
- [ ] 检查 `git status --short --branch`、`git diff --check`、`git diff --cached --check`。逐项确认应跟踪的新增文件、删除与重命名，尤其是示例、图片、协议和生成后的两个 HTML 文件。
- [ ] 将要提供的源码路径按字典顺序列入 `scripts/source-files.txt`。便携版资源单独列在 `scripts/check_public.py` 的 `PUBLIC` 中。检查这两份清单，尤其是示例模型配置、CLI 路径、截图背景和源文件内的测试数据。修改清单会改变打包内容。

打包读取当前工作区中的清单文件，包含清单里的未提交修改。公开发布时建议从准备打标签的干净版本再次构建、打包和验证。`.gitignore` 和检查脚本只能拦截部分风险。不要上传整个工作目录、`dist` 目录、`.local`、`target`、数据库、个人插件、对话、日志或本机验收报告。

## 2. 构建与检查

从项目源码根目录打开 PowerShell。先按[构建与测试](TESTING.md)准备工具链、测试依赖和可交互的 Windows 桌面。每步检查退出码，任一步报错时先处理错误再继续。

```powershell
python scripts\pack_web.py
python scripts\pack_manual.py
python scripts\check_public.py
python tests\test_distribution.py -v
.\scripts\build.ps1 -Test -Lint
.\target\release\convo.exe --build-info | Out-String
python scripts\release.py
.\.local\testenv\Scripts\python.exe scripts\verify.py --bundle .\dist\Convo-Windows-x64.zip --suite all --out .\target\release-check.json
```

- GNU Rust 和 MinGW-w64 构建时，给 `build.ps1` 加 `-Gnu`。打包使用程序报告的 Windows 目标和本机 Cargo 缓存。打包时需保留构建时的 Cargo 环境及该目标的原始 `.crate` 文件。若缓存被清理，使用相同的 Rust 工具链和 `CARGO_HOME`，执行 `cargo fetch --locked --target <程序报告的目标>` 后重试。
- 另存候选版可使用 `python scripts\release.py --out-dir target\candidate`，然后把验收命令中的 ZIP 改到相同目录。`--sync-extracted` 可同步输出目录下已有的 `Convo` 解压副本。遇到已修改的发行文件会停止同步。
- 打包检查版本、指纹、嵌入的协议、示例、网页和手册。它使用固定归档时间，按 `Cargo.lock` 校验本目标依赖，并逐项比对归档内容。输入文件、构建工具和压缩库版本不同都可能改变结果。
- 脚本不附加数字签名。若要使用 Authenticode，应在打包前对受信任的构建签名，签名后重新生成压缩包、校验清单并用同一份 EXE 验收。`--match-build` 可指定参考程序。

### 生成可打印的手册

需要提供纸质版或单独的 PDF 下载时，安装网页测试所用的 Chromium 和 `playwright-core`，再运行 `node scripts\print_manual.cjs`。脚本从当前离线手册排版，在 `output/pdf/Convo-使用手册.pdf` 生成带目录链接的 A4 文件。页高超限时会提示需要调整的页码。发布前核对文字、链接、分章、图片、页码和换行。该文件可作为单独的阅读附件，三个 ZIP 的校验清单不包含它。

## 3. 从用户视角复查

1. 将 Windows ZIP 解压到新的中文路径。用空的 `CONVO_DATA_DIR` 启动 `Convo.exe`，检查透明区域点击、`F1` 帮助、开源协议和「完整手册」。断网打开 `使用手册.html`，试搜「复盘」「备份」。
2. 运行 `examples\review\start.cmd`，提交一条虚构记录，再次打开后回填。将工具加入工作台，检查快捷菜单、历史和标签恢复。打开 `examples\grades\start.cmd`，确认不同工具的记录保持独立。
3. 使用测试模型确认追问能换控件、减少内容、调整顺序，普通答复可以从对话里读到。用旧版测试数据的副本演练[升级与恢复](../PRIVACY.md)。
4. 把 `Convo-source.zip` 解压到另一个目录，从里面重新运行公开文件检查、两个 HTML 的 `--check` 及构建。检查 `Convo-dependencies.zip` 中 `manifest.json` 的目标、版本和指纹与程序输出一致。查看依赖许可有无变化。

## 4. 同一版本提供的下载

| 文件 | 用途 |
| --- | --- |
| `Convo-Windows-x64.zip` | 面向 Windows 用户。含程序、启动器、离线手册、示例、第三方声明和本版项目源码 |
| `Convo-source.zip` | 便于开发者直接取得项目源码。与 Windows 包内同名文件逐字节一致 |
| `Convo-dependencies.zip` | 目标依赖图的原始 crate 归档及版本、来源、许可标识和校验和。构建工具链和 Cargo 索引需另备 |
| `RELEASE-SHA256.txt` | 上述三个 ZIP 的 SHA-256。Windows ZIP 内另有逐文件的 `SHA256SUMS.txt` |

将这四个文件放在同一个版本的下载位置，保留同等便利的对应源码入口。填写版本号、更新内容、升级提示、支持的 Windows 架构、签名状态与已知限制。修改版或通过网络提供的修改版还需留意[许可说明](LICENSING.md)。不要只提供一个 EXE，也不要把本地调试日志当作发布附件。

在下载目录核对三个压缩包即可发现传输损坏。应另行确认发布者身份和清单来源。

```powershell
Get-Content -LiteralPath .\RELEASE-SHA256.txt | ForEach-Object {
    $expected, $file = $_ -split '  ', 2
    if ($file -notin @('Convo-Windows-x64.zip', 'Convo-source.zip', 'Convo-dependencies.zip')) {
        throw 'Unexpected filename'
    }
    if ((Get-FileHash -Algorithm SHA256 -LiteralPath $file).Hash -ne $expected) {
        throw "Checksum mismatch in $file"
    }
    Write-Host "OK $file"
}
```

仓库和发布附件由维护者在审阅完成后单独上传。构建、打包和验收脚本只在本机生成产物。
