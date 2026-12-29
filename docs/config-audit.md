# 配置项 ↔ 代码作用点审计

> 为什么会有这份文档：本项目的硬约束之一是"设置里的开关必须真的生效"。而某个字段到底有没有被读，
> 靠读代码很容易看漏：`crates/cuter-core/src/config.rs` 里每个字段都长得一样，谁被用、谁只是占位，
> 只有把整个 workspace 搜一遍才知道。
>
> 这份表最早是 2026-09-28 那一轮全量审计的产物，2026-10-17（0.1.51）重写了一遍：
> 上一版把同一行复制了四遍、又把三个已经落地的字段写成"已删除"，与其继续打补丁不如按代码重新对一遍。

审计方法（可复现，在仓库根目录运行；本机 PATH 上的 `python` 可能是应用商店存根，
可用真实 Python 3.11+，或设置 `CUTER_PYTHON` 后调用它）：

```powershell
# 每个配置字段在 config.rs 之外被引用几次（0 = 没人读，脚本以 1 退出）
python tools\docs\audit_config.py

# cuter-core 里 app/ui 一个都没调用的 pub fn（看"core 内部也没人调"那一列）
python tools\docs\audit_config.py --api
```

> 2026-10-17 之前的版本是手写的 `Select-String` + `grep` 两条命令。它们会**误判**：
> 字段名出现在注释或文档里也算"有人读"，`check_update` 当年就是这样被算成生效的。
> 现在的脚本只统计 `config.rs` 之外的完整标识符出现次数，但**仍是文本计数，不是语义/AST
> 分析**：注释、文档、测试代码和同名标识符仍会计入，`--api` 也只按名字统计。因此非零/有
> 调用者只适合当线索，不能单独证明字段已接上或行为正确；最终仍须看代码作用点和真实进程证据。

---

## 1. 结论一览

| 分组 | 字段 | 状态与证据 |
|---|---|---|
| `general` | `theme` | 生效（`Auto` 真的读 `ctx.system_theme()`；`docs/design/DESIGN-SYSTEM.md` 有六张主题图） |
| `general` | `language` | 生效（启动时 `i18n::set_language`；`auto` 由 `desktop::system_language()` 探测；`i18n_e2e.ps1` + 四个单测兜住表完整性） |
| `general` | `start_in_tray` | 生效（0.1.9 修掉 eframe `post_rendering` 无条件显示根窗口；`single_instance_e2e.ps1` 实测窗口不可见。踩坑见 [HANDOFF 13.5](HANDOFF.md)） |
| `general` | `close_to_tray` | 生效（`handle_root_close`；`tray_close_e2e.ps1`） |
| `general` | `show_tray_notifications` | 生效（`TrayNotifier` + `Shell_NotifyIconW(NIM_MODIFY, NIF_INFO)`；`tray_notify_e2e.ps1` 双向：开→`delivered=True`，关→一条日志都没有） |
| `general` | `autostart` | 生效（`desktop::reconcile_autostart` → `HKCU\...\Run\Cuter`；`autostart_e2e.ps1` 四种情形，含"不许动别人写的项"） |
| `general` | `check_update` | 生效（0.1.47；`update_check_e2e.ps1` 现为六种情形 A–F：有新版本 / 关掉不发请求 / 地址留空不发请求 / 真实 https 不挂死 / 24 小时节流 / 跳过版本仍查但不提示） |
| `general` | `update_endpoint` | 生效（0.1.47；留空＝不检查，探针情形 C 证明一个字节都不发） |
| `general` | `skipped_version` | 生效（0.1.69；“关于”页跳过/不再跳过，`sanitize` 去空白；`update_check_e2e.ps1` 情形 F 验证仍会查但状态栏不推送） |
| `general` | `last_update_check` | 生效（0.1.69；仅成功结果写入，自动检查距上次成功 ≥24 小时才发请求，手点不受限；配置 `sanitize` 将负数夹为 0；探针情形 E） |
| `hotkeys` | 9 项 | 生效（`desktop::Hotkeys::apply` 注册/注销；`toggle_pins` 的默认值从 `Shift+F3` 改成 `Alt+H` 是因为前者被本机常驻的截图类程序占着） |
| `capture` | `backend` | 生效（`desktop_capture_with`；启动时后台预热 DXGI，建不起来回退 GDI；`dxgi_backend_e2e.ps1` + 忽略测试 `dxgi_vs_gdi`） |
| `capture` | `snap_controls` | 生效（`overlay::control_snap_rect` → `uia::control_at`；`control_snap_e2e.ps1` 用存出来的 PNG 尺寸验证） |
| `capture` | `hide_own_windows` | 生效（`hide_all_windows`；`hide_own_windows_e2e.ps1` 像素级验证） |
| `capture` | `include_cursor` / `delay_ms` / `remember_last_region` / `last_region` / `show_magnifier` / `auto_detect_windows` / `play_sound` | 生效（`decorate_shot` / `advance_request` / `remember_region` / 遮罩还原 / `overlay.rs` / `MessageBeep`） |
| `annotate` | 9 项 | 生效（`AnnotateSettings::from_config`；`undo_limit` → `Doc::set_undo_limit`；`text_font` → `fonts::setup`） |
| `annotate` | 遮罩里改的样式 | 生效（`Overlay::take_style_change()` 旁路上报 → `apply_tool_style` 写回配置） |
| `save` | `dir` / `format` / `filename_pattern` / `auto_copy` / `auto_save` / `ask_path_on_save` / `reveal_after_save` / `quality` | 生效（`deliver` / `next_save_name` / `image_format()` → `with_quality`） |
| `pin` | `opacity` / `click_through` / `border` / `always_on_top` / `initial_scale` / `wheel_zoom` / `zoom_within_window` / `shadow` / `texture_budget_mb` | 生效（`Pin::new` / `zoom_by` / `desired_window_size` / `paint_shadow` / `warn_if_pin_textures_over_budget`） |
| `pin` | `rounded_corners` | 生效（`Pin::texture()` 上传前 `Frame::rounded_corners`；`pin_rounded_probe.ps1` 像素验证开/关） |
| `pin` | `groups` / `active_group` | 生效（`pin_should_show` 决定视口声明；`pin_groups_e2e.ps1` 六步全绿） |
| `ocr` | `engine` / `languages` / `auto_after_capture` / `auto_copy` / `paragraph` | 生效（`recognize_frame`；`languages` 的第一项交给 `WindowsOcr::new`） |
| `ocr` | `http_endpoint` / `min_score` | 生效（0.1.44 接通在线引擎：自写 HTTP + base64 + JSON，零新依赖；`ocr_http_e2e.ps1` + `tools/probe/fake_ocr_server.py`，含斜框 `?rotate=1` 与竖排 `?vertical=1`） |
| `scroll` | `auto_scroll` / `auto_stall_frames` | 生效（`scroll_worker` 按 `AutoScrollTracker` 的判定合成滚轮；`scroll_auto_e2e.ps1` 实测转发 35 次、长图 2413 像素后自己停） |
| `scroll` | `interval_ms` / `min_offset` / `max_offset` / `max_height` | 生效（采集线程间隔、`MatchOptions`；`max_height` 是**长度上限**——纵向＝高度、横向＝宽度，方向由 `DirectedStitcher` 自动判定，0.1.50 起横拼可用） |
| `history` | `limit` / `thumb_width` | 生效（`HistoryStore::add` 写盘并按 `limit` 淘汰；`thumb_width` 决定缩略图尺寸/缓存键；0.1.71 起还通过 `HistoryStore::apply_limit` 在启动、重新启用或调低 `limit` 时立即收敛磁盘旧图；`history_e2e.ps1` 逐字节比对 + 淘汰 + 关闭后不写盘） |

默认模式在最近一次只读运行中退出 0，末尾打印 **「所有字段都有读者。」**；这表示每个被它
扫到的名字都至少出现过一次，不表示表中每一项的行为已被验证。2026-12-19 收尾时只读运行
`--api` 会列出 `cuter-core` 全部 `pub fn` 及 app/ui 零调用者（收尾时一次只读运行是 160 个中
37 个；多数有 core 内部调用，脚本始终退出 0，也不会给出“全部 pub fn 都有调用者”的断言；
数字随源码改动变化，以实际输出为准）。
脚本现已只审计面向用户的配置结构体；此前它还会把 `NameContext`、`LocalTime`、`Recovery` 等
内部结构体一并列出，那不是配置项。

### 0.1.71 行为补充（不新增配置字段）

* **历史张数上限会立即收敛**：`HistoryStore::apply_limit(limit)` 把已有记录截到最多 `limit`
  条（0 表示全部淘汰），先原子保存新清单，成功后才删除被淘汰的原图/缩略图并提交内存；清单
  写失败时旧文件与内存条目保持原样。程序在启动（历史启用时）、在历史设置里调低张数或重新
  启用历史时调用它。`limit = 0` 关闭历史新增时，旧记录仍保留供查看/手动清空，不假装已自动
  删除；相关单测见 `crates/cuter-core/src/history.rs` 的 `apply_limit_*`。
* **更新清单的下载地址只接受安全协议**：`general.update_endpoint` 管“去哪里取版本清单”；
  清单里的 `url` 是另一字段，0.1.71 起 `UpdateManifest::parse` 先拒绝控制字符，再对非空
  `url` 要求能通过 `split_url`（只允许 `http://`/`https://`；拒绝本地路径、UNC、`file:`、
  `javascript:` 等会被 shell 解释的目标，局域网明文 http 仍支持）。校验发生在交给浏览器/
  explorer 打开之前，对应单测在 `crates/cuter-core/src/update.rs`；不依赖桌面探针。
* **日志运行中按大小滚动，且跨进程安全**：日志不是配置项，但属于持久化契约。
  `crates/cuter-app/src/logging.rs` 的 `RollingFile` 在单进程内按写入量达到 2 MiB 时滚动
  （最多保留 `cuter.log`、`.1`、`.2` 共3份），滚动时先关句柄再重开；启动时也检查阈值，旋转失败
  不覆盖旧备份、下次写入可重试。0.1.73 起用按目录哈希命名的互斥体串行化同会话的多个进程，
  每次写入在跨进程锁内重新打开当前 base 并关闭，旧句柄不再写到被改名的 `.1`（APP-082）。

0.1.72 继续加固了持久化边界：配置/历史损坏备份改用非覆盖唯一文件，原子写使用唯一临时文件并在
Windows 并发替换冲突时有限重试（不改变任何配置字段含义）；更多菜单里的贴图不透明度对本次贴图生效，
不持久化改配置默认。详见 `docs/BUG-AUDIT.md` 的 CORE-102/105、UI-052。

0.1.73 还收口了 IPC 同类型连续请求的计数（命名信号量）、滚动采集取消的 unpark/join 与 stop 复检、
像素撤销 256 MiB 预算、滚动上一帧签名缓存、英文顶栏/窄屏工具条自适应与真实显示器矩形接入；均不改配置字段。

0.1.74 修复用户实机截图反馈的界面与焦点回归（弹窗宽度反馈环、托盘 hover 活动帧、设置滚动裁切、
侧栏 hover 对比度、设置窗可见时再截图的根窗口焦点抢占）；0.1.75 补上托盘 hover 首帧 velocity=0
与子视口未点名重绘；0.1.76 改为 GetCursorPos 轮询覆盖 hover + 16ms 自驱重绘，并重设计托盘/More 菜单、
修复吸附行重叠和不透明度显示；0.1.77 改用不依赖 CURSOR_SHOWING 的直接 GetCursorPos 轮询，并用
GetAsyncKeyState 驱动遮罩框选，修正工具条灰边/选区光标/开场闪暗；0.1.78 把控件级吸附的 UIA 移到后台
线程、修正遮罩首帧 ppp 尺寸、加透明遮罩；0.1.79 回退帧泵修复卡死；0.1.80 加遮罩焦点确认重试；
0.1.81 遮罩默认借用预建根窗口呈现（可 `CUTER_OVERLAY_DEFERRED=1` 回退）；0.1.82 root-host
首帧前装载字体、并让异步吸附原地沿用上次控件矩形。0.1.83 按 code-standards 完成 fmt 基线、
公共 API 文档与 CI 门禁配置。0.1.84 重做紧凑托盘 root-host 菜单、修 CI 门禁并拆分规范存量；
0.1.85 完成全 workspace 非测试函数长度/bool 位置参数与 unsafe SAFETY 注释收口；0.1.86 修 More 弹层光标；
0.1.87 修连续 Alt+C 多轮启动截图；0.1.88 历史 UI/删除即时、禁全屏、贴图透明与右键图像处理；
0.1.89 修阴影/透明度、右键抖动、历史内边距/重复标题、颜色圆角；0.1.90 根 GL 配置透明 + 分页菜单；
0.1.91 默认关闭贴图投影留白与旧配置迁移；0.1.92 贴图右键改原生独立 TrackPopupMenu，不再改变窗口；
0.1.93 OCR UI 重做 + 右键取消选区同步清理标注/马赛克；0.1.94 去掉截断标签手动tooltip叠加 + 鼠标重选清旧标注；
0.1.95 MSVC CRT 静态链接，发布 exe 不再依赖 VC++ 动态运行库，打包脚本增加动态CRT导入门禁；
0.1.96 GL上下文panic自动重启托盘 + 安装版双标记数据统一安装目录/迁移/卸载清理；
0.1.97 电源守护：休眠前退出旧GL进程、唤醒后重建全新托盘实例，避免唤醒后WGL make_current panic。
均不新增/删除配置字段，也不改变持久化格式。

**验证口径（0.1.97，2026-12-29）**：`cargo test --workspace` 为 **505 passed / 0 failed /
11 ignored**（ignored 是需要交互桌面/外网/模态框的既有测试，不是通过）；本轮没有批量运行
32 条桌面探针，不能据上表探针名声称它们已全绿。验收细节以 `docs/BUG-AUDIT.md` 的验收记录与
`docs/HANDOFF.md` 第95–121节为准。

---

## 2. 删掉的字段

按「没做的能力不给开关」的约定删除。它们既没有实现、也没有任何界面入口，
留着只会让人以为配置生效：

| 字段 | 曾经声称的能力 | 去哪了 |
|---|---|---|
| `ocr.model_dir` | 给"自带模型的引擎"预留的模型目录 | 2026-10-17（0.1.51）删除：系统 OCR 与在线接口都不需要模型文件，`resolved_model_dir()` 从未被调用 |

同一轮还删掉 8 个没有任何调用者的 `pub fn`（`geom.rs` 的 `to_f32` / `to_point` /
`local_to_global` / `global_to_local` / `bounding`、`config.rs` 的 `is_region_effect` /
`stroke_rgba`、`ocr/http_ocr.rs` 的 `with_timeout`）。它们都是"看起来有用、
其实一次都没被调用"的预留 API，`cargo clippy -D warnings` 抓不到（`pub` 项不会报 dead_code）。

**向后兼容**：删字段是安全的——`Config` 没有 `deny_unknown_fields`，
老配置里的键会被 serde 安静忽略。这一条有回归测试守着：
`config.rs::unknown_general_keys_are_ignored`（配置损坏永不导致启动失败是本项目的承诺）。

---

## 3. 现在没有"未实现但保留"的字段了

2026-09-28 那一版这里列着三个 `ocr` 字段（`min_score` / `model_dir` / `http_endpoint`），
理由都是"在线 HTTP OCR 引擎还没做"。0.1.44 接通在线引擎后前两个里的
`min_score`、`http_endpoint` 变成真的生效；`model_dir` 在 0.1.51 删除。
**如果以后又要加"预留字段"，请先读第 5 节第 4 条：先去路线图登记，不要加字段。**

---

## 4. 新加字段时的检查清单

1. 字段要有默认值，并加入 `Config::sanitize`（越界值夹取，手动编辑配置也不会崩）
2. 在 `app.rs::paint_control` 的某个 `section_*` 里给它一个控件，**并且**在代码里找到唯一的作用点
3. 跑一遍 `python tools\docs\audit_config.py`，确认引用次数不是 0
4. 如果这个作用点是"以后再做"，那就**先不要加字段**，去路线图里登记
5. 在这个文件里补一行，状态列写清楚证据（探针名 / 测试名）
6. **字段从"未实现"变成"已实现"时，回来改这一行**——过期的审计表比没有更危险，
   它给人一种"已经查过"的错觉（0.1.51 就是为此重写了整张表，见 HANDOFF 第 72 节）

---

## 5. ⚠️ 这张表的边界：它只能证明"有人读"，不能证明"行为对"

本表是**静态**审计的产物（搜字段名的消费者）。第二轮立刻撞上了它的盲区：
`start_in_tray` 明明有一个看起来完全合理的作用点（`main.rs` 里的
`ViewportBuilder::with_visible(!start_in_tray …)`），却**根本没有生效** ——
因为 eframe 画完第一帧之后会无条件把根窗口显示出来，把那个选项盖掉。

所以第 4 节之后还有一条，**只有它能给"生效"这两个字背书**：

> 用真实进程验证这条连线（点一下、发一次 `WM_CLOSE`、量一次窗口可见性），
> 把证据（命令 + 输出）写进提交信息或 HANDOFF。
> 凡是"只读代码就判定生效"的条目，状态列里写「代码路径成立，未实测」。

现在的实测手段（`tools/probe/run_all.ps1 -Quick` 当前会跑 26 条探针；全量为 32 条）：
`tray_close_e2e.ps1` / `single_instance_e2e.ps1` / `autostart_e2e.ps1` /
`hide_own_windows_e2e.ps1` / `tray_notify_e2e.ps1` /
`update_check_e2e.ps1` / `ocr_http_e2e.ps1` / `scroll_auto_e2e.ps1` /
`scroll_horizontal_e2e.ps1` / `control_snap_e2e.ps1` / `dxgi_backend_e2e.ps1` /
`pin_rounded_probe.ps1` / `pin_groups_e2e.ps1` / `history_e2e.ps1` 等。
