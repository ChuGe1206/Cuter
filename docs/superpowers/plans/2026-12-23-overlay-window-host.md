# Overlay Window Host Migration Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 将 Cuter 全屏截图遮罩从 eframe deferred viewport 迁到“预建/借用原生根窗口”的专用呈现路径，采用 prime → commit → reveal → focus，保留 0.1.79 稳定性。

**Architecture:** 0.1.79 证明 eframe deferred child viewport 会停在重绘链外，而 0.1.78 的外部 WM_PAINT 帧泵会饿死它。本计划先做一个可回退的“root-as-overlay”呈现层：设置窗口的 eframe 根窗口已存在且有 GL 上下文；截图时隐藏设置内容、保存几何，把根窗口在 **DWM cloak 下**准备成物理像素满屏、topmost、ppp=1 的遮罩表面，在根 `ui` 里直接跑 `Overlay::ui`，首帧完成后取消 cloak，再瞬时 +32ms 确认焦点。结束后恢复原设置几何/标题/层级/可见性。不创建新窗口，不发任何后台 WM_PAINT。

**Tech Stack:** Rust, eframe 0.36/egui 0.36/glow, windows crate（DwmSetWindowAttribute/DWMWA_CLOAK、SetWindowPos/SetForegroundWindow、GetWindowRect）。

**Spec:** `docs/ARCHITECTURE-REVIEW.md` §0–§5、`docs/BUG-AUDIT.md` CUTER-037/039/040/041。

## Global Constraints

- 不恢复 `RepaintPump`，不向任何自有窗口发周期性 WM_PAINT。
- 不改变现有交付语义（Copy/Save/SaveAs/Pin/Ocr/ScrollCapture/Recapture/OpenSettings/Cancel）。
- 不丢失：框选、标注、文字输入、放大镜/取色器、吸附、工具栏、右键取消、Ctrl+R 复原。
- 失败时保留原 deferred overlay 路径可回退（按阶段 A/B 开关或保留函数）。
- Windows only 是本项目主目标；非 Windows 不引入编译错误。

## Review Focus

- 根窗口被当遮罩后 **设置窗口几何必须恢复**（多显示器/负坐标、窗口最大化?、最小尺寸），不能留在全屏。
- 设置窗原本可见、不可见、托盘模式、从遮罩“重新截图”、在遮罩“打开设置” 五种退出路径。
- `ppp=1.0` 与恢复 `zoom_factor=1.0` 的时机；首帧之前必须已用 1.0 绘制，否则会再次出现首帧缩放跳变。
- DWM cloak 不可用/失败时不能把空白或旧设置窗口暴露给用户。
- 根窗口原 `WS_CAPTION`/命中测试/标题和任务栏外观：遮罩期间不能拖动窗口/让标题栏抢输入；恢复后拖动缩放仍正常。
- 不饿死绘制：只靠 eframe 自身事件循环/可见根窗口，不自造帧泵。

---

### Task 1: Host presentation state machine + pure tests

**Files:** Create `crates/cuter-app/src/overlay_host.rs`; modify `crates/cuter-app/src/main.rs` (mod overlay_host) 或 `lib.rs`。

**Interfaces:**
- `pub struct SavedRootGeometry { pub left:i32,top:i32,right:i32,bottom:i32 }`
- `pub enum RootOverlayPhase { Hidden, Preparing, Cloaked, Revealed, Restoring }`
- `pub fn overlay_window_commands(bounds: Rect) -> Vec<ViewportCommand>` / pure state transitions tested headless.

- [ ] Test: geometry/power state transitions and commands use physical bounds at ppp1.
- [ ] Implement state machine + unit tests (no live HWND).
- [ ] Run `cargo test -p cuter-app overlay_host:: --locked`, expect green.

### Task 2: Root-as-overlay path (shadow behind existing deferred path)

**Files:** `crates/cuter-app/src/app.rs` (CuterApp fields, logic, ui, open_overlay, drain_overlay_results), `crates/cuter-app/src/desktop.rs` (Win32 helpers).

- [ ] Add `overlay_on_root: bool`, `overlay_root_saved: Option<Rect>`, `overlay_root_cloaked: bool`, `overlay_root_painted: bool`, `overlay_root_restore_visible: bool`.
- [ ] Add desktop helpers `cloak_window(title,bool)`, `set_topmost(title,bool)`, `save_window_rect(title)`, `restore_window_rect(title,rect)`.
- [ ] In `open_overlay`: build Overlay, don't declare child viewport; save settings geometry at request start, apply title/position/size/topmost and ppp=1, cloak+show root, root ui draws Overlay.
- [ ] In `CuterApp::ui`: if `overlay_on_root && overlay.is_some()` → poll pointer, call `Overlay::ui`; on result push to overlay_results; set `overlay_root_painted=true`; return before settings UI.
- [ ] In `logic`: when `overlay_root_painted && cloaked` → uncloak, set phase Revealed, focus immediate+32ms.
- [ ] In `drain_overlay_results`: hide/restore root title/geometry/topmost, ppp=1.0, cloak on restore if needed, show settings if originally visible else hide; clean flags.
- [ ] Keep old deferred code path temporarily feature-gated (env `CUTER_OVERLAY_DEFERRED=1` or const) for rollback until Task 4.

### Task 3: Root-state edge paths

- [ ] `needs_hide_delay`/`own_window_on_screen`/title detection must not treat active root overlay as settings window or wait forever.
- [ ] `show_settings_window` after overlay, `OpenSettings`, `Recapture`, `Ctrl+R`, right-click cancel, result actions all restore correctly.
- [ ] `enforce_start_hidden`/`set_control_visible` must not hide overlay root while overlay active.
- [ ] Tray menu and other auxiliary child viewports: hide/restore unchanged.

### Task 4: Tests + real regression + switch default

- [ ] Unit tests for state machine and geometry restoration; `cargo test --workspace`; clippy.
- [ ] Isolated real desktop: `--capture` + Alt+C hotkey; first frame; no cloak blank; select/drag/Enter/Esc; repeat/second screenshot; from settings visible; multiline text/IME; toolbar popup; clipboard.
- [ ] Verify frame cadence via `CUTER_LOG=trace` (no WM_PAINT pumps; root visible) and process Responding.
- [ ] If root-as-overlay has unfixable boundary, revert to deferred path and record Ruling; otherwise make default and remove/disable old deferred overlay path (Task 5).

### Task 5: Cleanup/deferred overlay removal, docs, release

- [ ] Remove overlay child viewport/geometry-fix paths no longer used (dead code warnings).
- [ ] Update CHANGELOG/RELEASES/README/HANDOFF/BUG-AUDIT (new CUTER-042), version bump, package, hashes.
- [ ] Real desktop probes not available via CUA: document exact test logs and residual risks.

## Ledger

- Plan created 2026-12-23 after user "自己设立目标直到改造完成"; current stable baseline 0.1.80 (deferred overlay + focus confirmation).
