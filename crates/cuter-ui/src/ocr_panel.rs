//! OCR 识别结果面板。
//!
//! 布局刻意做成 **左图右文**：左边是最后一次框选的图，上面叠着识别出的文本块；
//! 右边是可编辑的识别文本。之所以要「可编辑」，是因为 OCR 必然会有错字——
//! 用户校对完再复制，比复制出来再去别处改要顺手得多。
//!
//! 交互约定：
//!
//! * 鼠标移到图上某个文本块 → 高亮该块；单击 → 复制**这一行**（取词场景最常用）；
//! * 右侧文本框可随意编辑，工具栏的「复制」复制的是**编辑后**的内容；
//! * 「复制并关闭」是最常用的出口，因此给它一个明显的位置。
//!
//! 尚未做：把光标在右侧文本里的位置反向映射回左侧的块（需要把字符偏移与
//! `TextBlock` 对齐，同类工具有这个效果）。这一版只做了「图 → 文本」方向的联动。

use crate::{fill, tr};

use egui::{Color32, CornerRadius, Sense, Stroke, StrokeKind, Vec2};

use crate::annotate::frame_to_color_image;
use crate::theme::Theme;
use cuter_core::frame::Frame;
use cuter_core::geom::Size;
use cuter_core::ocr::{OcrResult, PlainTextMode, TextBlock};

/// 面板上的动作。
#[derive(Clone, Debug, PartialEq)]
pub enum OcrAction {
    /// 复制编辑后的全部文本，面板保持打开。
    Copy,
    /// 复制并关闭面板。
    CopyAndClose,
    /// 直接关闭。
    Close,
    /// 复制某一个文本块（点击左侧图上的框，或右侧"逐行对照"里的一行）。
    CopyBlock(String),
    /// 用同一张图重新识别一次（设计稿底栏的「重新识别」）。
    Retry,
}

/// 右侧显示什么：可编辑全文 / 逐行对照。
///
/// **为什么要有"逐行对照"这个模式**：文字↔位置的双向联动只在"行号与文本块一一对应"
/// 时才成立。全文框是可编辑的（校对用），用户改两个字之后行号就对不上了，
/// 硬做联动只会指错地方。所以联动放在只读的列表模式里，两个模式各管一件事。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ViewMode {
    /// 可编辑全文（校对、整段复制）。
    #[default]
    Text,
    /// 逐行列表：鼠标在哪一行，图上就高亮哪个块，反过来也一样。
    Lines,
}

/// 预览图在左栏内允许放大的最大倍数。
const PREVIEW_MAX_SCALE: f32 = 4.0;
/// 面板内一次性提示保持的帧数。
const STATUS_FRAMES: u32 = 150;
/// 正文区域给底栏预留的高度与最小高度。
const BODY_BOTTOM_RESERVE: f32 = 80.0;
const MIN_BODY_HEIGHT: f32 = 80.0;
/// 左右两栏：左图占可用宽度的比例与允许宽度区间。
const LEFT_COLUMN_RATIO: f32 = 0.42;
const LEFT_COLUMN_MIN_WIDTH: f32 = 200.0;
const LEFT_COLUMN_MAX_WIDTH: f32 = 720.0;
/// 预览图上文本块的高亮底色与描边宽度。
const BLOCK_TINT_RED: u8 = 0;
const BLOCK_TINT_GREEN: u8 = 145;
const BLOCK_TINT_BLUE: u8 = 255;
const BLOCK_FILL_ALPHA_SELECTED: u8 = 85;
const BLOCK_FILL_ALPHA: u8 = 60;
const BLOCK_STROKE_WIDTH_ACTIVE: f32 = 2.0;
const BLOCK_STROKE_WIDTH: f32 = 1.0;
/// 文本块编号徽标：尺寸、圆角、字号与贴住预览区顶边的偏移。
const BADGE_WIDTH: f32 = 16.0;
const BADGE_HEIGHT: f32 = 14.0;
const BADGE_RADIUS: u8 = 3;
const BADGE_FONT_SIZE: f32 = 10.0;
const BADGE_ABOVE_ANCHOR: f32 = 14.0;
/// 悬停文本提示：字号、内边距、相对指针的偏移与圆角。
const TOOLTIP_FONT_SIZE: f32 = 12.0;
const TOOLTIP_PAD_X: f32 = 6.0;
const TOOLTIP_PAD_Y: f32 = 3.0;
const TOOLTIP_OFFSET: f32 = 14.0;
const TOOLTIP_RADIUS: u8 = 4;

/// 按左栏宽度等比缩放；小图最多放大到 [`PREVIEW_MAX_SCALE`]。
fn preview_scale(column_width: f32, image: Size) -> f32 {
    (column_width / image.w as f32).min(PREVIEW_MAX_SCALE)
}

/// 预览图实际占用的矩形尺寸。绘制、叠框和命中都必须用这一份尺寸。
fn preview_view_size(column_width: f32, image: Size) -> Vec2 {
    let scale = preview_scale(column_width, image);
    Vec2::new(image.w as f32 * scale, image.h as f32 * scale)
}

/// 一次 `L` 按键的上下文：谁在接收键盘输入、按下的修饰键、以及是否按下 `L`。
#[derive(Clone, Copy, Debug)]
struct LKeyInput {
    wants_keyboard_input: bool,
    modifiers: egui::Modifiers,
    pressed: bool,
}

/// `L` 只在没有控件使用键盘输入、且没有 Ctrl/Alt/Command 组合时切换视图。
/// 编辑全文时 `L` 是普通字符，不能被裸快捷键抢走。
fn l_toggles_view(press: LKeyInput) -> bool {
    press.pressed
        && !press.wants_keyboard_input
        && !press.modifiers.ctrl
        && !press.modifiers.command
        && !press.modifiers.alt
}

/// 文本块在预览图上的视觉状态：是否被指向、是否被选中。
#[derive(Clone, Copy, Debug)]
struct BlockVisual {
    hit: bool,
    chosen: bool,
}

impl BlockVisual {
    fn emphasized(self) -> bool {
        self.hit || self.chosen
    }
}

/// 预览图的屏幕几何：分配到的矩形与图片像素到屏幕的缩放。
#[derive(Clone, Copy, Debug)]
struct PreviewGeometry {
    rect: egui::Rect,
    scale: f32,
}

impl PreviewGeometry {
    fn to_screen(self, p: cuter_core::geom::Point) -> egui::Pos2 {
        egui::pos2(
            self.rect.min.x + p.x as f32 * self.scale,
            self.rect.min.y + p.y as f32 * self.scale,
        )
    }
}

/// 视图切换按钮的选中态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModeButtonState {
    Active,
    Inactive,
}

/// 底栏显示的行数与耗时。
#[derive(Clone, Copy, Debug)]
struct OcrSummary {
    lines: usize,
    elapsed_ms: u64,
}

/// 逐行列表点击“复制”或按 Ctrl+C 时复制的内容。
///
/// 列表行显示的是 `trim()` 后的文本；剪贴板也必须是同一份，否则 OCR 块自带的
/// 首尾空白/换行会在粘贴时悄悄多出来。纯文本全文模式同样会逐行 trim。
fn block_copy_text(block: &TextBlock) -> String {
    block.text.trim().to_owned()
}

/// 识别结果面板。
pub struct OcrPanel {
    frame: Frame,
    result: OcrResult,
    /// 可编辑的全文，初始值来自 OCR。
    text: String,
    /// 引擎实际使用的语言，显示在标题栏。
    language: String,
    texture: Option<egui::TextureHandle>,
    theme: Theme,
    /// 鼠标当前悬停的文本块序号（图上命中或列表行命中，见 [`Self::row_hover`]）。
    hovered: Option<usize>,
    /// 逐行列表里鼠标悬停的行。和 `hovered` 分开存是因为两边**绘制顺序不同**：
    /// 左栏先画、右栏后画，共用一个字段就会互相覆盖（0.1.48 之前正是如此，
    /// 每帧画框时读到的永远是刚被清掉的 `None`）。
    row_hover: Option<usize>,
    /// 被选中的文本块（点过之后保持高亮，另一侧会滚动到它）。
    selected: Option<usize>,
    /// 右侧视图模式。
    mode: ViewMode,
    /// 需要把选中的那一行滚进视野（置一次，用完清掉）。
    scroll_to_selected: bool,
    status: Option<String>,
    status_frames: u32,
}

impl OcrPanel {
    /// 构造结果面板。
    ///
    /// `mode` 来自 `config.ocr.paragraph` 映射（[`PlainTextMode::from_paragraph`]）：
    /// 按标点合并段落还是按识别块一行一块；它必须由调用方传进来，不能用 bool 位置参数。
    #[must_use]
    pub fn new(
        frame: Frame,
        result: OcrResult,
        language: impl Into<String>,
        mode: PlainTextMode,
        theme: Theme,
    ) -> Self {
        let text = result.plain_text(mode);
        Self {
            frame,
            result,
            text,
            language: language.into(),
            texture: None,
            theme,
            hovered: None,
            row_hover: None,
            selected: None,
            mode: ViewMode::default(),
            scroll_to_selected: false,
            status: None,
            status_frames: 0,
        }
    }

    /// 当前（可能已被用户编辑过的）全文。
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// 这一版识别用的那张图（「重新识别」要拿它再跑一遍）。
    #[must_use]
    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    /// 识别到的文本块数量。
    #[must_use]
    pub fn block_count(&self) -> usize {
        self.result.blocks.len()
    }

    /// 给面板一个一次性提示（例如「已复制」）。
    pub fn set_status(&mut self, text: impl Into<String>) {
        self.status = Some(text.into());
        self.status_frames = STATUS_FRAMES;
    }

    /// “复制全部”成功后宿主只更新主窗口状态，面板本身保持打开；这里在返回动作时
    /// 同步给面板内反馈，避免用户点了主按钮却看不到任何确认。
    fn set_copy_feedback(&mut self, action: &Option<OcrAction>) {
        if matches!(action, Some(OcrAction::Copy)) {
            self.set_status(tr!("已复制识别文本"));
        }
    }

    /// 切换右栏视图。离开逐行列表时清掉悬停残留，否则左图会一直高亮旧行。
    fn set_mode(&mut self, mode: ViewMode) {
        if self.mode != mode {
            self.row_hover = None;
        }
        self.mode = mode;
    }

    /// Ctrl+C 要复制的块：当前指针所在行优先（逐行列表行或左图命中块），
    /// 没有悬停时取最近选中的行。仅逐行模式使用，全文编辑时 Ctrl+C 留给 TextEdit。
    fn ctrl_c_block_index(&self) -> Option<usize> {
        if self.mode != ViewMode::Lines {
            return None;
        }
        [self.row_hover, self.hovered, self.selected]
            .into_iter()
            .flatten()
            .find(|&index| index < self.result.blocks.len())
    }

    fn texture(&mut self, ctx: &egui::Context) -> egui::TextureId {
        if self.texture.is_none() {
            let image = frame_to_color_image(&self.frame);
            self.texture =
                Some(ctx.load_texture("cuter-ocr-preview", image, egui::TextureOptions::LINEAR));
        }
        self.texture.as_ref().expect("刚刚写入过").id()
    }

    /// 面板级快捷键：Esc 关闭、Ctrl+Enter 复制并关闭、L 切换视图。
    ///
    /// 返回 `Some` 时调用方本帧应立即返回该动作；L 切换不打断本帧绘制。
    fn handle_shortcuts(&mut self, ui: &egui::Ui) -> Option<OcrAction> {
        // Esc 关闭：设计稿的标题栏上没有关闭按钮，靠窗口的 ✗ 或这个键
        if ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
            return Some(OcrAction::Close);
        }
        // Ctrl+Enter 复制并关闭：设计稿底栏只有「重新识别 / 复制全部」两个按钮，
        // 「复制完就走」这个常用出口改成快捷键，不占位置。
        if ui
            .ctx()
            .input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.command)
        {
            return Some(OcrAction::CopyAndClose);
        }
        // `L` 键切换视图：探针与键盘用户都不用去点那个小按钮。
        // 文本编辑正在接收键盘输入时，L 属于用户要输入的字符，不是快捷键。
        let wants_keyboard_input = ui.ctx().egui_wants_keyboard_input();
        if ui.ctx().input(|i| {
            l_toggles_view(LKeyInput {
                wants_keyboard_input,
                modifiers: i.modifiers,
                pressed: i.key_pressed(egui::Key::L),
            })
        }) {
            let next = match self.mode {
                ViewMode::Text => ViewMode::Lines,
                ViewMode::Lines => ViewMode::Text,
            };
            self.set_mode(next);
        }
        None
    }

    /// 一次性状态提示到期后清掉。
    fn tick_status(&mut self) {
        if self.status_frames == 0 {
            return;
        }
        self.status_frames -= 1;
        if self.status_frames == 0 {
            self.status = None;
        }
    }

    /// 每帧绘制面板。
    pub fn ui(&mut self, ui: &mut egui::Ui) -> Option<OcrAction> {
        if let Some(action) = self.handle_shortcuts(ui) {
            return Some(action);
        }
        self.tick_status();
        let mut action = None;

        // ---- 标题栏：标题 + 元信息胶囊，右侧是视图切换 ----
        self.title_bar(ui);
        ui.separator();

        if self.result.blocks.is_empty() {
            self.empty_body(ui);
            self.finish_frame(ui, &mut action);
            return action;
        }

        // ---- 左图右文 ----
        self.main_body(ui, &mut action);
        self.finish_frame(ui, &mut action);
        action
    }

    /// 顶栏：元信息胶囊 + 右侧状态与视图切换（窗口标题栏已有「Cuter 识别结果」，不重复大字）。
    fn title_bar(&mut self, ui: &mut egui::Ui) {
        let theme = self.theme;
        ui.horizontal(|ui| {
            chip_label(ui, &theme, &self.language);
            chip_label(ui, &theme, &fill!(tr!("{} 行"), self.result.blocks.len()));
            chip_label(ui, &theme, &format!("{} ms", self.result.elapsed_ms));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(status) = &self.status {
                    ui.label(egui::RichText::new(status).color(theme.accent).size(12.0));
                    ui.add_space(4.0);
                }
                let lines = self.mode == ViewMode::Lines;
                let lines_state = if lines {
                    ModeButtonState::Active
                } else {
                    ModeButtonState::Inactive
                };
                let text_state = if lines {
                    ModeButtonState::Inactive
                } else {
                    ModeButtonState::Active
                };
                if mode_button(ui, &theme, tr!("逐行对照 (L)"), lines_state).clicked() {
                    self.set_mode(ViewMode::Lines);
                }
                if mode_button(ui, &theme, tr!("编辑全文"), text_state).clicked() {
                    self.set_mode(ViewMode::Text);
                }
            });
        });
    }

    /// 空结果：提示放在「正文」那一格里，底栏才会贴在面板底部。
    fn empty_body(&self, ui: &mut egui::Ui) {
        let available = ui.available_size();
        let body_height = Self::body_height(available.y);
        let theme = self.theme;
        ui.allocate_ui_with_layout(
            Vec2::new(available.x, body_height),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_min_height(body_height);
                ui.label(
                    egui::RichText::new(tr!("没有识别到文字。可以试试：放大框选范围、避免半透明背景、或换成更清晰的字体。"))
                        .color(theme.on_surface_dim),
                );
            },
        );
    }

    /// 正文可用高度里先扣掉底栏那一行。
    fn body_height(available_height: f32) -> f32 {
        (available_height - BODY_BOTTOM_RESERVE).max(MIN_BODY_HEIGHT)
    }

    /// 左图右文的主体布局。
    fn main_body(&mut self, ui: &mut egui::Ui, action: &mut Option<OcrAction>) {
        // 底栏（行数 + 按钮）要占一行：先把它的高度留出来，
        // 否则正文会把底栏顶到面板外面去（第一版就是这样，抓图才发现）。
        let available = ui.available_size();
        let body_height = Self::body_height(available.y);
        let left_width =
            (available.x * LEFT_COLUMN_RATIO).clamp(LEFT_COLUMN_MIN_WIDTH, LEFT_COLUMN_MAX_WIDTH);

        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(left_width, body_height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_min_height(body_height);
                    if let Some(clicked) = self.preview(ui, left_width) {
                        *action = Some(clicked);
                    }
                },
            );
            ui.separator();
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), body_height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_min_height(body_height);
                    if let Some(clicked) = self.right_column(ui) {
                        *action = Some(clicked);
                    }
                },
            );
        });
    }

    /// 右栏：可编辑全文或逐行列表，下面跟设计稿的快捷键提示框。
    fn right_column(&mut self, ui: &mut egui::Ui) -> Option<OcrAction> {
        let theme = self.theme;
        ui.label(
            egui::RichText::new(tr!("识别文本"))
                .color(theme.on_surface_dim)
                .size(12.0),
        );
        let action = match self.mode {
            ViewMode::Text => {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut self.text)
                                .desired_width(f32::INFINITY)
                                .desired_rows(24)
                                .font(egui::TextStyle::Monospace),
                        );
                    });
                None
            }
            ViewMode::Lines => self.line_list(ui),
        };
        // 底部快捷键提示：轻量两行，不再用一大块灰色气泡抢视线。
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(tr!("按 Ctrl+C 复制选中行 · H 悬停高亮对应框"))
                .size(11.0)
                .color(theme.on_surface_dim),
        );
        ui.label(
            egui::RichText::new(tr!("Ctrl+Enter 复制并关闭 · Esc 关闭"))
                .size(11.0)
                .color(theme.on_surface_dim),
        );
        action
    }

    /// 底栏 + 面板内「已复制」反馈。
    fn finish_frame(&mut self, ui: &mut egui::Ui, action: &mut Option<OcrAction>) {
        let theme = self.theme;
        let summary = OcrSummary {
            lines: self.result.blocks.len(),
            elapsed_ms: self.result.elapsed_ms,
        };
        footer(ui, &theme, summary, action);
        self.set_copy_feedback(action);
    }

    /// 逐行列表：鼠标在哪一行，左边图上就高亮哪个块——**双向联动的另一半**。
    ///
    /// 列表是只读的（不是那个可编辑的全文框），所以"行号 ↔ 文本块"的对应关系是稳的。
    fn line_list(&mut self, ui: &mut egui::Ui) -> Option<OcrAction> {
        let mut action = None;
        // 本帧重新收集：指针离开所有行时这一份必须是空的，否则图上那块会一直亮着。
        // （上一帧的值留在 `row_hover` 里，正好给左栏下一帧画框用。）
        let previous = self.row_hover;
        self.row_hover = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for index in 0..self.result.blocks.len() {
                    if let Some(clicked) = self.line_row(ui, index, previous) {
                        action = Some(clicked);
                    }
                }
            });
        // 提示写明“按 Ctrl+C 复制选中行”。行列表只读、没有 TextEdit 的原生复制，
        // 所以在这里接上：优先当前悬停/图上命中的块，否则用已选中的行。
        if action.is_none() {
            action = self.ctrl_c_action(ui);
        }
        action
    }

    /// 列表中的一行：选中/悬停底色、行号徽标、文本、复制按钮与点击命中。
    fn line_row(
        &mut self,
        ui: &mut egui::Ui,
        index: usize,
        previous: Option<usize>,
    ) -> Option<OcrAction> {
        let theme = self.theme;
        let text = {
            let block = self.result.blocks.get(index)?;
            block.text.trim().to_owned()
        };
        // 图上命中的那一块，它对应的行也跟着亮——联动的另一半方向。
        let hovered = self.hovered == Some(index) || previous == Some(index);
        let chosen = self.selected == Some(index);
        let look = LineRowLook {
            theme: &theme,
            chosen,
            hovered,
        };
        let (row, copied) = line_row_frame(ui, look, index, &text);
        // 选中的那一行滚进视野（从图上点过来时尤其重要：
        // 识别结果几十行，不滚过去用户根本看不到对应关系）
        if chosen && self.scroll_to_selected {
            ui.scroll_to_rect(row.rect, Some(egui::Align::Center));
            self.scroll_to_selected = false;
        }
        let row = row.interact(Sense::click());
        if row.hovered() {
            self.row_hover = Some(index);
        }
        if copied || row.clicked() {
            self.selected = Some(index);
            return Some(OcrAction::CopyBlock(text));
        }
        None
    }

    /// Ctrl+C：优先当前悬停/图上命中的块，否则用已选中的行。
    fn ctrl_c_action(&mut self, ui: &egui::Ui) -> Option<OcrAction> {
        let ctrl_c =
            ui.input(|i| (i.modifiers.command || i.modifiers.ctrl) && i.key_pressed(egui::Key::C));
        if !ctrl_c {
            return None;
        }
        let index = self.ctrl_c_block_index()?;
        let block = self.result.blocks.get(index)?;
        let text = block_copy_text(block);
        self.selected = Some(index);
        Some(OcrAction::CopyBlock(text))
    }

    /// 左侧预览图 + 文本块叠框。返回点击某个块时应当执行的动作。
    fn preview(&mut self, ui: &mut egui::Ui, width: f32) -> Option<OcrAction> {
        let size = self.frame.size();
        if size.is_empty() {
            return None;
        }
        // 小图允许放大，方便看清，但不无限放大。布局、纹理与叠框必须使用同一个
        // 等比尺寸；以前分配的是整栏宽度，小图会被横向拉伸且命中区错位。
        let view = preview_view_size(width, size);
        let scale = preview_scale(width, size);
        let (rect, response) = ui.allocate_exact_size(view, Sense::click());
        let geometry = PreviewGeometry { rect, scale };

        self.paint_preview_image(ui, geometry);

        // 鼠标位置（换算回图片像素），用于命中测试
        let pointer = response.hover_pos();
        // 命中测试交给 `OcrResult::block_at`（纯几何、有单测）：那里在重叠时给最小的块，
        // 用户指着一小段时想要的就是那一小段。悬停行另存 `row_hover`，两边各写各的，
        // 绘制时取并集——这样"指针在列表上"也不会把图上那份命中抹掉（0.1.49 修，
        // 之前共用一个字段，左栏先画、每帧都先把右栏刚设的值覆盖成 None）。
        self.update_hover(geometry, pointer);
        self.paint_blocks(ui, geometry);

        // 悬停时在图上显示该行文本，省得来回看右侧
        self.paint_hover_tooltip(ui, pointer);

        if let Some(action) = self.preview_click(&response) {
            return Some(action);
        }

        self.preview_hint(ui);
        None
    }

    /// 把当前帧（按需上传纹理后）贴到预览框里。
    fn paint_preview_image(&mut self, ui: &egui::Ui, geometry: PreviewGeometry) {
        let texture = self.texture(ui.ctx());
        ui.painter_at(geometry.rect).image(
            texture,
            geometry.rect,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }

    /// 给每个文本块叠上高亮框与编号。
    fn paint_blocks(&self, ui: &egui::Ui, geometry: PreviewGeometry) {
        let painter = ui.painter_at(geometry.rect);
        let overlay = BlockOverlay {
            painter: &painter,
            theme: &self.theme,
        };
        for (index, block) in self.result.blocks.iter().enumerate() {
            let visual = BlockVisual {
                hit: self.hovered == Some(index) || self.row_hover == Some(index),
                chosen: self.selected == Some(index),
            };
            overlay.paint(
                BlockTarget {
                    block,
                    index,
                    visual,
                },
                geometry,
            );
        }
    }

    /// 预览图下方的操作提示。
    fn preview_hint(&self, ui: &mut egui::Ui) {
        ui.label(
            egui::RichText::new(tr!(
                "单击图中的框可复制该行文字；切到「逐行对照」可以直接看哪行对哪块"
            ))
            .color(self.theme.on_surface_dim)
            .size(11.0),
        );
    }

    /// 点击图上命中的块：选中并让右侧列表滚到这一行（双向联动的那一半：图 → 文）。
    fn preview_click(&mut self, response: &egui::Response) -> Option<OcrAction> {
        if !response.clicked() {
            return None;
        }
        let index = self.hovered?;
        self.selected = Some(index);
        self.scroll_to_selected = true;
        let block = self.result.blocks.get(index)?;
        Some(OcrAction::CopyBlock(block_copy_text(block)))
    }

    /// 把屏幕指针换算成图片像素坐标并更新图上命中的文本块。
    fn update_hover(&mut self, geometry: PreviewGeometry, pointer: Option<egui::Pos2>) {
        self.hovered = pointer.and_then(|p| {
            let local = to_image(p, geometry);
            self.result.block_at(cuter_core::geom::Point::new(
                local.x.round().max(0.0) as i32,
                local.y.round().max(0.0) as i32,
            ))
        });
    }

    /// 悬停时在图上显示该行文本，省得来回看右侧。
    fn paint_hover_tooltip(&self, ui: &mut egui::Ui, pointer: Option<egui::Pos2>) {
        let (Some(index), Some(p)) = (self.hovered, pointer) else {
            return;
        };
        let Some(block) = self.result.blocks.get(index) else {
            return;
        };
        let galley = ui.painter().layout_no_wrap(
            block.text.clone(),
            egui::FontId::proportional(TOOLTIP_FONT_SIZE),
            self.theme.label_fg,
        );
        let padding = Vec2::new(TOOLTIP_PAD_X, TOOLTIP_PAD_Y);
        let chip = egui::Rect::from_min_size(
            egui::pos2(p.x + TOOLTIP_OFFSET, p.y + TOOLTIP_OFFSET),
            galley.size() + padding * 2.0,
        );
        let chip = chip.intersect(ui.ctx().viewport_rect());
        ui.painter().rect_filled(
            chip,
            CornerRadius::same(TOOLTIP_RADIUS),
            self.theme.label_bg,
        );
        ui.painter()
            .galley(chip.min + padding, galley, self.theme.label_fg);
    }
}

/// 一行列表的视觉输入：主题、是否选中、是否被悬停/图上命中。
#[derive(Clone, Copy)]
struct LineRowLook<'a> {
    theme: &'a Theme,
    chosen: bool,
    hovered: bool,
}

/// 构建一行列表的卡片（底色/描边/徽标/文本/复制按钮），返回响应与复制按钮是否被点。
fn line_row_frame(
    ui: &mut egui::Ui,
    look: LineRowLook<'_>,
    index: usize,
    text: &str,
) -> (egui::Response, bool) {
    let theme = look.theme;
    let fill = if look.chosen {
        theme.accent_subtle
    } else if look.hovered {
        theme.surface_hover
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if look.chosen {
        Stroke::new(1.0, theme.accent)
    } else {
        Stroke::NONE
    };
    let mut copied = false;
    let response = egui::Frame::new()
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                badge(ui, theme, index + 1);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button(tr!("复制")).clicked() {
                        copied = true;
                    }
                    ui.add_space(6.0);
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.set_width(ui.available_width());
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(text).size(12.0).color(theme.on_surface),
                            )
                            .truncate(),
                        )
                        .on_hover_text(text);
                    });
                });
            });
        })
        .response;
    (response, copied)
}

/// 屏幕坐标 → 图片像素坐标。
fn to_image(p: egui::Pos2, geometry: PreviewGeometry) -> egui::Pos2 {
    egui::pos2(
        (p.x - geometry.rect.left()) / geometry.scale,
        (p.y - geometry.rect.top()) / geometry.scale,
    )
}

/// 一个待绘制文本块：几何、序号与视觉状态。
#[derive(Clone, Copy)]
struct BlockTarget<'a> {
    block: &'a TextBlock,
    index: usize,
    visual: BlockVisual,
}

/// 预览图上文本块的叠框与编号绘制。
struct BlockOverlay<'a> {
    painter: &'a egui::Painter,
    theme: &'a Theme,
}

impl BlockOverlay<'_> {
    /// 文本块高亮底色：选中时更深一点。
    fn fill(&self, visual: BlockVisual) -> Color32 {
        Color32::from_rgba_unmultiplied(
            BLOCK_TINT_RED,
            BLOCK_TINT_GREEN,
            BLOCK_TINT_BLUE,
            if visual.chosen {
                BLOCK_FILL_ALPHA_SELECTED
            } else {
                BLOCK_FILL_ALPHA
            },
        )
    }

    /// 文本块描边：被指向或选中时加粗。
    fn stroke(&self, visual: BlockVisual) -> Stroke {
        Stroke::new(
            if visual.emphasized() {
                BLOCK_STROKE_WIDTH_ACTIVE
            } else {
                BLOCK_STROKE_WIDTH
            },
            self.theme.accent,
        )
    }

    /// 画一个文本块：按几何选轴对齐矩形或旋转四边形路径，再挂编号。
    fn paint(&self, target: BlockTarget<'_>, geometry: PreviewGeometry) {
        let anchor = if target.block.is_axis_aligned() {
            self.paint_axis_aligned(target.block, target.visual, geometry)
        } else {
            self.paint_quad(target.block, target.visual, geometry)
        };
        // 设计稿：每个框左上角带编号，和右侧行号一一对应（斜框挂在最上的那个角）
        self.paint_badge(anchor, target.index, geometry.rect);
    }

    /// 轴对齐文本块：圆角矩形填充（高亮时）+ 外侧描边，返回左上角编号锚点。
    fn paint_axis_aligned(
        &self,
        block: &TextBlock,
        visual: BlockVisual,
        geometry: PreviewGeometry,
    ) -> egui::Pos2 {
        // 框按**四边形**画：系统引擎给的是轴对齐矩形（画圆角矩形更好看），在线引擎
        // 可能给真正的旋转/竖排四边形——那时必须画多边形，否则斜框外面那几个"空白角"
        // 也会被涂上高亮，看着像框错了字。
        let box_rect = egui::Rect::from_min_size(
            geometry.rect.min
                + Vec2::new(
                    block.bounds.x as f32 * geometry.scale,
                    block.bounds.y as f32 * geometry.scale,
                ),
            Vec2::new(
                block.bounds.w as f32 * geometry.scale,
                block.bounds.h as f32 * geometry.scale,
            ),
        );
        if visual.emphasized() {
            self.painter
                .rect_filled(box_rect, CornerRadius::same(2), self.fill(visual));
        }
        self.painter.rect_stroke(
            box_rect,
            CornerRadius::same(2),
            self.stroke(visual),
            StrokeKind::Outside,
        );
        box_rect.left_top()
    }

    /// 旋转/竖排文本块：四边形填充（高亮时）+ 轮廓线，返回左上角编号锚点。
    fn paint_quad(
        &self,
        block: &TextBlock,
        visual: BlockVisual,
        geometry: PreviewGeometry,
    ) -> egui::Pos2 {
        let corners: Vec<egui::Pos2> = block.quad.iter().map(|p| geometry.to_screen(*p)).collect();
        if visual.emphasized() {
            self.painter.add(egui::Shape::convex_polygon(
                corners.clone(),
                self.fill(visual),
                Stroke::NONE,
            ));
        }
        self.painter
            .add(egui::Shape::closed_line(corners, self.stroke(visual)));
        geometry.to_screen(block.top_left_corner())
    }

    /// 文本块左上角的编号徽标。
    fn paint_badge(&self, anchor: egui::Pos2, index: usize, clip: egui::Rect) {
        let badge_rect = egui::Rect::from_min_size(
            egui::pos2(anchor.x, (anchor.y - BADGE_ABOVE_ANCHOR).max(clip.top())),
            Vec2::new(BADGE_WIDTH, BADGE_HEIGHT),
        );
        self.painter.rect_filled(
            badge_rect,
            CornerRadius::same(BADGE_RADIUS),
            self.theme.accent,
        );
        self.painter.text(
            badge_rect.center(),
            egui::Align2::CENTER_CENTER,
            (index + 1).to_string(),
            egui::FontId::proportional(BADGE_FONT_SIZE),
            Color32::WHITE,
        );
    }
}

/// 标题栏里的元信息胶囊（语言 / 行数 / 耗时）。
fn chip_label(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        egui::FontId::proportional(11.0),
        theme.on_surface_dim,
    );
    let padding = Vec2::new(7.0, 3.0);
    let (rect, _) = ui.allocate_exact_size(galley.size() + padding * 2.0, Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(6), theme.label_bg);
    painter.galley(rect.min + padding, galley, theme.on_surface_dim);
}

/// 视图切换按钮：选中的那个用 accent 底 + accent 文字（设计稿的「编辑全文 / 逐行对照」）。
fn mode_button(
    ui: &mut egui::Ui,
    theme: &Theme,
    text: &str,
    state: ModeButtonState,
) -> egui::Response {
    let (fill, color) = if state == ModeButtonState::Active {
        (theme.accent_subtle, theme.accent)
    } else {
        (Color32::TRANSPARENT, theme.on_surface_dim)
    };
    ui.add(
        egui::Button::new(egui::RichText::new(text).color(color).size(12.0))
            .fill(fill)
            .min_size(Vec2::new(0.0, 26.0)),
    )
}

/// 主按钮（实心强调色）：设计稿里「复制全部」是面板上唯一的实心按钮。
fn primary_button(ui: &mut egui::Ui, theme: &Theme, text: &str) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(text).color(Color32::WHITE).size(12.0))
            .fill(theme.accent)
            .min_size(Vec2::new(0.0, 28.0)),
    )
}

/// 行号徽标。
fn badge(ui: &mut egui::Ui, theme: &Theme, number: usize) {
    let galley = ui.painter().layout_no_wrap(
        number.to_string(),
        egui::FontId::proportional(11.0),
        Color32::WHITE,
    );
    let padding = Vec2::new(5.0, 2.0);
    let (rect, _) = ui.allocate_exact_size(galley.size() + padding * 2.0, Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(4), theme.accent);
    painter.galley(rect.min + padding, galley, Color32::WHITE);
}

/// 底栏：左边行数与耗时，右边「重新识别 / 复制全部」。
fn footer(ui: &mut egui::Ui, theme: &Theme, summary: OcrSummary, action: &mut Option<OcrAction>) {
    ui.separator();
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(fill!(
                tr!("识别 {} 行，用时 {} ms"),
                summary.lines,
                summary.elapsed_ms
            ))
            .size(12.0)
            .color(theme.on_surface_dim),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if primary_button(ui, theme, tr!("复制全部")).clicked() {
                *action = Some(OcrAction::Copy);
            }
            if ui
                .add(egui::Button::new(tr!("重新识别")).min_size(Vec2::new(0.0, 28.0)))
                .clicked()
            {
                *action = Some(OcrAction::Retry);
            }
        });
    });
}

/// 面板窗口标题用的提示（宿主在创建视口时用）。
/// 窗口标题。跟着界面语言走，所以是个函数而不是常量。
#[must_use]
pub fn window_title() -> &'static str {
    tr!("Cuter 识别结果")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_preview_keeps_aspect_and_never_exceeds_column() {
        // 50×30 小图在 400 点宽左栏里最多放大 4 倍：应为 200×120，而不是被拉成 400×120。
        let image = Size::new(50, 30);
        let view = preview_view_size(400.0, image);
        assert!((view.x - 200.0).abs() < 0.001);
        assert!((view.y - 120.0).abs() < 0.001);
        assert!((view.x / view.y - 50.0 / 30.0).abs() < 0.001);
        assert!(view.x <= 400.0);
        assert!((preview_scale(400.0, image) - 4.0).abs() < 0.001);

        // 大图按栏宽等比缩小。
        let large = preview_view_size(400.0, Size::new(1000, 500));
        assert!((large.x - 400.0).abs() < 0.001);
        assert!((large.y - 200.0).abs() < 0.001);
    }

    #[test]
    fn l_shortcut_does_not_steal_typing_or_modified_keys() {
        let press = |wants_keyboard_input, modifiers, pressed| LKeyInput {
            wants_keyboard_input,
            modifiers,
            pressed,
        };
        assert!(!l_toggles_view(press(true, egui::Modifiers::NONE, true)));
        assert!(!l_toggles_view(press(false, egui::Modifiers::CTRL, true)));
        assert!(!l_toggles_view(press(false, egui::Modifiers::ALT, true)));
        assert!(!l_toggles_view(press(false, egui::Modifiers::NONE, false)));
        assert!(l_toggles_view(press(false, egui::Modifiers::NONE, true)));
    }

    #[test]
    fn copy_all_sets_in_panel_feedback_only_for_copy() {
        let frame = Frame::filled(Size::new(8, 8), [0, 0, 0, 255]);
        let mut panel = OcrPanel::new(
            frame,
            OcrResult::default(),
            "en",
            PlainTextMode::Paragraph,
            Theme::dark(),
        );

        panel.set_copy_feedback(&Some(OcrAction::Close));
        assert!(panel.status.is_none());
        assert_eq!(panel.status_frames, 0);

        panel.set_copy_feedback(&Some(OcrAction::Copy));
        assert_eq!(panel.status.as_deref(), Some(tr!("已复制识别文本")));
        assert!(panel.status_frames > 0);
    }

    fn panel_with_lines(lines: &[&str]) -> OcrPanel {
        let blocks = lines
            .iter()
            .map(|text| {
                cuter_core::ocr::TextBlock::from_quad(
                    [cuter_core::geom::Point::new(0, 0); 4],
                    (*text).to_owned(),
                    0.99,
                )
            })
            .collect();
        OcrPanel::new(
            Frame::filled(Size::new(8, 8), [0, 0, 0, 255]),
            OcrResult {
                blocks,
                elapsed_ms: 12,
            },
            "en",
            PlainTextMode::Paragraph,
            Theme::dark(),
        )
    }

    #[test]
    fn ctrl_c_target_prefers_hovered_row_then_selected_and_is_lines_only() {
        let mut panel = panel_with_lines(&["first", "second", "third"]);
        // 全文编辑模式不抢 TextEdit 的 Ctrl+C。
        panel.selected = Some(0);
        assert_eq!(panel.ctrl_c_block_index(), None);

        panel.set_mode(ViewMode::Lines);
        assert_eq!(panel.ctrl_c_block_index(), Some(0), "无悬停时复制选中行");
        panel.hovered = Some(1);
        assert_eq!(
            panel.ctrl_c_block_index(),
            Some(1),
            "图上悬停的块优先于旧选中"
        );
        panel.row_hover = Some(2);
        assert_eq!(panel.ctrl_c_block_index(), Some(2), "指针所在列表行优先");

        panel.row_hover = Some(99);
        assert_eq!(
            panel.ctrl_c_block_index(),
            Some(1),
            "越界悬停索引回退到有效命中"
        );
        panel.hovered = None;
        panel.selected = None;
        assert_eq!(panel.ctrl_c_block_index(), None);
    }

    #[test]
    fn switching_from_lines_to_text_clears_stale_row_hover() {
        let mut panel = panel_with_lines(&["first", "second"]);
        panel.set_mode(ViewMode::Lines);
        panel.row_hover = Some(1);
        panel.set_mode(ViewMode::Text);
        assert_eq!(panel.row_hover, None, "切回全文后左图不能保留旧列表行高亮");
        panel.set_mode(ViewMode::Lines);
        assert_eq!(panel.row_hover, None);
    }

    #[test]
    fn copy_block_uses_the_same_trimmed_text_as_the_visible_row() {
        let panel = panel_with_lines(&["  first line  ", "\nsecond line\r\n"]);
        assert_eq!(block_copy_text(&panel.result.blocks[0]), "first line");
        assert_eq!(block_copy_text(&panel.result.blocks[1]), "second line");
        assert_eq!(
            block_copy_text(&panel.result.blocks[0]),
            panel.result.blocks[0].text.trim()
        );
    }
}
