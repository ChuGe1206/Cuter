//! 浮动工具条。
//!
//! 工具条紧随选区出现：默认在选区下方，下方放不下就翻到上方，再放不下就压进
//! 选区内部的底部（全屏框选时最常见的情况）。水平方向始终夹在屏幕内。
//!
//! 所有图标都用 `Painter` **矢量绘制**，不依赖任何图标字体：
//!
//! * 避免引入几百 KB 的图标字体，符合「小体积」目标；
//! * 任意 DPI 下都锐利（虽然遮罩固定 1:1，但设置窗口可能不是）；
//! * 图标与按钮命中区在同一个函数里计算，不会出现「看得见点不着」。

use crate::{fill, tr};

use egui::{
    Align2, Area, Color32, CornerRadius, FontId, Frame, Id, Margin, Order, Pos2, Rect, Sense,
    Stroke, StrokeKind, Vec2,
};

use cuter_core::config::ToolKind;

use crate::annotate::{PALETTE, ToolSettings};
use crate::menu_style::{ROW_HEIGHT, TEXT_LEFT, checkbox, divider, hover_fill, keycap};
use crate::theme::{Theme, metrics};

/// 工具条上的一次交互。
#[derive(Clone, Debug, PartialEq)]
pub enum ToolbarAction {
    /// 切换当前绘制工具。
    SetTool(ToolKind),
    /// 设置描边/文字颜色。
    SetColor(Color32),
    /// 设置描边粗细。
    SetWidth(f32),
    /// 开关图形半透明填充。
    SetFill(bool),
    /// 工具样式整包变化（颜色 / 线宽 / 填充 / 马赛克块 / 模糊半径 / 字号）。
    ///
    /// 宿主收到后写回配置，这样"上次调好的样子"下次还在——
    /// 之前只有设置窗口里的改动会持久化，遮罩里的调完就丢。
    SetStyle(Box<ToolSettings>),
    /// 撤销上一次标注或像素效果。
    Undo,
    /// 重做上一次撤销。
    Redo,
    /// 清空标注并恢复底图。
    Clear,
    /// 复制当前选区图片到剪贴板。
    Copy,
    /// 绿色的“完成”按钮：跟随 Enter 的当前默认动作（复制 / 保存 / OCR / 滚动截屏）。
    ConfirmDefault,
    /// 保存当前图片。
    Save,
    /// 弹出另存为对话框保存。
    SaveAs,
    /// 把当前结果贴到屏幕上。
    Pin,
    /// 识别当前选区文字。
    Ocr,
    /// 用当前选区开始滚动截屏（拼长图）。
    Scroll,
    /// 打开设置窗口。
    OpenSettings,
    /// 关闭遮罩（放弃本次截图）。
    Close,
    /// 切换放大镜/取色显示。
    ToggleMagnifier,
    /// 贴图初始不透明度。
    SetOpacity(f32),
    /// 重新截图（放弃当前冻结帧，重新捕获）。
    Recapture,
    /// 开关窗口边缘吸附。
    ToggleSnap,
}

/// 测试用来核对真实渲染出来的按钮/弹窗矩形（生产构建不保留）。
#[cfg(test)]
#[derive(Clone, Debug, Default)]
pub(crate) struct ToolbarLayoutSnapshot {
    pub(crate) area: Option<Rect>,
    pub(crate) popup: Option<Rect>,
    pub(crate) done: Option<Rect>,
    pub(crate) color: Option<Rect>,
    pub(crate) width: Option<Rect>,
    pub(crate) more: Option<Rect>,
    pub(crate) undo: Option<Rect>,
    pub(crate) redo: Option<Rect>,
    pub(crate) tools: Vec<Rect>,
    pub(crate) narrow: bool,
}

/// 工具条的输入状态与派生信息。
#[derive(Clone, Debug)]
pub struct ToolbarState {
    /// 当前工具与样式设置。
    pub settings: ToolSettings,
    /// 当前是否有可撤销操作。
    pub can_undo: bool,
    /// 当前是否有可重做操作。
    pub can_redo: bool,
    /// 是否已经框出了选区（没选区时只显示「取消」）。
    pub has_selection: bool,
    /// 有内容正在后台处理（例如 OCR），显示为转圈。
    pub busy: Option<String>,
    /// 是否显示放大镜/取色器。
    pub magnifier: bool,
    /// 窗口边缘吸附是否开启（按住 Alt 可临时关闭）。
    pub snap_enabled: bool,
    /// 贴图初始不透明度（0.0–1.0）。
    pub opacity: f32,
    /// 一次性提示（例如「已复制」），由调用方在若干帧后清除。
    pub status: Option<String>,
    /// 颜色选择弹层是否打开。
    pub show_color_popup: bool,
    /// 线宽选择弹层是否打开。
    pub show_width_popup: bool,
    /// 样式是否被改过（弹窗里拖了滑块/点了预设）：用来在弹窗关闭时整包上报一次。
    pub settings_changed: bool,
    /// More（更多）弹层是否打开。
    pub show_more_popup: bool,
    /// 上一帧实际弹出的类型编号与实测外框尺寸；下一帧据此重新夹取位置。
    pub(crate) popup_kind: u8,
    pub(crate) popup_measured_size: Vec2,
    #[cfg(test)]
    pub(crate) last_layout: ToolbarLayoutSnapshot,
}

impl Default for ToolbarState {
    fn default() -> Self {
        Self {
            settings: ToolSettings::default(),
            can_undo: false,
            can_redo: false,
            has_selection: true,
            busy: None,
            magnifier: true,
            snap_enabled: true,
            opacity: 0.95,
            status: None,
            show_color_popup: false,
            show_width_popup: false,
            settings_changed: false,
            show_more_popup: false,
            popup_kind: 0,
            popup_measured_size: Vec2::ZERO,
            #[cfg(test)]
            last_layout: ToolbarLayoutSnapshot::default(),
        }
    }
}

impl ToolbarState {
    /// 任何弹窗是否打开。
    #[must_use]
    pub fn any_popup_open(&self) -> bool {
        self.show_color_popup || self.show_width_popup || self.show_more_popup
    }

    /// 关闭所有浮动弹层。
    pub fn close_popups(&mut self) {
        self.show_color_popup = false;
        self.show_width_popup = false;
        self.show_more_popup = false;
    }
}

/// 工具条按钮的图标。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Icon {
    Cursor,
    Rectangle,
    Ellipse,
    Arrow,
    Pen,
    Highlighter,
    Mosaic,
    Blur,
    Text,
    Counter,
    Undo,
    Redo,
    Save,
    Copy,
    Pin,
    Scan,
    Scroll,
    Gear,
    Close,
    Trash,
    Magnifier,
    Done,
    Monitor,
    Eye,
    Layers,
    History,
    Folder,
}

impl Icon {
    fn for_tool(tool: ToolKind) -> Option<Self> {
        Some(match tool {
            ToolKind::Select => Self::Cursor,
            ToolKind::Rectangle => Self::Rectangle,
            ToolKind::Ellipse => Self::Ellipse,
            ToolKind::Arrow => Self::Arrow,
            ToolKind::Pen => Self::Pen,
            ToolKind::Highlighter => Self::Highlighter,
            ToolKind::Mosaic => Self::Mosaic,
            ToolKind::Blur => Self::Blur,
            ToolKind::Text => Self::Text,
            ToolKind::Counter => Self::Counter,
            ToolKind::Laser => return None,
        })
    }
}

/// 分隔符宽度（含左右留白）。
const SEPARATOR: f32 = 9.0;
/// Frame 的 1px 描边会各占外框 1px（实测 Area 外框 = 内容 + 内边距 + 2）。
const TOOLBAR_BORDER: f32 = 2.0;

/// 工具条上「工具」组的按钮数量。
const TOOL_BUTTONS: usize = ToolKind::ALL.len();
/// 颜色 + 线宽 + 更多（设计稿：线宽·颜色·更多）。
const STYLE_BUTTONS: usize = 3;
/// 撤销 + 重做。
const HISTORY_BUTTONS: usize = 2;
/// 完成——全条唯一的实心按钮（保存 / 复制 / 贴图 / OCR / 滚动截屏都收进了「更多」）。
const ACTION_BUTTONS: usize = 1;
/// 工具条总按钮数。
const TOTAL_BUTTONS: usize = TOOL_BUTTONS + STYLE_BUTTONS + HISTORY_BUTTONS + ACTION_BUTTONS;
/// 分组分隔符数量（组 1|2|3 之后各一个）。
const SEPARATORS: usize = 3;

/// 工具条尺寸（用于定位；实际渲染会自然贴合）。
#[must_use]
pub fn desired_size() -> Vec2 {
    let width = metrics::BUTTON * TOTAL_BUTTONS as f32
        + SEPARATOR * SEPARATORS as f32
        + metrics::PADDING * 2.0;
    let height = metrics::BUTTON + metrics::PADDING * 2.0;
    Vec2::new(width, height)
}

/// 窄屏（宽度放不下单行）时的两行布局尺寸：工具铺一行，样式/历史/完成铺第二行。
fn narrow_desired_size() -> Vec2 {
    let width = metrics::BUTTON * TOOL_BUTTONS as f32 + metrics::PADDING * 2.0;
    let height = metrics::BUTTON * 2.0 + metrics::PADDING * 2.0;
    Vec2::new(width, height) + Vec2::splat(TOOLBAR_BORDER)
}

/// 是否启用两行窄屏模式。
#[must_use]
pub fn is_narrow_layout(screen: Rect) -> bool {
    screen.width() < desired_size().x + TOOLBAR_BORDER
}

/// 给定屏幕范围下的实际工具条外框尺寸。常规屏仍是单行 `desired_size()`；
/// 放不下单行时改用两行，确保完成/更多/撤销的命中矩形都在屏内。
#[must_use]
pub fn desired_size_for(screen: Rect) -> Vec2 {
    if is_narrow_layout(screen) {
        narrow_desired_size()
    } else {
        desired_size() + Vec2::splat(TOOLBAR_BORDER)
    }
}

/// 根据选区与屏幕范围计算工具条左上角。
#[must_use]
pub fn position(anchor: Rect, size: Vec2, screen: Rect) -> Pos2 {
    let gap = metrics::GAP;

    // 垂直：优先下方 → 上方 → 压进选区内部底部
    let mut y = anchor.bottom() + gap;
    if y + size.y > screen.bottom() {
        let above = anchor.top() - gap - size.y;
        if above >= screen.top() {
            y = above;
        } else if anchor.height() > size.y + gap * 2.0 {
            y = anchor.bottom() - gap - size.y;
        } else {
            y = screen.bottom() - size.y;
        }
    }
    y = y.clamp(screen.top(), (screen.bottom() - size.y).max(screen.top()));

    // 水平：以选区中心为准，夹在屏幕内
    let mut x = anchor.center().x - size.x / 2.0;
    x = x.clamp(screen.left(), (screen.right() - size.x).max(screen.left()));

    Pos2::new(x.round(), y.round())
}

/// 渲染工具条。返回本帧发生的交互（每帧最多一个）。
pub fn show(
    ctx: &egui::Context,
    state: &mut ToolbarState,
    theme: &Theme,
    anchor: Rect,
    screen: Rect,
) -> Option<ToolbarAction> {
    let narrow = is_narrow_layout(screen);
    let size = desired_size_for(screen);
    let origin = position(anchor, size, screen);

    let mut action: Option<ToolbarAction> = None;
    // 记录颜色/线宽/更多按钮的位置，供弹窗与「点击外部关闭」使用
    let mut color_btn: Option<Rect> = None;
    let mut width_btn: Option<Rect> = None;
    let mut more_btn: Option<Rect> = None;
    #[cfg(test)]
    let mut snapshot = ToolbarLayoutSnapshot {
        narrow,
        ..ToolbarLayoutSnapshot::default()
    };

    let _area_result = Area::new(Id::new("cuter-toolbar"))
        .order(Order::Foreground)
        .fixed_pos(origin)
        .show(ctx, |ui| {
            Frame::new()
                .fill(theme.surface.gamma_multiply(0.82))
                .stroke(Stroke::new(1.0, theme.outline))
                .corner_radius(CornerRadius::same(metrics::CORNER))
                .inner_margin(Margin::same(metrics::PADDING as i8))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    if narrow {
                        // 窄屏：第一行全部标注工具（10×34=340）；第二行样式/历史/完成。
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::ZERO;
                            let _tools = draw_tool_buttons(ui, theme, state, &mut action);
                            #[cfg(test)]
                            {
                                snapshot.tools = _tools;
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::ZERO;
                            let style = draw_style_buttons(ui, theme, state);
                            color_btn = style[0];
                            width_btn = style[1];
                            more_btn = style[2];
                            separator(ui, theme);
                            let _history = draw_history_buttons(ui, theme, state, &mut action);
                            #[cfg(test)]
                            {
                                snapshot.undo = _history[0];
                                snapshot.redo = _history[1];
                            }
                            separator(ui, theme);
                            let _done = draw_done_button(ui, theme, state, &mut action);
                            #[cfg(test)]
                            {
                                snapshot.done = _done;
                            }
                        });
                    } else {
                        // 常规屏：保持设计稿的单行：工具 | 样式 | 历史 | 完成。
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::ZERO;
                            let _tools = draw_tool_buttons(ui, theme, state, &mut action);
                            #[cfg(test)]
                            {
                                snapshot.tools = _tools;
                            }
                            separator(ui, theme);
                            let style = draw_style_buttons(ui, theme, state);
                            color_btn = style[0];
                            width_btn = style[1];
                            more_btn = style[2];
                            separator(ui, theme);
                            let _history = draw_history_buttons(ui, theme, state, &mut action);
                            #[cfg(test)]
                            {
                                snapshot.undo = _history[0];
                                snapshot.redo = _history[1];
                            }
                            separator(ui, theme);
                            let _done = draw_done_button(ui, theme, state, &mut action);
                            #[cfg(test)]
                            {
                                snapshot.done = _done;
                            }
                            if state.busy.is_some()
                                && let Some(label) = &state.busy
                            {
                                ui.add_space(6.0);
                                ui.label(
                                    egui::RichText::new(label)
                                        .color(theme.on_surface_dim)
                                        .size(13.0),
                                );
                            }
                        });
                    }
                });
        });
    #[cfg(test)]
    {
        snapshot.area = Some(_area_result.response.rect);
        state.last_layout = snapshot;
    }
    #[cfg(not(test))]
    let _ = &_area_result;

    // ---- 弹窗 ----
    let mut popup_rect: Option<Rect> = None;
    if state.show_color_popup
        && let Some(rect) = color_btn
    {
        let (picked, area) = color_popup(ctx, state, theme, rect, screen);
        popup_rect = Some(area);
        #[cfg(test)]
        {
            state.last_layout.color = color_btn;
            state.last_layout.width = width_btn;
            state.last_layout.more = more_btn;
            state.last_layout.popup = Some(area);
        }
        if let Some(color) = picked {
            action = Some(ToolbarAction::SetColor(color));
        }
    }
    if state.show_width_popup
        && let Some(rect) = width_btn
    {
        let (picked, area) = tool_options_popup(ctx, state, theme, rect, screen);
        popup_rect = Some(area);
        #[cfg(test)]
        {
            state.last_layout.color = color_btn;
            state.last_layout.width = width_btn;
            state.last_layout.more = more_btn;
            state.last_layout.popup = Some(area);
        }
        if let Some(a) = picked {
            action = Some(a);
        }
    }
    if state.show_more_popup
        && let Some(rect) = more_btn
    {
        let (picked, area) = more_popup(ctx, state, theme, rect, screen);
        popup_rect = Some(area);
        #[cfg(test)]
        {
            state.last_layout.color = color_btn;
            state.last_layout.width = width_btn;
            state.last_layout.more = more_btn;
            state.last_layout.popup = Some(area);
        }
        if let Some(a) = picked {
            action = Some(a);
        }
    }
    #[cfg(test)]
    {
        state.last_layout.color = color_btn;
        state.last_layout.width = width_btn;
        state.last_layout.more = more_btn;
    }

    // 点击弹窗与按钮之外的位置关闭弹窗。完整取色器是 egui 自己开的**内层 Popup**
    // （另一个 Foreground Area，通常比外层取色弹窗更大）；只看外层 rect 会把点色盘/
    // 滑块误判为 outside。因此指针位于任一 Foreground 弹层上也属于工具条内部。
    if state.any_popup_open() && ctx.input(|i| i.pointer.any_click()) {
        let pointer = ctx.input(|i| i.pointer.interact_pos());
        let on_foreground_layer = pointer
            .and_then(|p| ctx.layer_id_at(p))
            .is_some_and(|layer| layer.order == Order::Foreground);
        let inside = popup_click_belongs_to_toolbar(
            pointer,
            &[color_btn, width_btn, more_btn],
            popup_rect,
            on_foreground_layer,
        );
        if !inside {
            state.close_popups();
        }
    }

    // 状态提示条（画在工具条上方，不参与宽度计算）
    if let Some(status) = state.status.clone() {
        status_label(ctx, theme, origin, &status);
    }

    action
}

/// 组 1：全部标注工具按钮，返回各自最终命中矩形。
fn draw_tool_buttons(
    ui: &mut egui::Ui,
    theme: &Theme,
    state: &ToolbarState,
    action: &mut Option<ToolbarAction>,
) -> Vec<Rect> {
    let mut rects = Vec::with_capacity(ToolKind::ALL.len());
    for (index, tool) in ToolKind::ALL.iter().copied().enumerate() {
        let Some(icon) = Icon::for_tool(tool) else {
            continue;
        };
        let active = state.settings.tool == tool;
        // 数字键提示写进 tooltip，不占界面（设计稿要求）
        // 第 10 个工具（序号）用 0 键，其余对应用 1..9。
        let key_hint = if index == ToolKind::ALL.len() - 1 {
            0
        } else {
            index + 1
        };
        let tip = format!(
            "{} ({} {})",
            crate::i18n::tr(tool.label()),
            tr!("数字键"),
            key_hint
        );
        let response = icon_button(ui, theme, icon, active, true, &tip);
        rects.push(response.rect);
        if response.clicked() {
            *action = Some(ToolbarAction::SetTool(tool));
        }
    }
    rects
}

/// 组 2：颜色 / 线宽 / 更多；开关状态直接写回 `state`。
fn draw_style_buttons(
    ui: &mut egui::Ui,
    theme: &Theme,
    state: &mut ToolbarState,
) -> [Option<Rect>; 3] {
    let response = color_button(ui, theme, &state.settings);
    let color = Some(response.rect);
    if response.clicked() {
        let open = !state.show_color_popup;
        state.close_popups();
        state.show_color_popup = open;
    }

    let response = width_button(ui, theme, &state.settings);
    let width = Some(response.rect);
    if response.clicked() {
        let open = !state.show_width_popup;
        state.close_popups();
        state.show_width_popup = open;
    }

    let response = icon_button(ui, theme, Icon::Gear, false, true, tr!("更多"));
    let more = Some(response.rect);
    if response.clicked() {
        let open = !state.show_more_popup;
        state.close_popups();
        state.show_more_popup = open;
    }
    [color, width, more]
}

/// 组 3：撤销 / 重做。
fn draw_history_buttons(
    ui: &mut egui::Ui,
    theme: &Theme,
    state: &ToolbarState,
    action: &mut Option<ToolbarAction>,
) -> [Option<Rect>; 2] {
    let response = icon_button(
        ui,
        theme,
        Icon::Undo,
        false,
        state.can_undo,
        tr!("撤销 (Ctrl+Z)"),
    );
    let undo = Some(response.rect);
    if response.clicked() {
        *action = Some(ToolbarAction::Undo);
    }
    let response = icon_button(
        ui,
        theme,
        Icon::Redo,
        false,
        state.can_redo,
        tr!("重做 (Ctrl+Y)"),
    );
    let redo = Some(response.rect);
    if response.clicked() {
        *action = Some(ToolbarAction::Redo);
    }
    [undo, redo]
}

/// 组 4：唯一实心按钮“完成”，语义跟随 Enter 的默认动作。
fn draw_done_button(
    ui: &mut egui::Ui,
    theme: &Theme,
    state: &ToolbarState,
    action: &mut Option<ToolbarAction>,
) -> Option<Rect> {
    let busy = state.busy.is_some();
    let response = done_button(ui, theme, !busy, tr!("完成 (Enter)"));
    if response.clicked() {
        *action = Some(ToolbarAction::ConfirmDefault);
    }
    Some(response.rect)
}

// ---------------------------------------------------------------------------
// 控件
// ---------------------------------------------------------------------------

fn icon_button(
    ui: &mut egui::Ui,
    theme: &Theme,
    icon: Icon,
    active: bool,
    enabled: bool,
    tooltip: &str,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(metrics::BUTTON), Sense::click());
    let hovered = enabled && response.hovered();

    let background = if active {
        theme.accent_subtle
    } else if hovered {
        theme.surface_hover
    } else {
        Color32::TRANSPARENT
    };
    if background != Color32::TRANSPARENT {
        ui.painter().rect_filled(
            rect.shrink(1.0),
            CornerRadius::same(metrics::CORNER_BUTTON),
            background,
        );
    }

    let color = if !enabled {
        theme.on_surface_dim
    } else if active {
        theme.accent
    } else {
        theme.on_surface
    };
    draw_icon(ui.painter(), rect.shrink(8.0), icon, color);

    if tooltip.is_empty() {
        response
    } else {
        response.on_hover_text(tooltip)
    }
}

/// 工具条上唯一的实心按钮：完成（执行 Enter 对应的默认动作并退出）。
fn done_button(ui: &mut egui::Ui, theme: &Theme, enabled: bool, tooltip: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(metrics::BUTTON), Sense::click());
    let hovered = enabled && response.hovered();

    let fill = if !enabled {
        theme.surface_active
    } else if hovered {
        theme.accent_hover
    } else {
        theme.accent
    };
    ui.painter().rect_filled(
        rect.shrink(1.0),
        CornerRadius::same(metrics::CORNER_BUTTON),
        fill,
    );
    draw_icon(ui.painter(), rect.shrink(8.0), Icon::Done, Color32::WHITE);

    if tooltip.is_empty() {
        response
    } else {
        response.on_hover_text(tooltip)
    }
}

fn color_button(ui: &mut egui::Ui, theme: &Theme, settings: &ToolSettings) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(metrics::BUTTON), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect.shrink(1.0), CornerRadius::same(6), theme.surface_hover);
    }
    let swatch = rect.shrink(8.0);
    ui.painter()
        .rect_filled(swatch, CornerRadius::same(4), settings.color);
    ui.painter().rect_stroke(
        swatch,
        CornerRadius::same(4),
        Stroke::new(1.0, theme.outline),
        StrokeKind::Inside,
    );
    response.on_hover_text(tr!("颜色"))
}

fn width_button(ui: &mut egui::Ui, theme: &Theme, settings: &ToolSettings) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(metrics::BUTTON), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect.shrink(1.0), CornerRadius::same(6), theme.surface_hover);
    }
    // 一条粗细等于当前线宽的横线，直观表达「现在多粗」
    let thickness = settings.stroke_width.clamp(1.0, 12.0);
    let center = rect.center();
    ui.painter().rect_filled(
        Rect::from_center_size(center, Vec2::new(rect.width() - 16.0, thickness)),
        CornerRadius::same(2),
        theme.on_surface,
    );
    response.on_hover_text(fill!(
        tr!("线宽 {} px"),
        format!("{:.0}", settings.stroke_width)
    ))
}

fn separator(ui: &mut egui::Ui, theme: &Theme) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(SEPARATOR, metrics::BUTTON), Sense::hover());
    let x = rect.center().x;
    ui.painter().vline(
        x,
        egui::Rangef::new(rect.top() + 7.0, rect.bottom() - 7.0),
        Stroke::new(1.0, theme.outline),
    );
}

fn popup_frame(theme: &Theme) -> Frame {
    Frame::new()
        .fill(theme.surface)
        .stroke(Stroke::new(1.0, theme.outline))
        .corner_radius(CornerRadius::same(metrics::CORNER))
        .inner_margin(Margin::same(8))
}

const POPUP_SCREEN_MARGIN: f32 = 4.0;
/// 弹窗 Frame 的外框占用：内边距 8×2 + 描边 1×2。
///
/// `Area` 实测到的是外框，下一帧又把它当总宽喂给 `ui.set_width`；若这里少减描边，
/// 每帧都会多出 2px 并反馈给下一次测量，最后撑满屏幕（用户 0.1.73 截图反馈）。
const POPUP_FRAME_CHROME: f32 = 18.0;
const POPUP_KIND_COLOR: u8 = 1;
const POPUP_KIND_WIDTH: u8 = 2;
const POPUP_KIND_MORE: u8 = 3;

/// 弹窗定位用的外框尺寸：首帧用设计估计值（不够再由下一帧实测修正），
/// 之后用上一次真实外框尺寸，并始终不超过屏幕可用范围。
fn target_popup_size(state: &ToolbarState, kind: u8, estimate: Vec2, screen: Rect) -> Vec2 {
    let measured = if state.popup_kind == kind
        && state.popup_measured_size.x > 0.0
        && state.popup_measured_size.y > 0.0
    {
        state.popup_measured_size
    } else {
        estimate
    };
    let max_w = (screen.width() - POPUP_SCREEN_MARGIN * 2.0).max(1.0);
    let max_h = (screen.height() - POPUP_SCREEN_MARGIN * 2.0).max(1.0);
    Vec2::new(measured.x.min(max_w), measured.y.min(max_h))
}

fn remember_popup_size(state: &mut ToolbarState, kind: u8, actual: Rect) {
    state.popup_kind = kind;
    state.popup_measured_size = actual.size();
}

/// 按给定的外框尺寸计算弹窗左上角：优先上方，其次下方，最后**按四边**夹进屏幕。
/// 旧版只夹水平且 below 不夹底边，矮屏时 400 高的“更多”弹窗大半在屏外。
fn popup_pos(button: Rect, size: Vec2, screen: Rect) -> Pos2 {
    let min_x = screen.left() + POPUP_SCREEN_MARGIN;
    let max_x = (screen.right() - POPUP_SCREEN_MARGIN - size.x).max(min_x);
    let min_y = screen.top() + POPUP_SCREEN_MARGIN;
    let max_y = (screen.bottom() - POPUP_SCREEN_MARGIN - size.y).max(min_y);

    let above = button.top() - 4.0 - size.y;
    let below = button.bottom() + 4.0;
    let mut y = if above >= min_y { above } else { below };
    // 下方也放不下时回到最靠上的合法位置；夹取由下面统一完成。
    if y > max_y && above >= min_y {
        y = above;
    }
    y = y.clamp(min_y, max_y);
    let x = button.left().clamp(min_x, max_x);
    Pos2::new(x.round(), y.round())
}

/// 点击是否属于工具条（或其弹层），而不是画布。
///
/// 除了外层弹窗与三个开关按钮的矩形，还必须接受 `on_foreground_layer`：
/// 完整取色器是 egui 自开的内层 Popup，不在外层 `popup_rect` 里；它位于另一个
/// Foreground 层上，点色盘/色相滑块时只有这个判据能阻止外层被误关。
fn popup_click_belongs_to_toolbar(
    pointer: Option<Pos2>,
    toggle_buttons: &[Option<Rect>],
    popup_rect: Option<Rect>,
    on_foreground_layer: bool,
) -> bool {
    let Some(pointer) = pointer else {
        return false;
    };
    toggle_buttons
        .iter()
        .flatten()
        .any(|rect| rect.expand(2.0).contains(pointer))
        || popup_rect.is_some_and(|rect| rect.contains(pointer))
        || on_foreground_layer
}

/// 取色弹窗。返回 `(选中的颜色, 弹窗实际矩形)`。
fn color_popup(
    ctx: &egui::Context,
    state: &mut ToolbarState,
    theme: &Theme,
    button: Rect,
    screen: Rect,
) -> (Option<Color32>, Rect) {
    // 估计值留出余量（调色板 8×24 + 间距）。实际尺寸在 show 后记住，下一帧按实测定位。
    let nominal = Vec2::new(244.0, 160.0);
    let size = target_popup_size(state, POPUP_KIND_COLOR, nominal, screen);
    let mut picked = None;
    let area = Area::new(Id::new("cuter-toolbar-popup"))
        .order(Order::Foreground)
        .fixed_pos(popup_pos(button, size, screen))
        .show(ctx, |ui| {
            popup_frame(theme).show(ui, |ui| {
                ui.set_width((size.x - POPUP_FRAME_CHROME).max(0.0));
                let swatch = Vec2::splat(24.0);
                for row in 0..2 {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                        for col in 0..8 {
                            let color = PALETTE[row * 8 + col];
                            let (rect, response) = ui.allocate_exact_size(swatch, Sense::click());
                            let selected = state.settings.color == color;
                            ui.painter().rect_filled(rect, CornerRadius::same(4), color);
                            ui.painter().rect_stroke(
                                rect,
                                CornerRadius::same(4),
                                Stroke::new(
                                    if selected { 2.0 } else { 1.0 },
                                    if selected {
                                        theme.accent
                                    } else {
                                        theme.outline
                                    },
                                ),
                                StrokeKind::Inside,
                            );
                            if response.clicked() {
                                picked = Some(color);
                            }
                        }
                    });
                }
                ui.add_space(6.0);
                // 完整取色器：任意 sRGB 颜色
                ui.horizontal(|ui| {
                    let mut rgba = state.settings.color.to_array();
                    if ui.color_edit_button_srgba_unmultiplied(&mut rgba).changed() {
                        picked = Some(Color32::from_rgba_unmultiplied(
                            rgba[0], rgba[1], rgba[2], 255,
                        ));
                    }
                    ui.label(
                        egui::RichText::new(hex_string(state.settings.color))
                            .color(theme.on_surface_dim)
                            .monospace()
                            .size(12.0),
                    );
                });
            });
        });
    let actual = area.response.rect;
    remember_popup_size(state, POPUP_KIND_COLOR, actual);
    (picked, actual)
}

/// 当前工具的选项弹窗（线宽 / 填充 / 马赛克块 …）。
///
/// ## 为什么是"当前工具的选项"，而不是一个固定的"线宽"面板
///
/// 原来这里是个两行小面板：第一行线宽滑块，第二行「填充图形 + 马赛克块大小」——
/// 三个互不相干的东西挤在一个叫「线宽」的弹窗里，用户反馈"很不友好、不像现代程序"
/// （见 HANDOFF 第 20 节）。现在按**当前工具**决定内容：
///
/// * 画线类的工具（矩形/椭圆/箭头/画笔/荧光/序号）→ 线宽预设 + 滑块 + **实时预览**；
///   矩形/椭圆再多一个「填充图形」；
/// * 马赛克 → 块大小 + 一块**效果预览**（直接看到块多大）；
/// * 模糊 → 半径 + 预览；
/// * 文字 → 字号；
/// * 选择工具 → 提示"先在图上拖出选区"。
///
/// 顺带把「改了就丢」修掉：这些改动现在会作为 [`ToolbarAction::SetStyle`] 上报，
/// 由宿主写回配置——下次打开遮罩还是这套颜色/线宽/块大小。
fn tool_options_popup(
    ctx: &egui::Context,
    state: &mut ToolbarState,
    theme: &Theme,
    button: Rect,
    screen: Rect,
) -> (Option<ToolbarAction>, Rect) {
    let tool = state.settings.tool;
    let estimate = tool_options_size(tool);
    let size = target_popup_size(state, POPUP_KIND_WIDTH, estimate, screen);
    let mut action = None;
    // 改过的样式在弹窗结束时整包上报一次（避免每拖一下写一次配置）
    let before = state.settings.clone();

    let area = Area::new(Id::new("cuter-toolbar-popup"))
        .order(Order::Foreground)
        .fixed_pos(popup_pos(button, size, screen))
        .show(ctx, |ui| {
            popup_frame(theme).show(ui, |ui| {
                ui.set_width((size.x - POPUP_FRAME_CHROME).max(0.0));
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(crate::i18n::tr(tool.label()))
                            .color(theme.on_surface)
                            .size(13.0),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(tool_options_value_text(&state.settings))
                                .color(theme.on_surface_dim)
                                .size(11.0),
                        );
                    });
                });
                ui.add_space(4.0);

                match tool {
                    ToolKind::Mosaic => {
                        ui.add(
                            egui::Slider::new(&mut state.settings.mosaic_block, 2..=64)
                                .fixed_decimals(0)
                                .suffix(" px"),
                        );
                        mosaic_preview(ui, theme, state.settings.mosaic_block);
                    }
                    ToolKind::Blur => {
                        ui.add(
                            egui::Slider::new(&mut state.settings.blur_radius, 1..=40)
                                .fixed_decimals(0)
                                .suffix(" px"),
                        );
                        blur_preview(ui, theme, state.settings.blur_radius);
                    }
                    ToolKind::Text => {
                        ui.add(
                            egui::Slider::new(&mut state.settings.font_size, 8.0..=96.0)
                                .fixed_decimals(0)
                                .suffix(" px"),
                        );
                    }
                    ToolKind::Select => {
                        ui.label(
                            egui::RichText::new(tr!("在图上拖出一块选区，之后这里就是标注工具了"))
                                .color(theme.on_surface_dim)
                                .size(11.0),
                        );
                    }
                    _ => {
                        // 线宽：预设圆点 + 滑块 + 预览
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::splat(6.0);
                            for preset in WIDTH_PRESETS {
                                let (rect, response) =
                                    ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                                let selected = (state.settings.stroke_width - preset).abs() < 0.5;
                                let center = rect.center();
                                let radius = (preset * 0.5 + 2.0).clamp(2.0, 8.0);
                                ui.painter().circle_filled(
                                    center,
                                    radius,
                                    if selected {
                                        theme.accent
                                    } else {
                                        theme.on_surface_dim
                                    },
                                );
                                if selected {
                                    ui.painter().circle_stroke(
                                        center,
                                        radius + 3.0,
                                        Stroke::new(1.5, theme.accent),
                                    );
                                }
                                if response.clicked() {
                                    state.settings.stroke_width = preset;
                                }
                                response.on_hover_text(format!("{} px", preset as u32));
                            }
                            ui.add(
                                egui::Slider::new(&mut state.settings.stroke_width, 1.0..=32.0)
                                    .fixed_decimals(0)
                                    .suffix(" px"),
                            );
                        });
                        ui.add_space(2.0);
                        width_preview(ui, theme, &state.settings);
                        if matches!(tool, ToolKind::Rectangle | ToolKind::Ellipse) {
                            ui.add_space(2.0);
                            ui.checkbox(&mut state.settings.fill_shapes, tr!("填充图形"));
                        }
                    }
                }
            });
        });

    if state.settings != before {
        state.settings_changed = true;
    }
    if state.settings_changed {
        action = Some(ToolbarAction::SetStyle(Box::new(state.settings.clone())));
        state.settings_changed = false;
    }
    let actual = area.response.rect;
    remember_popup_size(state, POPUP_KIND_WIDTH, actual);
    (action, actual)
}

/// 线宽预设（点一下就用，不用拖滑块试）。
const WIDTH_PRESETS: [f32; 4] = [1.0, 2.0, 3.0, 5.0];

fn tool_options_size(tool: ToolKind) -> Vec2 {
    match tool {
        ToolKind::Mosaic | ToolKind::Blur | ToolKind::Text => Vec2::new(248.0, 78.0),
        ToolKind::Select => Vec2::new(248.0, 66.0),
        ToolKind::Rectangle | ToolKind::Ellipse => Vec2::new(292.0, 130.0),
        _ => Vec2::new(292.0, 104.0),
    }
}

fn tool_options_value_text(settings: &ToolSettings) -> String {
    match settings.tool {
        ToolKind::Mosaic => format!("{} px", settings.mosaic_block),
        ToolKind::Blur => format!("{} px", settings.blur_radius),
        ToolKind::Text => format!("{} px", settings.font_size as u32),
        ToolKind::Select => String::new(),
        _ => format!("{} px", settings.stroke_width as u32),
    }
}

/// 用当前颜色与线宽画一条预览线——"3 px 到底多粗"不该靠想象。
fn width_preview(ui: &mut egui::Ui, theme: &Theme, settings: &ToolSettings) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 18.0), Sense::hover());
    let y = rect.center().y;
    ui.painter().line_segment(
        [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
        Stroke::new(settings.stroke_width.max(1.0), settings.color),
    );
    if settings.fill_shapes && matches!(settings.tool, ToolKind::Rectangle | ToolKind::Ellipse) {
        ui.painter().rect_filled(
            rect.shrink2(Vec2::new(0.0, 6.0)),
            CornerRadius::same(2),
            Color32::from_rgba_unmultiplied(
                settings.color.r(),
                settings.color.g(),
                settings.color.b(),
                64,
            ),
        );
    }
    let _ = theme;
}

/// 马赛克效果预览：画一块按块大小分格的色块。
fn mosaic_preview(ui: &mut egui::Ui, theme: &Theme, block: u32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::hover());
    let cells = (rect.width() / (block.max(2) as f32)).clamp(4.0, 40.0) as u32;
    let cell = rect.width() / cells as f32;
    let shades = [
        theme.on_surface_dim,
        theme.outline,
        theme.surface_hover,
        theme.on_surface,
    ];
    for i in 0..cells {
        for j in 0..2 {
            let r = Rect::from_min_size(
                Pos2::new(rect.left() + i as f32 * cell, rect.top() + j as f32 * cell),
                Vec2::new(cell - 1.0, cell - 1.0),
            );
            let shade = shades[((i + j * 3) % shades.len() as u32) as usize];
            ui.painter()
                .rect_filled(r, CornerRadius::ZERO, shade.gamma_multiply(0.55));
        }
    }
}

/// 模糊预览：一条由粗到细的渐变带，接近模糊半径的观感。
fn blur_preview(ui: &mut egui::Ui, theme: &Theme, radius: u32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::hover());
    let steps = 12;
    for i in 0..steps {
        let t = i as f32 / (steps - 1) as f32;
        let x = rect.left() + t * rect.width();
        let alpha = (1.0 - t).powf(1.0 + radius as f32 / 12.0);
        ui.painter().rect_filled(
            Rect::from_min_size(
                Pos2::new(x, rect.top()),
                Vec2::new(rect.width() / steps as f32 + 1.0, rect.height()),
            ),
            CornerRadius::ZERO,
            theme.on_surface_dim.gamma_multiply(alpha * 0.7),
        );
    }
}

/// 「更多」弹窗。返回 `(动作, 弹窗矩形)`。
fn more_popup(
    ctx: &egui::Context,
    state: &mut ToolbarState,
    theme: &Theme,
    button: Rect,
    screen: Rect,
) -> (Option<ToolbarAction>, Rect) {
    let estimate = Vec2::new(264.0, 560.0);
    let size = target_popup_size(state, POPUP_KIND_MORE, estimate, screen);
    let max_inner_height = (size.y - POPUP_FRAME_CHROME).max(48.0);
    let mut action = None;
    let area = Area::new(Id::new("cuter-toolbar-popup"))
        .order(Order::Foreground)
        .fixed_pos(popup_pos(button, size, screen))
        // `Area` 未指定时首帧高度会取 egui 的 default_area_size (400pt)。新菜单内容
        // 超过 400 时首帧会被截成 400，之后 measured_size 又把 400 锁死。显式把
        // 首帧可用高度设为设计估计，让 ScrollArea 按真实内容收缩/夹取。
        .default_height(size.y)
        .show(ctx, |ui| {
            popup_frame(theme).show(ui, |ui| {
                ui.set_width((size.x - POPUP_FRAME_CHROME).max(0.0));
                // 矮屏时菜单总高可能超过整屏：在弹窗内部滚动，外框始终不超过可用高度。
                egui::ScrollArea::vertical()
                    .max_height(max_inner_height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);

                        // 输出：快捷键单独画成右侧胶囊，不和标签挤在同一段文字里。
                        if menu_row(ui, theme, Icon::Save, tr!("保存"), Some("Ctrl+S")).clicked()
                        {
                            action = Some(ToolbarAction::Save);
                        }
                        // 显式的复制动作与 Enter 解耦：Enter 在自动保存/OCR/滚动模式下不是复制。
                        if menu_row(ui, theme, Icon::Copy, tr!("复制"), Some("Ctrl+C")).clicked()
                        {
                            action = Some(ToolbarAction::Copy);
                        }
                        if menu_row(ui, theme, Icon::Pin, tr!("贴到屏幕上"), Some("Ctrl+T"))
                            .clicked()
                        {
                            action = Some(ToolbarAction::Pin);
                        }
                        if menu_row(ui, theme, Icon::Scan, tr!("识别文字"), Some("Ctrl+O"))
                            .clicked()
                        {
                            action = Some(ToolbarAction::Ocr);
                        }
                        if menu_row(ui, theme, Icon::Scroll, tr!("滚动截屏"), Some("Alt+S"))
                            .clicked()
                        {
                            action = Some(ToolbarAction::Scroll);
                        }

                        divider(ui, theme);
                        if menu_row(ui, theme, Icon::Save, tr!("另存为…"), None).clicked() {
                            action = Some(ToolbarAction::SaveAs);
                        }
                        if menu_row(ui, theme, Icon::Trash, tr!("清空标注"), None).clicked() {
                            action = Some(ToolbarAction::Clear);
                        }
                        if menu_row(ui, theme, Icon::Magnifier, tr!("重新截图"), None).clicked()
                        {
                            action = Some(ToolbarAction::Recapture);
                        }
                        if menu_row(ui, theme, Icon::Scan, tr!("放大镜/取色开关"), None).clicked()
                        {
                            action = Some(ToolbarAction::ToggleMagnifier);
                        }

                        divider(ui, theme);
                        // 吸附开关：标题、说明和独立勾选框各占自己的位置，长文案不再压到对勾。
                        let snap_hint = if state.snap_enabled {
                            tr!("按住 Alt 临时关闭")
                        } else {
                            tr!("已关闭")
                        };
                        if menu_row_with_toggle(
                            ui,
                            theme,
                            Icon::Cursor,
                            tr!("窗口吸附"),
                            snap_hint,
                            state.snap_enabled,
                        )
                        .clicked()
                        {
                            action = Some(ToolbarAction::ToggleSnap);
                        }

                        // 贴图不透明度：高对比自定义滑轨 + 百分比读数；每帧只改动作，不改变窗口宽度。
                        if opacity_control(ui, theme, &mut state.opacity) {
                            action = Some(ToolbarAction::SetOpacity(state.opacity));
                        }

                        divider(ui, theme);
                        if menu_row(ui, theme, Icon::Gear, tr!("设置…"), None).clicked() {
                            action = Some(ToolbarAction::OpenSettings);
                        }
                        if menu_row(ui, theme, Icon::Close, tr!("退出截图"), Some("Esc")).clicked()
                        {
                            action = Some(ToolbarAction::Close);
                        }
                    });
            });
        });
    let actual = area.response.rect;
    remember_popup_size(state, POPUP_KIND_MORE, actual);
    (action, actual)
}

/// 一行“更多”菜单项：图标 + 标签 + 可选的右对齐快捷键胶囊。
fn menu_row(
    ui: &mut egui::Ui,
    theme: &Theme,
    icon: Icon,
    label: &str,
    hint: Option<&str>,
) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_HEIGHT), Sense::click());
    let hovered = response.hovered();
    if hovered {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(8), hover_fill(theme, false));
    }
    let icon_color = if hovered {
        theme.accent
    } else {
        theme.on_surface_dim
    };
    draw_icon(
        ui.painter(),
        Rect::from_center_size(
            Pos2::new(rect.left() + 18.0, rect.center().y),
            Vec2::splat(17.0),
        ),
        icon,
        icon_color,
    );
    let hint_rect = hint.map(|text| {
        keycap(
            ui.painter(),
            theme,
            rect.right() - 8.0,
            rect.center().y,
            text,
        )
    });
    let text_right = hint_rect.map_or(rect.right() - 8.0, |pill| pill.left() - 8.0);
    let clip = Rect::from_min_max(
        Pos2::new(rect.left() + TEXT_LEFT, rect.top()),
        Pos2::new(text_right, rect.bottom()),
    );
    ui.painter().with_clip_rect(clip).text(
        Pos2::new(rect.left() + TEXT_LEFT, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.0),
        theme.on_surface,
    );
    response
}

/// 两行带勾选框的开关项：标题/说明靠左，方形勾选框固定在右侧。
fn menu_row_with_toggle(
    ui: &mut egui::Ui,
    theme: &Theme,
    icon: Icon,
    label: &str,
    hint: &str,
    checked: bool,
) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::click());
    let hovered = response.hovered();
    if hovered {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(8), hover_fill(theme, false));
    }
    draw_icon(
        ui.painter(),
        Rect::from_center_size(
            Pos2::new(rect.left() + 18.0, rect.center().y),
            Vec2::splat(17.0),
        ),
        icon,
        if hovered {
            theme.accent
        } else {
            theme.on_surface_dim
        },
    );
    let box_rect = Rect::from_center_size(
        Pos2::new(rect.right() - 20.0, rect.center().y),
        Vec2::splat(18.0),
    );
    checkbox(ui.painter(), theme, box_rect, checked);
    let clip = Rect::from_min_max(
        Pos2::new(rect.left() + TEXT_LEFT, rect.top()),
        Pos2::new(box_rect.left() - 10.0, rect.bottom()),
    );
    let text = ui.painter().with_clip_rect(clip);
    text.text(
        Pos2::new(rect.left() + TEXT_LEFT, rect.center().y - 7.0),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.0),
        theme.on_surface,
    );
    text.text(
        Pos2::new(rect.left() + TEXT_LEFT, rect.center().y + 9.0),
        Align2::LEFT_CENTER,
        hint,
        FontId::proportional(10.5),
        theme.on_surface_dim,
    );
    response
}

/// 贴图不透明度：自定义高对比轨道 + 百分比读数；整行可点击/拖动。
fn opacity_control(ui: &mut egui::Ui, theme: &Theme, value: &mut f32) -> bool {
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), 48.0),
        Sense::click_and_drag(),
    );
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hovered = response.hovered() || response.dragged();
    if hovered {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(8), hover_fill(theme, false));
    }
    let title_y = rect.top() + 14.0;
    let title = tr!("贴图不透明度");
    ui.painter().text(
        Pos2::new(rect.left() + 10.0, title_y),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(12.5),
        theme.on_surface,
    );
    ui.painter().text(
        Pos2::new(rect.right() - 10.0, title_y),
        Align2::RIGHT_CENTER,
        format!("{:.0}%", (*value * 100.0).round()),
        FontId::monospace(12.0),
        theme.accent,
    );

    let track = Rect::from_min_max(
        Pos2::new(rect.left() + 10.0, rect.top() + 30.0),
        Pos2::new(rect.right() - 10.0, rect.top() + 34.0),
    );
    let mut changed = false;
    if (response.clicked() || response.dragged())
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let next = opacity_from_track(pointer.x, track.left(), track.width());
        if (next - *value).abs() > 0.0005 {
            *value = next;
            changed = true;
        }
    }

    ui.painter()
        .rect_filled(track, CornerRadius::same(2), theme.outline_strong);
    let t = ((*value - 0.1) / 0.9).clamp(0.0, 1.0);
    if t > 0.0 {
        let filled = Rect::from_min_max(
            track.min,
            Pos2::new(track.left() + track.width() * t, track.max.y),
        );
        ui.painter()
            .rect_filled(filled, CornerRadius::same(2), theme.accent);
    }
    let center = Pos2::new(track.left() + track.width() * t, track.center().y);
    let radius = if hovered { 8.0 } else { 7.0 };
    ui.painter().circle_filled(center, radius, theme.accent);
    ui.painter()
        .circle_stroke(center, radius, Stroke::new(2.0, theme.surface));
    changed
}

fn opacity_from_track(pointer_x: f32, track_left: f32, track_width: f32) -> f32 {
    let t = ((pointer_x - track_left) / track_width.max(1.0)).clamp(0.0, 1.0);
    (0.1 + 0.9 * t).clamp(0.1, 1.0)
}

fn status_label(ctx: &egui::Context, theme: &Theme, anchor: Pos2, text: &str) {
    Area::new(Id::new("cuter-toolbar-status"))
        .order(Order::Foreground)
        .fixed_pos(Pos2::new(anchor.x, anchor.y - 30.0))
        .interactable(false)
        .show(ctx, |ui| {
            Frame::new()
                .fill(theme.label_bg)
                .stroke(Stroke::new(1.0, theme.outline))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(text).color(theme.label_fg).size(13.0));
                });
        });
}

#[must_use]
fn hex_string(color: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", color.r(), color.g(), color.b())
}

// ---------------------------------------------------------------------------
// 矢量图标
// ---------------------------------------------------------------------------

/// 把单位坐标（0..1）映射到 `rect` 内。
fn at(rect: Rect, x: f32, y: f32) -> Pos2 {
    Pos2::new(
        rect.min.x + x * rect.width(),
        rect.min.y + y * rect.height(),
    )
}

pub(crate) fn draw_icon(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let stroke = Stroke::new(1.6, color);
    let thin = Stroke::new(1.3, color);

    match icon {
        Icon::Done => {
            // 完成：一条勾，比普通图标粗一点
            let check = Stroke::new(2.2, color);
            painter.line_segment([at(rect, 0.20, 0.54), at(rect, 0.42, 0.76)], check);
            painter.line_segment([at(rect, 0.42, 0.76), at(rect, 0.80, 0.26)], check);
        }
        Icon::Cursor => {
            // 鼠标指针：经典箭头轮廓
            let points: Vec<Pos2> = [
                (0.26, 0.12),
                (0.26, 0.80),
                (0.42, 0.64),
                (0.53, 0.90),
                (0.66, 0.84),
                (0.55, 0.59),
                (0.76, 0.56),
            ]
            .iter()
            .map(|(x, y)| at(rect, *x, *y))
            .collect();
            painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
        }
        Icon::Rectangle => {
            painter.rect_stroke(
                Rect::from_min_max(at(rect, 0.18, 0.22), at(rect, 0.82, 0.78)),
                CornerRadius::same(2),
                stroke,
                StrokeKind::Middle,
            );
        }
        Icon::Ellipse => {
            let center = rect.center();
            painter.add(egui::Shape::ellipse_stroke(
                center,
                Vec2::new(rect.width() * 0.32, rect.height() * 0.28),
                stroke,
            ));
        }
        Icon::Arrow => {
            let from = at(rect, 0.18, 0.82);
            let to = at(rect, 0.82, 0.18);
            painter.line_segment([from, to], stroke);
            painter.line_segment([to, at(rect, 0.82 - 0.26, 0.18 + 0.04)], stroke);
            painter.line_segment([to, at(rect, 0.82 - 0.04, 0.18 + 0.26)], stroke);
        }
        Icon::Pen => {
            // 斜置的铅笔：笔身 + 笔尖
            painter.line_segment([at(rect, 0.22, 0.78), at(rect, 0.70, 0.30)], stroke);
            painter.line_segment([at(rect, 0.30, 0.86), at(rect, 0.78, 0.38)], stroke);
            painter.add(egui::Shape::convex_polygon(
                vec![
                    at(rect, 0.18, 0.90),
                    at(rect, 0.30, 0.86),
                    at(rect, 0.22, 0.78),
                ],
                color,
                Stroke::NONE,
            ));
            painter.line_segment([at(rect, 0.66, 0.22), at(rect, 0.80, 0.36)], stroke);
        }
        Icon::Highlighter => {
            // 荧光笔：粗笔身 + 下方涂抹带
            painter.line_segment(
                [at(rect, 0.28, 0.62), at(rect, 0.66, 0.24)],
                Stroke::new(5.0, color),
            );
            painter.line_segment([at(rect, 0.34, 0.70), at(rect, 0.72, 0.32)], stroke);
            painter.rect_filled(
                Rect::from_min_max(at(rect, 0.16, 0.82), at(rect, 0.84, 0.90)),
                CornerRadius::same(1),
                Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 130),
            );
        }
        Icon::Mosaic => {
            // 3x3 棋盘，暗示像素化
            let cell = rect.width() / 3.0 - 1.0;
            for row in 0..3 {
                for col in 0..3 {
                    if (row + col) % 2 == 0 {
                        continue;
                    }
                    let min = Pos2::new(
                        rect.min.x + col as f32 * (cell + 1.5) + 0.5,
                        rect.min.y + row as f32 * (cell + 1.5) + 0.5,
                    );
                    painter.rect_filled(
                        Rect::from_min_size(min, Vec2::splat(cell)),
                        CornerRadius::ZERO,
                        color,
                    );
                }
            }
            painter.rect_stroke(rect, CornerRadius::same(2), thin, StrokeKind::Inside);
        }
        Icon::Blur => {
            // 水滴
            let center = Pos2::new(rect.center().x, rect.min.y + rect.height() * 0.62);
            painter.add(egui::Shape::convex_polygon(
                vec![
                    at(rect, 0.5, 0.14),
                    at(rect, 0.78, 0.58),
                    at(rect, 0.22, 0.58),
                ],
                color,
                Stroke::NONE,
            ));
            painter.circle_filled(center, rect.width() * 0.28, color);
        }
        Icon::Text => {
            painter.line_segment([at(rect, 0.22, 0.24), at(rect, 0.78, 0.24)], stroke);
            painter.line_segment([at(rect, 0.5, 0.24), at(rect, 0.5, 0.80)], stroke);
            painter.line_segment([at(rect, 0.34, 0.80), at(rect, 0.66, 0.80)], stroke);
        }
        Icon::Counter => {
            painter.add(egui::Shape::ellipse_stroke(
                rect.center(),
                Vec2::new(rect.width() * 0.32, rect.height() * 0.32),
                stroke,
            ));
            // 数字「1」
            painter.line_segment([at(rect, 0.44, 0.38), at(rect, 0.54, 0.30)], thin);
            painter.line_segment([at(rect, 0.54, 0.30), at(rect, 0.54, 0.70)], thin);
        }
        Icon::Undo => {
            painter.add(egui::Shape::line(
                vec![
                    at(rect, 0.24, 0.62),
                    at(rect, 0.34, 0.34),
                    at(rect, 0.62, 0.34),
                    at(rect, 0.72, 0.56),
                ],
                stroke,
            ));
            painter.add(egui::Shape::convex_polygon(
                vec![
                    at(rect, 0.14, 0.52),
                    at(rect, 0.38, 0.52),
                    at(rect, 0.26, 0.74),
                ],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Redo => {
            painter.add(egui::Shape::line(
                vec![
                    at(rect, 0.76, 0.62),
                    at(rect, 0.66, 0.34),
                    at(rect, 0.38, 0.34),
                    at(rect, 0.28, 0.56),
                ],
                stroke,
            ));
            painter.add(egui::Shape::convex_polygon(
                vec![
                    at(rect, 0.86, 0.52),
                    at(rect, 0.62, 0.52),
                    at(rect, 0.74, 0.74),
                ],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Save => {
            // 向下的箭头 + 托盘
            painter.line_segment([at(rect, 0.5, 0.16), at(rect, 0.5, 0.62)], stroke);
            painter.add(egui::Shape::convex_polygon(
                vec![
                    at(rect, 0.30, 0.50),
                    at(rect, 0.70, 0.50),
                    at(rect, 0.5, 0.76),
                ],
                color,
                Stroke::NONE,
            ));
            painter.line_segment([at(rect, 0.20, 0.86), at(rect, 0.80, 0.86)], stroke);
        }
        Icon::Copy => {
            painter.rect_stroke(
                Rect::from_min_max(at(rect, 0.16, 0.16), at(rect, 0.62, 0.62)),
                CornerRadius::same(2),
                thin,
                StrokeKind::Middle,
            );
            painter.rect_stroke(
                Rect::from_min_max(at(rect, 0.38, 0.38), at(rect, 0.84, 0.84)),
                CornerRadius::same(2),
                stroke,
                StrokeKind::Middle,
            );
        }
        Icon::Pin => {
            // 图钉：针杆 + 圆头
            painter.circle_filled(
                Pos2::new(rect.center().x, rect.min.y + rect.height() * 0.32),
                rect.width() * 0.22,
                color,
            );
            painter.line_segment([at(rect, 0.5, 0.50), at(rect, 0.5, 0.86)], stroke);
            painter.line_segment([at(rect, 0.26, 0.50), at(rect, 0.74, 0.50)], stroke);
        }
        Icon::Scan => {
            // 四角取景框 + 文字线
            let len = 0.26;
            for (cx, cy) in [(0.14, 0.14), (0.86, 0.14), (0.14, 0.86), (0.86, 0.86)] {
                let sx = if cx < 0.5 { 1.0 } else { -1.0 };
                let sy = if cy < 0.5 { 1.0 } else { -1.0 };
                painter.line_segment([at(rect, cx, cy), at(rect, cx + len * sx, cy)], stroke);
                painter.line_segment([at(rect, cx, cy), at(rect, cx, cy + len * sy)], stroke);
            }
            painter.line_segment([at(rect, 0.34, 0.44), at(rect, 0.66, 0.44)], thin);
            painter.line_segment([at(rect, 0.34, 0.58), at(rect, 0.56, 0.58)], thin);
        }
        Icon::Gear => {
            let center = rect.center();
            let outer = rect.width() * 0.34;
            let inner = rect.width() * 0.14;
            for i in 0..8 {
                let angle = i as f32 * std::f32::consts::TAU / 8.0;
                let dir = Vec2::new(angle.cos(), angle.sin());
                painter.line_segment(
                    [center + dir * inner, center + dir * outer],
                    Stroke::new(2.2, color),
                );
            }
            painter.circle_stroke(center, inner, thin);
        }
        Icon::Close => {
            painter.line_segment([at(rect, 0.24, 0.24), at(rect, 0.76, 0.76)], stroke);
            painter.line_segment([at(rect, 0.76, 0.24), at(rect, 0.24, 0.76)], stroke);
        }
        Icon::Trash => {
            painter.line_segment([at(rect, 0.18, 0.28), at(rect, 0.82, 0.28)], stroke);
            painter.rect_stroke(
                Rect::from_min_max(at(rect, 0.26, 0.28), at(rect, 0.74, 0.86)),
                CornerRadius::same(2),
                thin,
                StrokeKind::Middle,
            );
            painter.line_segment([at(rect, 0.42, 0.18), at(rect, 0.58, 0.18)], thin);
        }
        Icon::Scroll => {
            // 一张向下延伸的长纸 + 底部续接箭头：直观表达「一直往下拼」
            painter.rect_stroke(
                Rect::from_min_max(at(rect, 0.30, 0.12), at(rect, 0.70, 0.58)),
                CornerRadius::same(2),
                stroke,
                StrokeKind::Middle,
            );
            painter.line_segment([at(rect, 0.30, 0.72), at(rect, 0.70, 0.72)], thin);
            painter.line_segment([at(rect, 0.30, 0.82), at(rect, 0.70, 0.82)], thin);
            painter.add(egui::Shape::convex_polygon(
                vec![
                    at(rect, 0.42, 0.62),
                    at(rect, 0.58, 0.62),
                    at(rect, 0.50, 0.78),
                ],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Magnifier => {
            painter.circle_stroke(
                Pos2::new(
                    rect.min.x + rect.width() * 0.42,
                    rect.min.y + rect.height() * 0.42,
                ),
                rect.width() * 0.24,
                stroke,
            );
            painter.line_segment([at(rect, 0.60, 0.60), at(rect, 0.84, 0.84)], stroke);
        }
        Icon::Monitor => {
            painter.rect_stroke(
                Rect::from_min_max(at(rect, 0.12, 0.16), at(rect, 0.88, 0.70)),
                CornerRadius::same(2),
                stroke,
                StrokeKind::Middle,
            );
            painter.line_segment([at(rect, 0.50, 0.70), at(rect, 0.50, 0.86)], stroke);
            painter.line_segment([at(rect, 0.30, 0.86), at(rect, 0.70, 0.86)], stroke);
        }
        Icon::Eye => {
            painter.add(egui::Shape::line(
                vec![
                    at(rect, 0.12, 0.50),
                    at(rect, 0.34, 0.26),
                    at(rect, 0.66, 0.26),
                    at(rect, 0.88, 0.50),
                    at(rect, 0.66, 0.74),
                    at(rect, 0.34, 0.74),
                    at(rect, 0.12, 0.50),
                ],
                stroke,
            ));
            painter.circle_stroke(rect.center(), rect.width() * 0.16, thin);
        }
        Icon::Layers => {
            let top = [
                at(rect, 0.50, 0.14),
                at(rect, 0.88, 0.34),
                at(rect, 0.50, 0.54),
                at(rect, 0.12, 0.34),
            ];
            painter.add(egui::Shape::closed_line(top.to_vec(), stroke));
            painter.add(egui::Shape::line(
                vec![
                    at(rect, 0.12, 0.52),
                    at(rect, 0.50, 0.72),
                    at(rect, 0.88, 0.52),
                ],
                thin,
            ));
            painter.add(egui::Shape::line(
                vec![
                    at(rect, 0.12, 0.70),
                    at(rect, 0.50, 0.90),
                    at(rect, 0.88, 0.70),
                ],
                thin,
            ));
        }
        Icon::History => {
            painter.circle_stroke(rect.center(), rect.width() * 0.34, stroke);
            painter.line_segment([rect.center(), at(rect, 0.50, 0.26)], thin);
            painter.line_segment([rect.center(), at(rect, 0.70, 0.56)], thin);
            painter.line_segment([at(rect, 0.22, 0.26), at(rect, 0.38, 0.26)], thin);
        }
        Icon::Folder => {
            painter.add(egui::Shape::line(
                vec![
                    at(rect, 0.14, 0.30),
                    at(rect, 0.40, 0.30),
                    at(rect, 0.48, 0.40),
                    at(rect, 0.86, 0.40),
                    at(rect, 0.86, 0.80),
                    at(rect, 0.14, 0.80),
                    at(rect, 0.14, 0.30),
                ],
                stroke,
            ));
        }
    }
}

/// 供测试与调试：单位坐标映射的可预测性。
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desired_size_matches_button_count() {
        let size = desired_size();
        let expected = metrics::BUTTON * TOTAL_BUTTONS as f32
            + SEPARATOR * SEPARATORS as f32
            + metrics::PADDING * 2.0;
        assert!((size.x - expected).abs() < 0.01);
        assert!((size.y - (metrics::BUTTON + metrics::PADDING * 2.0)).abs() < 0.01);
    }

    #[test]
    fn toolbar_prefers_below_the_selection() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let anchor = Rect::from_min_size(Pos2::new(400.0, 200.0), Vec2::new(600.0, 300.0));
        let pos = position(anchor, desired_size(), screen);
        assert!(pos.y >= anchor.bottom());
    }

    #[test]
    fn toolbar_flips_above_when_no_room_below() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let anchor = Rect::from_min_size(Pos2::new(400.0, 900.0), Vec2::new(600.0, 170.0));
        let pos = position(anchor, desired_size(), screen);
        assert!(pos.y + desired_size().y <= anchor.top(), "应翻到选区上方");
    }

    #[test]
    fn toolbar_stays_inside_screen_for_fullscreen_selection() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let anchor = screen;
        let pos = position(anchor, desired_size(), screen);
        assert!(pos.y >= screen.top());
        assert!(pos.y + desired_size().y <= screen.bottom() + 0.5);
        assert!(pos.x >= screen.left());
        assert!(pos.x + desired_size().x <= screen.right() + 0.5);
    }

    #[test]
    fn toolbar_clamps_horizontally_for_edge_selection() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let anchor = Rect::from_min_size(Pos2::new(1900.0, 100.0), Vec2::new(20.0, 20.0));
        let pos = position(anchor, desired_size(), screen);
        assert!(pos.x + desired_size().x <= screen.right() + 0.5);
    }

    #[test]
    fn negative_origin_screen_is_handled() {
        // 虚拟桌面原点可能落在负半轴（最左侧显示器位于主屏左侧）
        let screen = Rect::from_min_size(Pos2::new(-1920.0, 0.0), Vec2::new(3840.0, 1080.0));
        let anchor = Rect::from_min_size(Pos2::new(-1800.0, 100.0), Vec2::new(300.0, 200.0));
        let pos = position(anchor, desired_size(), screen);
        assert!(pos.x >= screen.left());
        assert!(pos.x + desired_size().x <= screen.right() + 0.5);
    }

    #[test]
    fn hex_string_is_uppercase_six_digits() {
        assert_eq!(hex_string(Color32::from_rgb(0, 145, 255)), "#0091FF");
        assert_eq!(hex_string(Color32::BLACK), "#000000");
    }

    #[test]
    fn every_paintable_tool_has_an_icon() {
        for tool in ToolKind::ALL {
            assert!(
                Icon::for_tool(tool).is_some(),
                "工具 {:?} 缺少图标，工具条会算错宽度",
                tool
            );
        }
        assert_eq!(ToolKind::ALL.len(), TOOL_BUTTONS);
    }

    #[test]
    fn popup_flips_inside_screen_when_button_is_near_top() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0));
        let button = Rect::from_min_size(Pos2::new(10.0, 2.0), Vec2::splat(32.0));
        let pos = popup_pos(button, Vec2::new(200.0, 120.0), screen);
        assert!(pos.y >= button.bottom());
    }

    #[test]
    fn popup_clamps_to_right_edge() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0));
        let button = Rect::from_min_size(Pos2::new(980.0, 400.0), Vec2::splat(32.0));
        let size = Vec2::new(232.0, 128.0);
        let pos = popup_pos(button, size, screen);
        assert!(pos.x + size.x <= screen.right() + 0.5);
    }

    #[test]
    fn popup_click_on_an_inner_foreground_popup_is_not_outside() {
        let toggle = Rect::from_min_size(Pos2::new(100.0, 100.0), Vec2::splat(34.0));
        let outer = Rect::from_min_size(Pos2::new(100.0, 140.0), Vec2::new(232.0, 128.0));
        let buttons = [Some(toggle), None, None];

        // 完整取色器的色盘/滑块在另一个 Foreground 层上，且通常超出外层弹窗 rect。
        let on_picker = Pos2::new(360.0, 220.0);
        assert!(!outer.contains(on_picker), "测试点应在真正的外层 rect 之外");
        assert!(popup_click_belongs_to_toolbar(
            Some(on_picker),
            &buttons,
            Some(outer),
            true
        ));

        // 真正点画布：既不在任何按钮/外层弹窗里，也不在 Foreground 弹层上。
        let canvas = Pos2::new(700.0, 500.0);
        assert!(!popup_click_belongs_to_toolbar(
            Some(canvas),
            &buttons,
            Some(outer),
            false
        ));

        // 原路径不回归：按钮与外层弹窗内的点击仍算内部；指针离开则算外部。
        assert!(popup_click_belongs_to_toolbar(
            Some(toggle.center()),
            &buttons,
            None,
            false
        ));
        assert!(popup_click_belongs_to_toolbar(
            Some(outer.center()),
            &buttons,
            Some(outer),
            false
        ));
        assert!(!popup_click_belongs_to_toolbar(None, &buttons, None, false));
    }

    fn render_toolbar_twice(
        state: &mut ToolbarState,
        screen: Rect,
        anchor: Rect,
    ) -> Option<ToolbarAction> {
        let ctx = egui::Context::default();
        let mut last_action = None;
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, screen.size())),
                ..Default::default()
            };
            ctx.run_ui(raw, |ui| {
                last_action = show(ui.ctx(), state, &Theme::dark(), anchor, screen);
            })
            .drop_without_applying_deltas();
        }
        last_action
    }

    #[test]
    fn narrow_toolbars_keep_core_buttons_reachable_on_500x360_and_480x320() {
        for (width, height) in [(500.0, 360.0), (480.0, 320.0)] {
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height));
            let anchor = Rect::from_min_size(Pos2::new(40.0, 40.0), Vec2::new(400.0, 200.0));
            let mut state = ToolbarState::default();
            let _ = render_toolbar_twice(&mut state, screen, anchor);
            let layout = &state.last_layout;
            let area = layout.area.expect("应记录工具条实际外框");

            assert!(layout.narrow, "{width}×{height} 应启用窄屏两行模式");
            assert!(
                screen.contains_rect(area),
                "{width}×{height} 工具条外框越界：{area:?}"
            );
            let expected_size = desired_size_for(screen);
            let expected_origin = position(anchor, expected_size, screen);
            assert!(
                (area.min - expected_origin).length() <= 1.0,
                "工具条实际位置 {area:?} 必须等于 overlay 的命中矩形位置 {expected_origin:?}"
            );
            assert!(
                (area.size() - expected_size).length() <= 1.0,
                "工具条实际尺寸 {:?} 必须等于 desired_size_for 的 {expected_size:?}",
                area.size()
            );

            let core = [
                layout.done.expect("完成按钮"),
                layout.more.expect("更多按钮"),
                layout.undo.expect("撤销按钮"),
                layout.redo.expect("重做按钮"),
                layout.color.expect("颜色按钮"),
                layout.width.expect("线宽按钮"),
            ];
            assert_eq!(layout.tools.len(), ToolKind::ALL.len());
            for rect in core.into_iter().chain(layout.tools.iter().copied()) {
                assert!(
                    area.contains_rect(rect) && screen.contains_rect(rect),
                    "{width}×{height} 按钮命中矩形越界：{rect:?} / 外框 {area:?}"
                );
            }
        }
    }

    #[test]
    fn regular_screen_toolbar_keeps_the_single_row_layout() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let anchor = Rect::from_min_size(Pos2::new(400.0, 200.0), Vec2::new(600.0, 300.0));
        let mut state = ToolbarState::default();
        let _ = render_toolbar_twice(&mut state, screen, anchor);
        let layout = &state.last_layout;
        let area = layout.area.expect("应记录工具条外框");
        assert!(!layout.narrow, "1920×1080 应保持原来的单行设计");
        assert!((area.size() - desired_size_for(screen)).length() <= 1.0);
        assert!(screen.contains_rect(area));
        assert!(layout.done.is_some_and(|r| area.contains_rect(r)));
        assert!(layout.more.is_some_and(|r| area.contains_rect(r)));
    }

    #[test]
    fn more_popup_clamps_using_actual_size_and_fits_a_480x320_screen() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(480.0, 320.0));
        let anchor = Rect::from_min_size(Pos2::new(40.0, 40.0), Vec2::new(400.0, 200.0));
        let mut state = ToolbarState {
            show_more_popup: true,
            ..ToolbarState::default()
        };
        let _ = render_toolbar_twice(&mut state, screen, anchor);
        let layout = &state.last_layout;
        let popup = layout.popup.expect("更多弹窗应实际绘制");
        assert!(
            screen.contains_rect(popup),
            "更多弹窗必须按实际尺寸夹进矮屏四边：{popup:?} / screen={screen:?}"
        );
        assert!(screen.contains_rect(layout.area.expect("工具条")));
        assert!(layout.area.unwrap().contains_rect(layout.more.unwrap()));
        assert!(
            (state.popup_measured_size - popup.size()).length() <= 0.5,
            "定位应使用真实外框尺寸，而不是固定 400 高"
        );
    }

    #[test]
    fn more_popup_width_stays_stable_while_pointer_moves_over_it() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let anchor = Rect::from_min_size(Pos2::new(349.0, 718.0), Vec2::new(1408.0, 720.0));
        let mut state = ToolbarState {
            show_more_popup: true,
            ..ToolbarState::default()
        };
        let ctx = egui::Context::default();
        let mut widths = Vec::new();
        for frame in 0..12 {
            let events = if frame == 0 {
                Vec::new()
            } else {
                let rect = state.last_layout.popup.unwrap_or(Rect::from_min_size(
                    Pos2::new(900.0, 500.0),
                    Vec2::new(190.0, 300.0),
                ));
                vec![egui::Event::PointerMoved(Pos2::new(
                    rect.center().x,
                    rect.top() + 40.0 + frame as f32 * 5.0,
                ))]
            };
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events,
                time: Some(frame as f64 / 60.0),
                ..Default::default()
            };
            ctx.run_ui(raw, |ui| {
                let _ = show(ui.ctx(), &mut state, &Theme::dark(), anchor, screen);
            })
            .drop_without_applying_deltas();
            widths.push(state.popup_measured_size.x);
        }
        assert!(
            state.popup_measured_size.x < 320.0,
            "popup grew: {:?}",
            widths
        );
        assert!(
            (widths[5] - widths[11]).abs() < 0.01,
            "弹窗宽度在悬停时应稳定，不能每帧把描边再反馈进去：{widths:?}"
        );
    }

    #[test]
    fn popup_pos_clamps_all_four_edges_for_a_short_screen() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(480.0, 320.0));
        let button = Rect::from_min_size(Pos2::new(88.0, 280.0), Vec2::splat(34.0));
        let actual_size = Vec2::new(190.0, 312.0);
        let pos = popup_pos(button, actual_size, screen);
        let rect = Rect::from_min_size(pos, actual_size);
        assert!(screen.contains_rect(rect), "弹窗应完整落在屏内：{rect:?}");
    }

    #[test]
    fn opacity_slider_maps_the_full_track_to_ten_through_one_hundred_percent() {
        assert!((opacity_from_track(-50.0, 0.0, 200.0) - 0.1).abs() < 1e-6);
        assert!((opacity_from_track(0.0, 0.0, 200.0) - 0.1).abs() < 1e-6);
        assert!((opacity_from_track(100.0, 0.0, 200.0) - 0.55).abs() < 1e-6);
        assert!((opacity_from_track(200.0, 0.0, 200.0) - 1.0).abs() < 1e-6);
        assert!((opacity_from_track(999.0, 0.0, 200.0) - 1.0).abs() < 1e-6);
        assert!((opacity_from_track(10.0, 10.0, 0.0) - 0.1).abs() < 1e-6);
    }

    #[test]
    fn more_popup_snap_toggle_text_and_checkbox_do_not_overlap() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let anchor = Rect::from_min_size(Pos2::new(300.0, 200.0), Vec2::new(600.0, 300.0));
        let theme = Theme::light();
        let mut state = ToolbarState {
            show_more_popup: true,
            snap_enabled: true,
            ..ToolbarState::default()
        };
        let ctx = egui::Context::default();
        let mut out = None;
        for frame in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.1 + frame as f64 * 0.1),
                ..Default::default()
            };
            let frame_out = ctx.run_ui(raw, |ui| {
                let _ = show(ui.ctx(), &mut state, &theme, anchor, screen);
            });
            if frame == 0 {
                frame_out.drop_without_applying_deltas();
            } else {
                out = Some(frame_out);
            }
        }
        let out = out.expect("第二帧渲染结果");
        let popup = state.last_layout.popup.expect("应有更多弹窗矩形");
        assert!(
            popup.height() > 450.0,
            "完整 More 弹窗不能被 egui default_area_size 的 400pt 高度截断：{popup:?}"
        );
        let label = tr!("窗口吸附");
        let hint = tr!("按住 Alt 临时关闭");
        let mut text_rects = Vec::new();
        let mut checkbox_rect = None;
        for clipped in &out.shapes {
            match &clipped.shape {
                egui::Shape::Text(text)
                    if text.galley.text() == label || text.galley.text() == hint =>
                {
                    let bounds = Rect::from_min_size(text.pos, text.galley.size());
                    text_rects.push(bounds.intersect(clipped.clip_rect));
                }
                egui::Shape::Rect(rect)
                    if popup.contains_rect(rect.rect)
                        && (rect.rect.width() - 18.0).abs() < 0.5
                        && (rect.rect.height() - 18.0).abs() < 0.5
                        && rect.fill.a() > 0 =>
                {
                    checkbox_rect = Some(rect.rect);
                }
                _ => {}
            }
        }
        out.drop_without_applying_deltas();
        let checkbox = checkbox_rect.expect("窗口吸附行应画出 18pt 方形勾选框");
        assert!(!text_rects.is_empty(), "应找到窗口吸附标题与说明文字");
        for text in text_rects {
            assert!(popup.contains_rect(text), "吸附文案不能越出弹窗：{text:?}");
            assert!(
                !text.intersects(checkbox),
                "吸附文案与右侧勾选框重叠：text={text:?} checkbox={checkbox:?}"
            );
        }
    }
}
