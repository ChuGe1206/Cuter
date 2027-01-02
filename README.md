# Cuter

[![License](https://img.shields.io/badge/license-MITNC--1.0-red.svg)](LICENSE)
[![Release](https://img.shields.io/github/v/release/ChuGe1206/Cuter)](https://github.com/ChuGe1206/Cuter/releases/latest)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011%20x64-0078d4)](https://github.com/ChuGe1206/Cuter/releases/latest)
[![Rust](https://img.shields.io/badge/rust-1.88%2B-dea584)](rust-toolchain.toml)

Windows 上的截图与标注工具。按下热键后先冻结整个桌面再显示遮罩，框选过程画面不会变动；截图可以标注、复制、保存或贴回屏幕，也能把滚动的长页面拼成一张长图，或者框出一块区域识别成文字。

Rust + egui 实现，单个 exe，不需要安装运行时。

**[下载最新版](https://github.com/ChuGe1206/Cuter/releases/latest)**

## 目录

- [截图](#截图)
- [功能](#功能)
- [安装](#安装)
- [快速上手](#快速上手)
- [配置与数据](#配置与数据)
- [从源码构建](#从源码构建)
- [项目结构](#项目结构)
- [测试与验证](#测试与验证)
- [性能](#性能)
- [已知限制](#已知限制)
- [反馈问题](#反馈问题)
- [许可证](#许可证)

## 截图

框选区域，八向控制点可调整，下方是标注工具条：

![框选截图](docs/design/shots/0.1.70-overlay.png)

识别文字：左侧是图，右侧是文字，点框复制该行，悬停文字高亮对应框：

![识别文字](docs/design/shots/0.1.70-ocr.png)

设置界面：

![设置界面](docs/design/shots/0.1.70-settings.png)

## 功能

**截图**

- 全屏冻结后框选，画面与按下热键时完全一致
- 吸附到窗口边缘、屏幕中线与控件边界，按住 `Alt` 临时关闭吸附
- 八向控制点、方向键微调（`Shift` 加速）、`Ctrl+A` 全选、`Ctrl+R` 复原上次选区
- 双击确认，右键取消，`Esc` 退出

**标注**

- 矩形、椭圆、箭头、画笔、荧光笔、马赛克、模糊、文字、序号
- 颜色、线宽、字号可调，支持撤销与重做
- 标注在导出时才栅格化，预览与导出结果一致

**贴图**

- 截图直接贴回屏幕，滚轮缩放，可调不透明度、投影、鼠标穿透
- 贴图可以分组，`Alt+H` 隐藏或显示整组，`Alt+G` 切换分组
- 按住 `Ctrl` 把贴图拖进资源管理器或其他应用，对方会收到一个图片文件

**滚动截屏**

- 框好区域后自行滚动目标窗口，程序定时抓取同一块区域并按行匹配拼接
- 支持纵向与横向，往回滚不会产生重复内容
- 也可以让程序替你滚（`A` 键），对忽略合成滚轮的程序无效

**识别文字**

- 默认使用 Windows 自带的 OCR，离线运行，不下载模型
- 结果面板支持逐行对照，点框复制单行，悬停高亮
- 可以改用自己搭建的 PaddleOCR hubserving 服务，配置里填接口地址即可

**截图历史**

- 每次成功交付的截图都保留一份无损原图
- 托盘菜单可以翻回去重新复制、重新贴图或删除

**命令行**

```shell
cuter --full --out shot.png      # 截取整个桌面
cuter --monitor -m 1             # 截取指定显示器
cuter --region 100,100,800,600   # 截取指定区域
cuter --pin                      # 把剪贴板图片贴到屏幕上
cuter --tray                     # 启动并驻留托盘
```

**界面** 中英双语，设置 → 通用里切换。

## 安装

从 [Releases](https://github.com/ChuGe1206/Cuter/releases/latest) 下载任意一种，均为 Windows 10/11 x64：

| 形式 | 文件 | 说明 |
|---|---|---|
| 便携版 | `cuter-<版本>-portable-x64.zip` | 解压即用，配置、日志、截图历史都在 exe 旁边，不写系统目录 |
| 安装版 | `cuter-<版本>-x64-setup.exe` | 默认装到 `%LOCALAPPDATA%\Programs\Cuter`（可改到 D 盘等），配置、日志、历史、默认截图都在安装目录；卸载连同这些数据一起清理 |

程序未做代码签名，首次运行 Windows 会提示「未知发布者」。介意的话使用便携版，并把解压目录加入 Defender 排除项。

## 快速上手

1. 双击 `cuter.exe`，程序驻留托盘
2. 按 `Alt+C` 框选区域
3. 需要标注就用下方工具条，不需要就直接回车保存或 `Ctrl+C` 复制

默认热键（设置 → 快捷键里可以改）：

| 操作 | 热键 |
|---|---|
| 框选截图 | `Alt+C` |
| 截取当前显示器 | `Alt+X` |
| 滚动截屏 | `Alt+S` |
| 贴图（剪贴板图片） | `Alt+V` |
| 隐藏或显示全部贴图 | `Alt+H` |
| 切换到下一个贴图组 | `Alt+G` |
| 识别文字 | `Alt+O` |

框选状态下另有：`Enter` 保存、`Ctrl+C` 复制、`Ctrl+O` 识别、`Ctrl+A` 全选、`Esc` 取消。

## 配置与数据

| 模式 | 配置文件 | 日志 | 截图历史 |
|---|---|---|---|
| 便携版 | `config.toml`（exe 旁边） | `logs\cuter.log` | `data\history\` |
| 安装版 | `<安装目录>\config.toml` | `<安装目录>\logs\cuter.log` | `<安装目录>\data\history\` |

便携模式通过 exe 旁边的空文件 `cuter.portable` 触发。配置文件损坏时程序会备份原文件（带时间戳）并回退默认值，状态栏会提示备份位置。

安装版（0.1.96 起）在安装目录同时放 `cuter.portable` 与 `cuter.installed` 标记：配置、日志、历史和默认截图（`<安装目录>\Screenshots`）统一放在安装目录。升级首次启动会自动把旧版分散在 `%APPDATA%\Cuter`、`%LOCALAPPDATA%\Cuter\history`、`%USERPROFILE%\Pictures\Cuter` 的数据迁入；卸载会删除安装目录里的程序与这些数据（保存到其他自定义目录的图片除外）。

设置 → 诊断可以查看捕获后端、启动耗时、显示器信息，并提供打开配置目录与日志目录的入口。

## 从源码构建

需要 Rust 1.95 或更高版本、MSVC 工具链，Windows 10/11 x64（与 `Cargo.toml` 的 `rust-version` 和 CI MSRV job 一致）。

以上工具只是**构建机**要求。仓库 `.cargo/config.toml` 为 `x86_64-pc-windows-msvc` 启用
`-C target-feature=+crt-static`，发布 exe 将 MSVC C 运行库静态链接；便携包与安装包用户
**无需安装 Rust、Visual Studio/MSVC、Windows SDK 或 VC++ Redistributable**，在 Windows 10/11 x64 上解压/安装即可运行。
`portable_zip.ps1` 与 `build_installer.ps1` 会拒绝打包仍带 `VCRUNTIME140*.dll`/`MSVCP140*.dll`/UCRT
动态导入的 exe，避免再次发出依赖构建机环境的产物。

```shell
cargo build --release                 # 产物：target\release\cuter.exe
cargo test --workspace                # 单元测试，无需桌面
```

打包产物（可选，需要 Inno Setup，脚本会自动下载免安装版本）：

```shell
powershell -File .\tools\package\portable_zip.ps1      # dist\cuter-<版本>-portable-x64.zip
powershell -File .\tools\package\build_installer.ps1   # dist\cuter-<版本>-x64-setup.exe
```

修改图标后需要重新生成 ico 文件，否则资源段里仍是旧图标：

```shell
cargo run -p cuter-app --example dump_icon -- crates/cuter-app/assets/cuter.ico
```

## 项目结构

| crate | 职责 |
|---|---|
| `cuter-core` | 位图、几何、屏幕捕获、滚动拼接、OCR 接口、配置。不依赖窗口库，可无头测试 |
| `cuter-ui` | 遮罩、工具条、标注、贴图、各面板、主题与 i18n |
| `cuter-app` | 窗口与视口、托盘、全局热键、单实例、桌面集成 |

`tools/probe/` 是桌面端到端探针，`tools/ci/check.ps1` 是提交门禁，`tools/package/` 是打包脚本。

## 测试与验证

截图类软件的很多行为单元测试证明不了：像素内容是否正确、遮罩里会不会混进自己的窗口、托盘按 `Esc` 是否关闭、贴图拖进资源管理器对方能否收到。因此项目提供一组真实操作桌面的探针：开窗口、发按键、抓屏幕，对着像素和日志断言。

```shell
cargo test --workspace                             # 505 个默认测试通过（另有 11 个 ignored，需要桌面、外网或模态框）
powershell -File .\tools\probe\run_all.ps1         # 32 个桌面探针，约 25 分钟
powershell -File .\tools\probe\run_all.ps1 -Quick  # 26 个快速探针，约 5 分钟
powershell -File .\tools\ci\check.ps1              # 提交门禁：clippy + 单测 + i18n + 文档引用 + release 构建
```

探针退出码：`0` 通过，`1` 失败，`2` 环境不允许运行（例如键盘被其他程序占用）。跳过不等于通过，`run_all.ps1` 会单独列出。

### 0.1.100 验收快照（2026-01-02）

- `cargo test --workspace`：**505 passed / 0 failed / 11 ignored**（Windows x64 MSVC 目标；
  ignored 是需要交互桌面、模态另存为对话框、外网或真实 Paddle 服务的既有测试，**不算通过**）。
- `cargo clippy --workspace --all-targets -- -D warnings`：exit 0；`cargo build --release` 成功，
  `target/release/cuter.exe` 为 **11,347,456 字节**，FileVersion **0.1.100**（静态 CRT、事件驱动待命、键盘录制热键、电源守护握手/重启竞态修复）。
  同版便携包 `dist/cuter-0.1.100-portable-x64.zip` 为 **5,083,104 字节**，
  其解压自运行/日志隔离自检 PASS；安装包 `dist/cuter-0.1.100-x64-setup.exe` 为 **5,802,603 字节**，**没有**把安装包探针算作已跑。
- `dumpbin /dependents` 确认 0.1.96/0.1.97 只导入 Windows 系统 DLL，无 VCRUNTIME140/MSVCP140/UCRT API-set 动态运行库；本轮按0.1.97说明口径沿用。
- i18n 为 keys 495 / entries 512 / MISSING 0；HANDOFF 122 个（本轮文档引用检查未完成最终全量运行）
  唯一小节；配置审计 exit 0；34 个探针脚本纯 ASCII 无 BOM。
- **32 个探针 / Quick 26 个是当前套件的发现数量**，不是“全部通过”的数字。本次验证只跑无头
  单测、clippy、构建及便携包自检，**未批量运行桌面探针**，也未执行 11 个 ignored 测试；
  需要真实键鼠、注册表、通知、混合 DPI 或多屏的行为仍须在交互式真机复验。详见
  `docs/BUG-AUDIT.md` 的全量台账与验收记录。

## 性能

以下数字是 **0.1.54 发出包在开发机（1080p、125% 缩放、单显示器）上的重测记录，0.1.55
写回本表**（见 `docs/HANDOFF.md` 第 76 节），**不是 0.1.70 至 0.1.98 的重新实测，也不是后续版本的
性能保证**。0.1.56 起增加了闲置工作集回收，0.1.62 调整了待命心跳，0.1.66 起字体装有后
不再卸载，因此内存、空闲占用和启动耗时都可能与下表不同；复测请对当前包重新运行下面两条
命令并记录版本、后端与采样次数。

| 指标 | 数值 |
|---|---|
| exe 体积 | 8.6 MB（便携包 4.2 MB） |
| 冷启动到遮罩可见 | 约 0.6 秒 |
| `--full` 进程启动到 PNG 落盘 | 中位 140 到 170 ms |
| 托盘待命私有内存 | 约 29 MB，闲置半分钟后工作集回收到个位数 MB |

其中“私有内存约 29 MB”只适用于**尚未打开过任何窗口**的纯托盘进程；打开过设置等窗口后，
0.1.66 实测私有提交约 51.5 MB 且不再回落（工作集仍会被 `EmptyWorkingSet` 回收）。表中 exe
“8.6 MB”也是上述 0.1.54 包的旧值，后续包请以 `dist\` 实际产物为准。换机器会有差异，也会
随版本变化。复现命令见 `tools/probe/perf_probe.ps1` 与 `tools/probe/latency_probe.ps1`。

0.1.98 只核实了**构建产物大小与版本资源**（见上面的验收快照），**没有重测**表里的冷启动、`--full` 延迟或待命内存；不要把这些体积数字当作
性能复测，等待真机测量的项目仍保持“历史记录”口径。

## 已知限制

- **未签名**：首次运行会触发 SmartScreen 提示，Defender 曾误报 `Behavior:Win32/Persistence.A!ml`（程序会写开机自启项并常驻热键，无签名时缺少信任来源）
- **多显示器混合缩放未验证**：开发环境只有单屏，检测到混合缩放时程序会提示改用「当前显示器」
- **屏幕翻译、以图搜图未实现**：这类功能需要外部 HTTP 端点，程序不内置服务
- **自动滚动**在部分程序中无效，它们忽略合成的滚轮消息
- **OCR 混排的阅读顺序**：默认 Windows OCR 对竖排/旋转文本只回轴对齐矩形；在线引擎可回四点框，整页纯竖排会按列重排，但横竖混排仍保持引擎原始顺序（尚无真实混排样本验证）
- **macOS / Linux 未实现**：`ScreenCapture` trait 已隔离平台差异，但 Wayland 不提供帧缓冲，无法实现冻结遮罩

## 反馈问题

提 issue 时请附上：

- 系统版本与显示缩放比例
- 设置 → 诊断页面的截图（含捕获后端与启动耗时）
- `logs\cuter.log` 最后一段（诊断页有「打开日志目录」）

## 许可证

从 0.1.74 起，Cuter 的原创代码与文档采用 [MIT + NO CLAUDE License 1.0（MITNC-1.0）](LICENSE)，SPDX 标识符为 `LicenseRef-MITNC-1.0`。

MITNC-1.0 基于 MIT，但排除了 Anthropic, PBC 及其关联方，属于**源码可用（source-available）**许可证，**不是 OSI 认可的开源许可证**。完整条款见 [LICENSE](LICENSE)。更早发布的版本仍按 `GPL-3.0-or-later` 授权，已经取得的 GPL 权利不会因本次变更而撤销。

第三方 crate、字体等保留各自许可证，不随本项目改用 MITNC-1.0。权属、依赖许可盘点和迁移影响见 [许可证迁移说明](docs/LICENSE-MIGRATION.md)。
