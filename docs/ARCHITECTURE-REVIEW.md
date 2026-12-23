# 截图工具架构参考与 Cuter 改进方向（2026-12-23）

> 本文件是一次架构阅读记录，不是“全部重写”承诺。重点回答：为什么截图/托盘在 Cuter 里反复出现
> 2 秒卡顿、首帧闪、0.1.78 帧泵反而导致桌面卡死，以及同类项目怎样把这些问题在结构上消掉。

## 0. 这次已经证实的 Cuter 本地事实

- **UI 线程上的跨进程 UIA 会冻结一切**：`Overlay::paint → control_snap_rect → control_at` 同步
  `IUIAutomation::ElementFromHandle/FindAll`，普通窗口 10~30ms、一次 227ms，Chromium/Electron 的
  无障碍树可达数百 ms~数秒。0.1.78 已移到 `ControlWorker` 后台线程（CORE-026 / CUTER-036）。
- **首帧窗口大小不对**：egui `set_pixels_per_point(1.0)` 下一 pass 才生效，125% 下同帧按旧 ppp
  解释 `ViewportBuilder`，实际先建 2400×1350，下一帧才 GeometryFix 成 1920×1080；0.1.78 已用
  `creation_ppp` 换算（CUTER-037）。
- **0.1.78 的帧泵是回归**：每 15ms 对根窗口 `PostMessage(WM_PAINT)` 形成低优先级消息洪泛，根
  窗口 60fps 画帧，但遮罩窗口的 `RedrawRequested` 数秒不来（trace 抓到了 `request_redraw` 后
  没有重绘）。用户看到遮罩冻结/桌面卡死；0.1.79 已删除 `RepaintPump`（CUTER-039/040）。
- 教训：**不能靠后台线程高频灌 WM_PAINT 充当帧泵；任何唤醒都必须可合并、可背压；
  关键路径不要押在 eframe deferred viewport 的自驱重绘上。**

## 1. sniplite（重点参考）

来源：<https://github.com/MrTangLuyao/sniplite>（MIT，Windows/macOS，核心为 Zig + C/汇编）。
已阅读其 README 与架构文档，并通过 GitHub API 阅读 Windows 宿主
`src/platform/windows/win_main.c`、`win_compositor.c` 的关键路径。下面只提炼和本次问题相关的设计。

### 1.1 所有权：原生宿主 + 纯核心状态机

- C ABI `snip_core.h` 是唯一宿主接口；**只有 UI 线程调用 core**，core 管一次 capture session 的
  选择、旋转、标注、输入状态迁移；原生宿主管窗口、热键、权限、系统对话框、剪贴板、录制、OCR。
- 渲染/像素有不同生命周期（SDR/HDR、截图、贴图、滚动、视频），由 host 提供 BGRA/线性 RGBA16F。
- 对 Cuter 的启示：`cuter-core`（捕获/配置/几何）与 `cuter-ui`（overlay 状态机）方向是对的，
  但 overlay 目前仍直接依赖 egui `Context`/deferred viewport 的重绘与输入；应再抽一个
  “窗口/渲染端口”，让状态机只产出 frame/action，由宿主决定窗口生命周期。便于单测、换渲染后端和
  对输入做重放。

### 1.2 预建窗口 + prime → commit → reveal → focus

sniplite 的遮罩并非每次截图才新建可见窗口：

1. 空闲时预备 capture window（多屏）。捕获的同时用 `SWP_NOACTIVATE|SWP_NOREDRAW|SWP_NOCOPYBITS`
   prime/stage 目标窗口（或用 cloaking 保持隐藏）；
2. 冻结帧、边框、放大镜全部准备好后 commit；
3. 一次性显示（多屏可 `BeginDeferWindowPos` 批量 reveal），随后 `SetForegroundWindow`/`SetFocus`
   到光标所在屏的 overlay；
4. `win_confirm_capture_focus` 用 **32ms 的 SetTimer 再确认一次**前台，不在帧路径等待/阻塞；
5. 隐藏时隐藏窗口，复用而非销毁；使捕获/显示不引入半成品、白底或首帧 resize。

这正对应 Cuter 的三大顽固点：首帧闪白、GeometryFix 首帧跳变、新视口自驱重绘/焦点不稳定。
建议后续把遮罩（至少遮罩）从 eframe deferred viewport 中拆出来，做**持久化的原生窗口 + 自制呈现**
（或先做“创建隐藏窗口 → 首帧完整 → 再 show”的生命周期）；托盘菜单同理可预建。

### 1.3 事件循环：按需 timer，不透支绘制

- 原生 Win32 message loop；热键用 `RegisterHotKey`，焦点确认、热键重试、tooltip 等都是小 timer，
  只在需要时存在；没有“为了动画反复给 root PostMessage”这种模式。
- 需要更新的状态有界合并（motion / long-frame 合并），昂贵结果用 revision/session 校验后丢弃旧值；
  最多一个 in-flight 昂贵请求。
- 对 Cuter：可以保留 egui 做遮罩 UI，但**渲染节奏与输入采样必须由一个策略统一**（vsync 或固定
  上限，合并 pointer move；不要用 unbounded self-repaint + 外部洪泛）；昂贵任务（UIA/OCR/保存）
  只通过 generation 安全的结果通道回到 UI 线程。

### 1.4 默认无活动、按需唤醒

sniplite 的 idle 内存/热键到首帧（README 的对比表：自身约 11MB/12ms，Snipaste 50MB/121ms）
来自原生宿主 + 预建窗口，不单是“用了汇编”。Cuter 不应继续把性能问题归因于某一个 API 调用；
窗口创建、GPU context、字体加载、控件探测、事件循环唤醒都在关键路径上时，延迟会叠加且难复现。

## 2. 其他开源项目的可借鉴点（公开 README）

- **ShareX**（C#/.NET，<https://github.com/ShareX/ShareX>）：最大优点是 after-capture-task 流水线：
  捕获后统一 copy/save/edit/upload/OCR/QR/run action；同一捕获结果可组合任务。Cuter 的
  `DeliverMode` 可继续抽象成任务管道；别把每个交付动作散在宿主 match 中。
- **Flameshot**（Qt，<https://github.com/flameshot-org/flameshot>）：CLI、DBus 与 GUI 共用同一入口
  （`flameshot gui/full/screen ...`），截图/标注/上传一条工作流。Cuter 已有 CLI/IPC，可学“GUI/CLI/
  自动化都调用同一 core action”，避免维护两套逻辑。
- **Greenshot**（C#/.NET，<https://github.com/greenshot/greenshot>）：插件化导出/capturer 与 CLI
  代理，按需编译 Light 版。可将 OCR/上传/交付做成可选边界；当前不必立即实现。
- **ksnip**（Qt，<https://github.com/ksnip/ksnip>）：把区域/上次区域/当前屏/全屏/焦点窗口/鼠标下
  窗口等 capture target 显式建模并复用同一个 annotation editor。Cuter 的 `CaptureRequest` 可继续
  规范成“目标 + 后处理”的模型，未来新增方式不改遮罩状态机。

## 3. 建议的推进顺序（按收益/风险）

1. **先固化 0.1.79 的稳定性**：不再加帧泵；保留 UIA 后台化、creation_ppp、透明遮罩后的真实
   鼠标/热键回归。代码里禁止 root-level WM_PAINT 洪泛，新增相关注释/评审项。
2. **遮罩生命周期重构（最高收益）**：预建/持久化原生遮罩窗口，prime→commit→reveal→focus；
   把 egui deferred viewport 从关键路径拿掉。这是 sniplite 最值得学的一点，预计同时解决首帧闪、
   新视口延迟、焦点和 2 秒延迟的底层问题。
3. **重绘统一调度**：自绘 overlay 时按 vsync/固定帧率，只在 dirty（鼠标、标注、控件吸附结果）
   时画；事件合并、结果带 revision。托盘同理；不要用外部线程灌 WM_PAINT。
4. **焦点确认**：显式 `SetForegroundWindow+SetFocus` 后短 timer 再确认（sniplite 的 32ms 策略），
   与 eframe 的 `ViewportCommand::Focus` 并用，不等待帧路径。
5. **超时/取消体系**：UIA worker 对单个 COM 调用仍无硬取消；后续可换 worker 或使用带超时
   隔离；所有昂贵任务带 generation，过期丢弃。
6. **可观测性**：保存每阶段时间戳（热键→捕获→首帧→ready→输入）、焦点/前台/帧号；错误时能
   一眼区分“UI 线程卡住”“无帧”“无焦点”“输入事件丢”。

## 4. 参考链接

- sniplite：<https://github.com/MrTangLuyao/sniplite>
  - 架构文档：<https://github.com/MrTangLuyao/sniplite/blob/main/docs/architecture.md>
  - Windows 宿主消息/焦点：<https://github.com/MrTangLuyao/sniplite/blob/main/src/platform/windows/win_main.c>
  - 遮罩合成/reveal：<https://github.com/MrTangLuyao/sniplite/blob/main/src/platform/windows/win_compositor.c>
- ShareX：<https://github.com/ShareX/ShareX>
- Flameshot：<https://github.com/flameshot-org/flameshot>
- Greenshot：<https://github.com/greenshot/greenshot>
- ksnip：<https://github.com/ksnip/ksnip>

> 说明：尚未把 sniplite 的预建窗口方案移植进 Cuter；这是一份经源码/文档阅读后的架构建议，
> 下一步实施应作为独立重构并配真实桌面回归，不在一个补丁里重写渲染层。

## 5. 已开始实施（0.1.80，阶段 1）

- **先落地 sniplite 的焦点确认**（低风险、可独立验证）：遮罩几何对齐后，除
  `ViewportCommand::Focus` 外，宿主直接对标题为 `Cuter 截图` 的**本进程窗口**调用
  `SetForegroundWindow + SetFocus`；并起一个短命线程 32ms 后只做一次同样的确认
  （与 sniplite `win_confirm_capture_focus` 的 32ms 重试一致）。不发任何 WM_PAINT/重绘消息，
  不阻塞帧路径，不会重演 0.1.78 的帧泵问题。
- 仍采用 egui deferred viewport 渲染 overlay（0.1.79 稳定性基线），不加帧泵；
  `docs/BUG-AUDIT.md` CUTER-039 仍是待后续：把窗口生命周期整体迁出 eframe deferred viewport
  需要单独里程碑，先不做半成品重写。
- 下一步（独立重构，待做）：把遮罩迁到**预建/常驻原生窗口**（或借用根窗口作为专用 presentation
  surface），实施 prime → commit → reveal → focus；托盘菜单同样；依据 sniplite 的窗口/事件
  循环设计，不再使用 eframe 的 deferred 子视口来承载关键路径。
- 阶段 1 的验证边界：`cargo test --workspace` 全绿、clippy 通过；Win32 焦点行为需真实桌面
  交互复验（单测无法可靠断言 SetForegroundWindow 的 Windows 前台锁语义）。

## 6. 阶段 2（0.1.81）：遮罩 root-host 默认启用

- 选定**等效专用呈现层**：借用已经存在、拥有 GL 上下文的 eframe 根窗口作为遮罩 surface，
  不为截图创建 deferred child viewport；仍以 `Overlay::ui` 为唯一遮罩状态机/渲染入口。
- 生命周期已按 sniplite 模式落地：保存设置物理几何 → DWM cloak → 改标题/满屏/topmost →
  （等 eframe 消费旧 Visible(false)）show → 根 `ui` 完整绘制冻结帧 → 取消 cloak + 焦点立即/32ms →
  结束后 cloak → 恢复标题/层级/物理几何/原始 WndProc → 设置页首帧后再 uncloak。
- `CUTER_OVERLAY_DEFERRED=1` 可回退旧 deferred 路径。没有新增任何 WM_PAINT 帧泵/后台重绘。
- 实测覆盖：release 默认 `--capture`、真实拖动、Esc 隐藏根；设置窗可见热键→选择→Enter 后恢复；
  More→设置… 真实点击；Ctrl+T 贴图：root-overlay 收尾后贴图窗口创建正常（`Cuter 贴图` 可见）。
- **托盘菜单 ruling（不迁移到根窗口）**：根窗口是设置窗，最小宽度设计为 560pt；托盘面板仅 300pt
  宽且必须贴近光标，借用根窗口要么永久放宽设置窗 min_size（会允许把设置窗拖到布局损坏的宽度），
  要么临时杀 WM_GETMINMAXINFO 约束（会与 hit-test 子类化叠加、风险高）。eframe deferred 托盘菜单
  当前由 0.1.76–0.1.79 的轮询/重绘链工作；因此托盘保留 deferred，不把不可安全迁移的窗口硬塞进
  根窗口。要做真正预建托盘窗口需要独立原生/第二呈现层，列为后续项目。
- 待后续：Recapture 及更多交付动作全路径自动化；独立原生托盘窗口。
- “预建”在 Cuter 中体现为**复用设置根窗口及其 GL 上下文**，不是 sniplite 那样的专用原生多屏
  overlay 窗口；优点是代码/输入/IME 全沿用 egui，缺点是遮罩与设置共享一个窗口几何/标题状态，
  所以恢复 cloak/WndProc/可见性代码必须继续做真实回归。
