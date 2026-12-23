//! 托盘菜单与截图「更多」弹层共用的排版零件。
//!
//! 两处菜单来自同一个产品表面：同样的行高、悬停底色、分组小标题、分隔线和键帽，
//! 避免一个像系统菜单、另一个像另一套软件。

use crate::theme::Theme;
use egui::{
    Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, Ui, Vec2,
};

/// 菜单行高：比工具条按钮略紧凑，但给中文说明/键帽留出呼吸感。
pub(crate) const ROW_HEIGHT: f32 = 30.0;
/// 菜单文字左边（图标中心 + 图标宽/间距）。
pub(crate) const TEXT_LEFT: f32 = 34.0;

/// 一行菜单的悬停底色。危险项不用强调绿，避免把「退出」画得像主操作。
pub(crate) fn hover_fill(theme: &Theme, danger: bool) -> Color32 {
    if danger {
        Color32::from_rgba_unmultiplied(theme.danger.r(), theme.danger.g(), theme.danger.b(), 28)
    } else {
        theme.accent_subtle
    }
}

/// 一个小号分组标题。空字符串不占高度，方便调用方按需分组。
pub(crate) fn section_label(ui: &mut Ui, theme: &Theme, label: &str) {
    if label.is_empty() {
        return;
    }
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), egui::Sense::hover());
    ui.painter().text(
        Pos2::new(rect.left() + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(10.5),
        theme.on_surface_faint,
    );
}

/// 细分组分隔线（左右各留 8，避免顶着圆角边框）。
pub(crate) fn divider(ui: &mut Ui, theme: &Theme) {
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 8.0), egui::Sense::hover());
    let y = rect.center().y.round() + 0.5;
    ui.painter().hline(
        egui::Rangef::new(rect.left() + 8.0, rect.right() - 8.0),
        y,
        Stroke::new(1.0, theme.outline),
    );
}

/// 右对齐的快捷键小胶囊；返回占用的矩形，调用方据此避让标签。
#[must_use]
pub(crate) fn keycap(
    painter: &Painter,
    theme: &Theme,
    right: f32,
    center_y: f32,
    text: &str,
) -> Rect {
    let galley = painter.layout_no_wrap(
        text.to_owned(),
        FontId::proportional(10.5),
        theme.on_surface_dim,
    );
    let size = Vec2::new(galley.size().x + 12.0, 19.0);
    let rect = Rect::from_center_size(Pos2::new(right - size.x / 2.0, center_y), size);
    painter.rect_filled(rect, CornerRadius::same(5), theme.surface_sunken);
    painter.rect_stroke(
        rect,
        CornerRadius::same(5),
        Stroke::new(1.0, theme.outline),
        StrokeKind::Inside,
    );
    painter.galley(
        Pos2::new(rect.left() + 6.0, rect.center().y - galley.size().y / 2.0),
        galley,
        theme.on_surface_dim,
    );
    rect
}

/// 菜单里的小方形勾选标记（不是文字旁边凭空一个对勾，避免压到长文案）。
pub(crate) fn checkbox(painter: &Painter, theme: &Theme, rect: Rect, checked: bool) {
    let bg = if checked {
        theme.accent
    } else {
        theme.surface_sunken
    };
    painter.rect_filled(rect, CornerRadius::same(5), bg);
    let stroke = if checked {
        Stroke::new(1.0, theme.accent)
    } else {
        Stroke::new(1.0, theme.outline_strong)
    };
    painter.rect_stroke(rect, CornerRadius::same(5), stroke, StrokeKind::Inside);
    if checked {
        let mark = Stroke::new(1.8, Color32::WHITE);
        painter.line_segment(
            [
                Pos2::new(rect.left() + rect.width() * 0.22, rect.center().y),
                Pos2::new(
                    rect.left() + rect.width() * 0.43,
                    rect.bottom() - rect.height() * 0.25,
                ),
            ],
            mark,
        );
        painter.line_segment(
            [
                Pos2::new(
                    rect.left() + rect.width() * 0.43,
                    rect.bottom() - rect.height() * 0.25,
                ),
                Pos2::new(
                    rect.right() - rect.width() * 0.20,
                    rect.top() + rect.height() * 0.25,
                ),
            ],
            mark,
        );
    }
}
