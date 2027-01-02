# Cuter 代码规范落地与合规台账

> 适用规范：`docs/code-standards/README.md`、`AGENTS.md`、`00-通用规范.md`、`03-Rust开发规范.md`、`06-日志规范.md`、`07-常量与配置规范.md`。
> React/Vue 规范不适用于本纯 Rust 桌面项目。

## 1. 基线（0.1.82 → 0.1.83 治理起点）

扫描口径：`crates/**/*.rs`，产品代码统计排除 `#[cfg(test)] mod tests` 尾部与 `examples/`、`build.rs`；函数长度/参数数量为按行大括号/逗号的启发式近似，仅用于发现超限候选。

| 项目 | 基线 |
|---|---|
| Rust 文件 / 行数 | 47 个 / 44,163 行 |
| `cargo fmt --all --check` | **失败**：551 个 diff hunk，涉及 41/47 个文件；无 `rustfmt.toml` |
| 日志 | 产品源码 `log::*` **207** 处（112 处带格式插值）；`tracing` **0**；`#[instrument]` **0** |
| `println!/eprintln!/dbg!`（产品） | 23 处（CLI 子命令输出、日志系统自身 bootstrap、少量调试输出） |
| `_ =`（产品） | 86 处，部分为有意忽略 channel send/explorer 启动，但未逐处说明 |
| 环境变量读取（产品） | 9 处，分散在 app/logging/single_instance/config/fonts |
| 实际 panic `expect()` | 约 10 处，多数带不变量说明；`unwrap()` 产品代码无（唯一样例为文档示例） |
| `unsafe` 站点 | 174 处；前 3 行找不到 `SAFETY:` 的启发式命中 29 处，需逐块复核，不能直接当 29 个违规 |
| 函数 > 50 行（近似） | 83 个；最长 `app.rs::declare_viewports` 约 575 行，其次 `toolbar.rs::draw_icon` 约 323 行、`pin.rs::ui` 约 318 行 |
| 函数 > 4 参数（近似） | 74 个；例 `tray_panel.rs::menu_row` 8 个参数、`toolbar.rs::icon_button` 7 个 |
| `bool` 参数函数 | 31 个（含 root-host 新增 Win32 辅助） |
| 缺失文档 lint | `missing_docs` 未启用；库根无 `#![deny(missing_docs)]`，二进制无 `#![warn(missing_docs)]` |
| CI | 仅 clippy/test/i18n/release；无 fmt、MSRV、cargo-audit、cargo-deny job |
| TODO/FIXME | 0 |
| 测试状态 | 0.1.82：488 passed / 0 failed / 11 ignored；clippy `-D warnings` 通过 |

## 2. 规则例外（Rule-Exception）与项目裁决

### RE-001 · 日志继续使用 `log` + 自研滚动 writer（`RUST-LOG-01..04`）
- **原因**：Cuter 是单进程桌面工具，不是多服务/async 服务；日志需求是离线可读诊断、按大小滚动、探针脚本读取，以及 `CUTER_LOG` 级别控制。现有 `logging.rs` 已实现滚动/线程安全/probe 兼容；全量迁 `tracing` 需要重写 subscriber 与所有探针读取格式，且会影响 0.1.79–0.1.82 的稳定性回归链。
- **风险**：日志仍为文本格式，字段检索能力弱于 tracing；新代码不得再新增无意义字符串拼接噪声。
- **替代要求**：新增关键节点沿用现有 `log` 级别语义；错误带 `{err}`/debug；不新增敏感字段；新增日志需可被探针检索（固定事件名）。
- **失效条件**：下一次 logging 重构或 0.2.0 前复核；若需要跨进程 trace/结构化采集，则提升为必做迁移。

### RE-002 · CLI 子命令与 logging bootstrap 的 stdout/stderr（`RUST-LOG-01` / AGENTS #6）
- **原因**：`--version`、`--full --out`、`--list-monitors` 等无界面子命令的**产品输出约定**就是 stdout；日志系统初始化失败时只能写 stderr。
- **风险**：与产品日志混用时难以机器区分；脚本需按行/前缀解析。
- **替代要求**：GUI/后台路径不得新增 `println!`；仅 CLI 输出与 bootstrap 允许；不记录敏感信息。

### RE-003 · 存量格式一次性基线（`RUST-FRAME-01` vs 规范 README §3.2）
- **裁决**：本仓库当前全部源码尚未提交，增量格式化无法形成干净的 blame 边界；在 0.1.83 做一次 `cargo fmt --all` 基线，随后 CI 强制 `--check`，不再接受未格式化新增代码。以“格式大 diff 一次完成 + 之后不再污染”替代“逐模块多轮格式 diff”。
- **风险**：与许可证迁移等未提交改动叠加，diff 体积大；先完成功能改动、跑测试再统一 fmt，最后用 `git diff -w`/测试确认语义不变。

### RE-004 · 存量超大函数与超多参数（`GEN-FUNC` / `RUST-CONC` 等）
- **裁决**：0.1.83 先治理**本次通知后新增/改动的 root-host 代码**，存量 83 个超长函数、74 个多参数函数登记基线，按模块分批拆分；禁止为压行数把逻辑塞进闭包或改变 UI 顺序。
- **首批对象**：优先选择可纯提取的 UI/工具函数；`app.rs::declare_viewports` 575 行与核心状态机相关，先在后续版本以独立小步拆（先提取每个视口声明分支，逐次跑真实回归）。
- **风险**：一次性大拆会引入行为回归；未拆部分继续算技术债。

### RE-005 · 依赖审计工具本地缺失（`RUST-SEC-06`）
- **现状/更新**：0.1.83 首次真实 CI 已跑通 `cargo audit`。`cargo-deny` 首轮失败后定位：
  (a) `egui/eframe 0.36.2` 声明 `rust-version=1.95`，工作区却写 1.88 → MSRV job 必败；
  (b) workspace 三 crate 没有 `publish = false`，被 cargo-deny 当公开 crate 要求可识别 license，而本项目是自定义 `license-file`。
  已把 `rust-version`/MSRV job 改为 1.95，并给三 crate 加 `publish = false`、`[licenses.private] ignore = true`。
  本地下载 cargo-deny 0.22.3 在 `--offline --target x86_64-pc-windows-msvc` 下验证 `licenses/bans/sources ok`；
  warnings 仅有重复 windows-sys 版本与未遇到的 allow 条目（非失败）。advisories 全量需联网由 CI 跑；本地仅以 `cargo audit` CI 成功为证据。
- **风险**：新增依赖/升级时仍需真实 CI 的 audit+deny 全量结果；本地离线不覆盖 advisory DB 更新。

### RE-006 · `panic = "unwind"` 与 `catch_unwind`（0.1.96 起）
- 旧状态为 `panic = "abort"`、不依赖 `catch_unwind`。0.1.96 起因 eframe/glow 的 WGL `make_current` failure 会 panic，release 改为 `panic = "unwind"`，用 `main` 的 `catch_unwind` 捕获 winit 重新抛出的 panic 并自动拉起干净 `--tray` 实例（env 防循环）；0.1.97 增加电源守护在休眠前退出旧 GL 进程。**这是对生命周期的有意例外，不再是旧条目所说的 abort-only**；任何新增 `catch_unwind` 需注明恢复边界和测试。

### RE-007 · 焦点确认的短命重试线程（`RUST-CONC-08`）
- **原因**：sniplite 要求首次 SetForegroundWindow 后约 32ms 再确认一次，不能阻塞 UI 线程；该线程只 sleep 32ms + 一次只读焦点确认，然后立即退出，没有外部 IO、没有共享锁、没有无限循环。为这一处改成 `egui::Context` 定时器需要把共享状态穿过 `apply_geometry_fix` 闭包，增加改动面且收益仅为消掉一个 32ms 短命线程。
- **风险**：每次遮罩/几何 settle 创建一个极短命线程，开销可忽略；spawn 失败已改为 WARN 日志而非静默丢弃。
- **失效条件**：下一次焦点逻辑重构或 0.2.0 前复核；若重试间隔变长或做任何阻塞 IO，必须迁移到定时器/有界线程池。

### RE-008 · `missing_docs` 已关闭（`RUST-DOC-01`）
- **结果**：已补齐 `cuter-core` 原有 158 条 + `cuter-ui` 113 条公共 API 文档；`cuter-core`、`cuter-ui` 根启用并保留 `#![deny(missing_docs)]`，`cuter-app` 根启用 `#![warn(missing_docs)]`。`cargo check --workspace --lib --bins` 三个 crate 全部零 `missing_docs` 告警，本例外关闭。
- **说明**：为 widget/枚举变体/字段写的文档遵循“说明业务语义/单位/坐标约定”，没有用空注释或 `allow` 绕过。

### RE-009 · 已审计的进程环境变量读取（`RUST-CONST-06` / AGENTS #9）

- **清点（9 处原有 + 0.1.96–0.1.99 新增，均在启动/平台适配边界）**：
  - `app.rs` `CUTER_OVERLAY_DEFERRED`：构造时一次性读入字段的回退开关；
  - `logging.rs` `CUTER_LOG` / `RUST_LOG` / `CUTER_LOG_SEQ`：日志子系统启动配置（probe 依赖，RE-001 配套）；
  - `single_instance.rs` `USERNAME`：单实例内核对象命名隔离（启动即读，不写日志）；
  - `crates/cuter-core/src/config.rs`：保存路径的 `%VAR%` 用户显式模板展开（按设计只读用户填写的变量名，不信任外部服务）；
  - `crates/cuter-ui/src/fonts.rs` `WINDIR`/`LOCALAPPDATA`/`HOME`：平台字体目录探测，失败回退内置候选。
  - `power.rs` `CUTER_POWER_PARENT_PID`/`CUTER_POWER_READY_FILE`：电源守护父进程与就绪握手临时文件；`CUTER_TEST_POWER_SUSPEND_AFTER_MS`：仅 `debug_assertions` 生效的模拟休眠测试钩子（release 忽略）；`CUTER_POWER_RESTARTED`、main.rs `CUTER_PANIC_RESTARTED`：重启新实例等待单实例互斥体释放（0.1.99后）。
- **裁决**：这些都是进程启动/平台环境查询，不含密钥、不在热路径重复读取；按现状保留并审计在案，不改成配置文件字段。新增环境变量读取需在此登记理由。

## 3. 0.1.83 先做的修复（新代码不欠账）

1. `desktop.rs` root-host 辅助的 `bool` 位置参数 → `WindowLayer` / `WindowVisibility` / `CloakState` 枚举。
2. `RootOverlayState.painted` + 两个 `root_settings_*` bool → `RootOverlayPhase::Painted` 与 `RootSettingsReveal` 枚举。
3. 焦点 32ms 重试当前仍为 `thread::Builder::spawn` + `sleep`（RE-007 保留的短命线程例外）；历史“改为 egui 定时”描述已撤回，以代码和 RE-007 为准。
4. root-host 的 `_ = UiWake::...` → `if !ok { log::warn!(...) }` 或明确理由注释；窗口标题具名。
5. `CUTER_OVERLAY_DEFERRED` 环境变量集中到启动配置/单一 helper 并校验（不再散落在 `open_overlay`）。
6. 新增/修改代码通过 fmt/clippy/tests。

## 4. 自动化门禁清单（RUST-FRAME 系列）

- `rustfmt.toml` + CI `cargo fmt --all --check`
- CI MSRV job：`1.95.0` 并 `cargo check --workspace --all-targets`（按 `workspace.package.rust-version` / CI 实际值）
- `#![warn(missing_docs)]`（库 `#![deny(missing_docs)]`）逐 crate 打开：先量化告警，再补公共文档；不用 `allow` 绕过
- `cargo-audit` / `cargo-deny` CI job + `deny.toml`
- unsafe：新增块必须 `// SAFETY:`；存量 29 个启发式缺口逐块复核（是否已有安全封装/注释在更远处）
- 函数/参数基线：新增代码强制 ≤50 行/≤4 参数（代码生成/外部 FFI 声明需 Rule-Exception）；存量按模块收敛

### 已落地（0.1.83 进行中）

- `rustfmt.toml`（edition 2024 / Unix 换行）已添加；`cargo fmt --all` 已执行一次基线，`cargo fmt --all --check` 绿。格式化使 i18n 测试的源码扫描器误报 10 条死翻译（`tr!` 被换行），已修扫描器允许 `tr!(` 与字面量间空白，i18n 7 tests 绿。
- `.github/workflows/ci.yml` 新增 `fmt`、`msrv`（1.88.0 + `cargo check/test --locked`）、`audit`（taiki-e/install-action + `cargo audit`）、`deny`（cargo-deny-action）job；新增 `deny.toml`（advisories/bans/licenses/sources，permissive license allow-list）。**这些新增 CI job 本地未实际运行**（本机无 GitHub runner / cargo-audit / cargo-deny，离线不能下载），首次 CI 运行需确认 action 版本与 license/advisory 结果。

## 5. 台账更新记录

- 0.1.83：创建本文件并启用 fmt 基线、CI fmt/MSRV/audit/deny 配置、deny.toml；root-host 新增代码完成枚举化/常量/checked 收尾；补齐 `cuter-core` 158 + `cuter-ui` 113 条公共 API 文档，core/UI 启用 `#![deny(missing_docs)]`、app `#![warn(missing_docs)]`（零告警）。
- 0.1.83 首批存量函数拆分：`cuter-core/src/ocr/http_ocr.rs::parse_paddle_response`（约75行）拆为
  `validate_paddle_status` / `paddle_result_items` / `parse_paddle_block` / `parse_paddle_quad` 四个
  ≤50 行、≤4 参数的纯 helper；解析顺序、错误文案、两种 corners 写法兼容保持，既有 http_ocr 测试全部通过。
  其余 83 个超长函数/74 个多参数函数继续按模块分批，不声称已全部治理。
- 详细验证见 `docs/BUG-AUDIT.md` / `CHANGELOG.md` / `docs/HANDOFF.md`。

### 0.1.83 验证结果

- `cargo test --workspace --offline`：**488 passed / 0 failed / 11 ignored**
- `cargo clippy --workspace --all-targets --locked -- -D warnings`：exit 0
- `cargo fmt --all --check`：exit 0
- `cargo check --workspace --lib --bins` 在 core/UI `deny(missing_docs)`、app `warn(missing_docs)` 下零告警
- 文档引用 24 个 Markdown、HANDOFF 107 节；配置审计 exit 0；i18n keys 485 / entries 501 / MISSING 0
- `target/release/cuter.exe` 9,243,136 字节，FileVersion 0.1.83；便携包 4,434,954 字节
  SHA-256 `411447E36016C3A208A733E5F82DA311B48F3F69E514E66039B422A35846B5D1`；安装包 5,390,831 字节
  SHA-256 `B510B47F2494C46CF8FA6D71F72BB2731643719DDB39622E2EE542D0B662ABD8`
- release 默认 `--capture` 实测：字体按需装载 → root-overlay cloak → 焦点立即/+32ms true → 真实拖动
  → Esc 收尾；Responding=true。
- 未在本机运行：GitHub remote CI jobs（fmt/msrv/audit/deny）、cargo-audit/cargo-deny 本体；
  其余 83 个超长函数/74 个多参数函数仍按 RE-004 分批。不得把本表解读为“所有存量已合规”。

## 6. 0.1.84：CI 实测修复 + 托盘菜单重做（进行中记录）

- **CI**：`.github/workflows/ci.yml` 的 push 触发从 `[master]` 改为 `[develop, main, master]`；
  develop 首次真实运行 run 51343266259：fmt success、audit success、MSRV failure、deny failure。
  MSRV 根因：egui/eframe 0.36.2 依赖要求 Rust 1.95（不是1.88）；已更新 `Cargo.toml rust-version = "1.95"`、
  MSRV job 使用 1.95.0。deny 根因：workspace 三 crate 未标 private，被要求识别自定义 license-file；
  已加 `publish = false` + `[licenses.private] ignore = true`，并补 0BSD/OFL-1.1/Ubuntu-font-1.0 许可。
  本地 cargo-deny 0.22.3 `--offline --target x86_64-pc-windows-msvc check licenses bans sources` 已通过；
  advisories 需联网由 CI 跑。CI 后续 run **51353070914**（41e5cd7）fmt/msrv(1.95)/audit/deny/windows **全部 success**；
  i18n CI step 失败根因（干净检出未先 extract_keys + cp1252 中文输出）也已由 41e5cd7 修复并验证。
- **托盘菜单重做**：不再创建 `tray_menu_viewport` deferred 子视口，改为把已有根窗口在 DWM cloak 下
  借成紧凑菜单：Preparing→（等 eframe 消费旧 Visible(false)）show→Cloaked→首帧 ui 完成→uncloak+焦点确认→Revealed。
  收尾恢复原设置窗口标题/几何/层级/原始 WndProc；设置窗原本可见则恢复，托盘模式则隐藏；Capture/CaptureMonitor/Quit
  走 LeaveHidden。焦点丢失/Esc/点菜单项均关闭。
- **紧凑版面**：TrayPanel 去掉品牌 header 与 3 个分组小标题；`PANEL_WIDTH` 300→248、ROW_H 28→26、PAD6→5、
  SEP_H8→6、HINT_H22→18；PANEL_SIZE 由约 300×436 变为 **248×306**（面积约 -42%），保留全部 10 个动作与快捷键。
  删除已无用的 `section_label`、托盘窗口 builder/id/旧闭包与 i18n 死条目（“其他”“版本 {}”）。
- **设置最小尺寸**：根窗口 builder min 为容纳托盘改成 240×300；设置页在 logic 中动态强制 560×416，
  避免设置布局被拖坏。
- **真实 debug 验证**：125% 缩放下托盘窗口实际物理矩形 310×383（即 248×306 点）；`--tray-menu` 首次打开
  日志“托盘菜单首帧完成：reveal，焦点确认=true”；Esc 后 `tray=0 settings=0`（托盘模式隐藏）。
  真实点击“设置…”→面板返回 OpenSettings，托盘标题消失、设置根窗口恢复可见。
  先 `--about` 显示设置，再用第二实例 `--tray-menu` 唤醒：Esc 后设置窗口恢复（同一 HWND 标题 Cuter、tray title=0）。
- **规范存量**：core 由子任务按函数≤50行/参数≤4/bool/忽略错误/魔法值治理中；app 本轮已拆
  `tray_menu_physical_bounds`、`handle_update_outcome` → `announce_update_outcome`，`apply_geometry_fix` 两个 bool 参数
  改为 `GeometryFixMode::{Overlay, Pin}`。其余大函数/参数/忽略错误/unsafe 基线继续按轮推进。
- **core 第一批完成（14 文件）**：`scroll.rs`（push/prepend/band_has_texture）、`capture/dxgi.rs`（new/with_surface/copy_subrect）、
  `capture/uia.rs`、`capture/win_windows.rs`、`capture/windows.rs`、`capture/cursor.rs`（DibRequest/BitmapSelection）、
  `capture/mod.rs`、`frame.rs`（BoxBlur）、`history.rs`（HistoryInsert/parse_index/commit_entry）、`ocr/http_ocr.rs`（post helpers/ConnectRequest）、
  `ocr/mod.rs`（PlainTextMode）、`ocr/windows_ocr.rs`、`update.rs`（WinHTTP helpers + 5 个原生 FFI 声明 Rule-Exception）、`config.rs` 魔法值/日志处理。
  结果：core 非测试函数 **>50 行 0 个**；>4 参数仅剩 5 个外部 WinHTTP `unsafe extern` 声明（已逐条 Rule-Exception）；bool 位置参数 0；
  生产 `let _ =` Result 丢弃 0；`cargo test -p cuter-core --locked --offline` 212 passed/10 ignored + doctest 1 passed；
  core clippy -D warnings、fmt check 通过。跨 crate 同步点：`HistoryStore::add(HistoryInsert)`、`OcrResult::plain_text(PlainTextMode)`
  及集成测试 4 处已由 root 适配（ocr_windows tests）。剩余 78 行数值字面量候选多为配置默认/夹取/alpha/日历算法常数，下一轮继续收窄。

## 8. 第二波规范治理结果（0.1.85）

- **app-debt-2**：logic 348→13 个 intrinsic helper；ui 149→root overlay/tray/settings 方法；section_about/general/hotkeys 拆分；
  nav_row bool→SettingsPage/NavRowState；egui_theme bool→ViewportTheme；生产 let _ 18→2（带注释的 write-back 适配）；
  OCR/更新 channel send、explorer spawn、create_dir_all、start_ocr Err 改日志；app 96 tests。
- **app-platform-debt**：desktop/main/icon/single_instance 大函数拆分；AutostartRequest/AutoScrollAxis/TrayNotifierState 替代公共 bool；
  icon::render_for 86→14；TrayNotifier::notify_windows registered bool→NotificationSlot 结构；其负责 7 文件无 >50 行/无 bool 参数；
  save_dialog 补 SAFETY；CLI `--help` 真实运行正常。
- **app-debt-3**：app.rs >50 行 31→15；section_save/capture/annotate/pin/ocr/scroll/history/font/diagnostics、nav_icon、settings_row、
  perform_capture/declare_overlay_viewport/apply_geometry_fix/poll_ocr/paint_resize_border 等全拆；ToggleState 枚举替换 28 个开关状态参数。
- **app-debt-4**：app.rs >50 行 15→**0**；paint_control、new_with、declare_pin_viewports、open_overlay、scroll_worker、
  drain_overlay_results、handle_history_action、paint_title_bar、deliver、open_pin_with_opacity、handle_scroll_action、start_scroll、
  ui_tray_root、advance_request、start_ocr 全拆（new_with 大结构体字面量用 `#[rustfmt::skip]` 语义分组并注明）。仅测试函数
  pin_geometry_remembers.../select_pin_monitor_rect... >50，测试豁免。
- **root 收尾**：ToggleState::from_enabled/write_back 删除，改为 `toggle_state!` 宏/直接 is_on；28 处单行化；WindowChrome 枚举替代
  title button 的 maximized bool；TrayNotifier registered 包 NotificationSlot；UI text_input_ui/menu_row_with_toggle 拆 helper，删除
  MovingEdges::left 4-bool 构造器。
- **最终扫描**：非测试函数 >50 行：core 0（扫描器命中的 WinHttp extern 声明与 json 递归误报不计；FFI 声明除外）、UI 0、app 0；
  bool 位置参数（含 &mut bool）：core 0、UI 0、app 0；生产 `let _ =` Result：core 0，app 2 处带注释的 write-back 适配；
  其余 `let _ = title/ctx/origin` 为非 Result 占位/测试。>4 参数仅剩 core 更新模块的 5 个外部 WinHTTP `unsafe extern "system"` 声明
  （Rule-Exception）；其他扫描候选为带 self 的方法/FFI 形状。数值字面量部分仍可作为后续美化项。
- **验证（第二波）**：tests 488 passed/0 failed/11 ignored；clippy -D warnings、fmt --check 通过；i18n 483/499/0；
  app / core / UI 子任务测试全绿。CI run 51360312199（f81761f）、51368825993（977ac0c）、51369105136（78db2d4）
  的 fmt/msrv/audit/deny/windows 五个 job **全部 success**。
- **unsafe 审计收口**：全量扫描生产代码 191 个 unsafe 站点（178 block +11 fn +2 impl），缺注释 22 → **0**：
  update.rs 10 处 WinHTTP SAFETY、config.rs GetLocalTime、dxgi.rs 6 个新拆 unsafe fn/块、uia.rs 3 处 COM 调用、
  desktop.rs 2 个 unsafe extern 回调 `# Safety`。`cargo fmt`/`cargo check --workspace --all-targets` 通过。
  env 读取 9 处已审计登记 RE-009（启动/平台边界）。
- **数值字面量**：timeout/退避/缓冲/端口/错误码/阈值/尺寸等基础设施常量已大量具名化；剩余主要为算法系数、RGBA alpha、
  日期换算、绘图几何与配置默认/夹取范围。作为后续可选风格清理，不再阻塞本轮强制项（RE-004）。
- **硬件依赖项复核**：`cuter --list-monitors` 实测本机仅一块 `\\.\DISPLAY1 1920×1080 逻辑1536×864 缩放125%`；
  PIN-063/APP-100 所需的混合 DPI 多显示器真机条件不存在，CORE-028/029 的 DXGI 驱动内嵌光标/静态首帧也需要对应驱动场景；
  按用户“按真机条件处理”的要求，本轮不盲改这些坐标/捕获逻辑，保持审计台账“待后续”，不以 headless 单测冒充真机通过。

## 9. 0.1.88 后规范复审与功能丰富目标

- 复审扫描（生产代码、排除 `#[cfg(test)] mod tests`）：非测试函数 >50 行 UI 0/app 0/core 仅扫描器对 5 个 WinHTTP extern 声明与
  JSON 字符串递归的启发式误报（人工复核无 >50 函数体）；bool 位置参数 core/UI/app 均 0；生产 `let _ =` Result 丢弃
  core 0、app 2 处带注释 write-back；unsafe 191 站点均有 SAFETY/# Safety（0.1.87 审计后 0.1.88 新增代码未引入 unsafe）；
  env 读取 9 处维持 RE-009；日志例外 RE-001 保留并注明 0.2.0 前复核。数值字面量/绘图坐标仍是可选风格清理项（RE-004）。
  `cargo clippy --workspace --all-targets -- -D warnings` 通过，RUST-STRUCT-08 的 clippy `too_many_arguments` 无告警；
  仍存在带 self 的 4 显式参数方法，按“超出即拆”的推荐口径不在强制清零范围。
- **功能丰富目标（自定，基于 Snipaste 设置截图 + sniplite README）**：
  - **M1（0.1.88 本轮完成）**：历史窗口体验与即时删除、禁止全屏、贴图真实透明/去画布边框/中性可选描边、
    右键复制原始/显示大小、旋转/水平/垂直翻转；新增 Frame 变换测试与历史 delete_now 回归。
  - **M2（下一版设置增强）**：截图行为（Esc 确认、完成动作可配置、禁用滚轮、屏蔽 Win 键、忽略模拟复制）、
    遮罩视觉（遮罩色/边框宽度/锚点/全屏十字线/禁用辅助线）、输出（手动/快捷/自动独立路径、文件名预览、复制为文件策略、
    Windows Bitmap/原始大小选择）。
  - **M3（大功能）**：贴图文字/HTML 转图片、缩略图/平滑缩放/窗口阴影色/确认销毁、可恢复贴图数量、标注重编辑/图层顺序；
    录屏 MP4/WMV/GIF；离线表格 OCR；脚本化 CLI（JSON/退出码/多输出）与 MCP。
  - **M4（质量）**：性能（热键到就绪/空闲内存/worker 锁范围 APP-101）、多屏混合 DPI PIN-063/APP-100、DXGI CORE-028/029 真机场景。
- 本轮仅 M1 落地并发布 0.1.88；M2-M4 为目标规划，未伪称已实现。
