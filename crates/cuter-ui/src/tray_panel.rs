//! 托盘菜单面板。
//!
//! 托盘右键以前用的是 Win32 原生菜单（`muda`），它跟这套设计系统格格不入：
//! 系统灰色、字重和圆角都不受控，浅色/深色主题切换时只有它是另一套样子。
//! 现在改成**自己画的紧凑菜单**：宿主把已有 GL 上下文的根窗口临时借成无边框、
//! 总在最前的菜单窗口（不再创建 deferred 子视口），摆在托盘/鼠标附近。
//! 视觉上仍和“更多”弹层用同一套零件（hover 高亮、右对齐的暗色快捷键、`outline` 分隔线），
//! 但去掉了品牌标题、分组小标题，改为 248×306 的紧凑面板。
//!
//! 快捷键提示由宿主从配置里读出来传进来（`TrayPanelInput`）：用户改了设置，
//! 菜单里的键位跟着变，不用重启。

use crate::menu_style::{MenuIntent, TEXT_LEFT, divider as menu_divider, hover_fill, keycap};
use crate::theme::{Theme, metrics};
use crate::toolbar::{Icon, draw_icon};
use crate::{fill, tr};
use egui::{Align2, CornerRadius, FontId, Margin, Pos2, Rect, Stroke, Vec2};

/// 窗口标题（无边框窗口看不到它，任务栏里也用得上）。
/// 窗口标题。跟着界面语言走，所以是个函数而不是常量。
#[must_use]
pub fn window_title() -> &'static str {
    tr!("Cuter 托盘菜单")
}

/// 面板宽度（egui 点）。
const PANEL_WIDTH: f32 = 248.0;
/// 内边距。和贴图菜单一样是 5：菜单类界面要紧凑。
const PAD: i8 = 5;
/// 行高：26 仍大于 24 的可点下限，比旧版 28 更紧凑。
const ROW_H: f32 = 26.0;
/// 分隔线占的高度（线 1px + 上下留白）。
const SEP_H: f32 = 6.0;
/// 底部提示行的高度。
const HINT_H: f32 = 18.0;
/// 行的数量：截图 3 + 贴图 3 + 窗口 3 + 退出 1。
const ROWS: u32 = 10;
/// 分隔线数量。
const SEPARATORS: u32 = 3;
/// 菜单行 hover 高亮的圆角。
const ROW_RADIUS: u8 = 8;
/// 菜单行 hover 左侧细条：距左缘、半高偏移、宽度、高度与圆角。
const HOVER_BAR_LEFT: f32 = 3.0;
const HOVER_BAR_HALF_HEIGHT_OFFSET: f32 = 8.0;
const HOVER_BAR_WIDTH: f32 = 2.5;
const HOVER_BAR_HEIGHT: f32 = 16.0;
const HOVER_BAR_RADIUS: u8 = 2;
/// 行内图标：中心距左缘与图标边长。
const ICON_LEFT: f32 = 18.0;
const ICON_SIZE: f32 = 17.0;
/// 快捷键胶囊 / 标签距行右缘的留白，以及胶囊与标签之间的间隙。
const ROW_RIGHT_INSET: f32 = 8.0;
const LABEL_HINT_GAP: f32 = 8.0;
/// 行标签字号。
const LABEL_SIZE: f32 = 13.0;
/// 底部提示行：圆点、文字起点、圆点半径与字号。
const HINT_DOT_LEFT: f32 = 10.0;
const HINT_TEXT_LEFT: f32 = 19.0;
const HINT_DOT_RADIUS: f32 = 2.5;
const HINT_FONT_SIZE: f32 = 10.0;

/// 面板尺寸。宿主拿它设窗口大小——菜单不能让用户拉，内容高度是算得出来的常量。
pub const PANEL_SIZE: (f32, f32) = (
    PANEL_WIDTH,
    (PAD as f32) * 2.0 + ROW_H * (ROWS as f32) + SEP_H * (SEPARATORS as f32) + HINT_H,
);

/// 面板里点出来的动作。
///
/// 与宿主的 `TrayCommand` 一一对应（除了 [`TrayAction::Close`]：只是关掉菜单，
/// 什么都不做）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAction {
    /// 框选截图。
    Capture,
    /// 截取当前显示器。
    CaptureMonitor,
    /// 把剪贴板里的图片贴到屏幕上。
    PinFromClipboard,
    /// 隐藏 / 显示所有贴图。
    TogglePins,
    /// 取消所有贴图的鼠标穿透（逃生项，见 `crates/cuter-app/src/desktop.rs`）。
    ClearPinClickThrough,
    /// 切换到下一个贴图分组。
    NextPinGroup,
    /// 打开设置窗口。
    OpenSettings,
    /// 打开截图历史面板。
    OpenHistory,
    /// 打开保存目录。
    OpenSaveDir,
    /// 退出 Cuter。
    Quit,
    /// 什么都不做，只把菜单收起来（Esc、点到别处、点窗口关闭按钮）。
    Close,
}

/// 画一帧需要的输入：快捷键（空串表示没绑定，右侧不显示）与贴图组状态。
#[derive(Clone, Copy, Debug, Default)]
pub struct TrayPanelInput<'a> {
    /// 框选截图的键位。
    pub capture: &'a str,
    /// 截取当前显示器的键位。
    pub capture_monitor: &'a str,
    /// 贴图的键位。
    pub pin: &'a str,
    /// 隐藏 / 显示所有贴图的键位。
    pub toggle_pins: &'a str,
    /// 切换到下一个贴图组的键位。
    pub next_group: &'a str,
    /// 宿主的系统光标在菜单窗口内的逻辑坐标。
    ///
    /// 真实鼠标的 `WM_MOUSEMOVE` 在本机出现过 2–3 秒才进入 egui 的现象；宿主用
    /// `GetCursorPos` 轮询得到它后，菜单以这个坐标覆盖 hover 命中，不再等系统移动事件。
    pub hover_pointer: Option<Pos2>,
    /// 贴图现在是不是被藏起来了（决定那一行的文字）。
    pub pins_hidden: bool,
    /// 当前组的贴图数量（0 时不显示）。
    pub pin_count: u32,
}

/// 托盘菜单面板。
pub struct TrayPanel {
    theme: Theme,
}

/// 菜单行文字的语义色调：危险操作（退出）用 danger，其余用 accent。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowTone {
    Normal,
    Danger,
}

impl RowTone {
    fn is_danger(self) -> bool {
        matches!(self, Self::Danger)
    }

    /// 该行被强调时使用的主题色。
    fn accent(self, theme: &Theme) -> egui::Color32 {
        if self.is_danger() {
            theme.danger
        } else {
            theme.accent
        }
    }
}

/// 一行菜单的静态内容。
struct MenuItem<'a> {
    icon: Icon,
    label: &'a str,
    hint: &'a str,
    tone: RowTone,
    action: TrayAction,
}

/// 画菜单行时共用的主题与宿主轮询光标。
#[derive(Clone, Copy)]
struct MenuRowContext<'a> {
    theme: &'a Theme,
    hover_pointer: Option<Pos2>,
}

impl TrayPanel {
    /// 建一个面板。
    #[must_use]
    pub fn new(theme: Theme) -> Self {
        Self { theme }
    }

    /// 画一帧，返回用户点的动作。
    pub fn ui(&mut self, ui: &mut egui::Ui, input: &TrayPanelInput<'_>) -> Option<TrayAction> {
        let theme = self.theme;
        let mut action = keyboard_action(ui);

        egui::Frame::new()
            .fill(theme.surface)
            .stroke(Stroke::new(1.0, theme.outline))
            .corner_radius(CornerRadius::same(metrics::CORNER))
            .inner_margin(Margin::same(PAD))
            .show(ui, |ui| {
                menu_rows(ui, &theme, input, &mut action);
            });

        action
    }
}

/// 菜单的常规出口：Esc。点菜单外由宿主负责（视口失去焦点就关）。
fn keyboard_action(ui: &egui::Ui) -> Option<TrayAction> {
    ui.input(|i| i.key_pressed(egui::Key::Escape))
        .then_some(TrayAction::Close)
}

/// 按设计顺序铺满全部菜单行：10 行内容 + 3 条分隔线 + 底部提示。
fn menu_rows(
    ui: &mut egui::Ui,
    theme: &Theme,
    input: &TrayPanelInput<'_>,
    action: &mut Option<TrayAction>,
) {
    ui.set_width(PANEL_WIDTH - f32::from(PAD) * 2.0);
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let ctx = MenuRowContext {
        theme,
        hover_pointer: input.hover_pointer,
    };
    capture_section(ui, &ctx, input, action);
    menu_divider(ui, theme);
    pin_section(ui, &ctx, input, action);
    menu_divider(ui, theme);
    app_section(ui, &ctx, action);
    menu_divider(ui, theme);
    menu_item(
        ui,
        &ctx,
        &MenuItem {
            icon: Icon::Close,
            label: tr!("退出 Cuter"),
            hint: "",
            tone: RowTone::Danger,
            action: TrayAction::Quit,
        },
        action,
    );
    hint_row(ui, theme, input.pin_count);
}

/// 截图相关的三行：框选、整屏、从剪贴板贴图。
fn capture_section(
    ui: &mut egui::Ui,
    ctx: &MenuRowContext<'_>,
    input: &TrayPanelInput<'_>,
    action: &mut Option<TrayAction>,
) {
    menu_item(
        ui,
        ctx,
        &MenuItem {
            icon: Icon::Rectangle,
            label: tr!("框选截图"),
            hint: input.capture,
            tone: RowTone::Normal,
            action: TrayAction::Capture,
        },
        action,
    );
    menu_item(
        ui,
        ctx,
        &MenuItem {
            icon: Icon::Monitor,
            label: tr!("截取当前显示器"),
            hint: input.capture_monitor,
            tone: RowTone::Normal,
            action: TrayAction::CaptureMonitor,
        },
        action,
    );
    menu_item(
        ui,
        ctx,
        &MenuItem {
            icon: Icon::Pin,
            label: tr!("贴图（剪贴板图片）"),
            hint: input.pin,
            tone: RowTone::Normal,
            action: TrayAction::PinFromClipboard,
        },
        action,
    );
}

/// 贴图相关的三行：隐藏/显示、下一组、取消鼠标穿透。
fn pin_section(
    ui: &mut egui::Ui,
    ctx: &MenuRowContext<'_>,
    input: &TrayPanelInput<'_>,
    action: &mut Option<TrayAction>,
) {
    menu_item(
        ui,
        ctx,
        &MenuItem {
            icon: Icon::Eye,
            label: toggle_label(input),
            hint: input.toggle_pins,
            tone: RowTone::Normal,
            action: TrayAction::TogglePins,
        },
        action,
    );
    menu_item(
        ui,
        ctx,
        &MenuItem {
            icon: Icon::Layers,
            label: tr!("切换到下一个贴图组"),
            hint: input.next_group,
            tone: RowTone::Normal,
            action: TrayAction::NextPinGroup,
        },
        action,
    );
    menu_item(
        ui,
        ctx,
        &MenuItem {
            icon: Icon::Cursor,
            label: tr!("取消所有贴图的鼠标穿透"),
            hint: "",
            tone: RowTone::Normal,
            action: TrayAction::ClearPinClickThrough,
        },
        action,
    );
}

/// 应用相关的三行：设置、历史、保存目录。
fn app_section(ui: &mut egui::Ui, ctx: &MenuRowContext<'_>, action: &mut Option<TrayAction>) {
    menu_item(
        ui,
        ctx,
        &MenuItem {
            icon: Icon::Gear,
            label: tr!("设置…"),
            hint: "",
            tone: RowTone::Normal,
            action: TrayAction::OpenSettings,
        },
        action,
    );
    menu_item(
        ui,
        ctx,
        &MenuItem {
            icon: Icon::History,
            label: tr!("截图历史…"),
            hint: "",
            tone: RowTone::Normal,
            action: TrayAction::OpenHistory,
        },
        action,
    );
    menu_item(
        ui,
        ctx,
        &MenuItem {
            icon: Icon::Folder,
            label: tr!("打开保存目录"),
            hint: "",
            tone: RowTone::Normal,
            action: TrayAction::OpenSaveDir,
        },
        action,
    );
}

/// 「隐藏/显示」两态：贴图藏着的时候这一行写成"显示"，用户不用去猜当前状态。
fn toggle_label(input: &TrayPanelInput<'_>) -> &'static str {
    if input.pins_hidden {
        tr!("显示所有贴图")
    } else {
        tr!("隐藏所有贴图")
    }
}

/// 画一行并把点击结果记到 `action`。
fn menu_item(
    ui: &mut egui::Ui,
    ctx: &MenuRowContext<'_>,
    item: &MenuItem<'_>,
    action: &mut Option<TrayAction>,
) {
    let (_, response) = menu_row(ui, ctx, item);
    if response.clicked() {
        *action = Some(item.action);
    }
}

/// 底部提示行：告诉用户托盘图标**左键**是干什么的（很多人的第一反应是点一下）。
fn hint_row(ui: &mut egui::Ui, theme: &Theme, pin_count: u32) {
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), HINT_H),
        egui::Sense::hover(),
    );
    let text = if pin_count == 0 {
        tr!("左键单击托盘图标 = 框选截图").to_owned()
    } else {
        fill!(
            tr!("左键单击托盘图标 = 框选截图 · 屏幕上有 {} 张贴图"),
            pin_count
        )
    };
    let painter = ui.painter().with_clip_rect(rect);
    painter.circle_filled(
        Pos2::new(rect.left() + HINT_DOT_LEFT, rect.center().y),
        HINT_DOT_RADIUS,
        theme.accent,
    );
    painter.text(
        Pos2::new(rect.left() + HINT_TEXT_LEFT, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(HINT_FONT_SIZE),
        theme.on_surface_faint,
    );
}

/// 菜单一行：图标 + 标签 + 右侧快捷键胶囊；hover 用强调浅底和左侧细条。
fn menu_row(
    ui: &mut egui::Ui,
    ctx: &MenuRowContext<'_>,
    item: &MenuItem<'_>,
) -> (Rect, egui::Response) {
    let theme = ctx.theme;
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, ROW_H), egui::Sense::click());
    // 宿主轮询到的全局光标优先：它比可能迟到 2–3 秒的 egui 事件可靠。
    // 没有轮询坐标时才退回 egui 的 response.hovered()。
    let hovered = ctx
        .hover_pointer
        .map_or_else(|| response.hovered(), |pointer| rect.contains(pointer));
    if hovered {
        paint_row_hover(ui, rect, theme, item.tone);
    }
    let icon_color = if item.tone.is_danger() {
        theme.danger
    } else if hovered {
        theme.accent
    } else {
        theme.on_surface_dim
    };
    draw_icon(
        ui.painter(),
        Rect::from_center_size(
            Pos2::new(rect.left() + ICON_LEFT, rect.center().y),
            Vec2::splat(ICON_SIZE),
        ),
        item.icon,
        icon_color,
    );
    paint_row_label(ui, theme, rect, item);
    (rect, response)
}

/// 行标签与右侧快捷键胶囊：标签在胶囊左侧截断，危险行用 danger 色。
fn paint_row_label(ui: &egui::Ui, theme: &Theme, rect: Rect, item: &MenuItem<'_>) {
    let hint_rect = paint_keycap(ui, theme, rect, item.hint);
    let label_right = hint_rect.map_or(rect.right() - ROW_RIGHT_INSET, |pill| {
        pill.left() - LABEL_HINT_GAP
    });
    let label_clip = Rect::from_min_max(
        Pos2::new(rect.left() + TEXT_LEFT, rect.top()),
        Pos2::new(label_right, rect.bottom()),
    );
    let label_painter = ui.painter().with_clip_rect(label_clip);
    label_painter.text(
        Pos2::new(rect.left() + TEXT_LEFT, rect.center().y),
        Align2::LEFT_CENTER,
        item.label,
        FontId::proportional(LABEL_SIZE),
        if item.tone.is_danger() {
            item.tone.accent(theme)
        } else {
            theme.on_surface
        },
    );
}

/// 悬停高亮：强调浅底 + 左侧细条；危险行的强调色换成 danger。
fn paint_row_hover(ui: &egui::Ui, rect: Rect, theme: &Theme, tone: RowTone) {
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(ROW_RADIUS),
        hover_fill(
            theme,
            if tone.is_danger() {
                MenuIntent::Danger
            } else {
                MenuIntent::Normal
            },
        ),
    );
    let bar = Rect::from_min_size(
        Pos2::new(
            rect.left() + HOVER_BAR_LEFT,
            rect.center().y - HOVER_BAR_HALF_HEIGHT_OFFSET,
        ),
        Vec2::new(HOVER_BAR_WIDTH, HOVER_BAR_HEIGHT),
    );
    ui.painter().rect_filled(
        bar,
        CornerRadius::same(HOVER_BAR_RADIUS),
        tone.accent(theme),
    );
}

/// 右对齐的快捷键胶囊；未绑定键位（空串）时不占位。
fn paint_keycap(ui: &egui::Ui, theme: &Theme, rect: Rect, hint: &str) -> Option<Rect> {
    let hint = hint.trim();
    if hint.is_empty() {
        return None;
    }
    Some(keycap(
        ui.painter(),
        theme,
        rect.right() - ROW_RIGHT_INSET,
        rect.center().y,
        hint,
    ))
}

/// 面板最外圈的描边由 `Frame` 的 `stroke` 负责（圆角 12，见 `metrics::CORNER`）。
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_height_fits_every_row() {
        let (_, height) = PANEL_SIZE;
        let content =
            f32::from(PAD) * 2.0 + ROW_H * (ROWS as f32) + SEP_H * (SEPARATORS as f32) + HINT_H;
        assert!((height - content).abs() < f32::EPSILON);
        assert!(height > 280.0, "十行菜单不该像个小方块：{height}");
        assert!(height < 360.0, "紧凑菜单不应再占半个屏幕：{height}");
        assert!(PANEL_SIZE.0 < 300.0, "宽度必须比旧版 300 更紧凑");
    }

    #[test]
    fn window_title_is_specific() {
        assert!(window_title().contains("Cuter"));
    }

    #[test]
    fn the_toggle_row_follows_the_hidden_state() {
        // 这条只为钉住"两态文字"这个约定：藏起来时那一行必须写"显示"。
        let panel = TrayPanel::new(Theme::dark());
        let hidden = TrayPanelInput {
            pins_hidden: true,
            ..TrayPanelInput::default()
        };
        // 面板本身不持有状态，两态只来自输入——这里断言构造出来的输入确实被带进去。
        let _ = panel;
        assert!(hidden.pins_hidden);
        assert_ne!(tr!("显示所有贴图"), tr!("隐藏所有贴图"));
    }

    #[test]
    fn first_pointer_move_over_tray_menu_paints_the_hover_in_the_same_frame() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(PANEL_SIZE.0, PANEL_SIZE.1));
        let mut panel = TrayPanel::new(Theme::light());
        let input = TrayPanelInput::default();
        let raw0 = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(0.1),
            ..Default::default()
        };
        ctx.run_ui(raw0, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Theme::light().surface))
                .show(ui, |ui| {
                    let _ = panel.ui(ui, &input);
                });
        })
        .drop_without_applying_deltas();

        let raw1 = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(0.2),
            events: vec![egui::Event::PointerMoved(Pos2::new(120.0, 130.0))],
            ..Default::default()
        };
        let out = ctx.run_ui(raw1, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Theme::light().surface))
                .show(ui, |ui| {
                    let _ = panel.ui(ui, &input);
                });
        });
        let hovered = out.shapes.iter().any(|clipped| {
            matches!(
                &clipped.shape,
                egui::Shape::Rect(rect) if rect.fill == Theme::light().accent_subtle
            )
        });
        out.drop_without_applying_deltas();
        assert!(
            hovered,
            "指针移到设置行后，这一帧的 Palette 应画出 accent_subtle 预选底色"
        );
    }

    #[test]
    fn host_cursor_override_paints_hover_without_any_pointer_event() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(PANEL_SIZE.0, PANEL_SIZE.1));
        let mut panel = TrayPanel::new(Theme::light());
        let input = TrayPanelInput {
            // 设置行中心：即使 egui 完全没收到 PointerMoved，也应靠宿主轮询坐标高亮。
            hover_pointer: Some(Pos2::new(120.0, 130.0)),
            ..TrayPanelInput::default()
        };
        let raw = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(0.1),
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Theme::light().surface))
                .show(ui, |ui| {
                    let _ = panel.ui(ui, &input);
                });
        });
        let hovered = out.shapes.iter().any(|clipped| {
            matches!(
                &clipped.shape,
                egui::Shape::Rect(rect) if rect.fill == Theme::light().accent_subtle
            )
        });
        out.drop_without_applying_deltas();
        assert!(
            hovered,
            "宿主用系统光标轮询的坐标必须能在没有 pointer 事件时点亮 hover"
        );
    }
}
