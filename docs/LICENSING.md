# Convo 开源协议与源码

## 项目许可

Copyright © 2026 Convo contributors.

个人工作台（Convo）的原创程序、文档和示例按 [GNU Affero General Public License 第 3 版](../LICENSE) 授权，SPDX 标识为 `AGPL-3.0-only`。你可以依照这份协议运行、研究、修改和再分发 Convo。项目按协议第 15、16 节提供免责声明与责任限制。完整条款以英文协议原文为准。

**Convo is free software.** You can redistribute it and modify it under the terms of the GNU Affero General Public License as published by the Free Software Foundation, version 3 only. Convo is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY, without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. You should have received a copy of the GNU Affero General Public License along with Convo. See [the full license](../LICENSE) or [GNU](https://www.gnu.org/licenses/agpl-3.0.html).

在程序中按 `F1`，选择「开源协议」可查看原文。在浏览器的离线预览中，点左上角 Convo，展开「查看完整协议」。也可在 PowerShell 中运行 `.\Convo.exe --license | Out-String`。这里的说明帮助定位相关条款，不代替协议或针对具体项目的法律意见。

### 如何核对下载的版本

从同一次发布中获取 Windows 包、项目源码、依赖源码和 `RELEASE-SHA256.txt`。先在下载目录核对压缩包的 SHA-256，再解压到新的目录。确认来源可信后，从程序目录运行下方命令。

```powershell
.\Convo.exe --build-info | Out-String
```

返回信息中的 `version` 是项目版本，`target` 是构建目标，`sourceFingerprint` 是编译输入指纹。可以和依赖包中的 `manifest.json` 对照。项目源码包还包含 `scripts/build_identity.py`，安装 Python 3.11 以上版本后，在解压出的源码根目录运行以下命令可重新计算指纹。

```powershell
python scripts\build_identity.py
```

指纹覆盖程序源码、构建文件、内嵌资源、协议和内置插件。核对手册、网页以及其他附件请使用压缩包校验清单。校验值本身不能认证发布者身份。

## 使用与分发

| 使用方式 | 需要关注的事项 |
| --- | --- |
| 在自己电脑上运行 | 可以本机使用。协议不要求把私人对话、填写数据或数据库随程序公开 |
| 分发原版或修改版源码 | 按第 4、5 节保留版权声明、协议和免责信息。修改版需显著标明修改及相关日期，并遵守对受覆盖作品整体的授权要求 |
| 分发二进制程序 | 按第 6 节提供对应源码。通过下载发布时，在同一位置提供同等便利、无需额外付费的源码访问方式，包含构建和安装需要的相关脚本 |
| 修改程序并通过网络向用户提供交互 | 按第 13 节向所有远程交互用户显著提供免费取得该修改版本对应源码的入口，指向部署版本所使用的源码 |

单纯使用 Convo 访问外部模型服务时，还需遵循该服务的条款。分享对话、模板或导出材料时，请确认其中的文字、数据和图片可公开。程序输出是否受本协议覆盖，取决于输出本身是否构成受覆盖作品，参见第 2 节。

## 获取对应源码

- `Convo-Windows-x64.zip` 内的 `Convo-source.zip` 收录本版项目源码、资源、锁文件、构建脚本、测试和说明文件。源码压缩包也可单独发布。
- `Convo-dependencies.zip` 收录该 Windows 构建所用 Cargo 依赖图中可下载的原始 crate 归档及其版本、来源和校验和。发布时将它放在程序和项目源码的同一下载位置。常规联网构建会通过 Cargo 获取锁定的依赖。
- 从[项目仓库](https://gitee.com/wzheart/skyview)获取代码时，请使用与程序一致的版本。运行 `.\Convo.exe --build-info | Out-String` 查看实际版本、构建目标和项目输入指纹。构建步骤参见[验证说明](TESTING.md)。

## 第三方许可

依赖、图标、网页库及数据集各自适用原作者或提供者的许可。发行包内的 `THIRD-PARTY-NOTICES.txt` 由目标平台的 Cargo 元数据生成，网页库声明随 `index.html` 保留。图标、布局、MPL 2.0 源码和天气数据来源见[第三方说明](../notices/README.md)。
