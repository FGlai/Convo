# 第三方材料与数据来源

Convo 的原创内容采用 [GNU AGPL 第 3 版](../LICENSE)（`AGPL-3.0-only`）。以下材料保留各自的许可与署名。对应源码与分发须知见[许可说明](../docs/LICENSING.md)。

## 随程序提供的材料

| 材料 | 来源与说明 |
| --- | --- |
| Windows 依赖 | `scripts/release.py` 从实际目标的 Cargo 依赖图收集包名、版本、许可标识、上游地址和许可正文，生成为发行目录的 `THIRD-PARTY-NOTICES.txt`。清单包含构建工具。主要依赖包括 [GPUI Kit](https://crates.io/crates/gpui-kit)、GPUI、[rusqlite](https://crates.io/crates/rusqlite) 和 [SQLite](https://sqlite.org/copyright.html) |
| 图标 | [Lucide](https://lucide.dev/) 的版权和 ISC、MIT 许可见 [lucide.txt](lucide.txt) |
| 布局 | [Taffy 0.16.1](https://crates.io/crates/taffy/0.16.1) 的 MIT 许可见 [taffy-0.16.1.txt](taffy-0.16.1.txt) |
| option-ext | [0.2.0 源码](https://crates.io/api/v1/crates/option-ext/0.2.0/download) 按 [MPL 2.0](https://www.mozilla.org/MPL/2.0/) 提供。发行包附带未经修改的 `notices/option-ext-0.2.0.crate`，打包时比对 `Cargo.lock` 中的校验和 |
| 离线预览 | [index.html](../index.html) 内嵌 React、React DOM、htm、Zod 及相应许可声明。重新生成页面时保留这些声明 |

打包步骤和平台要求见[发行检查表](../docs/RELEASE.md)。报告缺漏时请提供包名、版本、上游地址及对应文件。

## 天气与地名

天气图表的数据来自 [Open-Meteo](https://open-meteo.com/)。Convo 使用其[地理编码](https://open-meteo.com/en/docs/geocoding-api)、[天气预报与过去日值](https://open-meteo.com/en/docs)和[历史天气](https://open-meteo.com/en/docs/historical-weather-api)接口。地名来源包括 [GeoNames](https://www.geonames.org/)。天气模型日值与站点实测可能有差异。

Convo 对天气日值筛选、配对、排序、汇总并作图。使用或转发数据时请按 [Open-Meteo 服务条款](https://open-meteo.com/en/terms)及[署名 4.0 国际许可](https://creativecommons.org/licenses/by/4.0/)保留数据来源和加工说明。部署或商业使用前请核对服务额度、订阅要求及所用数据集的适用条款。

## 参考与外部工具

[Argus](https://github.com/Ray-lea/Argus) 为桌面交互和说明文档组织提供参考。模型服务、CLI 程序、Python 及用户指定的 MCP 服务由使用者自行选择和配置，遵循各自条款。Convo 的测试脚本和随包示例不提供第三方账号或密钥。
