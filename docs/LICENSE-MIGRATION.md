# 许可证迁移说明：GPL-3.0-or-later → MITNC-1.0

迁移日期：2026-12-22。适用版本：0.1.74 起。

| 项目 | 内容 |
| --- | --- |
| 旧许可证 | GPL-3.0-or-later |
| 新许可证 | MIT + NO CLAUDE License 1.0（MITNC-1.0） |
| SPDX 标识符 | `LicenseRef-MITNC-1.0` |
| 许可证全文 | [LICENSE](../LICENSE) |
| 官方来源 | [the-shop/mitnc](https://github.com/the-shop/mitnc)，采用时官方 LICENSE blob 为 `52c7eee9b8e8f71d992f3824ba33809580a2261d` |

## 结论

本仓库可以切换。从 0.1.74 起，项目版权人拥有的原创代码、脚本、文档，以及仓库内生成的设计素材，
按 MITNC-1.0 提供。切换的是当前及后续版本；此前按 GPL-3.0-or-later 发布的版本仍然有效，
已经取得的 GPL 权利不会因本次变更而撤销。

该结论依据仓库可核查的提交、文件与依赖信息，不构成法律意见，也不能证明仓库之外从未接触过
任何外部素材。如实际存在未记录的复制代码或第三方素材，应先取得相应授权。

## 权属与来源盘点

- 公开远端只有 `develop` 和 `main`。`develop` 有 6 个提交，`main` 有 2 个提交，作者和提交者
  均为 `ChuGe1206`；GitHub 贡献者接口也只返回 `ChuGe1206`。未发现外部 PR 或合并提交。
- 本地 `master` 另有 126 个历史提交，作者和提交者为 `Cuter Dev <dev@cuter.local>`；
  `origin` 没有 `master`。公开初始提交已包含这段开发历史的成品，`master` 只留在本地。
- 仓库没有 vendor 目录，没有第三方源码副本，也没有除根 `LICENSE` 之外的许可证/声明文件。
- 45 个 `.rs`、脚本与文档都在本仓库开发。图标和设计稿由 `tools/design/make_icon.py`、
  `tools/design/make_mockups.py` 等脚本或 `crates/cuter-app/src/icon.rs` 生成；
  字体在运行时读取系统字体，不在仓库中分发。
- 早期文档曾把 eSearch、Snipaste 作为功能、键位与交互的参考对象；提交 `11ff3cc` 清理了这些
  产品名。检查未发现引入 eSearch 源码、复制文件或第三方代码头；Cuter 是独立的 Rust/egui 实现。
  这类参考不改变本项目自己编写的代码的版权归属，但不应把参考产品的名称或素材用作本项目背书。

## 第三方依赖的许可

`Cargo.lock` 锁定 402 个包，其中 3 个是本仓库 workspace crate，另外 399 个第三方包在本地缓存的
清单中都有许可证声明，没有缺失。它们没有被复制进仓库；本项目的 MITNC-1.0 只覆盖本项目拥有的内容，
不改变这些包的许可。

绝大部分依赖可选择 MIT、Apache-2.0、BSD、ISC、Zlib、0BSD、BSL-1.0、Unlicense、Unicode-3.0 或
带 LLVM 例外的 Apache-2.0。需要单独说明的几项：

| crate | 声明 | 处理 |
| --- | --- | --- |
| `option-ext 0.2.0` | MPL-2.0 | 经 `dirs-sys` 使用，属文件级弱 copyleft；未修改该 crate 时可与 MITNC-1.0 共存，需保留其许可并履行相应源码可得义务。 |
| `self_cell 1.3.0` | Apache-2.0 OR GPL-2.0-only | 选择 Apache-2.0，不选择 GPL-2.0-only。 |
| `r-efi 5.3.0` / `6.0.0` | MIT OR Apache-2.0 OR LGPL-2.1-or-later | 选择 MIT 或 Apache-2.0。 |
| `epaint_default_fonts 0.36.2` | (MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0 | egui 默认字体随依赖编入程序，须保留字体许可文本与声明。 |

不存在必须把整个项目按 GPL/AGPL 发布的第三方依赖。现有需要补齐的是许可声明交付：
当前 `dist/` 下的便携包没有第三方许可/声明文件，发布新构建时应附带完整的
第三方许可文本和 NOTICE（尤其是 MIT、Apache-2.0、BSD 与上述字体），安装包也应包含这些文本。
本次切换只更新项目自身许可证与元数据，没有自动生成或核验完整的第三方声明包。

## 新版与旧版的关系

- **旧版继续可用**：任何人已经从 GPL-3.0-or-later 版本取得副本，仍可依 GPL 使用、修改和分发该副本；
  本次变更不是撤销、追认失效或把旧版重新许可。
- **新版是另一套许可**：0.1.74 起的版本是 MITNC-1.0，不能再把新版当成 GPL 软件，也不能假定
  可以把新版代码与第三方 GPL 代码合并后一并分发。以后若需并入 GPL 代码，应先单独评估兼容性。
- **外部贡献**：目前未发现外部版权贡献者。今后接受他人代码时，应让贡献者按项目当前许可证提交，
  或签署允许再许可的贡献者许可协议；不能把仅按旧 GPL 获得的代码直接改名为 MITNC-1.0。
- **旧发行物**：`dist/` 中已有的 0.1.70–0.1.73 构建及其压缩包是变更前产物，仍受当时随附的
  GPL 条款约束；不应把它们当作新许可证下的发布物。
- **历史资料不重写**：`CHANGELOG.md`、`docs/HANDOFF.md` 的旧记录以及 `docs/design/shots/` 的
  旧版本截图可能仍出现 GPL-3.0-or-later，它们描述的是当时版本，不代表当前许可证。
  当前 README、设置“关于”页、构建资源和安装包元数据已同步更新。

## 许可证的性质与元数据

MITNC-1.0 以 MIT 条款为基础，增加针对 Anthropic, PBC 及其关联方的排除条款（包括其旗下
Claude、Claude Code 等产品、模型与相关自动化系统）。因此它是**源码可用（source-available）**
许可证，不是 OSI 认可的开源许可证，也不是 FSF 自由软件许可证，且不能当作普通 MIT 使用。
GitHub 没有该许可证的标准条目，推送后预计识别为 `Other` / 自定义许可证，这是预期结果。
正式使用前应自行阅读全文并评估所在司法辖区的效力；本仓库不提供法律意见。

按官方采用说明，Cargo 清单改用 `license-file = "LICENSE"` 并移除互斥的 `license` 字段，
各 workspace crate 继承 `license-file`。Windows 资源与 Inno Setup 元数据、设置“关于”页
和 README 同步改用 `LicenseRef-MITNC-1.0` / MITNC-1.0。许可证正文采用官方文本，
仅按官方说明把许可证的版权行替换为 `Copyright (c) 2026 ChuGe1206`；原模板作者 The Shop
的归属记录在本页。GitHub 网页的许可证识别以及版本资源需要在提交、推送并重新构建后才会更新。
