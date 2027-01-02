# Cuter 改进与优化评审（基线 0.1.100）

> 性质：**持续维护的改进总账**。初版基于 0.1.98 工作树做静态评审；本版（2027-01-02）扩到 0.1.99，
> 补充 0.1.95–0.1.99 已落地事项的架构含义、用户近期反馈的功能缺陷/缺失与新增功能建议。
> 与既有文档的关系：`docs/BUG-AUDIT.md` 的 165 项台账与 `docs/ARCHITECTURE-REVIEW.md` 的 sniplite 路线不重复展开；
> 本文第 3 节列工程发现、第 4 节列用户可感知缺陷、第 5 节列缺失与新增建议、第 7 节列架构方向；**已修复项保留在“0.1.95–0.1.99 已落地与残留”一节**，不再当作待办。

## 1. 范围与口径

- 评审对象：`Cargo.toml` 版本 `0.1.99`、三个 crate（`cuter-core` / `cuter-ui` / `cuter-app`）、CI 与本地门禁脚本、仓库现用文档；初版 0.1.98 的证据与编号仍保留。
- 代码规模（本次按文件行数实测，降序前 8）：`app.rs` 9,563 行、`overlay.rs` 3,359 行、`pin.rs` 2,927 行、`toolbar.rs` 2,517 行、`scroll.rs` 2,496 行、`desktop.rs` 2,355 行、`config.rs` 2,101 行、`flatten.rs` 1,328 行。
- 自测口径：初版 0.1.98 与当前 0.1.99 的默认无头测试均为 **505 passed / 0 failed / 11 ignored**（app 97 + 1 ignored；core 218 + 10 ignored；ui 183；集成 `ocr_windows` 6；doctest 1）。
  初版未运行 clippy/fmt/release/桌面探针；0.1.95–0.1.99 各版发布时实跑了 clippy `-D warnings`、fmt 与 release 构建（详见各版 CHANGELOG/HANDOFF），本轮文档更新不重复跑桌面探针。
- 优先级定义：**P1** 会造成核心能力静默失效（无实例、无法恢复）；**P2** 影响性能/能耗或门禁可信度；**P3** 文档、审计与代码卫生。

## 2. 结论摘要

| 编号 | 级别 | 主题 | 位置 |
|---|---|---|---|
| N-01 | P1 | 电源守护 fail-open：helper 起不来或注册失败时，主进程仍在休眠时退出且唤醒后无人拉起 | `crates/cuter-app/src/power.rs` 63-122、153-158 |
| N-02 | P1 | 唤醒 / panic 重启与单实例互斥体竞态：新实例可能命中 `AlreadyRunning` 后静默成功退出 | `crates/cuter-app/src/power.rs` 214-230；`crates/cuter-app/src/main.rs` 724-752、941-961 |
| N-03 | P2 | 测试钩子 `CUTER_TEST_POWER_SUSPEND_AFTER_MS` 在 release 路径生效；`CUTER_POWER_RESTARTED` 从未被读取 | `crates/cuter-app/src/power.rs` 90-105、170-188、222 |
| N-04 | P2 | 本地门禁 `check.ps1` 不含 fmt；维护手册仍写"不要跑 fmt、rustfmt 不是门禁"，与 CI 相反 | `tools/ci/check.ps1` 88-160；`.github/workflows/ci.yml` 73-82；`docs/MAINTAINER.md` 106-108 |
| N-05 | P2 | 只要有贴图/面板就常驻 120ms 心跳；零 GPU 待命只覆盖纯托盘 | `crates/cuter-app/src/app.rs` 9143-9196、9235、9252 |
| N-06 | P3 | 环境变量审计 RE-009 未登记 0.1.96–0.1.97 新增变量 | `docs/CODE-STANDARDS-COMPLIANCE.md` 71-79；`crates/cuter-app/src/power.rs`；`crates/cuter-app/src/main.rs` 947-952 |
| N-07 | P3 | 文档与注释漂移（测试数、APP-082 状态、验证口径、错位注释） | 见 3.7 表 |
| N-08 | P3 | 规范台账内部矛盾（RE-006、MSRV、焦点重试实现） | `docs/CODE-STANDARDS-COMPLIANCE.md` 59-65、85、93 |
| N-09 | P3 | docs 引用检查脚本先遍历整棵目录树（含 `target/`、`.git/`）再过滤 | `tools/docs/check_refs.py` 59-70 |
| N-10 | P3 | 11 个 `#[ignore]` 用例没有固定的验收入口 | `crates/**` 中的 11 处 `#[ignore]` |
| N-11 | P2 | 发布 exe 的 GL 上下文丢失只在休眠前主动退出缓解，eframe/WGL 底层仍会 panic；真实物理休眠路径未验证 | 7 节 A-09；`power.rs`、`main.rs` catch_unwind |
| N-12 | P2 | 空闲 GPU 已归零，但贴图/OCR/历史/滚动面板一打开仍有 120ms 活动心跳；egui 仍是常驻框架 | 7 节 A-10；`app.rs::is_logic_busy` |
| N-13 | P2 | 内存仍有架构下限：主进程约 4.4–4.6MB + helper0.9MB，未达 Snipaste2.6MB；独立 helper 无法完全消除 | 7 节 A-12；`power.rs`、0.1.98 实测 |
| N-14 | P2 | 安装版数据全部放安装目录后：多用户共享、Program Files 权限、迁移/卸载删除范围需要明确产品契约与故障恢复 | 7 节 A-11；`config.rs::migrate_legacy_install_data`、`cuter.iss` |

功能层面的缺陷（第 4 节，F-01～F-14）、功能缺失与新增功能建议（第 5 节，G-01～G-12）与架构方向的重构建议（第 7 节，A-01～A-12）是补充重点；本轮新增的 F-12～F-14、G-10～G-12、A-09～A-12 来自 0.1.95–0.1.99 的实际修复/实测与用户反馈，条目中引用既有计划的地方均在文内注明，不冒充新发现。

### 2.1 0.1.95–0.1.99 已落地事项与残留（不计入待办缺陷）

| 版本 | 已落地 | 证据/边界 | 未关闭的残留 |
|---|---|---|---|
| 0.1.95 | MSVC CRT 静态链接；打包脚本扫描动态 CRT 导入；README 区分构建/运行要求 | 旧 exe dumpbin 含 VCRUNTIME140/UCRT；0.1.95 仅系统 DLL；便携/安装包均静态CRT | 旧版 0.1.94 及以前仍动态依赖，需升级；本机未在全新无运行库VM实装（静态导入表已验） |
| 0.1.96 | release panic=unwind+main catch_unwind 自动重启 `--tray`；安装版双标记把 config/logs/data-history/Screenshots 统一到安装目录；旧三处首启动迁移；Inno卸载清理 | 本机 D:\Program Files\Cuter 升级、15→后续30张历史恢复；scratch真实unins000卸载exit0目录消失 | N-01/N-02/N-11（恢复路径而非根除）；N-14（多用户/权限/备份/自定义目录）；本机升级中一次路径引号事故已用临时备份恢复，提示安装前备份必要 |
| 0.1.97 | 新增 `power.rs` 与 `--power-helper`：注册Windows电源通知，PBT_APMSUSPEND退出旧GL进程，resume后拉起干净`--tray`并重建热键/托盘；父退出helper自动退出 | helper生命周期（父杀后2s内0进程）；模拟suspend→resume（旧pid退出、helper拉起新pid+新helper、7热键、无panic/ERROR）；本机部署pid13084+helper30644 | N-11（真实物理休眠未自动验证；显卡提前重置仍可能panic）；N-01/N-02（helper起不来/重启竞态）；N-13（+0.9MB helper） |
| 0.1.98 | 对照 sniplite：纯托盘待命0定时心跳，仅首次30s一次性trim；事件UiWake唤醒；helper trim+低优先级+2s轮询 | 日志trim后无update帧；GPU计数器8s全0.00；trim后Alt+C仍可截图；本机release升级0.1.98 | N-12（贴图/OCR/历史/滚动面板仍120ms活动心跳）；N-13（主4.4–4.6MB+helper0.89MB，未达Snipaste2.6MB）；F-13 |
| 0.1.99 | 快捷键设置改按键录制（临时注销全局热键、egui key events + PrintScreen轮询、Esc取消/Backspace清除/失焦恢复、F1–F24单键）；设置页提示Alt会先关闭hover tooltip，建议F1/F2 | 505 tests/clippy/fmt/i18n495-512通过；本机0.1.99 pid27524，历史30张保留 | F-12（Alt+C仍无法截被Alt关闭的悬浮提示，仅引导改F1/F2）；F-14（Win键/媒体键未覆盖、真实点击录制未自动化） |

> 对照：0.1.88–0.1.94 修复了贴图外侧阴影/默认关闭投影与旧配置迁移、GL根 `.with_transparent(true)` 真实透明、菜单分页→原生TrackPopupMenu不会再撑窗、OCR UI/双tooltip、右键/鼠标重选清理标注/马赛克、历史内边距/去重标题、颜色圆角色块等；均已记录在 CHANGELOG/HANDOFF/BUG-AUDIT，本文不重新列为待办。**仍未达到**“截图/贴图全面原生化”的目标：0.1.99 只做了纯托盘空闲优化与热键/信息架构修正。

### 2.2 0.1.100 已处理的第一批（2027-01-02）

| 条目 | 状态 | 0.1.100 处理与证据 |
|---|---|---|
| N-01 电源守护 fail-open | ✅ 已修复 | helper 注册成功后写 `CUTER_POWER_READY_FILE`（`ready <pid>`），主进程最多等3s并校验；PBT_APMSUSPEND 前检查 ready+`helper_alive(pid)`，失败则 WARN/ERROR 并 **不退出旧进程**（fail-open 到 panic 兜底）。实测握手成功（pid11704→主2548）；模拟 suspend/resume 后新pid6180+helper31672+7热键、旧pid退出。 |
| N-02 重启单实例竞态 | ✅ 已修复并实测 | `acquire_instance`：`--tray` 且 `CUTER_POWER_RESTARTED`/`CUTER_PANIC_RESTARTED` 时最多10秒每100ms重试 `Guard::acquire()`。实测 A(32384) 持有互斥体、B(29780) 等待存活；杀 A 后 B 记录“自动重启：旧实例互斥体已释放，新实例接管”，注册7热键并启动自己的helper28620。 |
| N-03 测试钩子/死变量 | ✅ 已修复 | `test_suspend_ms()` 仅 `cfg!(debug_assertions)` 读取测试环境变量，release忽略；`CUTER_POWER_RESTARTED` 已在 main 中读取驱动重试。 |
| N-04 fmt 门禁/维护手册 | ✅ 已修复 | `tools/ci/check.ps1` 第1步加 `cargo fmt --all --check`；MAINTAINER 改为“格式化已由CI强制”，更新505/0.1.99口径；README Rust1.95；CODE-STANDARDS-COMPLIANCE RE-006/RE-009/MSRV/焦点矛盾纠正。 |
| N-06 环境变量审计 | ✅ 已登记（文档项） | RE-009 已补 `CUTER_POWER_PARENT_PID`/`CUTER_POWER_READY_FILE`/`CUTER_TEST_POWER_SUSPEND_AFTER_MS`(debug-only)/`CUTER_POWER_RESTARTED`/`CUTER_PANIC_RESTARTED` 的读取点与用途。 |
| N-07 文档漂移 | ✅ 主要项已修复 | README Rust版本、MAINTAINER 测试数/版本/fmt口径、CODE-STANDARDS-COMPLIANCE 条目已更新；HANDOFF 未新增0.1.99/0.1.100独立大节（CHANGELOG/RELEASES/BUG-AUDIT记录本轮），不再全量引用旧数字。 |
| N-08 规范台账矛盾 | ✅ 已纠正 | RE-006 改为 panic=unwind+catch_unwind 例外并说明恢复边界；RE-009 扩充；MSRV 写1.95；焦点重试明确保留短命线程（撤回已不存在的“egui定时”描述）。 |
| N-09 docs引用检查遍历整树 | ✅ 已修复并实测 | `repo_paths` 用 os.walk 进入目录前剪枝；耗时由>120秒降至 **1.52秒**；通过25个Markdown/HANDOFF 122节。 |

**仍未处理（后续批次）**：N-05/N-12/A-10（原生贴图/遮罩、按需egui）、N-10（ignored验收入口）、N-11（真实物理休眠/根除WGL）、N-13内存基线、N-14安装数据多用户/备份契约；F-01..F-14中仅 F-01 的 fail-open/竞态子项由本批处理，F-12已引导但未支持Alt预捕获，F-13/F-14未变；G-01..G-12、A-01..A-08、A-11、A-12、CUTER-006/007/008、PIN-063/APP-100 等仍为待办。0.1.100 已完成 505 tests/clippy/fmt/release 与生命周期实测，**不代表剩余全部关闭**。

## 3. 新发现问题详述

### N-01（P1）电源守护 fail-open：休眠退出与"有人负责唤醒后拉起"没有握手

**位置**：`crates/cuter-app/src/power.rs` 63-122（主进程守护线程）、153-158（helper 注册失败返回）、`crates/cuter-app/src/main.rs` 700-702。

**现状证据**：

- `start_power_guard()` 启动 `--power-helper` 子进程，失败时只记一条 `log::warn!`（`power.rs` 75-77）；主进程自己的通知线程注册失败也只是直接返回（`power.rs` 87-89）。
- 但主进程收到 `PBT_APMSUSPEND` 时无条件 `std::process::exit(0)`（`power.rs` 114-117），不检查 helper 是否真的存活、是否注册成功。
- helper 侧注册电源通知失败会直接 `ExitCode::from(1)`（`power.rs` 153-158）；唤醒后 `Command::spawn` 新实例失败也只记 `log::error!` 后退出（`power.rs` 219-230），没有重试或替代路径。

**后果**：一旦 helper 没起来（注册失败、被安全软件拦截、被任务管理器结束、自行崩溃），下一次系统休眠时主进程仍会按设计退出；唤醒后没有任何进程负责重建托盘实例，用户看到的是"睡一觉起来 Cuter 彻底消失"，且只有翻日志才能发现。

**建议**：

1. 增加**就绪握手**：helper 注册成功后设置一个命名事件（或回写管道/文件），主进程在 `start_power_guard()` 内等待有限时间（例如 1–2 秒）；未收到就绪信号时，电源线程不应执行"休眠即退出"，改为仅记录日志并保持运行（退化到 0.1.96 的 panic 自动恢复兜底）。
2. 主进程侧定期检查 helper 进程句柄（或依赖 helper 的父进程监视逻辑反过来由主进程确认），helper 意外退出时记录 `WARN` 并尝试重启一次。
3. helper 唤醒后拉起新实例失败时做有限重试（例如间隔 500ms 重试几次），并在最终失败时写一条可被探针匹配的固定英文事件名日志。

### N-02（P1）唤醒重启 / panic 自动重启与单实例互斥体竞态，可能变成零实例

**位置**：`crates/cuter-app/src/power.rs` 214-230；`crates/cuter-app/src/main.rs` 724-752（`acquire_instance`）、941-961（panic 重启）。

**现状证据**：

- helper 在唤醒后只 `WaitForSingleObject(parent, 2000)` 等旧进程句柄最多 2 秒（`power.rs` 214-217），随后直接 `spawn current_exe --tray` 并退出（`power.rs` 219-230）。
- `--tray` 新实例如果此时仍拿不到单实例互斥体，`acquire_instance` 对 `cli.tray` 直接打印"已经在运行"并返回 `Err(ExitCode::SUCCESS)`（`main.rs` 730-737），**不会等待也不会转交**；随后新实例退出、helper 也已经退出，结果是一个实例都没有。
- panic 重启路径同理：`catch_unwind` 分支先 `Command::spawn` 新的 `--tray`（`main.rs` 946-958），再返回让旧进程退出；子进程可能在旧进程释放互斥体之前启动，命中 `AlreadyRunning` 后按成功退出。
- `power.rs` 222 设置了 `CUTER_POWER_RESTARTED=1`，但全仓库没有任何读取点，说明重启语义没有传递到新实例。

**触发窗口**：正常 `std::process::exit(0)` 的内核清理通常很快，2 秒多数情况够用；但 `ExitProcess` 会执行 DLL 分离通知，显卡/输入法等第三方 DLL 卡顿超过 2 秒时窗口就会打开；panic 重启则几乎必然先于父进程退出释放互斥体（虽然 unwind 可能已析构 `Guard`，但 `main` 返回前的进程退出与子进程启动仍是并发关系）。

**建议**：

1. 给 `--tray` 增加"重启等待"语义：当环境标记（例如已有的 `CUTER_POWER_RESTARTED` / `CUTER_PANIC_RESTARTED`）存在且 `Acquire::AlreadyRunning` 时，不立即返回成功，而是在有限时间（例如 10 秒）内轮询重试 `Guard::acquire()`，成功则继续作为唯一实例启动。
2. 或者由 helper 侧循环重试 `spawn --tray`，并检查退出码/日志；两次尝试之间等待旧进程句柄真正结束。
3. 补回归测试/探针：注入"旧进程延迟释放互斥体"场景（例如测试用环境变量让旧进程在 suspend 后睡眠 3 秒再退），断言最终恰好有一个存活实例且热键已注册。

### N-03（P2）测试钩子在 release 生效，且 `CUTER_POWER_RESTARTED` 是死变量

**位置**：`crates/cuter-app/src/power.rs` 90-105、170-188、222-223。

**现状证据**：

- `CUTER_TEST_POWER_SUSPEND_AFTER_MS` 在 `start_power_guard()` 的守护线程和 `run_power_helper()` 中都以 `std::env::var` 读取，没有任何 `cfg(debug_assertions)` 或 `cfg(test)` 约束；release 产物同样会按该变量在指定毫秒后模拟 `PBT_APMSUSPEND` 并 `exit(0)`，helper 则按 `ms/2`、`ms*2` 模拟休眠唤醒。
- HANDOFF 第 121 节把该变量描述为"仅隐藏测试用，不写用户路径"，但代码层面它对任何来源的环境变量都生效，且未登记进 RE-009。
- `power.rs` 222 设置的 `CUTER_POWER_RESTARTED` 没有任何读取者。

**后果**：若用户/脚本/上层工具在环境里遗留该变量并启动 Cuter，程序会在运行若干毫秒后自动退出，表现类似"闪退"，排查成本高；死变量会误导后续维护者以为重启路径有特殊处理。

**建议**：

- 将测试钩子收敛为显式隐藏命令行开关（如 `--power-self-test <ms>`）或至少用 `cfg(debug_assertions)` 包住，release 不读取；如出于探针需要必须保留在 release，则登记到 RE-009 并写清风险与来源。
- 删除 `CUTER_POWER_RESTARTED`，或按 N-02 的建议真正在 `acquire_instance` 中读取并驱动等待逻辑。

### N-04（P2）本地门禁与 CI / 维护手册不一致：fmt 缺失且说法相反

**位置**：`tools/ci/check.ps1` 88-160；`.github/workflows/ci.yml` 73-82；`docs/MAINTAINER.md` 106-108；`docs/CODE-STANDARDS-COMPLIANCE.md` 41-43（RE-003）。

**现状证据**：

- `tools/ci/check.ps1` 的步骤为 clippy、单测、i18n、文档引用、release 构建、可选探针，**没有 `cargo fmt --all --check`**，也没有 CI 中的 MSRV / audit / deny。
- CI 的 `fmt` job 强制 `cargo fmt --all --check`（`ci.yml` 73-82）；RE-003 已把 fmt 设为基线并写明"之后不再接受未格式化新增代码"。
- `MAINTAINER.md` 106-108 仍写"不要跑 `cargo fmt --all`……clippy 是门禁，rustfmt 不是"，与 CI 事实相反。

**后果**：按维护手册操作的贡献者会在本地门禁全绿后，于 CI 的 fmt job 失败；同时"提交门禁"脚本自身没有覆盖新增的强制项，门禁可信度打折。

**建议**：

- 在 `check.ps1` 增加 `cargo fmt --all --check` 步骤（只检查不改写，符合"不要自动重排"的初衷），必要时加 `-SkipFmt` 之类的显式旁路。
- 改写 `MAINTAINER.md` 第 106-108 节为"格式化已由 CI 强制，提交前跑 `cargo fmt --all --check`；需要格式化时只对改动文件执行"。
- 在维护手册里明确：MSRV / audit / deny 仅在 CI 运行，本地不装工具时可跳过，但发版前需确认 CI 绿。
- `README.md` 第 183 行对 `check.ps1` 的描述同步加上 fmt。

### N-05（P2）贴图/面板场景常驻 120ms 心跳，零 GPU 待命只覆盖纯托盘

**位置**：`crates/cuter-app/src/app.rs` 9143-9162（`is_logic_busy`）、9170-9196（`logic_request_next_frame`）、9235（`ui_overlay_root` 无条件 `request_repaint`）、9252（托盘菜单 16ms 重绘）。

**现状证据**：

- `is_logic_busy()` 把"任意贴图、OCR 视口、历史视口、滚动视口存在"都判为忙碌，忙碌即 `ctx.request_repaint_after(120ms)`（`app.rs` 9151-9161、9179-9181）。
- 注释解释了原因：延迟视口隐藏后不会自己跑 pass，必须由根视口每帧重新声明，否则隐藏的贴图组回不来（`app.rs` 9151-9154）。
- CHANGELOG 0.1.98 已承认"带贴图/OCR/历史/滚动面板仍 120ms 活动心跳，完全零 GPU 需原生分层窗口重写，未做"。

**后果**：对常驻一两个贴图的用户（贴图类工具的高频场景），只要贴图开着，程序就持续以约 8fps 请求重绘并提交 GPU；这与 0.1.98 主打的"待命零 GPU"在用户感知上不一致，也是任务管理器里 GPU 偶发抖动的来源。

**建议**（与 `docs/ARCHITECTURE-REVIEW.md` 的统一重绘调度一致，不重复其预建窗口方案）：

1. 把"视口存在"与"需要重绘"解耦：贴图/面板的显隐变更、贴图交互（拖动、缩放、菜单）通过 `UiWake::wake` / 定向 `request_repaint_of` 驱动；静置时不再排 120ms 定时帧。
2. 若短期无法去掉每帧声明视口，可先降低静置贴图的帧率（例如仅在指针位于贴图内或 1 秒内有交互时用 120ms，其余退到 1s 或停帧），并保留"新贴图/切组"时的一次性顶帧（`keep_awake_until` 已有机制，见 `MAINTAINER.md` 148-154）。
3. `ui_overlay_root` 的 `ctx.request_repaint()`（`app.rs` 9235）目前是遮罩期间持续 60fps 的直接来源；遮罩需要 `GetAsyncKeyState` 轮询才保留全速，但可在遮罩 `Cloaked` / 非交互阶段合并为按需请求。
4. 验收需给出同机对照：贴图静置时的 GPU 计数器采样与 CPU 占用、贴图显隐/切换响应延迟；继续遵守"数字要有实测出处"的约定，未达成前不宣称零 GPU。

### N-06（P3）环境变量审计 RE-009 未覆盖 0.1.96–0.1.97 新增变量

**位置**：`docs/CODE-STANDARDS-COMPLIANCE.md` 71-79（RE-009 仍写"9 处"）；实际读取点还包括 `crates/cuter-app/src/power.rs`（`CUTER_TEST_POWER_SUSPEND_AFTER_MS` 两处、`CUTER_POWER_PARENT_PID`）与 `crates/cuter-app/src/main.rs` 947（`CUTER_PANIC_RESTARTED`）。

**说明**：`CUTER_OVERLAY_DEFERRED` 已按 RE-009 要求集中到 `app.rs` 880-884 的单一 helper，这部分与台账一致；但电源与 panic 重启引入的变量没有登记，RE-009 的"新增环境变量读取需在此登记理由"规则已被绕过。

**建议**：更新 RE-009 清单与计数（写入/读取分开标注），并对产品代码中的环境变量读取加一个静态检查（与 i18n/refs 类似），发现未登记变量时让门禁失败。

### N-07（P3）文档与注释漂移

| 位置 | 文档现状 | 代码/台账事实 | 建议 |
|---|---|---|---|
| `docs/MAINTAINER.md` 第 11 行 | "484 个默认测试通过；另有 11 个 ignored" | 0.1.98 口径与本次实测均为 505 passed / 0 failed / 11 ignored（第 21 行自己也写了 505） | 统一为 505（或改为不写死数字，指向最近验收记录） |
| `docs/MAINTAINER.md` 第 54-56 行 | "仍可能分散或丢失（BUG-AUDIT APP-082 待后续）" | BUG-AUDIT APP-082 状态为已修复（0.1.73，跨进程互斥体见 `crates/cuter-app/src/logging.rs` 239-267） | 改为已修复；保留"并发写入时先看进程"的排查提示即可 |
| `docs/MAINTAINER.md` 第 21 行 | "当前证据口径（0.1.97，2026-12-29）" | 0.1.98 已发布（同日），CHANGELOG / BUG-AUDIT 4.31 已记录 0.1.98 验收 | 更新版本号与引用 |
| `docs/config-audit.md` 第 112-115 行 | "验证口径（0.1.97，2026-12-29）……HANDOFF 第 95–121 节" | 0.1.98 的章节是 HANDOFF 第 122 节 | 补 0.1.98（0.1.97 节保留为历史）或标注为历史口径 |
| `docs/roadmap.md` 第 71-75 行 | "0.1.97 实测口径" | 当前版本已是 0.1.98 | 更新口径 |
| `crates/cuter-app/src/app.rs` 第 1295-1318 行 | 一大段"窗口几何自校正状态"注释（首行重复）挂在 `RootOverlayState` 上，且称"仅当 `CUTER_OVERLAY_ROOT=1` 时启用，默认仍是 0.1.79 的 deferred overlay 基线" | 全仓库已无 `CUTER_OVERLAY_ROOT` 读取点；root-host 自 0.1.81 起为默认（BUG-AUDIT CUTER-042），注释所指的 `GeometryFix` 在 1391 行反而没有自己的结构注释 | 把注释移回 `GeometryFix`，删除重复首行和过期开关描述 |
| `Cargo.toml` 第 88-90、128、137 行 | `Win32_System_Ole` / `panic = "unwind"` 行缩进与上下文不一致 | 仅格式问题，不影响行为 | 顺手对齐缩进 |
| `README.md` 第 6、139 行 | "需要 Rust 1.88 或更高版本" | `Cargo.toml` 第 12 行 `rust-version = "1.95"`，`ci.yml` MSRV job 为 `1.95.0`；按 README 安装 1.88–1.94 无法构建 | 改为 1.95，并检查 README 其余版本数字 |

### N-08（P3）规范台账内部矛盾，不能作为现行合规依据

**位置**：`docs/CODE-STANDARDS-COMPLIANCE.md` 59-60（RE-006）、62-65（RE-007）、85（0.1.83 先做的修复第 3 条）、93（自动化门禁清单）。

- **RE-006** 写"`Cargo.toml` release profile 设置 `panic = "abort"`；项目没有依赖 `catch_unwind`"，但 `Cargo.toml` 128、137 行已是 `panic = "unwind"`，`crates/cuter-app/src/main.rs` 939-961 依赖 `catch_unwind` 做 panic 自动重启。
- **MSRV**：第 93 行仍写"MSRV job：`rust-toolchain` 指定 `1.88.0`"，实际 `Cargo.toml` 12 行 `rust-version = "1.95"`、`ci.yml` 84-95 使用 `1.95.0`，RE-005 也已说明改为 1.95。
- **焦点重试**：第 85 行称"焦点 32ms 重试从游离 `std::thread::spawn` → `egui::Context` 定时 + logic 处理"，但 RE-007（62-65 行）说保留短命线程为例外，代码 `crates/cuter-app/src/app.rs` 1370-1389 仍是 `thread::Builder::spawn` + `sleep(32ms)`。

**建议**：梳理该文件的"历史记录"与"现行规则"两种性质，过期条目移入更新记录或直接改写；RE-006 需要改写为"release 使用 unwind 以支持 catch_unwind 自动重启，相关约束……"。

### N-09（P3）docs 引用检查脚本遍历整棵目录树后再过滤 `target/` 与 `.git/`

**位置**：`tools/docs/check_refs.py` 59-70。

`repo_paths()` 用 `ROOT.rglob("*")` 枚举全部文件后才在循环里跳过 `target`、`.git`、`dist`，构建产物越多越慢。本机在已有 `target/` 的仓库上实测单次运行超过 120 秒才返回（结果：24 个文件、HANDOFF 122 个小节通过）。`tools/ci/check.ps1` 的文档引用步骤直接调用该脚本，慢仓库上会显著拖长本地门禁。

**建议**：用 `os.walk` 在进入目录时就剪掉 `target`、`.git`、`dist`，或改用 `rglob` 配合逐层过滤；改动很小，可立即提速。

### N-10（P3）11 个 `#[ignore]` 用例没有固定的验收入口

**位置**：`crates/cuter-app/src/save_dialog.rs` 766（模态对话框）；`crates/cuter-core/src/update.rs` 1130（外网）；`crates/cuter-core/src/scroll.rs` 1708、`crates/cuter-core/src/capture/cursor.rs` 1081、`crates/cuter-core/src/capture/win_windows.rs` 641、`crates/cuter-core/src/capture/uia.rs` 294、`crates/cuter-core/src/capture/windows.rs` 723、779、870、`crates/cuter-core/src/capture/dxgi.rs` 667（交互式桌面）；`crates/cuter-core/src/ocr/windows_ocr.rs` 448（已安装 OCR 语言组件的交互式 Windows）。

这些用例覆盖的恰恰是真实光标、DXGI、UIA、另存为对话框和 Windows OCR 等只能真机验证的路径，但 `check.ps1 -WithProbes` 和发版清单（`docs/MAINTAINER.md` 191-210）都没有"运行 ignored 测试"的步骤；`config-audit.md` 也明确说 0.1.97 验收没有执行它们。

**建议**：在发版清单中增加一步可选的 `cargo test --workspace -- --ignored`（需要交互式桌面与外网，按环境 SKIP/记录），把结果写进 `docs/BUG-AUDIT.md` 的验收记录，避免"ignored 等于永远不跑"。

### N-11（P2）休眠/唤醒的 WGL 崩溃只是被“绕过”：底层仍不可恢复，物理休眠未真机复验

**背景（0.1.95–0.1.97 新证据）**：用户本机 0.1.95 在 2026-12-26 16:56 触发 `eframe glow_integration.rs:1037 make_current(...).unwrap()`（WGL err0），
Windows 记录 `0xc0000409 BEX64`；0.1.96 把 release 改为 `panic=unwind`，main `catch_unwind` 捕获 winit 重新抛出的 panic 后自动 spawn `--tray`，
但 2026-12-29 日志显示 pid31336 在 01:53 休眠期间 panic、错误框阻塞到 11:15 用户点确定后才重启——只是“点掉后恢复”，没有阻止休眠时触发。
0.1.97 新增 `power.rs` 电源守护：GUI 启动即拉起 `cuter.exe --power-helper`（无窗口、无 eframe/GL），主进程通过
`PowerRegisterSuspendResumeNotification(DEVICE_NOTIFY_CALLBACK)` 监听，收到 `PBT_APMSUSPEND` 立即 `std::process::exit(0)`；
helper 等 `PBT_APMRESUMEAUTOMATIC`/`PBT_APMRESUMESUSPEND` 后启动全新 `--tray`，新实例重新注册 7 个热键/托盘，并启动自己的 helper。

**残留问题**：

1. 物理休眠只做过模拟环境变量（测试钩子 `CUTER_TEST_POWER_SUSPEND_AFTER_MS`）和 helper 生命周期实测；**真实物理休眠→唤醒尚未自动验证**，
   Windows 若在 `PBT_APMSUSPEND` 之前就使显卡掉上下文（例如仅显示器断电/驱动重置），旧 WGL 仍可能先 panic。
2. 主进程在 suspend 时 `std::process::exit(0)` 属于硬退出：不执行 `on_exit`，若有未落盘配置/未完成的截图会话可能丢失；当前配置随改随存、历史逐张落盘，
   但打开中的贴图/设置/滚动会话会消失。
3. helper 本身是新生命周期参与者，N-01/N-02 的就绪握手、helper 失败 fail-open、重启与单实例竞态仍成立（0.1.97 未解决这些评审项）。

**建议**：把 N-01/N-02/A-03 的 Supervisor 状态机落地；给物理休眠验收加日志事件与探针；评估挂起前先保存/退出清理（或把无窗口原生托盘常驻作为最终方案，见 A-10），
不要让牺牲会话状态成为常态。

### N-12（P2）“纯托盘零 GPU”只覆盖无窗口待命；egui 仍承担全部交互 + 多视口声明

**证据（0.1.98 实测）**：`logic_request_next_frame` 原先 busy=120ms、空闲=1s→2s→4s 永久心跳；0.1.98 改为 busy 才有 120ms、纯托盘待命完全不排帧
（只留首次 30s 一次 trim），`\GPU Engine(*)\Utilization Percentage` 连续 8s 对主进程+helper 采样全 0.00，trim 后无 update 帧；trim 后 Alt+C 仍能唤醒截图。
但 `is_logic_busy()` 仍把“任意贴图、OCR、历史、滚动面板存在”判为 busy，所以打开贴图/面板时 8fps 活动心跳仍在。

**建议**：见 A-10：贴图改 `WS_EX_LAYERED + UpdateLayeredWindow` 静态呈现；设置/OCR/历史按需加载或独立 egui 子进程，关闭即释放；
截图遮罩与托盘菜单去 eframe 依赖后才能把“常驻零 GPU”扩展到带贴图/面板。不要仅继续调心跳间隔来冒充解决。

### N-13（P2）常驻内存仍高于 Snipaste；`--power-helper` 与静态 CRT/eframe 基线是硬成本

**实测口径（0.1.97/0.1.98 本机 release）**：升级前主进程任务管理器约 11.7MB + helper0.9MB；0.1.98 30s trim 后主进程工作集约 4.4–4.6MB，
helper 约 0.89MB（私有约1.68MB），`--power-helper` 已收紧工作集并设 BELOW_NORMAL。用户对照 Snipaste 稳定约 2.6MB。
未 trim 前主进程工作集约 59–71MB（日志“收紧前 59 MB”）。静态 CRT 使 0.1.95 exe 从 9.1MB 增至 9.3MB，0.1.96 panic=unwind 后约 11.3MB。

**判断**：这不是某个字段泄漏，而是 eframe/egui + 静态 CRT + 独立电源守护的架构下限；继续抠几十 KB 无法达到 Snipaste。若用户目标是把常驻内存真正降到个位数接近 2–3MB，
必须做 A-10 的原生常驻层重写，而不是把 0.1.98 的 4.4MB 当作已持平。

### N-14（P2）安装版“数据跟着 exe 走”的契约缺口：多用户、权限、卸载删除、迁移失败

0.1.96 起安装版通过 payload 的 `cuter.portable` + `cuter.installed` 标记把 config/logs/data/history/Screenshots 放到安装目录；`migrate_legacy_install_data()`
在 `init_logging` 之前把旧 `%APPDATA%\Cuter`、`%LOCALAPPDATA%\Cuter\history`、`%USERPROFILE%\Pictures\Cuter` 迁入；Inno `[UninstallDelete]` 清理安装目录数据。

**残留风险**：

- 数据属于安装目录而非用户：多 Windows 用户共用同一个 `D:\Program Files\Cuter` 会共享配置/历史/截图；一个用户卸载会删除所有人数据。应明确“单用户工具”契约或在设置/安装器提供 per-user 数据模式。
- Program Files 权限：`[Dirs] Permissions: users-modify` 只在管理员安装生效；普通用户写系统目录可能失败。已观察 D 盘目录 ACL 继承 Authenticated Users Modify，但这是本机环境，不代表所有机器。
- 迁移/卸载：0.1.96 之前数据显示在旧三处；新安装器若无管理员权限/旧进程占用，文件迁移可能跳过并留旧文件（设计为不阻塞），随后卸载只清安装目录，旧目录仍残留。
  本轮本机升级曾因安装路径引号出错导致中间目录被卸载，靠 `%TEMP%\Cuter-legacy-data-backup-20261226-221349` 备份恢复；说明安装/迁移前备份是必要安全网。
- 自定义 `save.dir` 指向外部目录时卸载不会删除（已在 README/卸载文案说明），用户若以为全清会留截图。

**建议**：安装/升级前自动备份旧数据并报告迁移结果；失败项在设置→诊断可见并可重试；明确卸载数据范围（可提供“保留数据”选项）；多用户共享目录给出 per-user 选项；
文档不要把“统一到安装目录”写成所有场景无代价。

## 4. 功能缺陷（用户可感知）

> 分级沿用第 1 节口径；"来源"注明是本次评审发现、BUG-AUDIT 已登记待后续，还是 README 明示的已知限制。与第 3 节工程问题交叉时只做引用，不重复计数。

| 编号 | 级别 | 功能缺陷 | 证据与来源 | 改进建议 |
|---|---|---|---|---|
| F-01 | P1 | 休眠唤醒或 panic 自动重启后，可能没有任何实例存活，托盘、热键与贴图全部消失 | 本次 N-01 / N-02（`crates/cuter-app/src/power.rs`、`crates/cuter-app/src/main.rs`） | 按 3.1、3.2 修复并加入版本验收 |
| F-02 | P1 | 多显示器混合缩放或高缩放比下，贴图尺寸、位置、初始缩放错误（例如 200% 缩放 200×100 图只画 186×86，副屏 150%/100% 尺寸错 1.5 倍） | BUG-AUDIT PIN-063（P1 待后续）、APP-100；宿主侧固定用主屏缩放 `ui_scale` | 与 APP-100 合并为"每视口 `pixels_per_point`"重构，先抽纯换算函数补单测，再做多屏真机验收 |
| F-03 | P1 | 选择 DXGI 捕获后端时的截屏正确性：`ACCESS_LOST` 后持续失败且不回退 GDI、旋转显示器黑帧/方向错、多显卡部分输出失败仍返回 Ok 导致缺屏纯黑 | BUG-AUDIT CUTER-006 / 007 / 008（均 P1 待后续）；默认后端是 GDI（`crates/cuter-core/src/config.rs` 712-726），影响主动选择 dxgi 的用户 | 短期先实现"不可恢复错误回退 GDI + 明确告警"；CUTER-008 不依赖真机可先静态修复；CUTER-006/007 排真机验收 |
| F-04 | P2 | 滚动截屏采集期间主界面与控制面板卡顿、暂停/完成要等匹配结束 | BUG-AUDIT APP-101 | worker 本地持有 stitcher，锁内只发布轻量快照；不依赖硬件，建议提前 |
| F-05 | P2 | "关闭历史"（`limit=0`）语义与文案、隐私预期冲突：关闭后旧原图仍留盘，且仍可打开历史面板查看 | BUG-AUDIT CORE-106；`crates/cuter-core/src/config.rs` 第 1402 行注释写"0 = 关闭历史（既不写盘也不显示入口）"，但 `crates/cuter-app/src/app.rs` 的 `open_history`（5033-5042 行）不检查 `enabled()`，`apply_history_limit`（7690-7698 行）只在启用时裁剪 | 先做产品决策（建议：关闭 = 停止新增，旧图保留可查看/清空，并改掉"不显示入口"的表述）；同步设置页文案、i18n 与 `docs/config-audit.md` |
| F-06 | P2 | 交互视口（遮罩、托盘菜单、贴图、各面板）的下一帧依赖 eframe 自驱重绘，存在偶发卡住、隐藏视口不回显的风险 | BUG-AUDIT CUTER-039（0.1.79 回退后待后续）；`crates/cuter-app/src/app.rs` 9151-9161、9252 | 归入第 7 节统一呈现层/重绘调度方案，不再重试 `WM_PAINT` 帧泵 |
| F-07 | P2 | OCR 对竖排、旋转文本只得到轴对齐矩形；横竖混排的阅读顺序仍按引擎原始顺序且没有真实样本验证 | README 第 233 行；内置 Windows OCR 的返回框限制 | 在 UI 标明能力边界；为在线四点框补真实混排样本验证；与 M3 离线表格 OCR 一起覆盖 |
| F-08 | P2 | 自动滚动对忽略合成滚轮消息的程序无效，按 `A` 后没有任何滚动 | README 第 232 行；`crates/cuter-core/src/config.rs` 1350-1352 的 `auto_scroll` 默认关、`auto_stall_frames` 提供停滞停止 | 停滞时给出"目标程序忽略滚轮，请手动滚动"的明确提示，保留已拼接内容；不要默认开启自动滚动 |
| F-09 | P2 | 热键被其它程序占用或格式非法时，只有打开"设置 → 诊断"才会看到警告；普通用户表现为"按热键没反应" | `crates/cuter-app/src/desktop.rs` 906-921 的注释明确承认只在设置界面提示；`crates/cuter-app/src/app.rs` 8281-8307 只画在诊断警告卡片 | 首次注册失败用托盘气泡或一次性状态提示；托盘菜单与设置入口加警告标记（见 G-02） |
| F-10 | P2 | 未做代码签名：首次运行 SmartScreen 提示未知发布者，Defender 曾误报并拦截执行 | README 第 229-230 行；`docs/roadmap.md` 代码签名一节 | 证书属外部条件；短期在下载页/README 给出文件校验值与排除指引，长期按路线图签名（G-09 的前置条件） |
| F-11 | P3 | 托盘气泡通知、原生另存为对话框、真实鼠标指针路径尚未在自动化或当前开发机被证明可用 | README 第 199-202 行；`docs/roadmap.md` 第 55-57 行 | 按 N-10 纳入发版人工验收并写回 `docs/BUG-AUDIT.md`；不要把"有探针脚本"当作已通过 |
| F-12 | P2 | Alt 组合键无法截到会被 Alt 关闭的悬浮提示（hover tooltip）：按 Alt 时目标程序已关闭提示，`RegisterHotKey` 之后才到 | 用户 Snipaste 截图+反馈（0.1.99）；目标程序行为决定，非 Cuter 能事后恢复 | 0.1.99 已在设置页提示用 F1/F2 单键，并把热键改为按键录制；建议进一步提供“悬浮提示/瞬时界面”推荐预设（如 F1），或可选低层键盘预捕获（侵入式，默认关） |
| F-13 | P2 | 常驻内存仍高于 Snipaste（实测主约4.4–4.6MB + helper0.89MB vs Snipaste2.6MB；静置一次trim前59–71MB） | 0.1.98本机 release 采样；N-13、A-10 | 纯托盘 GPU 已0.00；内存要接近2–3MB需原生常驻层+A-10按需egui；短期至少保持30s trim并给设置页/任务管理器实测口径 |
| F-14 | P3 | 按键录制仍有边界：Win 键修饰、部分媒体键/输入法组合未覆盖；录制 UI 仅编译/单测/格式化，未做真实鼠标点击自动化；Alt/PrintScreen 轮询绑定可能依赖焦点 | 0.1.99 `app.rs::poll_hotkey_recording`、`hotkey_key_token`；egui Key 枚举无 PrintScreen/Win super | 增加 Win 键与媒体键支持/提示、设置页录制状态自动化探针；对不支持键保留可读错误；把键盘录制列入发版手工验收 |

## 5. 功能缺失与新增功能建议

### 5.1 路线图已规划、尚未交付的能力

以下来自 `docs/roadmap.md` 的"还没做"与 M2–M4，不属本次新发现，只给优先级建议：

| 来源 | 能力 | 建议 |
|---|---|---|
| M2（下一版） | 截图行为：Esc 确认、完成动作绑定、禁用滚轮、Win 键屏蔽、忽略模拟复制；遮罩色/边框/锚点/十字线/辅助线设置；手动/快捷/自动独立保存路径、文件名预览、复制为文件策略 | 优先"完成动作绑定 + 独立保存路径 + 文件名预览"：直接减少截图后的重复操作；遮罩视觉类设置可后置 |
| M3（规划） | 贴图文字/HTML 转图、缩略图/平滑缩放/阴影色/恢复栈；标注重编辑/图层顺序；录屏 MP4/WMV/GIF；离线表格 OCR；脚本化 CLI（JSON/退出码/多输出）/MCP | 建议顺序：标注重编辑/图层顺序与贴图恢复栈（`cuter-ui` 现有模型可复用）→ 脚本化 CLI/MCP（自动化与探针复用）→ 离线表格 OCR → 录屏（新子系统，工作量最大） |
| 长期 | 代码签名、多显示器混合缩放、屏幕翻译与以图搜图、macOS/Linux | 代码签名应先于新增智能功能（它影响分发与信任）；混合缩放与 F-02 一起排硬件验收；翻译/搜图在确定外部 HTTP 端点后再立项 |

新增能力仍须遵守现有约定：每个设置开关要有真实作用点，并能用单测、探针或实测数据证明；配置字段要进入 `docs/config-audit.md`，坏配置与迁移要有兜底（`docs/MAINTAINER.md` 62-66）。

### 5.2 本次建议新增的功能（不在现有路线图中）

| 编号 | 级别 | 建议功能 | 依据与可行性 | 落点 |
|---|---|---|---|---|
| G-01 | P2 | 窗口级一键截图热键：截取鼠标所在或当前前台窗口，无需框选 | `HotkeyConfig` 现有 9 项只有框选/当前显示器/整个桌面/滚动/贴图/OCR/贴图组（`crates/cuter-core/src/config.rs` 599-618），没有窗口捕获；`cuter-core` 已有 `WindowDetector::visible_windows()` 按 z 序返回 `SnapWindow`（`crates/cuter-core/src/capture/mod.rs` 200-247），取最上层非工具窗口矩形后直接复用现有按区域捕获与标注流程 | 配置增加 `capture_window` 热键、托盘菜单加项、README 热键表更新 |
| G-02 | P2 | 热键冲突主动提示（对应 F-09）：注册/重注册失败时用托盘气泡或一次性浮层告知，设置导航与托盘菜单带警告标记 | `Hotkeys::failures()` 已保存失败原因（`crates/cuter-app/src/desktop.rs` 870-892、929-932），`app.rs` 已有 `warnings`、`notifier` 与状态栏机制 | `app.rs` 启动完成/重注册后检查失败列表；设置页保留现有诊断卡片 |
| G-03 | P3 | 标注样式按工具记忆与用户预设：每个工具保留自己的颜色/线宽/填充/字号，另提供 3–5 个可命名预设与最近颜色 | `AnnotateConfig` 目前只有一份 `stroke_color`、`stroke_width`、`fill_shapes`、`font_size`、`mosaic_block`、`blur_radius`（`crates/cuter-core/src/config.rs` 796-817），不同工具共享同一套默认值 | 配置结构 + 工具条样式区；注意旧配置迁移（参考 `border_style_rev` 的做法） |
| G-04 | P3 | 历史收藏/锁定与检索：重要截图锁定不被自动淘汰，支持按时间/尺寸筛选与批量删除 | 历史按 `limit` 淘汰最旧（`crates/cuter-core/src/config.rs` 1425-1436，上限 500）；`crates/cuter-ui/src/history_panel.rs` 没有搜索或筛选入口（只有列表/删除/操作） | `HistoryEntry` 增加锁定标记、`apply_limit` 跳过锁定项；面板加筛选与批量操作；与 F-05 的语义调整一起设计 |
| G-05 | P3 | OCR 结果导出与语言组件引导：支持导出 `.txt`/`.md`；设置页加"打开 Windows 语言设置"按钮 | OCR 面板目前只有逐行复制与"复制全部"（`crates/cuter-ui/src/ocr_panel.rs` 932-969）；设置页已能列出系统 OCR 语言并给出文字指引（`crates/cuter-app/src/app.rs` 7738-7759） | OCR 面板底栏加导出按钮；语言区复用现有语言列表，按钮调用系统设置页 |
| G-06 | P3 | 配置与数据备份入口：设置页提供导出配置、导入配置、恢复默认、打开备份目录 | `Config::load` 已保留损坏配置的时间戳备份（`crates/cuter-core/src/config.rs` 99-107），安装版有首次迁移，但用户侧没有导出/导入入口；便携版换机、复现问题都需要 | 设置"通用/诊断"页；导入前做 `sanitize` 并写备份 |
| G-07 | P3 | 延时截图的可见反馈与定时连拍：延时期间显示倒计时浮层/提示音；可选固定间隔连拍或同区域重复截图 | `capture.delay_ms` 等待期目前只在状态栏显示"{} 毫秒后捕获…"（`crates/cuter-app/src/app.rs` 3274-3280），`play_sound` 开关已存在 | 遮罩前的轻量提示窗/托盘气泡 + 捕获队列；保持默认关闭，避免打扰 |
| G-08 | P3 | 一键诊断包：导出脱敏配置 + 日志尾部 + 版本/显示器/捕获后端信息 | README 的反馈问题模板要求系统版本、缩放、诊断页截图与日志（README 第 236-242 行）；诊断页已有捕获后端、启动耗时与打开目录入口（README 第 135 行） | 诊断页按钮生成 zip（或纯文本打包），先做脱敏（用户名、路径、在线 OCR 地址等） |
| G-09 | P3 | 签名后的自动更新：下载更新包、校验 SHA-256、用户确认后替换并重启 | 目前只检查更新、提示并打开下载页，不下载替换（`crates/cuter-core/src/config.rs` 526-533 注释）；代码签名后可建立信任链，也可顺带缓解 F-10 | 与代码签名、发布渠道一并设计；更新前保留旧版回滚路径 |
| G-10 | P2 | 原生分层贴图窗口（sniplite 式）：`WS_EX_LAYERED + UpdateLayeredWindow` 静态位图、CPU变换、可选独立阴影 halo；无连续egui视口 | 0.1.93/0.1.95 贴图透明/边框/右键宽大问题已逐一修，但贴图仍依赖 egui deferred viewport；0.1.98 纯托盘零GPU，贴图显示时仍120ms心跳 | 先迁贴图（范围独立、收益直接），`cuter-ui::pin` 渲染与输入状态从 egui 解耦；`cuter_core::Frame`/变换复用；验收：贴图静置GPU 0、拖动/缩放响应不降级 |
| G-11 | P2 | 原生截图遮罩 + 标注工具栏（可选中继方案）：Win32 DIB/DXGI冻结帧、GDI/DirectWrite 文字、CPU马赛克/模糊、脏区WM_PAINT，只有活动交互才定时 | 当前 `overlay.rs`/`toolbar.rs` 仍 egui；0.1.99 Alt tooltip问题本质也是热键/捕获架构；sniplite 同类为原生呈现 | 分阶段：先原生贴图→托盘/热键/遮罩常驻host→设置/OCR/历史按需egui子进程；保留 egui 标注作为过渡；验收需 IME/撤销重做/滚动预览完整回归 |
| G-12 | P3 | 热键/瞬时捕获工作流增强：默认单键预设（F1/F2/PrtSc）、悬浮提示捕获提示、按前台窗口截图热键、可配置多套截图预设 | F-12；G-01 已建议窗口级热键；`HotkeyConfig` 目前只有单套9项且默认 Alt+C 会关闭 hover tooltip | 可先做“F1/F2 预设”按钮和迁移引导；低层键盘预捕获若做必须显式授权/默认关闭并测 Alt+Tab/输入法副作用 |

## 6. BUG-AUDIT 既有待后续 10 项：推进建议

> 以下均为 `docs/BUG-AUDIT.md` 已登记、截至 0.1.98 仍为"待后续"的条目，**不是本次新发现**。按"是否依赖真机/硬件、是否阻塞体验"排序给出建议；详述见 BUG-AUDIT 对应行。

| ID | 级别 | 简述 | 推进建议 |
|---|---|---|---|
| APP-101 | P3（建议提前） | 滚动采集 worker 在会话锁内做整帧匹配/缩略图，UI 线程同锁卡顿 | 不依赖硬件、收益直接：先把 stitcher 移到 worker 本地，锁内只发布轻量快照/预生成预览，Finish 用 `mem::replace`/`Arc` 取图；可与 N-05 的帧调度一起做 |
| CORE-106 | P3 | `history.limit=0` 的"关闭"语义与文案/行为不一致 | 先做产品决策（建议：关闭仅停止新增，旧记录保留可查看/清空，设置页文案明确写"不再保存新截图，已有记录仍可查看和清空"），同步 `docs/config-audit.md` 与 i18n 文案；工作量小 |
| CUTER-008 | P1 | DXGI 部分输出失败仍返回 Ok，缺失屏被当纯黑 | 可静态修复并写单测/模拟输出表，不必等真机；建议尽快处理，避免多显卡用户截到黑块却无告警 |
| CUTER-006 | P1 | DXGI `ACCESS_LOST` 后永不重建，捕获持续失败 | 先加可重建错误分支与诊断日志（区分可重建/需回退 GDI），先在真机锁屏/改分辨率场景验证；短期至少做到失败后回退 GDI，不再持续失败 |
| CUTER-007 | P1 | DXGI 不支持旋转显示器 | 需旋转显示器真机；先按 `DXGI_OUTPUT_DESC.Rotation` 写 staging/旋转逻辑并配离线单测，真机只做验收 |
| PIN-063 | P1 | 贴图物理像素/点/主屏缩放混用，200% 缩放与副屏尺寸错误 | 与 APP-100 同根因，合并为一次"每视口 pixels_per_point"重构；先抽纯换算函数加单测，再接多屏真机验证 |
| APP-100 | P3 | 混合 DPI 下贴图换算固定主屏缩放 | 与 PIN-063 一并处理；单屏环境需靠单测覆盖 150%/200%/副屏负坐标 |
| CORE-028 | P2 | DXGI 驱动已合成指针时仍重复叠加光标 | 依赖具体驱动真机；先读 `DXGI_OUTDUPL_FRAME_INFO` Pointer 标志决定是否分离光标，并用日志暴露判断分支，便于真机核对 |
| CORE-029 | P2 | 无条件丢弃第一次成功帧，静态桌面冷启动可能耗尽重试 | 改为按 `LastPresentTime`/实际内容判空帧；可在无硬件环境下模拟帧序列写单测，真机确认驱动行为 |
| CUTER-039 | P2（架构加固） | 交互视口依赖 eframe 自驱重绘，帧链可能断 | 不再重试已被回退的 `WM_PAINT` 泵；与 `docs/ARCHITECTURE-REVIEW.md` 的"预建窗口 + prime→commit→reveal→focus + 统一重绘调度"合并推进，先积累真实断链日志证据 |

**建议顺序**：先做不依赖硬件的 APP-101、CORE-106、CUTER-008；把 PIN-063 + APP-100 合成一个重构项并配套单测；DXGI 四项（CUTER-006/007、CORE-028/029）统一安排一轮真机验收窗口；CUTER-039 归入 sniplite 架构路线，不单独打补丁。

## 7. 架构方向的问题与重构建议

现有三层划分（`cuter-core` 不碰 UI、`cuter-ui` 不碰 Win32、`cuter-app` 做编排）本身清晰，问题集中在应用层宿主与平台/呈现模型的耦合上。

### 7.1 架构问题

| 编号 | 级别 | 问题 | 证据 | 重构方向 |
|---|---|---|---|---|
| A-01 | P1 | 宿主巨石：`CuterApp` 一个类型同时持有配置、主题字体、托盘热键、实例守卫、截图请求状态机、遮罩、贴图、OCR、滚动、历史、更新、通知、诊断等约 95 个字段；`app.rs` 9,563 行 | `crates/cuter-app/src/app.rs` 2292-2660（结构体字段）；`docs/CODE-STANDARDS-COMPLIANCE.md` RE-004 已登记存量未拆完 | 按子状态机拆模块（见 7.3）；`CuterApp` 只保留视口声明与帧调度入口，各子系统通过明确接口交换消息 |
| A-02 | P1 | 两套呈现模型并存：遮罩与托盘菜单使用"借用根窗口"（root-host），贴图、历史、OCR、滚动面板仍走 deferred 视口，并保留 `CUTER_OVERLAY_DEFERRED` 回退分支 | `crates/cuter-app/src/app.rs` 880-884（回退开关）、9151-9161（"贴图与各个面板都是延迟视口"）、`docs/ARCHITECTURE-REVIEW.md` 的阶段 1/2 | 收敛到单一宿主窗口/Presenter 抽象：预建隐藏窗口 + prime→commit→reveal→focus，统一所有交互视口的显隐与重绘；删除双路径后再处理 N-05 |
| A-03 | P1 | 进程生命周期缺少监督者：电源守护、panic 重启、单实例互斥体、自启之间靠隐式约定协作，没有就绪握手与重试状态机 | 本次 N-01 / N-02；`crates/cuter-app/src/power.rs`、`crates/cuter-app/src/main.rs` 724-752、941-961 | 引入显式的 Supervisor/生命周期状态机（就绪、休眠退出、唤醒重建、重启等待互斥体、失败退避），并抽成无头可测的纯状态迁移 |
| A-04 | P2 | 轮询驱动的交互：遮罩每帧 `GetCursorPos`/`GetAsyncKeyState` 轮询并无条件 `request_repaint`；托盘菜单固定 16ms 重绘与光标轮询 | `crates/cuter-app/src/app.rs` 9212-9215、9235、9251-9255；历史修复 CUTER-031/032 | 改为窗口消息/原始输入驱动，仅在拖动等活跃交互期间保留高频轮询；以 GPU 采样与响应延迟作为验收，不靠猜测 |
| A-05 | P2 | 配置与运行时状态双份维护：`Config` 之外又保存 `pin_group`、`ui_scale`、`theme`、`history_limit_backup` 等镜像字段，靠各处的同步调用保持一致 | `crates/cuter-app/src/app.rs` 2292-2660 字段；历史缺陷 APP-095（`pin_group` 不同步导致贴图全消失）、APP-098、UI-052；`persist_config`（8309-8317 行）专门同步 `pin_group` | 单一事实来源：派生值改为读取时计算，必须缓存的状态集中在少数的 `apply_*` 入口并补状态迁移测试 |
| A-06 | P2 | 坐标与缩放单位契约不统一：core 约定物理像素，宿主里贴图固定用主屏 `ui_scale` 换算点 | `crates/cuter-app/src/app.rs` 1299-1312（GeometryFix 注释描述两套缩放链）；BUG-AUDIT PIN-063 / APP-100 | 所有视口统一按各自 `pixels_per_point` 解析缩放；把"物理像素 / egui 点 / 缩放"做成明确的换算层，禁止直接用主屏缩放 |
| A-07 | P2 | 配置演进没有 schema 版本与迁移链：仅靠字段默认值和个别修订标记（如 `border_style_rev`）兼容旧配置 | `crates/cuter-core/src/config.rs` 1196-1197（迁移标记）、99-107（损坏回退）；M2 将新增多组字段 | 引入 `config_version` 与顺序迁移函数，坏文件/未来版本只读或备份；每个迁移配单测 |
| A-08 | P2 | 可测试性偏弱：关键生命周期嵌在 Win32/GL/eframe 路径中，测试以纯函数为主；`power`/重启/单实例竞态没有无头状态测试，只能靠隐藏环境变量手动模拟 | 本次 N-02/N-03；`crates/cuter-app/src/power.rs` 90-105、170-188；11 个 `#[ignore]` 测试（N-10） | 把生命周期决策、重启等待、通知状态抽成不依赖 Win32 的状态机单测；真实 Win32 部分留给探针，减少对测试环境变量的依赖 |
| A-09 | P1（缓解已落地，根因未除） | eframe/glutin 的 WGL `make_current` 失败会 panic；release `panic=abort` 曾导致 `0xc0000409` 硬崩、托盘/热键全失；0.1.96 catch_unwind+自动重启，0.1.97 电源守护休眠前退出旧GL/唤醒重建 | 本机日志 2026-12-26 16:56（0.1.95 0xc0000409）、2026-12-29 01:53（0.1.96 panic 阻塞到11:15才重启）；`power.rs`；winit 0.30.13 runner catch/resume；eframe 0.38.1 仍 unwrap | 保留0.1.97电源守护与0.1.96兜底；补 N-01/N-02 握手与重启竞态；真实物理休眠验收；长期按 A-10 去掉驻留OpenGL，只在按需设置UI中保留egui，才从根上避免便携贴图/托盘被WGL故障波及 |
| A-10 | P1（方向） | **egui 并非只服务设置界面**：目前截图遮罩/标注工具栏、贴图、托盘菜单、OCR结果、截图历史、滚动预览都在 egui/eframe；因此0.1.98只能做到“纯托盘无窗口”零GPU，贴图或面板在就必须120ms重绘；内存下限也由egui+静态CRT决定 | `crates/cuter-ui/src/{overlay,pin,toolbar,ocr_panel,history_panel}.rs`；`app.rs::is_logic_busy`；0.1.98实测 | 目标分层：**常驻原生Win32层**（托盘、全局热键、截图遮罩、贴图、电源守护，零GL） + **按需egui层**（设置、OCR结果、历史，独立子进程/按需启动、关闭释放）。实施顺序：①原生分层贴图（sniplite式，见G-10）②托盘菜单/热键/遮罩原生host ③设置/OCR/历史按需egui进程；复用 cuter-core Frame/捕获/OCR/历史与现有标注算法，重写 `overlay`/`pin` 状态机与文字IME交互；每阶段附GPU/内存/交互回归，不把“计划”写成已完成 |
| A-11 | P1 | 发布/环境与数据契约风险：动态MSVC CRT曾使未装VC++运行库机器无法启动（0.1.95已改静态CRT并加打包门禁）；安装版数据统一安装目录后又引入多用户共享/权限/卸载删除/迁移残留问题（N-14） | 旧exe dumpbin含VCRUNTIME140/UCRT、本机无运行库反馈；`.cargo/config.toml`、打包脚本；0.1.96安装器/迁移；0.1.97本机升级与scratch卸载 | 保留静态CRT门禁；把迁移/卸载做成可观测、可回滚、备份先行；明确单用户安装契约或per-user模式；新增依赖/运行时/数据路径变更必须同时更新测试、README、安装器与发布说明 |
| A-12 | P2 | 性能验证仍碎片化：默认测试只覆盖无头逻辑；GPU/内存/休眠/热键等真机结果散在 CHANGELOG/HANDOFF/BUG-AUDIT 各处；历史上多次用理论/局部实测代替整机验证造成误判（0.1.89/0.1.90/0.1.96） | 0.1.98 GPU计数器/WS实测、0.1.97模拟suspend；N-10、N-11、F-14；HANDOFF 114–122 | 建固定“待机基线”基准：空闲2s/10s/2min的GPU计数器、主+helper工作集、CPU增量；贴图/遮罩/设置打开场景分开采样；物理休眠wake、Alt+tooltip、热键录制列入真机矩阵并写回文档；未实测项明确标“待确认”，不再用单测替代 |

### 7.2 为什么先动 A-01/A-02/A-03

- A-03 的两条故障（F-01）会在用户毫无感知的情况下让程序彻底消失，属于可用性底线，且修法不依赖 UI 重写。
- A-02 决定了 N-05（有贴图就 120ms 心跳）、F-06（视口重绘可靠性）与 APP-101 的工作量：在 deferred 视口模型下，根视口必须每帧重新声明贴图/面板，无法真正停帧；切到统一宿主窗口后，显隐可以由窗口状态直接表达，心跳才可能事件化。
- A-01 不先拆，后续每加一个功能（M2 的保存路径分离、M3 的贴图恢复栈/标注重编辑、录屏）都会继续往 9,500 行的单文件里堆，评审与回归成本递增。

### 7.3 重构落地顺序（渐进、可回归）

1. **`app.rs` 拆分首批**（只搬状态与纯函数，不改行为）：overlay 宿主与几何校正（`RootOverlayState`、`RootOverlayPhase`、`GeometryFix`、焦点确认）；贴图管理（`pins` 集合、显隐、几何、`sync_menu_shift`、分组）；滚动会话桥接（`ScrollSession`、worker、`ScrollPanel` 动作）；历史面板桥接与设置页；托盘与热键分发。每步保持现有 505 个单测通过并抽跑相关快速探针。
2. **生命周期状态机**：先在 `cuter-app` 内新增无 Win32 依赖的 supervisor 状态模块与单测，再接回 `power.rs` / `main.rs` 的 Windows 调用；随后移除或 Debug 限定测试环境变量。
3. **统一呈现层**：按 `docs/ARCHITECTURE-REVIEW.md` 的预建窗口路线推进，把历史/OCR/滚动面板与贴图迁入同一宿主模型，再评估 N-05 的停帧；不要回退到 `WM_PAINT` 定时泵。
4. **坐标与配置治理**：在拆出贴图模块时同步统一每视口 `pixels_per_point`（F-02）；在 M2 新字段落地前加 `config_version` 与迁移链。
5. **UI 模块存量债**：`overlay.rs`、`pin.rs`、`toolbar.rs`、`scroll.rs` 均在 2.5k–3.4k 行量级，`docs/CODE-STANDARDS-COMPLIANCE.md` 基线中的超长函数（如 `toolbar.rs::draw_icon` 约 323 行、`pin.rs::ui` 约 318 行）继续按模块渐进收敛，不阻塞功能版本。
6. **构建配置**：release 已用 `lto = "fat"`、`codegen-units = 1`、`panic = "unwind"`、`strip = "symbols"`，并提供 `release-small`；0.1.98 的 release exe 11,320,832 字节是当前体积基线，继续压体积的收益需与启动延迟、热路径性能一起衡量，不建议在没有测量目标时随意改 profile。

### 7.4 原生/egui 边界与 sniplite 对照（0.1.98 实测后的补充结论）

| 维度 | sniplite（读源码结论） | Cuter 0.1.99 现状 | 结论 |
|---|---|---|---|
| 常驻渲染 | 原生 Win32：贴图 `WS_EX_LAYERED + UpdateLayeredWindow`；阴影为独立透明 halo；主托盘无周期 GL 帧 | 仍 eframe/glow 多视口；0.1.98 纯托盘无心跳，贴图/面板在则120ms活动心跳 | 纯托盘已对齐思路；贴图与面板仍需 A-10 的 native 重写才能彻底对齐 |
| 截图遮罩 | 原生窗口+DIB/DXGI冻结帧+CPU标注+WM_PAINT/按需timer | egui root-host 遮罩/工具栏/文字编辑；活动期需轮询 | 遮罩重写是 A-10 中最大工作量；先做原生贴图收益最直接 |
| 右键菜单 | 原生 TrackPopupMenu，不移动窗口 | 0.1.92 已采用原生 TrackPopupMenu，0.1.95/0.1.96 修正画布/菜单语义 | 已对齐；见 0.1.92–0.1.96 历史 |
| 休眠/显卡重置 | 无 OpenGL 上下文，不依赖 WGL；原生窗口/位图 | 0.1.97 电源守护休眠前退出旧GL、唤醒重建；仍依赖电源通知与 helper | 是缓解不是消除；A-09/A-10 |
| 空闲内存 | 2.6MB 级（用户任务管理器对照） | 0.1.98 30s后主约4.4–4.6MB + helper0.89MB；未trim前59–71MB | 有显著改善但未持平；不得宣称达到Snipaste |
| 热键与悬浮提示 | 原生全局热键；默认 F1 单键不关闭 hover tooltip | 仍 global-hotkey；默认 Alt+C 会先关闭被 Alt 关闭的 tooltip；0.1.99 录制器可设 F1 并提示 | Alt 组合键物理上无法截到已关闭 tooltip；推荐 F1/F2/PrtSc；若要 Alt 同时捕获需低级键盘预捕获（默认关的另选项） |

**边界说明**：本表把 sniplite 源码对照、Cuter 已实测（0.1.95–0.1.99）与架构建议放在同一处；G-10/G-11/A-10 不是已完成事项，不能把本文当作功能交付清单。

## 8. 改进路线

### 8.1 短期（建议纳入下一个补丁版本，优先修 P1）

1. **修复 N-01 / N-02 / F-01**：helper 就绪握手 + 主进程条件退出；`--tray` 在重启标记下等待并重试获取单实例；helper 启动新实例失败重试；补对应日志事件名与回归测试/探针。
2. **收敛 N-03**：release 不读取 `CUTER_TEST_POWER_SUSPEND_AFTER_MS`（改用显式隐藏参数或 debug 限定）；删除或实现 `CUTER_POWER_RESTARTED`；更新 RE-009（N-06）。
3. **门禁一致（N-04）**：`check.ps1` 增加 `cargo fmt --all --check`；修正 `docs/MAINTAINER.md` 第 106-108 行及 N-07 表内各项漂移（含 README 的 Rust 版本）；顺手处理 N-09 的剪枝。
4. **低成本功能修复**：F-05 / CORE-106 历史关闭语义（先定语义再改文案与 `open_history` 门禁）；F-09 + G-02 热键冲突主动提示；F-08 自动滚动停滞提示；G-05 的 OCR 语言设置入口。
5. **验收口径**：跑通 `check.ps1`（含 fmt）；用保留的电源自检开关验证"helper 启动失败 / 旧进程延迟释放互斥体 / 正常唤醒"三种场景；记录日志与实例数，更新 BUG-AUDIT 验收记录。
6. **N-11/F-12 补充**：把电源守护 fail-open/重启竞态修掉（N-01/N-02）；在真实休眠唤醒矩阵中验证0.1.97电源守护；热键录制补 Win/媒体键处理与桌面自动化；给悬浮提示提供F1/F2预设/引导（不默认改用户绑定）。

### 8.2 中期（功能版本间隙）

1. **N-05 贴图/面板待命帧调度**：显隐/交互事件驱动，静置时不排 120ms 帧；给出同机 GPU 计数器与响应延迟实测对照。
2. **F-04 / APP-101 滚动锁重构**、**F-03 / CUTER-008 部分输出错误**（均不依赖新硬件）；新增 G-01 窗口级截图热键、G-03 标注预设、G-04 历史收藏与筛选。
3. **架构第一阶段**：按 7.3 启动 `app.rs` 拆分首批纯提取（overlay 宿主 / 贴图几何工具 / 滚动桥接），把 `pin_group` 等镜像状态收敛（A-05），保持测试与探针回归。
4. **A-03 生命周期状态机**：抽出无 Win32 依赖的 supervisor 状态机与单测，再接回真实平台层。
5. **F-06 / CUTER-039 与 A-02**：与 sniplite 预建窗口/统一呈现层路线合并评估，先补真实断链证据，再迁移历史/OCR/滚动面板与贴图。
6. **A-10/G-10/G-11 原生常驻层**：先迁贴图到原生分层窗口（验证贴图静置GPU 0、拖动/缩放/菜单/透明/DPI不回归），再迁托盘/热键/遮罩，最后把设置/OCR/历史做成按需egui；每阶段对照主+helper工作集与GPU采样，不把未完成阶段写成完成。
7. **A-11/N-14 安装数据契约**：明确单用户/多用户模式、迁移前备份、迁移失败可重试/诊断、卸载数据确认与自定义目录例外；补安装升级/卸载/回滚探针。

### 8.3 长期（与 `docs/roadmap.md` 对齐）

- 硬件依赖项集中一轮真机矩阵：混合 DPI 多屏（F-02：PIN-063 + APP-100，并落实 A-06 每视口缩放）、旋转屏与 DXGI（CUTER-006/007、CORE-028/029）。
- 代码签名（F-10，路线图已说明是 Defender 误报与 SmartScreen 的根因）；随后评估 G-09 自动更新。
- 配置 schema 版本与迁移链（A-07）需在 M2 新增多组字段前落地；M2/M3 能力与 M4 性能目标按路线图推进；屏幕翻译/以图搜图仅在确定外部 HTTP 端点后立项。
- 新增功能需按"有真实作用点 + 有验证证据"逐项交付；不要把本文第 5 节的功能建议当作已排期承诺。
- A-10 的最终形态（原生常驻层+按需egui）是贴近 sniplite/Snipaste 常驻内存/零GPU的必要条件，不是可选打磨；但仍须保持 egui 设置/OCR/历史能力与中文IME回归。

## 9. 本次评审的验证边界

- 初版（0.1.98）：实际运行 `cargo test --workspace --offline`：505 passed / 0 failed / 11 ignored；`tools/docs/check_refs.py` 运行通过；未运行 clippy/fmt/release/桌面探针与性能采样。N-01～N-10、F-01～F-11、G-01～G-09、A-01～A-08 为初版评审登记，**截至本文更新时仍未全部修复/排期**；其中 N-01～N-05 仍直接适用于0.1.99（N-05 已被0.1.98部分缓解为仅贴图/面板残留）。
- 0.1.95–0.1.99 发布验证（来自各版 CHANGELOG/HANDOFF/BUG-AUDIT 记录，不在本次文档更新中重跑）：0.1.95 静态 CRT dumpbin 仅系统 DLL、505 tests/clippy/fmt；0.1.96 版本505 tests/clippy/fmt、本机升级与新统一数据布局、scratch卸载目录完全删除；0.1.97 505 tests/clippy/fmt、helper生命周期与模拟suspend→resume重建、本机升级0.1.97；0.1.98 505 tests/clippy/fmt、纯托盘trim后GPU计数器8s全0/无update帧/热键唤醒仍正常、本机release主WS4.4–4.6MB+helper0.89MB；0.1.99 505 tests/clippy/fmt、i18n495 keys/512 entries/0 missing、本机升级pid27524、历史30张保留。**这些是历史发布记录，不等同于本次评审再次实测。**
- 未验证/明确待确认：真实物理休眠→唤醒（0.1.97仅模拟电源通知与helper生命周期，未主动触发整机休眠）；0.1.99键盘录制的真实鼠标点击/中文输入法/Alt+Tab干扰自动化；无运行库的干净Windows VM；多用户Program Files共享数据/卸载；11个#[ignore]桌面/外网用例；0.1.99的docs引用检查未完成最终全量运行。发布前仍应补真机验收并把结果写回 BUG-AUDIT/HANDOFF。
- 后续维护：每修完一项，把结果写入 CHANGELOG/HANDOFF/BUG-AUDIT，并在本文对应 N/F/G/A 条目注明“已修复版本/残留”；不要删掉旧编号造成引用断裂，也不要把计划/建议当作已交付。
