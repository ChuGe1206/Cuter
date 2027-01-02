# 更新日志

按版本倒序。只写**用户能感知的变化**与**实测数字**——数字都来自真实探针或 `git log`，
不凭记忆。每条后面的「见 HANDOFF 第 N 节」指向 `docs/HANDOFF.md` 里的完整来龙去脉。

版本号规则：`0.1.x` 每完成一轮可交付的改动就 +1；同一版本号内的提交不单独发版。

---

## 0.1.100 · 2026-01-02

### 按 IMPROVEMENT-REVIEW 第一批：电源守护握手/fail-open、重启互斥体竞态、测试钩子、门禁与文档修复

- **N-01 电源守护 fail-open**：主进程启动 helper 时传 `CUTER_POWER_READY_FILE`；helper 成功注册电源通知后写入 `ready <pid>`，
  主进程最多等3秒校验内容，才置 helper_ready=true/记录“电源守护握手成功”。超时/失败记录 WARN。收到 `PBT_APMSUSPEND` 时检查
  ready 与 `helper_alive(pid)`（OpenProcess+WaitForSingleObject）；任一不满足则 **fail-open：不退出旧进程**，记 ERROR，交回 panic 兜底，
  避免 helper 起不来时休眠退出后无人重建。已实测握手成功 + 模拟 suspend/resume 新pid/新helper/7热键。
- **N-02 重启单实例竞态**：`acquire_instance` 在 `--tray` + `CUTER_POWER_RESTARTED` 或 `CUTER_PANIC_RESTARTED` 存在时不再立即按
  “AlreadyRunning=成功退出”，而是在最多10秒内每100ms重试 `Guard::acquire()`；旧进程释放后新实例接管并记录“自动重启：旧实例互斥体已释放，
  新实例接管”。真实双进程竞态实测：A持有互斥体时B等待存活，杀A后B接管、注册7热键并启动自己的helper。
- **N-03 测试钩子**：`test_suspend_ms()` 仅在 `cfg!(debug_assertions)` 读取 `CUTER_TEST_POWER_SUSPEND_AFTER_MS`，release忽略；
  `CUTER_POWER_RESTARTED` 已在 main 中实际读取，不再死变量。
- **N-04**：`tools/ci/check.ps1` 第1步增加 `cargo fmt --all --check`；重写 `docs/MAINTAINER.md` 中与 CI 相反的“不要跑 fmt”段，
  更新测试数505、证据口径0.1.99；README Rust版本1.88→1.95；CODE-STANDARDS-COMPLIANCE 的 RE-006/RE-009/MSRV/焦点重试矛盾同步纠正。
- **N-09**：`tools/docs/check_refs.py` 的 `repo_paths` 改用 `os.walk` 在进入 target/.git/dist 前剪枝；本机耗时由 >120秒降至 **1.52秒**，
  通过（25 个 Markdown 文件，HANDOFF 122 节）。
- **仍未完成/不在本批**：N-05/N-12/A-10 原生贴图与遮罩重写、按需egui进程、N-13内存基线、N-14多用户数据契约、G-01..G-12新增功能、
  F-01..F-11旧待办等；`docs/IMPROVEMENT-REVIEW.md` 会逐项标注已完成版本与残留，不要把本批当成全部处理完。
- 验证：**505 passed / 0 failed / 11 ignored**；clippy -D warnings、fmt通过；release/资产见 BUG-AUDIT 4.32。

## 0.1.99 · 2026-01-02

### 快捷键设置改为键盘监听录制；说明 Alt 组合键无法捕获被 Alt 关闭的悬浮提示

- **快捷键录入**：旧版设置→快捷键每行是 `TextEdit` 手打“Alt+C”等字符串；0.1.99 改为点击绑定按钮后直接监听键盘事件：
  - 录制开始先 `Hotkeys::suspend()` 暂时注销全局热键，避免按当前绑定（例如 Alt+C）时直接触发截图；
  - 支持字母/数字/F1–F24/方向键/常用符号/`PrintScreen`（egui 无 PrintScreen Key，用 Win32 `GetAsyncKeyState(VK_SNAPSHOT)` 50ms轮询兜底）；
  - 裸字母/数字/符号要求加修饰键；单键只接受 F1–F24/PrintScreen（避免全局吞普通输入）；
  - Esc 取消并恢复原热键；Backspace 清除绑定；窗口失焦或切到其它设置页自动取消并恢复热键；
  - 录制成功立即写回配置、重新注册并持久化；按钮显示当前绑定/未绑定/请按下组合键…；删除旧的手动输入框。
- **Alt 与悬浮提示**：用户截图中的 Snipaste 悬浮 tooltip 会在 Alt 按下的瞬间被目标程序关闭；Windows 全局热键
  （`RegisterHotKey`/global-hotkey）只能在按键后投递 WM_HOTKEY，此时画面已经变了，所以 Alt+C 不可能再截到原提示；
  Snipaste 默认是 F1 单键，不会让悬浮提示失焦。0.1.99 在快捷键页明确提示：“要截会因按下 Alt 而消失的悬浮提示，请把截图热键改为 F1/F2 等单键”；
  现在可直接录制 F1。**没有**声称能恢复已被 Alt 关闭的窗口，也未修改用户当前Alt+C绑定。
- 验证：505 passed / 0 failed / 11 ignored；clippy -D warnings、fmt通过；i18n keys495/entries512/MISSING0；便携自检PASS；
  本机升级 D:\Program Files\Cuter 0.1.99（pid27524，历史30张保留）。键盘录制 UI 未做真实桌面点击自动化验证。

## 0.1.98 · 2026-12-29

### 参考 sniplite 的事件驱动待命：纯托盘空闲不再定时重绘/占 GPU；电源守护收紧内存

- **对比 sniplite 源码**：`win_main.c` 只为具体任务创建/销毁 timers（热键焦点、贴图排序、短时更新检查等），纯托盘驻留没有周期性
  GL 重绘；截图编辑器/贴图用原生 Win32 窗口、按需 WM_PAINT/定时器（仅滚动/直播进行时），空闲时不提交 GPU。Cuter 的 eframe heartbeat
  则无论有无任务都排队：busy 时120ms、空闲1s→2s→4s封顶，所以任务管理器CPU/GPU每1–2秒出现0.1%抖动。
- **0.1.98修复** `logic_request_next_frame`：`is_logic_busy()` 为 true 才排120ms心跳；纯托盘待命**完全不排帧**，只靠
  托盘/热键/单实例的 `UiWake::wake`（request_repaint + PostMessage WM_PAINT）事件唤醒。唯一例外：首次闲置满30秒排一次性的工作集收紧帧；
  `ws_trimmed=true` 后不再排任何定时帧。保留调试日志“纯托盘待命帧（无定时心跳）”便于验证。
- **电源守护优化**：helper 注册后调用 `trim_working_set` 把工作集收紧（实测 WS≈0.89MB，私有约1.68MB），SetPriorityClass BELOW_NORMAL；
  父退出轮询500ms→2000ms减少唤醒。主进程保留0.1.97的休眠前退出/唤醒重建。
- **实测**（debug+release）：
  - 待命日志：trim后只剩一行待命帧，之后不再出现任何 update 帧；热键 Alt+C 在trim后仍成功弹出遮罩，Esc取消正常。
  - GPU计数器 `\GPU Engine(*)\Utilization Percentage` 对主进程+helper连续8秒采样：**全部0.00**，非零采样数0。
  - 本机 release 升级0.1.98后：主进程 WS≈4.4–4.6MB、helper WS≈0.89MB（升级前主进程任务管理器约11.7MB+helper0.9MB；收紧前主进程59MB→收紧后约4.4MB）。
    未达 Snipaste 2.6MB：eframe/egui+静态CRT的常驻代码/堆基线高于原生 Win32 C++，且仍有约1MB独立电源守护；如实说明，不冒充持平。
  - 限制：贴图/OCR/历史/滚动面板打开时 `is_logic_busy` 仍走120ms活动心跳（延迟视口要持续声明），不是空闲托盘场景；要做到带贴图也零GPU需把渲染改成 sniplite 式原生分层窗口，是更大架构改造。
- 验证：**505 passed / 0 failed / 11 ignored**；clippy -D warnings、fmt通过；便携自检PASS；release exe11,320,832；zip5,070,825；setup5,796,895。

## 0.1.97 · 2026-12-29

### 针对“长时间未动自动休眠→唤醒报错”的根因处理：休眠前退出旧 GL 进程，唤醒后重建

- **用户新触发条件 + 0.1.96 日志证据**：用户截图仍为同一个 eframe/glow `glow_integration.rs:1037 make_current(...).unwrap()`；
  安装目录日志显示 2026-12-28T17:53:46Z（本地12-29 01:53）pid31336 已 panic，但 0.1.96 的 panic 对话框阻塞到本地11:15用户点确定后
  才执行自动重启（03:15:08Z 记录“准备自动重启”、新pid31768）。也就是说0.1.96只是把“硬崩无托盘”变为“点掉错误后恢复”，
  并没有阻止休眠唤醒触发 WGL 失败，用户仍会看到错误框。查 eframe 最新0.38.1 的 `change_gl_context` 仍对 make_current unwrap，升级框架不能解决。
- **0.1.97 电源守护方案**（`crates/cuter-app/src/power.rs`，windows feature `Win32_System_Power`）：
  - GUI单实例启动时预先拉起轻量 `cuter.exe --power-helper`（不走 eframe/GL，不建窗口，只注册电源通知并监视父进程）；
  - 主进程 power-guard线程用 `PowerRegisterSuspendResumeNotification(DEVICE_NOTIFY_CALLBACK)` 接收电源事件；
    收到 `PBT_APMSUSPEND`（4）后记录日志并**立即退出旧 OpenGL 进程**，不让失效的 WGL 上下文在休眠唤醒后继续 make_current；
  - 守护进程收到休眠后保留；收到 `PBT_APMRESUMEAUTOMATIC`/`PBT_APMRESUMESUSPEND` 后,等待旧父进程退出最多2秒，再启动全新的 `--tray` 实例；
    新实例启动自己的守护进程。旧实例正常退出时守护进程会在500ms轮询中发现父句柄有信号并自行退出，不留孤儿进程。
  - 0.1.96 的 panic=unwind 捕获+点击后自动重启仍保留，作为非休眠因素导致 WGL 失败时的二级兜底（其他故障仍可能先提示后恢复）。
- **实测**：
  - 生命周期实测：debug实例 `--tray` 启动后确认父pid21008与子 `--power-helper` pid10280；强制结束父进程2秒后 `cuter_remaining=0`（守护自动退出）。
  - 模拟休眠唤醒（隐藏环境 `CUTER_TEST_POWER_SUSPEND_AFTER_MS=1500` 仅测试用）：旧pid29072在电源事件后退出，守护pid32932拉起新pid29764，
    新实例重新启动守护pid29312并注册7个热键，全程无 panic/ERROR；测试实例已清理。真实物理休眠未主动触发（避免中断桌面），需用户下一轮实际休眠唤醒确认。
  - 本机已升级D:\Program Files\Cuter为0.1.97，pid13084 + 子守护pid30644运行中；日志确认“电源守护进程就绪”“已注册热键7个/tray mint”；
    热键探测err1409；历史28张原图、配置、日志、Screenshots仍全在安装目录。
- 验证：**505 passed / 0 failed / 11 ignored**（app97、core218、UI183、集成7、doctest1）；clippy -D warnings、fmt通过；便携自检PASS；
  release/zip/setup 见 BUG-AUDIT 4.30。

## 0.1.96 · 2026-12-26

### GL 上下文失败不再 0xc0000409 硬崩：panic=unwind + 捕获后自动重启托盘

- 本地0.1.95在16:56:38发生 eframe/glow `glow_integration.rs:1037` 的 `make_current(...).unwrap()` panic（WGL错误码0 "操作成功完成"），
  因为 release `panic="abort"` 触发 `0xc0000409` BEX64（事件日志pid920），托盘与热键随进程消失。这是 eframe WGL 切换上下文的底层故障，
  不能靠业务代码让 `wglMakeCurrent` 永不失败；本轮改为把故障从“直接硬崩”变成“有日志、可恢复”。
- release / release-small 改 `panic="unwind"`；panic hook 记录 `PANIC_OCCURRED`；main 用 `catch_unwind` 包住 dispatch。
  winit 会把事件回调 panic 重新抛给 main，被捕获后记录“界面线程因内部错误退出；准备自动重启托盘进程”，自动spawn
  `cuter.exe --tray`（带 `CUTER_PANIC_RESTARTED=1` 防止循环），旧 process 退出时单实例守卫已释放。
- 说明：仍会先弹出 panic 提示框并写 ERROR 日志；用户点掉后自动回到托盘，Alt+C 重新可用。没有声称消除 eframe/WGL 底层错误。

### 安装版数据统一到安装目录；升级迁移；卸载清干净

- 安装版负载新增 `cuter.portable` 与 `cuter.installed` 标记（`INSTALLED_MARKER`）。`portable_root` 识别二者，
  因此安装版（包括装到 D:\Program Files\Cuter）配置=安装目录\config.toml、日志=安装目录\logs、历史=安装目录\data\history、
  默认截图=安装目录\Screenshots。只有 `cuter.installed` 存在才迁移旧数据，手动便携 zip 不受影响。
- 启动最早期（init_logging之前）调用 `migrate_legacy_install_data`：将旧 `%APPDATA%\Cuter\config.toml+logs`、
  `%LOCALAPPDATA%\Cuter\history`、`%USERPROFILE%\Pictures\Cuter` 迁入安装目录；不覆盖已存在目标，失败保留旧文件不阻塞。
  新增迁移单测（配置/日志/历史/截图、源目录清空、重复迁移不覆盖）。
- Inno：payload写入两标记并[Files]安装；[Dirs] `{app}` users-modify（管理员安装允许普通用户写数据）；
  [UninstallDelete] 清理 config.toml/备份/两标记/logs/data/Screenshots 与空安装目录；确认文案与 README 改为“卸载删除安装目录里的数据”。
- 本机实测升级：已备份旧数据到 `%TEMP%\Cuter-legacy-data-backup-20261226-221349`；升级安装到 D:\Program Files\Cuter，
  手工恢复备份后统一目录含15张历史原图+缩略图、config、日志、Screenshots；启动0.1.96 pid19124，7热键/tray/日志全部落到安装目录；
  旧 `%APPDATA%\Cuter`、`%LOCALAPPDATA%\Cuter\history`、`%Pictures%\Cuter` 已不存在。
  临时目录 scratch 实装后用真实unins000.exe /VERYSILENT卸载：exit0，目录完全删除（markers/config/logs/data/Screenshots全部清理）。
- 验证：**505 passed / 0 failed / 11 ignored**（app97、core218、UI183、集成7、doctest1）；clippy -D warnings通过；
  dumpbin无VCRUNTIME/MSVCP/UCRT动态依赖；便携自检PASS。release exe 11,287,040；zip 5,061,671；setup 5,790,972（SHA见BUG-AUDIT 4.29）。
  panic自动重启路径未在真实WGL故障上复现，仅由winit panic传播/catch编译与代码路径保证；如实记录。

## 0.1.95 · 2026-12-24

### 修复发布 exe 依赖 VC++ 运行库：静态链接 MSVC CRT，干净 Windows 无需 Rust/VS/SDK

- **问题**：用户在没装 MSVC/Windows SDK 的机器上安装旧包后 Cuter 不能运行。`dumpbin /dependents` 证实旧 release
  导入了 `VCRUNTIME140.dll`、`api-ms-win-crt-*.dll` 等动态 CRT 运行库——它们不是发布 exe 自带文件，干净 Windows 未装
  VC++ Redistributable 时可能缺失；MSVC/SDK 只应是构建机工具，不应成为用户运行前提。
- **修复**：新增 `.cargo/config.toml`，对 `x86_64-pc-windows-msvc` 设置 `rustflags = ["-C", "target-feature=+crt-static"]`；
  重新 release 构建 0.1.95。`dumpbin /dependents target\release\cuter.exe` 确认只剩 Windows 系统 DLL（kernel32/user32/shell32/
  ole32/oleaut32/combase/gdi32/ntdll/dwmapi/dxgi/d3d11/opengl32/winhttp/ws2_32/imm32 等），**不再导入 VCRUNTIME140/MSVCP140/ucrt**. 
  最终用户无需安装 Rust、MSVC/Visual Studio、Windows SDK 或 VC++ Redistributable；便携 zip 与安装包均只带静态 CRT 的 cuter.exe。
- **打包门禁**：`portable_zip.ps1` 与 `build_installer.ps1` 在打包前扫描 exe，若仍出现 VCRUNTIME140*.dll/MSVCP140.dll/
  ucrtbase.dll/api-ms-win-crt- 动态运行库名就报错拒绝出包，防止以后误发依赖构建环境的产物。README.build 与包内 README 说明构建要求 vs 运行要求。
- 产物：release exe 9,327,616 字节（静态 CRT 后增大）；zip 4,523,154；setup 5,463,900（SHA 见 BUG-AUDIT 4.28）；
  便携自检 PASS + per-user log untouched。
- 验证：静态 CRT 下 **504 passed / 0 failed / 11 ignored**，clippy -D warnings通过；便携包自检 PASS、动态CRT导入门禁通过。
  本机仍装有构建工具，无法在此模拟完全无运行库的 Windows；静态依赖检查由 dumpbin 实测。

## 0.1.94 · 2026-12-24

### 长文本双气泡：egui truncate 自动 tooltip + 手写 on_hover_text 叠加；鼠标直接重选清理旧标注

- **长文本两个气泡、短文本一个**：
  - 0.1.93 对截断 Label 调用 `.truncate()`，egui 的 `show_tooltip_when_elided` 默认为 true，截断时自动加全文 tooltip；
      我们又额外 `.on_hover_text(text)`，于是长文本（被省略号截断）弹两个相同气泡；短文本未被截断，自动 tooltip 不触发，只剩手写那个。
  - 修复：删除手写 `.on_hover_text(text)`，只保留 egui `Label::truncate()` 的自动省略全文 tooltip，长/短文本都最多一个气泡。
- **鼠标直接重新选区仍残留标注（0.1.93 只覆盖了 reset_selection 路径）**：
  - 鼠标用 Select 工具在旧选区内部直接拖出新框走的是 `Overlay::drag_create`，它只覆盖 `self.selection`，没有调用 reset_selection；
      所以 0.1.93 的右键/第一次Esc清理没有覆盖该路径，旧标注和马赛克仍留在 Document。
  - 修复：`drag_create` 在确认替换旧选区时（已超过点击容差、即将写入新 selection），若原来有选区则调用 `doc.clear_annotations()`；
      按住未超过点击容差仍是双击确认流程，不提前清理；控制点缩放 `drag_resize` 与 Ctrl 移动 `drag_move` 保留标注。
  - 新增回归 `mouse_reselecting_region_discards_previous_annotations_and_mosaic`：旧选区上做马赛克+文字→切 Select→真实按下/移动/松开拖新框，
    断言未超过容差时旧标注还在，拖出新选区后 selection 为新矩形、annotations空、undo/redo空。
- 验证：**504 passed / 0 failed / 11 ignored**（app97、core217、UI183、集成7、doctest1）；clippy -D warnings、fmt --check；
  i18n 491/508/0。release/zip/setup 见 BUG-AUDIT 4.27。

## 0.1.93 · 2026-12-24

### OCR 结果窗口 UI 重做；修复右键取消选区后标注/马赛克残留

- **OCR UI**：
  - `declare_ocr_viewport` 的 CentralPanel 增加 18/16 内边距，内容不再贴住窗口边缘与系统标题栏；
  - 去掉内容区与系统标题栏重复的大字「识别结果」，标题栏改为语言/行数/耗时胶囊 + 右侧状态与视图切换；
  - 左/右栏比例 46:54→42:58，给文字列留更多空间；
  - 逐行文本改为右对齐「复制」按钮 + 受约束左对齐文本，单行截断，悬停显示全文；修复长文本把复制按钮挤出窗口；
  - 底部快捷键提示从大块灰色气泡改为两行轻量 dim 文本；删除死翻译「识别结果」。
- **右键取消选区后标注残留（确认是 bug）**：
  - 根因：`Overlay::reset_selection` 只清 `selection/pending_annotation/pending_effect/text_input`，未清 `Document` 的 annotations/base像素与 undo/redo；
    右键（及第一次 Esc）取消选区后旧文字、马赛克仍在全屏文档中，新框选会带着上一轮残留继续编辑。
  - 修复：`reset_selection` 同步 `self.doc.clear_annotations()`（含恢复 pristine 底图、清空 undo/redo）；右键/第一次Esc/恢复上次区域统一语义：
    取消或切换选区 = 丢弃当前这一轮全部标注与像素效果，重新框选从干净底图开始。确认框/复制等正常结果路径不受影响（不调用 reset_selection）。
  - 回归 `right_click_canceling_selection_discards_annotations_and_mosaic`：先马赛克+文字标注，再真实右键；断言 selection=None、annotations 为空、undo/redo 均清空。
- 验证：**503 passed / 0 failed / 11 ignored**（app97、core217、UI182、集成7、doctest1）；clippy -D warnings、fmt --check；
  i18n keys491/entries508/MISSING0。release/zip/setup 见 BUG-AUDIT 4.26。

## 0.1.92 · 2026-12-24

### 贴图右键改为 sniplite 同款原生 TrackPopupMenu（独立系统弹窗，永不改贴图窗口）

- **用户复查0.1.91**：小贴图307×221·113%右键后窗口仍被撑大——0.1.91只是把菜单缩到305点，只要图片窗口比菜单矮就仍会撑窗；
  根因不是菜单高度，而是**把菜单画在贴图窗口内部**这一设计本身错误。
- **按 sniplite `pin_menu` 方案重做**：
  - Windows 右键不再设置 `menu_open`/不调用 `grow_for_menu`/不发送 `MenuResize`/不移动缩放贴图；
  - 返回 `PinAction::ShowMenu`，宿主调用 `desktop::show_pin_menu`，用 `CreatePopupMenu`/`AppendMenuW`/
    `TrackPopupMenu(TPM_RETURNCMD|TPM_NONOTIFY|TPM_RIGHTBUTTON)` 弹独立系统菜单；
  - 菜单：复制原始/当前显示大小图像、保存为…、识别文字；「图像处理」子菜单（左右旋转/水平/垂直翻转）；
    「不透明度」子菜单（100/90/75/50/25/10% 预设，勾选当前值）；鼠标穿透/始终置顶/显示1像素描边勾选项；尺寸缩放信息；关闭贴图。
  - `PinViewportContext` 直接执行原生菜单命令（复制/OCR/保存/变换/不透明度/开关），偏好仍进入 `PinPrefPatch` 落盘；
  - 原生菜单不可用（非 Windows/API失败）才退回旧 egui 菜单 fallback；取消与不可用通过 `Option<Option<Command>>` 区分。
  - 旧 egui 菜单代码保留为 fallback/测试覆盖，不再位于 Windows 正常右键路径。
- **真实 release 0.1.92 实测**：隔离便携实例307×221贴图，真实鼠标右键窗口中心：
  `before=(1408,859,1715,1080) size=307×221` → `after=(1408,859,1715,1080) size=307×221`，
  同时检测到系统菜单窗口 `#32768`（native_menu_windows=1）；窗口既不移动也不改变尺寸，菜单显示在独立系统弹窗中。
  （更早810×393实测也保持810×393；截图曾在 temp 验证原生菜单覆盖在原窗上。）
- 保留：0.1.90 根 GL `.with_transparent(true)` 透明（10%实拍透桌面）；0.1.91 shadow/border 默认关闭与旧配置 rev2 迁移，
  窗口严格等于图片大小；圆角、历史/圆角颜色等改动。
- 验证：**502 passed / 0 failed / 11 ignored**；clippy -D warnings、fmt --check；i18n keys492/entries509。release/zip/setup 见 BUG-AUDIT 4.25。

## 0.1.91 · 2026-12-24

### 贴图画布/阴影默认移除；右键菜单缩到305点并以真实窗口实测不再扩大

- **画布/边框仍在的真正原因**：旧默认 `PinConfig.shadow=true` 让窗口四周多出 7 点投影留白并画阴影；
  即使 border=false、alpha 正确，这圈留白+阴影在浅色桌面就是用户看到的“画布/边框”。
  0.1.91 `shadow` 默认改为 **false**；迁移标记 rev<2 时把旧配置的 `border` 与 `shadow` 一次性都关掉
  （之前只关 border，shadow 仍为 true，所以用户旧配置仍带阴影留白）。关闭后窗口尺寸 **严格等于图片显示尺寸**，无 margin、无投影、无边框，仅保留可选圆角。
- **右键仍扩大化的真正数学原因**：0.1.90 根菜单高 350 点；用户贴图 810×393 在 125% 下窗口约 659×326 点，
  350 > 326 仍走撑窗。0.1.91 将主菜单行高 24、分隔 4、内边距 4、总高 **305 点**；主菜单 11 行（含信息行）实际约 290 点。
  810×393 图片的窗口 326 点现在能完整容纳菜单，不再触发 `MenuResize`、不挪窗、不改尺寸；着色块/图像/菜单位于同一窗口内。
- **真实桌面实测（不是只跑单测）**：隔离 debug 便携实例，剪贴板放入 810×393 测试图，`--pin` 后用真实鼠标 `RightClick` 点击窗口中心，
  `GetWindowRect` 前后完全一致：
  `before=(1110,687,1920,1080) size=810x393` → `after=(1110,687,1920,1080) size=810x393`。
  实拍截图确认贴图没有阴影留白/边框，右键菜单完整显示在原窗口内。截图保存在 `%TEMP%\cuter-pin-rightclick\after-menu.png`（未纳入仓库）。
- **保留**：根 `.with_transparent(true)`（GL 日志 transparency:true；10% opacity 实拍透出桌面）、菜单两页（「图像处理…」→旋转/翻转页+返回）、
  `PinAction::MenuResize` 点单位兜底（仅高度<305点的贴图才撑窗一次）、历史18/16内边距与去重标题、圆角色块。
- 验证：502 passed / 0 failed / 11 ignored；clippy -D warnings、fmt --check；i18n keys492 / entries509。release/zip/setup 见 BUG-AUDIT 4.24。

## 0.1.90 · 2026-12-24

### 按 sniplite 源码结论修正贴图透明度根因；菜单分页不再撑大贴图

- **阅读 sniplite 源码结论**（`src/platform/windows/win_io.c`）：
  - sniplite 贴图是 `WS_EX_LAYERED` + `UpdateLayeredWindow` 的 per-pixel alpha 窗口，`BLENDFUNCTION` 同时带
    `SourceConstantAlpha = opacity` 与 `AC_SRC_ALPHA`；
  - 阴影是四个独立的 `WS_EX_TRANSPARENT | WS_EX_LAYERED` halo 子窗口，只画在四条外沿，且 alpha 随 opacity 变化；
  - 右键菜单是系统 `TrackPopupMenu`，从不移动/缩放贴图窗口。
- **Cuter 透明度真正根因**：eframe/glow 的 GL 配置只按 ROOT viewport 的 `transparent` 申请 alpha
  （`egui glow_integration.rs: with_transparency(native_options.viewport.transparent)`）。Cuter 根窗口没开 transparent，
  所以实际日志是 `ConfigTemplate ... transparency: false`；子视口即使 `with_transparent(true)` 也拿不到真实 alpha，
  清屏/阴影/图片永远被当作不透明画布合成。0.1.88/0.1.89 在子视口和 clear_color 上修都绕不开这一层。
- **修复**：main.rs 根 viewport 加 `.with_transparent(true)`。设置/遮罩/托盘根界面仍自绘完整背景；
  实测 release 0.1.90 日志 `ConfigTemplate ... transparency: true`；隔离便携实例 10% opacity 截图确认图片/红块很淡、可透出桌面，
  阴影 alpha 也随 opacity 变淡；旧配置描边一次性迁移 + 右键描边开关保留。
- **右键仍撑大/抖动**：用户实测的贴图是 `668×415 · 106%`，窗口高度约 363 点，而0.1.89 单列菜单高 437 点，
  所以每次右键仍会走撑窗/挪窗路径（不是“能装下”的情况）。改为**两页菜单**：
  - 主菜单把旋转/翻转四项收进「图像处理…」入口，主菜单 11 行，MENU_HEIGHT 437→350、行高28/分隔6；
  - 点「图像处理…」在同一窗口内切到第二页（旋转/翻转 + 返回），不关闭菜单、不改窗口尺寸；
  - 对 `668×415·106%` 这类常见贴图，当前窗口高度≥350 即完全原地显示，不移动不缩放；仍小于菜单的贴图才按点单位撑窗一次。
  - 原有 0.1.89 的 `MenuResize` 点单位、关闭恢复位置修正与新增回归测试保留。
- **历史与颜色**（0.1.89 已改，本轮复核保留）：历史 18/16 内边距、去掉重复大标题、行卡片描边；标注颜色自绘圆角按钮。
- 验证：**502 passed / 0 failed / 11 ignored**；clippy -D warnings、fmt --check；i18n keys492 / entries509 / MISSING0。
  0.1.90 release exe 9,137,152；zip 4,422,542；setup 5,385,500（SHA 见 BUG-AUDIT 4.23）。
  **右键稳定性与最终观感仍请用户实机确认。**

## 0.1.89 · 2026-12-24

### 贴图透明/阴影/右键抖动与历史间距/颜色控件圆角二轮修复

- **贴图透明度仍有底色（关键根因）**：`paint_shadow` 旧实现把 9 层投影画在整块图片下方；图片不透明时被盖住，
  opacity 降到 10% 时整块阴影从下面透出来，看起来像「透明度无效、有灰色底」。现改为单次模糊矩形 + 四块只覆盖
  **内容矩形外侧**的 clip，中心永远不落阴影像素；投影 alpha 同时乘贴图 opacity（10% 时投影也只有 10%）。
- **贴图边框仍在**：
  - 旧配置 `border = true` 会继续显示，导致 0.1.88 看起来没改动；新增 `PinConfig.border_style_rev` 迁移标记，
    首次读取没有该标记的旧配置时把描边关闭一次，之后可在设置或右键菜单重新开启。
  - develop 之前已有 `a49dfa0` 的右键描边开关，本次一并进入发布版。
- **右键抖动/有时点不出菜单**：
  - 根因：菜单撑窗目标尺寸在 `Pin::grow_for_menu` 中是 egui 点，却被 `PinAction::Resize` 当成图片像素，
    宿主 `action_resize` 又除以 `ui_scale`，125% 缩放下目标窗口偏小，菜单被裁、窗口被错误尺寸/位置拉扯；
    且原逻辑即使当前窗口已经装得下整张菜单，也会走撑窗/挪窗路径。
  - 修复：新增 `PinAction::MenuResize { size: Vec2 }` 与宿主 `action_menu_resize`，点单位直接写入 `GeometryFix`；
    `grow_for_menu` 在当前窗口 ≥ 菜单宽高时直接夹在窗口内绘制，不移动/缩放贴图；只有确实装不下才撑窗。
    菜单行高 32→28、分隔 9→6、总高 437，更多贴图可直接容纳；新增不移动回归测试。
- **截图历史 UI 再调整**：
  - `CentralPanel` 加 18/16 内边距，内容不再贴住窗口边缘和标题栏；去掉内容区重复的大字「截图历史」
    （系统标题栏已有 Cuter 截图历史），只留张数/容量胶囊 + 说明/状态行 + 右侧动作；
  - 行卡片加 1px 中性描边（上下内边距 9 + 2px 描边仍固定 64 行高），提升卡片层次；
  - 保留同步删除、UiWake 即时唤醒、清空二次确认。
- **设置 → 标注 → 颜色**：替换 egui 默认方形色块按钮为自绘圆角按钮（52×28 外框圆角 8，内色块圆角 5），
  点击仍弹出原生颜色选择器；与整体圆角风格统一。
- 验证：**502 passed / 0 failed / 11 ignored**（app97、core217、UI181、集成7、doctest1）；clippy -D warnings、
  fmt --check 通过；i18n keys490 / entries507 / MISSING0。**仍待用户实机确认**透明/透明底色、右键是否还抖动、历史观感与颜色圆角。
- release/zip/setup 见 BUG-AUDIT 4.22。

## 0.1.88 · 2026-12-24

### 截图历史重做、禁止全屏、贴图真实透明/去画布边框、右键图像处理

- **截图历史 UI 重做 + 删除零延迟**：
  - 标题不再用大面积强调色，改为 18pt 深色标题 + 张数/占用胶囊；说明/操作状态整合到副标题一行，去掉顶部拥挤的“关闭”按钮；
    窗口默认 760×580、最小 600×360；缩略图最大宽度 160→104，行内按钮间距收紧；复制按钮由每行亮绿实底改为浅强调底，
    悬停才实底；删除/清空仍可一键访问并保留清空二次确认。
  - 根因：删除/清空只是把 action 从 deferred 历史视口塞回根队列；根窗口 120ms 心跳 + 历史子视口独立重绘导致点击后延迟。
    现在 `HistoryPanel::delete_now/clear_now` 在点击当帧直接对共享 `HistoryStore` 执行 remove/clear、立即失效纹理并 `request_repaint`;
    其他动作（复制/贴图/另存为/打开目录/关闭）通过 `UiWake` 立即叫醒根视口，不再等心跳。新增 `delete_now` 回归测试。
- **禁止全屏/最大化**：设置根窗口自定义标题栏只剩最小化/关闭，双击标题栏不再最大化；根 builder 关 maximize button，
  检测到最大化时立即 `Maximized(false)`。OCR/历史/滚动 builder 也关闭 maximize button，并在每帧强制还原最大化。
  遮罩/托盘借用根窗口的 root-host 路径保持不变。
- **贴图真实透明 / 去掉有色画布与明显边框**：
  - 根因：eframe `clear_color` 是全局的，只有 deferred 遮罩时返回透明；贴图虽 `with_transparent(true)`，清屏却是主题
    surface 不透明色。图片 opacity 只是盖在有色画布上，阴影/圆角外的留白露出主题底色，表现为“有色画布 + 明显边框”。
  - `CuterApp::clear_color` 现在在存在贴图视口时也返回全透明（设置/历史/OCR/滚动/托盘都自绘完整背景）。
  - 描边默认关闭（`PinConfig::default().border=false`）；开启时改用主题 outline 中性色、跟随圆角、并随 opacity 缩放，不再是亮绿色方框。
  - 原有配置若已显式 `border=true` 仍可在设置 → 贴图 →「显示 1 像素描边」关闭；默认新配置无边框。
- **贴图右键菜单增强**：
  - `Frame` 新增 `rotated_cw/rotated_ccw/flipped_horizontal/flipped_vertical`（单测覆盖空图/单像素/往返）；
  - `PinAction` 新增 `Transform(PinTransform)` 与 `CopyDisplayed`；右键菜单新增「复制原始大小图像」「复制当前显示大小图像」以及图像处理四项：
    向左旋转、向右旋转、水平翻转、垂直翻转；旋转后宽高互换时重新计算窗口/几何目标，保留菜单挪窗补偿。
  - 现有复制/保存/OCR/不透明度/鼠标穿透/始终置顶/关闭保留；复制当前大小图像使用最近邻重采样，不改变原图。
- 验证：全量 **501 passed / 0 failed / 11 ignored**（app 97、core 217、UI 180、集成 7）；clippy -D warnings、fmt --check 通过；
  i18n keys 489 / entries 506 / MISSING 0。详细规范复审与后续功能目标见 roadmap / CODE-STANDARDS-COMPLIANCE。
- 0.1.88 release/zip/setup 见 BUG-AUDIT 4.21。

## 0.1.87 · 2026-12-24

### 修复连续按 Alt+C 会重复启动多轮截图

- 根因：热键/托盘/按钮/第二实例等用户入口都直接调用 `begin_request`，request/pending 或 root-host/deferred
  遮罩已经活动时仍会覆盖请求、重新进入隐藏/捕获；热键队列里多次 Pressed 会被逐帧消费成多轮截图。
- 修复：新增 `CaptureMarkers { requested, overlay_open }` 与 `user_capture_busy()` / `begin_user_request()`；
  热键（Capture/CaptureMonitor/CaptureDesktop/Scroll）、托盘、设置页开始截图按钮/菜单、第二实例 IPC 等用户入口
  在已有等待/隐藏/捕获请求或遮罩时记录 debug 并忽略重复请求；遮罩内「重新截图」仍走原始 `begin_request` 以保留重截能力。
- 回归：新增 `repeated_user_capture_is_ignored_while_request_or_overlay_is_active`；全量 **490 passed / 0 failed / 11 ignored**。
- 说明：截图默认包含鼠标指针早已可配置：设置 → 截图 → 「包含鼠标指针」（`capture.include_cursor`，默认开）；关闭后
  不把光标位图合成进冻结帧。鼠标位置/屏幕内容冻结时刻本身仍是截图语义。
- clippy -D warnings、fmt --check 通过；0.1.87 release/zip/setup 见 BUG-AUDIT 4.20。

## 0.1.86 · 2026-12-24

### 修复截图“更多”设置弹层内鼠标仍显示截图十字线

- 用户反馈截图设置小弹窗（工具栏 More 弹层）内鼠标形状不对，截图显示十字准星。
- 根因：`Overlay::update_cursor_icon` 只用 `toolbar_rect(screen)` 排除工具条本体，未覆盖工具条上方/下方的
  Color/Width/More 弹层；指针落在选区内的弹层上时仍走 `ToolKind::Select => Crosshair`。
- 修复：`ToolbarState` 记录每帧 `show_popups` 返回的真实 `popup_rect`；overlay 光标逻辑对工具条本体或 popup
  区域统一设置 `CursorIcon::Default`。弹层包括取色、线宽/工具参数、More（设置）三个入口。
- 回归测试：新增 `hovering_the_more_popup_uses_arrow_not_crosshair`（真实跑 overlay.ui 生成弹层外框，再把光标放在
  popup.center() 断言 platform_output.cursor_icon == Default）。全量 **489 passed / 0 failed / 11 ignored**（UI 174）。
- 用户已实机确认 0.1.86 弹层内鼠标箭头正常，v0.1.86 正式发布。
- clippy -D warnings、fmt --check 通过；0.1.86 release/zip/setup 见 BUG-AUDIT 4.19。

## 0.1.85 · 2026-12-23

### 代码规范存量收口：全 workspace 非测试函数 ≤50 行、bool 位置参数清零、unsafe SAFETY 补齐

- **app.rs 收口**：剩余 31 个 >50 行函数 → 15 → **0**（仅两个测试函数 >50 豁免）；logic/ui/section_*/perform_capture/
  declare_overlay_viewport/apply_geometry_fix 等拆 helper；`ToggleState` 替换 28 个开关 bool 状态；`WindowChrome`/`NotificationSlot`
  消除最后 bool 适配器；生产 `let _ =` 仅余 2 处带注释的 write-back 适配（+1 测试）。
- **app 平台文件**：desktop/main/icon/single_instance 大函数拆分；`AutostartRequest`/`AutoScrollAxis`/`TrayNotifierState` 枚举化；
  `TrayNotifier` 的 registered bool 包成 `NotificationSlot`；`icon::render_for` 86→14；CLI 帮助/退出/实例初始化拆分；
  save_dialog 补 2 处 SAFETY；`cargo run -- --help` 验证正常。
- **core/UI**：核心 FFI 之外函数长度清零、bool 清零；UI 非测试 >50 行清零/无 bool 位置参数；`toolbar::menu_row_with_toggle`
  /`overlay::text_input_ui` 拆 helper、删除未用 `MovingEdges::left` 4-bool 构造器；`OcrPanel::new` 改 PlainTextMode、`OverlayInit`/
  `TextMark`/`PointerButtons`/`OverlayScrollMode` 等由 root 全量适配。
- **unsafe / env 审计**：生产 191 个 unsafe 站点缺 SAFETY 注释 **22 → 0**（update WinHTTP 10 处、dxgi 6、uia 3、desktop 2 回调、config 1）；
  9 处环境变量读取逐项审计登记 RE-009（启动/平台配置，无密钥）。
- **最终扫描**：非测试 >50 行 0（core 扫描器 FFI 声明/json 字符串误报除外）；bool 位置参数 core/UI/app 0；>4 参数仅剩 5 个外部
  WinHTTP `unsafe extern "system"` 声明（逐条 Rule-Exception）；核心数据/UI 仍保留公开 API 文档 deny。
验证：**488 passed / 0 failed / 11 ignored**；clippy -D warnings、fmt --check 通过；i18n 483/499/0；CI f81761f run
51360312199 五 job success；0.1.85 改动待新 CI run 验证。日志仍 `log`（RE-001）。

## 0.1.84 · 2026-12-23

### 托盘菜单重做为紧凑 root-host 菜单 + CI 门禁实测 + 规范存量大规模拆分

- **托盘菜单重做**：不再创建 deferred 子视口，也不再有品牌 header/分组小标题；宿主把已有根窗口
  DWM cloak 后临时借成 248×306 的紧凑菜单（旧约 300×436，面积约 -42%），保留全部 10 个动作与快捷键。
  Preparing→show→Cloaked→首帧 ui→Painted→uncloak+焦点确认→Revealed；Esc/失焦/点击动作关闭并恢复
  原设置窗口标题/几何/层级/原 WndProc；设置窗可见时恢复，托盘模式隐藏。根窗口 builder 最小尺寸放宽为
  240×300，设置页动态守住 560×416。删除旧 tray deferred 闭包/字段/helper/死翻译。
- **CI 真实运行修复**：push 触发加入 develop/main（保留 master）；MSRV 从错误的 1.88 改为依赖
  egui/eframe 0.36.2 要求的 **1.95**；cargo-deny 给三 crate 加 `publish=false` +
  `[licenses.private] ignore=true` 并补 0BSD/OFL-1.1/Ubuntu-font-1.0；ci.yml i18n step 先
  `extract_keys.py` 再 `en_table.py`，PYTHONUTF8=1，两个脚本 stdout 统一 UTF-8。
  CI run **51353070914**（commit 41e5cd7）五个 job 全部 success：fmt/msrv/audit/deny/windows。
- **规范存量拆分**（行为/布局/文案保持；完整 488 tests/clippy/fmt 绿）：
  - `cuter-core` 14 文件：非测试函数 >50 行清零；>4 参数仅剩 5 个外部 WinHTTP 原生 extern 声明
    （逐条 Rule-Exception）；bool 位置参数清零；生产 `let _ =` Result 丢弃清零；新增 `HistoryInsert`、
    `PlainTextMode`、`DibRequest`/`BitmapSelection` 等。core 212 passed/10 ignored + doctest 1 passed。
  - `cuter-ui` 全模块：toolbar::draw_icon 349行→按图标族拆9 helper（27 个图标分支逐 token 对比一致）；
    overlay::ui/paint/control_snap_rect、pin::ui/menu、scroll_panel/ocr_panel/history_panel/tray_panel/
    annotate/flatten 超长函数拆分；toolbar::show 改 `ToolbarInput`；Overlay::new 改 `OverlayInit`；
    polled pointer/scroll mode/Pin 开关/menu_style 复选框与 hover/bool 状态改枚举/具名结构。
  - `cuter-app`：app.rs 的 declare_viewports 471→24 行（拆 declare_overlay/pin/ocr/history/scroll 等）；
    新增 tray_menu_physical_bounds、announce_update_outcome；GeometryFixMode/ControlVisibility/
    UpdateCheckTrigger/DeferredWindows/PinOpenRequest 等替代 bool/多位置参数；修复 OcrPanel::new
    `PlainTextMode`、HistoryInsert、overlay 新 API 调用与 test 编译。
  - 仍剩存量（不谎称全清，后续继续）：app.rs 约 35 个 >50 行函数（logic/paint_control/new_with/
    declare_pin_viewports/section_* 等）、若干 settings/nav 参数与 `let _ =`；desktop/main/save_dialog 等
    文件的大函数与参数；部分绘图/配置数值字面量尚未全部常量化。
验证：**488 passed / 0 failed / 11 ignored**；clippy `-D warnings` 通过；fmt `--check` 通过；
i18n keys 483 / entries 499 / MISSING 0；debug `--tray-menu` 真实点击设置与 Esc 恢复设置均已实测。

## 0.1.83 · 2026-12-23

### 按 `docs/code-standards` 治理：格式基线、公共文档与门禁（无行为变更）

- **规则台账**：新增 `docs/CODE-STANDARDS-COMPLIANCE.md`，登记 RE-001..008（日志保留 `log` 例外、CLI stdout、
  一次性 fmt 基线、超大函数分批、依赖审计本地缺失、panic=abort、短命焦点线程例外、missing_docs 已关闭）。
- **root-host 新代码整改**：Win32 `bool` 位置参数改为 `WindowLayer`/`WindowVisibility`/`CloakState`；
  `RootOverlayPhase::Painted` 与 `RootSettingsReveal` 枚举替代散落 bool；Win32 返回值全部 checked+warn；
  `CUTER_OVERLAY_DEFERRED` 启动时读取一次；32ms/标题/env 名常量化。焦点 32ms 短命线程登记 RE-007。
- **rustfmt 基线**：新增 `rustfmt.toml`，执行 `cargo fmt --all`；格式检查现在零 diff。修复 i18n 源码扫描器
  对 rustfmt 换行的 `tr!(\n "…")` 误报（i18n 7 tests 通过）。
- **missing_docs 清零**：补全 `cuter-core` 158 条与 `cuter-ui` 113 条公共 API 文档；core/UI 启用并保留
  `#![deny(missing_docs)]`，app 启用 `#![warn(missing_docs)]`，workspace 零 missing_docs 告警。
- **CI/依赖门禁**：`.github/workflows/ci.yml` 增 `fmt`、`msrv`(1.88.0 check/test --locked)、`audit`、`deny`
  job；新增 `deny.toml`。本机无 GitHub runner/cargo-audit/cargo-deny，远程 job 首次运行需确认 action 与许可清单。
- **首批存量拆分**：`http_ocr::parse_paddle_response`（约75行）拆为 4 个 ≤50 行/≤4 参数纯 helper；
  解析顺序、错误文案、corners 兼容保持，相关测试通过。其余大函数登记基线继续分批。
验证：**488 passed / 0 failed / 11 ignored**；clippy `-D warnings` 通过；fmt 通过；台账仍 141 项。

## 0.1.82 · 2026-12-23

### root-host 字体竞态与自动吸附闪烁修复

用户 0.1.81 实机反馈：

- **工具条/More 菜单偶发全变「口」乱码（CUTER-043）**：`needs_font()` 只认 overlay_viewport，
  root-host 用 overlay_root 后不再是 Some；托盘启动未预载字体的第一次截图使用 egui 默认
  无中文字体。现在 needs_font 计入 overlay_root，且 `open_overlay` 在构造 Overlay 之前
  `ensure_font(ctx)`；debug 从托盘 `--capture` 实测先装载 Microsoft YaHei 再借根窗口。
- **自动窗口吸附不停闪烁（CUTER-044）**：异步 UIA 刷新 stale 时丢弃控制矩形退回窗口级，
  worker 返回后又升回控件级，指针不动也每 150ms 来回跳。现在原地指针沿用上一份控件矩形，
  同位置刷新偶发 None 也不降级；只有 moved>3px 才放弃旧矩形。新增单测覆盖。

验证：全量 **488 passed / 0 failed / 11 ignored**（app 96 + core 212 + ui 173 + ocr_windows 6 + doctest 1）；
clippy `-D warnings` 通过；台账 **141 项：131 已修复、10 待后续**（新增 CUTER-043/044）。

## 0.1.81 · 2026-12-23

### 阶段 2：全屏遮罩默认迁到预建根窗口呈现层（sniplite prime→reveal→focus）

- 默认不再为遮罩创建 eframe deferred child viewport。借用已有 GL 上下文的根窗口：
  保存设置物理几何 → DWM cloak → 改标题/物理满屏/topmost → 下一 pass show（避开同帧 Visible(false)）
  → 根 `ui` 直接跑 `Overlay::ui` → 首帧完成后 uncloak + 立即/32ms 焦点确认。
- 结束：cloak → 恢复设置标题/层级/几何/原始 WndProc → 设置页首帧 ui 完成后才 uncloak；
  托盘模式或重新截图则隐藏根窗口。`WM_NCHITTEST` 在遮罩期接管，避免屏幕上沿拖动变系统移窗。
- 保留 `CUTER_OVERLAY_DEFERRED=1` 回退到 0.1.80 deferred 路径用于对照/回滚。
- 实测 0.1.81 release 默认：`--capture` cloak→首帧→焦点 true→真实拖动→Esc 收尾隐藏；
  `--about` 设置可见→Alt+C→拖选→Enter 复制后设置窗口恢复可见/原几何；More→设置… 真实点击可进入设置。
- 验证：全量 **487 passed / 0 failed / 11 ignored**（app 96 + core 212 + ui 172 + ocr_windows 6 + doctest 1）；
  clippy `-D warnings` 通过；台账 **139 项：129 已修复、10 待后续**（新增 CUTER-042）。
  托盘菜单仍走 deferred，CUTER-039 仍待后续；Recapture/所有交付动作未完全自动化。

## 0.1.80 · 2026-12-23

### 按 sniplite 调研开始阶段 1：遮罩焦点立即 +32ms 确认

- 遮罩几何对齐后，除原有的 `ViewportCommand::Focus` 外，宿主直接对本进程的
  `Cuter 截图` 窗口调用 `SetForegroundWindow + SetFocus`；短命线程 32ms 后再确认一次
  （参考 sniplite `win_confirm_capture_focus` 的 timer 重试）。
- **不发任何 WM_PAINT/重绘请求**，不阻塞帧路径；不会重演 0.1.78 帧泵回归。
- 0.1.80 release 隔离 `--capture`（CUTER_LOG=debug）实测立即/重试均为 true，真实鼠标
  400,300→800,600 拖动正常；测试 484 passed / 11 ignored，clippy 通过。
- 已写 `docs/ARCHITECTURE-REVIEW.md` §5 列出后续完整迁移：把遮罩从 eframe deferred
  viewport 迁到预建/常驻原生窗口（prime→commit→reveal→focus）；本轮**未**假装完成该大重构。

台账 **138 项：128 已修复、10 待后续**（新增 CUTER-041）；CUTER-039 仍待后续。

## 0.1.79 · 2026-12-23

### 紧急回退：移除会饿死遮罩重绘的帧泵，修复 0.1.78 截图卡死

用户 0.1.78 反馈“这个版本开始截图会直接桌面卡死”。定位到 0.1.78 新增的 `RepaintPump`：
每 15ms 给根窗口 `PostMessage(WM_PAINT)` 的洪泛是低优先级消息，根窗口连续画帧，但被点名的
遮罩窗口在最初几帧后一直收不到重绘；画面虽然已经冻结显示，鼠标/键盘不再进入 UI。
`CUTER_LOG=trace` 可见 root pass 持续增长、overlay 的 `request_redraw` 数秒无对应重绘。

- **移除 `RepaintPump` / `overlay_pump` / `tray_menu_pump`** 及全部泵日志；恢复 egui 自己的重绘链。
- 保留 0.1.78 已证实的根因修复：异步 UIA worker（CORE-026）、按 `creation_ppp` 创建正确首帧几何
  （CUTER-037）、透明遮罩首帧（CUTER-038）、0.1.77 的全局指针/按键轮询。
- 回归实证（isolated 带 debug + 真实鼠标）：0.1.79 release `--capture` 与真实 Alt+C 热键路径下，
  控件探测约每 200ms 连续刷新，400,300→800,600 拖动立即出现 `遮罩按下`/`遮罩松开`；
  进程 Responding=true，窗口不再冻结。详见 `docs/BUG-AUDIT.md` CUTER-039/040、4.12。

验证：MSVC 全量 **484 passed / 0 failed / 11 ignored**；clippy `-D warnings` 通过；
台账 **137 项：127 已修复、10 待后续**（新增 CUTER-040；CUTER-039 回退为待后续）。

## 0.1.78 · 2026-12-22

### 继续查“卡两秒/仍闪”的架构根因

用户 0.1.77 反馈“截图和托盘就是会卡顿两秒左右才能正常操作；截图闪烁仍明显，比之前好一点”。0.1.78
不再只补输入事件，修到三处框架/线程层根因，并加一层主动帧泵：

* **CUTER-036 / CORE-026：控件级吸附的同步 UIA 移出 UI 线程。** 悬停时在 UI 线程同步调
  `IUIAutomation::ElementFromHandle / FindAll`，普通窗口约 10~30ms，Chromium/Electron 可达数百 ms~数秒；
  期间鼠标、全局轮询和重绘全部冻结。新增 `ControlWorker` 独立线程 + mpsc + 非阻塞缓存；结果未到时先用
  窗口级吸附兜底，下一帧再升级为控件级。新增“假 provider 睡 250ms，UI 轮询必须立即返回”的回归测试。
* **CUTER-037：遮罩首帧不再先被建成 1.25 倍。** `set_pixels_per_point(1.0)` 下一次 pass 才生效；
  原来同帧把物理 bounds 当逻辑点传给 eframe，125% 缩放下实际先创建 **2400×1350**，下一帧再 resize 成
  1920×1080。现在用创建时刻的 `creation_ppp` 换算 `ViewportBuilder` 的 position/inner_size；
  0.1.78 `--capture` 日志第一 pass 内尺寸已是 1920×1080。这同时修正首帧大选区/闪烁/几何跳变。
* **CUTER-038：透明遮罩窗口 + 遮罩期透明清屏。** overlay 加 `with_transparent(true)`；
  overlay 存在期间 `clear_color` 返回透明，窗口从创建到第一帧透出桌面而不再闪主题底色。
* **CUTER-039：交互视口宿主帧泵（⚠ 0.1.79 已回退：WM_PAINT 洪泛饿死遮罩重绘，可能桌面卡死）。**
  遮罩/托盘菜单打开期间独立线程每 15ms `request_repaint_of`
  该视口并 `wake.nudge()`，不再依赖 eframe 子视口自驱重绘/迟到鼠标事件；关闭即停，静置托盘不启动。
  0.1.77 的全局光标/按键轮询保留，作为输入层兜底。

验证：MSVC 全量 **484 passed / 0 failed / 11 ignored**（app 93 + core 212 + ui 172 + ocr_windows 6 + doctest 1）；
clippy `-D warnings` 通过；isolated `--capture` 首帧几何与显示冒烟通过，真实托盘右键 + 真实光标 hover
时序探测完成。台账累计 **136 项：127 已修复、9 待后续**（CORE-026 转已修复；新增 CUTER-036～039）。
详见 `docs/BUG-AUDIT.md` 4.11、`docs/HANDOFF.md` 第 102 节。

## 0.1.77 · 2026-12-22

### 截图输入/闪烁/光标与工具条体验修复

针对用户 0.1.76 实机截图反馈：

* **托盘 hover 真正不再依赖可见光标位图（CUTER-031）**：0.1.76 的轮询用了 `GetCursorInfo`，当
  `CURSOR_SHOWING` 为假或取不到位图时返回 None，又退回迟到 2–3 秒的 egui 事件。改为直接
  `GetCursorPos` 的 `pointer_position()`，托盘 hover/菜单定位/遮罩轮询都使用它。
* **启动截图立即拖动不再丢按下（CUTER-032）**：新遮罩窗口的鼠标事件可能迟到。宿主改为每帧用
  `GetCursorPos + GetAsyncKeyState` 轮询全局左/右键，`Overlay::set_polled_pointer` 注入；
  选区按下/拖动/释放及右击取消都由轮询边沿驱动，不再出现“无响应→巨块/异常范围”。
* **去掉工具条灰色“阴影”外框（CUTER-033）**：移除了工具条下比圆角条外扩 6px 的硬边毛玻璃矩形垫层。
* **选区内不再显示四向移动箭头（CUTER-034）**：`CursorIcon::Grab` 在 Windows 上映射为 `IDC_SIZEALL`；
  悬停改为普通箭头，只有真正拖动选区（Drag::Move）时才显示移动图标，控制点仍是缩放箭头。
* **消除开始截图先闪暗（CUTER-035）**：没有选区时背景保持原亮度；开始拖出选区后才压暗选区外并高亮选区内部，
  取消未选区操作时不再先暗后亮。

验证：MSVC 全量 **482 passed / 0 failed / 11 ignored**（app 92 + core 212 + ui 171 + ocr_windows 6 + doctest 1）；
clippy `-D warnings` 通过；新增全局按键轮询选区、选区内光标、无选区原亮度回归测试。
详见 `docs/BUG-AUDIT.md` 的 CUTER-031～035、4.10 节与 `docs/HANDOFF.md` 第 101 节。

## 0.1.76 · 2026-12-22

### 托盘菜单与截图 More 设置弹层体验修复/美化

* **托盘 hover 延迟真正修复（CUTER-027）**：0.1.75 仍依赖 egui 收到 PointerMoved；菜单打开期间改为
  16ms 自驱重绘，并有宿主每帧用系统 `GetCursorPos` 换算窗口内逻辑坐标覆盖 hover 命中，
  不再等系统鼠标移动事件进入 egui；点击仍走正常事件。
* **托盘菜单重设计**：300pt 紧凑面板、顶部图标与版本胶囊、截图/贴图/其他三组小标题、
  矢量图标 + 右对齐快捷键胶囊、圆角 8 的强调浅底 hover + 左侧细条、红色退出项与底部提示；
  深浅主题沿用同一套 `menu_style` 零件。
* **截图“更多”设置弹层整合美化**：264pt 宽、统一 30pt 行高与图标、快捷键键帽（Ctrl+S/Ctrl+C/Ctrl+T/
  Ctrl+O/Alt+S/Esc）、清晰分组；同时修复 `Area` 默认 400pt 高度把新菜单截断的问题（显式 default_height）。
* **窗口吸附行不再压字（CUTER-028）**：改为两行开关项，标题 + 第二行说明（按住 Alt 临时关闭/已关闭），
  右侧独立的 18pt 方形勾选框；新增形状测试断言文字与勾选框不相交。
* **贴图不透明度可读可调（CUTER-029）**：不再用几乎看不见的默认滑块，改为标题 + 百分比读数 +
  高对比已填充轨道与圆形手柄，整行点击/拖动，保持 10%–100% 约束。

验证：MSVC 全量 **479 passed / 0 failed / 11 ignored**（app 92 + core 212 + ui 168 + ocr_windows 6 + doctest 1）；
clippy `-D warnings` 通过；i18n keys 485 / entries 501。详见 `docs/BUG-AUDIT.md` 的 CUTER-027～030、4.9 节与
`docs/HANDOFF.md` 第 100 节。

## 0.1.75 · 2026-12-22

### 托盘菜单 hover 2–3 秒延迟的补充修复（CUTER-026）

用户反馈 0.1.74 的托盘 hover 仍要等两三秒。复查发现 0.1.74 的 `pointer.is_moving()` 在首次移入时
返回 false（egui velocity 至少需 3 帧位置历史），且根视口的活动帧不会连带重绘延迟子视口。

* 改用指针的 `time_since_last_movement() < 0.75s` 判定移动后的补帧窗口（第一帧 move 就成立）；
  指针稳定 0.75 秒后停止主动补帧，菜单常开时不会变成 60fps 空转。
* 根 `logic()` 在托盘菜单打开期间每帧显式 `request_repaint_of(tray_menu_viewport_id())`，
  不再假设根帧会带动子视口。
* 新增单测：复现单次 PointerMoved 后 velocity 仍为 0 但需要补帧；验证 hover 底色在第一帧 move
  的同一 egui pass 即绘出；现有 475 个默认测试通过（91 app + 212 core + 165 ui + 6 OCR + 1 doctest）。

详见 `docs/BUG-AUDIT.md` 的 CUTER-022/CUTER-026、4.8 节与 `docs/HANDOFF.md` 第 99 节。

## 0.1.74 · 2026-12-22

### 许可证变更

* **许可证改为 MITNC-1.0**：从 0.1.74 起，项目原创代码与文档由 GPL-3.0-or-later 改为
  MIT + NO CLAUDE License 1.0（`LicenseRef-MITNC-1.0`，源码可用、非 OSI 开源）；此前发布的
  版本仍按 GPL-3.0-or-later 授权。详见 [许可证迁移说明](docs/LICENSE-MIGRATION.md)。

### 用户 0.1.73 实机截图反馈专项修复

针对用户 0.1.73 实际使用反馈新增 CUTER-021～025 五项，全部修复：

* **“更多”菜单不再越撑越宽**：修正弹窗外框描边/内边距的宽度反馈环（实测宽度比设定多 2px、每帧累加）；
  三个工具条弹窗统一使用真实外框占用 18px，悬停多帧宽度保持稳定，不再撑满屏幕。
* **托盘菜单 hover 立即出现**：托盘菜单纳入根视口活动帧判定（此前漏掉，根视口退到 1–4 秒心跳），
  并在菜单视口指针移动时主动请求下一帧，预选底色不再“等一会才出来”。
* **设置页滚动不再穿模**：行内文字子 Ui 的裁切框改为与 ScrollArea 父裁切框求交；
  滚动内容只出现在滚动视口内，不再覆盖页面标题/副标题/窗口标题栏。
* **设置侧栏 hover 更明显**：新增 `Theme::nav_hover` 专项底色（浅色/深色都明显区别于侧栏底色），
  hover 文字提亮到主文字色；选中态仍保留强调条和强调色文字。
* **修复“设置窗可见时再截图卡死”**：截图结束原逻辑会立刻把之前可见的设置窗恢复显示，
  在遮罩仍活动时抢走焦点（0.1.72 修复引入的回归）；现在遮罩/重截进行中不恢复根窗口，
  收尾后统一走 `show_settings_window`（Visible + 取消最小化 + Focus），遮罩新窗口也显式要焦点。
  从遮罩点“设置…”同样走该入口，并等待真正销毁遮罩后再恢复。

验证：新增 6 个回归测试（工具栏多帧宽度、设置滚动文字裁切、侧栏 hover 对比度、根窗口恢复等待、
延迟窗口心跳、设置行矩形求交），MSVC 全量测试 **473 passed / 0 failed / 11 ignored**；
clippy `-D warnings` 通过。详见 `docs/BUG-AUDIT.md` 的 CUTER-021～025、4.7 节与 `docs/HANDOFF.md` 第 98 节。

## 0.1.73 · 2026-12-19

### 第三轮：收口并发、长图性能与窄屏/多屏交互

审计台账更新为 **117 项中 107 项已修复、10 项待后续、0 项部分修复**。

* **跨进程日志不再丢代**：同一日志目录用命名互斥体串行化滚动，每次写入在锁内重新打开当前
  `cuter.log`，其它进程轮转后旧句柄不会继续写进被改名的 `.1`；同时保留 2 MiB × 3 份与失败重试。
* **单实例连续同类型请求不会再被合并**：请求事件改为命名信号量计数，`--toggle-pins`/`--next-pin-group`
  连续快速调用会按次数逐个执行。
* **滚动截屏取消收口**：工作线程改用可唤醒的 `park_timeout`，取消/完成时置 stop 并 unpark + join；
  grab 后、push 前、发自动滚轮前都复检 stop，面板关闭后不再补帧或向目标窗口补滚一次。
* **长图/撤销性能与内存**：滚动拼接缓存上一帧签名，重复 push 不再重算；像素模糊/马赛克撤销增加
  256 MiB 字节预算（从最旧条目淘汰并保持 undo/redo 连续），避免 4K 全屏反复操作把内存推到 GB 级。
* **小屏/英文界面**：滚动面板顶栏用真实字体宽测量并在英文长状态时自动两行，按钮不再挤压标题；
  遮罩工具条在 500×360/480×320 走两行窄屏布局，完成/更多/撤销仍可达，More 弹窗按实测尺寸四边夹取。
* **精确副屏贴图菜单**：宿主把真实显示器物理矩形按当前视口 DPI 换算后传入 Pin，负坐标左副屏和
  右侧副屏的菜单定位不再依赖保守推断。

验证（MSVC 14.44 + Windows SDK 10.0.26100）：`cargo test --workspace` **467 passed / 0 failed / 11 ignored**
（core 212、ui 163、ocr_windows 6、doctest 1、app 85）；clippy `-D warnings` 通过；release 与安装介质已构建。
剩余 10 项主要受单屏/无旋转显示器环境或产品语义确认所限，详见 `docs/BUG-AUDIT.md`。

## 0.1.72 · 2026-12-19

### 第二轮：交互、持久化与远程/并发边界继续收紧

台账累计：117 项中 **99 项已修复、2 项部分修复、16 项待后续**（0.1.71 为 73/6/38）。

* **贴图与截图生命周期**：隐藏/切组/被截图隐藏后不再回到创建时的位置和大小；拖动结束后回写真实几何；
  截图时“隐藏本程序窗口”现在也覆盖 OCR、历史、滚动控制窗和托盘菜单，并等它们真正从屏幕消失后才抓图。
* **交互修复**：绿色“完成”按钮跟随 Enter 的默认动作（复制/保存/OCR/滚动），不再固定复制；
  完整取色器不再点一下就关闭；滑块/输入/下拉持焦点时不再被遮罩全局快捷键抢键；
  横向滚动截屏的进度与“到达上限”按宽度判断；更多菜单里的贴图不透明度对这次贴图生效；
  OCR 逐行模式 Ctrl+C 可复制当前行，切回全文不再残留行高亮；英文撤销/重做与线宽标题补齐。
* **历史/滚动/标注**：历史面板按可见行虚拟化、滚出视野释放缩略图；OCR 面板/文本预览更稳；
  滚动空白带检测不再漏掉稀疏小图标或把首列边框当纹理；换向步长支持 1.5×/2.5× 等合理倍数；
  滚动匹配扁平化签名并安全早停；标注栅格化统一为与 Frame 一致的直通 alpha 混合，半透明底色不再偏色。
* **数据安全与输入边界**：配置/历史损坏备份不再互相覆盖；原子写用唯一临时文件并在 Windows 并发替换冲突时
  有界重试；HTTP URL 支持 IPv6 字面量；光标裁剪不再篡改真实热点导致画偏。
* **启动与系统集成**：无 `--out` 的无界面截图并发运行不再同秒互相覆盖；控制台释放后 stdin/stdout/stderr
  都换成有效 NUL 句柄而不破坏重定向；单实例 waker 线程有了停止事件和 join，不再用已关闭句柄等待；
  设计文档、README 的版本/尺寸口径与当前实现对齐。

验证（MSVC 14.44 + Windows SDK 10.0.26100）：`cargo test --workspace` **448 passed / 0 failed / 11 ignored**
（core 209、ui 153、ocr_windows 6、doctest 1、app 79）；clippy `-D warnings` 通过；release 与两套安装介质已构建。

## 0.1.71 · 2026-12-19

### 全量缺陷审计与第一批修复

完整重读三 crate 源码和全部说明文档，建立 [缺陷审计台账](docs/BUG-AUDIT.md)：记录 117 项，
本轮修复 73 项、部分修复 6 项、余下 38 项明确列为后续（主要是需要真机的 DXGI/混合 DPI 和较大架构改造）。
用户能感知的变化：

* **远程输入更稳**：含中文的 HTTP 分块 OCR/更新响应不再 panic 或乱码；JSON 深度有上限；
  更新下载链接只接受 http/https，拒绝本地路径/UNC/危险协议；HTTP 总时限不再被慢滴续命，地址解析逐个尝试。
* **滚动截屏不再漏行**：反向滚动的固定页头不再被当作新内容重复插入；达到长度上限时不再跳行定格；
  横向换向投票改为检查真实重叠区。
* **框选/吸附正确性**：拉伸吸附只移动被拖的边；小选区控制点按最近距离命中；方向键微调保持尺寸；
  Select 模式下在旧选区内双击确认不会再先把选区打坏。
* **滚动面板**：空格键恢复为「暂停/继续」（之前是直接完成并关闭），新增暂停/继续按钮。
* **贴图**：右键菜单撑窗尺寸正确、关闭后恢复原位；Ctrl+滚轮调不透明度、中键恢复 100%、Ctrl+O 识别重新生效；
  拖动后再缩放不再回到创建位置；菜单在负坐标/右侧副屏不再 panic 或跳主屏；浅色/深色视觉基座不再取反。
* **OCR/历史**：OCR 标题栏 × 可关；重试后关闭不会被后台结果弹回；识别请求不丢；编辑时字母 l 不再被吞；
  小图预览与叠框对齐；历史坏索引先备份且不覆盖旧图，写入/淘汰失败不破坏旧记录，调低张数立即收敛，缩略图缓存正确失效。
* **设置与启动**：热键页补齐 Alt+H/Alt+G；分组数调小不再让贴图全部消失；切换捕获后端即时生效并显示真实后端；
  `--about`/`--tray` 转发语义正确；非法 CLI 组合参数错误而非静默进 GUI；`{seq}` 为独立截图序号；
  日志运行中按 2 MiB 滚动、滚动失败不吞旧日志；自启写入后严格校验且失败回滚。
* **验证门禁**：i18n 检查先生成缺失的键表并保留真实退出码，不再假绿；文档引用检查能发现 HANDOFF 重号；
  34 个探针脚本统一纯 ASCII 无 BOM；门禁与探针启动脚本优先 PowerShell 7，仍兼容 5.1。

验证：Windows x64 MSVC Build Tools 14.44 + Windows SDK 10.0.26100 下 `cargo test --workspace`
**415 passed / 0 failed / 11 ignored**，`cargo clippy --workspace --all-targets -- -D warnings` 通过。
详见 [HANDOFF 第 95 节](docs/HANDOFF.md) 与 [BUG-AUDIT](docs/BUG-AUDIT.md) 的“第一轮修复验收记录”。

## 0.1.70 · 2026-10-22

* **手动滚动截屏第一次有了自动化验证**。之前只有“程序自己发滚轮”（自动滚动）那条探针，
  而人滚、程序只拼接的路径从没被测过。新增 `tools/probe/scroll_manual_e2e.ps1`：探针自己
  滚十四轮，断言应用把帧拼成了比选区更高的长图（实测 23 帧、750×550 的选区拼成 750×3493）。
* 应用为此多打一行 ASCII 标记 scroll-done frames=… w=… h=…（探针脚本必须是纯 ASCII，
  拿不到中文那行）。

## 0.1.69 · 2026-10-22

### 更新检查变礼貌了：一天最多一次、可以跳过某个版本

之前是**每次启动都去问一遍**，而且用户明确不想升的那版，下次启动还会再提。
这一版把两件事补上（完整来龙去脉见 HANDOFF 第 91 节）：

* **一天最多查一次**：只有**成功**的检查才写 `last_update_check`（失败不写——断网一次就
  静默一整天，那才是坑），手点「立即检查」不受限制。
* **跳过这个版本**：「关于」页多一个「跳过这个版本」按钮；命中的版本以后只在状态栏说一句
  「已跳过」，不再推送，点「不再跳过」随时恢复。
* **网络失败自动重试一次**（间隔 600 ms）：更新检查多在开机后跑，那一刻网络经常还没就绪。

探针 `tools/probe/update_check_e2e.ps1` 从 4 个分支扩到 6 个：新增节流（新鲜时间戳不发请求、
25 小时前的会重新查）与跳过名单（仍然发请求、但不提示）。六个分支一次通过。
证据图 `docs/design/shots/0.1.69-about-skipped.png`。

---

## 0.1.68 · 2026-10-22

### 日志里每句话都写两遍：找到根因了

从 0.1.5x 就一直挂着的怪事：日志文件里**每条都连着出现两遍**，而且只在部分启动里发生。
0.1.66 给日志加了 pid，只排除了"两个进程各写一遍"，没找到原因。

根因在 `detach_orphan_console`：双击启动时 Windows 会先给进程建一个控制台，
我们判断"这个控制台只有自己用"之后调 `FreeConsole()` 把它丢掉——但
**进程环境块里存的还是那三个标准句柄的数值**。紧接着 `logging::init()` 打开
`cuter.log`，Windows 分配句柄时优先用最小的空槽，于是**同一个数值又被这个文件拿到**。
控制台日志器写的是"stderr"，落到系统里就是写那个数值——写进了 cuter.log。
两条日志因此都是我们自己的：一条来自控制台那一份，一条来自文件那一份。

修法是丢掉控制台之后立刻 `SetStdHandle(STD_INPUT/OUTPUT/ERROR_HANDLE, NULL)`，
把三个槽清干净；`GetStdHandle` 从此返回空，写 stderr 只会失败，不会落到某个文件上。

验证：`target\release` 连续启动 6 次，**0 处相邻重复**（修复前约一半的启动会重复，
每次 12 对）；`tools\probe\log_integrity_e2e.ps1` 连跑 3 次（9 次启动）全 PASS。

### 日志可以带序号，方便下次再查

`CUTER_LOG_SEQ=1` 时每行多两个字段：`seq=`（每次格式化自增）与 `tid=`（线程号）。
这次就是靠它区分出"同一条记录被格式化两次、两份都进了同一个文件"。

---

## 0.1.67 · 2026-10-22

### 贴图不再像相框

贴图窗口四周原来各留 12 逻辑像素画投影，这在浅色桌面上读起来是**一圈灰边框**而不是阴影：
五层叠加、每层 12/255 的不透明度，叠出来的是一圈匀色的灰边，而且圆角写死 6——图片圆角
20 以上的贴图，四角还会露出一小块方的灰边。

现在是 7 像素、九层、每层 5/255，整体下移 1.5 像素，每层圆角跟着图片自己的圆角走。
换算下来最内层累计约 17%、最外层只有 2%，所以贴着图片的那圈才看得出一点暗，往外迅速
消失。留白从 12 收到 7 之后，窗口四周的"空"也少了一圈。

边缘缩放的抓取范围仍是 6 像素、包含这圈留白，所以变窄之后拖边缩放没有变难
（`target\release` 实测：右边缘拖 439×250 → 318×183，左边缘拖后左边跟手）。见 HANDOFF 第 89 节。

### 顺带修的一处探针问题

`log_integrity_e2e.ps1` 在全量套件里被跳过：`run_all.ps1` 用 `Start-Job` 启动探针，作业里的
工作目录不是仓库根，探针按相对路径找不到 exe 就按"环境不允许"跳过了。现在探针自己从
`$PSScriptRoot` 反推仓库根，单独跑和进套件跑都一样。

---

## 0.1.66 · 2026-10-22

### 方框字：从"缩小时间窗"改成"不可能发生"

界面上偶尔整片中文变成方框（□），根源是 `Context::set_fonts` **要到下一帧开头才生效**：
0.1.56 起为了省 19 MB，窗口全关 2 秒后会把字体从 egui 里卸掉，下次开窗口再装回去——
"卸了再装"的那一帧就是没有中文字形的，用户看到的就是整片方框。

现在字体**装一次就不再卸**：任何窗口（包括托盘菜单、遮罩、贴图）第一次打开时字体已经在
`Context` 里，不存在"这一帧没字形"的窗口。工作集仍由闲置 30 s 的 `EmptyWorkingSet` 还给
系统（任务管理器里看不到那 19 MB），私有提交留着但它是常量，不随使用时长增长。

### 日志行带上进程号

每行日志现在是 `[时间 级别 模块 pid=1234] 内容`。日志是追加写的，一个文件里可能落进相邻
两次启动的内容；没有 pid 时"同一句话出现两遍"分不清是"被写了两次"还是"两个进程各写一次"。
新增 `tools/probe/log_integrity_e2e.ps1`：连续启动 3 次，每次断言"只有一个 pid、没有相邻
重复行"，把这件只在部分机器上偶发的事变成一条可执行的检查。

---

## 0.1.65 · 2026-10-22

### 托盘待命时三件"要等好几秒"的事

0.1.62 把待命心跳从 1 s 放宽到最长 4 s 来省 GPU，代价是**所有"等下一帧"的路径都变慢了**。
全量探针（30 支）第一次跑出 27 通过 / 3 失败，三支失败全是这个原因：

| 现象 | 真实原因 | 修法 |
|---|---|---|
| 第二个实例转发的请求（`cuter --pin` 等）点下去要等好几秒 | 主循环只在轮询里取请求，待命时 4 s 才转一圈 | 单实例守卫起一条等待线程（`WaitForMultipleObjects`），事件一到就投 `WM_PAINT` 并请根视口重绘 |
| 托盘菜单按 `Esc` 后窗口还僵在屏幕上 | 菜单是延迟视口，根视口睡着时它自己跑 pass，动作进了队列没人收 | 面板返回动作时**当场** `Visible(false)` + `Close`，同时叫醒根视口 |
| 更新检查探针报"假服务器起不来" | 本机 8901 被别的开发服务占着（回 401），不是产品问题 | 探针自己找第一个能绑上的端口 |

实测：`pin_groups_e2e` 由 FAIL 转 PASS；`tray_menu_e2e` 的"面板返回到窗口消失"从 **3.5 s**
降到**同一帧**；`update_check_e2e` 换端口后 PASS。

---

## 0.1.64 · 2026-10-21

### 屏幕上沿拖动，不再把整块冻结帧搬走

用户报的是这个：`Alt+C` 起截图，把指针放到**屏幕上沿**（两个上角也算）按住左键一拖，
整块冻结的画面跟着鼠标跑；屏幕内部照常能框选。0.1.63 修的是贴图窗口，方向错了。

原因不在我们的拖动代码里。窗口铺满屏幕、无边框，但 winit 建出来的窗口仍带
`WS_CAPTION`，而客户区原点在 `(0,1)`——**屏幕最上面那一行像素落在客户区之外**，
Windows 把它判成标题栏（`HTCAPTION`），于是系统自己跑起"拖标题栏"的模态循环，
我们的进程连按下事件都收不到。

现在把遮罩窗口的窗口过程换成自己的：`WM_NCHITTEST` 一律回答"这是客户区"，
其余消息原样转给原来的过程。样式和几何都没动。

| | 0.1.63 | 0.1.64 |
|---|---|---|
| 屏幕上沿命中判定 | `HTCAPTION`（三处） | `HTCLIENT`（三处） |
| 从上沿拖 120 px 后窗口位置 | `-120,144`（被搬走） | `0,0`（没动） |

新探针 `tools/probe/overlay_top_edge_e2e.ps1` 守住这条：命中码 + 拖动中/松开后的窗口矩形。
见 HANDOFF 第 86 节。

## 0.1.63 · 2026-10-21

### 贴图：拖边就是缩放，不再把整张图搬走

贴图窗口过去只有两种鼠标手感：**整窗拖动**，加上右键菜单里的缩放选项。四个边和四个角
没有任何缩放手势，指针贴上去还是普通箭头——按下去只能把图搬走。用户的原话是
「鼠标放到屏幕边界就会变成鼠标箭头，这时候左键移动鼠标就会把屏幕帧给移动」。

现在贴图窗口的边框（含四周阴影环）都能拖动缩放：

| 操作 | 行为 |
|---|---|
| 指针靠近边框 / 角 | 光标变成 ↔ ↕ ⤡ ⤢ 中的对应形状 |
| 拖右边 / 下边 | 只改尺寸，左上角不动 |
| 拖左边 / 上边 | 对面那条边不动，窗口跟着指针挪 |
| 拖角 | 两轴同时缩放，按位移大的那根轴算 |

* 真机 A/B（同一段探针脚本，125% 缩放）：右边缘拖动前 `700,520 424×246`，拖 −120 px 后
  `700,520 327×192`（位置没动）；左边缘拖动从 `x=700` 变成 `x=753`、宽度 `327 → 274`，
  右边缘始终停在 1027。证据图 `docs/design/shots/0.1.63-pin-edge-resize.png`
* 顺带修掉一个老毛病：**滚轮缩小只缩图、不缩窗口**。`desired_window_size()` 把"贴出来时
  的尺寸"当成了下限，窗口永远回不到更小，于是图周围留出一圈空边
* 「窗口内缩放」模式保持原样（整窗拖动）——那个模式下窗口尺寸本来就锁死

## 0.1.62 · 2026-10-21

### 输入框/按钮统一高度、说明文字减负、待命更省电

| 改动 | 之前 | 之后 |
|---|---|---|
| 输入框 / 下拉框 / 按钮高度 | 各自为政（22–30 px 混排，视觉上"细狗"） | 统一 28 px，按钮内边距也放大一档 |
| 长说明文字 | 大段技术解释（含 JSON 字段、HKCU、DXGI 内部细节） | 压成一句话；纯实现细节直接删掉 |
| 待命 GPU 占用 | 平均 **0.094%**（每秒一次清屏+交换缓冲） | 平均 **0.036%**（心跳 1 s → 4 s 退避） |
| 待命工作集爬升 | 6.1 MB → 12.5 MB（90 秒，约 100 KB/s） | 7.4 MB → 8.8 MB（90 秒，约 25 KB/s） |

### 关于「内存一直在涨」

实测结论：**私有字节全程不涨**（29.1 MB 平线），涨的是工作集——空闲裁剪把页面换出后，
1 fps 心跳每帧都要重新触一遍代码页，工作集就一点点爬回来并在 16 MB 附近封顶。
不是泄漏，也没有分配增长；本轮把心跳退避到 4 s 后爬升速度降到四分之一。
拆分 DLL 对这个现象没有帮助（问题在页面换入，不在代码体积），所以没动。

### 遮罩：贴屏幕边拖动不再"把画面拖着走"

整屏选区（`Ctrl+A` 全选、`Ctrl+R` 复原）的缩放控制点正好落在屏幕边界上，
指针贴边按下时会先命中控制点，于是拖动变成了"缩放整块选区"——用户看到的就是画面被拖走。
现在**贴屏幕边的那几个控制点不参与命中**，贴边拖动一律当作重新框选。

* 真机 A/B（同一台机器、同一段脚本）：0.1.61 → `Drag::Resize { handle: E }`；0.1.62 → `Drag::Create`
* 想缩小仍然可以从对面那条边拖；贴边的边本来就无法再往外扩

## 0.1.61 · 2026-10-21

### 右边距、单个气泡、说明折两行、控件等宽

四条都是"看着别扭但说不清哪里别扭"的毛病，逐条对上：

* **右边贴边**：内容列原来右边距是 0，卡片和主按钮直接贴着窗口边（左边侧栏却有 16 px）。
  现在两边对称留 16 px。
* **悬浮弹两个气泡**：长文字被截断时，egui 自己弹一个提示，我们又手写了一个
  `on_hover_text`，于是叠成两个。现在说明改成**折行**（不截断），只保留一个气泡。
* **说明只会截成「…」**：行高原来是死的 52 px，只能塞一行，长说明一律截断。现在按实际
  行数长高，说明最多折两行；超过两行才裁掉，悬停看全文。
* **输入框大小不一**：下拉框 150、输入框 200/220/240/300 各写各的。现在统一成
  控件列 240 / 控件 172 两个常量；引擎下拉里那句「内置离线（系统自带，零下载）」也
  缩成「内置离线」，解释挪到下一行说明里。

见 HANDOFF 第 83 节。

## 0.1.60 · 2026-10-20

### 设置界面的六处打磨（根因只有一个）

六条反馈里五条同一个根因：`ui()` 里只对 `Context` 设了主题视觉，**传进来的 `ui` 是
eframe 用系统样式建的**，于是卡片、输入框、下拉弹层全都拿着旧（浅色）的视觉样式在画——
浅色模式下就是"浅底浅字看不清"。

* **下拉框文字看不清** → 视觉样式从主题重新取，并在 `ui` 上再设一次
* **快捷键输入框是刺眼的白底** → 输入框底色改用主题的 `surface_sunken`
* **两个滑块看不出轨和手柄** → 滑块的轨道/手柄单独配色（浅色深色都验过）
* **「开始截图」右边挂着个不明方块** → 做成一体式分裂按钮：左半「开始截图」，右半
  「▾」开同一份菜单，中间一条分隔线
* **文字偶尔整片变豆腐块** → 新建视口的第一帧可能在字体装载前就画了；现在声明视口时
  先确保字体已装，装完再请求一帧重绘
* **托盘菜单太松** → 行高 32 → 28、段间距 9 → 7、内边距 6 → 5，整张菜单 407 → 355 逻辑像素（本机 125% 缩放下实测 509 → 444 物理像素）

见 HANDOFF 第 82 节。

## 0.1.59 · 2026-10-18

### 配置读坏了会告诉你了，备份也不再互相覆盖

以前配置文件解析失败时，程序会**静悄悄**回退默认值——用户看到的是"我设置全没了"，
却不知道发生了什么。现在状态栏会直接说：

    配置文件读不出来，已回退默认值（原文件备份在 C:\…\config.toml.broken-1760790000）

顺带修了一个真问题：旧代码把坏文件备份成固定的 `config.toml.bak`，**第二次读坏就把第一次
的备份盖掉**——而那份往往才是唯一能救回来的东西。现在文件名带时间戳，坏几次就有几份。

另外：**文件不存在不算读坏**。首次运行本来就没有配置文件，不该因此弹一句报错。

## 0.1.58 · 2026-10-18

### 那个 5 px 查清了：合成输入的偏移，不是产品

`overlay_select_e2e` 第 C 步一直报"期望 380×230，实际 380×235"。打开 `RUST_LOG=debug`
读应用自己的日志，按下位置一目了然：

    遮罩按下：pos=[520.0 419.0]     # 请求的是 520,420
    遮罩按下：pos=[500.0 399.0]     # 请求的是 500,400

**合成输入稳定地落高 1 px**（光标设置与 egui 取整的差），松手那一刻指针还会带几像素滞后，
于是 380×230 量成 380×235。B 步（一次干净拖拽）依然是像素精确的。

处理：C 步的判据放宽到 ±6 px，但**保留**"重画 ≠ 移动"这条核心断言（B 的尺寸仍要求精确）。
另外给 `CuterInputProbe.Drag` 在松手前加了 150 ms 沉降，避免最后一帧移动还在队列里就松手。

## 0.1.57 · 2026-10-18

### 同机 A/B：热键延迟没有回归，是这台机器今天的底噪变了

0.1.54 复测时发现"热键 → 遮罩"中位 184~196 ms，比文档里记的 156 ms（GDI）慢，当时
未定位。这一轮把 **0.1.51 的旧二进制**用 `git worktree` + 独立 `CARGO_TARGET_DIR` 编出来，
和 0.1.56 交替跑同一个探针：

| 构建 | 9 次采样 |
| --- | --- |
| 0.1.51（旧） | min 172 / p25 176 / **median 181** / p75 196 / max 205 ms |
| 0.1.56（现在） | min 153 / p25 166 / **median 180** / p75 195 / max 224 ms |

**同一台机器、同一时刻，新旧两版中位只差 1 ms**——旧的 113/156 ms 在今天这台机器上
两个构建都复现不出来，所以不是代码回归，而是机器状态（合成器/电源/后台负载）变了。

顺带把这个度量改得没那么容易被误读：`perf_probe.ps1` 的热键段从 5 次加到 9 次，
报 min/p25/median/p75/max，并打印"最快与最慢差几倍中位"。起因是同一份二进制在两次
运行里量出 106 与 209 ms——比要查的差值还大，5 次采样根本不够。

另外修了 0.1.56 引入的一处误报：`run_all.ps1` 重试之后**仍然失败**时，详情行会写成
"passed only on retry"，看着像过了。现在分两种措辞：`passed only on retry` 与
`failed on both attempts`。

## 0.1.56 · 2026-10-18

### 托盘闲置 30 秒后把工作集还给系统

纯托盘待命时工作集本来是 **58.8 MB**，闲置满 30 秒后收到 **6.1 MB**（私有提交 28.8 MB
不变）。**这不是"省了 50 MB 内存"**——`EmptyWorkingSet` 只是把页换出去、还给系统，
下次用到时再按需换回来；实测闲置之后按热键，截图链路首帧只多花 **8 ms**（186 → 194 ms）。

之所以做这件事：托盘待命是这个程序的常态（绝大多数时间没有窗口），挂几十兆工作集没有意义；
任务管理器里看到的也是这个数。新探针 `tools/probe/idle_trim_probe.ps1` 会等到 40 秒，
断言工作集确实掉到基线的一半以下、私有提交没有跟着掉、并且热键仍然能弹出遮罩。

顺手修了一个真 bug：第一版把这段逻辑挂在"字体已装载"的分支里，而纯托盘运行时字体
根本没装载过，于是**永远不执行**——第一次实测 58.8 MB 一动不动才发现。

### 探针工具链：失败重试一次，并且"滚不动"改成跳过

- `run_all.ps1` 现在对一个失败的探针**重试一次**，重试才过的记作 `PASS*` 并在汇总里单独报数
  （"重试才过"和"一次就过"不是一回事，不能悄悄变绿）。
- `scroll_auto_e2e.ps1` 以前把"选区底下没有可滚动窗口"报成 FAIL。现在这种情况改报
  **SKIP**：它借的是桌面，不是自己造的靶子，滚轮落到不认滚轮的窗口上时它什么都没测到；
  真正的拼接坏掉表现为"帧在动但拼不起来"，高度会跟着长。

## 0.1.55 · 2026-10-18

### README 里的实测数字重新量了一遍

README 是项目的门面，它的数字却一直在用旧的：单个 exe 写 7.9 MB（实际 **8.6 MB**）、
常驻内存写 87~97 MB（实际 **149~156 MB** 工作集 / 69~77 MB 私有）、热键到遮罩写
中位 113 ms（实际 **147 ms**，5 次，GDI）。这一轮用**发出去的便携包里的 `cuter.exe`**
重新量了每一项，并写清复现命令与波动范围。

没有任何代码改动。增量（exe 长了 0.7 MB、内存长了约 60 MB）**没有逐项 A/B**，
所以 README 里也不归因到某个具体功能，只把"这些数字会随版本长胖、旧记录是多少、
这次是多少"写清楚。

## 0.1.54 · 2026-10-18

### 性能读数现在会自己说明在量哪条路径

`latency_probe.ps1` 的汇总行改成 `hotkey -> overlay painted [gdi]: min … / median …`，
`perf_probe.ps1` 的 `--full` 与整屏捕获两行带上 `backend=gdi|dxgi`。原因很实际：
GDI 与 DXGI 在这条链路上差着几十毫秒，而旧日志只写数字，过两轮就没人说得清
"那次 116 ms"量的是哪条路径。

### 自动滚动先把它要滚的那个窗口提到前台

滚轮走 `SendInput`，只会落到**光标底下**那个窗口上。选区中心如果被别的窗口盖着
（切走的应用、刚关掉的设置窗口），自动滚动就会去滚别人，用户看到的是"按下自动滚动，
什么都没发生"。现在发滚轮之前先把该点的顶层窗口 `SetForegroundWindow`——人手滚之前
做的也是这件事。

起因是 `scroll_auto_e2e` 在整套探针连跑时偶发 `steps=4 height=577`（一帧都没长）：
单独跑必过，连跑才挂在"目标窗口不在最前"。这类"探针一过性失败"以前一律当干扰，
这次顺着干扰查到了产品行为本身的缺口。

### 全量套件复测（含从未跑过的慢探针）

一口气跑完 27 条探针（不再用 `-Quick`），**27 passed / 0 skipped / 0 failed**：
`installer_e2e` 静默安装 → 快捷方式 → 自启 → 运行 → 卸载（保留设置）全过，
`leak_probe` 60 轮截图没量到泄漏，`idle_gpu_probe` 托盘待机不烧 GPU，
`history_e2e` 的历史与配额裁剪正常。同一轮里 `paddle_ocr_e2e`（真 PaddleOCR）也过。

性能读数（本机 1920×1080、Defender 开启、DSH 窗口在场）：
热键 → 遮罩首帧 **GDI 中位 184–196 ms / DXGI 中位 190 ms**（12 轮 ×3 次），
捕获段 `--full` 中位 **137–168 ms**，冷启动到首帧 **335–408 ms**。
捕获段与旧记录持平，遮罩绘制段比第 25 节记的 156/116 ms 慢约 25%，
本轮没复现出那两个数——按"数字要能反复测"的规矩，把它记进 HANDOFF 第 75 节而不是改旧记录。

## 0.1.53 · 2026-10-18

### 真 PaddleOCR 从"手工验过一次"变成一条探针

- 新增 `tools/probe/paddle_ocr_e2e.ps1`：起本机 PaddleOCR 服务 → 等 `model ready` →
  驱动 `ocr_http_e2e.ps1 -Hotkey ocr` → 断言服务端日志里至少 3 个块 → 关掉服务端。
  **没装 venv（或模型拉不下来）就 SKIP（退出码 2）**，所以刚 clone 的机器上套件照样全绿。
- 这条探针补的是"最后一公里"：0.1.52 的验证是手工敲的命令，下次想复查得翻 HANDOFF；
  现在 `run_all.ps1 -Quick` 会带它一起跑（本机读数：11 个块，约 1.9 s）。
- 顺带修了两个探针自身的问题：`ocr_http_e2e.ps1` 的 `-Hotkey ocr` 之前没真的生效（键名
  `ocr` 落下时仍按 `Alt+Shift+O` 走，开的贴图窗口会盖住结果面板右下角）；`paddle_ocr_e2e.ps1`
  的第一版带中文注释、没有 BOM，被 Windows PowerShell 5.1 按 GBK 解析后整段语法崩掉——
  探针一律纯 ASCII。见 HANDOFF 第 74 节。

## 0.1.52 · 2026-10-17

### 在线 OCR：用真的 PaddleOCR 服务端验过了

- 新的探针 `tools/probe/paddle_ocr_server.py`：用 2.x 的 `paddleocr` 在本机起一个 HTTP
  服务，按老版 hubserving 的形状回 `{"status":"000","results":[[[文字, 置信度, 四点], …]]}`
  （**`results` 里还有一层数组**，摊平了客户端会认成 0 块）。
- `tools/probe/ocr_http_e2e.ps1` 新增 `-Endpoint` / `-ServerLog`：不给 `-Endpoint` 时照旧起
  假服务端；给了就连真服务，并用服务端的 JSON 日志断言"请求到了、而且认出了字"。剪贴板里
  改成放一张**有字**的靶子窗口截图（真 OCR 对风景照会回 0 块）。
- 真机读数：本机 PaddleOCR 2.9.1 让 Cuter 认出 11 个块，耗时约 1.4–2.7 s（同一张图 Windows
  自带 OCR 约 54 ms，但只支持系统语言包里的语种）。证据图
  `docs/design/shots/0.1.52-real-paddleocr.png`。

### 窗口标题跟着界面语言走

- `history_panel` / `ocr_panel` / `scroll_panel` / `tray_panel` 的 `WINDOW_TITLE` 常量改成
  `window_title()` 函数（走 `tr!`），切到英文后窗口标题不再是中文。旧名字留着是为了
  `with_title` 的调用点一眼能看出改了什么——现在四处都改成 `::window_title()`。
- i18n 表新增四条英文：Cuter History / Cuter OCR / Cuter Scrolling Capture / Cuter Tray Menu。

## 0.1.51 · 2026-10-17

配置审计表按代码重新对了一遍，顺手删掉一直没人读的东西：

- `docs/config-audit.md` 重写：上一版把同一行复制了四遍，还把三个**已经落地**的
  字段（`language` / `show_tray_notifications` / `check_update`）写在"已删除"里。
  现在每个字段的状态都带证据（探针名或测试名）。
- 删 `ocr.model_dir`（和它的 `resolved_model_dir()`）：系统 OCR 与在线接口都不需要模型文件。
- 删 8 个没有任何调用者的 `pub fn`（`geom.rs` 的 `to_f32` / `to_point` /
  `local_to_global` / `global_to_local` / `bounding`、`config.rs` 的 `is_region_effect` /
  `stroke_rgba`、`http_ocr.rs` 的 `with_timeout`）。`pub` 项不会被 `dead_code` 报出来，
  只有跨 crate 搜一遍才看得见。
- 新增 `tools/docs/audit_config.py`：一条命令列出"每个字段被引用几次"与
  "`cuter-core` 里 app/ui 一个都没调用的 `pub fn`"。审计方法不再是手写 grep。

字段与函数的引用计数、以及为什么"删字段是安全的"，见
[docs/config-audit.md](config-audit.md)。

## 0.1.50 · 2026-10-17

滚动截屏**横向**方向的三个拼接 bug，全部由 `tools/probe/scroll_horizontal_e2e.ps1` 的真机跑分暴露：

- **空白行被当成新内容**：一片同样的底色在任何位移下都能"匹配"，于是"顶上一条字 + 下面全白"
  的两帧被判定为纵向滚了一行字的高度，长图凭空长高（320 → 344），并且方向从此被锁死在纵向、
  横向再也拼不进去。现在追加/前插的行必须先通过 `band_has_texture`，否则算「没识别出滚动」。
- **静止帧把换方向的票清光**：抓帧间隔（250 ms）比滚轮间隔（350 ms）短，两次投票之间常夹着
  `Unchanged` 帧；它一清票，方向就永远翻不过去。现在 `Unchanged` 不再清票。
- **第二票看到的是两次滚轮的位移**（120 → 240）：步长「一致」放宽到整数倍关系。

探针侧同期修了三处（`tools/probe/ScrollTarget.cs` 重写 + `CuterInputProbe.Drag` 锚点 +
选区尺寸回读）：多行 EDIT 即使带 `ES_AUTOHSCROLL` 也会按宽度折行、横向根本不能滚，
`ScrollX()` 长期为 0 把这条 flake 藏了好几轮。单测 162 通过（新增
`a_match_that_would_append_blank_rows_is_not_a_scroll`）。

## 0.1.49 · 2026-10-17

**逐行列表的悬停联动真的亮了**（见 HANDOFF 第 70 节）

- 「鼠标在哪一行，左边图上就高亮哪个块」从 0.1.30 起就写在注释和面板提示里，实际只有
  「图 → 列表」这一半生效：左栏先画，每帧把右栏刚设好的行号覆盖成 `None`，画框时读到的
  永远是空值。现在图上命中（`hovered`）与行悬停（`row_hover`）分开存、绘制时取并集，
  两个方向都通。
- 这个 bug 是探针逼出来的：`ocr_linkage_e2e` 换成自建的大字号纯 ASCII 靶子窗口
  （`tools/probe/OcrTarget.cs`）后，断言从「整块面板有任何变化」收紧成「只比左侧图片区」，
  连跑三次三次失败——之前那些「通过」是列表行自己的悬停底色在变。
- 单测：`cuter-ui` **108 + 6 通过**、`cuter-core` **161 通过**；探针连跑五次全 PASS。
- 证据图：`docs/design/shots/0.1.49-ocr-row-hover.png`（第一版框选边距太小、`ALPHA` 少了个
  `A`，看着像面板裁图；查清是探针框选的问题，边距放大到 40/30 px 后重拍，见 HANDOFF 70.6）。

## 0.1.48 · 2026-10-17

**竖排文本按列读**（见 HANDOFF 第 67 节）

- 整页都是竖排（一列一列从右往左写的那种中文/日文）时，文本块按「从右到左的列、每列从上到下」
  重排：图上的编号徽标、右侧文本列表、「编辑全文」复制出来的纯文本都跟着走。
- 只有每个块都明显是竖排（长边两倍以上更竖直）才重排；横竖混排的页面保持引擎原序——
  真实混排样本还没验过，宁可不排也不乱排。
- 单测：`cuter-core` **161 通过**（新增 5 条：三列右到左、单列上到下、混排不动、
  近正方形不算竖排、重排会传到纯文本）。
- 真机：`tools/probe/fake_ocr_server.py` 新增 `?vertical=1` 载荷（三列竖排、引擎顺序故意给成
  左→右→中），面板读成「右列 / 中列 / 左列」，编号 1 落在最右边那一列；
  证据图 `docs/design/shots/0.1.48-ocr-vertical-order.png`。

## 0.1.47 · 2026-10-17

**自动更新检查：只查、只提示，不动你的文件**（见 HANDOFF 第 66 节）

- 设置 → 关于 多了一张「更新检查」卡片：填一份 JSON 清单地址（形如
  `{"version": "0.1.50", "url": "https://…/cuter.zip", "notes": "更新了什么"}`），启动时对一下版本；
  发现新版本就在状态栏提示一句，卡片里给一个「打开下载页」按钮。
- **明确不做**：不自动下载、不静默替换、不后台反复重试。本项目没有官方发布渠道，地址要自己填；
  **地址留空＝一个字节都不发**，这也是升级后的默认状态（开关默认开着，但没地址就等于没开）。
- 零新依赖：https 走 Windows 自带的 WinHTTP（系统 schannel 做 TLS），http 走仓库里已有的自写
  `TcpStream`；清单体积上限 1 MiB、超时 15 秒，失败只在关于页里写一行原因。
- 单测：`cuter-core` **156 通过**（新增 4 条：版本比较、清单解析、URL 拆分、本机假服务端走 http），
  另有 1 条标了「需要外网」的手工测试，实测 0.98 秒取回 `https://example.com/` ——
  也就是本机的 WinHTTP TLS 通路是通的。
- 真机：`tools/probe/fake_update_server.py` + `tools/probe/update_check_e2e.ps1` 四案例
  （有新版本 / 开关关掉一个字节都不发 / 地址留空同样不发 / 真实 https 不挂死）；
  证据图 `docs/design/shots/0.1.47-about-newer.png`、`0.1.47-about-check-failed.png`。
- 顺手加了 `cuter --about`：直接打开「设置 → 关于」页（探针要拍这一页，平时也更省事）。
## 0.1.46 · 2026-10-16

**旋转 / 竖排的文本框终于按真正的四边形画**（见 HANDOFF 第 65 节）

- `TextBlock.quad` 从第一版就留着（注释写着"支持旋转文本"），但**没有任何代码用它**：
  高亮框、命中测试、编号徽标全都只看轴对齐的 `bounds`。系统引擎只给轴对齐矩形，所以这个
  洞一直看不出来；0.1.44 的在线引擎会回真正的四个点，斜框就露馅了——包围盒的四个"空白角"
  被涂上高亮、鼠标指到框外也会点亮那一行。
- `cuter-core`：`TextBlock` 补 `is_axis_aligned()` / `area()`（鞋带公式）/ `contains()`
  （包围盒先挡一道保住左闭右开的边界语义，再用四个叉积判断点是否在凸四边形内）/
  `top_left_corner()`；`OcrResult::block_at` 改用 `contains` + `area`，重叠时仍给最小的块。
- `cuter-ui`：轴对齐时照旧画圆角矩形（好看），非轴对齐时用 `Shape::convex_polygon` +
  `Shape::closed_line` 画多边形，编号徽标挂在四边形最上面那个角。
- 单测：`cuter-core` 152 通过（新增 `an_axis_aligned_quad_reports_its_area_and_corner`、
  `a_rotated_quad_is_hit_only_inside_the_polygon`、
  `a_rotated_box_does_not_steal_a_hit_from_its_bounding_corner`）。
- 真机：`tools/probe/fake_ocr_server.py` 加 `?rotate=1`（回一个斜框 + 一个竖排框），
  探针 `tools/probe/ocr_http_e2e.ps1` 加 `-Endpoint` / `-Shot` / `-Hotkey`；
  证据图 `docs/design/shots/0.1.46-ocr-rotated-quad.png`。
  **还没做**：竖排文本的阅读顺序（按列从右到左）仍按引擎给的顺序列行。
## 0.1.45 · 2026-10-16

**长截图看得见进度；遮罩三个瞬时状态过了一遍真机**（见 HANDOFF 第 64 节）

- 滚动截屏控制面板在预览框下面多了一条 **4px 进度轨**：已拼高度 ÷ 长度上限（`scroll.max_height`）。
  帧数与拼接尺寸是快照，看不出"离上限还有多远"；比例很小时也留一个 4px 的小节，否则"已经开始了"
  在屏幕上根本看不见。上限设成 0（不设上限）时不画这条轨。
- 遮罩剩下的三个瞬时状态逐个做了真机核对，结论是**实现已经与设计系统一致**，所以这一轮只补了
  上面那条进度轨、把证据归档、并把 `DESIGN-SYSTEM.md` 第 11 节的覆盖表收口：
  * 拖拽中尺寸提示：`540 × 331　(760, 522)` 胶囊浮在选区左上 27px（给控制点留空），
    创建/移动/缩放三种手势下都在；
  * 吸附预览线：命中时 1px `#4C8DFF` 贯穿整屏（横竖各一条），与 `snap/line` 令牌一致；
  * 长截图进度：就是上面这条进度轨 + 面板里的帧数/尺寸/实时预览。
  证据：`docs/design/shots/0.1.45-overlay-drag.png、docs/design/shots/0.1.45-overlay-snap.png、docs/design/shots/0.1.45-overlay-selection.png` 与 `0.1.45-scroll-progress.png`。
- 单测：`cuter-ui` 108 + 6 通过（新增 `the_progress_bar_reads_the_length_cap`）。
## 0.1.44 · 2026-10-16

**在线 OCR 引擎真的能用了**（见 HANDOFF 第 63 节）

- `设置 → 文字识别 → 引擎` 多了「在线接口」：把框选的图 POST 到 `ocr.http_endpoint`
  （默认 `http://127.0.0.1:8866/ocr`），回包按 PaddleOCR `hubserving` 形状解析
  （`results[0]` 每项是 `[文本, 置信度, 四个点]`），并按 `ocr.min_score` 丢掉低置信度的块。
- **没有引入任何新依赖**：只发一个 POST、只读一个响应体，`std::net` 够用；base64 与 JSON
  都是自己写的（`cuter-core/src/ocr/{http_ocr,json}.rs`），所以没有把 reqwest / TLS 拉进来。
  代价是只支持 `http://`——填 `https://` 会明确告诉你原因，而不是握手失败。
- 顺手修一条老账：热键列表里的「识别文字」(Alt+O) 与「贴图并识别」此前按下去只回一句
  「规划在 M3 实现」，OCR 面板实际上只能从遮罩里的 Ctrl+O 进；现在两条热键都接上了
  （`Ocr` = 识别剪贴板里的图；`OcrClipboard` = 先贴图再识别同一张）。
- 真机端到端：`tools/probe/ocr_http_e2e.ps1` 起一个假 PaddleOCR 服务，按热键让 `cuter.exe`
  走在线引擎——假服务端收到 11,781,024 字节的请求（3840×2160 的剪贴板图），带 `name="image"`
  字段与 base64 PNG，识别面板正常打开并显示服务端返回的两行文本。
- 单测：`cuter-core` 149 项通过（新增 json 解析 5 项、http_ocr 10 项，含一个本机假服务端的
  端到端用例）。

## 0.1.43 · 2026-10-16

**遮罩放大镜的取色读数收成一张卡片**（见 HANDOFF 第 62 节）

- 原来读数区是"18 点色块 + 两个小胶囊（`#RRGGBB rgb(r,g,b)` 与 `(x, y)`）"，三者宽度各不相同，
  竖着码在一起像三块碎片；现在改成一张与放大镜框等宽的卡片：22×22 色块 + `#RRGGBB`（`TEXT_LABEL`、
  主色），下面两行说明级的 `rgb(r, g, b)` 与全局坐标（`TEXT_CAPTION`、暗色），
  底 `surface_raised` + 1px `outline` + 圆角 `CORNER_PANEL`；
- 卡片默认挂在放大镜框下方 6 点，屏幕底部放不下就翻到框上方，再按屏幕边缘夹住：位置抽成纯几何
  `fn readout_rect`，三个单测覆盖「挂下」「上翻」「贴右下角」；
- `docs/design/DESIGN-SYSTEM.md` 第 11 节从"这一批没覆盖的界面（还有 17 个）"改成覆盖进度表，
  并写明两处**故意不改**：panic 提示框保持原生 `MessageBoxW`（panic 时 egui 未必可用）、
  托盘气泡本机被系统抑制无法真机验证。

## 0.1.42 · 2026-10-16

**托盘右键菜单改成本程序自绘的面板**（见 HANDOFF 第 61 节）

- 原来托盘菜单用的是系统原生菜单（`muda`），配色、圆角、行高都跟设置窗口不是一套；现在换成
  `crates/cuter-ui/src/tray_panel.rs` 画的深色面板：无边框 268×407 点、顶栏写版本号、
  三组行之间留分隔、快捷键右对齐、`退出 Cuter` 用危险色、底部一行「左键单击托盘图标 = 框选截图」；
- 摘掉原生菜单后右键事件照常到达（`tray-icon` 的 `WM_RBUTTONUP` 与菜单无关），
  菜单位置由宿主按鼠标位置算，并夹进当前显示器工作区；
- 新增 `cuter --tray-menu` 入口，方便脚本与探针核对版面；
- 修 `App::needs_font()` 漏算托盘菜单视口导致中文显示成方块的 bug。

## 0.1.41 · 2026-10-15

**鼠标穿透的第二个出口：`cuter --clear-pin-click-through`**（见 HANDOFF 第 60 节）

- 开了鼠标穿透的贴图收不到任何鼠标消息，自己既不能右键也不能拖 —— 原来只有托盘菜单
  「取消所有贴图的鼠标穿透」一个出口。现在多一条命令行出口，和托盘那一项走**同一个处理函数**
  （`App::clear_pin_click_through`），方便脚本与探针确定性地把人救回来；
- 没有实例在跑时执行这条命令，会把配置里的 `pin.click_through` 清掉，避免下次贴图又带着
  「收不到鼠标消息」的状态出生；
- 顺带补了这条链路缺失的真机验证（见 HANDOFF 第 60 节的六步读数）。

## 0.1.40 · 2026-10-15

**每个独立视口都钉死自己的主题 + 浅色主题真机核对**（见 HANDOFF 第 59 节）

- 修：贴图窗口、识别结果面板、截图历史面板、滚动截屏面板都是独立视口，各有自己的 egui `Context`；
  eframe 每帧按**系统主题**覆写 visuals，所以「只 `set_visuals`」不够 → 「系统浅色 + 配置深色」时
  贴图菜单里的滑杆与开关、面板底色会串主题。现在四个视口统一走 `pin_viewport_theme`
  （`set_theme` + `set_visuals` 两个都设），面板底色显式用 `theme.surface`；
- 浅色主题（薄荷奶白）真机逐屏核对：设置窗口、截图历史面板对比度正常，没有需要修的对比度问题。

## 0.1.39 · 2026-10-15

**滚动截屏控制面板按设计稿重写：标题胶囊 + 实时拼接预览 + 唯一实心「完成」**（见 HANDOFF 第 58 节）

- 面板从「一排并排按钮」改成设计稿的三段式：顶栏（标题 + `{} 帧` / `{} × {}` / `竖滚` 三颗胶囊 + `自动滚动：开 (A)` + `取消`）、
  中间实时拼接预览（等比缩放、圆角 8）、底部状态行 + `回车完成 · 空格暂停/继续 · Esc 取消` + 唯一实心按钮 `完成 (Enter)`；
- 状态行按实际情况变：`等待第一帧…` / `正在自动滚动…按 A 停下` / `已暂停 · 空格继续`，到长度上限时变红提示；
- 窗口从 330 × 430 改成 500 × 420：设计稿是 460，但真机上中文标题 + 三颗胶囊 + 右侧出口差约 20 点会互相压字；
- 修掉两个只有真机截图才看得见的版面错：右侧「自动滚动：开 (A)」骑在「竖滚」胶囊上、底部「完成」按钮被推到窗口外半行；
- 顺手修：滚动截屏视口的 egui 主题没钉死，系统浅色 + 配置深色时面板会画成「浅底浅字」（标题几乎看不见）。

## 0.1.38 · 2026-10-15

**贴图：穿透有了逃生门，菜单开关整行可点，Ctrl+滚轮调不透明度**（见 HANDOFF 第 57 节）

- 鼠标穿透以前是个单向陷阱：打开后窗口带 `WS_EX_TRANSPARENT`，收不到任何鼠标消息，右键菜单都点不开，
  只能改配置文件重开。现在托盘菜单多了「取消所有贴图的鼠标穿透」，点一下即可全部解除，并把配置里的
  `pin.click_through` 一起清掉。
- 菜单里「鼠标穿透」「始终置顶」两个开关以前只有右侧那颗 28 × 16 的小胶囊能点，点左边的字没反应；
  现在**整行**都能点（真机实测：点标签行 `topmost True -> False`，再点回到 `True`）。
- 新增 `Ctrl+滚轮` 调不透明度（滚轮缩放保持原样，中键单击仍是复位 100%），菜单滑杆下限 10%。
  真机实测：下滚 6 挡，菜单读数由 `100%` 变 `70%`。
- 贴图上的提示（已复制 / 已保存 / 已开启穿透 …）改成 1.8 秒自动消失的浮字，菜单展开时不画——
  以前那句「已开启鼠标穿透（在菜单里可关闭）」会压在「关闭贴图」这一行上；文案也改成指向托盘逃生门。
- 关掉「始终置顶」时明确提示「别的窗口会盖住这张图」（原先这个现象被当成"卡住"报了上来）。

## 0.1.37 · 2026-10-15

**贴图右键菜单不再被窗口边界裁掉**（见 HANDOFF 第 56 节）

- 右键菜单本来就比小贴图的窗口高（菜单 200 × 288，240 × 120 的图窗口只有 264 × 144），以前只能看见「复制 / 保存为… / 识别文字」三行。
- 现在打开菜单时贴图会**把窗口挪成装得下菜单的大小**（实测 264 × 144 → 395 × 444），菜单整份可见；关掉菜单再还原。
- 挪窗时贴图内容**补偿绘制偏移**，视觉上停在原地不动；贴图紧贴屏幕右下角时按可用空间降级（装多少显示多少）。
- 只影响贴图右键菜单的摆放，贴图的拖动、缩放、分组、保存行为都不变。

## 0.1.36 · 2026-10-15

**修：截图历史面板的行被撑成一整屏**（见 HANDOFF 第 54 节）

- 0.1.35 里每张截图的缩略图、时间、按钮是**各占一行**的，一行卡片能占满整屏，右边的按钮还会跑出窗口。原因是行内容直接写在竖向布局里了——现在整行包在 `ui.horizontal` 里：缩略图 | 时间与占用 | 右侧四个按钮，一行 60 多像素。
- 顶栏右侧按钮不再被挤出窗口。
- 顺带修：面板里那句说明原来写成多行 `tr!`，i18n 抽取器看不见（英文界面会露中文），现在改成单行并补回英文。

## 0.1.35 · 2026-10-15

**截图历史面板改成卡片 + 行**（见 HANDOFF 第 53 节）

- 顶栏：「截图历史」标题 + 两个胶囊（张数、占用体积）+ 右侧「清空历史 / 打开目录 / 关闭」，「清空」有二次确认。
- 列表：每张截图一条卡片（缩略图 + 时间 + 尺寸与占用 + 复制 / 贴图 / 另存为… / 删除），hover 高亮描边。
- 空列表时给一段提示卡片，不再是一片空白。
- 只改版面：历史记录、清空、导出、贴图等行为完全不变（`tools/probe/history_e2e.ps1` 复跑 PASS）。

## 0.1.34 · 2026-10-15

**贴图右键菜单不再被贴图窗口裁掉**（见 HANDOFF 第 52 节）

- 打开菜单时先把贴图窗口撑到装得下菜单，菜单关掉再还原——原来 200×288 的菜单塞在 264×144 的窗口里，只能看见前三行。
- 撑出来的那块是透明的，而且绘制时会按多出来的尺寸折回去，所以**贴图本身既不会移位也不会被拉伸**。
- 实测：窗口从 264×144 变成 330×180（贴图贴着屏幕右下角时，宿主会按屏幕工作区把它夹住），可见行数从 3 行变成 4 行，「不透明度」滑杆露出来了。
- 贴边太紧时仍可能看不全（窗口撑不出屏幕），彻底修法是把菜单画进独立视口，留到下一版。

## 0.1.33 · 2026-10-15

**贴图右键菜单按设计稿重做**（见 HANDOFF 第 51 节）

- 先在 Figma 出了稿（文件 `MYNbSQBWmSO7DVaRS7jY6t`「界面稿」页，画板「贴图右键菜单 · 设计稿」），再一比一落到代码。
- 菜单从 168×186 的「一堆原生按钮」改成 **200 宽、行高 32、圆角 12**：左标签、右快捷键提示（`Ctrl+C` / `Ctrl+S` / `Ctrl+O` / `Esc`）、hover 行 `accent/subtle` 圆角 8、1px `outline` 分隔线。
- 「不透明度」换成自绘行：右侧 72px 滑杆 + 百分比；「鼠标穿透」「始终置顶」换成自绘 28×16 胶囊开关；底部信息行 `1280 × 720 · 100%` 用暗色小字。
- 设计稿里原本还有一行「删除贴图（Del）」——「删的是贴图还是磁盘上的文件」这个产品语义没定，**这一轮不做**，设计稿和代码都已撤掉，等语义想清楚再加。
- 已知限制（老问题，这轮让它更明显）：贴图窗口比菜单矮，菜单会被窗口边界裁掉下半截（老菜单 186 高也一样会被裁）。修法是把菜单画到独立视口，或者菜单打开时先把贴图窗口撑大、关掉再还原——留到下一轮。
- 行为不变：菜单里的动作仍然只发 `PinAction`，由宿主执行。

## 0.1.32 · 2026-10-15

**遮罩毛玻璃底板**（见 HANDOFF 第 50 节）

- 盖在桌面上的浮动工具条，底下多了一层「冻毛玻璃」：取冻结帧对应位置的像素，缩到 1/4、两遍盒式模糊、叠白 10%，再按遮罩的压暗比例压暗，然后垫在工具条下面（外扩 6px 露出一圈模糊边）。
- 全部用我们自己手里的帧像素算，**不依赖 Windows 的合成器毛玻璃**（那套在不同版本上要么没有、要么拖慢截屏），所以不会出现「有的机器有毛玻璃、有的没有」。
- 冻结帧在一场遮罩会话里不变，这层只算一次（几十毫秒），之后每帧只是贴一张纹理。
- 工具条主条改成 82% 不透明，好让底下的毛玻璃透出来；「更多」弹层保持不透明（里面要看清文字）。
- 布局、快捷键、吸附、保存行为都不变。

## 0.1.31 · 2026-10-15

**设置页三处收尾**（见 HANDOFF 第 94 节）

- 保存页：「JPEG 质量」这一行始终占位，无损格式（png / bmp）时右侧显示「不适用（当前格式无损）」——切格式时下面的行不会再跳一下，也没有摆一个拖了没反应的假滑块。
- 关于页：「许可」行右侧补上「GNU GPL v3 或更新」，原来是空的。
- 字体页：「重新探测」按钮挪到输入框右边（控制区是右对齐排布，按钮原来跑到了左边）。
- 只动界面排版与文案，不涉及截图 / 保存 / OCR / 贴图的行为。

## 0.1.30 · 2026-10-15

**OCR 结果面板按设计稿对齐**（见 HANDOFF 第 49 节）

- 顶栏：标题 + 元信息胶囊（语言 / 行数 / 耗时）+ 右上「编辑全文 / 逐行对照 (L)」，原来的「复制文本 / 复制并关闭 / 关闭」三个按钮撤掉（Esc 关闭、Ctrl+Enter 复制并关闭）。
- 右列：每行「编号徽标 + 文本 + 复制」，鼠标悬停高亮、点击复制该行；列表下方加提示框。
- 左列：预览里每个文本块左上角画编号徽标，和右侧行号一一对应。
- 底栏：左边「识别 N 行，用时 M ms」，右边「重新识别」+「复制全部」（强调色实心，全面板唯一）。
- 修掉一个真问题：正文原来用「剩余高度」铺满，把底栏顶到面板外面（只有抓图能发现）；现在底栏稳定贴底，空结果也一样。

## 0.1.29 · 2026-10-15

**选区提示合成一个胶囊**（见 HANDOFF 第 48 节）

- 框选时选区上方的提示，从「左下角尺寸 + 右上角坐标」两个胶囊合成一个：「690 × 460　(430, 319)」，与设计稿一致。
- 胶囊整体上移 5px，不再压住左上角的控制点；圆角 4 → 6（对齐设计系统的输入框档位）。
- 只影响这一行提示的显示；选框、吸附、保存、标注行为都不变。

## 0.1.28 · 2026-10-15

**遮罩浮动工具条按设计稿一比一对齐**（见 HANDOFF 第 47 节）

- 分组改成「标注工具 | 颜色 · 线宽 · 更多 | 撤销 · 重做 | 完成」，按钮从 21 个收到 16 个，整条宽约 583px（设计稿 573）。
- 全条只有一个实心按钮「完成」（强调色，回车同效）；选中的工具从实心块改成「强调色淡底 + 强调色图标」。
- 保存 / 复制 / 贴图 / 识别文字 / 滚动截屏 收进「更多」弹层（快捷键写在标签里）；弹层原有的另存为 / 清空标注 / 重新截图 / 放大镜开关 / 窗口吸附 / 贴图不透明度 / 设置 / 退出截图都还在。
- 工具按钮的 tooltip 现在带数字键提示（例如「框选截图（数字键 1）」）；顺手修好「更多」弹层里 13 条文案没走翻译宏、英文界面一直显示中文的问题（英文条数 429 → 443）。
- 对截图、标注、贴图的实际行为没有影响。

## 0.1.27 · 2026-10-15

**设置窗口所有页按设计稿改完：快捷键 / 标注 / 滚动截屏 / 识别文字 / 贴图 / 截图历史 / 字体 / 诊断 / 关于，全部换成卡片 + 行**（见 HANDOFF 第 46 节）

- 每一行统一「左侧标签 + 灰色说明，右侧控件」，行高 52px、底部 1px 分隔线；开关、下拉、数值、按钮都换成同一套零件。
- 诊断页把每台显示器拆成一行（名字 / 分辨率与缩放 / 主屏标记）；关于页的「界面」行原来错写成捕获后端，已改回 egui / eframe（glow 渲染）。
- 英文界面补齐 84 条新文案、删掉 24 条死条目（其中一批文案原来根本没走翻译宏，英文界面里一直显示中文）；顺带修好 i18n 生成器一个一直没生效的坑：它把生成物写到了没人引用的文件里（详见 HANDOFF 第 46 节）。
- 对截图、贴图、OCR、滚动截屏的实际行为没有影响。

## 0.1.26 · 2026-10-14

**继续按设计稿改造设置页：截图页换成卡片 + 行**（见 HANDOFF 第 45 节）

* 「截图」页不再是一串原生复选框，改成和「通用」「保存」一致的行式布局：每行
  **标签 + 说明 + 右侧控件**、52px 行高、行间 1px 分隔线，捕获后端用统一样式的下拉框。
* 说明文字从"挤在标签里"拆成独立一行（例如「吸附到单个控件（按钮 / 输入框）」下面
  才是"走系统 UI Automation，老机器上可以关掉"），不再是一长串括号堆在一行里。
* 补齐这页新拆出来的 13 条英文翻译，删掉 4 条因为拆分而没人用的旧文案。

---

## 0.1.25 · 2026-10-04

**新应用图标（两套皮肤）+ 设置窗口换掉系统标题栏**（见 HANDOFF 第 44 节）

* **应用图标重做**：从「C 裁切角」换成你选定的「甘」形取景框，并且做成**两套皮肤**——
  深色主题用「曜夜紫」（深紫渐变底 + 霓虹青框），浅色主题用「薄荷奶白」（奶白底 + 薄荷青框）。
  主题一换，**任务栏、Alt+Tab、托盘**三处的图标一起换；浅色主题的强调色也从蓝改成薄荷青，
  不再是"图标是薄荷、控件是蓝"的割裂。
* **主题下拉改成皮肤名**：「跟随系统 / 曜夜紫（深色）/ 薄荷奶白（浅色）」，说明里写清
  "界面配色与图标皮肤一起换"。
* **窗口标题栏改自绘**：去掉系统那条白条，改成 36px 标题栏（应用标记 + 「Cuter」+
  右侧 ─/☐/✕），设置窗口 12 个页面统一；代价是没有系统装饰就得自己做八向缩放
  （贴边 6px 内拖拽改尺寸），也已经实现。
* **修掉设置窗口头部的问题**：「⋯」溢出菜单做成 32×32 幽灵按钮，并回到主按钮**右侧**、
  与卡片右边缘对齐（上一版它在主按钮左边，还是个没样式的空心方块）。
* 图标仍然由 `src/icon.rs` 在运行时绘制（托盘/标题栏/任务栏共用），`assets/cuter.ico`
  由同一份几何导出 7 个尺寸（16→256，113 KB）——**exe 里的图标与代码画的是同一张**
  （提取出来逐像素比对，最大通道差 0）。
* 顺带补齐 11 条缺失的英文翻译、删掉 5 条已经没人用的旧文案：i18n 的三项检查这轮才真正全绿。
* **修掉一个只在"系统浅色 + 配置深色"时出现的拼盘 bug**：设置窗口是独立的 eframe 视口、
  拿到的是**另一个 App 实例**，根实例里解析过的主题传不过来，于是窗口渲染成
  "白底蓝字 + 深色标题栏"（标题栏是我们自己画的所以是深的，面板底色走 egui 的 visuals
  所以是浅的）。现在设置窗口每帧按配置重新解析一次主题。实测对比：修复前深色截图是白底，
  修复后是正常的深色。同理，浅色 + 薄荷主题之前是"碰巧对"（跟随系统就是浅色）。

---

## 0.1.24 · 2026-10-04

**界面按设计系统 v1 重做（第一屏：设置窗口）**（见 HANDOFF 第 43 节）

* **整体配色换成"现代深色工具风"**：一个强调色（`#4C8DFF`），红/黄/绿只表语义；
  卡片 / 侧栏 / 输入框各有明确的一档颜色，不再靠"底色调亮 12%"估算；深色与浅色两套都更新。
* **设置窗口外壳重做**：侧栏 12 项分 4 组、每项带矢量图标、选中态是 accent/subtle 底 +
  左侧强调条；头部从"四行都在说我是 Cuter + 7 个按钮横铺"变成**页面标题 + 一句说明 +
  一个实心「开始截图」+「⋯」溢出菜单**；版本号移到侧栏底部。
* **通用页按稿落实**：52px 行结构（标签 + 说明 + 右侧控件、行间分隔线）、下拉框、
  自绘 18px 开关（egui 默认在深色下是"浅底浅勾"，几乎看不见）、状态行移到底栏。
* 修掉一个真 bug：托盘模式下根窗口隐藏时它的 `logic()` 不跑，导致设置窗口会一直用
  启动时那套（跟随系统的）颜色——系统浅色 + 配置深色时，窗口上半部分是浅色的。
* 其余 11 个设置页、OCR 面板、遮罩工具条、应用图标**还是旧样子**，下一轮继续。

---

## 0.1.23 · 2026-10-04

**面向用户的发布说明**（见 `docs/RELEASES.md`）

* 本版**没有产品行为变化**。
* 新增 `docs/RELEASES.md`：给下载页/更新提示用的说明——这是什么、装哪个（便携 vs 安装）、
  热键表、逐版更新（用用户能听懂的话）、以及**已知限制**（没有代码签名会被 SmartScreen 提示、
  只在单显示器上验证过、系统 OCR 的竖排限制、自动滚动对部分程序无效）。
* 配了两道防走偏：发布说明里出现的版本必须在 `CHANGELOG.md` 里存在；文档里引用的路径与
  HANDOFF 小节号必须真实存在。**都做过反向测试**（故意造一个不存在的版本/路径，确认被拦下）。

---

## 0.1.22 · 2026-10-04

**维护者手册：把 28 轮的经验收成一份能查的东西**（见 `docs/MAINTAINER.md`）

* 本版**没有产品行为变化**。
* 新增 `docs/MAINTAINER.md`：五分钟上手 / 不能破的 8 条规矩（每条都写了"为什么"和
  当初怎么发现的）/ 踩过的坑按「症状 → 判据 → 结论」组织 / 出问题先看哪里的索引 / 发布流程。
  它不重复逐轮流水，专治"新接手的人从哪读起"。
* 新增 `tools/docs/check_refs.py` 并接进提交门禁：把文档里的每个路径引用与
  "HANDOFF 第 N 节"都当成断言来检查（8 个文档、43 个小节）。文档腐烂是无声的——
  改个文件名、拆个小节，读者点进去就是空的。

---

## 0.1.21 · 2026-10-04

**开发流程：一条命令的提交门禁 + 一份能跑的 CI**（见 HANDOFF 第 42 节）

* 本版**没有产品行为变化**，改的都是「怎么保证下一版不出问题」。
* 新增 `tools/ci/check.ps1`：clippy（`-D warnings`）/ 287 个单测 / i18n 表完整性 /
  release 构建，四步各自计时，任何一步失败即非零退出；加 `-WithProbes` 再跑一遍桌面探针。
* 新增 `.github/workflows/ci.yml`：Windows runner 上跑无头的那几步。
  **桌面探针故意不在 CI 里**——它们要合成真实键鼠、创建真实窗口、读应用日志，
  需要交互式会话；一个静默跳过的探针比没有探针更糟。

---

## 0.1.20 · 2026-10-04

**贴图分组切走之后，纹理不再白占内存**（见 HANDOFF 第 41 节）

* 贴图纹理本来是惰性创建的；被分组切走或整体隐藏后，那些窗口根本不跑自己的 pass，
  但纹理还占着显存与内存。现在切走/隐藏时立刻释放（原始图还在，切回来重新上传）。
* 实测：贴 3 张 1920×1080 后切组，工作集 **222.0 → 146.9 MB（−75 MB）**，
  切回 **223.3 MB**（行为不变）。
* 新增 `pin.texture_budget_mb`（默认 256，夹 32~4096）：纹理总量超了就用托盘通知提醒一次。
  **只提醒，不降质、不拒绝新贴图** —— 把用户的图偷偷缩小是把工具的问题变成用户的损失。

---

## 0.1.19 · 2026-10-04

**自动滚动模式：不用自己滚，程序替你滚**（见 HANDOFF 第 40 节）

* 滚动截屏时按 `A`（或点面板按钮），程序自己合成滚轮事件往下推，
  判定「到底了」就自己停下（连续 3 帧画面没变化），也能随时按 `A` 停。
* 默认**关**：它会先把光标移到选区中央再发滚轮（鼠标会跳一下），
  而且部分程序不理会合成滚轮。`scroll.auto_scroll` 只是新会话的初始值。
* 用 `SendInput`（不是 `PostMessage`）：后者现代程序大多不认。
* 停机判据做成了可单测的状态机（5 个单测）：连续 N 帧没变化 / 到长度上限 /
  转发满 400 次（自保，绝不无限灌事件）；中间拼上一帧就重置计数。
* 新探针 `scroll_auto_e2e.ps1`：300 行长文档，实测**转发 35 次滚轮、长图 4141 像素后自己停下**；
  输入被环境吞掉时以 exit 2 (SKIPPED) 退出，不算通过。

---

## 0.1.18 · 2026-10-04

**一条命令跑完全部端到端探针**（见 HANDOFF 第 39 节）

* 新增 `tools/probe/run_all.ps1`：自动发现所有 `*_e2e.ps1` / `*_probe.ps1`，
  逐个单独进程跑（互不干扰、各自超时），最后打一张表。
  支持 `-Only pin` 过滤、`-Quick` 跳过慢的；0=PASS / 2=SKIPPED（不算失败但明写）/ 其它=FAIL，
  有 FAIL 就非零退出，可直接挂 CI。
* 顺带把"遮罩关闭后还要不要释放纹理"量清了：冻结帧与纹理本来就跟着遮罩释放
  （143.3 → 90.3 MB），残留的 +11 MB 工作集来自 GL 驱动与 egui 的内部缓存，
  没有可做的动作——于是这条从路线图里划掉，而不是写一段"看起来在释放"的代码。
* 本文件这一版没有改任何产品行为，只有工具与文档。

---

## 0.1.17 · 2026-10-04

**没窗口要画时把界面字体卸掉：工作集 82 → 56 MB**（见 HANDOFF 第 38 节）

* 第 0.1.7 节只解决了"字体第一次装载"，开过一次设置窗口之后那 18.8 MB 就再也不还了。
  现在只要"没有任何窗口要画字"持续满 2 秒，就把字体从 egui 里卸掉并释放字节。
* 实测：纯托盘 57.3 MB → 设置窗口打开 **82.1 MB** → 关窗 8 秒后 **55.8 MB**（−26.3 MB）。
  私有内存不回落（堆页保持提交），两个数字都记在文档里。
* 代价：下次画界面重装一次，实测 29 ms。
* 重新装载后中文渲染已逐字截图确认；顺带修掉 `perf_probe` 里"用 Esc 关窗"（不依赖焦点才对）。

---

## 0.1.16 · 2026-10-04

**文件名模板更好用 + 贴图图片圆角**（见 HANDOFF 第 37 节）

* 文件名模板新增两个占位符：**`{monitor}`**（截图所在显示器序号）与
  **`{app}`**（按热键时前台程序的进程名，例如 `Code`、`chrome`）。
  `{app}` 是在按下热键那一刻记下来的——等保存时前台已经是我们的遮罩了。
* **贴图图片裁成圆角**（`pin.rounded_corners`，默认开，设置 → 贴图里可关）：
  阴影早就是圆角、图片还是直角会露出来。半径按图片短边自适应，边缘做了抗锯齿。
* 验证是**像素级**的：探针 `pin_rounded_probe.ps1` 把纯红图贴上去，比四角与中心的颜色——
  开=四角透出桌面、关=四角与中心同色（反向那一半才证明开关不是装饰）。

---

## 0.1.15 · 2026-10-04

**托盘气泡通知 + 把"进度"本身弄准**（见 HANDOFF 第 36 节）

* **托盘当"能关的通知"用**：启动驻留托盘时提示一次热键（"装完了不知道按什么"是这类工具
  最常见的抱怨），每次成功保存后提示文件名——遮罩这时已经关掉，气泡是唯一能告诉他
  "存哪儿了"的方式。`general.show_tray_notifications`（默认开，设置 → 通用里可关）。
  `tray-icon` 没有气泡接口，所以自己注册一个隐藏辅助图标当宿主，现有托盘实现没动。
* **`docs/roadmap.md` 与实现对齐**：把 11 处"早就做完但还挂着 ☐"的条目（控件级吸附、
  拖拽落盘、OCR 双向联动、冷启动、字体按需装载…）打勾/去重，剩余未完成项收敛到 12 条，
  并逐条写明卡在哪（证书 / HTTP 端点 / 双屏硬件 / 更新源）。
* **新增本文件 `CHANGELOG.md`**：按版本倒序记用户能感知的变化与实测数字。

⚠️ 如实说明：**本开发机看不到气泡**——用可见图标做的对照实验同样不显示（API 却返回成功），
说明这台机器整体抑制托盘通知。探针断言的是"API 是否被接受 + 开关是否真的生效"，
视觉确认留给你在自己的机器上看。

---

## 0.1.14 · 2026-10-04

**托盘待命时不再长期占用 GPU**（见 HANDOFF 第 35 节）

* 病灶：`logic()` 结尾一句无条件的 `request_repaint_after(120 ms)`（来自"热键靠轮询"的年代），
  让托盘待命时每秒仍出 8 帧，每帧清屏 + 交换缓冲 → 任务管理器里常驻 0.6% GPU。
* 现在心跳分两档：有视口/遮罩/捕获在忙时 120 ms，待命时 1000 ms；处理过托盘/热键命令后
  1.5 秒内用 `wake` 顶帧，让贴图这类延迟视口及时落地。
* **实测 GPU 均值 0.734% → 0.079%（降 9.3 倍）**，峰值 0.773% → 0.080%。
* 受控 A/B 两轮证明这一档不影响热键延迟（1000 ms：403/394 ms；120 ms：378/386 ms，差异在噪声内）。
* 新探针 `tools/probe/idle_gpu_probe.ps1` 把这条钉住（计数器不可用时明确 SKIPPED）。

## 0.1.13 · 2026-10-04

**启动耗时摊开给用户看**（见 HANDOFF 第 34 节）

* 程序现在从**进程创建**开始打七个阶段的时间线（`GetProcessTimes`，不是从 `main()` 起算），
  设置 → 诊断里直接显示「启动耗时（进程创建 → 第一帧）」。
* 实测中位：进程创建→我们的初始化 221 ms、eframe 窗口+GL 上下文 +126 ms、
  托盘 + 7 个全局热键 +1 ms、第一帧 +16 ms，**合计 364 ms**。
* 结论：不值得再压——同机对照 `cmd /c exit` 都要 1172 ms，而我们的 exe 走 `--help`
  热态只要 85 ms。真正会毁掉"看起来很快"的是杀软扫描（可到秒级）。
* 试过 `vsync: false`：eframe 0.36 已无此字段；`depth/stencil/multisampling` 默认本来就是 0。
* `latency_probe.ps1` 现在会断言启动时间线存在且数值合理。

## 0.1.12 · 2026-10-03

**滚动截屏可以往回（往上）滚**（见 HANDOFF 第 33 节）

* 以前往回滚只会提示「只支持向下滚动」，现在同样拼接；回到已拍过的区间不会重复。
  实现是画布两侧的 `head_room` / `tail_room` 余量。
* 顺带修掉一个真 bug：切到横向之后每一帧都被丢掉（帧没转置），
  症状是"横向长图只涨过切换那一次就不动了"。
* 四个单测**逐像素**与真值比对；`scroll_e2e` 加了反向阶段，实测 840×1140、与基准偏差 0.000。

## 0.1.11 · 2026-10-03

**界面多语言（简体中文 / English）**（见 HANDOFF 第 31 节）

* 282 条界面文案全部可切，设置 → 通用 → 语言里即时生效，不用重启；
  `general.language = auto / zh-CN / en-US`（`auto` 跟随系统）。
* 用「中文原文当键」：查不到就回落中文，所以界面永远不会变成空白或 `???`。
* 四个测试兜住完整性（每个 `tr!` 有译文、没有死条目、表按运行时字符串排序、占位符个数一致）；
  探针 `i18n_e2e.ps1` 用英文进程截图并断言日志里 `i18n-missing` 为 0 条。
* 工具链在 `tools/i18n/`（含一份踩坑 README）。

## 0.1.10 · 2026-10-03

**OCR 结果可以「文本 ↔ 位置」双向对照**（见 HANDOFF 第 30 节）

* 结果面板分「编辑全文 / 逐行对照 (L)」两态：鼠标指哪一行、图上就高亮哪一块；
  在图上点某个框，右边就落到对应那一行并滚动过去。
* 联动只放在只读的逐行列表里——可编辑文本会让行号与文本块失配。
* 补上了 OCR 链路的**第一个端到端探针** `ocr_linkage_e2e.ps1`。

## 0.1.9 · 2026-10-03

**横向滚动截屏，方向自动判定**（见 HANDOFF 第 29 节）

* 网页、表格、长代码行横着滚也能拼；用户滚哪边程序就往哪边拼，不用选方向。
* 实现是「每帧转置 → 复用纵向那套匹配/接缝/上限」，出入口各转置一次。
* 探针：`scroll_horizontal_e2e.ps1`（760×320 vs 选区 700×320）+ `scroll_e2e.ps1` 回归。
* 顺带修掉一个从 0.1.8 起就没人跑坏的纵向探针（控件级吸附默认开启后，拖选区的边缘被吸附）。

## 0.1.8 · 2026-10-02

**控件级吸附（UI Automation）**（见 HANDOFF 第 28 节）

* 鼠标停在按钮/输入框上，高亮会精确贴合那个控件；点一下就选中它。
  窗口空白处仍然吸整窗，按住 Alt 可临时关掉，`capture.snap_controls` 可以整体关。
* 关键坑：`ElementFromPoint` 只会返回**我们自己的遮罩**（最上层全屏窗口），
  所以走的是「自己按 z 序找底下那个窗口 + 逐层下潜 UIA 树」。
* 探针 `control_snap_e2e.ps1`：点按钮 = 275×80（与实际控件逐像素一致）、
  点空白 = 682×516（DWM 扩展边框）、关掉开关回到整窗。

## 0.1.7 · 2026-10-02

**托盘常驻内存 86 → 57 MB**（见 HANDOFF 第 27 节）

* 托盘待命时根本不需要界面字体，于是改成**按需装载**：托盘常驻
  **工作集 86.0 → 57.2 MB、私有 48.9 → 28.6 MB**（少读一份 18.8 MB 的 msyh.ttc）。
* 代价：第一次真的要画界面时多 22 ms，整个进程只付一次。
* 设置页与遮罩的文字已肉眼确认正常（没变成方框）。

## 0.1.6 · 2026-10-02

**贴图可以拖进别的程序**（见 HANDOFF 第 26 节）

* 贴图上 **Ctrl+左键拖动** 或 **中键拖动** → 拖进资源管理器 / 微信 / 浏览器。
  实现是 OLE 拖放 + shell 数据对象（自带 CF_HDROP），贴图先落成临时 PNG（超一天自动清）。
* 顺带修掉「贴图动作一按就自锁死」的老 bug（`match lock(x).foo()` 让 MutexGuard 活到 match 结束）。
* 探针 `pin_drag_out_e2e.ps1`：另一个进程的真 `IDropTarget` 两个手势都收到拖放。

## 0.1.5 · 2026-10-02

**「按热键 → 遮罩出现」从 ~250 ms 压到 ~116 ms**（见 HANDOFF 第 25 节）

* 托盘模式下 eframe 会把重绘节流到 ~100 ms，而遮罩要两帧才画出来 →
  等首帧期间每帧戳一次 `UiWake::wake`，帧间隔从 ~125 ms 降到 ~17 ms。
* 实测中位 GDI 156 ms / DXGI 116 ms（上一轮是 251 / 235 ms）。
* 顺带否决了一条"常驻复用遮罩窗口"的优化路线（eframe 对不可见 deferred 视口直接不跑 pass）。

## 0.1.4 · 2026-10-02

**DXGI 桌面复制捕获后端**（见 HANDOFF 第 23 节）

* 新增 `capture.backend = "gdi" | "dxgi"`（默认仍是 `gdi`）。
* 实测本机 1920×1080 整屏 **11~15 ms** vs GDI 42~107 ms（约 4 倍），
  区域 960×540 **4.5 ms** vs 21~26 ms，**逐像素平均偏差 0.00**。
* 拿不到 duplication（RDP、被别的录屏占用）时自动回退 GDI 并说明原因。

## 0.1.3 · 2026-09-30

**贴图分组**（见 HANDOFF 第 22 节）

* `pin.groups`（1-9，默认 2）+ `pin.active_group` 持久化；
  **Alt+H** 隐藏/显示当前组、**Alt+G** 切下一组，托盘菜单与设置页都有入口。
* 可见性靠"不声明视口"实现（`Visible(false)` 对每帧重新声明的视口不生效）。
* 探针 `pin_groups_e2e.ps1`：1 → 0 → 1 → 1 → 0 → 1，六步全绿。

## 0.1.2 · 2026-09-30

**设置界面重做**（Win11 风格，见 HANDOFF 第 21 节）

* 左侧分类导航 + 右侧卡片：通用 / 快捷键 / 截图 / 保存 / 标注 / 贴图 / 识别文字 /
  滚动截屏 / 截图历史 / 字体 / 诊断 / 关于。

## 0.1.1 · 2026-09-30

**用户实测反馈那一轮**（见 HANDOFF 第 20 节）

* 默认工具从「矩形」改成「选择」；选区内拖动改成「重新框选」（Ctrl+拖动才是移动）；
  工具选项弹窗按当前工具显示内容并写回配置。
* 端到端探针用「应用真正保存下来的 PNG 尺寸」当判据。

## 0.1.0 · 2026-09-11 ~ 09-29

**M1 核心链路 → M5 商用化基础**

* M1：三层 workspace、位图容器、整型几何、GDI 捕获、Per-Monitor-V2 DPI、
  全屏冻结遮罩、放大镜+取色、九种标注工具、CPU 栅格化、撤销/重做、工具条、
  剪贴板/保存/贴图、托盘+热键+设置+诊断、无界面 CLI、单测与真实截屏冒烟。
* M2：窗口边缘/中线吸附（含按住 Alt 临时关闭）、`Ctrl+R` 复原选区、区域记忆、
  贴图透明度/穿透/置顶/阴影、原生「另存为」、把设置里的「假开关」全部接上。
* M3：OCR（系统自带 `Windows.Media.Ocr`，零下载零打包，跑在独立 MTA 线程上）、
  结果面板、滚动截屏（亮度签名匹配 + 粘性页头 + 逐像素单测）。
* M5：单实例守卫、双击不留控制台黑窗、日志落盘与 panic 提示框、配置原子写入、
  exe 资源（版本+图标）、便携版 zip（打包后自解压验证）、Inno Setup 安装包、
  截图历史、开机自启开关、句柄/GDI 增长回归（120 次截图零增长）。

---

## 关于「还没做的」（2026-12-19 更正）

旧版这里留着 0.1.15 时期的 12 条待办表，其中“OCR 在线引擎、自动更新检查、托盘气泡通知、
图片圆角、自动滚动模式、纹理释放”早已分别在 0.1.44/0.1.47 及更早的版本交付，继续把这批
旧条目称为“还没做”与上文各版本记录冲突，因此删除旧表。“CI 化探针”则是有意不放进托管
CI（需要交互桌面，见 0.1.21），仍由真机运行 `tools/probe/run_all.ps1`。

当前仍未实现或仍受外部条件限制的能力见 `docs/roadmap.md` 的“还没做”；已经确认的限制和
验证边界见 `README.md` 的“已知限制”。历史版本节保留当时的记录，不代表今天的完成状态。
