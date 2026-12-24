//! 截图历史面板。
//!
//! ## 为什么值得占一个窗口
//!
//! 截图工具最常见的动作是"刚才那张再给我一次"：刚复制完就粘错了地方、或者想换一种
//! 输出方式（复制改成保存、保存改成贴图）。没有历史，用户只能重新截一遍。
//!
//! ## 界面上的取舍
//!
//! * **一行一张**（缩略图 + 时间 / 尺寸 / 占用 + 四个动作），不做网格。
//!   网格好看，但"这张占多大、什么时候截的"这些信息在网格里没地方放，
//!   而这个面板的第二个作用恰恰是**让用户看得见磁盘占用**；
//! * **每行都有动作**，不做"先选中再操作"：少一步，也不会出现"看着选中的是 A、
//!   结果操作的是 B"；
//! * 顶部是「标题 + 张数/占用胶囊 + 打开目录 / 清空历史」：HANDOFF 第 8 节要求
//!   "缓存目录必须能一键清空"，而清空是破坏性操作，所以是"一键可达"而不是"一碰就没"
//!   （第一下变成「确定清空？」，第二下才真的清）；
//! * 版面沿用设计系统里已经定稿的那套：**卡片圆角 10、行高 72、缩略图圆角 6、
//!   按钮 28 高圆角 8**，「复制」是这一屏里唯一的实心强调按钮，「删除 / 清空」用 danger；
//! * 说明文字里写清楚**这里只有你自己的截图**，不会出现剪贴板里贴进来的图。
//!
//! 缩略图是**用到哪张读哪张**：行列表用 `ScrollArea::show_rows` 虚拟化，只布局并
//! 解码当前可见的几行；滚出视野的纹理会释放，滚回来再按需解码。于是常驻纹理数量
//! 只与可见行数有关，而不是与历史总张数有关（元数据列表仍会整体快照）。

use crate::{fill, tr};

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use egui::{Color32, CornerRadius, Margin, RichText};

use crate::theme::Theme;
use cuter_core::history::HistoryStore;

/// 缩略图区域固定高度（egui 点）。卡片内其它列（两行文字、28 高按钮）都不超过它，
/// 因此整行高度可计算，`show_rows` 的定高虚拟化不会与实际布局漂移。
const ROW_THUMBNAIL_HEIGHT: f32 = 44.0;
const ROW_PADDING_X: i8 = 12;
const ROW_PADDING_Y: i8 = 10;
/// 卡片本体高度：上下内边距 + 固定缩略图高度。
const ROW_HEIGHT: f32 = ROW_THUMBNAIL_HEIGHT + ROW_PADDING_Y as f32 * 2.0;
/// 卡片与按钮圆角。
const CARD_RADIUS: u8 = 10;
const BUTTON_RADIUS: u8 = 7;
/// 缩略图最大显示宽度、圆角，以及缩略图列的固定占位宽度（无图时）。
const THUMB_MAX_WIDTH: f32 = 104.0;
const THUMB_RADIUS: u8 = 6;
const THUMB_FALLBACK_WIDTH: f32 = 64.0;
const THUMB_TEXT_GAP: f32 = 10.0;
/// 顶栏标题字号与元素间距。
const TITLE_SIZE: f32 = 18.0;
const HEADER_GAP: f32 = 6.0;
const HEADER_BOTTOM_GAP: f32 = 4.0;
const HINT_BOTTOM_GAP: f32 = 8.0;
/// 按钮高度、文字字号、按字符估算宽度的步长与左右内边距、最小宽度。
const BUTTON_HEIGHT: f32 = 28.0;
const BUTTON_FONT_SIZE: f32 = 12.0;
const BUTTON_CHAR_WIDTH: f32 = 13.0;
const OUTLINE_BUTTON_PAD: f32 = 22.0;
const OUTLINE_BUTTON_MIN_WIDTH: f32 = 56.0;
const PRIMARY_BUTTON_PAD: f32 = 22.0;
const PRIMARY_BUTTON_MIN_WIDTH: f32 = 56.0;
const DANGER_BUTTON_PAD: f32 = 18.0;
const DANGER_BUTTON_MIN_WIDTH: f32 = 48.0;
/// 破坏性按钮 hover 底色的透明度系数。
const DANGER_HOVER_ALPHA: f32 = 0.18;

/// 窗口标题（宿主建视口时用它）。
/// 窗口标题。跟着界面语言走，所以是个函数而不是常量。
#[must_use]
pub fn window_title() -> &'static str {
    tr!("Cuter 截图历史")
}

/// 面板上的动作。宿主（`cuter-app`）负责真正干活——面板只发意图。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryAction {
    /// 把这一张重新复制到剪贴板。
    Copy(u64),
    /// 把这一张贴到屏幕上。
    Pin(u64),
    /// 另存为（走原生对话框）。
    SaveAs(u64),
    /// 删除这一张。
    Delete(u64),
    /// 清空全部（面板已经确认过一次）。
    Clear,
    /// 在资源管理器里打开历史目录。
    OpenDir,
    /// 关闭面板。
    Close,
}

/// 历史面板。
pub struct HistoryPanel {
    store: Arc<Mutex<HistoryStore>>,
    theme: Theme,
    /// `id → 纹理`，按需解码并缓存。
    textures: HashMap<u64, Option<egui::TextureHandle>>,
    /// 「清空」的二次确认状态。
    confirm_clear: bool,
    status: Option<String>,
}

impl HistoryPanel {
    /// 基于共享历史存储与主题创建面板。
    #[must_use]
    pub fn new(store: Arc<Mutex<HistoryStore>>, theme: Theme) -> Self {
        Self {
            store,
            theme,
            textures: HashMap::new(),
            confirm_clear: false,
            status: None,
        }
    }

    /// 面板上的一行状态文字（宿主可以往里塞"已复制"之类的反馈）。
    pub fn set_status(&mut self, text: impl Into<String>) {
        self.status = Some(text.into());
    }

    /// 画一帧，返回用户想做的一件事。
    pub fn ui(&mut self, ui: &mut egui::Ui) -> Option<HistoryAction> {
        let (count, total, entries) = self.snapshot();
        // 历史可能被删除、清空、限额淘汰，或从别处改变；先回收已经没有记录的纹理。
        // 仅靠 id 命中不够（HistoryStore 会用“当前最大 id + 1”，删除最新一条后会复用 id），
        // 所以下面用户点删除/清空时还会立即失效对应缓存。
        retain_live_textures(&mut self.textures, entries.iter().map(|entry| entry.id));
        let theme = self.theme;

        // ---- 顶栏：标题 + 张数/占用胶囊 + 右侧动作 ----
        let mut action = self.header(ui, count, total);
        ui.add_space(HEADER_BOTTOM_GAP);
        if action == Some(HistoryAction::Clear) {
            self.clear_now(ui.ctx());
            return None;
        }
        ui.add_space(HINT_BOTTOM_GAP);
        if entries.is_empty() {
            self.empty_state(ui, &theme);
            return action;
        }

        action = self.rows(ui, &entries, action);
        if let Some(HistoryAction::Delete(id)) = action {
            self.delete_now(ui.ctx(), id);
            return None;
        }
        action
    }

    /// 删除在面板内同步落盘并立刻重绘：不经过根视口的延迟动作队列，
    /// 点击当帧 store 里就已经没有这条记录（不再等根窗口心跳）。
    fn delete_now(&mut self, ctx: &egui::Context, id: u64) {
        invalidate_textures_for_action(&mut self.textures, &HistoryAction::Delete(id));
        let result = lock(&self.store).remove(id);
        self.status = Some(match result {
            Ok(()) => tr!("已删除这一张").to_owned(),
            Err(err) => fill!(tr!("删除失败：{}"), err),
        });
        ctx.request_repaint();
    }

    /// 清空同样在面板内同步执行（整个历史目录删除），并立即请求重绘。
    fn clear_now(&mut self, ctx: &egui::Context) {
        invalidate_textures_for_action(&mut self.textures, &HistoryAction::Clear);
        let result = lock(&self.store).clear();
        self.status = Some(match result {
            Ok(()) => tr!("历史已清空").to_owned(),
            Err(err) => fill!(tr!("清空失败：{}"), err),
        });
        ctx.request_repaint();
    }

    /// 历史快照：张数、占用字节与元数据列表。
    fn snapshot(&self) -> (usize, u64, Vec<cuter_core::history::HistoryEntry>) {
        let store = lock(&self.store);
        (store.len(), store.total_bytes(), store.entries().to_vec())
    }

    /// 顶栏：标题 + 张数/占用胶囊 + 右侧状态与动作按钮（清空需二次确认）。
    fn header(&mut self, ui: &mut egui::Ui, count: usize, total: u64) -> Option<HistoryAction> {
        let theme = self.theme;
        let status = self.status.clone();
        let mut action = None;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tr!("截图历史"))
                            .size(TITLE_SIZE)
                            .strong()
                            .color(theme.on_surface),
                    );
                    ui.add_space(HEADER_GAP);
                    chip(ui, &theme, &fill!(tr!("{} 张"), count));
                    chip(ui, &theme, &cuter_core::history::human_bytes(total));
                });
                if let Some(text) = status {
                    ui.label(RichText::new(text).size(11.0).color(theme.accent));
                } else {
                    ui.label(
                        RichText::new(tr!("仅本机历史 · 不包含剪贴板贴图"))
                            .size(11.0)
                            .color(theme.on_surface_dim),
                    );
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.confirm_clear {
                    if danger_button(ui, &theme, tr!("确定清空？")) {
                        self.confirm_clear = false;
                        action = Some(HistoryAction::Clear);
                    }
                    if outline_button(ui, &theme, tr!("取消")) {
                        self.confirm_clear = false;
                    }
                } else {
                    if danger_button(ui, &theme, tr!("清空历史")) {
                        self.confirm_clear = true;
                    }
                    if outline_button(ui, &theme, tr!("打开目录")) {
                        action = Some(HistoryAction::OpenDir);
                    }
                }
            });
        });
        action
    }

    /// 空历史：一块提示卡片。
    fn empty_state(&self, ui: &mut egui::Ui, theme: &Theme) {
        egui::Frame::new()
            .fill(theme.surface_raised)
            .corner_radius(CornerRadius::same(CARD_RADIUS))
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(tr!("还没有历史。按 Alt+C 截一张就会出现在这里。"))
                        .size(13.0)
                        .color(theme.on_surface_dim),
                );
            });
    }

    /// 虚拟滚动列表：只布局可见行、按需解码缩略图。
    fn rows(
        &mut self,
        ui: &mut egui::Ui,
        entries: &[cuter_core::history::HistoryEntry],
        mut action: Option<HistoryAction>,
    ) -> Option<HistoryAction> {
        let theme = self.theme;
        // `show_rows` 自己会在相邻行之间加入 `ui.spacing().item_spacing.y`，所以闭包内
        // 不再手动 `add_space(8)`；每个卡片必须恰好占 `ROW_HEIGHT`，否则滚动总高度会漂移。
        let mut visible_ids = HashSet::new();
        egui::ScrollArea::vertical().show_rows(ui, ROW_HEIGHT, entries.len(), |ui, row_range| {
            for index in row_range {
                let entry = &entries[index];
                visible_ids.insert(entry.id);
                row_card(ui, &theme, entry.id, |ui| {
                    if let Some(clicked) = self.row_body(ui, &theme, entry) {
                        action = Some(clicked);
                    }
                });
                if let Some(action) = &action {
                    invalidate_textures_for_action(&mut self.textures, action);
                }
            }
        });
        // 只保留本帧可见行的纹理；不可见行滚回来时重新按需解码。解码失败的 `None`
        // 仍留在表里作为负缓存，避免坏缩略图每帧反复读盘并报错。
        retain_visible_textures(&mut self.textures, &visible_ids);

        action
    }

    /// 一行卡片的内容：缩略图、时间/尺寸/占用与四个行内动作。
    fn row_body(
        &mut self,
        ui: &mut egui::Ui,
        theme: &Theme,
        entry: &cuter_core::history::HistoryEntry,
    ) -> Option<HistoryAction> {
        let mut action = None;
        ui.horizontal(|ui| {
            // 缩略图：按需解码 + 缓存。解码失败就画个占位方块，
            // 不让一张坏图把整个面板拖垮。
            self.draw_thumbnail(ui, theme, entry.id);
            ui.add_space(THUMB_TEXT_GAP);
            ui.vertical(|ui| {
                ui.label(RichText::new(&entry.created_text).size(13.0));
                ui.add_space(2.0);
                ui.label(
                    RichText::new(format!("{} · {}", entry.size_text(), entry.bytes_text()))
                        .size(11.0)
                        .color(theme.on_surface_dim),
                );
            });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if danger_button(ui, theme, tr!("删除")) {
                    action = Some(HistoryAction::Delete(entry.id));
                }
                if outline_button(ui, theme, tr!("另存为…")) {
                    action = Some(HistoryAction::SaveAs(entry.id));
                }
                if outline_button(ui, theme, tr!("贴图")) {
                    action = Some(HistoryAction::Pin(entry.id));
                }
                if primary_button(ui, theme, tr!("复制")) {
                    action = Some(HistoryAction::Copy(entry.id));
                }
            });
        });
        action
    }

    /// 按 id 取缓存纹理；首次需要时解码并上传，失败结果留在缓存里作负缓存。
    fn draw_thumbnail(&mut self, ui: &mut egui::Ui, theme: &Theme, key: u64) {
        let texture = self.textures.entry(key).or_insert_with(|| {
            let store = lock(&self.store);
            store.load_thumb_rgba(key).map(|(w, h, rgba)| {
                let image =
                    egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                ui.ctx().load_texture(
                    format!("history-thumb-{key}"),
                    image,
                    egui::TextureOptions::LINEAR,
                )
            })
        });
        match texture {
            Some(texture) => {
                let size = texture.size_vec2();
                // 缩略图固定高度（宽度按比例），行高才不会参差不齐
                let scale = (ROW_THUMBNAIL_HEIGHT / size.y).min(THUMB_MAX_WIDTH / size.x);
                ui.add(
                    egui::Image::new(&*texture)
                        .fit_to_exact_size(size * scale)
                        .corner_radius(CornerRadius::same(THUMB_RADIUS)),
                );
            }
            None => {
                ui.allocate_space(egui::Vec2::new(THUMB_FALLBACK_WIDTH, ROW_THUMBNAIL_HEIGHT));
                ui.label(
                    RichText::new(tr!("缩略图不可用"))
                        .size(11.0)
                        .color(theme.danger),
                );
            }
        }
    }
}

/// 删除或清空成功后记录会消失，但 `HistoryStore` 之后可能再次分配同一个 id。
/// 在点击的当帧就丢掉对应纹理，下一次同 id 的新记录才不会命中旧缩略图。
fn invalidate_textures_for_action<T>(textures: &mut HashMap<u64, T>, action: &HistoryAction) {
    match action {
        HistoryAction::Delete(id) => {
            textures.remove(id);
        }
        HistoryAction::Clear => textures.clear(),
        _ => {}
    }
}

/// 只保留当前仍存在于历史清单里的缩略图；删除、清空或限额淘汰都靠它兜底。
fn retain_live_textures<T>(textures: &mut HashMap<u64, T>, live_ids: impl Iterator<Item = u64>) {
    let live: HashSet<u64> = live_ids.collect();
    textures.retain(|id, _| live.contains(id));
}

/// 释放滚出视野的纹理，只留下本帧实际布局过的行；`None` 是解码失败负缓存，不占显存。
fn retain_visible_textures<T>(textures: &mut HashMap<u64, Option<T>>, visible_ids: &HashSet<u64>) {
    textures.retain(|id, texture| visible_ids.contains(id) || texture.is_none());
}

/// 顶栏上的元信息胶囊（和 OCR 面板、设置页同一套观感）。
fn chip(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    egui::Frame::new()
        .fill(theme.label_bg)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(12.0).color(theme.on_surface_dim));
        });
}

/// 一条记录的外框（卡片）。返回这一帧是否被鼠标划过。
fn row_card<R>(
    ui: &mut egui::Ui,
    theme: &Theme,
    row_id: u64,
    body: impl FnOnce(&mut egui::Ui) -> R,
) -> bool {
    let frame = egui::Frame::new()
        .fill(theme.surface_raised)
        .corner_radius(CornerRadius::same(CARD_RADIUS))
        .inner_margin(Margin::symmetric(ROW_PADDING_X, ROW_PADDING_Y));
    let response = frame
        .show(ui, |ui| {
            // 定高虚拟滚动要求卡片始终恰好 ROW_HEIGHT 高。文字列只允许单行截断，
            // 这样窄窗口/英文长文案也不会因为换行把某一行撑高、令后续行位置漂移。
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
            ui.set_min_height(ROW_THUMBNAIL_HEIGHT);
            ui.set_max_height(ROW_THUMBNAIL_HEIGHT);
            body(ui)
        })
        .response;
    debug_assert!(
        (response.rect.height() - ROW_HEIGHT).abs() < 0.5,
        "历史行高必须固定为 ROW_HEIGHT={ROW_HEIGHT} 点，实际 {}；\
         否则 show_rows 的虚拟滚动位置会逐行漂移",
        response.rect.height()
    );
    // 卡片本身不吃点击，只借它的矩形画 hover 高亮
    let hovered = ui
        .interact(
            response.rect,
            ui.id().with(("history-row", row_id)),
            egui::Sense::hover(),
        )
        .hovered();
    if hovered {
        ui.painter().rect_stroke(
            response.rect,
            CornerRadius::same(CARD_RADIUS),
            egui::Stroke::new(1.0, theme.accent),
            egui::StrokeKind::Inside,
        );
    }
    hovered
}

/// 描边按钮（次要动作）。
fn outline_button(ui: &mut egui::Ui, theme: &Theme, text: &str) -> bool {
    let width = (text.chars().count() as f32 * BUTTON_CHAR_WIDTH + OUTLINE_BUTTON_PAD)
        .max(OUTLINE_BUTTON_MIN_WIDTH);
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::new(width, BUTTON_HEIGHT), egui::Sense::click());
    let fill = if response.hovered() {
        theme.surface_hover
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(BUTTON_RADIUS),
        fill,
        egui::Stroke::new(1.0, theme.outline),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(BUTTON_FONT_SIZE),
        theme.on_surface,
    );
    response.clicked()
}

/// 强调按钮：浅强调底 + 强调色文字；悬停才加实底，避免整列重复的亮绿块。
fn primary_button(ui: &mut egui::Ui, theme: &Theme, text: &str) -> bool {
    let width = (text.chars().count() as f32 * BUTTON_CHAR_WIDTH + PRIMARY_BUTTON_PAD)
        .max(PRIMARY_BUTTON_MIN_WIDTH);
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::new(width, BUTTON_HEIGHT), egui::Sense::click());
    let (fill, text_color) = if response.hovered() {
        (theme.accent, Color32::WHITE)
    } else {
        (theme.accent_subtle, theme.accent)
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(BUTTON_RADIUS),
        fill,
        egui::Stroke::NONE,
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(BUTTON_FONT_SIZE),
        text_color,
    );
    response.clicked()
}

/// 只留文字的破坏性按钮（删除 / 清空）。
fn danger_button(ui: &mut egui::Ui, theme: &Theme, text: &str) -> bool {
    let width = (text.chars().count() as f32 * BUTTON_CHAR_WIDTH + DANGER_BUTTON_PAD)
        .max(DANGER_BUTTON_MIN_WIDTH);
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::new(width, BUTTON_HEIGHT), egui::Sense::click());
    if response.hovered() {
        ui.painter().rect(
            rect,
            CornerRadius::same(BUTTON_RADIUS),
            theme.danger.gamma_multiply(DANGER_HOVER_ALPHA),
            egui::Stroke::NONE,
            egui::StrokeKind::Inside,
        );
    }
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(BUTTON_FONT_SIZE),
        theme.danger,
    );
    response.clicked()
}

/// 拿锁但不 panic：面板里的锁只保护一个本地缓存，毒化不该让界面挂掉。
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cuter_core::frame::Frame;
    use cuter_core::geom::Size;

    #[test]
    fn delete_and_clear_invalidate_only_the_removed_textures() {
        let mut textures = HashMap::from([(1_u64, "old-1"), (2, "old-2")]);

        invalidate_textures_for_action(&mut textures, &HistoryAction::Copy(2));
        assert_eq!(textures.len(), 2);

        invalidate_textures_for_action(&mut textures, &HistoryAction::Delete(2));
        assert_eq!(textures.get(&1), Some(&"old-1"));
        assert!(
            !textures.contains_key(&2),
            "删除的记录不能留下可供复用 id 命中的缓存"
        );

        // 模拟删除最新一条后又新增：store 的 max+1 会再次给出 id=2。
        textures.insert(2, "new-2");
        assert_eq!(textures.get(&2), Some(&"new-2"));

        invalidate_textures_for_action(&mut textures, &HistoryAction::Clear);
        assert!(textures.is_empty(), "清空后所有旧缩略图句柄都应释放");
    }

    #[test]
    fn live_id_filter_reaps_entries_removed_elsewhere() {
        let mut textures = HashMap::from([(1_u64, "a"), (3, "c"), (9, "gone")]);
        retain_live_textures(&mut textures, [1_u64, 3, 4].into_iter());
        assert_eq!(textures.len(), 2);
        assert!(textures.contains_key(&1));
        assert!(textures.contains_key(&3));
        assert!(!textures.contains_key(&9));
    }

    #[test]
    fn offscreen_textures_are_released_while_failures_stay_negatively_cached() {
        let mut textures = HashMap::from([
            (1_u64, Some("tex-1")),
            (2_u64, Some("tex-2")),
            (3_u64, None),
        ]);

        // 本帧只布局了第1行；第2行的纹理必须立即释放，第3行的失败结果保留作负缓存。
        retain_visible_textures(&mut textures, &HashSet::from([1_u64]));
        assert_eq!(textures.get(&1), Some(&Some("tex-1")));
        assert!(!textures.contains_key(&2), "滚出视野的纹理句柄不能继续常驻");
        assert_eq!(
            textures.get(&3),
            Some(&None),
            "解码失败应继续负缓存，避免每帧读盘"
        );

        // 再滚到第2行：旧的第1行释放，只留下当前可见的正缓存。
        textures.insert(2, Some("tex-2-reloaded"));
        retain_visible_textures(&mut textures, &HashSet::from([2_u64]));
        assert!(!textures.contains_key(&1));
        assert_eq!(textures.get(&2), Some(&Some("tex-2-reloaded")));
        assert_eq!(textures.len(), 2, "只剩第2行纹理和第3行负缓存");
    }

    #[test]
    fn history_row_height_is_fixed_thumbnail_plus_padding() {
        assert_eq!(ROW_HEIGHT, 64.0);
        assert_eq!(ROW_HEIGHT, 44.0 + 10.0 * 2.0);
        assert!(
            ROW_HEIGHT >= 28.0 + ROW_PADDING_Y as f32 * 2.0,
            "按钮28点、文字两行都必须装得进固定行高"
        );
    }

    #[test]
    fn delete_now_removes_store_entry_and_texture_immediately() {
        let root = std::env::temp_dir().join(format!(
            "cuter-history-delete-now-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let mut store = HistoryStore::open(&root);
        let frame = Frame::filled(Size::new(16, 12), [20, 120, 220, 255]);
        store
            .add(cuter_core::history::HistoryInsert {
                frame: &frame,
                limit: 10,
                thumb_width: 16,
                created: 1,
                created_text: "2026-12-24 00:00:00".to_owned(),
            })
            .expect("测试历史记录应可写入临时目录");
        let id = store.entries()[0].id;
        let store = Arc::new(Mutex::new(store));
        let mut panel = HistoryPanel::new(Arc::clone(&store), Theme::dark());
        panel.textures.insert(id, None);
        let ctx = egui::Context::default();
        panel.delete_now(&ctx, id);
        assert!(
            lock(&store).entries().is_empty(),
            "点击当帧 store 就必须为空"
        );
        assert!(!panel.textures.contains_key(&id), "同帧释放旧缩略图缓存");
        assert_eq!(panel.status.as_deref(), Some(tr!("已删除这一张")));
        drop(panel);
        drop(store);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn opening_panel_only_loads_textures_for_visible_rows() {
        let root = std::env::temp_dir().join(format!(
            "cuter-history-virtual-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let mut store = HistoryStore::open(&root);
        let frame = Frame::filled(Size::new(32, 20), [40, 120, 200, 255]);
        for index in 0..24_u64 {
            store
                .add(cuter_core::history::HistoryInsert {
                    frame: &frame,
                    limit: 24,
                    thumb_width: 32,
                    created: index,
                    created_text: format!("2026-12-19 00:00:{index:02}"),
                })
                .expect("测试历史记录应可写入临时目录");
        }
        let store = Arc::new(Mutex::new(store));
        let mut panel = HistoryPanel::new(Arc::clone(&store), Theme::dark());

        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(720.0, 560.0),
            )),
            ..Default::default()
        };
        let output = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = panel.ui(ui);
            });
        });
        // 测试没有渲染后端：显式丢弃本帧纹理上传/释放增量，避免 epaint 的 Drop 断言。
        // 仍可检查 CPU 侧缓存里实际创建了多少 TextureHandle。
        output.drop_without_applying_deltas();

        let loaded = panel
            .textures
            .values()
            .filter(|texture| texture.is_some())
            .count();
        assert!(loaded > 0, "首屏可见行应加载缩略图");
        assert!(
            loaded < 16,
            "24 条历史在 560 高点窗口里不该一次上传全部缩略图，实际加载 {loaded} 张"
        );

        drop(panel);
        drop(store);
        let _ = std::fs::remove_dir_all(&root);
    }
}
