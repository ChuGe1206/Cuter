//! 全屏冻结遮罩。
//!
//! ## 一次截图的生命周期
//!
//! ```text
//! 热键
//!  └─ 后台线程捕获整个虚拟桌面（此时屏幕还没变，用户看不到任何闪烁）
//!      └─ 覆盖虚拟桌面的无边框窗口把冻结帧画上去
//!          ├─ 空闲：十字辅助线 + 放大镜 + 取色
//!          ├─ 拖拽框选：实时尺寸/坐标 + 八向控制点
//!          ├─ 标注：矩形/椭圆/箭头/画笔/荧光笔/马赛克/模糊/文字/序号
//!          └─ 完成：复制 / 保存 / 贴图 / OCR → 返回 [`OverlayResult`]
//! ```
//!
//! ## 坐标系统一：为什么强制 `pixels_per_point = 1.0`
//!
//! 遮罩窗口覆盖整个虚拟桌面，尺寸就是虚拟桌面的**物理像素**尺寸。只要把 egui 的
//! `pixels_per_point` 固定为 1.0，egui 的「点」就与屏幕物理像素一一对应，于是：
//!
//! * 鼠标位置不需要任何换算，直接就是像素坐标；
//! * 冻结帧 1:1 贴到窗口上，不会因为系统缩放被重采样（125%/150% 下「截图比实际
//!   模糊」的最常见根因就是这个）；
//! * 多显示器混合 DPI 时，不会因为窗口跨越不同缩放率的屏幕而让坐标漂移。
//!
//! 代价是界面外壳（工具条）不随系统缩放放大——这是刻意取舍：**截图内容必须精确**。
//!
//! ## 框选吸附
//!
//! 参考线由宿主传入的窗口列表（`cuter_core::capture::WindowDetector`）与屏幕自身
//! 生成，吸附本身是纯几何，见 [`crate::snap`]。**按住 Alt 可临时关闭吸附**，
//! 这是所有主流截图工具的约定，用来处理"就是要差一像素"的场景。

use crate::{fill, tr};

use egui::{
    Align2, Color32, CursorIcon, Id, Key, LayerId, Order, Painter, Pos2, Rect as ERect, Stroke,
    StrokeKind, Vec2,
};

use cuter_core::capture::{DesktopShot, SnapWindow};
use cuter_core::config::{CaptureConfig, Config, ToolKind};
use cuter_core::frame::Frame;
use cuter_core::geom::{Point, Rect, Size};

use crate::annotate::{Annotation, Document, TextMark, ToolSettings};
use crate::flatten;
use crate::fonts::LoadedFont;
use crate::snap::{self, MovingEdges, SnapOutcome, SnapTargets};

/// 控件探测的节流间隔：`ElementFromPoint` 一次 5~8 ms，别每帧都问。
const CONTROL_PROBE_INTERVAL: std::time::Duration = std::time::Duration::from_millis(150);
/// 指针移动超过这么多像素才重新问一次（同一个控件里晃来晃去不必重复问）。
const CONTROL_PROBE_TOLERANCE: f32 = 3.0;

/// 上一次控件探测的结果与时机。
struct ControlProbe {
    at: Pos2,
    queried_at: std::time::Instant,
    rect: Option<ERect>,
}

type ControlProbeFn = Box<dyn FnMut(Point) -> Option<Rect> + Send>;

/// 控件级吸附的异步工作线程。
///
/// `IUIAutomation::ElementFromPoint` 是跨进程 COM 调用：普通窗口约 10ms，Chromium/Electron
/// 需要先启用无障碍树时可能卡到几百毫秒甚至数秒。以前在 paint/handle_pointer 里同步调用，
/// 一次 hover 就能冻住整个 UI 线程——用户看到的是“截图卡两秒才开始跟手”、遮罩闪一下/选区跳变。
/// 现在只把请求丢给后台线程，UI 永远立即返回；这一帧用窗口级吸附兜底，结果回来后下一帧自动升级
/// 成控件级吸附。线程随 Overlay 丢弃（发送端断开）自动退出；若 COM 调用本身卡住，也只是该线程
/// 卡住，绝不再阻塞窗口/输入/重绘。
struct ControlWorker {
    jobs: std::sync::mpsc::Sender<(u64, Point)>,
    results: std::sync::mpsc::Receiver<(u64, Option<Rect>)>,
    next_id: u64,
    in_flight: Option<(u64, Pos2, std::time::Instant)>,
}

impl ControlWorker {
    fn start(mut probe: ControlProbeFn) -> Option<Self> {
        let (jobs, job_rx) = std::sync::mpsc::channel::<(u64, Point)>();
        let (result_tx, results) = std::sync::mpsc::channel::<(u64, Option<Rect>)>();
        std::thread::Builder::new()
            .name("cuter-control-probe".to_owned())
            .spawn(move || {
                while let Ok((id, point)) = job_rx.recv() {
                    let rect = probe(point);
                    if result_tx.send((id, rect)).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self {
            jobs,
            results,
            next_id: 0,
            in_flight: None,
        })
    }

    fn in_flight(&self) -> bool {
        self.in_flight.is_some()
    }

    fn request(&mut self, at: Pos2, global: Point) {
        if self.in_flight.is_some() {
            return;
        }
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        if self.jobs.send((id, global)).is_ok() {
            self.in_flight = Some((id, at, std::time::Instant::now()));
        }
    }

    /// 非阻塞收结果；把全局物理矩形换成遮罩局部坐标。
    fn poll(&mut self, bounds: Rect) -> Option<(Pos2, Option<ERect>)> {
        loop {
            match self.results.try_recv() {
                Ok((id, rect)) => {
                    if self
                        .in_flight
                        .as_ref()
                        .is_some_and(|(fid, _, _)| *fid == id)
                    {
                        let (_, at, _) = self.in_flight.take().expect("in_flight 已在上面确认存在");
                        let local = rect.map(|rect| to_egui(rect.translate(-bounds.x, -bounds.y)));
                        return Some((at, local));
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.in_flight = None;
                    return None;
                }
            }
        }
    }
}
use crate::theme::{Theme, metrics};
use crate::toolbar::{self, ToolbarAction, ToolbarState};

/// 小于这个尺寸的框选视为误触。
const MIN_SELECTION: u32 = 4;
/// 按下到松开之间移动不超过这么多 egui 点，就算"单击"而不是"拖拽"。
/// 4 点（≈ 5 物理像素 @125%）足够容忍手抖，又远小于任何有意义的框选。
const CLICK_SLOP: f32 = 4.0;

/// 整体变暗的乘算色调（明亮度约 45%）。
const DIM_TINT: Color32 = Color32::from_gray(115);

/// 双击判定：两次按下间隔上限（秒）与位移上限（像素）。
const DOUBLE_CLICK_SECS: f64 = 0.35;
const DOUBLE_CLICK_SLOP: f32 = 6.0;

/// 遮罩结束时要执行的动作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayAction {
    /// 复制最终图片到剪贴板。
    Copy,
    /// 保存到配置的输出目录。
    Save,
    /// 弹出另存为对话框。
    SaveAs,
    /// 把最终图片贴到屏幕上。
    Pin,
    /// 对最终图片执行 OCR。
    Ocr,
    /// 用户放弃（Esc / 右键 / 关闭按钮）。
    Cancel,
    /// 重新捕获一帧。
    Recapture,
    /// 打开设置窗口。
    OpenSettings,
    /// 用当前选区开始滚动截屏（把首帧交给宿主，由它去持续采集）。
    ScrollCapture,
}

/// 遮罩的产出：动作 + 已经烘焙好的图片 + 图片在桌面上的全局位置。
#[derive(Debug)]
pub struct OverlayResult {
    /// 遮罩退出后宿主需要执行的动作。
    pub action: OverlayAction,
    /// `Cancel` / `Recapture` / `OpenSettings` 时为 `None`。
    pub frame: Option<Frame>,
    /// 结果图左上角的全局物理坐标（贴图定位用）。
    pub origin: Point,
    /// 最终选区的全局矩形（宿主用它做「区域记忆」）。
    /// 没有选区时为 [`Rect::ZERO`]。
    pub region: Rect,
    /// 更多菜单里本次设置的贴图不透明度；宿主创建 Pin 时用它，而不是永远读旧配置。
    pub pin_opacity: f32,
}

/// 八个方向的控制点。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Handle {
    NW,
    N,
    NE,
    E,
    SE,
    S,
    SW,
    W,
}

impl Handle {
    const ALL: [Self; 8] = [
        Self::NW,
        Self::N,
        Self::NE,
        Self::E,
        Self::SE,
        Self::S,
        Self::SW,
        Self::W,
    ];

    fn position(self, rect: ERect) -> Pos2 {
        match self {
            Self::NW => rect.left_top(),
            Self::N => rect.center_top(),
            Self::NE => rect.right_top(),
            Self::E => rect.right_center(),
            Self::SE => rect.right_bottom(),
            Self::S => rect.center_bottom(),
            Self::SW => rect.left_bottom(),
            Self::W => rect.left_center(),
        }
    }

    fn moves_left(self) -> bool {
        matches!(self, Self::NW | Self::W | Self::SW)
    }
    fn moves_right(self) -> bool {
        matches!(self, Self::NE | Self::E | Self::SE)
    }
    fn moves_top(self) -> bool {
        matches!(self, Self::NW | Self::N | Self::NE)
    }
    fn moves_bottom(self) -> bool {
        matches!(self, Self::SW | Self::S | Self::SE)
    }

    fn cursor(self) -> CursorIcon {
        match self {
            Self::NW | Self::SE => CursorIcon::ResizeNwSe,
            Self::NE | Self::SW => CursorIcon::ResizeNeSw,
            Self::N | Self::S => CursorIcon::ResizeVertical,
            Self::E | Self::W => CursorIcon::ResizeHorizontal,
        }
    }

    /// 多个控制点与指针等距时的固定优先级：先角后边，各自按顺时针排列。
    /// 只在距离完全相等时作为平手规则，不参与正常命中排序。
    fn tie_rank(self) -> u8 {
        match self {
            Self::NW => 0,
            Self::NE => 1,
            Self::SE => 2,
            Self::SW => 3,
            Self::N => 4,
            Self::E => 5,
            Self::S => 6,
            Self::W => 7,
        }
    }
}

/// 当前拖拽状态。
#[derive(Clone, Debug, PartialEq)]
enum Drag {
    None,
    /// 正在拉出新选区（遮罩局部坐标）。
    Create {
        anchor: Pos2,
    },
    /// 正在平移已有选区。
    Move {
        grab: Pos2,
        original: ERect,
    },
    /// 正在拉伸控制点。
    Resize {
        handle: Handle,
        original: ERect,
    },
    /// 正在用标注工具绘制（文档坐标）。
    Annotate {
        anchor: Pos2,
    },
}

/// 正在进行中的文字输入。
#[derive(Clone, Debug)]
struct TextInput {
    /// 文档坐标。
    pos: Pos2,
    buffer: String,
    /// 首帧需要抢焦点。
    fresh: bool,
}

/// 文字输入浮层本帧的提交结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TextInputDecision {
    Commit,
    Cancel,
    Continue,
}

/// 画单行文字输入浮层并读取 Enter/Esc/失焦三态结果。
fn show_text_input_area(
    ctx: &egui::Context,
    input: &mut TextInput,
    size: f32,
    color: Color32,
) -> TextInputDecision {
    let mut commit = false;
    let mut cancel = false;
    egui::Area::new(Id::new("cuter-text-input"))
        .order(Order::Foreground)
        .fixed_pos(input.pos)
        .show(ctx, |ui| {
            let response = ui.add(
                egui::TextEdit::singleline(&mut input.buffer)
                    .desired_width(200.0)
                    .font(egui::FontId::proportional(size))
                    .text_color(color),
            );
            if input.fresh {
                response.request_focus();
                input.fresh = false;
            }
            if ui.input(|i| i.key_pressed(Key::Enter)) {
                commit = true;
            }
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                cancel = true;
            }
            if response.lost_focus() {
                commit = true;
            }
        });
    if cancel {
        TextInputDecision::Cancel
    } else if commit {
        TextInputDecision::Commit
    } else {
        TextInputDecision::Continue
    }
}

/// 宿主用系统 `GetCursorPos/GetAsyncKeyState` 轮询到的一帧指针状态。
///
/// winit 在新建的遮罩窗口/子视口上可能晚几秒才送来 PointerMoved/MouseInput；
/// 这里直接用全局状态判断按压/释放，避免“立即拖动”丢事件、选出异常大块。
#[derive(Clone, Copy, Debug)]
struct PolledPointer {
    /// 遮罩局部坐标（遮罩 ppp=1，物理像素与点一一对应）。
    pos: Pos2,
    left_down: bool,
    right_down: bool,
}

/// 本帧指针的输入快照：位置、按键边沿与帧时间。
#[derive(Clone, Copy)]
struct PointerFrame {
    pos: Pos2,
    pressed: bool,
    released: bool,
    secondary: bool,
    time: f64,
}

/// 一次选区拖拽的输入与吸附开关。
#[derive(Clone, Copy)]
struct SelectionDrag {
    pos: Pos2,
    screen: ERect,
    snapping: bool,
}

/// 选区绘制所需的画布与纹理。
struct SelectionPaint<'a> {
    background: &'a Painter,
    chrome: &'a Painter,
    screen: ERect,
    texture: egui::TextureId,
}

/// 放大镜读数：当前像素的 RGBA 与全局坐标。
#[derive(Clone, Copy)]
struct Readout {
    px: [u8; 4],
    global: Point,
}

/// 读数卡片的色块参数。
#[derive(Clone, Copy)]
struct ReadoutSwatch {
    rect: ERect,
    px: [u8; 4],
}

/// 读数卡片的文本布局：卡片、色块、当前读数与主题。
struct ReadoutCard<'a> {
    card: ERect,
    swatch: ERect,
    readout: Readout,
    theme: &'a Theme,
}

/// 全屏冻结遮罩。
pub struct Overlay {
    /// 冻结帧文档（`base` 就是整张桌面帧，见 [`crate::annotate`] 的坐标说明）。
    doc: Document,
    /// 虚拟桌面在全局坐标中的范围。
    bounds: Rect,
    theme: Theme,
    settings: ToolSettings,
    toolbar: ToolbarState,
    drag: Drag,
    /// 选区（遮罩局部坐标 == 桌面帧局部坐标）。
    selection: Option<Rect>,
    cursor: Option<Pos2>,
    /// 上一次主键按下的时间与位置，用于自己实现双击判定。
    last_click: Option<(f64, Pos2)>,
    /// 上一帧结束时 egui 中持有键盘焦点的控件；用于下一帧先拦截被控件消费的
    /// Enter/Esc/方向键/Ctrl 组合（Esc 会把焦点清掉，必须记住上一帧的持有者）。
    last_widget_focus: Option<Id>,
    pending_annotation: Option<Annotation>,
    pending_effect: Option<Rect>,
    text_input: Option<TextInput>,
    font: Option<LoadedFont>,
    magnifier: bool,
    /// 提示文字剩余显示帧数。
    status_frames: u32,
    /// 已经产生结果，等待宿主关闭窗口。
    finished: bool,
    capture_cfg: CaptureConfig,
    /// 吸附参考线（窗口与屏幕的边缘/中线，遮罩局部坐标）。
    snap_targets: SnapTargets,
    /// 用于「鼠标悬停时高亮窗口」的窗口矩形（遮罩局部坐标，按 z 序）。
    snap_rects: Vec<ERect>,
    /// 是否启用吸附（配置开关；按住 Alt 时临时关闭）。
    snap_enabled: bool,
    /// 是否启用**控件级**吸附（`capture.snap_controls`）。
    control_snap_enabled: bool,
    /// 控件探测的节流缓存（见 `control_snap_rect`）。
    control_probe: Option<ControlProbe>,
    /// 控件探测的后台线程；首次需要时启动，Overlay 丢弃后自动退出。
    control_worker: Option<ControlWorker>,
    /// 本次按下时的指针位置与当时高亮的窗口矩形（用来区分"单击选窗口"与"拖拽自框"）。
    press_pos: Option<Pos2>,
    click_target: Option<ERect>,
    /// 本帧命中的吸附参考线，用于绘制。
    active_snap: SnapOutcome,
    /// 是否按住 Alt（临时关闭吸附，用来处理"就是要差一像素"的场景）。
    alt_held: bool,
    /// Ctrl 是否按住：按住 = 拖动移**移动**已有选区；不按 = 选区内拖动是**重新框选**。
    ctrl_held: bool,
    /// 工具样式改动，等宿主取走写进配置（见 [`Overlay::take_style_change`]）。
    pending_style: Option<ToolSettings>,
    /// 配置里勾了「截图后自动保存」时，回车/双击的默认动作变成保存而不是复制。
    auto_save: bool,
    /// 配置里勾了「框选后立即识别」时，默认动作变成 OCR（这类工具的常见流程）。
    auto_ocr: bool,
    /// 本次遮罩是「滚动截屏」模式：确认后交给宿主持续采集，而不是直接出图。
    scroll_mode: bool,
    /// 上次框选的区域（全局坐标），`Ctrl+R` 复原用。
    last_region: Option<Rect>,
    /// 宿主本轮轮询到的指针状态；`None` 时退回 egui 自带事件。
    polled_pointer: Option<PolledPointer>,
    /// 上一轮的左/右键状态，用来检测全局按键的按下/释放边沿。
    polled_buttons_prev: Option<(bool, bool)>,
}

/// 初始工具条状态（样式与开关取自配置）。
fn initial_toolbar(config: &Config, settings: &ToolSettings) -> ToolbarState {
    let mut toolbar = ToolbarState {
        settings: settings.clone(),
        magnifier: config.capture.show_magnifier,
        opacity: config.pin.opacity,
        ..ToolbarState::default()
    };
    toolbar.snap_enabled = config.capture.auto_detect_windows;
    toolbar
}

/// 把宿主枚举的窗口矩形换算到遮罩局部坐标，并生成吸附目标。
fn snap_targets_for(windows: &[SnapWindow], bounds: Rect) -> (Vec<ERect>, SnapTargets) {
    let snap_rects: Vec<ERect> = windows
        .iter()
        .map(|w| to_egui(w.bounds.translate(-bounds.x, -bounds.y)))
        .collect();
    let screen = ERect::from_min_size(Pos2::ZERO, Vec2::new(bounds.w as f32, bounds.h as f32));
    let snap_targets = SnapTargets::from_rects(&snap_rects, screen);
    (snap_rects, snap_targets)
}

/// 构造遮罩所需的输入集合（避免 `Overlay::new` 超过 4 个位置参数）。
pub struct OverlayInit<'a> {
    /// 已冻结的桌面截图与物理范围。
    pub shot: DesktopShot,
    /// 当前应用配置（捕获/保存/标注行为）。
    pub config: &'a Config,
    /// 当前主题。
    pub theme: Theme,
    /// 可选的系统中文字体；None 时退化为内置字体。
    pub font: Option<LoadedFont>,
    /// 宿主捕获前枚举的顶层窗口（窗口级吸附用）。
    pub snap_windows: Vec<SnapWindow>,
}

/// 遮罩/宿主轮询得到的左右键按下状态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PointerButtons {
    /// 左键当前是否按下。
    pub left_down: bool,
    /// 右键当前是否按下。
    pub right_down: bool,
}

/// 遮罩是否切换为“滚动截屏确认”模式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayScrollMode {
    /// 普通截图确认。
    Off,
    /// 确认后交给宿主持续采集。
    On,
}

impl Overlay {
    /// 消费一次冻结捕获，构建遮罩。
    ///
    /// `snap_windows` 来自宿主在捕获前枚举的顶层窗口（全局物理坐标）；
    /// 传空数组时退化成「只能吸附屏幕边缘」。
    #[must_use]
    pub fn new(init: OverlayInit<'_>) -> Self {
        let OverlayInit {
            shot,
            config,
            theme,
            font,
            snap_windows,
        } = init;
        let DesktopShot {
            frame,
            bounds,
            monitors: _,
            cursor,
        } = shot;

        let settings = ToolSettings::from_config(&config.annotate);
        let cursor_local =
            cursor.map(|c| Pos2::new((c.x - bounds.x) as f32, (c.y - bounds.y) as f32));
        // 窗口矩形从全局坐标换算到遮罩局部坐标（两者只差 bounds.origin 的平移）
        let (snap_rects, snap_targets) = snap_targets_for(&snap_windows, bounds);
        let mut doc = Document::new(bounds.origin(), frame);
        doc.set_undo_limit(config.annotate.undo_limit);

        Self {
            doc,
            bounds,
            theme,
            toolbar: initial_toolbar(config, &settings),
            settings,
            cursor: cursor_local,
            font,
            magnifier: config.capture.show_magnifier,
            capture_cfg: config.capture.clone(),
            snap_targets,
            snap_rects,
            snap_enabled: config.capture.auto_detect_windows,
            control_snap_enabled: config.capture.snap_controls,
            auto_save: config.save.auto_save,
            auto_ocr: config.ocr.auto_after_capture
                && config.ocr.engine != cuter_core::config::OcrEngine::Disabled,
            last_region: config.capture.last_region,
            ..Self::blank()
        }
    }

    /// 全部字段的占位默认值；[`Self::new`] 用结构体更新语法覆盖真正需要的字段。
    fn blank() -> Self {
        Self {
            doc: Document::new(Point::ZERO, Frame::filled(Size::new(1, 1), [0, 0, 0, 0])),
            bounds: Rect::ZERO,
            theme: Theme::default(),
            settings: ToolSettings::default(),
            toolbar: ToolbarState::default(),
            drag: Drag::None,
            selection: None,
            cursor: None,
            last_click: None,
            last_widget_focus: None,
            pending_annotation: None,
            pending_effect: None,
            text_input: None,
            font: None,
            magnifier: false,
            status_frames: 0,
            finished: false,
            capture_cfg: CaptureConfig::default(),
            snap_targets: SnapTargets::default(),
            snap_rects: Vec::new(),
            snap_enabled: false,
            control_snap_enabled: false,
            control_probe: None,
            control_worker: None,
            press_pos: None,
            click_target: None,
            active_snap: SnapOutcome::default(),
            alt_held: false,
            ctrl_held: false,
            pending_style: None,
            auto_save: false,
            auto_ocr: false,
            scroll_mode: false,
            last_region: None,
            polled_pointer: None,
            polled_buttons_prev: None,
        }
    }

    /// 虚拟桌面的物理尺寸。
    #[must_use]
    pub fn desktop_size(&self) -> Size {
        self.doc.size()
    }

    /// 宿主每帧注入系统轮询到的指针位置与按键状态。
    ///
    /// 必须在 [`Self::ui`] 之前调用；遮罩 `ppp=1`，局部坐标 = 全局物理坐标 - bounds。
    pub fn set_polled_pointer(
        &mut self,
        global: Option<cuter_core::geom::Point>,
        buttons: PointerButtons,
    ) {
        self.polled_pointer = global.map(|point| PolledPointer {
            pos: Pos2::new(
                (point.x - self.bounds.x) as f32,
                (point.y - self.bounds.y) as f32,
            ),
            left_down: buttons.left_down,
            right_down: buttons.right_down,
        });
    }

    /// 当前选区（全局坐标）。
    #[must_use]
    pub fn selection_global(&self) -> Option<Rect> {
        self.selection
            .map(|s| s.translate(self.bounds.x, self.bounds.y))
    }

    /// 宿主是否应当关闭遮罩窗口。
    #[must_use]
    pub fn finished(&self) -> bool {
        self.finished
    }

    /// 把当前选区 + 标注烘焙成最终图片。
    ///
    /// 标注坐标是桌面帧坐标，这里整体平移 `-选区原点`；越界部分由栅格化器自动裁剪。
    #[must_use]
    pub fn render(&self) -> Option<Frame> {
        let selection = self.selection?;
        if selection.is_empty() {
            return None;
        }
        let base = self.doc.base().crop(selection);
        if self.doc.annotations().is_empty() {
            return Some(base);
        }
        let delta = Vec2::new(-(selection.x as f32), -(selection.y as f32));
        let mut annotations: Vec<Annotation> = self.doc.annotations().to_vec();
        for annotation in &mut annotations {
            annotation.translate(delta);
        }
        let font = self.font.as_ref().map(LoadedFont::font_ref);
        Some(flatten::flatten(&base, &annotations, font))
    }

    /// 每帧驱动遮罩。返回 `Some` 表示用户已经做出决定，宿主应当处理并关闭窗口。
    pub fn ui(&mut self, ctx: &egui::Context) -> Option<OverlayResult> {
        // 关键：让「点」与物理像素一一对应（见模块文档）
        ctx.set_pixels_per_point(1.0);
        // 遮罩必须跟随鼠标实时重绘
        ctx.request_repaint();

        let screen = ERect::from_min_size(
            Pos2::ZERO,
            Vec2::new(self.doc.size().w as f32, self.doc.size().h as f32),
        );
        self.sync_frame_state(ctx);

        let polled_pointer = self.polled_pointer;
        // 上一帧是否有弹窗打开：若开着，本帧的点击只用于关弹窗，不参与画布交互
        let popup_was_open = self.toolbar.any_popup_open();
        let text_active = self.text_input.is_some();
        // 非文本控件（egui 的数值输入、下拉、滑块等）拿到键盘焦点时，按键归控件：
        // 不能同时触发遮罩的 Enter/Esc/方向键/Ctrl+A。Esc 在 egui 帧首就会清焦点，
        // 所以还要识别“上一帧结束时持有焦点”的控件，否则这次 Esc 会漏到画布。
        let owners = ShortcutOwners {
            text_active,
            popup_was_open,
            widget_focused: self.widget_has_focus(ctx),
        };
        let ui_owns_keyboard = overlay_shortcuts_captured(owners);

        let mut result = None;
        // 弹窗里的取色/数值控件需要独占键盘：先让 Escape 关闭弹窗，本帧不把
        // Enter、方向键或 Ctrl 快捷键漏给画布。文字标注由 text_input_ui 自己处理键；
        // 其它控件持焦点时同样让出键盘，让 egui 自己处理焦点/编辑。
        if !text_active && popup_was_open && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.toolbar.close_popups();
        }
        if !ui_owns_keyboard {
            result = self.handle_keys(ctx, screen);
        }
        if result.is_none() && !text_active && !popup_was_open {
            result = self.handle_pointer(ctx, screen, polled_pointer);
        }
        result = self.frame_overlays(ctx, screen, result);

        // 记到本帧所有控件（工具条、弹窗）都画完之后，供下一帧判断焦点归属。
        self.last_widget_focus = ctx.memory(|memory| memory.focused());

        if result.is_some() {
            self.finished = true;
        }
        result
    }

    /// 本帧开头：提示倒计时、光标位置、修饰键与工具条状态同步。
    fn sync_frame_state(&mut self, ctx: &egui::Context) {
        if self.status_frames > 0 {
            self.status_frames -= 1;
            if self.status_frames == 0 {
                self.toolbar.status = None;
            }
        }
        self.cursor = self
            .polled_pointer
            .map(|pointer| pointer.pos)
            .or_else(|| ctx.input(|i| i.pointer.latest_pos()));
        // Alt 临时关闭吸附、Ctrl 拖动移动选区：每帧读一次，避免在拖拽逻辑里反复查询输入
        self.alt_held = ctx.input(|i| i.modifiers.alt);
        self.ctrl_held = ctx.input(|i| i.modifiers.ctrl);
        self.sync_toolbar_state();
    }

    /// 当前是否有控件持有键盘焦点（含上一帧持有、本帧 Esc 刚被清掉焦点的控件）。
    fn widget_has_focus(&self, ctx: &egui::Context) -> bool {
        let previous_focus = self.last_widget_focus;
        ctx.memory(|memory| {
            memory.focused().is_some()
                || previous_focus.is_some_and(|id| memory.had_focus_last_frame(id))
        })
    }

    /// 本帧的浮层：绘制、文字输入、工具条与光标；已有结果时直接返回。
    fn frame_overlays(
        &mut self,
        ctx: &egui::Context,
        screen: ERect,
        mut result: Option<OverlayResult>,
    ) -> Option<OverlayResult> {
        if result.is_some() {
            return result;
        }
        self.paint(ctx, screen);
        if result.is_none()
            && let Some(r) = self.text_input_ui(ctx)
        {
            result = Some(r);
        }
        if result.is_none()
            && let Some(selection) = self.selection
        {
            let anchor = to_egui(selection);
            // 不再给工具条底下的冻结帧做毛玻璃矩形垫层：它比圆角工具条外扩 6px，
            // 在截图里会变成一圈硬边灰底/阴影（用户反馈）。工具条自带圆角半透明底。
            let input = toolbar::ToolbarInput {
                ctx,
                theme: &self.theme,
                anchor,
                screen,
            };
            if let Some(action) = toolbar::show(input, &mut self.toolbar) {
                result = self.apply_toolbar(action);
            }
        }
        if result.is_none() {
            self.update_cursor_icon(ctx, screen);
        }
        result
    }

    // ------------------------------------------------------------------
    // 输入
    // ------------------------------------------------------------------

    /// 把文档状态同步到工具条，并把工具条上的参数改动收回 Overlay。
    fn sync_toolbar_state(&mut self) {
        self.toolbar.can_undo = self.doc.can_undo();
        self.toolbar.can_redo = self.doc.can_redo();
        self.toolbar.has_selection = self.selection.is_some();
        self.toolbar.magnifier = self.magnifier;
        self.toolbar.snap_enabled = self.snap_enabled;
        self.settings = self.toolbar.settings.clone();
    }

    /// 此刻是否允许吸附（配置开关 + 没有按住 Alt）。
    fn snap_allowed(&self) -> bool {
        self.snap_enabled && !self.alt_held && !self.snap_targets.is_empty()
    }

    /// `Ctrl+R`：复原上次框选的区域。
    ///
    /// 记忆里存的是**全局坐标**，而遮罩内部一律用局部坐标，所以这里要平移；
    /// 显示器布局变化过之后旧区域可能已落在屏幕外，因此还要与当前桌面求交，
    /// 求交后过小就放弃（宁可不复原，也不要给出一个看起来正确其实是错的选区）。
    fn restore_last_region(&mut self, screen: ERect) {
        let Some(global) = self.last_region else {
            self.notify(tr!("还没有可复原的选区（框选一次后会自动记住）"));
            return;
        };
        let local = global.translate(-self.bounds.x, -self.bounds.y);
        let clamped = clamp_rect(local, screen);
        if clamped.w < MIN_SELECTION || clamped.h < MIN_SELECTION {
            self.notify(tr!("上次的选区已不在当前屏幕范围内"));
            return;
        }
        self.reset_selection();
        self.selection = Some(clamped);
        self.notify(fill!(tr!("已复原上次选区 {} × {}"), clamped.w, clamped.h));
    }

    fn notify(&mut self, text: impl Into<String>) {
        self.toolbar.status = Some(text.into());
        self.status_frames = 90;
    }

    /// 切换为「滚动截屏」模式：确认选区后交给宿主持续采集，而不是直接出图。
    ///
    /// 进入该模式时会给出提示——滚动截屏的交互和普通截图差别很大（框完还要去滚页面），
    /// 不告诉用户的话他会以为按了回车就完事了。
    pub fn set_scroll_mode(&mut self, mode: OverlayScrollMode) {
        self.scroll_mode = mode == OverlayScrollMode::On;
        if self.scroll_mode {
            self.notify(tr!(
                "滚动截屏：框选要截取的区域，然后按回车开始（之后正常滚动即可）"
            ));
        }
    }

    /// 是否处于滚动截屏模式。
    #[must_use]
    pub fn scroll_mode(&self) -> bool {
        self.scroll_mode
    }

    /// 取走"工具样式被改过"这件事（宿主每帧调用一次，拿到就写回配置）。
    ///
    /// 走旁路而不是 `OverlayResult`：宿主收到任何结果都会销毁遮罩，
    /// 那条路会让"拖一下线宽滑块把遮罩关掉"。
    pub fn take_style_change(&mut self) -> Option<ToolSettings> {
        self.pending_style.take()
    }

    fn handle_keys(&mut self, ctx: &egui::Context, screen: ERect) -> Option<OverlayResult> {
        let (escape, enter, shift, ctrl) = ctx.input(|i| {
            (
                i.key_pressed(Key::Escape),
                i.key_pressed(Key::Enter),
                i.modifiers.shift,
                i.modifiers.ctrl,
            )
        });

        if escape {
            if self.selection.is_some() {
                // 第一次 Esc 只取消选区，第二次才退出（与主流截图工具一致）
                self.reset_selection();
                self.notify(tr!("已取消选区"));
                return None;
            }
            return Some(self.result(OverlayAction::Cancel));
        }

        // 数字键切换工具：1..9 → ALL[0..9)，0 → 第 10 个（序号）。
        // tooltip 一直写着这组快捷键；只在没有 Ctrl/Alt/Shift 时生效，避免抢占组合键。
        if !ctrl
            && !self.alt_held
            && !shift
            && let Some(index) = digit_key_index(ctx)
        {
            self.set_tool(ToolKind::ALL[index]);
            return None;
        }
        let accel = if shift {
            KeyShift::Held
        } else {
            KeyShift::Normal
        };

        if ctrl {
            match self.handle_ctrl_shortcuts(ctx, screen, accel) {
                KeyOutcome::Handled(result) => return result,
                KeyOutcome::NotHandled => {}
            }
        }

        self.handle_arrow_keys(ctx, screen, accel);
        if enter && self.selection.is_some() {
            return Some(self.confirm_default());
        }
        None
    }

    /// Ctrl 组合键：复制/保存/贴图/OCR、撤销/重做、全选、复原上次选区。
    fn handle_ctrl_shortcuts(
        &mut self,
        ctx: &egui::Context,
        screen: ERect,
        shift: KeyShift,
    ) -> KeyOutcome {
        if let Some(action) = ctrl_action_key(ctx) {
            // 没有选区时这几个快捷键什么也做不了：给出提示而不是返回一个没有图片的
            // 结果（那样宿主只会打一条 "收到没有图片的结果" 的警告，用户一脸茫然）。
            if self.selection.is_none() {
                self.notify(tr!("请先拖拽框选一个区域"));
                return KeyOutcome::Handled(None);
            }
            return KeyOutcome::Handled(Some(self.result(action)));
        }
        let (z, y, a, r) = ctx.input(|i| {
            (
                i.key_pressed(Key::Z),
                i.key_pressed(Key::Y),
                i.key_pressed(Key::A),
                i.key_pressed(Key::R),
            )
        });
        if z {
            if shift == KeyShift::Held {
                self.doc.redo();
            } else {
                self.doc.undo();
            }
            return KeyOutcome::Handled(None);
        }
        if y {
            self.doc.redo();
            return KeyOutcome::Handled(None);
        }
        if a {
            self.selection = Some(Rect::new(0, 0, self.doc.size().w, self.doc.size().h));
            self.notify(tr!("已全选"));
            return KeyOutcome::Handled(None);
        }
        if r {
            self.restore_last_region(screen);
            return KeyOutcome::Handled(None);
        }
        KeyOutcome::NotHandled
    }

    /// 方向键微调选区（Shift 加速到 10 像素）。
    fn handle_arrow_keys(&mut self, ctx: &egui::Context, screen: ERect, shift: KeyShift) {
        // 方向键微调选区
        let step = if shift == KeyShift::Held { 10 } else { 1 };
        let (left, right, up, down) = ctx.input(|i| {
            (
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowRight),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
            )
        });
        if (left || right || up || down)
            && let Some(selection) = self.selection
        {
            let dx = i32::from(right) * step - i32::from(left) * step;
            let dy = i32::from(down) * step - i32::from(up) * step;
            // 微调只挪位置，不能像 intersect 那样把贴边的选区越按越小。
            self.selection = Some(nudge_rect(selection, dx, dy, screen));
        }
    }

    /// 回车 / 双击选区的默认动作。
    ///
    /// 优先级：**滚动截屏** > **框选后立即识别** > **自动保存** > 默认的复制。
    /// 四者的取值都来自设置界面或热键，所以每个开关都能在代码里找到作用点。
    fn confirm_default(&self) -> OverlayResult {
        let action = if self.scroll_mode {
            OverlayAction::ScrollCapture
        } else if self.auto_ocr {
            OverlayAction::Ocr
        } else if self.auto_save {
            OverlayAction::Save
        } else {
            OverlayAction::Copy
        };
        self.result(action)
    }

    fn handle_pointer(
        &mut self,
        ctx: &egui::Context,
        screen: ERect,
        polled_pointer: Option<PolledPointer>,
    ) -> Option<OverlayResult> {
        let frame = self.read_pointer_frame(ctx, polled_pointer)?;
        let pos = clamp_pos(frame.pos, screen);

        // 落在工具条上的点击交给工具条的控件处理
        if frame.pressed && self.toolbar_rect(screen).is_some_and(|r| r.contains(pos)) {
            self.last_click = None;
            return None;
        }

        if frame.secondary {
            if self.selection.is_some() {
                self.reset_selection();
                self.notify(tr!("已取消选区"));
            } else {
                return Some(self.result(OverlayAction::Cancel));
            }
            return None;
        }

        if frame.pressed
            && let Some(result) = self.begin_pointer_press(pos, screen, frame.time)
        {
            return Some(result);
        }

        // 拖拽中：用自己维护的 Drag 状态判断，而不是依赖 pointer.primary_down()
        // （egui 0.36 的 PointerState 没有暴露 primary_down）
        if !frame.released {
            self.update_drag_at(pos, screen);
        }

        if frame.released && !matches!(self.drag, Drag::None) {
            log::debug!("遮罩松开：drag={:?} press={:?}", self.drag, self.press_pos);
            self.finish_drag();
            // 松手后：如果这次其实只是"点了一下"，而且按下的地方有高亮窗口，
            // 就把那个窗口作为选区（见 `click_selects_hovered_window`）。
            self.click_selects_hovered_window(pos, screen);
        }

        None
    }

    /// 读取本帧指针；系统轮询可用时以轮询边沿为准，否则退回 egui 事件。
    fn read_pointer_frame(
        &mut self,
        ctx: &egui::Context,
        polled_pointer: Option<PolledPointer>,
    ) -> Option<PointerFrame> {
        let (pos, pressed, released, secondary, time) = ctx.input(|i| {
            (
                i.pointer.latest_pos(),
                i.pointer.primary_pressed(),
                i.pointer.primary_released(),
                i.pointer.secondary_pressed(),
                i.time,
            )
        });
        let (pos, pressed, released, secondary) = if let Some(polled) = polled_pointer {
            let (prev_left, prev_right) = self.polled_buttons_prev.unwrap_or((false, false));
            self.polled_buttons_prev = Some((polled.left_down, polled.right_down));
            (
                Some(polled.pos),
                polled.left_down && !prev_left,
                !polled.left_down && prev_left,
                polled.right_down && !prev_right,
            )
        } else {
            self.polled_buttons_prev = None;
            (pos, pressed, released, secondary)
        };
        Some(PointerFrame {
            pos: pos?,
            pressed,
            released,
            secondary,
            time,
        })
    }

    /// 主键按下：双击确认、记录点击目标、开始拖拽。
    fn begin_pointer_press(
        &mut self,
        pos: Pos2,
        screen: ERect,
        time: f64,
    ) -> Option<OverlayResult> {
        let double = self.last_click.is_some_and(|(t, p)| {
            time - t <= DOUBLE_CLICK_SECS && p.distance(pos) <= DOUBLE_CLICK_SLOP
        });
        self.last_click = Some((time, pos));
        // 记下这次按下的原始位置与当时高亮的窗口：松手时用来判断
        // "这是一次点击（选窗口）还是一次拖拽（自己框）"。
        //
        // 什么时候允许"单击选窗口"：
        //   * 还没有选区 —— 此刻任何工具都画不了标注（标注都画在选区里），
        //     所以单击的含义只能是"就选这个窗口"；
        //   * 或者当前就是选择工具 —— 用户明确在"选"的状态。
        // 其它情况（已有选区 + 矩形/箭头等工具）单击是画标注，不能抢。
        // 已有选区时，在选区内按下不触发“单击选窗口”：否则双击确认的第一下
        // 会把原选区换成鼠标底下的窗口，第二下确认的就不是用户原本框的区域。
        let inside_selection = self.selection.is_some_and(|s| to_egui(s).contains(pos));
        self.press_pos = Some(pos);
        self.click_target = if !inside_selection
            && (self.selection.is_none() || self.settings.tool == ToolKind::Select)
        {
            self.hovered_snap_rect(pos)
        } else {
            None
        };
        log::debug!(
            "遮罩按下：pos={pos:?} 高亮窗口={:?} 吸附可用={} 工具={:?}",
            self.click_target,
            self.snap_allowed(),
            self.settings.tool
        );

        if double && inside_selection && matches!(self.drag, Drag::None | Drag::Move { .. }) {
            // 双击选区确认（主流截图工具的通用手势）
            return Some(self.confirm_default());
        }
        self.begin_drag(pos, screen);
        None
    }

    /// 拖拽中的指针更新：选区类拖拽与标注类拖拽。
    fn update_drag_at(&mut self, pos: Pos2, screen: ERect) {
        if matches!(self.drag, Drag::None) {
            return;
        }
        match self.drag.clone() {
            Drag::Create { .. } | Drag::Move { .. } | Drag::Resize { .. } => {
                self.update_selection_drag(pos, screen);
            }
            Drag::Annotate { .. } => {
                let local = self.document_pos(pos);
                self.update_annotation_drag(local);
            }
            Drag::None => {}
        }
    }

    fn begin_drag(&mut self, pos: Pos2, screen: ERect) {
        self.toolbar.close_popups();

        // 已有选区时的优先级：控制点 > 选区内部 > 选区之外
        if let Some(selection) = self.selection {
            let rect = to_egui(selection);
            if let Some(handle) = handle_at_in_screen(rect, pos, screen) {
                self.drag = Drag::Resize {
                    handle,
                    original: rect,
                };
                return;
            }
            if rect.contains(pos) && self.begin_inside_selection(pos, rect) {
                return;
            }
        }

        // 拉出新选区。
        // 起点先吸附一次：用户从窗口边缘附近按下时，起点本身就对齐到那条边，
        // 否则终点吸得再准，整块选区还是会差一个起点偏移。
        let anchor = if self.snap_allowed() {
            pos + snap::snap_corner(pos, &self.snap_targets, snap::DEFAULT_TOLERANCE).delta
        } else {
            pos
        };
        self.pending_annotation = None;
        self.pending_effect = None;
        // **不立刻清掉旧选区**：清掉会让"选区内双击确认"失效（第二次点击时
        // 已经没有 inside_selection 了）。真正的替换发生在指针移动之后——
        // `update_selection_drag` 会用新矩形覆盖它。于是：
        //   * 只是点了一下 → 旧选区留着（若鼠标下有高亮窗口则改选那个窗口）；
        //   * 真的拖了 → 变成新框选的矩形。
        self.active_snap = SnapOutcome::default();
        self.drag = Drag::Create { anchor };
    }

    /// 已有选区内部按下：Select 工具按住 Ctrl 才移动，其它工具进入标注/文字/序号。
    /// 返回 `false` 表示交给后面的"重新框选"。
    fn begin_inside_selection(&mut self, pos: Pos2, rect: ERect) -> bool {
        let local = self.document_pos(pos);
        // 选区内拖动到底是"移动选区"还是"重新框选"？
        // 定成：**默认重新框选，按住 Ctrl 才是移动**。
        // 理由：预设/整屏选区（截取当前显示器、Ctrl+R 复原）出现时，
        // 用户在它里面随手一拖本意是"重新框一块"，结果整个选区被拖着跑，
        // 看起来像"选中了却还在被拖来拖去"（HANDOFF 第 20 节记了这次反馈）。
        // 缩放仍然走八个控制点，移动还有方向键，所以不按住 Ctrl 也不会被困住。
        match self.settings.tool {
            ToolKind::Select => {
                if self.ctrl_held {
                    self.drag = Drag::Move {
                        grab: pos,
                        original: rect,
                    };
                    true
                } else {
                    // 交给下面的"拉出新选区"
                    false
                }
            }
            ToolKind::Text => {
                self.text_input = Some(TextInput {
                    pos: local,
                    buffer: String::new(),
                    fresh: true,
                });
                self.drag = Drag::None;
                true
            }
            ToolKind::Counter => {
                let index = self.doc.take_counter_index();
                self.doc.push_annotation(Annotation::Counter {
                    center: local,
                    index,
                    color: self.settings.color,
                    radius: self.settings.counter_radius,
                });
                self.drag = Drag::None;
                true
            }
            tool => {
                self.drag = Drag::Annotate { anchor: local };
                self.pending_effect = None;
                self.pending_annotation = Some(self.make_annotation(tool, local, local, &[]));
                true
            }
        }
    }

    fn update_selection_drag(&mut self, pos: Pos2, screen: ERect) {
        let snapping = self.snap_allowed();
        if !snapping {
            self.active_snap = SnapOutcome::default();
        }
        let drag = SelectionDrag {
            pos,
            screen,
            snapping,
        };

        match self.drag.clone() {
            Drag::Create { anchor } => self.drag_create(anchor, drag),
            Drag::Move { grab, original } => self.drag_move(grab, original, drag),
            Drag::Resize { handle, original } => self.drag_resize(handle, original, drag),
            _ => {}
        }
    }

    /// 拉出新选区：超过点击容差才替换旧选区，并在允许时吸附终点。
    fn drag_create(&mut self, anchor: Pos2, drag: SelectionDrag) {
        // 手还没离开按下点（在点击容差内）时不覆盖旧选区：
        // 既让“选区内双击”的第二下仍能看见原选区，也避免按下本身
        // 就被当成一次零尺寸框选。真正的拖拽超过 CLICK_SLOP 后才替换。
        if self
            .press_pos
            .is_some_and(|press| press.distance(drag.pos) <= CLICK_SLOP)
        {
            return;
        }
        let (pos, outcome) = if drag.snapping {
            let outcome = snap::snap_corner(drag.pos, &self.snap_targets, snap::DEFAULT_TOLERANCE);
            (drag.pos + outcome.delta, outcome)
        } else {
            (drag.pos, SnapOutcome::default())
        };
        self.active_snap = outcome;
        // 直接在旧选区上拖出新的选区，等同于切换编辑区域：上一轮标注/马赛克必须一起丢弃。
        // 控制点缩放（drag_resize）和 Ctrl 拖动（drag_move）不经过这里，会保留当前标注。
        if self.selection.is_some() {
            self.doc.clear_annotations();
        }
        self.selection = Some(clamp_rect(
            from_egui(ERect::from_two_pos(anchor, pos)),
            drag.screen,
        ));
    }

    /// 平移选区：允许吸附整体位移，夹回屏幕后保持尺寸合法。
    fn drag_move(&mut self, grab: Pos2, original: ERect, drag: SelectionDrag) {
        let mut moved = original.translate(drag.pos - grab);
        if drag.snapping {
            let outcome = snap::snap_move(moved, &self.snap_targets, snap::DEFAULT_TOLERANCE);
            moved = moved.translate(outcome.delta);
            self.active_snap = outcome;
        }
        // 夹回屏幕之后再决定最终矩形：夹取会改变边位置，
        // 但夹取后的结果必须仍然是一个尺寸合法的选区
        self.selection = Some(clamp_rect_move(from_egui(original), moved, drag.screen));
    }

    /// 拉伸控制点：吸附只作用于被拖动的边，越过对边后按光标侧计算。
    fn drag_resize(&mut self, handle: Handle, original: ERect, drag: SelectionDrag) {
        let mut rect = resize_rect(original, handle, drag.pos, drag.screen);
        if drag.snapping {
            // 越过对边后矩形会翻转，此时跟随光标的其实是另一侧边；
            // moving 必须按几何上的光标侧计算，不能一直沿用 Handle 的原始方向。
            let moving = resize_moving_edges(original, handle, drag.pos);
            let outcome =
                snap::snap_resize(rect, moving, &self.snap_targets, snap::DEFAULT_TOLERANCE);
            // 只移动被拖的边；整体平移会把固定不动的对边也一起挪走。
            rect = apply_resize_snap(rect, moving, outcome.delta);
            self.active_snap = outcome;
        }
        self.selection = Some(clamp_rect(from_egui(rect), drag.screen));
    }

    fn update_annotation_drag(&mut self, local: Pos2) {
        let Drag::Annotate { anchor } = self.drag else {
            return;
        };
        match self.settings.tool {
            ToolKind::Pen | ToolKind::Highlighter => {
                // 轨迹抽稀：相邻点小于 1.5px 不记录，避免一次拖拽产生上万点
                let mut points = match self.pending_annotation.take() {
                    Some(Annotation::Freehand { points, .. })
                    | Some(Annotation::Highlighter { points, .. }) => points,
                    _ => Vec::new(),
                };
                if points.last().is_none_or(|p| p.distance(local) >= 1.5) {
                    points.push(local);
                }
                self.pending_annotation =
                    Some(self.make_annotation(self.settings.tool, anchor, local, &points));
            }
            ToolKind::Mosaic | ToolKind::Blur => {
                self.pending_effect = Some(from_egui(ERect::from_two_pos(anchor, local)));
            }
            tool => {
                self.pending_annotation = Some(self.make_annotation(tool, anchor, local, &[]));
            }
        }
    }

    /// 鼠标底下那个可吸附窗口的矩形（**取面积最小的那个**）。
    ///
    /// 为什么要挑最小的：窗口是重叠的（最大化浏览器上压着一个小对话框），用户点的是
    /// **看得见的那一个**；取"枚举顺序里第一个匹配"会给出不可预期的结果。
    fn hovered_snap_rect(&mut self, pos: Pos2) -> Option<ERect> {
        if !self.snap_allowed() {
            return None;
        }
        let window = smallest_containing(&self.snap_rects, pos);
        // 控件级吸附：问 UI Automation 要"这个点下面最深那个控件"。
        // 它比窗口级更精确（能吸到按钮/输入框），但**一次调用 5~8 ms**
        // （跨进程 COM，实测见 `capture::uia::control_at` 的日志），所以：
        //   * 只在**悬停**时问，拖拽中不问（拖拽要保持跟手）；
        //   * 按位置与时间节流（`control_probe`）。
        let Some(control) = self.control_snap_rect(pos) else {
            return window;
        };
        Some(control)
    }

    /// 节流地问一次控件矩形；**只发后台请求，绝不在 UI 线程等待 COM**。
    ///
    /// 三个开关都关着时直接返回 `None`：`capture.snap_controls` 没开、按着 Alt、
    /// 或者整体吸附被关掉。结果未到时返回 `None`，调用方退回窗口级吸附，下一帧再升级。
    fn control_snap_rect(&mut self, pos: Pos2) -> Option<ERect> {
        if !self.control_snap_enabled || !self.snap_allowed() {
            return None;
        }
        let now = std::time::Instant::now();
        let moved = self
            .control_probe
            .as_ref()
            .is_none_or(|probe| (pos - probe.at).length() > CONTROL_PROBE_TOLERANCE);
        let stale = self
            .control_probe
            .as_ref()
            .is_none_or(|probe| now.duration_since(probe.queried_at) > CONTROL_PROBE_INTERVAL);
        let movement = if moved {
            ProbeMovement::Moved
        } else {
            ProbeMovement::Stationary
        };
        let freshness = ProbeFreshness { moved, stale };
        if control_probe_reusable(freshness)
            && let Some(probe) = &self.control_probe
        {
            return probe.rect;
        }
        // 异步刷新期间**原地保持上一份控件矩形**。此前 stale 后先返回 None（调用方退回
        // 窗口级矩形），150ms 后后台结果回来又变回控件矩形，鼠标不动也会在两种高亮之间
        // 来回闪。只要指针没有移到别处，旧结果就是同一位置的最佳已知答案；让新结果
        // 到达后原地替换。真正移动了指针（moved）才立即丢弃旧控件矩形。
        let sticky = sticky_control_rect(
            self.control_probe.as_ref().and_then(|probe| probe.rect),
            movement,
        );

        // 先非阻塞收后台结果；如果结果对应的就是当前悬停点，直接返回。
        if let Some(rect) = self.poll_control_probe(pos) {
            return rect;
        }
        self.request_control_probe(pos);
        // 结果未到/线程启动失败：原地指针沿用上一份控件答案，移动过才退回窗口级吸附。
        sticky
    }

    /// 非阻塞收后台结果；同位置的答案写回缓存并返回，否则返回 `None` 继续发请求。
    fn poll_control_probe(&mut self, pos: Pos2) -> Option<Option<ERect>> {
        let (at, rect) = self
            .control_worker
            .as_mut()
            .and_then(|worker| worker.poll(self.bounds))?;
        let same_position = (pos - at).length() <= CONTROL_PROBE_TOLERANCE;
        let rect = polled_control_rect(PolledControl {
            same_position,
            previous: self.control_probe.as_ref().and_then(|probe| probe.rect),
            incoming: rect,
        });
        self.control_probe = Some(ControlProbe {
            at,
            queried_at: std::time::Instant::now(),
            rect,
        });
        if same_position { Some(rect) } else { None }
    }

    /// 没有工作线程就启动一个；UIA 调用只发生在后台线程。
    fn request_control_probe(&mut self, pos: Pos2) {
        // 没有工作线程就启动一个；UIA 调用只发生在后台线程。
        if self.control_worker.is_none() {
            self.control_worker =
                ControlWorker::start(Box::new(cuter_core::capture::uia::control_at));
        }
        // 遮罩局部坐标 → 全局物理像素（遮罩的 ppp 固定为 1.0，两者只差一个平移）
        let global = cuter_core::geom::Point::new(
            self.bounds.x + pos.x.round() as i32,
            self.bounds.y + pos.y.round() as i32,
        );
        if let Some(worker) = self.control_worker.as_mut()
            && !worker.in_flight()
        {
            worker.request(pos, global);
        }
    }

    /// 松手时判断"这是一次点击而不是拖拽"。
    ///
    /// 单击高亮的窗口 = 直接把它作为选区（主流截图工具的通用手势）：
    /// 用户已经看到窗口被高亮了，点一下却什么都没发生是说不通的。
    fn click_selects_hovered_window(&mut self, pos: Pos2, screen: ERect) {
        let Some(press) = self.press_pos else {
            return;
        };
        let Some(selection) = click_target_selection(press, pos, self.click_target, screen) else {
            return;
        };
        log::info!("单击选窗口：选中 {:?}", selection);
        self.selection = Some(selection);
        self.notify(fill!(
            tr!("{} × {} 像素（单击选中窗口）"),
            selection.w,
            selection.h
        ));
    }

    fn finish_drag(&mut self) {
        // 任何拖拽结束都要清掉吸附参考线，否则松手后画面里会留着一条线
        self.active_snap = SnapOutcome::default();
        match std::mem::replace(&mut self.drag, Drag::None) {
            Drag::None => {}
            Drag::Create { .. } | Drag::Move { .. } | Drag::Resize { .. } => {
                if let Some(selection) = self.selection
                    && (selection.w < MIN_SELECTION || selection.h < MIN_SELECTION)
                {
                    // 误触：太小的框选直接丢弃
                    self.selection = None;
                }
                let selection = self.selection;
                let text = match selection {
                    Some(s) => fill!(tr!("{} × {} 像素"), s.w, s.h),
                    None => tr!("拖拽以框选区域").to_owned(),
                };
                self.notify(text);
            }
            Drag::Annotate { .. } => {
                if let Some(rect) = self.pending_effect.take() {
                    match self.settings.tool {
                        ToolKind::Mosaic => self.doc.apply_mosaic(rect, self.settings.mosaic_block),
                        ToolKind::Blur => {
                            self.doc.apply_blur(rect, self.settings.blur_radius, 2);
                        }
                        _ => {}
                    }
                }
                if let Some(annotation) = self.pending_annotation.take()
                    && !is_degenerate(&annotation)
                {
                    self.doc.push_annotation(annotation);
                }
            }
        }
    }

    /// 构造一个标注：绘制预览与最终提交共用同一函数，保证「所见即所得」。
    fn make_annotation(
        &self,
        tool: ToolKind,
        anchor: Pos2,
        current: Pos2,
        points: &[Pos2],
    ) -> Annotation {
        let stroke = self.settings.stroke();
        let rect = ERect::from_two_pos(anchor, current);
        match tool {
            ToolKind::Rectangle => Annotation::Rect {
                rect,
                stroke,
                fill: self.settings.fill_color(),
                rounding: 0.0,
            },
            ToolKind::Ellipse => Annotation::Ellipse {
                rect,
                stroke,
                fill: self.settings.fill_color(),
            },
            ToolKind::Arrow => Annotation::Arrow {
                from: anchor,
                to: current,
                stroke,
                head_len: (self.settings.stroke_width * 4.0).max(10.0),
            },
            ToolKind::Pen => Annotation::Freehand {
                points: points.to_vec(),
                stroke,
            },
            ToolKind::Highlighter => Annotation::Highlighter {
                points: points.to_vec(),
                color: self.settings.highlighter_color(),
                width: self.settings.stroke_width * 3.0,
            },
            // 马赛克/模糊是破坏性像素效果，不产生矢量标注；预览用细边框
            ToolKind::Mosaic | ToolKind::Blur => self.preview_rect_annotation(rect),
            ToolKind::Select | ToolKind::Text | ToolKind::Counter | ToolKind::Laser => {
                plain_rect_annotation(rect, stroke)
            }
        }
    }

    /// 马赛克/模糊的预览框：像素效果本身不入矢量标注，预览用细边框。
    fn preview_rect_annotation(&self, rect: ERect) -> Annotation {
        Annotation::Rect {
            rect,
            stroke: Stroke::new(1.0, self.settings.color),
            fill: None,
            rounding: 0.0,
        }
    }

    /// 遮罩局部坐标 → 文档坐标（两者同系，集中在此便于将来支持「画布缩放」）。
    fn document_pos(&self, pos: Pos2) -> Pos2 {
        pos
    }

    /// 工具条的屏幕矩形（用于让出鼠标事件与光标形状）。
    fn toolbar_rect(&self, screen: ERect) -> Option<ERect> {
        let selection = self.selection?;
        let size = toolbar::desired_size_for(screen);
        let pos = toolbar::position(to_egui(selection), size, screen);
        Some(ERect::from_min_size(pos, size))
    }

    fn update_cursor_icon(&self, ctx: &egui::Context, screen: ERect) {
        let Some(pos) = self.cursor else {
            return;
        };
        let over_toolbar = self.toolbar_rect(screen).is_some_and(|r| r.contains(pos));
        let over_popup = self.toolbar.popup_rect.is_some_and(|r| r.contains(pos));
        if over_toolbar || over_popup {
            ctx.set_cursor_icon(CursorIcon::Default);
            return;
        }
        match self.drag {
            Drag::Resize { handle, .. } => ctx.set_cursor_icon(handle.cursor()),
            Drag::Move { .. } => ctx.set_cursor_icon(CursorIcon::Grabbing),
            _ => {
                if let Some(selection) = self.selection {
                    let rect = to_egui(selection);
                    if let Some(handle) = handle_at_in_screen(rect, pos, screen) {
                        ctx.set_cursor_icon(handle.cursor());
                        return;
                    }
                    if rect.contains(pos) && self.settings.tool == ToolKind::Select {
                        // 悬停在已选区内只是可拖动提示，不要用 Grab（Windows 映射成四向
                        // 移动箭头，用户会觉得鼠标“突然变成移动图标”）。真正拖动时下面
                        // 的 Drag::Move 分支才显示 Grabbing。
                        ctx.set_cursor_icon(CursorIcon::Default);
                        return;
                    }
                }
                ctx.set_cursor_icon(match self.settings.tool {
                    ToolKind::Text => CursorIcon::Text,
                    ToolKind::Select => CursorIcon::Crosshair,
                    _ => CursorIcon::Crosshair,
                });
            }
        }
    }

    fn reset_selection(&mut self) {
        self.selection = None;
        // 标注/马赛克属于当前选区这一轮编辑：取消或重选区域时必须一起丢弃，
        // 否则选区消失后旧标注仍留在全屏文档里，重新框选会带着上一轮的残留。
        self.doc.clear_annotations();
        self.pending_annotation = None;
        self.pending_effect = None;
        self.text_input = None;
        self.active_snap = SnapOutcome::default();
        self.drag = Drag::None;
    }

    fn result(&self, action: OverlayAction) -> OverlayResult {
        let region = self.selection_global().unwrap_or(Rect::ZERO);
        let origin = if region.is_empty() {
            self.bounds.origin()
        } else {
            region.origin()
        };
        OverlayResult {
            action,
            frame: match action {
                OverlayAction::Cancel | OverlayAction::Recapture | OverlayAction::OpenSettings => {
                    None
                }
                _ => self.render(),
            },
            origin,
            region,
            pin_opacity: self.toolbar.opacity,
        }
    }

    fn apply_toolbar(&mut self, action: ToolbarAction) -> Option<OverlayResult> {
        if self.apply_local_action(&action) {
            return None;
        }
        let action = match action {
            ToolbarAction::Copy => OverlayAction::Copy,
            ToolbarAction::ConfirmDefault => return Some(self.confirm_default()),
            ToolbarAction::Save => OverlayAction::Save,
            ToolbarAction::SaveAs => OverlayAction::SaveAs,
            ToolbarAction::Pin => OverlayAction::Pin,
            ToolbarAction::Ocr => OverlayAction::Ocr,
            ToolbarAction::Scroll => OverlayAction::ScrollCapture,
            ToolbarAction::OpenSettings => OverlayAction::OpenSettings,
            ToolbarAction::Recapture => OverlayAction::Recapture,
            ToolbarAction::Close => OverlayAction::Cancel,
            // 本地状态类动作已在 apply_local_action 里处理。
            _ => return None,
        };
        Some(self.result(action))
    }

    /// 只改本地状态、不结束遮罩的工具条动作；返回是否已处理。
    fn apply_local_action(&mut self, action: &ToolbarAction) -> bool {
        match action {
            ToolbarAction::SetTool(tool) => self.set_tool(*tool),
            ToolbarAction::SetColor(color) => {
                self.toolbar.settings.color = *color;
                self.settings.color = *color;
            }
            ToolbarAction::SetWidth(width) => {
                self.toolbar.settings.stroke_width = *width;
                self.settings.stroke_width = *width;
            }
            ToolbarAction::SetFill(fill) => {
                self.toolbar.settings.fill_shapes = *fill;
                self.settings.fill_shapes = *fill;
            }
            ToolbarAction::SetStyle(settings) => {
                self.apply_style_change((**settings).clone());
            }
            ToolbarAction::SetOpacity(opacity) => {
                self.toolbar.opacity = *opacity;
            }
            ToolbarAction::Undo => self.apply_undo(),
            ToolbarAction::Redo => self.apply_redo(),
            ToolbarAction::Clear => {
                self.doc.clear_annotations();
                self.notify(tr!("已清空标注"));
            }
            ToolbarAction::ToggleMagnifier => {
                self.magnifier = !self.magnifier;
                self.toolbar.magnifier = self.magnifier;
            }
            ToolbarAction::ToggleSnap => self.toggle_snap(),
            _ => return false,
        }
        true
    }

    /// 弹窗里调好的样式：遮罩内立即生效，并挂到"待上报"槽里。
    ///
    /// **不能走 `OverlayResult`**：宿主收到任何结果都会销毁遮罩，
    /// 那样"拖一下线宽滑块把遮罩关了"——所以这里走旁路，
    /// 由宿主每帧 `take_style_change()` 取走写进配置。
    fn apply_style_change(&mut self, settings: ToolSettings) {
        self.toolbar.settings = settings.clone();
        self.settings = settings;
        self.pending_style = Some(self.settings.clone());
    }

    /// 撤销并报告结果。
    fn apply_undo(&mut self) {
        let ok = self.doc.undo();
        self.notify(if ok {
            tr!("已撤销")
        } else {
            tr!("没有可撤销的操作")
        });
    }

    /// 重做并报告结果。
    fn apply_redo(&mut self) {
        let ok = self.doc.redo();
        self.notify(if ok {
            tr!("已重做")
        } else {
            tr!("没有可重做的操作")
        });
    }

    /// 开关窗口吸附并提示。
    fn toggle_snap(&mut self) {
        self.snap_enabled = !self.snap_enabled;
        self.toolbar.snap_enabled = self.snap_enabled;
        self.notify(if self.snap_enabled {
            tr!("窗口吸附：开")
        } else {
            tr!("窗口吸附：关（按住 Alt 可临时关闭）")
        });
    }

    // ------------------------------------------------------------------
    // 文字输入
    // ------------------------------------------------------------------

    fn text_input_ui(&mut self, ctx: &egui::Context) -> Option<OverlayResult> {
        let mut input = self.text_input.take()?;
        let size = self.settings.font_size;
        let color = self.settings.color;
        let decision = show_text_input_area(ctx, &mut input, size, color);
        if decision == TextInputDecision::Cancel {
            self.notify(tr!("已取消文字"));
            return None;
        }
        if decision == TextInputDecision::Commit {
            if !input.buffer.trim().is_empty() {
                self.doc.push_text(TextMark {
                    pos: input.pos,
                    text: input.buffer.clone(),
                    color,
                    size,
                });
            }
            self.set_tool(ToolKind::Select);
            return None;
        }
        self.text_input = Some(input);
        None
    }

    fn set_tool(&mut self, tool: ToolKind) {
        self.settings.tool = tool;
        self.toolbar.settings.tool = tool;
    }

    // ------------------------------------------------------------------
    // 绘制
    // ------------------------------------------------------------------

    fn paint(&mut self, ctx: &egui::Context, screen: ERect) {
        let background = ctx.layer_painter(LayerId::new(Order::Background, Id::new("cuter-shot")));
        let chrome = ctx.layer_painter(LayerId::new(Order::Middle, Id::new("cuter-chrome")));
        let full_uv = ERect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let texture = self.doc.texture(ctx).id();

        // 1) 整屏冻结帧：**没有选区时保持原亮度**（和 Snipaste 一样，刚开始截图不先闪暗）。
        //    一旦开始框选/已有选区，才压暗选区外并在下面重画选区的原亮度。
        let mode = if self.selection.is_some() {
            BackdropMode::Dimmed
        } else {
            BackdropMode::Bright
        };
        background.image(texture, screen, full_uv, backdrop_tint(mode));

        // 1b) 还没开始框选时，高亮鼠标所在的窗口——这是"这里能吸附"的预告，
        //     用户不用先拖一下才知道有没有对准。
        self.paint_hover_highlight(&chrome);

        // 2) 选区：原始亮度 + 标注
        self.paint_selection(SelectionPaint {
            background: &background,
            chrome: &chrome,
            screen,
            texture,
        });

        // 3) 十字辅助线与放大镜
        self.paint_cursor_layers(&chrome, screen, texture);

        // 4) 吸附参考线：横竖各一条贯穿整屏的淡青线。
        //    画在最上层，用户在拖拽时能立刻明白"吸到哪条边上了"。
        self.paint_snap_lines(&chrome, screen);
    }

    /// 还没开始框选时高亮鼠标所在的窗口，预告"这里能吸附"。
    fn paint_hover_highlight(&mut self, chrome: &Painter) {
        if self.selection.is_none()
            && self.drag == Drag::None
            && self.snap_allowed()
            && let Some(cursor) = self.cursor
            && let Some(rect) = self.hovered_snap_rect(cursor)
        {
            chrome.rect_filled(rect, egui::CornerRadius::ZERO, self.theme.hover_tint);
            chrome.rect_stroke(
                rect,
                egui::CornerRadius::ZERO,
                Stroke::new(1.0, self.theme.accent),
                StrokeKind::Inside,
            );
        }
    }

    /// 选区：原始亮度 + 标注 + 待提交预览 + 边框与控制点 + 尺寸标签。
    fn paint_selection(&mut self, paint: SelectionPaint<'_>) {
        let Some(selection) = self.selection else {
            return;
        };
        let rect = to_egui(selection);
        if rect.width() <= 0.0 || rect.height() <= 0.0 {
            return;
        }
        let size = self.doc.size();
        let background = paint.background;
        let chrome = paint.chrome;
        background.image(paint.texture, rect, uv_of(selection, size), Color32::WHITE);

        let clipped = chrome.with_clip_rect(rect);
        self.doc.paint_annotations(&clipped, Vec2::ZERO);
        if let Some(pending) = &self.pending_annotation {
            pending.paint(&clipped, Vec2::ZERO);
        }
        if let Some(effect) = self.pending_effect {
            clipped.rect_stroke(
                to_egui(effect),
                egui::CornerRadius::ZERO,
                Stroke::new(1.0, self.theme.accent),
                StrokeKind::Outside,
            );
        }

        chrome.rect_stroke(
            rect,
            egui::CornerRadius::ZERO,
            Stroke::new(1.0, self.theme.accent),
            StrokeKind::Outside,
        );
        self.paint_selection_handles(chrome, rect);
        self.paint_size_chip(chrome, rect, paint.screen);
    }

    /// 选区边框上的八个控制点。
    fn paint_selection_handles(&self, chrome: &Painter, rect: ERect) {
        for handle in Handle::ALL {
            let square = ERect::from_center_size(
                handle.position(rect),
                Vec2::splat(metrics::HANDLE_RADIUS * 2.0),
            );
            chrome.rect_filled(square, egui::CornerRadius::same(1), self.theme.handle_fill);
            chrome.rect_stroke(
                square,
                egui::CornerRadius::same(1),
                Stroke::new(1.0, self.theme.handle_stroke),
                StrokeKind::Outside,
            );
        }
    }

    /// 十字辅助线与放大镜（指针在工具条上时不画）。
    fn paint_cursor_layers(&self, chrome: &Painter, screen: ERect, texture: egui::TextureId) {
        let Some(cursor) = self.cursor else {
            return;
        };
        if self
            .toolbar_rect(screen)
            .is_some_and(|r| r.contains(cursor))
        {
            return;
        }
        let guides = self.selection.is_none()
            || matches!(self.drag, Drag::Create { .. } | Drag::Resize { .. })
            || (self.drag == Drag::None && self.settings.tool != ToolKind::Select);
        if guides {
            chrome.line_segment(
                [
                    Pos2::new(screen.left(), cursor.y),
                    Pos2::new(screen.right(), cursor.y),
                ],
                Stroke::new(1.0, self.theme.crosshair),
            );
            chrome.line_segment(
                [
                    Pos2::new(cursor.x, screen.top()),
                    Pos2::new(cursor.x, screen.bottom()),
                ],
                Stroke::new(1.0, self.theme.crosshair),
            );
        }
        if self.magnifier {
            self.paint_magnifier(chrome, screen, cursor, texture);
        }
    }

    /// 吸附参考线：横竖各一条贯穿整屏的淡青线。
    fn paint_snap_lines(&self, chrome: &Painter, screen: ERect) {
        if !self.active_snap.is_snapped()
            || !matches!(
                self.drag,
                Drag::Create { .. } | Drag::Move { .. } | Drag::Resize { .. }
            )
        {
            return;
        }
        let stroke = Stroke::new(1.0, self.theme.snap_line);
        if let Some(x) = self.active_snap.line_x {
            chrome.line_segment(
                [Pos2::new(x, screen.top()), Pos2::new(x, screen.bottom())],
                stroke,
            );
        }
        if let Some(y) = self.active_snap.line_y {
            chrome.line_segment(
                [Pos2::new(screen.left(), y), Pos2::new(screen.right(), y)],
                stroke,
            );
        }
    }
    fn paint_size_chip(&self, painter: &Painter, rect: ERect, screen: ERect) {
        let Some(selection) = self.selection else {
            return;
        };
        // 22 → 27：给左上角控制点留出空隙，别被 pill 压住
        let above = rect.top() - 27.0;
        let anchor = if above > screen.top() {
            Pos2::new(rect.left(), above)
        } else {
            Pos2::new(rect.left() + 2.0, rect.top() + 4.0)
        };
        // 设计稿：尺寸与坐标合成一个 pill（「840 × 600　(130, 170)」）
        let text = format!(
            "{} × {}\u{3000}({}, {})",
            selection.w, selection.h, selection.x, selection.y
        );
        chip(
            painter,
            Chip {
                anchor,
                align: Align2::LEFT_TOP,
                text: &text,
                theme: &self.theme,
            },
        );
    }

    fn paint_magnifier(
        &self,
        painter: &Painter,
        screen: ERect,
        cursor: Pos2,
        texture: egui::TextureId,
    ) {
        let box_size = metrics::MAGNIFIER;
        let source = box_size / metrics::MAGNIFIER_ZOOM;
        let size = self.doc.size();
        if size.is_empty() {
            return;
        }

        // 位置：默认光标右下，贴近边缘时翻到另一侧
        let mut origin = cursor + Vec2::new(24.0, 24.0);
        if origin.x + box_size > screen.right() {
            origin.x = cursor.x - 24.0 - box_size;
        }
        if origin.y + box_size > screen.bottom() {
            origin.y = cursor.y - 24.0 - box_size;
        }
        origin.x = origin.x.clamp(
            screen.left(),
            (screen.right() - box_size).max(screen.left()),
        );
        origin.y = origin
            .y
            .clamp(screen.top(), (screen.bottom() - box_size).max(screen.top()));

        let dest = ERect::from_min_size(origin, Vec2::splat(box_size));
        let src = ERect::from_center_size(cursor, Vec2::splat(source));
        let uv = ERect::from_min_max(
            Pos2::new(src.left() / size.w as f32, src.top() / size.h as f32),
            Pos2::new(src.right() / size.w as f32, src.bottom() / size.h as f32),
        );

        self.paint_magnifier_frame(painter, dest, uv, texture);

        // 读数：颜色 + 全局像素坐标（见 `paint_readout`）
        let px = self
            .doc
            .base()
            .pixel(cursor.x.floor() as i32, cursor.y.floor() as i32);
        let global =
            self.bounds.origin() + Point::new(cursor.x.floor() as i32, cursor.y.floor() as i32);
        self.paint_readout(painter, dest, screen, Readout { px, global });
    }

    /// 放大镜外框、当前像素格与十字线（不含读数卡片）。
    fn paint_magnifier_frame(
        &self,
        painter: &Painter,
        dest: ERect,
        uv: ERect,
        texture: egui::TextureId,
    ) {
        let box_size = metrics::MAGNIFIER;
        let source = box_size / metrics::MAGNIFIER_ZOOM;
        painter.rect_filled(
            dest.expand(1.0),
            egui::CornerRadius::same(5),
            self.theme.label_bg,
        );
        painter.image(texture, dest, uv, Color32::WHITE);

        // 当前像素：放大后一格就是一个像素
        let center = dest.center();
        let cell = box_size / source;
        painter.rect_stroke(
            ERect::from_center_size(center, Vec2::splat(cell)),
            egui::CornerRadius::ZERO,
            Stroke::new(1.0, self.theme.accent),
            StrokeKind::Inside,
        );
        painter.line_segment(
            [
                Pos2::new(dest.left(), center.y),
                Pos2::new(dest.right(), center.y),
            ],
            Stroke::new(1.0, self.theme.crosshair),
        );
        painter.line_segment(
            [
                Pos2::new(center.x, dest.top()),
                Pos2::new(center.x, dest.bottom()),
            ],
            Stroke::new(1.0, self.theme.crosshair),
        );
        painter.rect_stroke(
            dest,
            egui::CornerRadius::same(4),
            Stroke::new(1.0, self.theme.magnifier_border),
            StrokeKind::Outside,
        );
    }

    /// 放大镜底下的读数卡片。
    ///
    /// 早先是"色块 + 两个小胶囊"，三者宽度各不相同，贴在一起像三块碎片；改成一张与放大镜框
    /// 等宽的卡片：色块 + `#RRGGBB`（label 级、主色），下面两行说明级的 `rgb(...)` 与全局坐标。
    fn paint_readout(&self, painter: &Painter, anchor: ERect, screen: ERect, readout: Readout) {
        let theme = &self.theme;
        let card = readout_rect(anchor, screen);
        let corner = egui::CornerRadius::same(metrics::CORNER_PANEL);
        painter.rect_filled(card, corner, theme.surface_raised);
        painter.rect_stroke(
            card,
            corner,
            Stroke::new(1.0, theme.outline),
            StrokeKind::Inside,
        );

        let pad = metrics::SPACE_2;
        let swatch = ERect::from_min_size(
            Pos2::new(card.left() + pad, card.top() + pad),
            Vec2::splat(22.0),
        );
        paint_readout_swatch(
            painter,
            theme,
            ReadoutSwatch {
                rect: swatch,
                px: readout.px,
            },
        );
        paint_readout_text(
            painter,
            ReadoutCard {
                card,
                swatch,
                readout,
                theme,
            },
        );
    }
}

/// 读数卡片的三行文本：十六进制、rgb() 与全局坐标。
fn paint_readout_text(painter: &Painter, layout: ReadoutCard<'_>) {
    let pad = metrics::SPACE_2;
    let card = layout.card;
    let swatch = layout.swatch;
    let px = layout.readout.px;
    let theme = layout.theme;
    painter.text(
        Pos2::new(swatch.right() + pad, swatch.center().y),
        Align2::LEFT_CENTER,
        format!("#{:02X}{:02X}{:02X}", px[0], px[1], px[2]),
        egui::FontId::proportional(metrics::TEXT_LABEL),
        theme.on_surface,
    );
    painter.text(
        Pos2::new(card.left() + pad, swatch.bottom() + 6.0),
        Align2::LEFT_TOP,
        format!("rgb({}, {}, {})", px[0], px[1], px[2]),
        egui::FontId::proportional(metrics::TEXT_CAPTION),
        theme.on_surface_dim,
    );
    painter.text(
        Pos2::new(card.left() + pad, swatch.bottom() + 6.0 + 16.0),
        Align2::LEFT_TOP,
        format!("({}, {})", layout.readout.global.x, layout.readout.global.y),
        egui::FontId::proportional(metrics::TEXT_CAPTION),
        theme.on_surface_faint,
    );
}

/// 无填充的矩形标注（文字/序号/选择/激光的占位形状）。
fn plain_rect_annotation(rect: ERect, stroke: Stroke) -> Annotation {
    Annotation::Rect {
        rect,
        stroke,
        fill: None,
        rounding: 0.0,
    }
}

/// 当前像素色块与描边。
fn paint_readout_swatch(painter: &Painter, theme: &Theme, swatch: ReadoutSwatch) {
    painter.rect_filled(
        swatch.rect,
        egui::CornerRadius::same(metrics::CORNER_INPUT),
        Color32::from_rgb(swatch.px[0], swatch.px[1], swatch.px[2]),
    );
    painter.rect_stroke(
        swatch.rect,
        egui::CornerRadius::same(metrics::CORNER_INPUT),
        Stroke::new(1.0, theme.outline_strong),
        StrokeKind::Inside,
    );
}

/// 遮罩背板的亮度模式。
#[derive(Clone, Copy, PartialEq, Eq)]
enum BackdropMode {
    /// 没有选区：保持原亮度（不先闪暗）。
    Bright,
    /// 开始框选/已有选区：压暗选区外。
    Dimmed,
}

/// 遮罩背板的着色：没有选区不压暗（不先闪暗），开始/已有选区才压暗选区外。
fn backdrop_tint(mode: BackdropMode) -> Color32 {
    match mode {
        BackdropMode::Bright => Color32::WHITE,
        BackdropMode::Dimmed => DIM_TINT,
    }
}

/// `capture_cfg` 目前只用于把「提示音」等偏好透传给宿主。
impl Overlay {
    /// 本次遮罩会话使用的捕获配置（提示音等偏好由此透传给宿主）。
    #[must_use]
    pub fn capture_config(&self) -> &CaptureConfig {
        &self.capture_cfg
    }
}

// ---------------------------------------------------------------------------
// 纯函数工具（可无头测试）
// ---------------------------------------------------------------------------

fn to_egui(rect: Rect) -> ERect {
    ERect::from_min_size(
        Pos2::new(rect.x as f32, rect.y as f32),
        Vec2::new(rect.w as f32, rect.h as f32),
    )
}

fn from_egui(rect: ERect) -> Rect {
    Rect::from_corners(
        Point::new(rect.min.x.round() as i32, rect.min.y.round() as i32),
        Point::new(rect.max.x.round() as i32, rect.max.y.round() as i32),
    )
}

fn uv_of(rect: Rect, size: Size) -> ERect {
    let w = size.w.max(1) as f32;
    let h = size.h.max(1) as f32;
    ERect::from_min_max(
        Pos2::new(rect.x as f32 / w, rect.y as f32 / h),
        Pos2::new(rect.right() as f32 / w, rect.bottom() as f32 / h),
    )
}

fn clamp_pos(pos: Pos2, screen: ERect) -> Pos2 {
    Pos2::new(
        pos.x.clamp(screen.left(), screen.right()),
        pos.y.clamp(screen.top(), screen.bottom()),
    )
}

fn screen_rect(screen: ERect) -> Rect {
    Rect::new(
        screen.min.x.round() as i32,
        screen.min.y.round() as i32,
        screen.width().round().max(1.0) as u32,
        screen.height().round().max(1.0) as u32,
    )
}

fn clamp_rect(rect: Rect, screen: ERect) -> Rect {
    rect.intersect(screen_rect(screen))
}

/// 平移时保持尺寸不变，只是把整体夹回屏幕内。
fn clamp_rect_move(original: Rect, moved: ERect, screen: ERect) -> Rect {
    let mut rect = from_egui(moved);
    rect.w = original.w;
    rect.h = original.h;
    let bounds = screen_rect(screen);
    let max_x = (bounds.right() - rect.w as i32).max(bounds.left());
    let max_y = (bounds.bottom() - rect.h as i32).max(bounds.top());
    rect.x = rect.x.clamp(bounds.left(), max_x);
    rect.y = rect.y.clamp(bounds.top(), max_y);
    rect
}

/// 方向键微调：只平移到屏幕内，宽高保持不变；已经贴边时保持不动。
fn nudge_rect(selection: Rect, dx: i32, dy: i32, screen: ERect) -> Rect {
    clamp_rect_move(selection, to_egui(selection.translate(dx, dy)), screen)
}

/// 控件探测缓存的可用条件：指针没有移开（容差内）且答案尚未过期。
#[derive(Clone, Copy)]
struct ProbeFreshness {
    /// 指针相对上次探测位置移动超过容差。
    moved: bool,
    /// 距离上次探测已超过节流间隔。
    stale: bool,
}

/// 指针相对上次探测位置是否移动超过容差。
#[derive(Clone, Copy, PartialEq, Eq)]
enum ProbeMovement {
    /// 仍在容差内。
    Stationary,
    /// 已移开。
    Moved,
}

/// 控件探测缓存是否可直接复用：位置仍在容差内（`!moved`）**且**答案尚未过期。
/// 任一条件不成立都必须重问，不能把上一个控件的矩形用于刚移入的新位置。
fn control_probe_reusable(freshness: ProbeFreshness) -> bool {
    !freshness.moved && !freshness.stale
}

/// 后台控件探测刷新期间，原地指针沿用上一份控件矩形（避免窗口级↔控件级高亮闪）。
fn sticky_control_rect(previous: Option<ERect>, movement: ProbeMovement) -> Option<ERect> {
    if movement == ProbeMovement::Moved {
        None
    } else {
        previous
    }
}

/// 后台轮询到的控件答案。
struct PolledControl {
    /// 结果是否仍对应当前悬停点（在探测容差内）。
    same_position: bool,
    /// 之前记录的控件矩形。
    previous: Option<ERect>,
    /// 后台新返回的控件矩形。
    incoming: Option<ERect>,
}

/// 同一位置的 150ms 后台刷新偶发返回 None（浏览器无障碍树刚启用等）时，不要从已有的
/// 控件级高亮降级回窗口级再升回来——那会在鼠标不动时闪。向下一个真正的新结果保持旧值。
fn polled_control_rect(polled: PolledControl) -> Option<ERect> {
    match polled.incoming {
        Some(rect) => Some(rect),
        None if polled.same_position => polled.previous,
        None => None,
    }
}

/// 键盘归属：哪些界面元素正在占用键盘。
#[derive(Clone, Copy, Default)]
struct ShortcutOwners {
    /// 正在输入文字标注。
    text_active: bool,
    /// 上一帧有工具条弹窗打开。
    popup_was_open: bool,
    /// 有其它控件持有键盘焦点。
    widget_focused: bool,
}

/// 键盘是否属于遮罩里的文字输入、弹窗或其它已聚焦控件（而不是全局截图快捷键）。
fn overlay_shortcuts_captured(owners: ShortcutOwners) -> bool {
    owners.text_active || owners.popup_was_open || owners.widget_focused
}

/// 一次按键处理的结果：已消费（可能带回结果）或未命中任何快捷键。
enum KeyOutcome {
    /// 已处理，携带可选的遮罩结果。
    Handled(Option<OverlayResult>),
    /// 没有命中 Ctrl 组合键，交给后续方向键/回车处理。
    NotHandled,
}

/// 是否按住 Shift（方向键加速 / Ctrl+Z 重做）。
#[derive(Clone, Copy, PartialEq, Eq)]
enum KeyShift {
    /// 未按 Shift。
    Normal,
    /// 按住 Shift。
    Held,
}

/// 数字键 1..9 与 0 映射到工具下标 0..9。
fn digit_key_index(ctx: &egui::Context) -> Option<usize> {
    ctx.input(|i| {
        [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
            Key::Num0,
        ]
        .iter()
        .position(|key| i.key_pressed(*key))
    })
}

/// Ctrl+C/S/T/O 对应的遮罩动作（都没有按下时为 `None`）。
fn ctrl_action_key(ctx: &egui::Context) -> Option<OverlayAction> {
    let (c, s, t, o) = ctx.input(|i| {
        (
            i.key_pressed(Key::C),
            i.key_pressed(Key::S),
            i.key_pressed(Key::T),
            i.key_pressed(Key::O),
        )
    });
    if c {
        Some(OverlayAction::Copy)
    } else if s {
        Some(OverlayAction::Save)
    } else if t {
        Some(OverlayAction::Pin)
    } else if o {
        Some(OverlayAction::Ocr)
    } else {
        None
    }
}

/// 拉伸时实际跟随指针的两条边。通常等于 `Handle::moves_*`；但当指针越过对边、
/// 矩形翻转后，跟随光标的已经是相反一侧（例如 W 越过右边后光标在右侧）。
fn resize_moving_edges(original: ERect, handle: Handle, pos: Pos2) -> MovingEdges {
    let mut moving = MovingEdges::default();
    if handle.moves_left() || handle.moves_right() {
        let cursor_on_left = if handle.moves_left() {
            pos.x <= original.max.x
        } else {
            pos.x < original.min.x
        };
        moving.left = cursor_on_left;
        moving.right = !cursor_on_left;
    }
    if handle.moves_top() || handle.moves_bottom() {
        let cursor_on_top = if handle.moves_top() {
            pos.y <= original.max.y
        } else {
            pos.y < original.min.y
        };
        moving.top = cursor_on_top;
        moving.bottom = !cursor_on_top;
    }
    moving
}

/// 把 `snap_resize` 给出的位移只施加到被拖动的边，固定不动的对边保持原位。
fn apply_resize_snap(rect: ERect, moving: MovingEdges, delta: Vec2) -> ERect {
    let mut min = rect.min;
    let mut max = rect.max;
    if moving.left {
        min.x += delta.x;
    }
    if moving.right {
        max.x += delta.x;
    }
    if moving.top {
        min.y += delta.y;
    }
    if moving.bottom {
        max.y += delta.y;
    }
    ERect::from_two_pos(min, max)
}

fn resize_rect(original: ERect, handle: Handle, pos: Pos2, screen: ERect) -> ERect {
    let mut min = original.min;
    let mut max = original.max;
    if handle.moves_left() {
        min.x = pos.x;
    }
    if handle.moves_right() {
        max.x = pos.x;
    }
    if handle.moves_top() {
        min.y = pos.y;
    }
    if handle.moves_bottom() {
        max.y = pos.y;
    }
    ERect::from_two_pos(min, max).intersect(screen)
}

/// 命中测试用的控制点：**贴屏幕边的那几个不算**。
///
/// 选区贴边时（整屏截图、`Ctrl+R` 复原的上次区域、吸附到窗口边），它的控制点正好落在
/// 屏幕边界上——而用户把指针移到屏幕边缘，本意往往是"从边上再重新框一块"。原来的顺序是
/// 控制点优先，于是光标先变成缩放双箭头，一拖就把整块选区连图带着缩，看起来像
/// "屏幕帧被拖走了"（用户反馈，见 HANDOFF 第 84 节）。
///
/// 贴着屏幕边的那些边本来就无法再往外扩，跳过它们不影响正常缩放；
/// 想缩小仍然可以从对面那条边拖。
fn handle_at_in_screen(rect: ERect, pos: Pos2, screen: ERect) -> Option<Handle> {
    Handle::ALL
        .into_iter()
        .filter(|h| {
            let p = h.position(rect);
            p.x > screen.min.x + 1.0
                && p.x < screen.max.x - 1.0
                && p.y > screen.min.y + 1.0
                && p.y < screen.max.y - 1.0
        })
        .filter_map(|h| {
            let distance = h.position(rect).distance(pos);
            (distance <= metrics::HANDLE_HIT).then_some((h, distance))
        })
        // 小选区的命中圈会重叠：取最近的控制点，而不是枚举顺序里的第一个。
        // 距离完全相等时用角优先、顺时针的固定平手规则，保证结果可预测。
        .min_by(|(ha, da), (hb, db)| {
            da.total_cmp(db)
                .then_with(|| ha.tie_rank().cmp(&hb.tie_rank()))
        })
        .map(|(handle, _)| handle)
}

/// 退化标注（面积/长度过小）不入库，避免误点产生看不见的对象。
fn is_degenerate(annotation: &Annotation) -> bool {
    match annotation {
        Annotation::Rect { rect, .. } | Annotation::Ellipse { rect, .. } => {
            rect.width() < 2.0 || rect.height() < 2.0
        }
        Annotation::Arrow { from, to, .. } => from.distance(*to) < 3.0,
        Annotation::Freehand { points, .. } | Annotation::Highlighter { points, .. } => {
            points.len() < 2
        }
        Annotation::Text { text, .. } => text.trim().is_empty(),
        Annotation::Counter { .. } => false,
    }
}

/// 胶囊标签的绘制参数。
struct Chip<'a> {
    anchor: Pos2,
    align: Align2,
    text: &'a str,
    theme: &'a Theme,
}

/// 画一个「胶囊」背景 + 文本的小标签，返回其矩形。
fn chip(painter: &Painter, spec: Chip<'_>) -> ERect {
    let galley = painter.layout_no_wrap(
        spec.text.to_owned(),
        egui::FontId::proportional(12.0),
        spec.theme.label_fg,
    );
    let padding = Vec2::new(7.0, 4.0);
    let rect = spec
        .align
        .anchor_size(spec.anchor, galley.size() + padding * 2.0);
    painter.rect_filled(rect, egui::CornerRadius::same(6), spec.theme.label_bg);
    painter.galley(rect.min + padding, galley, spec.theme.label_fg);
    rect
}

/// 放大镜读数卡片的高度与到放大镜框的间距。
const READOUT_HEIGHT: f32 = 76.0;
const READOUT_GAP: f32 = 6.0;

/// 放大镜读数卡片的位置：与放大镜框等宽，默认挂在框下 [`READOUT_GAP`] 点。
///
/// 屏幕下方放不下就翻到框上面；两个方向都越界时按屏幕边缘夹住。纯几何，方便直接测。
fn readout_rect(anchor: ERect, screen: ERect) -> ERect {
    let size = Vec2::new(anchor.width().max(metrics::MAGNIFIER), READOUT_HEIGHT);
    let mut origin = Pos2::new(anchor.left(), anchor.bottom() + READOUT_GAP);
    if origin.y + size.y > screen.bottom() {
        origin.y = anchor.top() - READOUT_GAP - size.y;
    }
    origin.x = origin
        .x
        .clamp(screen.left(), (screen.right() - size.x).max(screen.left()));
    origin.y = origin
        .y
        .clamp(screen.top(), (screen.bottom() - size.y).max(screen.top()));
    ERect::from_min_size(origin, size)
}

/// 从候选矩形里挑出包含 `pos` 且**面积最小**的那个。
fn smallest_containing(rects: &[ERect], pos: Pos2) -> Option<ERect> {
    rects
        .iter()
        .filter(|rect| rect.contains(pos))
        .min_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
        .copied()
}

/// 「单击选中高亮窗口」的判定：纯函数，方便直接测。
///
/// 返回 `None` 表示这次不是"单击选窗口"：移动超过 [`CLICK_SLOP`]（是拖拽）、
/// 按下时没有高亮窗口（调用方已经按工具/选区状态过滤过）、或者夹取之后选区太小。
fn click_target_selection(
    press: Pos2,
    release: Pos2,
    target: Option<ERect>,
    screen: ERect,
) -> Option<Rect> {
    if release.distance(press) > CLICK_SLOP {
        return None;
    }
    let clamped = clamp_rect(from_egui(target?), screen);
    if clamped.w < MIN_SELECTION || clamped.h < MIN_SELECTION {
        return None;
    }
    Some(clamped)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> ERect {
        ERect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0))
    }

    #[test]
    fn the_readout_card_hangs_below_the_magnifier() {
        let anchor = ERect::from_min_size(Pos2::new(300.0, 200.0), Vec2::new(140.0, 140.0));
        let card = readout_rect(anchor, screen());
        // 与放大镜框左对齐、等宽，挂在框下面
        assert_eq!(card.left(), anchor.left());
        assert_eq!(card.width(), anchor.width());
        assert_eq!(card.top(), anchor.bottom() + READOUT_GAP);
    }

    #[test]
    fn the_readout_card_flips_up_near_the_bottom_edge() {
        let anchor = ERect::from_min_size(Pos2::new(300.0, 700.0), Vec2::new(140.0, 140.0));
        let card = readout_rect(anchor, screen());
        // 框下面放不下 → 翻到框上面
        assert_eq!(card.bottom(), anchor.top() - READOUT_GAP);
        assert!(card.bottom() <= screen().bottom());
    }

    #[test]
    fn the_readout_card_stays_on_screen_in_the_corner() {
        let anchor = ERect::from_min_size(Pos2::new(980.0, 780.0), Vec2::new(140.0, 140.0));
        let card = readout_rect(anchor, screen());
        assert!(card.right() <= screen().right());
        assert!(card.bottom() <= screen().bottom());
        assert!(card.left() >= screen().left() && card.top() >= screen().top());
    }

    #[test]
    fn smallest_containing_prefers_the_inner_window() {
        let big = ERect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(1000.0, 800.0));
        let small = ERect::from_min_size(Pos2::new(400.0, 300.0), Vec2::new(200.0, 150.0));
        let rects = vec![big, small];
        // 小窗口压在最大化窗口上面：鼠标在小窗口里必须选中小的那个
        assert_eq!(
            smallest_containing(&rects, Pos2::new(500.0, 400.0)),
            Some(small)
        );
        // 小窗口之外仍然是大的
        assert_eq!(
            smallest_containing(&rects, Pos2::new(100.0, 100.0)),
            Some(big)
        );
        // 谁都不包含 → 没有
        assert_eq!(smallest_containing(&rects, Pos2::new(1200.0, 100.0)), None);
    }

    #[test]
    fn click_on_a_highlighted_window_becomes_the_selection() {
        let target = ERect::from_min_size(Pos2::new(100.0, 120.0), Vec2::new(300.0, 200.0));
        // 单击（几乎没有移动）→ 用窗口矩形作选区
        let picked = click_target_selection(
            Pos2::new(200.0, 200.0),
            Pos2::new(201.0, 200.5),
            Some(target),
            screen(),
        );
        assert_eq!(picked, Some(Rect::new(100, 120, 300, 200)));

        // 拖拽（移动超过阈值）→ 不是"选窗口"，交给正常的框选
        assert_eq!(
            click_target_selection(
                Pos2::new(200.0, 200.0),
                Pos2::new(260.0, 240.0),
                Some(target),
                screen()
            ),
            None
        );

        // 按下时没有高亮窗口 → 什么也不做（正常拖出小选区）
        assert_eq!(
            click_target_selection(
                Pos2::new(200.0, 200.0),
                Pos2::new(200.0, 200.0),
                None,
                screen()
            ),
            None
        );
    }

    #[test]
    fn click_selection_is_clamped_to_the_screen() {
        // 窗口有一半在屏幕外（多屏/跨屏窗口）：夹到屏幕内，且不能退化成空选区
        let target = ERect::from_min_size(Pos2::new(-200.0, 700.0), Vec2::new(400.0, 300.0));
        let picked = click_target_selection(
            Pos2::new(10.0, 710.0),
            Pos2::new(10.0, 710.0),
            Some(target),
            screen(),
        )
        .expect("夹取之后仍然是合法选区");
        assert_eq!(picked, Rect::new(0, 700, 200, 100));
    }

    #[test]
    fn rect_egui_roundtrip_is_lossless_for_integers() {
        let r = Rect::new(-10, 20, 300, 400);
        assert_eq!(from_egui(to_egui(r)), r);
    }

    #[test]
    fn uv_maps_selection_into_texture_space() {
        let size = Size::new(1000, 500);
        let uv = uv_of(Rect::new(500, 250, 500, 250), size);
        assert!((uv.min.x - 0.5).abs() < 1e-6);
        assert!((uv.min.y - 0.5).abs() < 1e-6);
        assert!((uv.max.x - 1.0).abs() < 1e-6);
        assert!((uv.max.y - 1.0).abs() < 1e-6);
    }

    #[test]
    fn handle_hit_test_finds_corners_and_misses_center() {
        let rect = ERect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(200.0, 200.0));
        assert_eq!(
            handle_at_in_screen(rect, Pos2::new(100.0, 100.0), screen()),
            Some(Handle::NW)
        );
        assert_eq!(
            handle_at_in_screen(rect, Pos2::new(300.0, 300.0), screen()),
            Some(Handle::SE)
        );
        assert_eq!(
            handle_at_in_screen(rect, Pos2::new(200.0, 100.0), screen()),
            Some(Handle::N)
        );
        assert_eq!(
            handle_at_in_screen(rect, Pos2::new(200.0, 200.0), screen()),
            None
        );
    }

    #[test]
    fn handles_that_sit_on_the_screen_border_are_ignored() {
        let screen = ERect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(1920.0, 1080.0));
        // 整屏选区：四周的控制点全在屏幕边界上，一个都不该命中，
        // 这样指针贴到屏幕边时是"新框选"而不是"缩放整块选区"。
        for probe in [
            Pos2::new(0.0, 0.0),
            Pos2::new(1920.0, 1080.0),
            Pos2::new(1920.0, 540.0),
            Pos2::new(960.0, 0.0),
        ] {
            assert_eq!(handle_at_in_screen(screen, probe, screen), None);
        }
        // 离开屏幕边的选区，控制点照常可用。
        let inset = ERect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(200.0, 200.0));
        assert_eq!(
            handle_at_in_screen(inset, Pos2::new(300.0, 300.0), screen),
            Some(Handle::SE)
        );
        // 贴右边界的那条边不再可拖，但左边还在。
        let right_flush = ERect::from_min_size(Pos2::new(1500.0, 100.0), Vec2::new(420.0, 300.0));
        assert_eq!(
            handle_at_in_screen(right_flush, Pos2::new(1920.0, 250.0), screen),
            None
        );
        assert_eq!(
            handle_at_in_screen(right_flush, Pos2::new(1500.0, 250.0), screen),
            Some(Handle::W)
        );
    }

    #[test]
    fn small_selection_handles_pick_the_nearest_center_not_the_first_in_enum_order() {
        // 10×10 的选区短边小于两倍命中半径，多个控制点命中圈互相覆盖。
        let rect = ERect::from_min_size(Pos2::new(100.0, 100.0), Vec2::splat(10.0));
        let probes = [
            (Handle::NW, Pos2::new(100.0, 100.0)),
            (Handle::N, Pos2::new(105.0, 100.0)),
            (Handle::NE, Pos2::new(110.0, 100.0)),
            (Handle::E, Pos2::new(110.0, 105.0)),
            (Handle::SE, Pos2::new(110.0, 110.0)),
            (Handle::S, Pos2::new(105.0, 110.0)),
            (Handle::SW, Pos2::new(100.0, 110.0)),
            (Handle::W, Pos2::new(100.0, 105.0)),
        ];
        for (expected, probe) in probes {
            assert_eq!(
                handle_at_in_screen(rect, probe, screen()),
                Some(expected),
                "{probe:?} 最近的应当是 {expected:?}"
            );
        }

        // 最小合法选区（4×4）：每个中心点仍然命中自己，不再一律先命中 NW。
        let tiny = ERect::from_min_size(Pos2::new(100.0, 100.0), Vec2::splat(4.0));
        assert_eq!(
            handle_at_in_screen(tiny, Pos2::new(104.0, 104.0), screen()),
            Some(Handle::SE)
        );
        assert_eq!(
            handle_at_in_screen(tiny, Pos2::new(100.0, 104.0), screen()),
            Some(Handle::SW)
        );

        // 明确平手规则：NW 与 N 等距时角优先。
        let larger = ERect::from_min_size(Pos2::new(100.0, 100.0), Vec2::splat(20.0));
        assert_eq!(
            handle_at_in_screen(larger, Pos2::new(105.0, 100.0), screen()),
            Some(Handle::NW)
        );
    }

    #[test]
    fn resize_from_west_moves_only_the_left_edge() {
        let original = ERect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(200.0, 200.0));
        let result = resize_rect(original, Handle::W, Pos2::new(150.0, 500.0), screen());
        assert_eq!(result.min, Pos2::new(150.0, 100.0));
        assert_eq!(result.max, Pos2::new(300.0, 300.0));
    }

    #[test]
    fn resize_can_flip_the_rectangle_without_negative_size() {
        let original = ERect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(200.0, 200.0));
        let result = resize_rect(original, Handle::W, Pos2::new(400.0, 200.0), screen());
        assert!(result.width() > 0.0);
        assert_eq!(result.min.x, 300.0);
    }

    #[test]
    fn resize_is_clamped_to_the_screen() {
        let original = ERect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(200.0, 200.0));
        let result = resize_rect(original, Handle::E, Pos2::new(5000.0, 200.0), screen());
        assert!(result.max.x <= 1000.0);
    }

    #[test]
    fn create_rect_clamps_to_screen() {
        let rect = ERect::from_two_pos(Pos2::new(-50.0, -50.0), Pos2::new(120.0, 90.0));
        assert_eq!(from_egui(rect), Rect::new(-50, -50, 170, 140));
        assert_eq!(
            clamp_rect(from_egui(rect), screen()),
            Rect::new(0, 0, 120, 90)
        );
    }

    #[test]
    fn move_keeps_size_and_stays_inside() {
        let original = Rect::new(100, 100, 200, 150);
        let moved = to_egui(original).translate(Vec2::new(950.0, 0.0));
        let clamped = clamp_rect_move(original, moved, screen());
        assert_eq!((clamped.w, clamped.h), (200, 150));
        assert!(clamped.right() <= 1000);
    }

    #[test]
    fn move_from_negative_drag_lands_at_origin() {
        let original = Rect::new(100, 100, 200, 150);
        let moved = to_egui(original).translate(Vec2::new(-500.0, -500.0));
        let clamped = clamp_rect_move(original, moved, screen());
        assert_eq!((clamped.x, clamped.y), (0, 0));
        assert_eq!((clamped.w, clamped.h), (200, 150));
    }

    #[test]
    fn arrow_nudge_keeps_the_size_when_flush_against_edges_or_tiny() {
        let screen = screen();
        let left_top_flush = Rect::new(0, 100, 200, 100);
        assert_eq!(nudge_rect(left_top_flush, -1, 0, screen), left_top_flush);
        assert_eq!(
            nudge_rect(left_top_flush, 5, 0, screen),
            Rect::new(5, 100, 200, 100)
        );

        let right_bottom_flush = Rect::new(800, 700, 200, 100);
        assert_eq!(
            nudge_rect(right_bottom_flush, 10, 10, screen),
            right_bottom_flush
        );

        // 之前向右 Shift+方向键会 intersect 成 Rect::ZERO；现在必须原样留在屏幕内。
        let tiny_right_flush = Rect::new(992, 100, 8, 100);
        assert_eq!(
            nudge_rect(tiny_right_flush, 10, 0, screen),
            tiny_right_flush
        );
        assert_eq!(
            nudge_rect(tiny_right_flush, -10, 0, screen),
            Rect::new(982, 100, 8, 100)
        );
    }

    #[test]
    fn resize_snap_only_moves_the_dragged_edges_and_keeps_the_opposite_edge_fixed() {
        let screen = screen();
        let original = ERect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(200.0, 200.0));

        // 拖左边：指针离参考线 2px，吸附位移只能改 min.x，右边必须留在 300。
        let pos = Pos2::new(98.0, 100.0);
        let rect = resize_rect(original, Handle::W, pos, screen);
        let moving = resize_moving_edges(original, Handle::W, pos);
        assert!(moving.left && !moving.right);
        let targets = SnapTargets {
            xs: vec![96.0],
            ys: vec![],
        };
        let outcome = snap::snap_resize(rect, moving, &targets, snap::DEFAULT_TOLERANCE);
        assert_eq!(outcome.delta.x, -2.0);
        let snapped = apply_resize_snap(rect, moving, outcome.delta);
        assert_eq!(snapped.min.x, 96.0);
        assert_eq!(snapped.max.x, 300.0, "固定不动的右边不能被整体平移带走");

        // 拖右下角：只有 right/bottom 动，NW 保持原样。
        let pos = Pos2::new(303.0, 297.0);
        let rect = resize_rect(original, Handle::SE, pos, screen);
        let moving = resize_moving_edges(original, Handle::SE, pos);
        assert!(moving.right && moving.bottom && !moving.left && !moving.top);
        let targets = SnapTargets {
            xs: vec![305.0],
            ys: vec![295.0],
        };
        let outcome = snap::snap_resize(rect, moving, &targets, snap::DEFAULT_TOLERANCE);
        let snapped = apply_resize_snap(rect, moving, outcome.delta);
        assert_eq!(snapped.min, Pos2::new(100.0, 100.0));
        assert_eq!(snapped.max, Pos2::new(305.0, 295.0));
    }

    #[test]
    fn resize_snap_after_crossing_the_opposite_edge_follows_the_cursor_side() {
        let screen = screen();
        let original = ERect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(200.0, 200.0));
        // W 控制点被拖过原来的右边 300：矩形翻转为 300..350，此时光标实际控制右边。
        let pos = Pos2::new(350.0, 200.0);
        let rect = resize_rect(original, Handle::W, pos, screen);
        assert_eq!(rect.min.x, 300.0);
        assert_eq!(rect.max.x, 350.0);
        let moving = resize_moving_edges(original, Handle::W, pos);
        assert!(!moving.left && moving.right, "翻转后移动的应是右侧");
        let targets = SnapTargets {
            xs: vec![355.0],
            ys: vec![],
        };
        let outcome = snap::snap_resize(rect, moving, &targets, snap::DEFAULT_TOLERANCE);
        let snapped = apply_resize_snap(rect, moving, outcome.delta);
        assert_eq!(snapped.min.x, 300.0, "翻转后原右边是固定边，不应移动");
        assert_eq!(snapped.max.x, 355.0);
    }

    #[test]
    fn control_probe_cache_is_reused_only_when_stationary_and_fresh() {
        assert!(control_probe_reusable(ProbeFreshness {
            moved: false,
            stale: false,
        }));
        assert!(
            !control_probe_reusable(ProbeFreshness {
                moved: true,
                stale: false,
            }),
            "已移到新控件时即使缓存未过期也不能返回旧矩形"
        );
        assert!(
            !control_probe_reusable(ProbeFreshness {
                moved: false,
                stale: true,
            }),
            "停在原地但缓存过期时仍须刷新"
        );
        assert!(!control_probe_reusable(ProbeFreshness {
            moved: true,
            stale: true,
        }));
    }

    #[test]
    fn control_probe_keeps_previous_rect_while_stationary_and_drops_it_after_move() {
        let previous = Some(ERect::from_min_size(
            Pos2::new(10.0, 20.0),
            Vec2::splat(80.0),
        ));
        assert_eq!(
            sticky_control_rect(previous, ProbeMovement::Stationary),
            previous
        );
        assert_eq!(sticky_control_rect(previous, ProbeMovement::Moved), None);
        assert_eq!(sticky_control_rect(None, ProbeMovement::Stationary), None);
        assert_eq!(
            polled_control_rect(PolledControl {
                same_position: false,
                previous,
                incoming: None,
            }),
            None,
            "移到新位置后回落窗口级吸附是正确的"
        );
        assert_eq!(
            polled_control_rect(PolledControl {
                same_position: true,
                previous,
                incoming: None,
            }),
            previous,
            "原地刷新偶发 None 不能把控件高亮降级成窗口高亮并来回闪"
        );
        let other = Some(ERect::from_min_size(Pos2::ZERO, Vec2::splat(10.0)));
        assert_eq!(
            polled_control_rect(PolledControl {
                same_position: true,
                previous,
                incoming: other,
            }),
            other
        );
    }

    #[test]
    fn asynchronous_control_probe_returns_immediately_then_delivers_the_result() {
        let worker = ControlWorker::start(Box::new(|_| {
            std::thread::sleep(std::time::Duration::from_millis(250));
            Some(cuter_core::geom::Rect::new(10, 20, 30, 40))
        }));
        let Some(mut worker) = worker else {
            return; // 线程创建失败时调用方退回窗口级吸附；测试环境正常不会走到这里。
        };
        let started = std::time::Instant::now();
        worker.request(Pos2::new(5.0, 5.0), Point::new(5, 5));
        let bounds = cuter_core::geom::Rect::new(0, 0, 400, 300);
        assert!(worker.poll(bounds).is_none());
        assert!(
            started.elapsed() < std::time::Duration::from_millis(150),
            "后台 UIA 卡 250ms 时，UI 线程的轮询必须立即返回"
        );
        assert!(worker.in_flight());

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let mut delivered = None;
        while std::time::Instant::now() < deadline && delivered.is_none() {
            delivered = worker.poll(bounds);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let (at, rect) = delivered.expect("后台线程应在超时前送回结果");
        assert_eq!(at, Pos2::new(5.0, 5.0));
        assert_eq!(
            rect,
            Some(ERect::from_min_size(
                Pos2::new(10.0, 20.0),
                Vec2::new(30.0, 40.0)
            ))
        );
        assert!(!worker.in_flight());
    }

    #[test]
    fn overlay_shortcuts_yield_to_text_popups_and_focused_widgets() {
        let owners = |text_active, popup_was_open, widget_focused| ShortcutOwners {
            text_active,
            popup_was_open,
            widget_focused,
        };
        assert!(
            overlay_shortcuts_captured(owners(true, false, false)),
            "文字输入优先"
        );
        assert!(
            overlay_shortcuts_captured(owners(false, true, false)),
            "弹窗优先"
        );
        assert!(
            overlay_shortcuts_captured(owners(false, false, true)),
            "非文本控件焦点优先"
        );
        assert!(overlay_shortcuts_captured(owners(true, true, true)));
        assert!(
            !overlay_shortcuts_captured(owners(false, false, false)),
            "无输入承接时才走全局快捷键"
        );
    }

    #[test]
    fn degenerate_annotations_are_rejected() {
        assert!(is_degenerate(&Annotation::Rect {
            rect: ERect::from_min_size(Pos2::ZERO, Vec2::new(1.0, 1.0)),
            stroke: Stroke::new(1.0, Color32::RED),
            fill: None,
            rounding: 0.0,
        }));
        assert!(!is_degenerate(&Annotation::Rect {
            rect: ERect::from_min_size(Pos2::ZERO, Vec2::splat(10.0)),
            stroke: Stroke::new(1.0, Color32::RED),
            fill: None,
            rounding: 0.0,
        }));
        assert!(is_degenerate(&Annotation::Freehand {
            points: vec![Pos2::ZERO],
            stroke: Stroke::new(1.0, Color32::RED),
        }));
        assert!(is_degenerate(&Annotation::Arrow {
            from: Pos2::ZERO,
            to: Pos2::new(1.0, 1.0),
            stroke: Stroke::new(1.0, Color32::RED),
            head_len: 4.0,
        }));
        assert!(!is_degenerate(&Annotation::Counter {
            center: Pos2::ZERO,
            index: 1,
            color: Color32::RED,
            radius: 10.0,
        }));
    }

    #[test]
    fn every_handle_moves_at_least_one_edge() {
        for handle in Handle::ALL {
            assert!(
                handle.moves_left()
                    || handle.moves_right()
                    || handle.moves_top()
                    || handle.moves_bottom(),
                "{handle:?} 不移动任何边"
            );
        }
    }

    #[test]
    fn clamp_pos_keeps_cursor_on_screen() {
        assert_eq!(
            clamp_pos(Pos2::new(-20.0, 5000.0), screen()),
            Pos2::new(0.0, 800.0)
        );
    }

    #[test]
    fn pin_result_carries_the_opacity_chosen_in_the_more_menu() {
        let mut overlay = overlay(&Config::default());
        assert!(
            overlay
                .apply_toolbar(ToolbarAction::SetOpacity(0.37))
                .is_none()
        );
        let result = overlay
            .apply_toolbar(ToolbarAction::Pin)
            .expect("Pin 动作应产生结果");
        assert!(matches!(result.action, OverlayAction::Pin));
        assert!((result.pin_opacity - 0.37).abs() < 1e-6);
    }

    /// 造一个尺寸可控的遮罩，用于验证与像素无关的状态机。
    fn overlay(config: &Config) -> Overlay {
        use cuter_core::capture::DesktopShot;
        use cuter_core::frame::Frame;

        let shot = DesktopShot {
            frame: Frame::new(Size::new(400, 300)),
            bounds: Rect::new(0, 0, 400, 300),
            monitors: Vec::new(),
            cursor: None,
        };
        Overlay::new(OverlayInit {
            shot,
            config,
            theme: Theme::dark(),
            font: None,
            snap_windows: Vec::new(),
        })
    }

    fn test_screen() -> ERect {
        ERect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))
    }

    fn pointer_button(pos: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        }
    }

    fn pointer_press(pos: Pos2) -> Vec<egui::Event> {
        vec![egui::Event::PointerMoved(pos), pointer_button(pos, true)]
    }

    fn pointer_release(pos: Pos2) -> Vec<egui::Event> {
        vec![egui::Event::PointerMoved(pos), pointer_button(pos, false)]
    }

    fn pointer_frame(
        overlay: &mut Overlay,
        events: Vec<egui::Event>,
        time: f64,
    ) -> Option<OverlayResult> {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(test_screen()),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut result = None;
        ctx.run_ui(input, |ui| {
            result = overlay.handle_pointer(ui.ctx(), test_screen(), None);
        })
        .drop_without_applying_deltas();
        result
    }

    fn polled_frame(
        overlay: &mut Overlay,
        pos: Pos2,
        left_down: bool,
        right_down: bool,
        time: f64,
    ) -> Option<OverlayResult> {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(test_screen()),
            time: Some(time),
            ..Default::default()
        };
        let mut result = None;
        ctx.run_ui(input, |ui| {
            overlay.set_polled_pointer(
                Some(cuter_core::geom::Point::new(pos.x as i32, pos.y as i32)),
                PointerButtons {
                    left_down,
                    right_down,
                },
            );
            overlay.cursor = Some(pos);
            result = overlay.handle_pointer(ui.ctx(), test_screen(), overlay.polled_pointer);
        })
        .drop_without_applying_deltas();
        result
    }

    #[test]
    fn global_button_polling_selects_even_when_egui_never_receives_pointer_events() {
        let config = Config::default();
        let mut overlay = overlay(&config);
        overlay.snap_enabled = false;
        overlay.toolbar.snap_enabled = false;
        overlay.control_snap_enabled = false;
        // 第一帧就已经按住：新建窗口常丢掉最初的 PointerButton/ PointerMoved。
        assert!(polled_frame(&mut overlay, Pos2::new(50.0, 60.0), true, false, 1.0).is_none());
        assert!(matches!(overlay.drag, Drag::Create { .. }));
        assert!(polled_frame(&mut overlay, Pos2::new(250.0, 220.0), true, false, 1.05).is_none());
        assert_eq!(overlay.selection, Some(Rect::new(50, 60, 200, 160)));
        assert!(polled_frame(&mut overlay, Pos2::new(250.0, 220.0), false, false, 1.10).is_none());
        assert!(matches!(overlay.drag, Drag::None));
        assert_eq!(overlay.selection, Some(Rect::new(50, 60, 200, 160)));
    }

    #[test]
    fn no_selection_keeps_the_frozen_frame_bright_until_drag_starts() {
        assert_eq!(backdrop_tint(BackdropMode::Bright), Color32::WHITE);
        assert_eq!(backdrop_tint(BackdropMode::Dimmed), DIM_TINT);
        assert_ne!(DIM_TINT, Color32::WHITE);
    }

    #[test]
    fn selection_interior_uses_default_arrow_until_an_actual_move_drag() {
        let config = Config::default();
        let mut overlay = overlay(&config);
        let selection = Rect::new(50, 50, 200, 150);
        overlay.selection = Some(selection);
        overlay.settings.tool = ToolKind::Select;
        overlay.toolbar.settings.tool = ToolKind::Select;
        overlay.cursor = Some(Pos2::new(150.0, 120.0));
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(test_screen()),
            time: Some(1.0),
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            overlay.update_cursor_icon(ui.ctx(), test_screen());
        });
        let idle_icon = out.platform_output.cursor_icon;
        out.drop_without_applying_deltas();
        assert_eq!(
            idle_icon,
            CursorIcon::Default,
            "悬停选区内不应显示四向移动图标"
        );

        overlay.drag = Drag::Move {
            grab: Pos2::new(150.0, 120.0),
            original: ERect::from_min_size(Pos2::new(50.0, 50.0), Vec2::new(200.0, 150.0)),
        };
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(test_screen()),
            time: Some(1.05),
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            overlay.update_cursor_icon(ui.ctx(), test_screen());
        });
        let dragging_icon = out.platform_output.cursor_icon;
        out.drop_without_applying_deltas();
        assert_eq!(
            dragging_icon,
            CursorIcon::Grabbing,
            "真正拖动选区时才显示移动光标"
        );
    }

    #[test]
    fn hovering_the_more_popup_uses_arrow_not_crosshair() {
        let config = Config::default();
        let mut overlay = overlay(&config);
        overlay.selection = Some(Rect::new(50, 50, 200, 150));
        overlay.settings.tool = ToolKind::Select;
        overlay.toolbar.settings.tool = ToolKind::Select;
        overlay.toolbar.show_more_popup = true;
        overlay.cursor = Some(Pos2::new(100.0, 100.0));
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(test_screen()),
            time: Some(1.0),
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            let _ = overlay.ui(ui.ctx());
        });
        out.drop_without_applying_deltas();
        let popup = overlay
            .toolbar
            .popup_rect
            .expect("More 弹层打开后必须记录真实外框");
        overlay.cursor = Some(popup.center());
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(test_screen()),
            time: Some(1.05),
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            overlay.update_cursor_icon(ui.ctx(), test_screen());
        });
        let icon = out.platform_output.cursor_icon;
        out.drop_without_applying_deltas();
        assert_eq!(
            icon,
            CursorIcon::Default,
            "More 设置弹层内应为普通箭头，不能是截图十字线"
        );
    }

    fn key_frame(overlay: &mut Overlay, key: Key) -> Option<OverlayResult> {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(test_screen()),
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            }],
            ..Default::default()
        };
        let mut result = None;
        ctx.run_ui(input, |ui| {
            result = overlay.handle_keys(ui.ctx(), test_screen());
        })
        .drop_without_applying_deltas();
        result
    }

    #[test]
    fn right_click_canceling_selection_discards_annotations_and_mosaic() {
        let config = Config::default();
        let mut overlay = overlay(&config);
        overlay.selection = Some(Rect::new(50, 50, 200, 150));
        overlay.settings.tool = ToolKind::Mosaic;
        overlay.toolbar.settings.tool = ToolKind::Mosaic;
        overlay.doc.apply_mosaic(Rect::new(70, 70, 60, 40), 12);
        overlay.doc.push_text(TextMark {
            pos: Pos2::new(60.0, 60.0),
            text: "note".to_owned(),
            color: Color32::WHITE,
            size: 16.0,
        });
        assert!(!overlay.doc.annotations().is_empty());
        assert!(overlay.doc.can_undo());

        let secondary = vec![
            egui::Event::PointerMoved(Pos2::new(160.0, 120.0)),
            egui::Event::PointerButton {
                pos: Pos2::new(160.0, 120.0),
                button: egui::PointerButton::Secondary,
                pressed: true,
                modifiers: egui::Modifiers::default(),
            },
        ];
        assert!(pointer_frame(&mut overlay, secondary, 1.0).is_none());
        assert!(overlay.selection.is_none(), "右键应取消当前选区");
        assert!(
            overlay.doc.annotations().is_empty(),
            "取消选区不能留下上一轮的文字标注"
        );
        assert!(
            !overlay.doc.can_undo() && !overlay.doc.can_redo(),
            "取消选区应丢弃上一轮的马赛克/标注撤销历史"
        );
    }

    #[test]
    fn mouse_reselecting_region_discards_previous_annotations_and_mosaic() {
        let config = Config::default();
        let mut overlay = overlay(&config);
        overlay.selection = Some(Rect::new(100, 80, 120, 80));
        overlay.settings.tool = ToolKind::Mosaic;
        overlay.toolbar.settings.tool = ToolKind::Mosaic;
        overlay.doc.apply_mosaic(Rect::new(110, 90, 50, 30), 12);
        overlay.doc.push_text(TextMark {
            pos: Pos2::new(120.0, 100.0),
            text: "stale".to_owned(),
            color: Color32::WHITE,
            size: 16.0,
        });
        assert!(!overlay.doc.annotations().is_empty());
        assert!(overlay.doc.can_undo());

        // 切回选择工具，在旧选区内部直接拖出新的选区（默认重新框选，不是移动）。
        overlay.settings.tool = ToolKind::Select;
        overlay.toolbar.settings.tool = ToolKind::Select;
        overlay.snap_enabled = false;
        overlay.toolbar.snap_enabled = false;
        overlay.control_snap_enabled = false;
        let start = Pos2::new(160.0, 120.0);
        let end = Pos2::new(220.0, 170.0);
        assert!(pointer_frame(&mut overlay, pointer_press(start), 2.0).is_none());
        assert!(
            !overlay.doc.annotations().is_empty(),
            "按下还没超过点击容差时不能提前清掉旧标注"
        );
        assert!(pointer_frame(&mut overlay, vec![egui::Event::PointerMoved(end)], 2.04).is_none());
        assert_eq!(overlay.selection, Some(Rect::new(160, 120, 60, 50)));
        assert!(
            overlay.doc.annotations().is_empty(),
            "重新框选必须丢弃上一轮文字标注"
        );
        assert!(
            !overlay.doc.can_undo() && !overlay.doc.can_redo(),
            "重新框选必须丢弃上一轮马赛克与撤销历史"
        );
        assert!(pointer_frame(&mut overlay, pointer_release(end), 2.06).is_none());
    }

    #[test]
    fn select_double_click_inside_existing_selection_confirms_the_original_region() {
        for snap_enabled in [false, true] {
            let mut config = Config::default();
            config.ocr.auto_after_capture = false;
            config.save.auto_save = false;
            let mut overlay = overlay(&config);
            let original = Rect::new(100, 80, 120, 80);
            overlay.selection = Some(original);
            overlay.settings.tool = ToolKind::Select;
            overlay.toolbar.settings.tool = ToolKind::Select;
            overlay.control_snap_enabled = false;
            overlay.snap_enabled = snap_enabled;
            overlay.toolbar.snap_enabled = snap_enabled;
            // 即便指针底下有一个更大的可吸附窗口，也不能把“选区内按下”当成选它。
            overlay.snap_rects = vec![ERect::from_min_size(
                Pos2::new(20.0, 20.0),
                Vec2::new(300.0, 240.0),
            )];
            overlay.snap_targets = SnapTargets::from_rects(&overlay.snap_rects, test_screen());

            let pos = Pos2::new(160.0, 120.0);
            assert!(
                pointer_frame(&mut overlay, pointer_press(pos), 1.0).is_none(),
                "第一下按下不应直接确认"
            );
            assert_eq!(
                overlay.selection,
                Some(original),
                "按下帧不能把旧选区改写成零尺寸 Create（snap={snap_enabled}）"
            );

            assert!(pointer_frame(&mut overlay, pointer_release(pos), 1.02).is_none());
            assert_eq!(
                overlay.selection,
                Some(original),
                "选区内松手必须保留原选区（snap={snap_enabled}）"
            );

            let confirmed = pointer_frame(&mut overlay, pointer_press(pos), 1.10)
                .expect("第二响应在双击时限内确认");
            assert_eq!(confirmed.action, OverlayAction::Copy);
            assert_eq!(confirmed.region, original, "确认的必须是用户原来的选区");
            assert_eq!(
                confirmed.frame.expect("原选区应当能烘焙出图片").size(),
                original.size()
            );
        }
    }

    #[test]
    fn select_drag_inside_existing_selection_replaces_it_only_after_moving_past_click_slop() {
        let mut config = Config::default();
        config.ocr.auto_after_capture = false;
        config.save.auto_save = false;
        let mut overlay = overlay(&config);
        let original = Rect::new(100, 80, 120, 80);
        overlay.selection = Some(original);
        overlay.settings.tool = ToolKind::Select;
        overlay.toolbar.settings.tool = ToolKind::Select;
        overlay.snap_enabled = false;
        overlay.toolbar.snap_enabled = false;
        overlay.control_snap_enabled = false;

        let start = Pos2::new(160.0, 120.0);
        assert!(pointer_frame(&mut overlay, pointer_press(start), 2.0).is_none());
        assert_eq!(overlay.selection, Some(original));

        // 真的拖起来（位移远大于 4px 点击容差）后，才开始替换为新框。
        let end = Pos2::new(220.0, 170.0);
        assert!(pointer_frame(&mut overlay, vec![egui::Event::PointerMoved(end)], 2.04).is_none());
        assert_eq!(overlay.selection, Some(Rect::new(160, 120, 60, 50)));
        assert!(pointer_frame(&mut overlay, pointer_release(end), 2.06).is_none());
        assert_eq!(overlay.selection, Some(Rect::new(160, 120, 60, 50)));
    }

    #[test]
    fn number_keys_select_tools_and_zero_selects_counter() {
        let config = Config::default();
        let mut overlay = overlay(&config);
        let mappings = [
            (Key::Num1, ToolKind::Select),
            (Key::Num2, ToolKind::Rectangle),
            (Key::Num3, ToolKind::Ellipse),
            (Key::Num4, ToolKind::Arrow),
            (Key::Num5, ToolKind::Pen),
            (Key::Num6, ToolKind::Highlighter),
            (Key::Num7, ToolKind::Mosaic),
            (Key::Num8, ToolKind::Blur),
            (Key::Num9, ToolKind::Text),
            (Key::Num0, ToolKind::Counter),
        ];
        for (key, expected) in mappings {
            assert!(key_frame(&mut overlay, key).is_none());
            assert_eq!(
                overlay.settings.tool, expected,
                "{key:?} 应切到 {expected:?}"
            );
            assert_eq!(overlay.toolbar.settings.tool, expected);
        }
    }

    #[test]
    fn enter_returns_the_scroll_action_only_in_scroll_mode() {
        let mut config = Config::default();
        config.ocr.auto_after_capture = false;
        config.save.auto_save = false;

        let mut o = overlay(&config);
        assert!(!o.scroll_mode(), "默认不是滚动模式");
        // 没有选区时按回车不应该产生任何动作
        assert!(o.confirm_default().action == OverlayAction::Copy);
        assert_eq!(o.confirm_default().frame, None, "没有选区就没有图");

        o.set_scroll_mode(OverlayScrollMode::On);
        assert!(o.scroll_mode());
        assert_eq!(o.confirm_default().action, OverlayAction::ScrollCapture);
    }

    #[test]
    fn scroll_mode_outranks_auto_ocr_and_auto_save() {
        let mut config = Config::default();
        config.ocr.auto_after_capture = true;
        config.save.auto_save = true;
        let mut o = overlay(&config);
        assert_eq!(o.confirm_default().action, OverlayAction::Ocr);
        // 显式进入滚动模式必须压过这两个自动行为，否则用户按了 Alt+S 却拿到了别的结果
        o.set_scroll_mode(OverlayScrollMode::On);
        assert_eq!(o.confirm_default().action, OverlayAction::ScrollCapture);
        o.set_scroll_mode(OverlayScrollMode::Off);
        assert_eq!(o.confirm_default().action, OverlayAction::Ocr);
    }

    #[test]
    fn toolbar_confirm_default_matches_enter_in_every_output_mode() {
        let cases = [
            (false, false, false, OverlayAction::Copy),
            (true, false, false, OverlayAction::Save),
            (false, true, false, OverlayAction::Ocr),
            (true, true, false, OverlayAction::Ocr),
            (true, true, true, OverlayAction::ScrollCapture),
        ];
        for (auto_save, auto_ocr, scroll_mode, expected) in cases {
            let config = Config::default();
            let mut o = overlay(&config);
            o.selection = Some(Rect::new(20, 20, 120, 80));
            o.auto_save = auto_save;
            o.auto_ocr = auto_ocr;
            o.set_scroll_mode(if scroll_mode {
                OverlayScrollMode::On
            } else {
                OverlayScrollMode::Off
            });

            assert_eq!(o.confirm_default().action, expected);
            let from_button = o
                .apply_toolbar(ToolbarAction::ConfirmDefault)
                .expect("ConfirmDefault 应走结果通道并关闭遮罩");
            assert_eq!(
                from_button.action, expected,
                "绿色完成必须与 Enter 一致（auto_save={auto_save}, auto_ocr={auto_ocr}, scroll={scroll_mode}）"
            );
            assert!(
                from_button.frame.is_some(),
                "有选区时默认动作应带可直接交付的图片"
            );

            // 更多菜单里的显式“复制”仍是独立的 Copy，不随模式改变。
            let explicit_copy = o
                .apply_toolbar(ToolbarAction::Copy)
                .expect("显式复制应返回结果");
            assert_eq!(explicit_copy.action, OverlayAction::Copy);
        }
    }
}
