//! 滚动截屏的控制面板。
//!
//! 采集与拼接在后台线程上跑（见宿主的 `ScrollSession`），这个面板只做两件事：
//!
//! * 让用户**看到正在拼出什么**——一张实时更新的缩略长图，外加帧数与当前尺寸；
//! * 提供出口：完成 / 暂停 / 取消。
//!
//! ## 版面按设计稿
//!
//! 骨架与 Figma 画板 `40:230`「滚动截屏控制面板 · 设计稿」（导出图
//! `docs/design/mockups/scroll-panel.png`）一致：内边距 16、顶栏是标题 + 三个元信息胶囊
//! （帧数 / 拼接尺寸 / 方向）+ 右侧「自动滚动」与「取消」、中间一块等比缩放的拼接预览
//! （圆角 8）、底部 11px 状态行 + 键盘提示，右下角**唯一**的实心按钮是「完成 (Enter)」。
//!
//! ## 为什么预览是缩略图而不是原图
//!
//! 长图会长到几千甚至上万行，而 GL 的纹理边长上限通常是 16384——直接把原图传上去迟早
//! 会失败，而且每拼一帧就重传一次几百 MB 的纹理也不现实。所以宿主只按固定间隔下发一张
//! **缩略图**（`preview_generation` 自增表示有新内容），面板据此重建纹理。
//! 原图始终留在宿主那边，导出时才取。

use crate::{fill, tr};

use egui::{Align2, Color32, CornerRadius, Margin, Pos2, RichText, Stroke, StrokeKind, Vec2};

use crate::annotate::frame_to_color_image;
use crate::theme::{Theme, metrics};
use cuter_core::geom::Size;

/// 面板上的动作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollAction {
    /// 结束采集并把长图交付出去。
    Finish,
    /// 暂停 / 继续采集。
    TogglePause,
    /// 放弃这次滚动截屏。
    Cancel,
    /// 开关自动滚动（程序自己合成滚轮，用户不用手滚）。
    ToggleAuto,
}

/// 面板每帧需要的输入（由宿主从会话状态里取好再传进来，避免面板持有锁）。
pub struct ScrollPanelInput<'a> {
    /// 当前长图的像素尺寸（按用户看到的朝向）。
    pub size: Size,
    /// 当前长图在“长度上限轴”上的实际长度：纵向拼时是高度，横向拼时是宽度。
    /// 不能固定取 `size.h`，否则横向长图已经封顶时进度条和警示还在看原始选区高度。
    pub length: u32,
    /// 已采集的总帧数。
    pub frames: u32,
    /// 当前判定的滚动方向（`纵向` / `横向`）：用户滚哪边，程序就往哪边拼。
    pub axis: &'a str,
    /// 当前状态文本。
    pub status: &'a str,
    /// 采集是否已暂停。
    pub paused: bool,
    /// 自动滚动是否开着（面板据此显示状态）。
    pub auto: bool,
    /// 配置中的长图长度上限（像素）。
    pub max_height: u32,
    /// 有新预览时自增；面板据此决定是否重建纹理。
    pub preview_generation: u64,
    /// 缩略长图；`None` 表示还没有可显示的内容。
    pub preview: Option<&'a cuter_core::frame::Frame>,
}

/// 测试用：记录真实渲染出来的控件矩形，便于 headless 验证布局不越界/不重叠。
#[cfg(test)]
#[derive(Clone, Debug, Default)]
struct ScrollLayoutSnapshot {
    panel: Option<egui::Rect>,
    title: Option<egui::Rect>,
    chips: Vec<egui::Rect>,
    auto_btn: Option<egui::Rect>,
    cancel_btn: Option<egui::Rect>,
    finish_btn: Option<egui::Rect>,
    pause_btn: Option<egui::Rect>,
    two_row_header: bool,
}

/// 滚动截屏控制面板。
pub struct ScrollPanel {
    theme: Theme,
    texture: Option<egui::TextureHandle>,
    /// 已经上传过的预览代号，避免每帧重传纹理。
    uploaded_generation: u64,
    #[cfg(test)]
    layout: ScrollLayoutSnapshot,
}

/// 底板内边距（设计稿：16）。
const PAD: i8 = 16;
/// 预览框与底部状态区的圆角（设计稿：预览 8）。
const CORNER_BOX: u8 = 8;
/// 标题、胶囊与按钮之间的水平间距。
const HEADER_GAP: f32 = metrics::SPACE_2;
/// 标题文字的字体（与设计稿一致）。
const TITLE_SIZE: f32 = metrics::TEXT_TITLE_2;
const LABEL_SIZE: f32 = metrics::TEXT_LABEL;
const CHIP_PAD_X: f32 = 8.0;
const CHIP_PAD_Y: f32 = 3.0;
const OUTLINE_BUTTON_PAD_X: f32 = 12.0;
const PRIMARY_BUTTON_PAD_X: f32 = 15.0;
const TEXT_BUTTON_PAD_X: f32 = 8.0;
/// 顶栏两行布局的判宽容差（避免浮点测量误差把刚好放下的顶栏挤成两行）。
const HEADER_BREAK_TOLERANCE: f32 = 0.5;
/// 底板描边宽度与向内收缩量（画在窗口最外层）。
const BORDER_WIDTH: f32 = 1.0;
const BORDER_INSET: f32 = 0.5;
/// 底部预留高度：有进度条时多留一行，没有预览时还要放两行提示。
const BOTTOM_HEIGHT_WITH_PROGRESS: f32 = 92.0;
const BOTTOM_HEIGHT: f32 = 72.0;
const NO_PREVIEW_HINT_HEIGHT: f32 = 48.0;
/// 预览区最小高度，以及预览图内缩 / 圆角 / 最小可绘制边 / 最小宽高比。
const MIN_PREVIEW_HEIGHT: f32 = 72.0;
const PREVIEW_INSET: f32 = 4.0;
const PREVIEW_IMAGE_RADIUS: u8 = 4;
const MIN_PREVIEW_SIDE: f32 = 8.0;
const MIN_PREVIEW_ASPECT: f32 = 0.001;
/// 预览框底部「已达上限」提示距底边的距离。
const PREVIEW_CAP_TEXT_BOTTOM_OFFSET: f32 = 10.0;

/// 暂停按钮要画的图案：运行中显示「暂停」两条竖杠，暂停中显示「继续」三角。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PauseFace {
    Running,
    Paused,
}

/// 顶栏右侧动作按钮的文案与强调色。
struct ActionLabels<'a> {
    auto_text: &'a str,
    auto_color: Color32,
    cancel_text: &'a str,
}

/// 顶栏在本帧的文案与测量结果。
struct HeaderLayout {
    title: &'static str,
    meta: Vec<String>,
    auto_text: &'static str,
    auto_color: Color32,
    cancel_text: &'static str,
    left_w: f32,
    right_w: f32,
    two_row_header: bool,
}

impl HeaderLayout {
    fn measure(ui: &egui::Ui, theme: &Theme, input: &ScrollPanelInput<'_>) -> Self {
        let title = tr!("滚动截屏");
        let frames_text = fill!(tr!("{} 帧"), input.frames);
        let size_text = (input.size.w > 0 && input.size.h > 0)
            .then(|| fill!(tr!("{} × {}"), input.size.w, input.size.h));
        let axis_text = axis_chip(input.axis).to_owned();
        let mut meta = vec![frames_text];
        if let Some(text) = size_text {
            meta.push(text);
        }
        meta.push(axis_text);

        let auto_text = if input.auto {
            tr!("自动滚动：开 (A)")
        } else {
            tr!("自动滚动：关 (A)")
        };
        let auto_color = if input.auto {
            theme.accent
        } else {
            theme.on_surface_dim
        };
        let cancel_text = tr!("取消");
        let gap = HEADER_GAP;
        let meta_width = meta.iter().map(|text| chip_width(ui, text)).sum::<f32>()
            + gap * meta.len().saturating_sub(1) as f32;
        let left_w = title_width(ui, title) + gap + meta_width;
        let right_w =
            text_button_width(ui, auto_text) + gap + outline_button_width(ui, cancel_text);
        let row_gap = metrics::SPACE_3;
        let two_row_header =
            left_w + row_gap + right_w > ui.available_width() + HEADER_BREAK_TOLERANCE;
        Self {
            title,
            meta,
            auto_text,
            auto_color,
            cancel_text,
            left_w,
            right_w,
            two_row_header,
        }
    }

    fn action_labels(&self) -> ActionLabels<'_> {
        ActionLabels {
            auto_text: self.auto_text,
            auto_color: self.auto_color,
            cancel_text: self.cancel_text,
        }
    }
}

/// 顶栏右侧两个按钮的测量矩形与最终动作（取消优先于自动滚动）。
struct ActionPairResult {
    #[cfg(test)]
    auto_rect: egui::Rect,
    #[cfg(test)]
    cancel_rect: egui::Rect,
    action: Option<ScrollAction>,
}

impl ScrollPanel {
    /// 使用指定主题创建滚动截屏控制面板。
    #[must_use]
    pub fn new(theme: Theme) -> Self {
        Self {
            theme,
            texture: None,
            uploaded_generation: u64::MAX,
            #[cfg(test)]
            layout: ScrollLayoutSnapshot::default(),
        }
    }

    /// 每帧绘制。返回本帧发生的动作。
    pub fn ui(&mut self, ui: &mut egui::Ui, input: &ScrollPanelInput<'_>) -> Option<ScrollAction> {
        let mut action = keyboard_action(ui);
        let theme = self.theme;

        // 底板：1px 描边画在窗口边缘，内容整体缩进 PAD
        let outer = ui.max_rect();
        #[cfg(test)]
        {
            self.layout = ScrollLayoutSnapshot {
                panel: Some(outer),
                ..ScrollLayoutSnapshot::default()
            };
        }
        egui::Frame::new()
            .inner_margin(Margin::same(PAD))
            .show(ui, |ui| {
                self.header(ui, input, &mut action);
                ui.add_space(metrics::SPACE_3);
                self.preview_area(ui, input);
                self.progress_area(ui, input);
                ui.add_space(metrics::SPACE_2);
                self.footer(ui, input, &mut action);
            });

        // 底板描边（画在最外层，压住内容边缘）
        ui.painter().rect_stroke(
            outer.shrink(BORDER_INSET),
            CornerRadius::ZERO,
            Stroke::new(BORDER_WIDTH, theme.outline),
            StrokeKind::Inside,
        );

        action
    }

    /// 顶栏：用真实字体测量决定单行/两行，而不是按字符数猜宽度。
    fn header(
        &mut self,
        ui: &mut egui::Ui,
        input: &ScrollPanelInput<'_>,
        action: &mut Option<ScrollAction>,
    ) {
        let theme = self.theme;
        let layout = HeaderLayout::measure(ui, &theme, input);
        #[cfg(test)]
        {
            self.layout.two_row_header = layout.two_row_header;
        }
        if layout.two_row_header {
            self.two_row_header(ui, &layout, action);
        } else {
            self.single_row_header(ui, &layout, action);
        }
    }

    /// 两行布局：第一行标题 + 全部胶囊，第二行自动滚动 + 取消整组右对齐。
    fn two_row_header(
        &mut self,
        ui: &mut egui::Ui,
        layout: &HeaderLayout,
        action: &mut Option<ScrollAction>,
    ) {
        let theme = self.theme;
        let row_width = ui.available_width();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let (_title_rect, _chip_rects) = meta_row(ui, &theme, layout.title, &layout.meta);
            #[cfg(test)]
            {
                self.layout.title = Some(_title_rect);
                self.layout.chips = _chip_rects;
            }
        });
        let leading = (row_width - layout.right_w).max(0.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.add_space(leading);
            let pair = action_pair(ui, &theme, &layout.action_labels());
            #[cfg(test)]
            {
                self.layout.auto_btn = Some(pair.auto_rect);
                self.layout.cancel_btn = Some(pair.cancel_rect);
            }
            if let Some(clicked) = pair.action {
                *action = Some(clicked);
            }
        });
    }

    /// 宽布局：标题/胶囊在左，自动滚动/取消靠右，同一行且不挤压。
    fn single_row_header(
        &mut self,
        ui: &mut egui::Ui,
        layout: &HeaderLayout,
        action: &mut Option<ScrollAction>,
    ) {
        let theme = self.theme;
        let remaining = (ui.available_width() - layout.left_w - layout.right_w).max(0.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let (_title_rect, _chip_rects) = meta_row(ui, &theme, layout.title, &layout.meta);
            ui.add_space(remaining);
            let pair = action_pair(ui, &theme, &layout.action_labels());
            #[cfg(test)]
            {
                self.layout.title = Some(_title_rect);
                self.layout.chips = _chip_rects;
                self.layout.auto_btn = Some(pair.auto_rect);
                self.layout.cancel_btn = Some(pair.cancel_rect);
            }
            if let Some(clicked) = pair.action {
                *action = Some(clicked);
            }
        });
    }

    /// 中间：拼接预览；没有内容时退化成两行提示文案。
    fn preview_area(&mut self, ui: &mut egui::Ui, input: &ScrollPanelInput<'_>) {
        let theme = self.theme;
        let has_preview = input.preview.is_some();
        // 底部那块要几行：状态行 + 快捷键行 + 按钮（+ 进度条），给足余量再让预览吃剩下的。
        // 余量给少了的表现很隐蔽：状态行与「完成」按钮会被挤到窗口外面半行。
        let bottom_h = if input.max_height > 0 {
            BOTTOM_HEIGHT_WITH_PROGRESS
        } else {
            BOTTOM_HEIGHT
        };
        let hints_h = if has_preview {
            0.0
        } else {
            NO_PREVIEW_HINT_HEIGHT
        };
        let box_h = (ui.available_height() - bottom_h - hints_h).max(MIN_PREVIEW_HEIGHT);
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), box_h), egui::Sense::hover());
        self.preview_box(ui, rect, input);
        if has_preview {
            return;
        }
        ui.add_space(metrics::SPACE_2);
        ui.label(
            RichText::new(tr!("请在要截取的窗口里正常滚动，我会自动把新内容拼到下面"))
                .size(metrics::TEXT_LABEL)
                .color(theme.on_surface_dim),
        );
        ui.label(
            RichText::new(tr!("长度到上限时会提示「新的滚动内容不会被再追加」"))
                .size(metrics::TEXT_CAPTION)
                .color(theme.on_surface_faint),
        );
    }

    /// 长截图进度：已拼高度 / 长度上限；上限为 0 时不画，免得空占一行。
    fn progress_area(&self, ui: &mut egui::Ui, input: &ScrollPanelInput<'_>) {
        if input.max_height == 0 {
            return;
        }
        ui.add_space(metrics::SPACE_2);
        progress_bar(
            ui,
            &self.theme,
            progress_ratio(input.length, input.max_height),
        );
    }

    /// 底部：状态行 + 键盘提示（左）与唯一的实心按钮（右）。
    ///
    /// 不能用 Layout::bottom_up 包一层：它在「当前光标」处再自下而上排，
    /// 而这里光标已经在窗口底部，结果是整块被推到窗口外面（真机截图里
    /// 「完成 (Enter)」只剩半颗）。普通自上而下排，高度靠上面的预留保证。
    fn footer(
        &mut self,
        ui: &mut egui::Ui,
        input: &ScrollPanelInput<'_>,
        action: &mut Option<ScrollAction>,
    ) {
        let theme = self.theme;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(status_text(input))
                        .size(metrics::TEXT_CAPTION)
                        .color(status_color(input, &theme)),
                );
                ui.label(
                    RichText::new(tr!("回车完成 · 空格暂停/继续 · Esc 取消"))
                        .size(metrics::TEXT_CAPTION)
                        .color(theme.on_surface_faint),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (finish_clicked, _finish_rect) =
                    primary_button(ui, &theme, tr!("完成 (Enter)"));
                if finish_clicked {
                    *action = Some(ScrollAction::Finish);
                }
                let face = if input.paused {
                    PauseFace::Paused
                } else {
                    PauseFace::Running
                };
                let (pause_clicked, _pause_rect) = pause_button(ui, &theme, face);
                if pause_clicked {
                    *action = Some(ScrollAction::TogglePause);
                }
                #[cfg(test)]
                {
                    self.layout.finish_btn = Some(_finish_rect);
                    self.layout.pause_btn = Some(_pause_rect);
                }
            });
        });
    }

    /// 中间的预览框：底色 + 等比缩放的缩略图 + 上限提示。
    fn preview_box(&mut self, ui: &mut egui::Ui, rect: egui::Rect, input: &ScrollPanelInput<'_>) {
        let theme = self.theme;
        let painter = ui.painter_at(rect);
        painter.rect(
            rect,
            CornerRadius::same(CORNER_BOX),
            theme.surface_sunken,
            Stroke::new(1.0, theme.outline),
            StrokeKind::Inside,
        );

        let Some(preview) = input.preview else {
            return;
        };
        if preview.width() == 0 || preview.height() == 0 {
            return;
        }
        self.sync_preview_texture(ui, preview, input.preview_generation);
        let Some(target) = preview_target(rect, preview) else {
            return;
        };
        if let Some(texture) = &self.texture {
            painter.image(
                texture.id(),
                target,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        painter.rect_stroke(
            target,
            CornerRadius::same(PREVIEW_IMAGE_RADIUS),
            Stroke::new(1.0, theme.outline),
            StrokeKind::Inside,
        );
        paint_length_cap(&painter, rect, input, &theme);
    }

    /// 纹理只在预览代号变化时重传。
    fn sync_preview_texture(
        &mut self,
        ui: &egui::Ui,
        preview: &cuter_core::frame::Frame,
        generation: u64,
    ) {
        if generation == self.uploaded_generation {
            return;
        }
        let image = frame_to_color_image(preview);
        match &mut self.texture {
            Some(handle) => handle.set(image, egui::TextureOptions::LINEAR),
            None => {
                self.texture = Some(ui.ctx().load_texture(
                    "cuter-scroll-preview",
                    image,
                    egui::TextureOptions::LINEAR,
                ));
            }
        }
        self.uploaded_generation = generation;
    }
}

/// 键盘出口：这个窗口是「采集进行中」的唯一出口，用户不该被迫去精准点按钮。
/// 面板里没有任何文本输入框，所以这几个键不会和输入冲突。
fn keyboard_action(ui: &egui::Ui) -> Option<ScrollAction> {
    let (enter, escape, space, auto_key) = ui.input(|i| {
        (
            i.key_pressed(egui::Key::Enter),
            i.key_pressed(egui::Key::Escape),
            i.key_pressed(egui::Key::Space),
            i.key_pressed(egui::Key::A),
        )
    });
    if escape {
        Some(ScrollAction::Cancel)
    } else if auto_key {
        Some(ScrollAction::ToggleAuto)
    } else if enter {
        Some(ScrollAction::Finish)
    } else if space {
        Some(ScrollAction::TogglePause)
    } else {
        None
    }
}

/// 缩放：铺满宽度、高度按比例；两者取更紧的那个约束。
fn preview_target(rect: egui::Rect, preview: &cuter_core::frame::Frame) -> Option<egui::Rect> {
    let inner = rect.shrink(PREVIEW_INSET);
    if inner.width() <= MIN_PREVIEW_SIDE || inner.height() <= MIN_PREVIEW_SIDE {
        return None;
    }
    let aspect = preview.height() as f32 / preview.width() as f32;
    let width = inner
        .width()
        .min(inner.height() / aspect.max(MIN_PREVIEW_ASPECT));
    Some(egui::Rect::from_center_size(
        inner.center(),
        Vec2::new(width, width * aspect),
    ))
}

/// 标出长度上限的位置，让用户知道什么时候会被截断。
fn paint_length_cap(
    painter: &egui::Painter,
    rect: egui::Rect,
    input: &ScrollPanelInput<'_>,
    theme: &Theme,
) {
    if input.max_height == 0 || input.length < input.max_height {
        return;
    }
    painter.text(
        egui::pos2(
            rect.center().x,
            rect.bottom() - PREVIEW_CAP_TEXT_BOTTOM_OFFSET,
        ),
        Align2::CENTER_BOTTOM,
        tr!("已达长度上限，新的滚动内容不会再被追加"),
        egui::FontId::proportional(metrics::TEXT_CAPTION),
        theme.danger,
    );
}

/// 控制面板窗口标题。
/// 窗口标题。跟着界面语言走，所以是个函数而不是常量。
#[must_use]
pub fn window_title() -> &'static str {
    tr!("Cuter 滚动截屏")
}

/// 底栏那行状态字：优先说「正在发生什么」，其次才回落到宿主给的会话状态。
fn status_text(input: &ScrollPanelInput<'_>) -> String {
    if input.paused {
        return tr!("已暂停 · 空格继续").to_owned();
    }
    if input.max_height > 0 && input.length >= input.max_height {
        return tr!("已达长度上限，新的滚动内容不会被再追加").to_owned();
    }
    if input.auto {
        return tr!("正在自动滚动…按 A 停下").to_owned();
    }
    if input.status.is_empty() || input.frames == 0 {
        return tr!("等待第一帧…").to_owned();
    }
    input.status.to_owned()
}

/// 状态字的颜色：只有「暂停」和「到上限」值得用彩色，其余走暗色不抢主角。
fn status_color(input: &ScrollPanelInput<'_>, theme: &Theme) -> Color32 {
    if input.max_height > 0 && input.length >= input.max_height {
        theme.danger
    } else if input.paused {
        theme.accent
    } else {
        theme.on_surface_dim
    }
}

/// 方向胶囊的短名：面板上只有一格宽，写成「竖滚 / 横滚」。
fn axis_chip(axis: &str) -> &str {
    match axis {
        "纵向" => tr!("竖滚"),
        "横向" => tr!("横滚"),
        other => other,
    }
}

/// 长截图进度：已拼高度相对长度上限的比例。上限为 0 表示没设上限，没有进度可谈。
fn progress_ratio(height: u32, max_height: u32) -> f32 {
    if max_height == 0 {
        return 0.0;
    }
    (height as f32 / max_height as f32).clamp(0.0, 1.0)
}

/// 一条 4px 高的进度轨：轨道用 `outline`，已拼的部分用 `accent`。
/// 比例很小时也留一个 4px 的小节，否则「已经开始了」这件事在屏幕上根本看不见。
fn progress_bar(ui: &mut egui::Ui, theme: &Theme, ratio: f32) {
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 4.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(2), theme.outline);
    if ratio > 0.0 {
        let width = (rect.width() * ratio).max(4.0);
        painter.rect_filled(
            egui::Rect::from_min_size(rect.min, Vec2::new(width, rect.height())),
            CornerRadius::same(2),
            theme.accent,
        );
    }
}

/// 用 egui 真实字体布局测宽（不是 chars × 常量）。所有按钮/胶囊都走同一套测量，
/// 因此中文、英文以及用户安装的 CJK 回退字体宽度不同也不会算错。
fn text_size(ui: &egui::Ui, text: &str, font: egui::FontId) -> Vec2 {
    ui.painter()
        .layout_no_wrap(text.to_owned(), font, Color32::WHITE)
        .size()
}

fn title_width(ui: &egui::Ui, text: &str) -> f32 {
    text_size(ui, text, egui::FontId::proportional(TITLE_SIZE)).x
}

fn chip_width(ui: &egui::Ui, text: &str) -> f32 {
    text_size(ui, text, egui::FontId::proportional(LABEL_SIZE)).x + CHIP_PAD_X * 2.0
}

fn outline_button_width(ui: &egui::Ui, text: &str) -> f32 {
    (text_size(ui, text, egui::FontId::proportional(LABEL_SIZE)).x + OUTLINE_BUTTON_PAD_X * 2.0)
        .max(56.0)
}

fn primary_button_width(ui: &egui::Ui, text: &str) -> f32 {
    (text_size(ui, text, egui::FontId::proportional(LABEL_SIZE)).x + PRIMARY_BUTTON_PAD_X * 2.0)
        .max(72.0)
}

fn text_button_width(ui: &egui::Ui, text: &str) -> f32 {
    text_size(ui, text, egui::FontId::proportional(LABEL_SIZE)).x + TEXT_BUTTON_PAD_X * 2.0
}

fn title_label(ui: &mut egui::Ui, theme: &Theme, text: &str) -> egui::Rect {
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        egui::FontId::proportional(TITLE_SIZE),
        theme.on_surface,
    );
    let (rect, _) = ui.allocate_exact_size(galley.size(), egui::Sense::hover());
    ui.painter().galley(rect.min, galley, theme.on_surface);
    rect
}

/// 顶栏左组：标题 + 元信息胶囊。返回真实分配到的矩形（间距也由这里统一控制）。
fn meta_row(
    ui: &mut egui::Ui,
    theme: &Theme,
    title: &str,
    meta: &[String],
) -> (egui::Rect, Vec<egui::Rect>) {
    let title_rect = title_label(ui, theme, title);
    let mut chip_rects = Vec::with_capacity(meta.len());
    for text in meta {
        ui.add_space(HEADER_GAP);
        chip_rects.push(chip(ui, theme, text));
    }
    (title_rect, chip_rects)
}

/// 顶栏右组：自动滚动开关（文字按钮）+ 取消（描边按钮），从左到右排列。
fn action_pair(ui: &mut egui::Ui, theme: &Theme, labels: &ActionLabels<'_>) -> ActionPairResult {
    let (auto_clicked, _auto_rect) = text_button(ui, theme, labels.auto_text, labels.auto_color);
    ui.add_space(HEADER_GAP);
    let (cancel_clicked, _cancel_rect) = outline_button(ui, theme, labels.cancel_text);
    let action = if cancel_clicked {
        Some(ScrollAction::Cancel)
    } else if auto_clicked {
        Some(ScrollAction::ToggleAuto)
    } else {
        None
    };
    ActionPairResult {
        #[cfg(test)]
        auto_rect: _auto_rect,
        #[cfg(test)]
        cancel_rect: _cancel_rect,
        action,
    }
}

/// 顶栏上的元信息胶囊（和 OCR 面板、历史面板、设置页同一套观感）。
fn chip(ui: &mut egui::Ui, theme: &Theme, text: &str) -> egui::Rect {
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        egui::FontId::proportional(LABEL_SIZE),
        theme.on_surface_dim,
    );
    let padding = Vec2::new(CHIP_PAD_X, CHIP_PAD_Y);
    let (rect, _) = ui.allocate_exact_size(galley.size() + padding * 2.0, egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(6), theme.label_bg);
    ui.painter()
        .galley(rect.min + padding, galley, theme.on_surface_dim);
    rect
}

/// 描边按钮（次要动作：「取消」）。返回 `(是否点击, 实际命中矩形)`。
fn outline_button(ui: &mut egui::Ui, theme: &Theme, text: &str) -> (bool, egui::Rect) {
    let width = outline_button_width(ui, text);
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        egui::FontId::proportional(LABEL_SIZE),
        theme.on_surface,
    );
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 28.0), egui::Sense::click());
    let fill = if response.hovered() {
        theme.surface_hover
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(metrics::CORNER_BUTTON),
        fill,
        Stroke::new(1.0, theme.outline),
        StrokeKind::Inside,
    );
    let text_pos = Pos2::new(
        rect.center().x - galley.size().x / 2.0,
        rect.center().y - galley.size().y / 2.0,
    );
    ui.painter().galley(text_pos, galley, theme.on_surface);
    (response.clicked(), rect)
}

/// 实心强调按钮：这一屏里只应该有「完成」一个。
fn primary_button(ui: &mut egui::Ui, theme: &Theme, text: &str) -> (bool, egui::Rect) {
    let width = primary_button_width(ui, text);
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        egui::FontId::proportional(LABEL_SIZE),
        Color32::WHITE,
    );
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 30.0), egui::Sense::click());
    let fill = if response.hovered() {
        theme.accent_hover
    } else {
        theme.accent
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(metrics::CORNER_BUTTON),
        fill,
        Stroke::NONE,
        StrokeKind::Inside,
    );
    let text_pos = Pos2::new(
        rect.center().x - galley.size().x / 2.0,
        rect.center().y - galley.size().y / 2.0,
    );
    ui.painter().galley(text_pos, galley, Color32::WHITE);
    (response.clicked(), rect)
}

/// 暂停/继续按钮。用矢量图标而不是文案，避免新增只在当前语言可用的字符串；
/// 与全局 Space 快捷键走同一个 [`ScrollAction::TogglePause`]。
fn pause_button(ui: &mut egui::Ui, theme: &Theme, face: PauseFace) -> (bool, egui::Rect) {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(42.0, 30.0), egui::Sense::click());
    let fill = if response.hovered() {
        theme.surface_hover
    } else {
        Color32::TRANSPARENT
    };
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(metrics::CORNER_BUTTON),
        fill,
        Stroke::new(1.0, theme.outline),
        StrokeKind::Inside,
    );
    let paused = face == PauseFace::Paused;
    let color = if paused {
        theme.accent
    } else {
        theme.on_surface
    };
    let center = rect.center();
    if paused {
        // 继续：向右的三角。面积很小，但矢量绘制不受字体缺字影响。
        painter.add(egui::Shape::convex_polygon(
            vec![
                egui::pos2(center.x - 4.0, center.y - 6.0),
                egui::pos2(center.x + 6.0, center.y),
                egui::pos2(center.x - 4.0, center.y + 6.0),
            ],
            color,
            Stroke::NONE,
        ));
    } else {
        // 暂停：两条竖杠。
        for offset in [-3.5, 3.5] {
            painter.rect_filled(
                egui::Rect::from_center_size(
                    egui::pos2(center.x + offset, center.y),
                    Vec2::new(3.0, 12.0),
                ),
                CornerRadius::same(1),
                color,
            );
        }
    }
    (response.clicked(), rect)
}

/// 只留文字的开关（「自动滚动：开 (A)」）：hover 时给一层很淡的底。
fn text_button(ui: &mut egui::Ui, theme: &Theme, text: &str, color: Color32) -> (bool, egui::Rect) {
    let width = text_button_width(ui, text);
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        egui::FontId::proportional(LABEL_SIZE),
        color,
    );
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 24.0), egui::Sense::click());
    if response.hovered() {
        ui.painter().rect(
            rect,
            CornerRadius::same(metrics::CORNER_INPUT),
            theme.surface_hover,
            Stroke::NONE,
            StrokeKind::Inside,
        );
    }
    let text_pos = Pos2::new(
        rect.center().x - galley.size().x / 2.0,
        rect.center().y - galley.size().y / 2.0,
    );
    ui.painter().galley(text_pos, galley, color);
    (response.clicked(), rect)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_starts_without_a_texture() {
        let panel = ScrollPanel::new(Theme::dark());
        assert!(panel.texture.is_none());
        assert_eq!(panel.uploaded_generation, u64::MAX, "首帧必须触发一次上传");
    }

    #[test]
    fn window_title_is_specific() {
        // 宿主靠标题找窗口、探针也靠它做断言，别改成一个含糊的名字
        assert!(window_title().contains("Cuter"));
    }

    #[test]
    fn the_axis_chip_is_short() {
        // 顶栏只有一格宽，方向得用短名（宿主传进来的仍是「纵向 / 横向」）
        assert_eq!(axis_chip("纵向"), "竖滚");
        assert_eq!(axis_chip("横向"), "横滚");
        assert_eq!(axis_chip("别的"), "别的", "不认识的方向原样显示");
    }

    /// 在一个真实的 egui 上下文里跑一帧，注入按键，看面板吐出什么动作。
    fn drive(panel: &mut ScrollPanel, key: Option<egui::Key>) -> Option<ScrollAction> {
        let ctx = egui::Context::default();
        let mut input = egui::RawInput::default();
        if let Some(key) = key {
            input.events.push(egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            });
        }
        let mut action = None;
        let preview = cuter_core::frame::Frame::new(Size::new(4, 40));
        let panel_input = ScrollPanelInput {
            axis: "纵向",
            size: Size::new(4, 40),
            length: 40,
            frames: 3,
            status: tr!("已拼接"),
            paused: false,
            auto: false,
            max_height: 1000,
            preview_generation: 1,
            preview: Some(&preview),
        };
        // 纹理增量没人消费（测试里没有渲染后端），显式丢弃，否则 epaint 会在 drop 时 panic
        ctx.run_ui(input, |ui| {
            action = panel.ui(ui, &panel_input);
        })
        .drop_without_applying_deltas();
        action
    }

    #[test]
    fn enter_finishes_space_toggles_pause_and_escape_cancels() {
        // 采集期间唯一的出口就是这个窗口，键盘必须能用
        let mut panel = ScrollPanel::new(Theme::dark());
        assert_eq!(
            drive(&mut panel, Some(egui::Key::Enter)),
            Some(ScrollAction::Finish)
        );
        assert_eq!(
            drive(&mut panel, Some(egui::Key::Escape)),
            Some(ScrollAction::Cancel)
        );
        assert_eq!(
            drive(&mut panel, Some(egui::Key::Space)),
            Some(ScrollAction::TogglePause),
            "空格必须暂停/继续，不能把未完成的长图直接交付"
        );
        assert_eq!(
            drive(&mut panel, Some(egui::Key::A)),
            Some(ScrollAction::ToggleAuto)
        );
    }

    #[test]
    fn no_key_means_no_action() {
        let mut panel = ScrollPanel::new(Theme::dark());
        assert_eq!(drive(&mut panel, None), None);
    }

    struct RestoreChineseLanguage;
    impl Drop for RestoreChineseLanguage {
        fn drop(&mut self) {
            crate::i18n::set_language(crate::i18n::Language::ZhCn);
        }
    }

    fn render_panel_at(
        panel: &mut ScrollPanel,
        input: &ScrollPanelInput<'_>,
        screen: egui::Rect,
    ) -> Option<ScrollAction> {
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        let mut action = None;
        ctx.run_ui(raw, |ui| {
            action = panel.ui(ui, input);
        })
        .drop_without_applying_deltas();
        action
    }

    fn assert_header_layout(language: crate::i18n::Language) {
        let preview = cuter_core::frame::Frame::new(Size::new(16, 80));
        // 大号帧数/尺寸/横向 + 自动滚动开启：顶栏最长的一类真实状态。
        let input = ScrollPanelInput {
            size: Size::new(1280, 720),
            length: 12000,
            frames: 12345,
            axis: "横向",
            status: "已拼接",
            paused: false,
            auto: true,
            max_height: 20000,
            preview_generation: 1,
            preview: Some(&preview),
        };
        let mut panel = ScrollPanel::new(Theme::dark());
        let _ = render_panel_at(
            &mut panel,
            &input,
            egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(500.0, 420.0)),
        );

        let layout = &panel.layout;
        let panel_rect = layout.panel.expect("应记录面板矩形");
        let title = layout.title.expect("应记录标题矩形");
        let auto = layout.auto_btn.expect("应记录自动滚动按钮矩形");
        let cancel = layout.cancel_btn.expect("应记录取消按钮矩形");
        let finish = layout.finish_btn.expect("应记录完成按钮矩形");
        let pause = layout.pause_btn.expect("应记录暂停按钮矩形");
        assert!(!layout.chips.is_empty(), "状态胶囊必须实际绘制");
        if matches!(language, crate::i18n::Language::EnUs) {
            assert!(
                layout.two_row_header,
                "500pt 宽下英文顶栏放不下一行时必须自适应为两行"
            );
        }

        let mut rects = vec![title, auto, cancel, finish, pause];
        rects.extend(layout.chips.iter().copied());
        for rect in &rects {
            assert!(
                panel_rect.contains_rect(*rect),
                "{language:?} 控件 {rect:?} 超出面板 {panel_rect:?}"
            );
        }
        for (index, a) in rects.iter().enumerate() {
            for b in &rects[index + 1..] {
                assert!(!a.intersects(*b), "{language:?} 控件重叠：{a:?} 与 {b:?}");
            }
        }
    }

    /// 语言是进程级全局变量；在独立子进程里跑，避免和并行测试互相踩。
    /// 普通全量运行（没有环境变量）时本入口直接返回；由下面的父测试带变量调用。
    #[test]
    fn isolated_header_layout_probe() {
        let Some(value) = std::env::var_os("CUTER_HEADER_LAYOUT_PROBE") else {
            return;
        };
        let _restore = RestoreChineseLanguage;
        let language = if value == "en" {
            crate::i18n::Language::EnUs
        } else {
            crate::i18n::Language::ZhCn
        };
        crate::i18n::set_language(language);
        assert_header_layout(language);
    }

    #[test]
    fn header_controls_fit_and_do_not_overlap_in_english_and_chinese() {
        let exe = std::env::current_exe().expect("应能取到当前测试可执行文件");
        for language in ["zh", "en"] {
            let output = std::process::Command::new(&exe)
                .arg("scroll_panel::tests::isolated_header_layout_probe")
                .arg("--exact")
                .arg("--nocapture")
                .arg("--test-threads=1")
                .env("CUTER_HEADER_LAYOUT_PROBE", language)
                .output()
                .expect("应能启动隔离的语言布局测试进程");
            assert!(
                output.status.success(),
                "{language} 顶栏布局断言失败：\nstdout:\n{}\nstderr:\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    /// 底栏状态字：把「正在发生什么」排在宿主状态之前。
    fn status_of(paused: bool, auto: bool, frames: u32, size_h: u32, max: u32) -> String {
        let input = ScrollPanelInput {
            size: Size::new(4, size_h),
            length: size_h,
            frames,
            axis: "纵向",
            status: "已拼接",
            paused,
            auto,
            max_height: max,
            preview_generation: 0,
            preview: None,
        };
        status_text(&input)
    }

    #[test]
    fn the_status_line_tells_what_is_happening() {
        assert_eq!(
            status_of(true, false, 3, 40, 1000),
            tr!("已暂停 · 空格继续")
        );
        assert_eq!(
            status_of(false, true, 3, 40, 1000),
            tr!("正在自动滚动…按 A 停下")
        );
        assert_eq!(
            status_of(false, false, 3, 1000, 1000),
            tr!("已达长度上限，新的滚动内容不会被再追加")
        );
        assert_eq!(status_of(false, false, 0, 0, 1000), tr!("等待第一帧…"));
        assert_eq!(status_of(false, false, 3, 40, 1000), "已拼接");
    }

    #[test]
    fn the_status_color_does_not_shout() {
        let theme = Theme::dark();
        let input = ScrollPanelInput {
            size: Size::new(4, 40),
            length: 40,
            frames: 3,
            axis: "纵向",
            status: "已拼接",
            paused: false,
            auto: false,
            max_height: 1000,
            preview_generation: 0,
            preview: None,
        };
        assert_eq!(status_color(&input, &theme), theme.on_surface_dim);
        let paused = ScrollPanelInput {
            paused: true,
            ..input
        };
        assert_eq!(status_color(&paused, &theme), theme.accent);
        let capped = ScrollPanelInput {
            size: Size::new(4, 1000),
            length: 1000,
            max_height: 1000,
            ..paused
        };
        assert_eq!(status_color(&capped, &theme), theme.danger);
    }

    #[test]
    fn the_progress_bar_reads_the_length_cap() {
        // 没设上限 = 没有进度可谈
        assert_eq!(progress_ratio(400, 0), 0.0);
        assert_eq!(progress_ratio(0, 8000), 0.0);
        assert_eq!(progress_ratio(2000, 8000), 0.25);
        // 到顶与超过都夹在 1.0（上限是「不再追加」的判据，不是硬约束）
        assert_eq!(progress_ratio(8000, 8000), 1.0);
        assert_eq!(progress_ratio(9000, 8000), 1.0);
    }

    #[test]
    fn horizontal_stitch_checks_length_on_width_not_selection_height() {
        let theme = Theme::dark();
        let input = ScrollPanelInput {
            size: Size::new(5000, 300),
            length: 5000,
            frames: 12,
            axis: "横向",
            status: "已拼接",
            paused: false,
            auto: false,
            max_height: 1000,
            preview_generation: 0,
            preview: None,
        };
        assert_eq!(progress_ratio(input.length, input.max_height), 1.0);
        assert_eq!(status_color(&input, &theme), theme.danger);
        assert!(status_text(&input).contains("上限"));

        // 同一张横向长图还在增长时，不能因为选区原高度 300 很小就永远显示“没封顶”。
        let growing = ScrollPanelInput {
            length: 300,
            ..input
        };
        assert_eq!(progress_ratio(growing.length, growing.max_height), 0.3);
        assert_eq!(status_color(&growing, &theme), theme.on_surface_dim);
        assert_eq!(status_text(&growing), "已拼接");
    }
}
