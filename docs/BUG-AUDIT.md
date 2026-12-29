# Cuter 全量缺陷审计记录（0.1.70 基线 → 0.1.72）

> 审计基线：`develop` 分支 `421746c`（v0.1.70，2026-10-22 发布）。
> 审计日期：2026-12-19。
> 范围：`crates/cuter-core`、`crates/cuter-ui`、`crates/cuter-app` 全部 Rust 源码与构建脚本；
> `README.md`、`CHANGELOG.md`、`docs/HANDOFF.md`、`docs/MAINTAINER.md`、`docs/roadmap.md`、
> `docs/RELEASES.md`、`docs/config-audit.md`、`docs/design/*.md`、`tools/ci`、`tools/docs`、`tools/i18n`、
> `tools/probe/*.ps1`。
>
> 下文行号均指**审计基线（未修改的 0.1.70）**，用于复查和对照；修复后的位置以函数名为准。
> 状态分为：`已修复`（本轮改代码并有回归测试/构建验证）、`部分修复`（根因链已修一部分，余项明确）、
> `待后续`（已确认但本轮未改）、`待定`（受环境/产品决策影响）。

## 1. 方法与结论

1. 按文件完整阅读源码及内联测试，而不是只做关键词搜索；对 7 个边界领域分别复核调用链和宿主接线。
2. 基线环境曾因缺少 MSVC 链接器而无法运行 `cargo test`。本轮在用户授权下补齐了**便携 MinGW-w64**
   与 GNU 宿主 Rust 工具链用于本地验证；它们位于仓库外，不改变仓库的 Windows 发布目标。
3. 主要风险不集中在“算法很难”的地方，而在四个长期存在的模式：
   - **跨层单位/坐标/状态契约没有单一来源**：贴图物理像素 vs egui 点、主屏 DPI vs 每窗口 DPI、
     `snap_resize` 的边位移 vs 调用方整矩形平移、`self.pin_group` vs `config.pin.active_group`。
   - **只在启动时做一次的事被当成持续有效**：日志滚动、捕获后端选择、视口初始几何、配置/历史校验。
   - **对远程/磁盘输入缺少硬边界**：HTTP chunked 在 `str` 上按字节切片、JSON 无递归上限、更新 URL
     直接交给 `explorer.exe`、损坏历史 index 被当成空历史并在新写入时覆盖旧图。
   - **验证门禁会假绿**：`check.ps1` 的 i18n 步骤无条件归零退出码且前置文件缺失；多处文档写“已全绿”。
4. 最影响用户的截图正确性问题：
   - 反向滚动遇固定页头（sticky）把页头再插一次，真正新行丢失；
   - 达到长度上限截断时 append/prepend 取错行段，出现永久缺行后定格；
   - 拉伸吸附把整块选区平移，拖右边却移动左边；
   - 反向滚动后空白检测/切片用错区间；
   - 贴图拖动后一缩放就回到创建位置；隐藏/切组后再出现时回到旧几何。
5. 最影响可用性的交互问题：
   - 滚动面板把“空格暂停”实现成“完成并关闭”；
   - 默认 Select 下在已有选区内按下即破坏旧选区，双击确认失效或确认错窗口；
   - 小选区控制点按枚举顺序而非最近距离命中；
   - 贴图 Ctrl+滚轮不透明度、中键恢复 100%、Ctrl+O 识别均按了没反应或几乎不触发；
   - 主题明暗基座取反、右键菜单撑窗尺寸算成增量、负坐标屏幕 panic。

## 2. 严重（P0/P1）问题详录

### CUTER-001 · HTTP chunked 响应可能 panic 或损毁中文 · P1

- **位置**：`crates/cuter-core/src/ocr/http_ocr.rs`（`post`、`split_response`、`dechunk`，基线 84-90、
  167-207）；`update.rs` 211-212 同样受影响。
- **触发**：服务端用 `Transfer-Encoding: chunked` 返回中文 JSON，chunk 边界落在 UTF-8 多字节字符中间。
- **后果**：`from_utf8_lossy` 先把跨 chunk 字符拆成替换符；`dechunk` 再在 `str` 上用 wire 字节数执行
  `&tail[..size]`。非字符边界直接 panic；release `panic=abort` 下是远程可触发的整进程终止；
  OCR 后台线程 panic 则会让 `ocr_busy` 永久为 true。
- **根因**：HTTP 分帧（字节）与已解码文本（UTF-8）两种表示混用，并且先解码后解块。
- **修复**：新增按字节解析的 `split_response_bytes`，完整解块/校验 CRLF 后才把正文解码；OCR 与
  update 走字节接口，旧 `split_response(&str)` 保留兼容包装。
- **状态**：已修复。

### CUTER-002 · JSON 递归无深度上限，远程输入可栈溢出 · P1

- **位置**：`crates/cuter-core/src/ocr/json.rs` 111-181（`value`/`object`/`array`）。
- **触发**：OCR 接口或更新清单返回 `[[[[…`（数十万层，远小于 8 MiB / 1 MiB 上限）。
- **后果**：递归下降耗尽线程栈，Rust 栈溢出是进程级 abort；不能靠 `Result` 捕获。
- **根因**：只有总字节数上限，没有嵌套深度上限。
- **修复**：`value(depth)` 传递深度并设上限，超限返回带位置 `Err`；补超深数组回归测试。
- **状态**：已修复。

### CUTER-003 · 反向滚动前插取的是 sticky 页头而不是新内容 · P1

- **位置**：`crates/cuter-core/src/scroll.rs` 446-476（`prepend`），447-452 的空白判定同步受影响；
  `sticky_rows` 已在 `MatchResult` 中算出却未参与切片。
- **触发**：向上滚回，`find_vertical_offset(&next,&self.last)` 命中且 `reverse.sticky_rows = s > 0`，
  且实际有新行要前插。
- **后果**：`next.data()[..head]` 插入的是顶部 sticky 行，重复页头；真正新露出的
  `next[s..s+added]` 丢失/错位。若页头是纯色，空白检测还会把真实滚动判成 `NoMatch`。
- **根因**：前向追加天然从帧底取新行避开 sticky；反向路径照搬“取顶部行”而忘记 sticky 偏移。
- **修复方向**：空白检测和切片都加上 `sticky_rows`；本轮由 core 审计修复并补像素断言测试。
- **状态**：已修复。

### CUTER-004 · 达长度上限截断时 append/prepend 取错行段，长图永久缺行 · P1

- **位置**：`crates/cuter-core/src/scroll.rs` 402-427、449-472。
- **触发**：`added > room`，例如上限 250、画布 240、新露出 20 行、只能追加 10 行。
- **后果**：append 取 `next[h-append..h]`（帧底部 10 行），正确应取紧邻重叠区的
  `next[h-added..h-added+append]`；前插取帧最顶部而不是紧邻旧画布顶端的 `next[added-prepend..added]`。
  中间形成永久缺口，截断后 `is_full` 使后续帧全部 `TooTall`。现有测试只断言高度不超限，不校验像素。
- **修复方向**：按实际 `added` 定位紧邻画布的重叠边界，再截取 `append/prepend` 行；补逐像素回归。
- **状态**：已修复。

### CUTER-005 · 拉伸吸附把“移动边位移”当整矩形平移，对边也被移动 · P1

- **位置**：`crates/cuter-ui/src/snap.rs` 204-235（`snap_resize` 返回单一 delta）；
  `crates/cuter-ui/src/overlay.rs` 847-858 用 `rect.translate(delta)`。
- **触发**：拖右边到 403，最近参考线 400，delta=-3。
- **后果**：期望 100..400，实际 97..400，整个选区滑走且尺寸错误；拖角两轴同时错。
- **根因**：snap 只对 moving 边算吸附，返回的却是“平移量”语义；调用方按整矩形消费。
- **修复方向**：overlay 按 moving 边逐边应用 delta，不能 translate 整矩形；补结果矩形测试。
- **状态**：已修复。

### CUTER-006 · DXGI ACCESS_LOST 后永不重建，捕获持续失败 · P1

- **位置**：`crates/cuter-core/src/capture/dxgi.rs` 58-78、285-340；`windows_dxgi.rs` 24-27；
  `app.rs` 698-707、2171-2174。
- **触发**：改分辨率/旋转/多屏拓扑、锁屏切换用户、独占全屏使 `AcquireNextFrame` 返回
  `DXGI_ERROR_ACCESS_LOST`。
- **后果**：只置 `has_content=false` 并返回 `Unsupported`，`primed` 仍 true，失效的 duplication/staging
  从不重建；上层只建一次 DXGI 且捕获出错不回退 GDI，截图/滚动持续失败。
- **根因**：注释承诺的“下次重建”没有实现。
- **修复方向**：在锁内重建输出/设备，或让上层丢弃并在不可恢复时回退 GDI；需真机/多屏验证，本轮先登记。
- **状态**：待后续。

### CUTER-007 · DXGI 不支持旋转显示器，竖屏/倒置屏可黑帧或方向错 · P1

- **位置**：`dxgi.rs` 134-151（用旋转后的 DesktopCoordinates 建 staging）、174、312、366-375。
- **触发**：任意显示器设 90°/180°/270°。
- **后果**：桌面复制表面是未旋转的原始像素，staging 尺寸/拷贝与旋转后坐标不一致；`CopyResource`
  无返回值也未检查，可能全黑、花屏或上下颠倒。
- **修复方向**：读取 `DXGI_OUTPUT_DESC.Rotation`，用未旋转尺寸 staging，Map 后按角度旋转/翻转。
- **状态**：待后续（缺旋转显示器真机验证）。

### CUTER-008 · DXGI 只覆盖部分输出仍返回 Ok，缺失显示器被当纯黑 · P1

- **位置**：`dxgi.rs` 114-172、196-205、232-252；`windows_dxgi.rs` 53-66。
- **触发**：多显卡/混合输出中某适配器或输出建立失败，但至少一个成功。
- **后果**：`grab` 分配全零 target，仅覆盖 touched 输出却返回成功；`from_bgrx` 把透明零变不透明纯黑。
  用户得到缺屏/黑块截图，OCR 丢内容，上层不知道要回退 GDI。
- **修复方向**：任一应连接输出失败即让整体 `Unavailable` 回退；`grab` 校验请求范围被完全覆盖。
- **状态**：待后续。

### CUTER-009 · 遮罩已有选区时按下内区就破坏选区，双击确认失效/错窗 · P1

- **位置**：`crates/cuter-ui/src/overlay.rs` 696-719、753-764、810-816、826-835、957-980；默认工具 Select。
- **触发**：已有选区、Select、不按 Ctrl，在选区内单击或双击第一下。
- **后果**：按下帧立刻 `Create(anchor..pos)` 写旧选区为退化矩形，松手 <4 清空；第二下 `inside_selection`
  为假，双击不确认或改确认悬停窗口，导致复制/保存错图。
- **根因**：注释假定“移动后才覆盖旧选区”，实际按下帧就写入；click-selects-window 对已有选区无条件替换。
- **修复方向**：未移动超过 CLICK_SLOP 前不写 selection，按下时保留旧选区；已有选区内不点选窗口；
  双击判定在任何改写前完成。
- **状态**：已修复。

### CUTER-010 · 滚动面板把空格键实现为“完成”而不是“暂停/继续” · P1

- **位置**：`crates/cuter-ui/src/scroll_panel.rs` 90-104（102-103）、193-201；`ScrollAction::TogglePause`
  定义却没有生产点，宿主 `app.rs` 3648-3658 的处理永远不可达。
- **触发**：采集时按面板提示“空格 暂停/继续”。
- **后果**：立即 Finish，保存/复制部分长图并关闭，用户丢失继续滚动机会；暂停完全无入口。
- **修复方向**：Enter→Finish，Space→TogglePause，更新固化了错误行为的测试，补暂停按钮。
- **状态**：已修复。

### CUTER-011 · 贴图隐藏/切组/被截图抑制后，拖动或缩放过的窗口回到创建几何 · P1

- **位置**：`crates/cuter-app/src/app.rs` 2394-2422、2434-2566、3020-3055、958-998；
  `PinEntry.builder` 保存的是初始位置/尺寸。
- **触发**：贴图拖动或缩放后按 Alt+H、Alt+G/切组、或默认 hide_own_windows=true 做一次截图。
- **后果**：不再声明 deferred viewport 即销毁原生窗口；再显示用初始 builder 重建，而 `GeometryFix.settled`
  仍 true 不再校正，贴图回到创建点/旧尺寸，Pin.scale 却保留，显示裁切错位。
- **修复方向**：拖动/缩放后回写实际几何，隐藏前保存、再显示按最新几何重建并 reset GeometryFix。
- **状态**：已修复。

### CUTER-012 · 截图后恢复主窗口可见性用静态 start_in_tray，产生两类相反故障 · P1

- **位置**：`app.rs` 1538-1547（`restore_control`）、2011-2017、1515-1521、6475。
- **触发 A**：默认 start_in_tray=false，点 X 退托盘后再截图，或 `--capture` 启动；
  **触发 B**：start_in_tray=true 的用户从托盘打开设置后按热键截图。
- **后果**：A 每次截完弹出设置窗；B 截图后把原本打开的设置窗吞掉。两者都与用户预期相反。
- **根因**：把“启动时默认隐藏”当“截图前是否可见”，没有保存截图前的 control_visible。
- **修复方向**：隐藏前记录 `was_visible`，finish 只恢复此前可见的窗口。
- **状态**：已修复。

### CUTER-013 · 贴图拖动后再缩放会弹回创建位置 · P1

- **位置**：`app.rs` 2437-2442、2507-2531、984-1022、3026-3029；`pin.rs` 807-810 用系统 StartDrag 移动，
  772/781/839 的 Resize 常传 `at: None`。
- **触发**：把贴图从 A 拖到 B，再滚轮缩放或拖右/下边。
- **后果**：Resize 只更新尺寸不更新 `GeometryFix.target_pos`；apply_geometry_fix 见 outer=B != target=A，
  发 `OuterPosition(A)`，贴图瞬移回创建点。
- **修复方向**：Resize 分支用当前 outer_rect.min 更新 target_pos，或 Pin 检测窗口移动立即同步。
- **状态**：已修复。

### CUTER-014 · OCR 结果窗口标题栏 X 无响应 · P1

- **位置**：`app.rs` 2570-2593（OCR 视口闭包无 `close_requested`），对照历史 2687-2689 已处理。
- **触发**：点 OCR 窗口右上角 ×。
- **后果**：eframe 非 ROOT 视口只发 CloseRequested、不自动销毁，应用不处理就无效；宿主仍每帧声明。
- **修复方向**：OCR 视口开始检查 close_requested 并推 `OcrAction::Close`。
- **状态**：已修复。

### CUTER-015 · “截图前隐藏本程序窗口”漏掉 OCR/历史/滚动/托盘菜单 · P1

- **位置**：`app.rs` 1515-1536（hide_all_windows 只 root/pins/overlay）、2048-2065、2075-2078。
- **触发**：打开 OCR、历史、滚动控制窗或托盘菜单后按 Alt+C；该开关默认开。
- **后果**：隐藏自身窗口后这些面板仍会被冻进截图或 OCR 输入；滚动控制窗被拍进去还可能污染结果。
- **修复方向**：把所有自家顶层 viewport 纳入隐藏/等待可见性判据，或明确修改选项覆盖范围（推荐前者）。
- **状态**：已修复（截图隐藏/等待覆盖四类辅助窗，状态保留；窗口自身几何未持久化）。

### CUTER-016 · 切换捕获后端运行时不生效，实际状态显示还永远报 GDI · P1

- **位置**：`app.rs` 1398-1403、1499-1503（只启动时建 DXGI slot）、2166-2178（with_capture_backend 只看
  slot 是否 Some）、4853-4856、6022-6027（当前实际后端调 `desktop_capture()` 固定 GDI）。
- **触发**：默认 GDI 启动后在设置切 DXGI（不重启），或 DXGI 启动后切回 GDI。
- **后果**：设置是假开关，实际用旧后端；界面“当前实际在用”的文案仍固定 GDI，误导排障。
- **修复方向**：with_capture_backend 必须同时看当前 config；切换触发构建/丢弃并刷新实际文案。
- **状态**：已修复。

### CUTER-017 · OCR“重试”后关闭窗口，后台完成会把它自动弹回来 · P1

- **位置**：`app.rs` 3234-3257（poll_ocr Done 无条件重建 panel/viewport）、3268-3271、3273-3283。
- **触发**：已有 OCR 结果，点重试，在完成前关闭窗口。
- **后果**：后台 Done 下一帧重新生成面板/视口，用户明确关掉的窗口弹回；旧结果还可能覆盖新截图。
- **修复方向**：OCR 请求 generation/取消标记，close 时作废在飞结果，只清 busy。
- **状态**：已修复。

### CUTER-018 · 更新清单 `url` 未校验协议即交 explorer，存在任意协议/本地路径执行面 · P1

- **位置**：`update.rs` 59-64 只 trim；`app.rs` 4351-4358、4385-4387
  `Command::new("explorer").arg(&url).spawn()`。
- **触发**：恶意/被控更新源返回较新版本清单，`url` 为 `\\attacker\share\x.exe`、`file:///`、本地 exe 或
  注册过的自定义协议；用户点“打开下载页”。
- **后果**：“下载页”可变成任意 shell 目标，绕过用户对网页链接的预期（执行取决于系统关联/策略）。
- **修复方向**：解析时只接受 http/https、非空 host、无控制字符/凭据，拒绝 file/javascript/本地/UNC；
  点击出口再次校验。http 自托管兼容保留但记录明文风险。
- **状态**：已修复。

### CUTER-019 · 并发/连续无 `--out` 的无界面截图在同一秒互相覆盖 · P1

- **位置**：`main.rs` 419-444；默认模板 `Cuter_{datetime}` 只到秒，`NameContext::minimal` 的 `{seq}` 恒 0。
- **触发**：同一秒跑两次 `cuter --full --copy`，或并行无界面命令。
- **后果**：同一路径，`Frame::save_as` 直接截断覆盖，第一张静默丢失，两个进程都退出 0。
- **修复方向**：无界面路径复用原子防冲突命名（create_new 占位/追加序号），不能只靠模板毫秒。
- **状态**：已修复。

### CUTER-020 · 滚动采集取消/完成后 worker 仍可能 push 并补发一次滚轮 · P1

- **位置**：`app.rs` 740-798（stop 只在循环头/部分分支检查）、779-795 自动滚动在锁外无复检；
  3614-3620 stop_scroll 只 store(true) 丢引用不 join；`scroll_panel.rs` Finish/Cancel 驱动。
- **触发**：worker 已抓帧未拿会话锁时用户 Finish/Cancel/关闭，或暂停后旧帧回来。
- **后果**：面板关闭、结果已交付后仍修改会话并向目标窗口补滚一次；取消不保证无后续副作用，
  Arc<Mutex<session>> 与整张小图/大图缓冲被睡眠线程继续持有。
- **修复方向**：grab 后/push 前/auto_scroll_step 前复检 stop；需要时锁内一致判断并唤醒 join worker。
- **状态**：已修复（park_timeout + stop 复检 + unpark/join；取消返回后不会再 push 或补发滚轮）。

### CUTER-021 · “更多”弹窗宽度每帧 +2px 并反馈到下一帧，最终撑满屏幕 · P1

- **来源**：用户 0.1.73 实机截图：截图中点开齿轮/“更多”后菜单由正常宽度逐渐变成横贯整个屏幕。
- **位置**：`toolbar.rs` 的 `popup_frame`（内边距 8×2 + 描边 1×2）、`target_popup_size`、
  `more_popup`/`color_popup`/`tool_options_popup` 的 `ui.set_width(size.x - 16.0)`。
- **根因**：`Area::response.rect` 实测的是含描边的外框（比 `set_width` 多 18px），代码只减 16px；
  下一帧把 2px 增量当成实测宽度又传回 `set_width`，持续放大直到屏幕上限。旧测试只跑两帧所以没发现。
- **修复**：新增 `POPUP_FRAME_CHROME = 18`，三个弹窗的宽度及 More 内部最大高度统一使用它；
  新增多帧指针移动回归：`more_popup_width_stays_stable_while_pointer_moves_over_it`。
- **状态**：已修复（0.1.74）。

### CUTER-022 · 托盘菜单 hover 高亮要等一会儿才出现 · P2

- **来源**：用户 0.1.73 截图：右键托盘菜单后移到“设置…”等条目，预选底色需等待才显示。
- **位置**：`app.rs` `logic()` 的 `busy` 条件、托盘菜单 deferred 视口闭包。
- **根因**：`busy` 漏了 `tray_menu_viewport.is_some()`，菜单打开后根视口仍退到 1→4 秒心跳；
  菜单视口首次指针移动后没有立刻获得下一帧重绘，hover（依赖命中测试稳定）就出现得明显滞后。
- **修复**：把托盘菜单纳入 `deferred_windows_need_frames`（保持 120ms 活动帧）；
  菜单视口在指针移动后主动 `request_repaint()`。0.1.74 用 `pointer.is_moving()` 判首帧，实测
  仍会延迟（见 CUTER-026），0.1.75 改为 `time_since_last_movement` + 根显式点名子视口重绘。
- **状态**：已修复（0.1.75 最终修复；0.1.74 的修复不完整）。

### CUTER-023 · 设置页滚动时行内容穿透固定标题/标题栏（穿模）· P1

- **来源**：用户 0.1.73 截图：快捷键页滚下去后，“框选截图”等行画到页面标题“快捷键”以及窗口标题栏上。
- **位置**：`app.rs` `settings_row()` 内 `ui.set_clip_rect(rect)`；设置页唯一的 `ScrollArea`。
- **根因**：egui 的 `Ui::set_clip_rect` 是替换而非取交；行内文字子 Ui 用自己的行矩形覆盖了
  ScrollArea 设置的视口裁切框，滚动偏移后行内容/控件直接画到视口外。
- **修复**：`row_clip_rect(parent_clip, row_rect)` 取父裁切框与行矩形的交后再设置；
  新增 headless 回归 `scrolled_settings_rows_are_clipped_to_the_scroll_viewport` 检查文字绘制的裁切 top。
- **状态**：已修复（0.1.74）。

### CUTER-024 · 设置侧栏其他菜单项的 hover 预选阴影太淡、像没响应 · P2

- **来源**：用户 0.1.73 文字反馈第四条：设置界面鼠标悬浮到其他菜单，预选阴影太淡，观感不舒服。
- **位置**：`app.rs` `nav_row()` 使用 `theme.surface_hover`；浅色 `surface_hover` 与侧栏
  `surface_sunken` 几乎同色（仅差约 4 级）。
- **修复**：`Theme` 增加独立的 `nav_hover`（深色蓝灰/浅色薄荷强调浅铺底，和侧栏底色通道差≥45）；
  hover 时文字提亮到 `on_surface`，选中态仍保留强调条+强调色文字区分。新增双主题对比度单测。
- **状态**：已修复（0.1.74）。

### CUTER-025 · 设置窗可见时再截图，遮罩虽出现但鼠标左右键/Esc 全部无效 · P1

- **来源**：用户 0.1.73 文字反馈第五条：从遮罩点进设置后，再继续截图整体卡在遮罩界面，
  无法完成/取消；置顶遮罩甚至盖住任务管理器，关闭不了程序。
- **位置**：`app.rs` `restore_control()`、`drain_overlay_results()` 的 `OverlayAction::OpenSettings` 分支、
  `begin_hiding_or_capture()` 的 `capture_restore_visible`。
- **根因（本轮修复引入的回归）**：截图前可见的根窗口在 `finish_capture` → `perform_capture` →
  `open_overlay` 后立刻被 `restore_control()` 恢复显示；遮罩是置顶的 active 窗口，根窗口恢复后
  抢走焦点/有父窗口层叠，输入落在不可交互的根窗口上，遮罩看起来仍置顶却收不到键盘鼠标。
  `OverlayAction::OpenSettings` 还只做 `Visible(true)`，没有像托盘入口那样还原最小化并给焦点。
- **修复**：只有没有活动遮罩/重截请求时才允许恢复根窗口；如结果仍是 Recapture 则继续等待下一轮。
  遮罩销毁收尾后统一用 `show_settings_window` 恢复（Visible+取消最小化+Focus）；
  从遮罩打开设置也改走同一入口；新遮罩显式 `ViewportCommand::Focus`。
  新增 `should_restore_root` 状态机单测覆盖“遮罩进行中不抢焦点/结束后恢复/未请求不恢复”。
- **状态**：已修复（0.1.74；建议真机再复跑“设置窗可见→Alt+C→Esc/完成”链路）。

### CUTER-026 · 0.1.74 托盘 hover 仍延迟 2–3 秒：首帧 velocity 为 0，根帧也不重绘子视口 · P1

- **来源**：用户 0.1.74 反馈“托盘还是存在两三秒的延迟”。
- **位置**：`app.rs` 托盘菜单 deferred 闭包里 `if input.pointer.is_moving() { request_repaint() }`；
  `logic()` 只对根 `request_repaint_after`，没有对托盘子视口点名重绘。
- **根因**：egui 0.36 的 `PointerState::velocity` 至少累计 3 帧位置历史才非零；
  指针从菜单外移入的第一帧 `is_moving()` 仍是 false。该条件不给第二次 hit-test 排帧，
  而根视口的活动帧只重绘自己、不会连带重绘子视口，指针停住后 hover 只能等下一条指针消息。
- **修复**：新增 `tray_pointer_needs_followup_frame`，用 `has_pointer()` +
  `time_since_last_movement() < 0.75s`（last_move_time 在第一帧 move 就被设置，直接可读），
  移动后短暂窗口内逐帧 request_repaint（稳定 0.75s 后停止，避免菜单常开 60fps）；
  同时 `logic()` 在托盘菜单打开时每帧 `ctx.request_repaint_of(tray_menu_viewport_id())`，
  让根的下一个活动帧也显式重绘子视口（最迟 120ms）。
- **回归**：app 单测复现“单次 PointerMoved 后 `is_moving()==false` 但 followup==true”；
  tray_panel 单测断言第一帧 move 就画出 accent_subtle 预选底色；另保留活动帧/状态机单测。
- **状态**：已修复（0.1.77 最终修复；0.1.74～0.1.76 的多次轮回合不足，见 CUTER-027/031）。

### CUTER-027 · 0.1.75 托盘菜单已显示但真实鼠标移动后 hover 仍延迟 2–3 秒 · P1

- **来源**：用户 0.1.75 实机反馈：“仍然有 2–3 秒延迟，菜单已显示但移动后阴影迟迟不亮。”
- **根因**：0.1.75 仍依赖 egui 的 `PointerState` 更新 hover；真实系统鼠标的移动事件在本机可迟到
  2–3 秒才进入子视口，而 `is_moving()/time_since_last_movement()`、父视口点名重绘都只在
  “事件已到”的前提下工作。需要绕过事件到达时序，直接读取系统光标位置。
- **修复**：托盘菜单打开期间（存活仅几秒）按 16ms 自驱 `request_repaint_after`；宿主每帧用
  `GetCursorPos`（`cursor_position()`）+ 当前窗口 `inner_rect`/ppp 计算菜单内逻辑坐标，作为
  `TrayPanelInput.hover_pointer` 覆盖 hover 命中（`rect.contains(pointer)`），不再依赖迟到的
  PointerMoved；点击仍走 egui 的正常事件。新增物理像素→窗口逻辑点换算单测与
  “没有任何 pointer 事件、仅靠宿主轮询坐标也能点亮 hover”的组件测试。
- **状态**：已修复（0.1.76 加入 GetCursorInfo 轮询；0.1.77 改用 GetCursorPos，见 CUTER-031）。

### CUTER-028 · More 弹层“窗口吸附”长文案与右侧勾选对勾重叠 · P1

- **来源**：用户 0.1.76 截图红框：整行文案“窗口吸附（Alt 临时关闭）”与右侧对勾压在一起。
- **根因**：`menu_row_with_check` 从 left+28 画完整长标签，再在 right-14 画对勾，没有为勾选区预留宽度；
  且长文案不能折行。窄屏/英文更长时更严重。
- **修复**：重做为两行开关项：左侧图标 + 标题 `tr!("窗口吸附")` + 第二行说明
  `tr!("按住 Alt 临时关闭")` / `tr!("已关闭")`，右侧是独立的 18pt 方形勾选框；
  标签裁切区止于勾选框左侧 10pt。新增渲染形状测试断言标题/说明的可见矩形不与勾选框相交，
  且弹窗内能找到 18×18 勾选框。
- **状态**：已修复（0.1.76）。

### CUTER-029 · “贴图不透明度”只有几乎看不见的默认滑轨和一个小圆点 · P2

- **来源**：用户 0.1.76 截图：不透明度行只看得到一个圆点，轨道/数值都不明显，不知道当前值。
- **根因**：复用默认 `egui::Slider` + `show_value(false)`，默认浅色轨道和弹层底几乎同色、无百分比。
- **修复**：改为自定义高对比控件：标题 + 右侧百分比（10%–100%）+ 4px 高对比轨道
  （`outline_strong` 底、`accent` 已填充段、带描边圆形手柄），整行可点击/拖动，悬停有浅底。
  范围仍保持产品约束 `0.1..=1.0`；新增轨道像素→不透明度映射单测。
- **状态**：已修复（0.1.76）。

### CUTER-030 · 托盘菜单与截图 More 设置弹层缺少统一现代层级（用户美化需求）· P3

- **来源**：用户 0.1.76：“托盘菜单的样式能否进行一下美化，设计更舒服一点”“截图整个设置窗口能否也进行整合美化”。
- **修复**：新增 `menu_style` 共用零件（30pt 行高、圆角 8 hover、分组小标题、细分隔线、右对齐键帽、
  方形勾选框）；托盘菜单重设计为 300pt 宽、图标 + 三组（截图/贴图/其他）+ 快捷键胶囊 + 顶部版本胶囊，
  hover 有强调浅底和左侧细条；More 设置弹层同步为 264pt 宽、图标 + 键帽（Ctrl+S/Ctrl+C/Ctrl+T/Ctrl+O/Alt+S/Esc）、
  两行窗口吸附开关、百分比不透明度滑杆与清晰分组。两处均保留浅色/深色主题。
- **回归**：工具栏弹窗宽度反馈/多帧稳定、More 全高不被 `default_area_size` 的 400pt 截断、
  吸附行文字与勾选框不相交、不透明度映射；托盘尺寸公式与 hover 覆盖测试同步更新。
- **状态**：已修复（0.1.76）。

### CUTER-031 · 0.1.76 托盘 hover 仍延迟：cursor_position 经 CURSOR_SHOWING 返回 None · P1

- **来源**：用户 0.1.76 实机反馈“托盘 hover 问题还有”。
- **根因**：0.1.76 虽然加了 GetCursorInfo 轮询，但用的是 `cursor_position()`；它要求
  `CURSORINFO.flags & CURSOR_SHOWING != 0`，当系统把光标标成不可见（触控板/自动化/某些输入法）时返回 `None`。
  于是 `hover_pointer` 也是 None，又退回会迟到 2–3 秒的 egui PointerMoved，轮询完全没生效。
- **修复**：`cuter-core::capture::cursor::pointer_position()` 直接 `GetCursorPos`（不需要光标可见/位图），
  托盘 hover、打开托盘菜单的定位、遮罩指针轮询都改用它；保留 cursor_position 给“包含光标截图”的位图路径。
  托盘菜单打开期间 16ms 自驱重绘 + hover_pointer 覆盖仍保留，并加 `tray-pointer` debug 日志方便诊断。
- **状态**：已修复（0.1.77；仍需要用户实机复验）。

### CUTER-032 · 启动截图立即拖动：丢按下后出现巨块/异常选区，2–3 秒后才正常 · P1

- **来源**：用户 0.1.76：“启动截图，立马开始鼠标选取截图区域会无响应一下，然后闪出来一大块选区，或选区异常
  （监听不全，不是自己想要的范围）。等待两三秒后选区才会正常。”
- **根因**：遮罩是全新的 deferred 窗口，创建+首帧约 140–200 ms；在用户环境里新窗口的鼠标事件还会迟到
  2–3 秒（与托盘 hover 同源）。`handle_pointer` 完全依赖 egui 的 PointerMoved/primary_pressed/released：
  最初的按下和移动丢掉，后续事件到达时只能从半途开始/把快速操作判成别的选区，于是出现异常范围。
- **修复**：宿主在遮罩视口闭包每帧用 `GetCursorPos` + `GetAsyncKeyState(VK_LBUTTON/VK_RBUTTON)` 取全局状态，
  调用 `Overlay::set_polled_pointer`；`Overlay::ui` 的 cursor 取轮询坐标；`handle_pointer` 用全局按键
  计算 pressed/released/secondary 边沿并在整个拖拽/释放期间使用轮询坐标（无轮询 API 的平台退回 egui 事件）；
  遮罩本身每帧 request_repaint，轮询按 60fps 生效。右击取消也使用轮询。
- **测试**：`global_button_polling_selects_even_when_egui_never_receives_pointer_events` 在完全没有
  PointerMoved/PointerButton 的 egui 输入下，用轮询 press/move/release 得到精确 200×160 选区且正确结束拖动。
- **状态**：已修复（0.1.77；需要用户实机复验）。

### CUTER-033 · 截图工具条外圈有一块灰色矩形“阴影” · P2

- **来源**：用户 0.1.76 截图红框：白色圆角工具条外多出一圈硬边灰底。实际不是 egui Shadow，而是
  `overlay.rs` 在工具条下垫的“冻结帧模糊 + 叠白”毛玻璃矩形 `panel = toolbar rect.expand(6.0)`；
  它只有直角，比圆角工具条大 12px，看起来就是阴影/灰底。
- **修复**：移除这层 `cuter-frost` 贴图垫层（`frost_texture` 保留给已有测试/其他用途）；工具条只保留自身
  圆角半透明 Frame。普通选择态截图不再出现灰色矩形外扩。
- **状态**：已修复（0.1.77）。

### CUTER-034 · 选区内悬停出现四向“移动图标” · P2

- **来源**：用户 0.1.76：“截图这个设置鼠标图案为啥是个移动的图标？”
- **根因**：`update_cursor_icon` 在 `ToolKind::Select` 且光标在选区内时设 `CursorIcon::Grab`；
  winit 0.30 在 Windows 把 Grab/Grabbing/Move 全部映射成 `IDC_SIZEALL`（四向箭头），用户还没拖动就看到移动图标。
- **修复**：悬停选区内改为 `CursorIcon::Default`（正常箭头）；只有实际 Drag::Move 进行中才用 Grabbing，
  控制点仍显示对应缩放箭头。新增测试验证悬停=Default、拖动中=Grabbing。
- **状态**：已修复（0.1.77）。

### CUTER-035 · 启动截图先整体闪暗，取消又闪回；期望未框选前保持原亮度 · P2

- **来源**：用户 0.1.76 第 5 条：希望像 Snipaste 一样，冻结画面先正常亮度，只有开始框选后选区外才变暗；
  Cuter 目前一开始就压暗全屏，取消时再恢复，明暗闪两次。
- **根因**：`Overlay::paint` 第 1 步无条件 `background.image(texture, screen, ..., DIM_TINT)`；
  没有选区时也先压暗，选区出现后再在原色重画选区内部。
- **修复**：`backdrop_tint(has_selection)`：没有选区时用 `Color32::WHITE`（原亮度），
  已有选区/拖拽超过点击容差形成选区后才用 DIM_TINT；选区内部照旧按原色重画。取消时若还没有选区，
  遮罩显示的就是原亮度，不再先暗再亮。
- **测试**：`no_selection_keeps_the_frozen_frame_bright_until_drag_starts`；现有指针拖拽测试保持通过。
- **状态**：已修复（0.1.77）。

### CUTER-036 · 0.1.77 仍卡约 2 秒：控件吸附把跨进程 UIA 放在 UI 线程同步跑 · P1

- **来源**：用户 0.1.77 反馈“截图和托盘就是会卡顿两秒左右才能正常进行操作”。
- **根因**：`Overlay::paint` 在还没有选区/未拖动时每帧调用 `hovered_snap_rect`；后者进
  `control_snap_rect` 后**在 UI 线程同步**调用 `cuter_core::capture::uia::control_at`。
  `ElementFromHandle / FindAll / CurrentBoundingRectangle` 都是跨进程 COM，没有超时；
  注释说“5~8ms”，本机实测普通窗口约 10~30ms、某次 227.3ms，Chromium/Electron 无障碍树
  初始化时可达数百 ms~数秒。调用期间 UI 线程既不能处理鼠标、也不能轮询光标/重绘，表现为
  “刚截图 2 秒没反应，随后突然蹦出大选区/选区跳变”。（台账 CORE-026 的“待后续”现在转正修复。）
- **修复**：`overlay.rs` 新增 `ControlWorker`（mpsc + 独立命名线程 `cuter-control-probe`）。
  `control_snap_rect` 只发请求、立刻返回；同一时刻最多一个 in-flight，结果回到下一帧再套用；
  结果未到先用窗口级吸附兜底。UI 线程不再调用任何 UIA。Overlay 丢弃时发送端断开，worker 退出。
- **测试**：`asynchronous_control_probe_returns_immediately_then_delivers_the_result`
  用“睡眠 250ms 的假 provider”确认轮询立即返回（<150ms）并随后正确收到控件矩形；
  之前同步路径不可能通过。肉眼/实机仍需复验，但架构阻塞点已移除。
- **状态**：已修复（0.1.78）；CORE-026 同步标为已修复。

### CUTER-037 · 遮罩第一帧其实被创建成 1.25 倍大小（2400×1350），随后才被 GeometryFix 缩回 · P1

- **来源**：顺着“卡 2 秒/闪烁/大选区”检查所有窗口几何日志发现；不是用户设置，所有 125% 屏幕都中招。
- **根因**：egui `set_pixels_per_point()`/`set_zoom_factor()` **下一次 pass 才生效**。
  `open_overlay` 同一帧调用它后立刻把物理 bounds 当逻辑点写进 `ViewportBuilder`；而 eframe
  创建子视口时仍按旧 zoom_factor/当前 ppp=1.25 解释 → winit 实际得到 2400×1350 窗口。
  第一 pass 才由 `GeometryFix` 发 `InnerSize(1920×1080)` 缩回去。于是刚显示的遮罩先被放大、
  再 resize 一次；这是肉眼“屏幕闪一下”和框选范围在头几帧异常的重要来源。
  0.1.77 与 0.1.78（未改前）孤立日志均复现：`内尺寸=[2400.0 1350.0] 目标=[1920.0 1080.0] 第1次`。
- **修复**：`open_overlay` 在调用 `set_pixels_per_point(1.0)` **之前**取 `creation_ppp`；
  `overlay_builder(bounds, creation_ppp)` 用 `bounds/creation_ppp` 填 `position/inner_size`，
  抵消 eframe 的 zoom_factor*系统缩放。0.1.78 复测第一 pass 日志已是
  `内尺寸=[1920.0 1080.0] 目标=[1920.0 1080.0] 第1次`；无需二次 resize。
- **测试**：`overlay_builder_uses_creation_ppp_so_the_first_frame_is_not_oversized`（1.25 与 1.0 两组）。
- **状态**：已修复（0.1.78）。

### CUTER-038 · 遮罩窗口创建→首帧之间先露出主题底色（浅色模式下白闪） · P2

- **来源**：用户“闪烁问题依旧存在、相比之前好一点”。0.1.77 只改了“无选区不压暗”，仍可能在
  窗口已显示、第一帧还没画时由 `clear_color` 用主题 surface 清屏；取消时也可能在回收帧闪一次底色。
- **修复**：`overlay_builder` 加 `with_transparent(true)`（eframe 0.36 明确保留 Windows 透明子视口）；
  `CuterApp::clear_color` 在 `overlay_viewport.is_some()` 时返回 `[0,0,0,0]`，让遮罩窗口从创建到
  首帧透出桌面/冻结帧；第一帧画上不透明冻结图后正常显示。其他窗口都自绘完整背景，不受影响。
- **验证**：isolated `--capture` 0.1.78 可正常显示冻结遮罩（截图核对），无创建失败/panic；
  透明窗口路径比 0.1.77 多一次真实首帧冒烟（仍无法录屏数闪，需要用户实机确认）。
- **状态**：已修复（0.1.78；需用户实机复验闪烁）。

### CUTER-039 · 交互视口依靠 eframe 自驱重绘：新遮罩/托盘菜单的下一帧可能断链 · P2（架构加固）

- **来源**：检查“2 秒才响应”时核对 eframe 事件循环；子视口 `request_repaint_after`/
  `window.request_redraw` 在 Windows 只对 visible 窗口派发，且“不可见/失焦/前台切换”会让
  新视口的下一帧不稳定。0.1.76/0.1.77 的托盘 hover 与遮罩全局按键轮询都建立“下一帧一定很快来”上，
  一旦断链，轮询逻辑再正确也无效。
- **0.1.78 尝试**：app 新增 `RepaintPump`：遮罩/托盘菜单打开期间，独立线程每 15ms 调
  `ctx.request_repaint_of(该视口)` + `wake.nudge()`；`overlay_pump` 随遮罩收尾丢弃，
  `tray_menu_pump` 在 `close_tray_menu` 丢弃，线程最多睡 15ms 后自然退出；设置窗/静置托盘不启动泵。
  这样全局 GetCursorPos/GetAsyncKeyState 轮询与控件 hover 不再依赖系统鼠标事件或 eframe 自驱链。
- **0.1.79 回退**：用户实测 0.1.78“开始截图会直接桌面卡死”。`CUTER_LOG=trace` 定位到
  `wake.nudge()` 每 15ms 给根窗口灌 `WM_PAINT`：根窗口 60fps 一直在绘制（pass 56→83），
  但被请求重绘的遮罩窗口 `WindowId(3804556)` 之后几秒都收不到 `RedrawRequested`/`WM_PAINT`
  （Windows 低优先级 WM_PAINT 被持续洪泛饿死）。遮罩只画了首帧→画面冻结、鼠标按下不进入 UI；
  去掉 `RepaintPump` 后同一 isolated/hotkey 测试里 UIA 每 ~200ms 连续刷新、真实拖动立即出现
  `遮罩按下/松开`。
- **教训/现状**：不能从后台线程高频给自有窗口灌 WM_PAINT；这不是正确的“帧泵”。0.1.79 已完全移除
  `RepaintPump`（见 CUTER-040），原有 egui 自驱重绘恢复。尚需“真正断链”的可复现实机证据后再设计
  合并请求，不再凭猜补泵。
- **状态**：待后续（0.1.78 帧泵方案已回退；不能再作为已修复计）。

### CUTER-040 · 0.1.78 截图会直接桌面卡死：宿主帧泵 WM_PAINT 洪泛饿死遮罩重绘 · P1（回归）

- **来源**：用户 0.1.78 实机反馈“这个版本开始截图会直接桌面卡死”。
- **根因**：CUTER-039 的 `RepaintPump` 每 15ms 调 `wake.nudge()`（`UiWake::wake_window`
  即 `PostMessageW(root, WM_PAINT)`），同时每 15ms `request_repaint_of(overlay)`。隔离实测
  0.1.78 遮罩只画最初几帧；0.1.79 诊断用 trace 抓到 root pass at 60fps 而 overlay WindowId
  没有 RedrawRequested 达数秒（以上 CUTER-039 引用）。最终用户只看到冻结图/桌面失去响应。
- **修复**：0.1.79 完全删除 `RepaintPump`、`overlay_pump`、`tray_menu_pump` 及所有泵日志；
  0.1.78 的异步 UIA、creation_ppp 首帧几何、透明遮罩保留。回归验证：debug 与 release 0.1.79
  在 real `--capture` / 真实 Alt+C 热键路径下，悬停控件探测持续刷新（约每 200ms），真实鼠标
  400,300→800,600 拖动立即记录 `遮罩按下/松开`，进程 Responding=true，窗口不再冻结。
- **状态**：已修复（0.1.79，回退 CUTER-039 的帧泵）。

### CUTER-041 · 首帧后焦点仍可能被排队输入/前台锁抢走（sniplite 启示的阶段 1）· P2

- **来源**：调研 sniplite `win_confirm_capture_focus`：首次 `SetForegroundWindow` 后，队列里的
  输入可能把前台交还给来源窗口；它用 32ms timer 再确认一次，而不在帧路径等待。
- **修复**：`desktop::UiWake::focus_window(title)` 只查本进程可见的 `Cuter 截图` 窗口，调用
  `SetForegroundWindow + SetFocus`；`apply_geometry_fix` 复位时除 `ViewportCommand::Focus`
  外立即调用一次，并起短命线程 32ms 后重试一次（不发送任何 WM_PAINT/重绘，不阻塞帧路径，
  不重演 CUTER-039 帧泵）。找不到窗口/前台锁拒绝时返回 false，只记 debug。
- **验证**：0.1.80 release isolated `--capture`（CUTER_LOG=debug）实测
  `遮罩焦点确认（立即）=true`、`（+32ms）=true`；随后真实鼠标拖动 400,300→800,600 正常。
  Windows 前台锁语义无法用 headless 单测断言，依赖真实交互回归。
- **状态**：已修复（0.1.80 阶段 1；完整预建原生窗口迁移见 `docs/ARCHITECTURE-REVIEW.md` §5，待后续）。

### CUTER-042 · 全屏遮罩迁出 eframe deferred viewport：改用预建的根窗口作为呈现层 · P1（阶段 2）

- **来源**：sniplite 调研后的阶段 2 目标。不得再用 eframe deferred child viewport 承载关键路径，
  也不能用 WM_PAINT 帧泵（CUTER-039/040 回归）。选择等效专用呈现层：**借用已经创建、已有 GL
  上下文的 eframe 根窗口**。
- **实现**：`open_overlay` 默认先保存根窗口物理几何，DWM cloak 后改标题 `Cuter 截图`、物理满屏、
  topmost；等 eframe 消费同帧的 `Visible(false)` 后下一 pass 再 show；遮罩 UI 直接在根 `ui`
  的遮罩分支里跑 `Overlay::ui`（不创建 deferred 视口）。首帧完成后取消 cloak 并立即/32ms 确认焦点。
  收尾时 cloak→恢复设置几何/标题/层级/WndProc→设置页首帧 ui 完成后再 uncloak。
  根窗口短暂接管 `WM_NCHITTEST`，退出时还原，避免屏幕上沿拖拽变成系统移动窗口。
  保留 `CUTER_OVERLAY_DEFERRED=1` 作为阶段 1 deferred 基线回退开关；`CUTER_OVERLAY_ROOT` 不再需要。
- **实测（0.1.81 release，默认路径）**：`--capture`：`已借用根窗口作为遮罩`，焦点立即/32ms=true；
  真实鼠标 400,300→800,600 `遮罩按下/松开`；Esc 后 `root-overlay 收尾` 且根窗口隐藏。
  `--about` 设置可见→Alt+C→拖选→Enter 复制：设置窗口恢复可见 `Cuter`、几何原样、Responding=true；
  More→设置… 真实点击也能从遮罩进入设置窗并 restore WndProc；Ctrl+T 贴图后 `Cuter 贴图` 窗口创建。
- **边界/未做**：完整真实托盘的 Alt+C、各类 Pin/OCR/Save、Recapture 的自动点击路径未全部自动化；
  托盘菜单仍走 deferred viewport（root 窗口 min-width 560pt > 面板300pt，硬借用会破坏设置最小宽度或
  需叠加 min-max 子类化；处置为保留 deferred，独立原生托盘窗口列后续）。不声称“所有窗口已迁完”，只完成
  遮罩主路径默认切换；CUTER-039（托盘/交互视口通用重绘可靠性）仍待后续。
- **状态**：已修复（0.1.81 遮罩 root-host 默认；带 deferred 回退开关）。

### CUTER-043 · 0.1.81 root-host 遮罩下工具条/More 菜单偶发整片「口」乱码（字体未装载竞态）· P1

- **来源**：用户 0.1.81：“刚才这块圈起来的菜单设置所有字符全变成了口乱码了。”
- **根因**：`needs_font()` 只检查 `overlay_viewport.is_some()`，没有算 `overlay_root`；
  0.1.81 root-host 不再有 overlay_viewport。托盘驻留启动（字体按需未装载）后的第一次截图，
  字体仍为 None，Overlay 用 egui 默认无中文字体 → 工具条/More 弹层所有中文成方框。
  此外 `Overlay::new` 在 `ensure_font` 之前构造，延迟到 declare_viewports 的装载
  也来不及给 Overlay 自己的 `font` clone 用。
- **修复**：`needs_font` 把 `overlay_root` 计入遮罩窗口；`open_overlay` 在 `Overlay::new` 之前
  `ensure_font(ctx)`。root-host 在 cloak 下绘制首帧，reveal 时字体已生效。
- **实测**：0.1.82 debug 从托盘启动 `--capture`（无设置窗预载字体）日志出现
  `界面字体已按需装载…（33 ms）`，随后才 `已借用根窗口作为遮罩`；0.1.81 同路径无该日志。
- **状态**：已修复（0.1.82）。

### CUTER-044 · 自动窗口吸附高亮不停闪烁（异步 UIA 刷新期间在窗口级/控件级之间来回跳）· P1

- **来源**：用户 0.1.81 实机截图状态：“自动窗口吸附会不停闪烁。”
- **根因**：0.1.78 把 UIA 改成后台 worker 后，`control_snap_rect` 在 `stale`（150ms）时
  把上一份控件矩形丢弃并返回 None，调用方退回窗口级吸附；后台结果很快回转又变成控件级。
  指针静止时也每 150ms 重复：窗口高亮 ↔ 控件高亮 → 视觉闪烁。偶尔 provider 返回 None
  又会从已有控件级降级。
- **修复**：原地指针在异步刷新期间**沿用上一份控件矩形**（`sticky_control_rect`）；
  同位置新结果偶发 None 时也不降级（`polled_control_rect`）；只有指针 moved>3px 才立即放弃旧矩形。
  新增单测覆盖 stationary/moved 与 incoming None/Some。
- **边界**：仍无法在 headless 验证真实 Chrome UIA 的每次返回；已消除“我们自己制造的
  窗口级↔控件级周期性交替”这个确定性来源。真实自动吸附闪烁需用户用 0.1.82 复验。
- **状态**：已修复（0.1.82；待实机复验）。

### CUTER-045 · 托盘菜单过大且 deferred 生命周期有延迟/焦点问题（0.1.84 重做）· P1

- **来源**：用户反馈“托盘重做吧，现在这个也确实太大了，而且也有问题。”
- **实现**：托盘菜单不再创建 deferred 子视口，不再使用 `tray_menu_viewport_builder`/旧闭包；宿主把已有根窗口
  在 DWM cloak 下借成菜单（Preparing→show→Cloaked→首帧 ui→Painted→uncloak+焦点→Revealed），10 个动作和快捷键保留。
  面板去掉品牌 header 与 3 个分组标题：300×436 → **248×306** 点；ROW_H 28→26、PAD 6→5、SEP_H 8→6、HINT_H 22→18。
  收尾恢复设置标题/几何/层级/原始 WndProc；设置原可见则恢复，否则隐藏；Capture/CaptureMonitor/Quit 保持隐藏。
  根窗口 builder min 240×300，设置页在 logic 动态守 560×416。删除旧字段/helper/闭包与 2 条死翻译。
- **实测（debug，125%）**：托盘窗口物理矩形 310×383（248×306 点）；日志 `托盘菜单首帧完成：reveal，焦点确认=true`；
  `--tray-menu`→Esc 后 tray=0 settings=0；真实点击“设置…”→OpenSettings 后设置根窗口恢复可见；
  先 `--about` 显示设置再第二实例 `--tray-menu`，Esc 后设置窗恢复（同 HWND 标题 Cuter）。
- **边界**：真实托盘图标右键打开时机未单独自动化（由 `--tray-menu`/第二实例路径覆盖）；仅验证 Esc/点击动作，
  失焦自动关闭未用真实外部点击自动化。
- **状态**：已修复（0.1.84）。

### CUTER-046 · 截图设置/More 弹层内鼠标显示截图十字线而非普通箭头 · P2

- **来源**：用户 0.1.86 前截图反馈“在截图设置这个小弹窗内，鼠标形状有问题”，截图显示 More 弹层上为十字准星。
- **根因**：`Overlay::update_cursor_icon` 只排除 `toolbar_rect(screen)`，未排除工具条弹层；Color/Width/More 三个 Area
  在工具条外，指针在选区内的弹层上仍落到 `ToolKind::Select => Crosshair`。
- **修复**：`ToolbarState.popup_rect` 记录每帧 `show_popups` 返回的真实外框；overlay 对工具条本体或 popup 区域设置
  `CursorIcon::Default`。覆盖取色、线宽/工具参数、More；不改点击/关闭/命中逻辑。
- **回归**：新增单测 `hovering_the_more_popup_uses_arrow_not_crosshair`（真实渲染弹层并取 popup.center() 断言 Default）。
- **状态**：已修复（0.1.86；用户已实机确认光标正常）。

### CUTER-047 · 多次按 Alt+C 会重复启动多轮截图 · P1

- **来源**：用户 0.1.87 前反馈“多次 alt+c 会启动多次截图，请检查逻辑”。
- **根因**：热键/托盘/设置按钮/IPC 用户入口直接 `begin_request`，在 request/pending 或 root-host/deferred 遮罩已活动时
  仍覆盖 request、重走隐藏与捕获；多次 Pressed 排队会被逐帧消费成多轮截图。
- **修复**：`CaptureMarkers`/`user_capture_busy`/`begin_user_request` 用户入口占用检查；忙时忽略（debug 日志）。
  遮罩内“重新截图”仍走原始 `begin_request`。覆盖 Region/Monitor/Desktop/Scroll 热键、托盘、按钮/菜单、第二实例。
- **回归**：新增 `repeated_user_capture_is_ignored_while_request_or_overlay_is_active`；全量 490 passed/0 failed/11 ignored。
- **状态**：已修复（0.1.87；待用户实机复验连续 Alt+C）。

### CUTER-048 · 截图历史 UI 拥挤且删除点击延迟 · P2

- **来源**：用户反馈“截图历史 UI 有些丑，点击删除会有延迟，检查是否和托盘的 deferred/刷新问题一样”。
- **根因**：历史是 deferred 子视口，点击只把 action 入根队列；根窗口 busy 心跳 120ms 才分发，历史子视口又独立重绘。
  布局上标题用 20pt 强调色、每行 4 个按钮 + 160px 缩略图 + 顶部状态/4 按钮挤占 720 宽；亮绿实底复制按钮重复 6 次。
- **修复**：`HistoryPanel::delete_now/clear_now` 点击当帧直接操作共享 store、失效纹理并请求重绘；其余动作经 `UiWake` 立即叫醒根；
  UI 重做为 760×580/最小600×360：18pt 标题 + 胶囊、状态并入副标题、移除顶部关闭按钮、缩略图最大104、按钮间距6、
  复制按钮浅强调底悬停实底、圆角/间距统一；清空仍二次确认。新增 `delete_now_removes_store_entry_and_texture_immediately`。
- **状态**：已修复（0.1.88；待用户实机视觉/点击延迟确认）。

### CUTER-049 · 设置主窗与历史/OCR/滚动辅助窗可最大化/全屏导致布局难看 · P2

- **来源**：用户反馈“禁用掉全屏或者删掉全屏。全屏下整体布局全都很丑，而且也不需要全屏”。
- **修复**：根自定义标题栏仅最小化/关闭，删除 TitleButton::Maximize/WindowChrome 与双击最大化；main builder、
  OCR/history/scroll builder 加 `with_maximize_button(false)`；deferred 视口每帧 `keep_window_windowed`、根约束检测到最大化立即还原。
  root-host 遮罩/托盘借用路径不变。
- **状态**：已修复（0.1.88；待用户实机确认不能再最大化/全屏）。

### CUTER-050 · 贴图有色画布/明显边框/透明度无效 · P1

- **来源**：用户截图对比 Cuter 贴图(1) 与 Snipaste 贴图(2)：“贴图是放在有色画布上的，有明显边框；调整透明度完全不会透明，
  是有一定背景颜色的。”
- **根因**：eframe `clear_color` 为全局清屏色，旧实现只在 deferred overlay 打开时透明；pin 视口虽 `with_transparent(true)`，
  仍被 theme.surface 不透明清屏，image opacity 只是盖在有色画布；border 默认 true 且用 accent 亮绿色、固定方角、不随 opacity。
- **修复**：`clear_color` 存在贴图时返回全透明；border 默认 false，开启时用 theme.outline 中性色、跟随圆角、随 opacity 缩放；
  旧配置显式 border=true 由用户可在设置关闭（不自动改用户配置）。
- **状态**：已修复（0.1.88；待用户实机确认透明/无画布边框）。

### CUTER-051 · 0.1.88 后贴图 10% 仍有底色/旧配置仍显示边框 · P1

- **来源**：用户复查“贴图还是有边框在画布上；透明度设置还是老毛病有底色，10% 应该几乎全透明”。
- **根因**：①`paint_shadow` 把整块投影垫在图片下方，图片半透明后阴影透出形成整块灰底；②旧配置显式 `border=true` 未被覆盖。
- **修复**：投影改为只画内容外侧的模糊矩形（四块外圈 clip），alpha 随 opacity 缩放；`PinConfig.border_style_rev` 旧配置一次性迁移关闭描边；
  右键描边开关随版本发布。
- **状态**：已修复（0.1.89；待用户实机确认 10% 真透明、无画布/边框）。

### CUTER-052 · 贴图右键抖动/有时只抖动不出菜单 · P1

- **来源**：用户反馈“贴图右键单击的时候会抖动，有时候右键点不出来设置只抖动”。
- **根因**：菜单撑窗 `need` 是 egui 点却走 `PinAction::Resize` 被宿主当图片像素除 `ui_scale`（125% 目标偏小）；
  且当前窗口已装得下菜单时旧逻辑仍按点击点+菜单尺寸触发撑窗/挪窗。
- **修复**：新增 `PinAction::MenuResize` 点单位路径；当前窗口 ≥ 菜单宽高直接窗口内夹住不移动/缩放；菜单行高/分隔收紧到437点；
  新回归测试验证不挪窗。
- **状态**：已修复（0.1.89；待用户实机确认右键稳定；明显更小的贴图仍可能首次撑窗一次）。

### CUTER-053 · 0.1.88 历史窗口内容贴边、系统标题与内容“截图历史”挤在一起 · P2

- **来源**：用户反馈“UI还是这么丑，窗口标题和下面的截图历史这些字都挤在一起”。
- **修复**：历史 CentralPanel 加 18/16 内边距；去掉内容区重复大字「截图历史」（系统标题栏已有）；胶囊/副标题/动作分栏；
  行卡片加中性描边并保持64行高。
- **状态**：已修复（0.1.89；待用户实机视觉确认）。

### CUTER-054 · 设置→标注的默认颜色控件仍是方形色块 · P3

- **来源**：用户反馈“让这个颜色也圆角化，整体风格都是圆角，你这颜色搞一个矩形”。
- **修复**：`annotate_color_row` 改自绘 `rounded_color_swatch`（52×28 外框圆角8、内色块圆角5、悬停描边、原生取色弹窗）；
  不再直接使用 egui 的方形 `color_edit_button_srgba`。
- **状态**：已修复（0.1.89；待用户实机视觉确认）。

### CUTER-055 · 0.1.89 仍看不到真实透明：根 GL 配置未申请 alpha · P1

- **来源**：用户再次反馈 10% 仍有底色/边框，并要求阅读 sniplite 源码。
- **根因**：eframe/glow 只按 ROOT viewport transparent 创建 glutin Display；Cuter 根未开 transparent，实际日志
  `ConfigTemplate ... transparency: false`，子视口 with_transparent(true) 拿不到真实 alpha。sniplite 则用
  `WS_EX_LAYERED + UpdateLayeredWindow` + `BLENDFUNCTION(SourceConstantAlpha, AC_SRC_ALPHA)` 每像素 alpha。
- **修复**：main.rs 根 viewport `.with_transparent(true)`；隔离 release0.1.90 实测日志 `transparency: true`，10% opacity 截图透出桌面；
  0.1.89 的外侧投影/描边迁移/右键开关保留。
- **状态**：已修复（0.1.90；root 已隔离实例实拍验证10%透明度，待用户本机最终确认）。

### CUTER-056 · 0.1.89 右键仍然撑大/抖动（小高度贴图永远装不下单列菜单） · P1

- **来源**：用户反馈“抖动依旧，本次右键单击还会扩大化出现一个阴影”。
- **根因**：用户贴图 668×415·106%（窗口高约363点），0.1.89 单列菜单437点，故每次右键仍触发 MenuResize+挪窗；
  窗口扩大后透明/阴影组合暴露成“扩大化+阴影”。sniplite 用原生 TrackPopupMenu，从不改变贴图窗口。
- **修复**：右键菜单改两页：Root 11 行350点；「图像处理…」进入 Transform 页（4 变换 + 返回），同窗绘制不改变尺寸；
  常见贴图 height≥350 直接原地显示；新 i18n 与回归保持。
- **状态**：已修复（0.1.90；待用户实机确认右键是否稳定/不再撑窗）。

### CUTER-057 · 0.1.90 仍有“画布/边框”：默认投影留白与阴影未关闭 · P1

- **来源**：用户0.1.90对照截图仍指“这个画布问题依旧存在”。
- **根因**：`PinConfig.shadow` 默认/旧配置仍为 true，窗口四周 SHADOW_MARGIN 留白+阴影投影在浅色桌面被看成“有色画布/边框”；
  根透明与 border=false 已生效，但投影留白仍让窗口大于图片。
- **修复**：shadow 默认 false；`border_style_rev` rev2 迁移旧配置同时关闭 border 与 shadow；关闭后 margin=0，窗口严格等于图片显示尺寸。
- **状态**：已修复（0.1.91；真实右键实拍确认810×393贴图窗口尺寸恰好810×393、无留白/阴影/边框；待用户本机确认）。

### CUTER-058 · 0.1.90 同位置右键810×393贴图整体变大 · P1

- **来源**：用户0.1.90前后对照截图：810×393贴图右键后窗口明显变高（菜单溢出撑窗）。
- **根因（精确）**：810×393 图片@125%窗口约659×326点，0.1.90主菜单350点仍大于326点，所以每次右键都触发撑窗。
- **修复**：主菜单行高24/分隔4/内边距4/MENU_HEIGHT305；实际约290点，326点窗口可在原窗口内完整显示。
- **真实验证**：隔离debug便携实例、真实鼠标右键窗口中心；GetWindowRect前后均 `(1110,687,1920,1080)`、`810×393` 完全一致；
  实拍菜单完整在原窗口内，无扩大。小于305点的小图仍会用点单位撑窗一次。
- **状态**：已修复（0.1.91；真实右键实测前后矩相等）。

### CUTER-059 · 0.1.91 小贴图307×221右键仍撑大（菜单画在贴图窗口内的设计错误） · P1

- **来源**：用户0.1.91截图：红框是原图307×221·113%大小，右键后下方出现菜单区域、窗口整体扩大。
- **根因**：继续缩小窗口内菜单不能普适；贴图窗口高度小于菜单时 grow_for_menu 仍会撑窗/挪窗。sniplite 从不把菜单画在贴图窗口内。
- **修复**：Windows右键改 `PinAction::ShowMenu` → `desktop::show_pin_menu` 原生 `CreatePopupMenu/AppendMenuW/TrackPopupMenu`；
  含图像处理/不透明度预设子菜单、三个勾选项、信息、关闭；执行复制/保存/OCR/变换/开关；不再调用 grow_for_menu/MenuResize。
  原生不可用/非Windows才退回旧egui菜单。
- **真实验证**：release0.1.92隔离便携实例，真实RightClick 307×221贴图窗口中心：
  GetWindowRect before=(1408,859,1715,1080) size307×221，after完全一致；EnumWindows检测 #32768 原生菜单窗口 count=1。
- **状态**：已修复（0.1.92；release真实右键实测窗口不变且原生菜单出现，待用户本机确认）。

### CUTER-060 · OCR 识别结果窗口 UI 拥挤/贴边/复制按钮被挤出 · P2

- **来源**：用户0.1.92截图要求重做文字识别UI。
- **修复**：OCR CentralPanel 18/16内边距；去掉重复大字标题；顶部灯语/行数/耗时胶囊+右侧状态/模式切换；
  左右栏42:58；行内复制按钮右对齐，文本受限宽度截断悬停全文；底部灰色大提示改轻量两行；删除死翻译「识别结果」。
- **状态**：已修复（0.1.93；503 tests/clippy/fmt通过，实机视觉待用户确认）。

### CUTER-061 · 右键取消选区后马赛克/文字标注仍残留，可继续框选带出旧编辑 · P1

- **来源**：用户复现：框选→马赛克/文字→右键，选区消失但标注还在，又能继续选区，询问是否bug。
- **判定**：是 bug。`Overlay::reset_selection` 只清选区/pending/drag/text_input，未清 Document 的 annotations、base像素与undo/redo；
  右键/第一次Esc/恢复区域都调用它，于是旧标注留在全屏文档，新选区复用旧文档。
- **修复**：reset_selection 同步 doc.clear_annotations()（恢复 pristine 底图、清 annotations 与 undo/redo）。
  语义统一：取消或切换选区=丢弃当前这一轮全部标注/像素效果；正常确认出图不经过该路径。
- **验证**：新回归 right_click_canceling_selection_discards_annotations_and_mosaic：马赛克+文字标注后真实右键，
  断言 selection None、annotations空、!can_undo && !can_redo；全量503 tests通过。
- **状态**：已修复（0.1.93；真实右键事件回归单测覆盖）。

### CUTER-062 · OCR 长文本出现两个相同 tooltip 气泡，短文本只有一个 · P2

- **来源**：用户0.1.93截图长文本出现两个重叠气泡，问原因。
- **根因**：0.1.93 Label::truncate() 在 egui 默认 show_tooltip_when_elided=true，截断时自动加全文tooltip；又手写 on_hover_text(text)
  叠加第二个。短文本未截断，自动tooltip不触发，只剩手写一个。
- **修复**：删除手写 on_hover_text，仅保留 Label::truncate 的自动省略全文提示；长/短文本最多一个气泡。
- **状态**：已修复（0.1.94；OCR面板测试/clippy通过，待实机确认单气泡）。

### CUTER-063 · 鼠标直接重新框选仍保留上一轮标注/马赛克 · P1

- **来源**：用户补充：右键路径0.1.93已好，但标记后直接鼠标重新选区也会遗留标记。
- **根因**：鼠标Select在旧选区内拖新框走 drag_create，只写 self.selection，不经过 reset_selection；0.1.93清理未覆盖该路径。
- **修复**：drag_create 在超过点击容差、即将覆盖旧选区时，若旧选区存在则 doc.clear_annotations()；未超容差（双击确认）不清理；
  drag_resize/drag_move 保留当前标注。
- **验证**：新增 mouse_reselecting_region_discards_previous_annotations_and_mosaic：马赛克+文字→按下不提前清→拖新框后selection新矩形、
  annotations空、undo/redo空；全量504 tests通过。
- **状态**：已修复（0.1.94；鼠标拖动回归单测覆盖）。

### CUTER-064 · 发布 exe 动态依赖 VCRUNTIME140/UCRT，干净 Windows 未装 VC++ 运行库无法运行 · P0

- **来源**：用户反馈：没有 MSVC/Windows SDK 的机器安装旧包后 Cuter 整体不能运行，问是否应带环境/没装 Rust 怎么办。
- **根因**：MSVC 默认动态 CRT；旧 exe dumpbin 有 VCRUNTIME140.dll + api-ms-win-crt-* 动态导入，最终用户没装 VC++ Redistributable 时缺 DLL。
  Rust/MSVC/Windows SDK 是构建机依赖，不是用户运行前提。安装包和便携包都只复制 exe，未带动态运行库。
- **修复**：`.cargo/config.toml` 对 x86_64-pc-windows-msvc 启用 `-C target-feature=+crt-static`；0.1.95 release dumpbin 仅剩 Windows 系统 DLL，
  无 VCRUNTIME/MSVCP/UCRT API-set 动态导入；安装包与便携 zip 均带同一静态 CRT exe。打包脚本增加扫描动态 CRT 导入门禁；README 区分构建/运行要求。
- **状态**：已修复（0.1.95；dumpbin与静态构建/测试/便携自检验证；未在全新无运行库VM实装）。

### CUTER-065 · eframe/glow WGL make_current 失败触发 0xc0000409 硬崩，托盘热键全失 · P0

- **来源**：本地0.1.95在16:56:38 panic（glow_integration.rs:1037 make_current unwrap，操作成功完成 os error0），16:56:47事件日志BEX64 0xc0000409 pid920；之后旧pid17788托盘/热键丢失但仍存活。
- **修复**：profile.release/release-small改panic=unwind；panic hook置位；main catch_unwind包dispatch，捕获winit重新抛出的panic后自动spawn
  `--tray`干净实例（CUTER_PANIC_RESTARTED=1防循环）。不再硬崩无托盘；底层WGL失败仍写日志/提示后自动恢复。
- **验证**：505 tests/clippy通过；winit runner catch/resume源码已核对；未在真实WGL故障上复现自动重启（避免人为破坏桌面）。
- **状态**：已处理（0.1.96；崩溃降级+自动恢复，非根除eframe/WGL失败）。

### CUTER-066 · 安装版配置/日志/历史/截图分散在 AppData/LocalAppData/Pictures，卸载无法统一清理 · P1

- **来源**：用户安装在 D 盘，但数据到处放，难找且卸载不干净；要求统一到安装位置。
- **修复**：安装版双标记cuter.portable+cuter.installed→config/logs/data-history/Screenshots均在安装目录；启动最早期从旧三处迁移
  （不覆盖目标/失败保留/单测）；Inno卸载清理config及备份/标记/logs/data/Screenshots/空安装目录；README/确认页同步。
- **本机实测**：升级到D:\Program Files\Cuter 0.1.96 pid19124，15张历史+config+logs+Screenshots统一；旧三处消失；热键7/tray正常；
  scratch真实unins000.exe /VERYSILENT exit0且目录完全删除。
- **状态**：已修复（0.1.96；本机升级+scratch卸载实测）。

### CUTER-067 · 长时间未动自动休眠唤醒仍弹 eframe/glow WGL panic 错误框 · P0

- **来源**：用户0.1.96截图仍是 `glow_integration.rs:1037 make_current().unwrap()`，补充触发条件为长时间未动自动休眠→唤醒。
- **根因/证据**：安装目录日志 pid31336 于2026-12-28T17:53:46Z panic，0.1.96的错误框阻塞到11:15用户点确定才自动重启；
  捕获panic只能事后恢复，不能阻止Windows休眠/GPU重置使WGL上下文失效。eframe0.38.1仍unwrap，升级无效。
- **修复**：新增--power-helper电源守护；主进程用PowerRegisterSuspendResumeNotification(DEVICE_NOTIFY_CALLBACK)监听；
  PBT_APMSUSPEND时立即退出旧GL进程；helper保留到resume后拉起全新--tray并重新注册热键/托盘；父进程正常退出时helper自动退出。
  panic=unwind自动重启保留为其他WGL故障二级兜底。
- **验证**：模拟suspend→resume完整生命周期通过（旧pid退出、helper启动新pid、新helper就绪、7热键、无panic/ERROR）；
  本机已升级0.1.97 pid13084 + helper30644运行、历史28张保留、热键err1409；真实物理休眠唤醒待用户确认。
- **状态**：已修复（0.1.97；模拟电源事件实测+本机部署）。

### CUTER-068 · 托盘空闲仍每1–2秒触发GPU/CPU心跳，常驻内存高于同类 · P1

- **来源**：用户对照任务管理器：Cuter主11.7MB+helper0.9MB，GPU 0.1%每1–2秒一次；Snipaste稳定2.6MB；问sniplite怎么处理。
- **根因**：`logic_request_next_frame` 无论busy都排心跳（120ms/busy或1s→2s→4s空闲）；sniplite为原生事件驱动，仅活动任务有timer。
- **修复**：纯托盘待命不排帧（仅首次30s一次性trim）；靠UiWake WM_PAINT/热键/托盘事件唤醒。helper trim WS0.89MB+低优先级+轮询2s。
- **实测**：trim后无update帧、GPU计数器8s全0.00、热键唤醒仍正常；release主WS4.4–4.6MB+helper0.89MB（未达Snipaste2.6MB，eframe/静态CRT基线）。
  带贴图/面板仍120ms活动心跳；完全零GPU需原生分层窗口重写，未声称完成。
- **状态**：已修复（0.1.98；空闲托盘场景实测）。

## 3. 全量问题台账（按模块）

> 本表包含 P1-P3 的已确认问题；未列入的纯风格、不可达的极端位数溢出不作为本轮产品缺陷。

### 3.1 cuter-core / 捕获与 OCR

| ID | 级别 | 基线位置 | 问题、触发与后果 | 根因/修复方向 | 状态 |
|---|---|---|---|---|---|
| CORE-021 | P2 | `http_ocr.rs` 73-88、158-163 | `localhost` 双栈可能首个 ::1 拒绝、不尝试 127.0.0.1；多 A/AAAA 首地址不可达即失败 | 只取 `.next()`；在总时限内逐个尝试 | 已修复 |
| CORE-022 | P2 | `http_ocr.rs` 28、74-88 | 15s 只是单次 socket 超时；慢滴响应可让 OCR 线程永久占住、`ocr_busy` 不释放 | 每读/写重算绝对 deadline，超时 Err | 已修复 |
| CORE-023 | P2 | `http_ocr.rs` 29-30、84-89 | `take(MAX_BODY)` 静默截断且把头/分块框架也计入 8MiB，大响应只报“不是 JSON”或误成功 | 读上限+1 显式报超限，先解帧再对正文限额 | 已修复 |
| CORE-024 | P2 | `update.rs` 159-177、191-210、323-324 | 更新 fetch 同样把单次 I/O 超时当总时限；慢滴可让更新检查永久“正在检查” | 总 deadline + WinHTTP 循环检查 | 已修复 |
| CORE-025 | P2 | `ocr/windows_ocr.rs` 195-224 | `RecognizeAsync` 等待循环无总超时，且 `AsyncStatus::Closed` 被当成继续等（每 5ms sleep 永不退出） | Closed/未知立即 Err；加 deadline/取消 | 已修复 |
| CORE-026 | P2 | `capture/uia.rs` 121-150、168-206；`overlay.rs` 918-944 | UI 线程同步跨进程 UIA 调 `ElementFromHandle/FindAll/CurrentBoundingRectangle` 无超时；病态 provider 冻结遮罩/主界面，注释所谓“超时”不存在 | 0.1.78 已改独立 worker + 非阻塞缓存，见 CUTER-036；COM 调用本身卡住只卡 worker，不再冻结 UI | 已修复（0.1.78） |
| CORE-027 | P2 | `capture/cursor.rs` 630-642、615-623 | 裁剪到不透明外接矩形后 `clamp_hotspot` 篡改系统热点，光标被画偏（32×32 透明留白/热点在外例偏移 5px） | 保留有符号平移热点，或扩裁剪含原热点；不要 clamp 几何 | 已修复 |
| CORE-028 | P2 | `dxgi.rs` 22-23、285-316；`windows_dxgi.rs` 93-98 | 驱动已把指针合进桌面复制表面时仍按 GetCursorPos 再合成一次 → 双指针/旧指针残影 | 读 `DXGI_OUTDUPL_FRAME_INFO` 的 Pointer 标志决定是否分离光标 | 待后续 |
| CORE-029 | P2 | `dxgi.rs` 73-77、306-311、318-328 | 无条件丢弃第一次成功帧；某些驱动首帧有效且静态桌面时冷启动耗尽重试返回 Unsupported，之后不再找回 | 按 LastPresentTime/实际内容判定空帧，不用“首帧必空” | 待后续 |
| CORE-030 | P2 | `capture/windows.rs` 107-113、279-330 | GDI capture_region 不裁剪/拒绝桌外区域，DIB 未写区被 from_bgrx 当不透明纯黑；全越界可能报 Win32 而非 EmptyRegion | 与虚拟桌面求交，空/部分越界明确报错或按契约裁剪 | 已修复 |
| CORE-031 | P3 | `ocr/mod.rs` 148-170 | 段落模式把无标点英文/数字块直接粘接：`Hello`+`world`→`Helloworld` | 按相邻字符类别补空格（中文直连）；补单测 | 已修复 |
| CORE-032 | P2 | `frame.rs` 309-327 | `blur(region,r,passes>=2)` 工作区只扩 r，不是 passes*r；框内边缘与整图模糊后裁剪结果不一致（实测梯度 51 vs 50 等） | 扩张 `radius*passes` 再与全图求交；补边界对照测试 | 已修复 |
| CORE-033 | P2 | `update.rs` 90-109 | 版本比较把预发布/build 当正式数字段：`0.2.0-rc.1` 被判比 `0.2.0` 新，build 不同反复提示更新 | 正确 SemVer 核心/预发布/build 比较或明确拒绝预发布；测试三对 | 已修复 |
| CORE-034 | P2 | `config.rs` 645-664 | `expand_env` 对替换结果再扫描：环境值自引用/互引会死循环 OOM；正常字面 `100% done\50% off` 被吞掉 | 单遍扫描原始串，替换值不再扫描，抽 lookup 单测 | 已修复 |
| CORE-035 | P2 | `history.rs` 125-131、197-221、298-302 | 坏 index/更高版本被当空历史，下一张 id=1 直接覆盖磁盘旧原图并重写 index，旧图成孤儿；与 config 有备份不同 | 备份坏 index/未来版本只读；按磁盘已有最大 id 或冲突检测分配 id | 已修复 |
| CORE-036 | P2 | `history.rs` 207-221、267-276 | `add` 先 prune 删旧原图/缩略图再 save_index；index 写失败时旧文件不可逆删除、内存已变但函数 Err | clone/候选状态先原子写 index 成功再删淘汰文件并 commit；失败清理新文件 | 已修复 |
| CORE-037 | P2 | `history.rs` 132-143、268；`app.rs` 5480-5487 | 调低 history.limit 或重启后旧图不清理（只有 add 才 prune）；limit=0 既不写也不清 | 增加 apply_limit(limit)，设置变更后调用；明确关闭时旧图保留策略与文案 | 已修复（新增 apply_limit 并在启动/调低限额时接线） |
| CORE-038 | P2 | `config.rs` 714-728 | 文件名模板 `NUL`/`CON`/`COM1.txt` 等保留设备名可能保存返回成功但无文件；尾随空格/点清理不彻底，超长组件超 255 | 保留设备名加前缀/回退、循环裁尾随点空白、限长 | 已修复 |
| CORE-039 | P2 | `config.rs` f32 字段 clamp | TOML 支持 `nan/inf`，`clamp(NaN)` 仍 NaN，可让滑块/缩放/透明度/阈值异常；手改坏配置未兜住 | sanitize 对非有限浮点回退默认再 clamp，补测试 | 已修复 |
| CORE-040 | P3 | `scroll.rs` 206-219 | 位移 tie-break 用 `mean < best_error * 0.5`，误差明显更低但不到一半的真实位移会被较差小位移保留，造成漏段 | 严格更优即替换，仅近似并列保留较小 offset；补测试 | 已修复 |
| CORE-041 | P3 | `scroll.rs` 562-582 | `band_has_texture` 稀疏采样且只以首样本为基准：稀疏小图标假阴性；纯色带+首列边框假阳性 | 更稳健的整带颜色/方差统计，至少同步修正区间；补边界测试 | 已修复 |
| CORE-042 | P3 | `scroll.rs` 701、724-727、733-736、98-107、179-221 | 每帧全量重算双帧签名、候选逐行全扫、换向再 transpose/clone 整帧；4K 最坏约亿次采样差与 4320 次 Vec 分配/搜索，影响采集流畅 | 缓存上一帧签名/扁平存储、超阈值早停、粗筛后精算、复用转置 | 已修复（缓存上一帧签名+扁平存储+安全早停；粗筛/转置复用为可选后续优化） |
| CORE-043 | P3 | `scroll.rs` 747-754 | 横向换向投票检查新露带而非真实重叠带：新露带为纯色边距时永远不能确认横向；纯色重叠的假匹配反而投票 | 按正向 `[s,h-d)`/反向 `[s+d,h)` 检查重叠带；补横滚测试 | 已修复 |
| CORE-044 | P3 | `scroll.rs` 764-773 | 换向步长一致性只接受近似相等或取模余数≤tolerance，1.5×/2.5× 合法步长被拒；部分无关步长被接受 | 按最近整数倍/比例误差判断，保留方向和纹理校验；补算术测试 | 已修复 |
| CORE-045 | P3 | `scroll.rs` 169-177 | `max_offset` 被 `.max(min_offset)` 抬高，配置 max<min 时搜索超过上限；usable 小使 min_overlap 校验失效，后面早退死代码 | allowed=min(max_offset, usable-min_overlap)，allowed<min 返回 None | 已修复 |
| CORE-046 | P3 | `scroll.rs` 286-363 | `new(frame,0)`/零尺寸帧后 thumbnail 从空 data 切片 panic；is_full 用 max(1) 与 height=0 不一致 | 构造钳制 max_height>=1/处理空图，thumbnail 空图返回安全占位/零尺寸 | 已修复 |
| CORE-047 | P3 | `annotate.rs` 203-208；`flatten.rs` 622-655 | `Annotation::bounds` 多行文本只算一行高，CJK/换行按 0.62em 低估；任何 dirty-rect/hit-test 会截掉下行/右笔画 | 按换行取最长行、CJK 至少 1em、行高 1.35×size，与 flatten 布局同源 | 已修复 |

### 3.2 cuter-ui / 遮罩、工具条、滚动面板

| ID | 级别 | 基线位置 | 问题、触发与后果 | 根因/修复方向 | 状态 |
|---|---|---|---|---|---|
| UI-047 | P2 | `overlay.rs` 121-143、1655-1665 | 小选区（短边<18px）控制点按枚举顺序先到先得而非最近距离，10×10 点 SE 返回 E、4×4 任意点返回 NW；光标提示/缩放边错误 | 过滤屏幕边禁用后按距离最小，等距明确角优先；补八方向测试 | 已修复 |
| UI-048 | P2 | `overlay.rs` 598-614、1602-1613 | 方向键微调用 intersect 夹取：贴边按朝边方向会逐步缩小选区，甚至 Some(ZERO) 后确认出 None | 平移夹取保持宽高、出界不动、禁止 Some(empty)；补测试 | 已修复 |
| UI-049 | P2 | `overlay.rs` 397-407、523-620；`toolbar.rs` 248-255 | 弹窗/控件持键盘焦点时仍执行全局 Enter/Esc/Ctrl+A/方向键：Enter 直接结束截图而非操作弹窗，Esc 取消选区；数字键工具提示也未实现 | handle_keys 以 popup/focus/text 为门槛；数字键切工具或删除虚假提示；补状态测试 | 已修复 |
| UI-050 | P2 | `overlay.rs` 922-949；`click_target` 683-687 | UIA 缓存条件 `!moved || !stale` 写反：A 控件→150ms 内移到 B 并按，返回 A 的旧矩形；原地 stale 只要没动也不刷新 | 仅 `!moved && !stale` 复用，移动时失效/按下强制当前坐标查询；抽纯函数测试 | 已修复 |
| UI-051 | P2 | `scroll_panel.rs` 183-185、284-345；`app.rs` 2742-2751 | 横向滚动时长度上限轴是输出宽度，但进度/警示/颜色固定取 size.h（原选区高度），拼到 5000×300 进度仍 30% 且不显示封顶 | 传明确 axis/limit/当前长度，统一限制轴判断与颜色；补横向/纵向测试 | 已修复 |
| UI-052 | P2 | `toolbar.rs` 862-877；`overlay.rs` 272、1168-1171；`app.rs` 3011-3016；`pin.rs` 355 | “贴图不透明度”滑块只写 ToolbarState.opacity，Overlay 只写回自己，不写 pending/config/result；新贴图仍用 config.pin.opacity | 引入待交付 pin_opacity 写进 OverlayResult 或明确持久化槽，宿主 Pin 用本次值 | 已修复 |
| UI-053 | P2 | `toolbar.rs` 841-843；`annotate.rs` 522-529 | “清空标注”只清矢量，马赛克/模糊直接改 base 且 Pixels undo 留着；纯像素效果时 clear 直接 return，Ctrl+Z 还能撤销已“清空” | Document 保存原始 base 快照；clear_all 恢复 base、清 annotations/undo/redo | 已修复 |
| UI-054 | P2 | `toolbar.rs` 304-309、821-835；`overlay.rs` 616-637、1202-1210 | 实心绿色“完成”固定 ToolbarAction::Copy，而 Enter 在 auto_save/OCR/滚动模式分别是 Save/OCR/Scroll；菜单却写“复制并完成 (Enter)” | 新增 ConfirmDefault 动作映射 confirm_default，或按当前模式显示/绑定一致；补模式测试 | 已修复 |
| UI-055 | P2 | `toolbar.rs` 553-573、353-366 | 完整取色器点/拖色盘/滑块时，外层 any_click 只看自己 color_popup rect，把 egui 内层 popup 点当 outside 立即关闭；无法连续调色 | 用 egui Popup 统一管理层级或纳入完整取色器 rect/layer，点真正外部才关 | 已修复 |
| UI-056 | P2 | `scroll_panel.rs` 115-150、383-460；`app.rs` 6191-6209 | 英文右组“Auto-scroll: on (A)”等按字符数×固定值算宽约 230px，固定 500 宽下标题/胶囊被挤压裁切；Finish 估算过宽；热区失真 | 用真实 galley 测量并让顶栏自适应换行/增宽，按实际 rect 响应；补中英布局测试 | 已修复 |
| UI-057 | P2 | `toolbar.rs` 249-254、292、297、613 | 英文模式漏翻：折叠工具提示保留中文全角括号、撤销/重做、线宽标题直接 tool.label()；i18n 表也无“撤销 (Ctrl+Z)”键且 used_keys 扫不到 | 整条 tr! 模板、tr(tool.label())，补表并检查英文可见文案无中文字符 | 已修复 |
| UI-058 | P2 | `overlay.rs` 374-375、`toolbar.rs` 179-210、502-512、522、601、717-724、810 | 遮罩固定 1:1 物理像素且工具条约 583×46 单行无收缩：屏宽<583 时右端/完成裁掉；屏高 360 时 More 弹窗 below 可到 758 外，无最终 clamp | 窄屏换行/压缩/缩放布局、popup 最终夹 screen 四边并按实际尺寸定位；补 500×360 测试 | 已修复 |
| UI-059 | P3 | `toolbar.rs` 51-52、72、92；`overlay.rs` | 更多菜单“贴图不透明度”只改工具栏状态，是假开关（同 UI-052） | 已并入 UI-052 | 已修复（并入 UI-052） |
| UI-060 | P3 | `ocr_panel.rs`（见 UI 面板表） | OCR 复制全部无面板内反馈；Ctrl+C 行模式未实现等低优先项 | 见下节 | 已修复（并入 PIN-072/PIN-080） |

### 3.3 cuter-ui / 贴图、OCR、历史、主题、字体、i18n

| ID | 级别 | 基线位置 | 问题、触发与后果 | 根因/修复方向 | 状态 |
|---|---|---|---|---|---|
| UI-061 | P1 | `theme.rs` 146-151、195-199 | `Theme::visuals()` 用 on_surface.r()>128 选 `Visuals::light()`，暗色实际选 light、浅色选 dark；dark_mode/未覆盖的控件色/光标/IME 全来自相反基座 | 条件应为 `if self.is_light() { light } else { dark }`；补两主题测试 | 已修复 |
| PIN-062 | P1 | `pin.rs` 413-435、1035-1039 | `grow_for_menu` 把 `menu_extra` 存成增量 need-current，desired_window_size 却当绝对尺寸 max(content, extra)，小贴图仍裁掉菜单大半 | 存完整目标 need，非固定窗取 max(content+margin,need)；补尺寸测试 | 已修复 |
| PIN-063 | P1 | `pin.rs` 391-395、413-471、718-733；`app.rs` 2517-2529、3025-3028、6326-6338 | 物理像素/点/主屏缩放混用：200×100 图 200% 缩放开阴影报 100% 却只画 186×86；zoom_within_window 启动放大裁切；副屏 150%/100% 尺寸错 1.5× | 统一当前视口点坐标或明确像素契约；Pin 保存 ppp，宿主用各视口 pixels_per_point 而非固定 ui_scale | 待后续 |
| PIN-064 | P1 | `pin.rs` 648-662、762-772 | Ctrl+滚轮不透明度是死快捷键：egui 0.36 默认 zoom_modifier=Ctrl 会把滚轮消费进 zoom_factor_delta，smooth_scroll_delta=0 | 读取 zoom_delta/原始 MouseWheel+ctrl 驱动不透明度；普通滚轮缩放保持 | 已修复 |
| PIN-065 | P1 | `pin.rs` 759-760、796-806、813-839 | `middle_click_candidate` 是每帧局部变量，松开帧必为 false；正常速度中键按松几乎永远不触发恢复 100% | 状态存 Pin 字段，按下置真，拖动/非中键释放清，中键松开复位；补状态测试 | 已修复 |
| PIN-066 | P1 | `pin.rs` 994-1021、1297-1355（1350） | 多屏菜单 `menu_placement` 把当前屏当 [0,size]：左/上副屏窗口 outer.min<0 使 f32::clamp min>max 断言 panic；右副屏被夹到主屏 | 传入当前显示器绝对工作区 rect/原点，屏内局部 clamp 再转回；补负坐标/右副屏测试 | 已修复 |
| PIN-067 | P1 | `pin.rs` 323-324、1063-1066、1076-1093 | 菜单挪窗时 `menu_pos_restore` 存的是挪动后的目标 origin；关闭后恢复的是错误位置，贴图永久漂移 | 区分 menu_target_pos 与 menu_original_pos，关闭恢复原 outer 并同步宿主 target_pos | 已修复 |
| PIN-068 | P2 | `i18n.rs` 125-140；`i18n.table.rs` 193、211 | 英文 hide/restore 模板交换占位符位置（Hid {} pins of group {}），调用参数是 (组号,张数)，英文显示张数与组号相反且 1 pins 语法错 | 改写英文模板保持参数顺序；更新生成源并补顺序测试 | 已修复 |
| PIN-069 | P2 | `history_panel.rs` 156-176、213-225；`history.rs` 197 | 历史 id 可回收而 textures 命中旧 id 缓存不刷新；删除最新/清空后新截图显示旧缩略图直至重开，旧纹理不释放 | 删除/清空对应移除缓存 + 按当前 id 集回收；或 id 永久单调；补缓存失效测试 | 已修复 |
| PIN-070 | P2 | `ocr_panel.rs` 384-411 | 小图 width/size.w>4 时 scale 被限 4 但布局仍按 width 全宽，纹理被横向拉伸，叠加框/点击按 scale 只覆盖左半，命中错位 | 用 view=size*scale 分配并绘制/居中，或让 scale 就是实际绘制比例；补布局纯函数测试 | 已修复 |
| PIN-071 | P2 | `ocr_panel.rs` 161-167、259-269 | 裸键 L 切换逐行对照是全局检查：编辑全文时每个小写 l 被吞且切到只读列表 | 仅 `!ctx.wants_keyboard_input()` 且无 ctrl/alt 才处理；补输入测试 | 已修复 |
| PIN-072 | P2 | `ocr_panel.rs` 583-594；`app.rs` 3284-3302 | 点“复制全部”成功后只写宿主 set_status，面板内部 status 不更新，看不到已复制反馈，容易重复点 | Copy 成功面板内 set_status，保留宿主状态可选；补动作测试 | 已修复 |
| PIN-073 | P2 | `fonts.rs` 185-199、275-294、61-84 | `looks_like_font` 接受 wOFF 且只验前4字节；egui/skrifa 不支持 WOFF 且坏字体可在下一帧 FontsImpl::new panic；承诺的回退失效 | 移除 wOFF，最佳可用解析器完整校验或至少拒绝坏/截断字体，补测试 | 已修复 |
| PIN-074 | P2 | `history_panel.rs` 22-23、152-176 | 宣称按需加载实际 ScrollArea::show 对每条都读盘解码上传纹理，缓存无上限；500 条×1024² 原始RGBA约 2GiB | 改 show_rows/按 clip_rect 虚拟化 + 窗口化/LRU 释放；同步注释 | 已修复 |
| PIN-075 | P2 | `pin.rs` 742-757、1146-1150 | 菜单写 Ctrl+O=识别文字，键盘分支只有 Esc/Ctrl+C/Ctrl+S，按 Ctrl+O 无反应 | 加 Ctrl+O→PinAction::Ocr 或去掉虚假提示；补按键测试 | 已修复 |
| PIN-076 | P2 | `flatten.rs` 515-533（Highlighter 162-171、Freehand 155-161） | 折线逐段圆帽+拐点补圆分别 source-over，半透明高亮/笔迹接点被叠 2-3 次产生暗斑/串珠；预览是单条 line 不一致 | 整条折线先累计 max coverage 单通道缓冲最后合成一次；补多点多段像素测试 | 已修复 |
| PIN-077 | P2 | `flatten.rs` 15-19、301-336；`frame.rs` 240-253、410-412；`annotate.rs` 554-567 | flatten 用预乘 alpha 混合，Frame 导出/约定为直通 alpha；透明底上颜色亮边/输出 RGB 预乘后再合成变暗；to_u8 独立舍入可 rgb>alpha | 按 Frame::blend 直通公式归一化 out_a 或统一全仓 alpha 约定与测试 | 已修复 |
| PIN-078 | P2 | `annotate.rs` 250-260、298、306-308、455-470 | 全屏模糊/马赛克每步存 before+after 两整块，4K 单条66MB，默认100条约6.6GB（undo_limit可到1000）；注释却宣称几十KB | 只存 before 或 effect 参数重放 redo，共享快照/差分，按累计字节预算淘汰；补大区域多步内存测试 | 已修复 |
| PIN-079 | P2 | `annotate.rs` 275-281、374-392、455-470、514-519 | frost_texture 只在 None 时算；mosaic/blur 及 undo/redo 后不清缓存，面板毛玻璃仍显示旧未遮内容（隐私/一致性） | 修改 base 或 restore 时 self.frost=None 懒重建；补测试 | 已修复 |
| PIN-080 | P2 | `ocr_panel.rs` 130-134、259 附近 | 逐行模式提示 Ctrl+C 实际未实现；从 Lines 切 Text 时 row_hover 可能残留高亮（低优先） | 接键或改提示，切模式清 row_hover | 已修复 |

### 3.4 cuter-app / 平台集成、主循环与设置

| ID | 级别 | 基线位置 | 问题、触发与后果 | 根因/修复方向 | 状态 |
|---|---|---|---|---|---|
| APP-081 | P1 | `main.rs` 248-294 | FreeConsole 后只清 stderr，stdout/stdin 仍是失效或之后被复用的句柄值；已有实例再次双击后 println!/失败时 eprintln! 可能写进日志/配置或 panic（release abort） | 所有失效标准槽清空或用有效 NUL 句柄替换，CLI 写失败不 panic；需真实双击/非重定向验证 | 已修复 |
| APP-082 | P1 | `logging.rs` 59-63、220-225、237-252 | 多进程无协调滚动共享 cuter.log：CLI 在 GUI 写日志时把在写文件改名为 .1/.2，GUI 的句柄继续写被重命名文件；新进程再滚动可删在写日志，日志分散/丢失 | 单写者/跨进程锁+代际重开或每进程独立文件+统一清理；不能只是 open 锁 | 已修复 |
| APP-083 | P1 | `logging.rs` 174-180、221 | 滚动只在 init 调用一次；长驻进程日志实际无上限，只有下次启动才整体滚走；debug 日志可无限增长 | File 换成带字节计数的 Write 包装，在每次写入前/后阈值滚动并重开；补临时目录测试 | 已修复 |
| APP-084 | P2 | `main.rs` 92-94、145-151、463-479 | headless 不认 --out/--copy，`cuter --copy`/`--out shot.png` 静默进 GUI 常驻；`--capture --out` 选项被忽略；headless 配 GUI-only 开关被静默吞 | parse_args 交叉校验：输出选项只允许 headless；capture 配输出报错；不支持的组合 exit 2；补测试 | 已修复 |
| APP-085 | P2 | `main.rs` 461-479、542-547；`single_instance.rs` 40-59 | 已有实例时 `--about` 映射不到 About而退化 Show（显示原页）；`--tray` 映射 Show，重复自启/命令把设置窗弹出来 | Activation 增 About 并接收端切 About；AlreadyRunning 时 --tray 直接成功不转发；补枚举/映射测试 | 已修复 |
| APP-086 | P2 | `single_instance.rs` 183-199、233-242、249-259、281-297 | IPC 是无计数自动重置事件+位图：UI 未处理前两次非幂等 --toggle-pins/--next-pin-group 合并成一次；load/fetch_and 竞态还会清掉新 bit | 计数信号量/队列/确认；至少改 pending 原子条件清除不够；补并发压测 | 已修复 |
| APP-087 | P2 | `main.rs` 586-605；`desktop.rs` 858-875 | --enable-autostart 只检查“注册表有可读键值”，RegSetValue 失败也可能旧项存在导致成功；未校验命令指向当前 exe，失败后配置已写 true 不回滚 | reconcile 返回 Result、成功后比对 autostart_command(current_exe)，失败恢复原配置值并非零退出 | 已修复 |
| APP-088 | P2 | `desktop.rs` 1138-1151、1194-1196 | OLE_READY 在 OleInitialize 成功前 replace(true)；首次失败（RPC_E_CHANGED_MODE 等）后此线程永久跳过初始化，拖出永久失效；成功也未配对 OleUninitialize | Uninit/Ready/Failed 状态，只在成功后置 Ready，专用 STA 线程或明确失败；补单测状态机 | 已修复（OLE 状态只在成功后置位；Drop 时配对 OleUninitialize 仍可后续补） |
| APP-089 | P2 | `logging.rs` 243-251 | rotate 忽略 remove .2 与 rename .1→.2 的错误，继续最终 rename(base,.1) 覆盖旧 .1；返回 Ok 却丢上一代日志 | 每步失败即停，先移旧代全部成功再替换，或唯一代次临时名；补错误注入测试 | 已修复 |
| APP-090 | P2 | `desktop.rs` 1652-1683 | 托盘通知辅助图标在 Explorer 重启后 registered 仍 true，后续只 NIM_MODIFY 失败不再 NIM_ADD，通知永久失效 | NIM_MODIFY 失败降级复位+重注册；根窗口处理 TaskbarCreated 重建 | 已修复 |
| APP-091 | P2 | `save_dialog.rs` 149-174、228-264 | RPC_E_CHANGED_MODE（线程已 MTA）被当可正常弹 Common Item Dialog，仍创建/Show；违反 STA 要求，可能失败/行为异常 | 该分支返回不可用并提示，或独立 STA 线程；补错误分支 | 已修复 |
| APP-092 | P2 | `save_dialog.rs` 366-375 | SetOptions 硬编码覆盖默认选项，丢 FOS_NOREADONLYRETURN；选只读目标可能关闭对话框后保存失败 | 先 GetOptions 再 OR 自己的 flags，保留默认；测试常量组合 | 已修复 |
| APP-093 | P2 | `single_instance.rs` 215-245、302-311；`app.rs` 6372-6378 | waker detached 线程拿裸 HANDLE，Guard Drop 关句柄时线程仍阻塞等待；无停止事件/join，窗口销毁后回调可能向旧 HWND 投递 | Handle/停止事件 Arc 共享生命周期，Drop 先置停止并 join，回调前检查停止/窗口有效 | 已修复 |
| APP-094 | P3 | `desktop.rs` 892-930 | autostart_read 固定 1024 字节缓冲，长路径命令 ERROR_MORE_DATA 当 None，导致禁自启删不掉旧项/启用误报失败 | 按所需长度动态分配或 RegGetValueW；校验 REG_SZ 类型；补长命令测试 | 已修复 |
| APP-095 | P2 | `app.rs` 5145-5157、5197-5200、1753-1765、1838-1840 | 设置把分组数调小后 sanitize 改 config.active_group，但 self.pin_group 仍旧值；pin_should_show 对所有组返回 false，全部贴图消失，统计错位 | groups 变更/sanitize 后同步 self.pin_group=config.pin.active_group 并释放/重绘；或单一状态源 | 已修复 |
| APP-096 | P2 | `app.rs` 2500-2506、5854-5859、3176-3194 | 贴图 OCR 忙/关闭/空地址时 start_ocr 只 return，贴图仍 toast 正在识别；drain_pin_ocr 用 take 取全 Vec 只取第一个，其余同帧请求直接丢 | 队列保留未处理项，!busy 才 pop；拒绝路径 pin.toast(错误)；补队列测试 | 已修复 |
| APP-097 | P2 | `app.rs` 4606-4614、4634-4640；`config.rs` 377-392 | 热键设置页硬编码只列 7 项，漏 toggle_pins/next_pin_group（已注册且默认 Alt+H/Alt+G），用户无法改绑/清空 | 遍历 HotkeyCommand::ALL/9 条 entries 生成行；补 UI 列表测试（若可） | 已修复 |
| APP-098 | P2 | `app.rs` 2948-2955、3012；`config.rs` 672-676 | 文件名 {seq} 取 pin_counter+1，只在 open_pin 自增；连续截图不贴图永远 seq=1，贴图后跳号并受 pin 次数影响 | 新增 screenshot_seq 于成功交付/确认递增，NameContext 用它；补测试 | 已修复 |
| APP-099 | P2 | `app.rs` 2084-2100、1921-1939、1846-1865 | begin_request 覆盖 request 但不重置 pending/delay deadline；delay_ms>0 时连续 Alt+X→Alt+C 第二次继承第一次剩余时间/旧 Hiding 阶段 | begin_request 明确重置/排队，按最新请求计算 deadline 并 request_repaint_after；补状态测试 | 已修复 |
| APP-100 | P3 | `app.rs` 516-547（main）+ 6326-6339 + 2517-2529 + 3025-3028 | 混合 DPI 下贴图换算固定主屏缩放 self.ui_scale，新贴图/副屏缩放差 s_target/s_primary（1.5×/2×/0.67×）；位置/缩放/拖边比例错 | 使用每窗口 ctx.pixels_per_point/native pixels_per_point，移动跨屏更新；单屏环境无法真机验证 | 待后续 |
| APP-101 | P3 | `app.rs` 740-855、2739-2768、3664-3671 | worker 在 session 锁内做整帧匹配/缩略图；UI 线程每帧取同锁，控制窗卡顿/Finish 等匹配；锁 hold 到 panel.ui 结束 | worker 本地持有 stitcher，锁内只发布轻量快照/预生成预览；Finish 用 mem::replace/Arc 取图 | 待后续 |

### 3.5 配置、历史、持久化与滚动附加项

| ID | 级别 | 基线位置 | 问题、触发与后果 | 根因/修复方向 | 状态 |
|---|---|---|---|---|---|
| CORE-102 | P3 | `config.rs` 1490-1503；`history.rs` 197 | 损坏配置备份名只到秒，同秒第二次损坏可能覆盖第一备份（doc 承诺坏几次留几份）；history 用 max entries +1 复用时序不稳 | 备份名冲突检测/加序号/非覆盖 rename；history 持久 next_id 或磁盘冲突检测 | 已修复 |
| CORE-103 | P3 | `update.rs` 121-152、197-201 | 更新 URL split 不处理 IPv6 字面量、query-only `?` 无路径、Host 不含显式非默认端口；特例配置会连错/请求不合规 | 用成熟解析或补全；校验 host/port；测试 IPv6/query/port | 已修复 |
| CORE-104 | P3 | `update.rs` 309-412 | WinHTTP 读取先按服务器宣称 available 分配整个 chunk，再检查 max_body；恶意大 available 可在限额前造成大分配；循环未检查 deadline | 先限制分配/读取到 max_body+1，总时限检查；补上限测试（纯函数/可注入） | 已修复 |
| CORE-105 | P3 | `config.rs` 216-236；`history.rs` 328-345 | 原子写固定 `.tmp` 名，多线程/多进程同时写同一 config/index 会互相覆盖临时文件；无 fsync 目录但 Windows rename 语义有限 | 唯一临时文件名+冲突重试，跨进程锁/单一写者；评估是否本轮做 | 已修复 |
| CORE-106 | P3 | `history.rs` 237-243、`app.rs` 1445-1448 | limit=0 设置称“关闭不写盘/不显示入口”，但 open 仍显示旧历史且不清；与文档/隐私预期部分冲突 | 明确产品语义（关闭仅停止新增还是隐藏/清空）；更新文案/代码一致 | 待后续 |

### 3.6 文档、门禁与验证可信度

| ID | 级别 | 基线位置 | 问题、触发与后果 | 根因/修复方向 | 状态 |
|---|---|---|---|---|---|
| GATE-107 | P1 | `tools/ci/check.ps1` 94-104；`tools/i18n/en_table.py` 524-537 | i18n 门禁假绿：en_table 需要 target/i18n-keys.json（干净 target 无此文件），运行即 FileNotFoundError；Step 仅匹配 MISSING 并最终无条件归零 LASTEXITCODE，所以 traceback 也记 ok；文档却宣称 i18n 全绿 | 先生成 keys（extract_keys.py），保留真实退出码并 fail-closed；UNUSED 约定仅对 MISSING 判失败；加缺 keys/缺译反例 | 已修复 |
| GATE-108 | P1 | `docs/MAINTAINER.md` 63-69；`tools/probe/*.ps1` | 文档要求探针纯 ASCII，实测 9 个无 BOM 且非 ASCII：autostart_e2e(96B)、hide_own_windows_e2e(3)、latency_probe(18)、log_integrity_e2e(822)、ocr_linkage_e2e(12)、perf_probe(18)、pin_groups_e2e(12)、scroll_auto_e2e(18)、tray_notify_e2e(99)；overlay_client_probe/scroll_e2e 非 ASCII 但带 BOM | PS5.1 无 BOM 按 GBK 可能吞换行/解析失败；清注释为 ASCII 或明确 BOM 例外并检测；修完加扫描 | 已修复 |
| GATE-109 | P1 | `docs/config-audit.md` 25-54、112；`tools/docs/audit_config.py` | 契约表漏 0.1.69 新增 skipped_version/last_update_check；仍说 Quick 跑20个实际26；audit 方法仍把注释/测试中同词算读者且扫到 NameContext/LocalTime 等非配置结构，--api 38个零调用仍 exit0，不支撑“都有读者/调用者”结论 | 更新字段表、计数与证据；脚本限定 Config 结构/去注释测试或诚实标注只静态计数；对齐现实现 | 已修复 |
| GATE-110 | P2 | `CHANGELOG.md` 1043-1053 | 末尾“还没做的”整段僵尸内容，把已交付的在线OCR、更新检查、托盘通知、圆角、自动滚动、纹理释放列成未做；“关于还没做的”与正文矛盾 | 删除/重写过期段落，保留历史只到对应版本或指向路线图；检查引用 | 已修复 |
| GATE-111 | P2 | `docs/roadmap.md`；`tools/docs/align_roadmap.py`；`docs/MAINTAINER.md` 168-171 | roadmap 已改 40 行摘要，align_roadmap 仍找旧 `- [ ]` 清单，未接门禁；维护手册仍要求给 roadmap 做完项打勾（无此格式） | 归档/重写对齐工具或移除失效说明，以现行 roadmap 为准 | 已修复（流程说明与 roadmap 已对齐；旧 align_roadmap 脚本未改） |
| GATE-112 | P2 | `docs/design/DESIGN-SYSTEM.md` 12-13、82-86、170-172；`docs/design/FIGMA.md` 41、83、121-128 | 设计文档多处漂移：设置窗称980×660 实际主窗780×596；按钮32/下拉30-32 实际统一28；工具9项实际10项含选择；同时称浅色未出稿与已覆盖；Figma称工具单字占位但已矢量图标；OCR/滚轮/历史/贴图稿状态与实现混淆 | 区分“程序已实现尺寸/设计稿历史/当前代码事实”，更新过期数字和口径 | 已修复 |
| GATE-113 | P2 | `docs/HANDOFF.md` 3165、3186；`tools/docs/check_refs.py` 90、117-122 | 顶级节号 ## 50 重复（设置三处收尾/毛玻璃底板），check_refs 只查集合存在性看不到重号；HANDOFF 多处 tab 吃路径（2693-2698、3115、3252）；CHANGELOG 13 同样 | 重号改51并同步后续引用/检查器禁止重复；修 `tools\probe` 等坏字面文字；check_refs 覆盖 docs/design/*.md | 已修复 |
| GATE-114 | P3 | `README.md` 182-191；`docs/RELEASES.md` 61-65 | README 性能表是0.1.54旧包数据但未注明版本/条件；0.1.66 后“托盘待命私有内存约29MB”只对从未开过窗成立（开过约51.5MB常量），冷启动数字未复测；RELEASES 把竖排/旋转限制泛称内置，在线OCR已支持 quad/整页竖排；§73指引不含实际启动命令 | 标注版本/测量条件，区分内置与在线限制，指向正确工具说明 | 已修复 |
| GATE-115 | P3 | `tools/probe/run_all.ps1`；`docs/MAINTAINER.md` 12、15、83、160-161 | 维护手册门禁步骤漏 docs references；-WithProbes 只跑 Quick 26/32，不是全部；Drag 实为等250ms→按下→200ms→重锚→120ms→12步，不是“MoveTo后150ms”；leak_probe 默认60轮不是120；Quick 实际包含 idle_trim_probe；全 SKIP 退出0标 RESULT PASS 但表格单列 SKIP | 更新操作文档数字，run_all 结论明确 SKIP 不算通过（探针脚本按用户规则不改行为但要清晰）；不要引用不存在临时探针数字当可复现 | 已修复 |
| GATE-116 | P3 | `docs/config-audit.md` 112、`docs/MAINTAINER.md` 137 等 | 多处数字/证据过期：config-audit 说 Quick 20个实际26；文档引用的 target/tmp 一次性测量脚本已不存在；README 写8.6MB而当前zip/exe字节数略有变化；全量文档多处“已全绿”与实际门禁 fail-open 冲突 | 统一数字来源/日期/版本；本轮验证结果以新门禁日志和 docs/BUG-AUDIT.md 为准 | 已修复 |

## 4. 修复验收记录（截至 0.1.98）

### 4.1 台账结果

截至 0.1.98 共 **165 项**：**已修复 155 项**、**待后续 10 项**，无部分修复项。
0.1.71 第一轮已修复 73 项；0.1.72 第二轮累计到 99 项；0.1.73 第三轮再修复 8 项（含补齐两项部分修复）；
0.1.74 根据用户 0.1.73 实机截图新增并修复 CUTER-021～025 五项界面/焦点回归；
0.1.75 针对用户反馈“托盘 hover 仍延迟 2–3 秒”新增并修复 CUTER-026（首帧 velocity=0 + 子视口未点名重绘）；
0.1.76 再修复 CUTER-027（GetCursorPos 轮询覆盖 hover + 16ms 自驱重绘），并按用户截图/美化需求修复
CUTER-028 吸附行文案重叠、CUTER-029 不透明度不可读、CUTER-030 托盘菜单与 More 弹层统一美化。
0.1.77 再修 CUTER-031（GetCursorInfo/Visible 导致 hover 轮询失效 → 直接 GetCursorPos）、
CUTER-032（新遮罩丢鼠标事件 → GetAsyncKeyState 全局轮询驱动框选）、CUTER-033 工具条灰色垫层、
CUTER-034 选区内四向移动光标、CUTER-035 未选区先闪暗。
0.1.78 沿“仍然卡 2 秒/仍闪”继续查架构底层并修复：CUTER-036 UI 线程同步 UIA（CORE-026 转正）、
CUTER-037 遮罩首帧 2400×1350 后再缩回的 ppp 延迟 bug、CUTER-038 透明遮罩/清屏色、
CUTER-039 宿主 15ms 帧泵加固。**0.1.79 实机反馈暴露 CUTER-039 是回归：帧泵 WM_PAINT 洪泛使遮罩重绘饥饿、
桌面卡死；已完全回退（CUTER-040），CUTER-039 改记待后续。** 剩余 10 项主要是需要多屏/旋转真机的 DXGI 问题、贴图每窗口 DPI/像素统一、
滚动采集锁内匹配性能和 `history.limit=0` 的产品语义确认。没有把静态推断标成已修复。
0.1.80 开始落实 sniplite 调研的第一阶段：焦点确认立即 +32ms 重试（CUTER-041）；完整预建窗口重构待后续。
0.1.81 阶段 2 默认把全屏遮罩迁到“借用的预建根窗口”呈现层（cloak→首帧→reveal→焦点，CUTER-042），
保留 `CUTER_OVERLAY_DEFERRED=1` 回退；托盘菜单仍未迁移，CUTER-039 仍待后续。
0.1.82 修 root-host 首次截图的字体未装载乱码（CUTER-043）与异步 UIA 刷新导致的吸附高亮闪烁（CUTER-044）。
0.1.84 重做紧凑 root-host 托盘菜单（CUTER-045），修 CI 门禁（MSRV 1.95/cargo-deny/i18n UTF-8），并完成第一大批
规范存量拆分（core 超长清零，UI 全模块、app.rs 主要声明函数拆分；剩余 app 存量继续）。

### 4.2 补齐的本地验证环境（均在仓库外）

- MSVC Build Tools + Windows 11 SDK：按用户要求在 `D:\Program Files\Microsoft Visual Studio\2022\BuildTools`
  安装 VCTools（MSVC 14.44.35207、Windows SDK 10.0.26100.18）；此前用官方离线布局先下到用户目录，
  最终用 `--installPath` 指定 D 盘，安装器退出 0。Windows SDK 的官方注册路径仍为
  `C:\Program Files (x86)\Windows Kits\10`（SDK 安装器的标准位置），构建读取的是已安装的 D 盘 MSVC。
- 在 MSVC 补齐前，使用仓库外 GNU 宿主 Rust (`stable-x86_64-pc-windows-gnu`) + 便携 MinGW-w64
  完成预验证并修复集成编译问题。最终验收使用原项目要求的 MSVC 目标。
- 本机 DSH `pwsh` 实为 PowerShell **7.7.1 Core**；仓库探针/门禁脚本改为优先 `pwsh`、回退 5.1。

### 4.3 最终实跑证据（2026-12-19，Windows x64 / MSVC 14.44.35207）

| 项目 | 命令/产物 | 结果 |
|---|---|---|
| 全量单测 | `cargo test --workspace` | **415 passed / 0 failed / 11 ignored**（core 198 + ui 140 + ocr_windows 6 + doctest 1 + app 70）；ignored 为需交互桌面/外网/模态框的既有项 |
| clippy | `cargo clippy --workspace --all-targets -- -D warnings` | **exit 0**（仅 Cargo manifest 的既有未使用 workspace 字段/依赖提示，无 rustc lint 错误） |
| i18n | `extract_keys.py` → `en_table.py --write` | keys 484、entries 500、MISSING 0 |
| 文档引用 | `python tools/docs/check_refs.py` | exit 0（12 个文件，HANDOFF 95 个唯一小节） |
| 配置审计 | `python tools/docs/audit_config.py` | exit 0（所有配置字段有读者；脚本局限已写入文档） |
| 探针源码纪律 | 34 个 `tools/probe/*.ps1` 字节扫描 | 纯 ASCII、无 BOM，0 违规 |
| 发布构建 | `cargo build --release` | 成功，`target/release/cuter.exe` 9,141,760 字节，FileVersion 0.1.71 |
| 便携包 | `tools/package/portable_zip.ps1` | 成功，`dist/cuter-0.1.71-portable-x64.zip` 4,387,295 字节；便携运行自检 PASS，per-user log untouched=True |
| 安装包 | `tools/package/build_installer.ps1`（Inno Setup 6.7.3） | 成功，`dist/cuter-0.1.71-x64-setup.exe` 约 5.12 MB，FileVersion 0.1.71，ProductName Cuter |

### 4.4 未做的验证（明确边界）

- 未批量运行 32 个桌面探针：它们会修改 `%APPDATA%\Cuter\config.toml`/注册表/抢键盘/弹模态窗口并安装真实安装包，
  需要交互式桌面会话且会产生本机副作用；因此本轮只跑无头单测/clippy/构建和便携包脚本，
  **不声称桌面端到端探针已通过**。
- 11 个 ignored 测试未执行：它们依赖真实桌面截图、模态另存为对话框、外网或 Paddle 服务。
- GNU 跨工具链结果仅作辅助（同样全部单测通过），不计入 MSVC 发布物证据。
- 安装包的静默安装/卸载/自启端到端探针（`installer_e2e.ps1`）会真实改注册表与已安装程序，未自动运行；
  安装包只验证了构建成功和版本资源，便携包已做解压自运行与日志隔离自检。

### 4.5 第二轮（0.1.72）新增修复与最终验收

第二轮新增修复 26 项、把 4 项部分修复补齐为已修复：光标热点（CORE-027）、IPv6 URL（CORE-103）、
滚动空白带检测与换向步长（CORE-041/044）、安全早停（CORE-042 部分）、配置/历史非覆盖备份与唯一临时文件
并发替换（CORE-102/105）、确认/取色器/焦点/翻译/横向进度/贴图不透明度（UI-049/051/052/054/055/057）、
历史可见行虚拟化与 OCR 完善（PIN-074/077/080）、辅助窗隐藏与贴图几何恢复（CUTER-011/015）、
无界面唯一输出/控制台句柄/waker 生命周期（CUTER-019、APP-081/093）、设计文档口径（GATE-112/116）。

最终实跑（Windows x64 / MSVC 14.44.35207 / Windows SDK 10.0.26100.18，版本 0.1.72）：

| 项目 | 结果 |
|---|---|
| `cargo test --workspace` | **448 passed / 0 failed / 11 ignored**（app 79 + core 209 + ui 153 + ocr_windows 6 + doctest 1） |
| `cargo clippy --workspace --all-targets -- -D warnings` | **exit 0** |
| i18n | keys 487 / entries 503 / MISSING 0 |
| 文档引用 | exit 0（12 个 Markdown 文件、HANDOFF 96 个唯一小节） |
| release 构建 | `target/release/cuter.exe` 9,170,944 字节，FileVersion 0.1.72 |
| 便携包 | `dist/cuter-0.1.72-portable-x64.zip` 4,399,661 字节，自检 PASS，per-user log untouched=True |
| 安装包 | `dist/cuter-0.1.72-x64-setup.exe` 5,380,208 字节，FileVersion 0.1.72 |

仍未批量运行桌面探针与 installer_e2e（原因同 4.4，桌面/注册表副作用需真机交互）；11 个 ignored 未执行。
剩余 16 项待后续 + 2 项部分修复（CORE-042 缓存/粗筛、PIN-066 运行时精确副屏工作区）见台账逐项状态。

### 4.6 第三轮（0.1.73）最终验收

第三轮补齐 8 项：CORE-042（上一帧签名缓存）、PIN-078（256 MiB 像素撤销预算）、
APP-082（跨进程日志锁与每写重开）、APP-086（IPC 命名信号量计数）、UI-056（英文顶栏真实测宽/两行）、
UI-058（480×320 窄屏工具条与弹窗）、PIN-066（宿主传真实显示器绝对矩形）、CUTER-020（滚动取消 unpark+join+复检）。

最终实跑（Windows x64 / MSVC 14.44.35207 / Windows SDK 10.0.26100.18，版本 0.1.73）：

| 项目 | 结果 |
|---|---|
| `cargo test --workspace` | **467 passed / 0 failed / 11 ignored**（app 85 + core 212 + ui 163 + ocr_windows 6 + doctest 1） |
| `cargo clippy --workspace --all-targets -- -D warnings` | **exit 0** |
| i18n | keys 487 / entries 503 / MISSING 0 |
| 文档引用 | exit 0（12 个 Markdown 文件、HANDOFF 97 个唯一小节） |
| release 构建 | `target/release/cuter.exe` 9,185,792 字节，FileVersion 0.1.73 |
| 便携包 | `dist/cuter-0.1.73-portable-x64.zip` 4,411,231 字节，自检 PASS，per-user log untouched=True |
| 安装包 | `dist/cuter-0.1.73-x64-setup.exe` 5,387,230 字节，FileVersion 0.1.73 |

最终台账：117 项中 **107 已修复、0 部分修复、10 待后续**。剩余 10 项：
CORE-026（UIA 跨进程超时）、CORE-028/029 与 CUTER-006/007/008（DXGI 多屏/旋转/首帧/内嵌光标/ACCESS_LOST）、
PIN-063/APP-100（每窗口 DPI 统一）、APP-101（滚动 worker 锁内匹配性能）、CORE-106（`history.limit=0`
关闭后的旧历史显示语义需产品确认）。它们依赖缺位的硬件/故障注入或较大架构/产品决策，未在无证据时冒险改动。
桌面 32 探针与 installer_e2e 仍未批量运行；11 ignored 未执行。

### 4.7 用户 0.1.73 实机反馈（0.1.74）最终验收

新增并修复 CUTER-021～025：弹窗宽度反馈环、托盘菜单 hover 活动帧、设置滚动裁切、侧栏 hover 对比度、
设置窗可见时再截图的根窗口焦点抢占。台账累计 **122 项：112 已修复、0 部分修复、10 待后续**。

| 项目 | 结果 |
|---|---|
| `cargo test --workspace` | **473 passed / 0 failed / 11 ignored**（app 90 + core 212 + ui 164 + ocr_windows 6 + doctest 1） |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | **exit 0** |
| i18n | keys 487 / entries 503 / MISSING 0（许可证文案并发变更后已重新生成 table） |
| 文档引用 | 13 个 Markdown 文件、HANDOFF 98 个唯一小节；配置审计 exit 0 |
| release | `target/release/cuter.exe` 9,193,984 字节，FileVersion 0.1.74 |
| 便携包 | `dist/cuter-0.1.74-portable-x64.zip` 4,412,230 字节（SHA-256 `30D6F08F3A5BE79ED3E3A11A1280354ED37C1AC4E02142914816F9E2803D6939`），自检 PASS，per-user log untouched=True |
| 安装包 | `dist/cuter-0.1.74-x64-setup.exe` 5,378,781 字节（SHA-256 `D09A1F2CCB573BDB338C2ED011B4ED9FCDBF35C619024FEE6C12257045DA3965`），FileVersion 0.1.74 |

新增回归：工具栏 More 弹窗多帧宽度（12 帧 hover 宽度稳定）、设置滚动文字绘制裁切 top、设置行 clip 求交、
侧栏 hover 双主题对比度、根窗口恢复等待、延迟视口活动帧。**桌面真实键鼠探针仍未批量复跑**；
11 ignored 未执行。用户现场第二条（托盘 hover）与第五条（设置窗可见→Alt+C 后 Esc/鼠标）建议在
0.1.74 交互式真机上再验一遍；它们的根因与修复分别由活动帧/状态机单测锁住。

### 4.8 托盘 hover 延迟补充修复（0.1.75）

用户反馈 0.1.74 的托盘 hover 仍有 2–3 秒延迟。新增 CUTER-026 并修复：
`pointer.is_moving()` 首帧因 egui velocity 需 3 帧历史而为 false，改为 `time_since_last_movement() < 0.75s`；
根 `logic()` 打开托盘菜单时每帧显式 `request_repaint_of(tray_menu_viewport_id())`，因为父视口重绘不带动子视口。
新增 app「首帧 velocity=0 仍排 hover 补帧」和 cuter-ui「首帧 PointerMoved 的同一 pass 画出 accent_subtle」单测。

| 项目 | 结果 |
|---|---|
| `cargo test --workspace --locked` | **475 passed / 0 failed / 11 ignored**（app 91 + core 212 + ui 165 + ocr_windows 6 + doctest 1） |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | **exit 0** |
| i18n | keys 487 / entries 503 / MISSING 0 |
| 文档引用 | 13 个 Markdown 文件、HANDOFF 99 个唯一小节；配置审计 exit 0 |
| release | `target/release/cuter.exe` 9,195,008 字节，FileVersion 0.1.75 |
| 便携包 | `dist/cuter-0.1.75-portable-x64.zip` 4,412,938 字节（SHA-256 `6418FAF0BD9B3C06FAF08AB1AEDEFE2E0B343F8083307DAB69893EE3C1310A12`），自检 PASS，per-user log untouched=True |
| 安装包 | `dist/cuter-0.1.75-x64-setup.exe` 5,379,514 字节（SHA-256 `B0B774E0F010B8F20AD07D748F0894F2C86B7D5E73EEFA1F1D930D342D63888F`），FileVersion 0.1.75 |

台账累计 **123 项：113 已修复、0 部分修复、10 待后续**。本机 CUA `systemInput=false`，
不能注入真实系统鼠标；用窗口消息 + headless 验证了事件到达时同帧绘制和补帧条件。
真实右键托盘 + 真实鼠标的 2–3 秒延迟是否消失仍需用户复验；若仍复现，下一轮应记录
CursorMoved→子视口 pass→hovered 的日志时间戳以区分事件到达/帧调度。桌面探针未批量运行；11 ignored 未执行。

### 4.9 托盘 hover 轮询兜底 + 菜单美化（0.1.76）

用户 0.1.75 复测仍反馈“菜单已显示但移动后阴影迟迟不亮 2–3 秒”，并截图指出吸附行文字/对勾重叠、
贴图不透明度只看得到一个点，同时要求托盘菜单与截图 More 弹层统一美化。

- CUTER-027：托盘菜单打开期间 16ms 自驱重绘；宿主每帧 GetCursorPos+inner_rect/ppp 换算为
  `TrayPanelInput.hover_pointer`，直接 `rect.contains` 覆盖 hover；新增不依赖 PointerMoved 的组件测试。
- CUTER-028：窗口吸附改成两行开关项（标题/说明 + 独立 18pt 勾选框），形状测试断言可见文字不碰勾选框。
- CUTER-029：不透明度自定义高对比轨道/已填充段/圆形手柄 + 百分比，整行可点拖；映射范围测试。
- CUTER-030：新增共用 `menu_style`（30pt 行高、圆角 8 hover、分组小标题、细分隔线、键帽、checkbox）；
  托盘 300pt 三组 + 图标/快捷键胶囊/版本胶囊，More 264pt 统一行/键帽/分组；修复 egui
  `default_area_size=400pt` 把新弹层锁在 400 高的首帧问题（`Area.default_height(size.y)`，实测 494）。

| 项目 | 结果 |
|---|---|
| `cargo test --workspace --locked` | **479 passed / 0 failed / 11 ignored**（app 92 + core 212 + ui 168 + ocr_windows 6 + doctest 1） |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | **exit 0** |
| i18n | keys 485 / entries 501 / MISSING 0 |
| 文档引用 | 13 个 Markdown 文件、HANDOFF 100 个唯一小节；配置审计 exit 0 |
| release | `target/release/cuter.exe` 9,201,152 字节，FileVersion 0.1.76 |
| 便携包 | `dist/cuter-0.1.76-portable-x64.zip` 4,415,265 字节（SHA-256 `AC9B2D85CE11378A8E5C8E27CEA35FF09018FA57DF211721C209328055187FD9`），自检 PASS，per-user log untouched=True |
| 安装包 | `dist/cuter-0.1.76-x64-setup.exe` 5,381,420 字节（SHA-256 `BFD45F7CB180D13593C5AA76038AFF9D6404B1376321AB51B336B940451B021B`），FileVersion 0.1.76 |

台账累计 **127 项：117 已修复、0 部分修复、10 待后续**。本机 CUA `systemInput=false`，且隔离探针的
`getApp` 授权请求超时（未授权），所以本轮未用 cua 操作探针；视觉/交互由 headless 形状与坐标测试验证。
真实鼠标 hover 路径需用户 0.1.76 实机复验；如果 GetCursorPos 轮询仍慢，应增加子视口每帧时间戳日志定位。
桌面探针仍未批量运行；11 ignored 未执行。

### 4.10 截图输入/光标/闪暗与托盘 hover 收尾（0.1.77）

用户 0.1.76 截图反馈 5 项：托盘 hover 仍有；启动截图立即拖动异常；工具条灰边；选区内四向光标；开场先闪暗。

- CUTER-031：0.1.76 轮询调用 `cursor_position()`（GetCursorInfo 要求 CURSOR_SHOWING）；某些光标状态返回 None
  后回退迟到事件。新增直接 GetCursorPos 的 `pointer_position()`，托盘 hover/定位/遮罩轮询全改用它。
- CUTER-032：新建遮罩丢按下/移动的问题用宿主全局 GetCursorPos + GetAsyncKeyState 驱动
  `Overlay::set_polled_pointer`；Overlay::ui 的 cursor 与 handle_pointer 的 press/move/release 使用轮询状态。
  新增无 egui 指针事件的精确 200×160 选区测试。
- CUTER-033：工具条灰边来自 `toolbar rect.expand(6)` 的毛玻璃垫层，不是阴影；已移除。
- CUTER-034：Select 在选区内悬停曾用 Grab→Windows IDC_SIZEALL 四向箭头；改 Default，仅 Drag::Move 用 Grabbing。
- CUTER-035：无选区时不再压暗整屏（Color32::WHITE），开始拖出选区后才用 DIM_TINT；取消未选区不再闪暗。

| 项目 | 结果 |
|---|---|
| `cargo test --workspace --offline` | **482 passed / 0 failed / 11 ignored**（app 92 + core 212 + ui 171 + ocr_windows 6 + doctest 1） |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | **exit 0** |
| i18n | keys 485 / entries 501 / MISSING 0 |
| 文档引用 | 13 个 Markdown 文件、HANDOFF 101 个唯一小节；配置审计 exit 0 |
| release | `target/release/cuter.exe` 9,198,080 字节，FileVersion 0.1.77 |
| 便携包 | `dist/cuter-0.1.77-portable-x64.zip` 4,413,945 字节（SHA-256 `43785AA010093426C69A0E57A8076ED857863802CF5D5E96B06C1C3018F50CA7`），自检 PASS，per-user log untouched=True |
| 安装包 | `dist/cuter-0.1.77-x64-setup.exe` 5,380,679 字节（SHA-256 `62198C93EC2BB8D1626E1A34DF754839FB6CCA00851E430C85A6545C14863DA9`），FileVersion 0.1.77 |

台账累计 **132 项：122 已修复、0 部分修复、10 待后续**。CUA `systemInput=false` 且探针授权超时；
真实系统鼠标未注入验证。隔离 `--tray-menu` 调试日志确认 16ms 帧持续、inner_rect/ppp/local 换算正确；
`cursor_position`→`pointer_position` 的容错缺口是本轮额外发现。桌面探针未批量运行；11 ignored 未执行。

### 4.11 用户 0.1.77 仍卡 2 秒/仍闪：架构底层检查与修复（0.1.78）

用户怀疑“架构基层哪里有问题”。沿这个方向查到四项，不再只补表面事件：

1. **CUTER-036 / CORE-026：控件级吸附同步跨进程 UIA。** UI 线程在悬停每帧同步调用
   `IUIAutomation`（无超时），普通窗口 10~30ms，某次 227ms，Chromium/Electron 可到秒级；
   期间鼠标/轮询/重绘全停。改为 `ControlWorker` 后台线程 + mpsc + 非阻塞缓存；未到时窗口级吸附兜底。
   新增“假 provider 睡 250ms，UI 轮询必须立即返回并随后拿到矩形”的回归测试。
2. **CUTER-037：遮罩首帧被创建成 1.25 倍。** `ctx.set_pixels_per_point(1.0)` 下一次 pass 才生效，
   原代码同帧把物理 bounds 当逻辑点传给 eframe，125% 下实际创建 2400×1350；下一帧 GeometryFix
   再缩到 1920×1080。0.1.77 与未改前 0.1.78 的孤立 `--capture` 日志都抓到
   `内尺寸=[2400.0 1350.0] 目标=[1920.0 1080.0] 第1次`；修后第一 pass
   `内尺寸=[1920.0 1080.0]` 直接匹配。新增 builder ppp 换算测试。
3. **CUTER-038：透明遮罩清屏色闪。** 遮罩 builder 加 `with_transparent(true)`，且 overlay 存在期间
   `clear_color` 返回透明；从创建到首帧透出桌面。isolated `--capture` 0.1.78 首帧可见、无创建失败。
4. **CUTER-039：宿主帧泵。** 遮罩/托盘打开期间独立线程每 15ms 点名视口 + `wake.nudge()`，
   不再赖 eframe 子视口自驱重绘/系统鼠标事件来“下一帧”。关闭即停，设置窗/待机不启动。

| 项目 | 结果 |
|---|---|
| `cargo test --workspace --offline` | **484 passed / 0 failed / 11 ignored**（app 93 + core 212 + ui 172 + ocr_windows 6 + doctest 1） |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | **exit 0** |
| i18n | keys 485 / entries 501 / MISSING 0 |
| 文档引用 | 13 个 Markdown 文件、HANDOFF 102 个唯一小节；配置审计 exit 0 |
| release | `target/release/cuter.exe` 9,233,920 字节，FileVersion 0.1.78 |
| 便携包 | `dist/cuter-0.1.78-portable-x64.zip` 4,430,932 字节（SHA-256 `B60FF970C5DD7E7C06017CBB455C580BFE633F4FC4EDACF08A4C232FAA269FC7`），自检 PASS，per-user log untouched=True |
| 安装包 | `dist/cuter-0.1.78-x64-setup.exe` 5,388,089 字节（SHA-256 `B26FD14279BD93EB21B688BA1632060466F0C3B29A18DF4F24255836E5379DA5`），FileVersion 0.1.78 |

台账累计 **136 项：127 已修复、0 部分修复、9 待后续**（CORE-026 转已修复）。
本机 CUA `systemInput=false`，不能真实录屏/拖动验证；但已完成 isolated `--capture` 首帧几何与显示冒烟、
真实托盘右键 + 真实光标 hover 时序探测（菜单约 190ms 出现；hover 轮询坐标在 ~30ms 内从旧行变新行；
探测里的 CopyFromScreen 截图会临时卡住绘制，不能当作应用帧率证据）。真实桌面探针/11 ignored 未批量运行。

### 4.12 0.1.78 卡死回归排查与 0.1.79 回退（2026-12-23）

用户：“这个版本开始截图会直接桌面卡死。” 排查不是继续加修复：

1. 用 0.1.78 release 在隔离环境 `--capture` 打开遮罩。窗口可见、首帧冻结图正常，但之后悬停/拖动
   不进入 UI：debug 日志只有首帧 UIA，进程 Responding=true 但不再产生帧。CPU 低、主线程 Wait。
2. 给 `RepaintPump` 加临时 debug 计数并用 `CUTER_LOG=trace` 看 eframe 调度：
   - 泵线程确实每 15ms tick；root `pass nr` 一路增长到 83，持续 `RepaintNow(WindowId(root))`；
   - 遮罩窗口在首 4 帧后，`request_redraw for WindowId(overlay)` 发出但迟迟没有对应
     `RedrawRequested`/`RepaintNow`，直到 3 秒后的一个 `RepaintAt`；
   - 同时 Win32 `windows_next_repaint_times` 里遮罩窗口的 `request_redraw` 与根窗口被
     `wake.nudge()` 的 WM_PAINT 洪泛互相干扰：WM_PAINT 是低优先级消息，根窗口一直被泵叫醒画新帧，
     遮罩内部 paint 被饿死。故不是 UIA/transparent 引起的卡死，而是 0.1.78 新增的帧泵。
3. 删除 `RepaintPump`（不再有 overlay_pump / tray_menu_pump）后，同环境重测：
   - debug `--capture`：UIA 控件探测约每 200ms 连续刷新；真实鼠标 400,300→800,600 拖动，
     `遮罩按下`/`遮罩松开` 在 120ms/80ms 内出现；
   - 真实 Alt+C 热键启动：首帧 +379ms，overlay 为 GetForegroundWindow，UIA 连续，拖动正常；
   - release 0.1.79 同样在 1.5s 内响应拖动，Responding=true，CPU 约 3.4s（含 debug 日志）。
   结论：0.1.78 真正新增的卡死来自 CUTER-039 帧泵，0.1.79 回退；异步 UIA/CREATION_PPP/透明遮罩保留。

| 项目 | 结果 |
|---|---|
| `cargo test --workspace --offline` | **484 passed / 0 failed / 11 ignored**（app 93 + core 212 + ui 172 + ocr_windows 6 + doctest 1） |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | **exit 0** |
| i18n | keys 485 / entries 501 / MISSING 0 |
| 文档引用 | 14 个 Markdown 文件、HANDOFF 103 个唯一小节；配置审计 exit 0 |
| release | `target/release/cuter.exe` 9,231,360 字节，FileVersion 0.1.79 |
| 便携包 | `dist/cuter-0.1.79-portable-x64.zip` 4,429,549 字节（SHA-256 `9624608C818FC905CE460432D908E594CB44DFD2CB12E909B7D6F4900E3AE674`），自检 PASS，per-user log untouched=True |
| 安装包 | `dist/cuter-0.1.79-x64-setup.exe` 5,387,321 字节（SHA-256 `8DD8B6D4A2BD4176A58E631E99B64E73A3A2CB45C7E67B3B971A7F5A749637DF`），FileVersion 0.1.79 |

台账 **137 项：127 已修复、0 部分修复、10 待后续**（新增 CUTER-040；CUTER-039 回退为待后续）。
这一轮是回归验证而非“全功能通过”；真实桌面探针/11 ignored 仍未批量运行。

### 4.13 0.1.80：sniplite 调研的阶段 1（焦点确认）与后续重构边界

按 `docs/ARCHITECTURE-REVIEW.md` 的方向开始实施，先落一个可独立验证的低风险件：

- `crates/cuter-app/src/desktop.rs` 新增 `UiWake::focus_window(title)`（只查本进程标题匹配的可见窗口，
  `SetForegroundWindow + SetFocus`）。
- `apply_geometry_fix` 遮罩复位路径立即确认一次，再用短命线程 32ms 后重试一次（sniplite 的
  `win_confirm_capture_focus` 模式）；不发任何重绘消息。焦点行为与 0.1.79 基线兼容。
- 0.1.80 release isolated 实测：`遮罩焦点确认（立即）=true`、`（+32ms）=true`，随后真实拖动
  400,300→800,600 正常（`遮罩按下/松开`）；未新增帧泵。
- 完整“预建/常驻原生窗口 + prime→commit→reveal→focus”仍未在本轮实施；原因是要替换 eframe
  deferred overlay 的窗口/渲染宿主，属于独立里程碑，已把阶段和验证要求写入
  `docs/ARCHITECTURE-REVIEW.md` §5，避免用半成品重构重演 0.1.78 的回归。

| 项目 | 结果 |
|---|---|
| `cargo test --workspace --offline` | **484 passed / 0 failed / 11 ignored**（app 93 + core 212 + ui 172 + ocr_windows 6 + doctest 1） |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | **exit 0** |
| i18n | keys 485 / entries 501 / MISSING 0 |
| 文档引用 | 14 个 Markdown 文件、HANDOFF 104 个唯一小节；配置审计 exit 0 |
| release | `target/release/cuter.exe` 9,233,408 字节，FileVersion 0.1.80 |
| 便携包 | `dist/cuter-0.1.80-portable-x64.zip` 4,430,450 字节（SHA-256 `B405AF3DA5A85601BDE9D3885557AA8480B6BEA5DE0C365CE75DF5CB759CE9A4`），自检 PASS，per-user log untouched=True |
| 安装包 | `dist/cuter-0.1.80-x64-setup.exe` 5,388,851 字节（SHA-256 `84B3CDF328C2829F4E7D599E22622D4D88B68FB21767B33FD34F2BE08211801F`），FileVersion 0.1.80 |

台账 **138 项：128 已修复、0 部分修复、10 待后续**（新增 CUTER-041；CUTER-039 仍为待后续）。
真实桌面探针/11 ignored 未批量运行；真实前台锁/焦点竞争仍需用户实机复验。

### 4.14 0.1.81：阶段 2 遮罩 root-host 默认切换与实测（2026-12-23）

按 `docs/ARCHITECTURE-REVIEW.md` / `docs/superpowers/plans/2026-12-23-overlay-window-host.md`：

- `overlay_host.rs` 保存物理几何/阶段；`desktop.rs` 新增窗口矩形、SetWindowPos、show/hide、标题、
  DWM cloak、hit-test 恢复；`app.rs` 根 `ui` 遮罩分支、Preparing→Cloaked→Revealed、收尾 cloak/恢复。
- 默认根部路径开启；`CUTER_OVERLAY_DEFERRED=1` 保留旧 deferred 作为回退。
- 真实 0.1.81 release（默认，不设任何环境开关）`--capture`：cloak 准备首帧 186ms、焦点立即/32ms=true；
  真实拖动 `遮罩按下/松开`；Esc 收尾后根隐藏。`--about` 设置可见→Alt+C→拖选→Enter 复制：
  设置窗恢复为 `Cuter` 可见、原几何恢复、Responding；More→设置… 真实点击成功。
- 未全自动验证：Recapture、Pin/OCR/Save/Scroll、真实托盘热键；托盘菜单仍 deferred；旧 deferred
  代码未删除（回退用）。不把这些计为已完成。

| 项目 | 结果 |
|---|---|
| `cargo test --workspace --offline` | **487 passed / 0 failed / 11 ignored**（app 96 + core 212 + ui 172 + ocr_windows 6 + doctest 1） |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | **exit 0** |
| i18n | keys 485 / entries 501 / MISSING 0 |
| 文档引用 | 15 个 Markdown 文件、HANDOFF 105 个唯一小节；配置审计 exit 0 |
| release | `target/release/cuter.exe` 9,239,040 字节，FileVersion 0.1.81 |
| 便携包 | `dist/cuter-0.1.81-portable-x64.zip` 4,434,137 字节（SHA-256 `140937459FE6400140C5F8AE827F5ABF6120604DC2CE2D300EB94E48DE2B7F68`），自检 PASS，per-user log untouched=True |
| 安装包 | `dist/cuter-0.1.81-x64-setup.exe` 5,389,910 字节（SHA-256 `618447D00EFCEC47D938E554EC7D8C41E44314ADBC3A4ADB02D9E3DD4E6A7B85`），FileVersion 0.1.81 |

台账 **139 项：129 已修复、0 部分修复、10 待后续**（新增 CUTER-042）。
真实桌面探针/11 ignored 未批量运行；托盘菜单生命周期仍待后续。

### 4.15 0.1.82：root-host 字体乱码与自动吸附闪烁修复

- CUTER-043：needs_font 加入 overlay_root；open_overlay 在构造 Overlay 前 ensure_font。
  debug 从托盘 `--capture` 实测先装载 Microsoft YaHei 再借根窗口（0.1.81 同路径无字体装载）。
- CUTER-044：异步 UIA 刷新 stale 时原地保留 previous control rect；同位置 incoming None
  不降级；moved>3px 才丢弃。新增 sticky/polled_control_rect 单测，ui 测试数 172→173。
- 全量 **488 passed / 0 failed / 11 ignored**（app 96 + core 212 + ui 173 + ocr_windows 6 + doctest 1）；
  clippy 通过；台账 **141 项：131 已修复、10 待后续**。

| 项目 | 结果 |
|---|---|
| 文档引用 | 15 个 Markdown 文件、HANDOFF 106 个唯一小节；配置审计 exit 0 |
| release | `target/release/cuter.exe` 9,239,552 字节，FileVersion 0.1.82 |
| 便携包 | `dist/cuter-0.1.82-portable-x64.zip` 4,433,866 字节（SHA-256 `FCCDE085491268897D3CDB5E03034E29087BF736AFA71F1976B55CE11FCB66C4`），自检 PASS，per-user log untouched=True |
| 安装包 | `dist/cuter-0.1.82-x64-setup.exe` 5,390,726 字节（SHA-256 `0ED1C2AD656A252F7FDE3890A7D682CCA970EE51DA4567F651E1DF753C0ACDEC`），FileVersion 0.1.82 |

自动窗口吸附真实 Chrome 返回需用户 0.1.82 实机复验；桌面探针/11 ignored 未批量运行。

### 4.16 0.1.83：代码规范落地（root-host 新代码整改 / fmt / missing_docs / 门禁）

- 见 `docs/CODE-STANDARDS-COMPLIANCE.md`、`CHANGELOG.md` 0.1.83、`HANDOFF.md` §107。
- root-host：Win32 bool 参数→枚举；状态 bool→`Painted`/`RootSettingsReveal`；`_ =` Win32→checked+warn；
  env 开关启动一次读取；32ms/标题/env 名常量化；焦点重试线程登记 RE-007。
- fmt：`rustfmt.toml` + 全仓 `cargo fmt --all`，`--check` 绿；i18n 扫描器兼容换行后 7 tests 绿。
- missing_docs：core 158 + UI 113 条文档补齐；core/UI deny、app warn 均零告警。
- 首批存量拆分：`parse_paddle_response` → 4 个纯 helper（≤50 行、≤4 参数）；其余技术债仍登记。
- CI 新增 fmt/msrv1.88/audit/deny + deny.toml；远程 job 未在本地执行，首次 CI 待确认。

验证（0.1.83）：**488 passed / 0 failed / 11 ignored**（app96 + core212 + ui173 + ocr_windows6 +
doctest1）；clippy `-D warnings`、fmt `--check` 通过；release `--capture` 真实拖动+Esc 通过。

| 项目 | 结果 |
|---|---|
| 文档引用 | 24 个 Markdown 文件、HANDOFF 107 个唯一小节；配置审计 exit 0 |
| release | `target/release/cuter.exe` 9,243,136 字节，FileVersion 0.1.83 |
| 便携包 | `dist/cuter-0.1.83-portable-x64.zip` 4,434,954 字节（SHA-256 `411447E36016C3A208A733E5F82DA311B48F3F69E514E66039B422A35846B5D1`），自检 PASS，per-user log untouched=True |
| 安装包 | `dist/cuter-0.1.83-x64-setup.exe` 5,390,831 字节（SHA-256 `B510B47F2494C46CF8FA6D71F72BB2731643719DDB39622E2EE542D0B662ABD8`），FileVersion 0.1.83 |

`cargo-audit`/`cargo-deny`/CI 远程 job 未本机运行；存量大函数/多参数函数尚未全部治理；日志仍 `log`（RE-001）。

### 4.17 0.1.84：紧凑 root-host 托盘菜单、CI 门禁全绿与规范存量第一批

- 见 `CHANGELOG.md` 0.1.84、`HANDOFF.md` §108、`CODE-STANDARDS-COMPLIANCE.md` §6。
- CI run **51353070914**（41e5cd7，托盘+CI修复后）fmt/msrv(1.95)/audit/deny/windows **全部 success**。
- 托盘 debug 实测：125% 下物理310×383（248×306 点）；真实点击设置成功；Esc 托盘模式隐藏；设置可见+第二实例
  `--tray-menu` 后 Esc 恢复设置窗口（同 HWND）；旧 deferred tray 闭包/字段/翻译已删。
- 存量：core 超长清零、bool/let_清零（5 个 WinHTTP FFI 参数例外）；UI 全模块大函数拆分、toolbar draw_icon 27图标 token 对比一致；
  app.rs declare_viewports 471→24、logic/paint_control/section_* 等仍余约35个 >50行 + 若干参数/let_；desktop/main/
  save_dialog 等仍余候选；数值字面量部分常量化。未声称规范存量全部清零。
- 测试：**488 passed / 0 failed / 11 ignored**；clippy -D warnings、fmt --check 通过；i18n keys 483 / entries 499 / MISSING 0；
  日志仍 `log`（RE-001）；RE-005 更新为本地离线 deny 通过、advisory 由 CI 跑。

| 项目 | 结果 |
|---|---|
| 文档引用 | 24 个 Markdown 文件、HANDOFF 108 个唯一小节；配置审计 exit 0 |
| release | `target/release/cuter.exe` 9,234,944 字节，FileVersion 0.1.84 |
| 便携包 | `dist/cuter-0.1.84-portable-x64.zip` 4,433,790 字节（SHA-256 `BC82B3DE57E5EEFB824AD6DA64778D88B9F6D457068845D1B0EEBEA2DFABFBD4`），自检 PASS，per-user log untouched=True |
| 安装包 | `dist/cuter-0.1.84-x64-setup.exe` 5,391,264 字节（SHA-256 `5218D2A89371D6B3EB4470E465224DDEE4F7372BFAC6D8647FD78598DE354CEF`），FileVersion 0.1.84 |

桌面探针未批量运行；0.1.84 的规范存量仍有剩余，目标继续 active。

### 4.18 0.1.85：代码规范存量收口（函数长度 / bool / unsafe / env 审计）

- 见 `CHANGELOG.md` 0.1.85、`HANDOFF.md` §109、`CODE-STANDARDS-COMPLIANCE.md` §8。
- app.rs 剩余 31 个 >50 行函数→15→0（测试函数豁免）；app 平台文件 desktop/main/icon/single_instance 拆完；
  core/UI/app 非测试 >50 行 0（core FFI 声明/json 字符串启发式误报除外）；bool 位置参数 core/UI/app 0；
  >4 参数仅 5 个外部 WinHTTP FFI 声明（Rule-Exception）；生产 let_ Result 仅 2 处带注释写回适配；
  unsafe 生产 191 站点缺 SAFETY 22→0；9 处 env 读取审计登记 RE-009。
- 验证：**488 passed / 0 failed / 11 ignored**；clippy -D warnings、fmt --check 通过；i18n 483/499/0；
  docs 24 文件/HANDOFF 109 节；CI f81761f run 51360312199、0.1.85 run 51368825993（977ac0c）与
  51369105136（78db2d4）的 fmt/msrv/audit/deny/windows 全部 success。

| 项目 | 结果 |
|---|---|
| release | `target/release/cuter.exe` 9,119,744 字节，FileVersion 0.1.85 |
| 便携包 | `dist/cuter-0.1.85-portable-x64.zip` 4,411,934 字节（SHA-256 `77A7B7A21886284F7AC4099370B13DF812392F211F15C41AF60ABBC5F48F6BFB`），自检 PASS，per-user log untouched=True |
| 安装包 | `dist/cuter-0.1.85-x64-setup.exe` 5,380,927 字节（SHA-256 `DD7733535289B8FDDD05E0AC73B4C60CBF8FF9BBD0084A166B657603BD83214A`），FileVersion 0.1.85 |

数值字面量常量化/绘图坐标常量仍可作为后续美化项；桌面探针未批量运行；日志仍 `log`（RE-001）。目标仅剩 DPI/DXGI 真机待办与最终确认。

### 4.19 0.1.86：截图设置/More 弹层内鼠标光标修复

- 见 CUTER-046、`CHANGELOG.md` 0.1.86、`HANDOFF.md` §110。
- `ToolbarState.popup_rect` 记录真实弹层外框；`Overlay::update_cursor_icon` 对工具条本体与 popup 区域统一
  `CursorIcon::Default`；新增 `hovering_the_more_popup_uses_arrow_not_crosshair` 单测。
- 验证：**489 passed / 0 failed / 11 ignored**（UI 174）；clippy -D warnings、fmt --check 通过；
  i18n 483/499/0；docs 24/HANDOFF 110。

| 项目 | 结果 |
|---|---|
| release | `target/release/cuter.exe` 9,119,744 字节，FileVersion 0.1.86 |
| 便携包 | `dist/cuter-0.1.86-portable-x64.zip` 4,411,996 字节（SHA-256 `4CF9B963BFD8B5C4B4440E47F96A6EFB858C77DDF83A8B9B4230719E1B4D4BAB`），自检 PASS，per-user log untouched=True |
| 安装包 | `dist/cuter-0.1.86-x64-setup.exe` 5,380,383 字节（SHA-256 `3745DCC7B1C588176CC9D2DA2D6DB861FA5A7F1C4F668FC164ACBFF66526D84E`），FileVersion 0.1.86 |

该修复为界面光标问题，用户已用 0.1.86 实机确认光标视觉正常；桌面探针未批量运行。

### 4.20 0.1.87：连续 Alt+C 重复启动多轮截图修复

- 见 CUTER-047、`CHANGELOG.md` 0.1.87、`HANDOFF.md` §111。
- 用户级截图入口统一经 `CaptureMarkers` 占用检查；已有请求/捕获/遮罩则忽略（debug 日志）；遮罩“重新截图”保留。
- 回归 `repeated_user_capture_is_ignored_while_request_or_overlay_is_active`；全量 **490 passed / 0 failed / 11 ignored**
  （app 97、UI 174、core 212、集成 7）；clippy -D warnings、fmt --check 通过；i18n 483/499/0。
- 同时确认 Cuter 已有“设置 → 截图 → 包含鼠标指针”（`capture.include_cursor` 默认 true）；关闭后 `decorate_shot` 不合成光标。

| 项目 | 结果 |
|---|---|
| release | `target/release/cuter.exe` 9,122,304 字节，FileVersion 0.1.87 |
| 便携包 | `dist/cuter-0.1.87-portable-x64.zip` 4,412,354 字节（SHA-256 `1F0729D01EFE755B40FD2C4865888AB1F7B5E414607CBA690C6A787DD192519D`），自检 PASS，per-user log untouched=True |
| 安装包 | `dist/cuter-0.1.87-x64-setup.exe` 5,381,121 字节（SHA-256 `AA2DBE01B7872077319E311D79A3CA9843BA8341CC0E088AC4B62380D6BD0404`），FileVersion 0.1.87 |

该修复待用户实机复验连续 Alt+C；Snipaste/sniplite 功能差距调研见本轮报告，未排期实现。

### 4.21 0.1.88：截图历史重做/即时删除、禁止全屏、贴图透明与右键图像处理

- 见 CUTER-048/049/050、`CHANGELOG.md` 0.1.88、`HANDOFF.md` §112。
- 历史：delete_now/clear_now 在面板内同步操作共享 store 并 request_repaint；其他动作 UiWake 立即叫醒根；UI 重做紧凑版。
- 全屏：设置根自绘标题栏去掉最大化/双击最大化，根 + OCR/历史/滚动 builder 关 maximize button，deferred 每帧还原最大化。
- 贴图：clear_color 存在 pin 时透明；border 默认 false，开启用中性 outline/圆角/随 opacity；右键新增原始/显示大小复制与四项图像处理。
- 验证：**501 passed / 0 failed / 11 ignored**（app97、core217、UI180、集成7、doctest1）；clippy -D warnings、fmt --check；
  i18n keys489/entries506/MISSING0；docs24/HANDOFF112。

| 项目 | 结果 |
|---|---|
| release | `target/release/cuter.exe` 9,127,936 字节，FileVersion 0.1.88 |
| 便携包 | `dist/cuter-0.1.88-portable-x64.zip` 4,417,415 字节（SHA-256 `8D3FE064EF5D2F65C0F0D47279C794D72F98BCA20F471F0115E88B837E03E500`），自检 PASS，per-user log untouched=True |
| 安装包 | `dist/cuter-0.1.88-x64-setup.exe` 5,383,981 字节（SHA-256 `01A9C9ABEB4AF1E84F922E95AC5F4084CF470E452024F9BD52E606F945CFE2C5`），FileVersion 0.1.88 |

以上界面/透明度/旋转/历史点击体验待用户 0.1.88 实机确认；桌面探针未批量运行。规范强制口径复核仍通过（见 CODE-STANDARDS-COMPLIANCE §9）。
CI run **51525009723**（06d748b）fmt/msrv/audit/deny/windows 全 success；后续 develop `a49dfa0` 增加贴图右键描边开关，未另行发布。

### 4.22 0.1.89：贴图透明度/阴影、右键抖动、历史内边距与颜色圆角

- 见 CUTER-051/052/053/054、`CHANGELOG.md` 0.1.89、`HANDOFF.md` §113。
- 贴图：投影只画外侧并随 opacity 缩放；旧配置一次迁移关闭描边；右键描边开关进入发布。
- 右键：`PinAction::MenuResize` 点单位撑窗，窗口足够大时不再挪/缩；菜单更紧凑（行高28/分隔6/总高437）。
- 历史：18/16 内边距、去重复标题、行卡片描边；颜色色块改圆角自绘按钮。
- 验证：**502 passed / 0 failed / 11 ignored**（app97、core217、UI181、集成7、doctest1）；clippy -D warnings、fmt --check；
  i18n keys490/entries507/MISSING0；docs24/HANDOFF113。

| 项目 | 结果 |
|---|---|
| release | `target/release/cuter.exe` 9,136,128 字节，FileVersion 0.1.89 |
| 便携包 | `dist/cuter-0.1.89-portable-x64.zip` 4,422,138 字节（SHA-256 `2AB5A2375CF7D41CACEDEA5747DCABE38394FCCE6C20681F09EB5D79E993B1C7`），自检 PASS，per-user log untouched=True |
| 安装包 | `dist/cuter-0.1.89-x64-setup.exe` 5,385,446 字节（SHA-256 `A6E12E3E9ED40401DF158DDC37605BC1D5CA70E7BA83BBBB56218629AE6273BF`），FileVersion 0.1.89 |

本轮修复高度依赖桌面视觉/输入行为：**尚未由 root 实机手测**，待用户 0.1.89 确认透明度、阴影、右键稳定性、历史观感与圆角色块；桌面探针未批量运行。

### 4.23 0.1.90：根 GL 透明配置与右键菜单分页（对照 sniplite 源码）

- 见 CUTER-055/056、`CHANGELOG.md` 0.1.90、`HANDOFF.md` §114。
- 源码学习：sniplite win_io.c 贴图用 WS_EX_LAYERED + UpdateLayeredWindow per-pixel alpha；阴影是 4 个独立透明 halo
  子窗；右键用原生 TrackPopupMenu 不移动窗口。
- Cuter 根因：glutin GL 配置只按 ROOT viewport transparent 申请 alpha；根 builder `.with_transparent(true)` 后日志
  `transparency: true`。隔离 release0.1.90 便携实例 opacity=0.10 实拍确认透出桌面（root 已实测此项，未纳入仓库截图）。
- 菜单分页 Root 11行350点 + Transform页；668×415·106% 常见贴图原地显示不撑窗。右键稳定性待用户实机确认。
- 验证：**502 passed / 0 failed / 11 ignored**；clippy -D warnings、fmt --check；i18n keys492/entries509/MISSING0；
  docs24/HANDOFF114。

| 项目 | 结果 |
|---|---|
| release | `target/release/cuter.exe` 9,137,152 字节，FileVersion 0.1.90 |
| 便携包 | `dist/cuter-0.1.90-portable-x64.zip` 4,422,542 字节（SHA-256 `F6D6AAC0E35258E969A424EE427FD81188CE2C6FAC1A8B0F903670864379C95D`），自检 PASS，per-user log untouched=True |
| 安装包 | `dist/cuter-0.1.90-x64-setup.exe` 5,385,500 字节（SHA-256 `95D86F7C2E17209D2213A30CAE6DC2A12F3572E9A29539F9E468D68CCAB368B4`），FileVersion 0.1.90 |

### 4.24 0.1.91：默认移除贴图投影留白画布；305点菜单真实右键不撑窗

- 见 CUTER-057/058、`CHANGELOG.md` 0.1.91、`HANDOFF.md` §115。
- 画布根因：旧 shadow=true 留7点投影+阴影，看起来就是画布/边框；0.1.91 shadow 默认 false，rev2 迁移旧配置同时关 border 与 shadow。
  关闭后窗口严格等于图片显示尺寸；真实右键截图确认810×393贴图无留白/无阴影/无边框。
- 右键变大根因：810×393@125%窗口约659×326点 < 0.1.90菜单350点，必撑窗；0.1.91菜单行高24/分隔4/内边距4/高305（实际约290点）可容纳。
- **真实桌面右键实测**：隔离debug便携实例，真实 RightClick 810×393贴图窗口中心；GetWindowRect
  before=(1110,687,1920,1080) size=810×393，after 完全一致；实拍菜单完整位于原窗内。
- 验证：**502 passed / 0 failed / 11 ignored**；clippy -D warnings、fmt --check；i18n keys492/entries509/MISSING0；docs24/HANDOFF115。

| 项目 | 结果 |
|---|---|
| release | `target/release/cuter.exe` 9,137,152 字节，FileVersion 0.1.91 |
| 便携包 | `dist/cuter-0.1.91-portable-x64.zip` 4,422,832 字节（SHA-256 `A2FB0FCC2F5FB7B4467BDF2A9BEDBF20530B67004D4652CDCEE8F3FCB5911ABD`），自检 PASS，per-user log untouched=True |
| 安装包 | `dist/cuter-0.1.91-x64-setup.exe` 5,385,680 字节（SHA-256 `3D70EEA7D356440775F3214EE2D6B5122A4D0922946791F356E639165F139679`），FileVersion 0.1.91 |

真实右键实测仅针对810×393常见尺寸；高度小于305点的小贴图仍会撑窗一次。10%透明此前已由隔离release实拍验证；最终用户旧配置迁移/无画布/右键体验待用户本机确认。

### 4.25 0.1.92：贴图右键改原生独立 TrackPopupMenu（sniplite 同款架构）

- 见 CUTER-059、`CHANGELOG.md` 0.1.92、`HANDOFF.md` §116。
- 0.1.91 对小贴图307×221仍把菜单画在窗口内→撑大；0.1.92 Windows右键 `PinAction::ShowMenu` → 宿主 `desktop::show_pin_menu`
  原生 CreatePopupMenu/AppendMenuW/TrackPopupMenu 独立系统弹窗，含图像处理/不透明度预设子菜单与勾选项；不调用 grow_for_menu。
- **release0.1.92真实实测**：隔离便携实例307×221贴图，真实RightClick窗口中心；窗口 before/after 均307×221 位于
  (1408,859,1715,1080)；EnumWindows检测到原生菜单窗口class #32768 count=1。更早debug实拍确认原生菜单在独立弹窗显示。
- 验证：502 passed/0 failed/11 ignored；clippy -D warnings、fmt --check；i18n keys492/entries509；docs24/HANDOFF116。

| 项目 | 结果 |
|---|---|
| release | `target/release/cuter.exe` 9,146,880 字节，FileVersion 0.1.92 |
| 便携包 | `dist/cuter-0.1.92-portable-x64.zip` 4,427,733 字节（SHA-256 `29805C84F332FA166D2CA6E5F950D26EF197AD7590683BC2584AD5B730D3FEDB`），自检 PASS，per-user log untouched=True |
| 安装包 | `dist/cuter-0.1.92-x64-setup.exe` 5,388,604 字节（SHA-256 `E4ADA3D29971D35F29D6E598D1A2B3ECC446323A8522884E8619E5337D2121DB`），FileVersion 0.1.92 |

用户旧配置迁移（shadow/border）与10%实际本机观感待确认；右键方案已与 sniplite 一致为原生独立菜单，release真实右键实测窗口矩形不变。

### 4.26 0.1.93：OCR UI 重做；右键取消选区同步清理标注与马赛克

- 见 CUTER-060/061、`CHANGELOG.md` 0.1.93、`HANDOFF.md` §117。
- OCR：CentralPanel 18/16 padding；标题不再重复；42:58 栏宽；复制按钮固定右侧+文本截断；底部提示去掉灰底大气泡；i18n 491/508/0。
- 右键清理：reset_selection 同步 doc.clear_annotations()；新增真实右键事件回归测试（马赛克+文字→右键→selection空/annotations空/undo redo空）。
- 验证：**503 passed / 0 failed / 11 ignored**（app97、core217、UI182、集成7、doctest1）；clippy -D warnings、fmt --check；docs24/HANDOFF117。

| 项目 | 结果 |
|---|---|
| release | `target/release/cuter.exe` 9,148,416 字节，FileVersion 0.1.93 |
| 便携包 | `dist/cuter-0.1.93-portable-x64.zip` 4,427,730 字节（SHA-256 `447FB363F8E4EC2CC4F362F8E02378542F9DAC3B61617BAA7469956CAA4AC4EC`），自检 PASS，per-user log untouched=True |
| 安装包 | `dist/cuter-0.1.93-x64-setup.exe` 5,388,526 字节（SHA-256 `C93FFDE14409F44A68FED63B2DB66FF07EF33DDD20A498F03584A1718DEE3CE9`），FileVersion 0.1.93 |

OCR UI视觉待用户实机确认；右键清理由 overlay 真实右键事件单测验证，全量测试通过。

### 4.27 0.1.94：OCR 长文本双 tooltip；鼠标直接重选清理旧标注

- 见 CUTER-062/063、`CHANGELOG.md` 0.1.94、`HANDOFF.md` §118。
- 双tooltip根因：Label::truncate默认show_tooltip_when_elided=true自动弹全文，再叠加手写on_hover_text；删手写，保留自动tooltip。
- 鼠标重选根因：drag_create直接覆盖selection，不经过reset_selection；修复为替换旧选区时doc.clear_annotations()，未超点击容差/缩放/移动不清理。
- 验证：**504 passed / 0 failed / 11 ignored**（app97、core217、UI183、集成7、doctest1）；clippy、fmt、docs24/HANDOFF118、i18n491/508/0通过。

| 项目 | 结果 |
|---|---|
| release | `target/release/cuter.exe` 9,148,416 字节，FileVersion 0.1.94 |
| 便携包 | `dist/cuter-0.1.94-portable-x64.zip` 4,427,675 字节（SHA-256 `ED03EC606E46228173B9E3714C4E36F0A2A19F4ADA2577D6503D3F55830C8B7A`），自检 PASS，per-user log untouched=True |
| 安装包 | `dist/cuter-0.1.94-x64-setup.exe` 5,388,465 字节（SHA-256 `BA419C8DC11D6713DEB3E84F4FBB5807D3837E6F85B09798637621C06E64379B`），FileVersion 0.1.94 |

OCR长文本单气泡与鼠标重选体验待用户实机确认；鼠标重选有真实按下/移动回归单测。

### 4.28 0.1.95：静态链接 MSVC CRT，发布 exe 不再依赖 VC++ 运行库

- 见 CUTER-064、`CHANGELOG.md` 0.1.95、`HANDOFF.md` §119。
- 旧 exe `dumpbin /dependents` 包含 VCRUNTIME140.dll 与 api-ms-win-crt-*；最终用户未装 VC++ Redistributable 可能缺 DLL。
- `.cargo/config.toml` 设置 `[target.x86_64-pc-windows-msvc] rustflags=["-C","target-feature=+crt-static"]`；
  0.1.95 release dumpbin 仅剩 Windows 系统 DLL，无 VCRUNTIME140/MSVCP140/UCRT；portable_zip/build_installer 新增动态CRT导入门禁。
- 实测：dumpbin 导入表如上；静态 CRT 下 cargo test 504 passed / 11 ignored、clippy -D warnings通过；
  便携包自检 PASS、per-user log untouched=True；未在全新无运行库VM实装（本机有构建工具）。

| 项目 | 结果 |
|---|---|
| release | `target/release/cuter.exe` 9,327,616 字节，FileVersion 0.1.95，静态 CRT |
| 便携包 | `dist/cuter-0.1.95-portable-x64.zip` 4,523,154 字节（SHA-256 `1A05515FBBD9CF43569694C7B45ADF485D040D024FED80A04E29C52E46D111E6`），自检 PASS |
| 安装包 | `dist/cuter-0.1.95-x64-setup.exe` 5,463,900 字节（SHA-256 `D9C2FCBCB5D792A487EDB5F9E81494EA080B1510EED48EA0C6EA46FE0C4928B6`），FileVersion 0.1.95 |

### 4.29 0.1.96：WGL上下文panic自动恢复托盘；安装版数据统一到安装目录并清理卸载

- 见 CUTER-065/066、`CHANGELOG.md` 0.1.96、`HANDOFF.md` §120。
- panic恢复：release panic=unwind，main捕获winit重新抛出panic后自动spawn --tray（防循环env）。底层WGL故障仍记录/提示；自动重启未真实复现。
- 数据统一：安装版双标记→config/logs/data-history/Screenshots在安装目录；启动最早期迁移旧AppData/LocalHistory/Pictures；Inno卸载清理。
- 本机实测升级D:\Program Files\Cuter 0.1.96 pid19124；备份恢复15张历史原图+config+logs+Screenshots到统一目录；热键7/tray正常；
  旧三处数据目录不存在；scratch实装→真实unins000.exe /VERYSILENT→exit0、目录完全删除。
- 验证：**505 passed / 0 failed / 11 ignored**（app97/core218/UI183/集成7/doctest1）；clippy -D warnings；fmt；
  dumpbin仅Windows系统DLL；便携自检PASS。README/包内README同步安装版布局与卸载语义。

| 项目 | 结果 |
|---|---|
| release | `target/release/cuter.exe` 11,287,040 字节，FileVersion 0.1.96，静态 CRT + panic=unwind |
| 便携包 | `dist/cuter-0.1.96-portable-x64.zip` 5,061,671 字节（SHA-256 `A83EAB5A3CFC22E8D638FFBDCFE435AE28B5A98907DF52A6842312936BBF395A`），自检 PASS |
| 安装包 | `dist/cuter-0.1.96-x64-setup.exe` 5,790,972 字节（SHA-256 `B3C96154B8AB8F283D49545D6E816F98AB13E91C0DDDD4F90084021496ED9E1F`），FileVersion 0.1.96 |

本机已升级到统一目录布局；底部WGL错误由自动恢复处理而非根除。文档引用检查脚本本轮运行异常耗时未完成最终全量检查。

### 4.30 0.1.97：休眠前退出旧OpenGL进程，唤醒后电源守护重建

- 见 CUTER-067、`CHANGELOG.md` 0.1.97、`HANDOFF.md` §121。
- 0.1.96日志证实：pid31336 在2026-12-28T17:53:46Z（本地12-29 01:53）休眠期间panic，错误框阻塞到11:15点击才自动重启。
- 0.1.97 power.rs：`PowerRegisterSuspendResumeNotification`(DEVICE_NOTIFY_CALLBACK)；主进程PBT_APMSUSPEND立即exit(0)；
  `--power-helper` 守护保留到PBT_APMRESUME后拉起全新--tray，重新注册热键/托盘；父正常退出helper退出。
- 实测：helper生命周期（杀父后剩余cuter=0）；隐藏env模拟suspend→resume：旧pid29072退出→helper32932→新pid29764+新helper29312+7热键，全程无panic/ERROR；
  真实物理休眠未主动触发，待用户确认。本机升级0.1.97：pid13084+helper30644，history28张保留，hotkey err1409，日志在安装目录。
- 验证：**505 passed / 0 failed / 11 ignored**；clippy -D warnings、fmt通过；便携自检PASS。

| 项目 | 结果 |
|---|---|
| release | `target/release/cuter.exe` 11,320,320 字节，FileVersion 0.1.97 |
| 便携包 | `dist/cuter-0.1.97-portable-x64.zip` 5,070,833 字节（SHA-256 `608F286BCB6EE102440765BBA76B81600B9D2B18DA2D7FED05FE9F53F5D65E39`），自检 PASS |
| 安装包 | `dist/cuter-0.1.97-x64-setup.exe` 5,796,416 字节（SHA-256 `0FE006BBEBA8F956AFE9892C4C36B55C94BCD058D58E620155BBC27DBC092F07`），FileVersion 0.1.97 |

真实物理休眠唤醒未自动触发测试；模拟电源通知和进程重建已实测。
