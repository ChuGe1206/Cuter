//! 标注模型与文档。
//!
//! ## 坐标系：为什么标注挂在「冻结帧」上而不是「选区」上
//!
//! 用户框选完之后往往还要**移动/拉伸**选区。如果标注坐标相对选区，那么每次移动
//! 选区都得决定「标注跟着走还是留在原地」，并且要重新裁剪底图，语义很别扭。
//!
//! 本实现把 [`Document::base`] 定义成**整张冻结桌面帧**，标注坐标就是
//! 「桌面帧局部坐标」。于是：
//!
//! * 移动/缩放选区**不需要修改任何标注**，只是换了一个裁剪窗口；
//! * 马赛克/模糊直接作用在冻结帧上，导出时裁剪自然带上效果；
//! * 不需要在内存里再复制一份桌面图（8K 多屏下这是 60 MB 级别的差异）。
//!
//! 导出时：`base.crop(选区)` + 把标注整体平移 `-选区.origin`，越界部分由栅格化器
//! 自动裁剪（见 [`crate::flatten`]）。
//!
//! ## 为什么马赛克/模糊不进 `annotations`
//!
//! 马赛克与模糊是**像素级破坏性效果**，必须作用在底图上；而矩形、箭头等是矢量
//! 图形，绘制在上层。把两者分开带来两个好处：
//!
//! 1. 导出时只需栅格化矢量图形，像素效果已经是最终像素；
//! 2. 撤回只需保存被改动区域的那一小块像素（见 [`UndoEntry::Pixels`]），
//!    4K 截图下一次马赛克的撤销内存开销是几十 KB 而不是 33 MB。

use egui::{
    Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect as Erect, Stroke, StrokeKind, Vec2,
};

use cuter_core::config::ToolKind;
use cuter_core::frame::Frame;
use cuter_core::geom::{Point, Rect, Size};

/// 一个矢量标注。
#[derive(Clone, Debug, PartialEq)]
pub enum Annotation {
    /// 矩形框：位置、描边、可选填充与圆角。
    Rect {
        /// 矩形几何（局部桌面坐标）。
        rect: Erect,
        /// 描边样式。
        stroke: Stroke,
        /// 可选的半透明填充色。
        fill: Option<Color32>,
        /// 圆角半径（像素）。
        rounding: f32,
    },
    /// 椭圆框。
    Ellipse {
        /// 椭圆外接矩形（局部桌面坐标）。
        rect: Erect,
        /// 描边样式。
        stroke: Stroke,
        /// 可选的半透明填充色。
        fill: Option<Color32>,
    },
    /// 直线箭头。
    Arrow {
        /// 起点（局部桌面坐标）。
        from: Pos2,
        /// 终点（局部桌面坐标）。
        to: Pos2,
        /// 箭杆描边样式。
        stroke: Stroke,
        /// 箭头头部长度（像素）。
        head_len: f32,
    },
    /// 自由画笔。
    Freehand {
        /// 笔迹经过的点序列。
        points: Vec<Pos2>,
        /// 笔迹描边样式。
        stroke: Stroke,
    },
    /// 荧光笔（半透明、粗、圆头）。
    Highlighter {
        /// 高亮带经过的点序列。
        points: Vec<Pos2>,
        /// 半透明颜色。
        color: Color32,
        /// 笔画宽度（像素）。
        width: f32,
    },
    /// 文字标注。
    Text {
        /// 文字左上角或基线锚点（局部桌面坐标）。
        pos: Pos2,
        /// 输入的文本（可多行）。
        text: String,
        /// 文字颜色。
        color: Color32,
        /// 字号（逻辑像素）。
        size: f32,
    },
    /// 序号标记（①②③…）。
    Counter {
        /// 圆形徽标中心（局部桌面坐标）。
        center: Pos2,
        /// 徽标序号。
        index: u32,
        /// 文字与底色使用的颜色。
        color: Color32,
        /// 徽标半径（像素）。
        radius: f32,
    },
}

impl Annotation {
    /// 用 egui 画笔绘制到屏幕上（`offset` 为局部 → 全局的平移量）。
    pub fn paint(&self, painter: &Painter, offset: Vec2) {
        match self {
            Self::Rect { .. } => self.paint_rect(painter, offset),
            Self::Ellipse { .. } => self.paint_ellipse(painter, offset),
            Self::Arrow { .. } => self.paint_arrow(painter, offset),
            Self::Freehand { .. } => self.paint_freehand(painter, offset),
            Self::Highlighter { .. } => self.paint_highlighter(painter, offset),
            Self::Text { .. } => self.paint_text(painter, offset),
            Self::Counter { .. } => self.paint_counter(painter, offset),
        }
    }

    /// 矩形：可选填充 + 居中的描边，圆角按 egui 的 `u8` 粒度取整。
    fn paint_rect(&self, painter: &Painter, offset: Vec2) {
        let Self::Rect {
            rect,
            stroke,
            fill,
            rounding,
        } = self
        else {
            return;
        };
        let rect = rect.translate(offset);
        let corner = CornerRadius::same(rounding.round().clamp(0.0, 255.0) as u8);
        if let Some(fill) = fill {
            painter.rect_filled(rect, corner, *fill);
        }
        painter.rect_stroke(rect, corner, *stroke, StrokeKind::Middle);
    }

    /// 椭圆：可选填充 + 描边。
    fn paint_ellipse(&self, painter: &Painter, offset: Vec2) {
        let Self::Ellipse { rect, stroke, fill } = self else {
            return;
        };
        let rect = rect.translate(offset);
        let center = rect.center();
        let radius = rect.size() * 0.5;
        if let Some(fill) = fill {
            painter.add(egui::Shape::ellipse_filled(center, radius, *fill));
        }
        painter.add(egui::Shape::ellipse_stroke(center, radius, *stroke));
    }

    /// 箭头：箭杆 + 两条按箭头长度比例后掠的边。
    fn paint_arrow(&self, painter: &Painter, offset: Vec2) {
        let Self::Arrow {
            from,
            to,
            stroke,
            head_len,
        } = self
        else {
            return;
        };
        let (from, to) = (*from + offset, *to + offset);
        painter.line_segment([from, to], *stroke);
        let dir = to - from;
        let len = dir.length();
        if len <= 1.0 {
            return;
        }
        let unit = dir / len;
        let head_len = head_len.min(len * 0.6);
        let normal = Vec2::new(-unit.y, unit.x);
        // 两条后掠的箭头边
        for side in [1.0_f32, -1.0] {
            let tip_side = to - unit * head_len + normal * (head_len * 0.45 * side);
            painter.line_segment([to, tip_side], *stroke);
        }
    }

    /// 自由画笔：单点画圆点，多点画折线。
    fn paint_freehand(&self, painter: &Painter, offset: Vec2) {
        let Self::Freehand { points, stroke } = self else {
            return;
        };
        if points.len() == 1 {
            painter.circle_filled(points[0] + offset, stroke.width * 0.5, stroke.color);
        } else if points.len() > 1 {
            let pts: Vec<Pos2> = points.iter().map(|p| *p + offset).collect();
            painter.add(egui::Shape::line(pts, *stroke));
        }
    }

    /// 荧光笔：至少两点才成笔，颜色自带 alpha。
    fn paint_highlighter(&self, painter: &Painter, offset: Vec2) {
        let Self::Highlighter {
            points,
            color,
            width,
        } = self
        else {
            return;
        };
        if points.len() > 1 {
            let pts: Vec<Pos2> = points.iter().map(|p| *p + offset).collect();
            painter.add(egui::Shape::line(pts, Stroke::new(*width, *color)));
        }
    }

    /// 文字：左上角对齐。
    fn paint_text(&self, painter: &Painter, offset: Vec2) {
        let Self::Text {
            pos,
            text,
            color,
            size,
        } = self
        else {
            return;
        };
        painter.text(
            *pos + offset,
            Align2::LEFT_TOP,
            text,
            FontId::proportional(*size),
            *color,
        );
    }

    /// 序号标记：实心圆 + 居中的白色序号。
    fn paint_counter(&self, painter: &Painter, offset: Vec2) {
        let Self::Counter {
            center,
            index,
            color,
            radius,
        } = self
        else {
            return;
        };
        let c = *center + offset;
        painter.circle_filled(c, *radius, *color);
        painter.text(
            c,
            Align2::CENTER_CENTER,
            index.to_string(),
            FontId::proportional(*radius * 1.25),
            Color32::WHITE,
        );
    }

    /// 该标注影响的区域（局部坐标），用于局部重绘优化。
    #[must_use]
    pub fn bounds(&self) -> Erect {
        match self {
            Self::Rect { rect, stroke, .. } | Self::Ellipse { rect, stroke, .. } => {
                rect.expand(stroke.width * 0.5 + 1.0)
            }
            Self::Arrow {
                from,
                to,
                stroke,
                head_len,
            } => Erect::from_two_pos(*from, *to).expand(stroke.width * 0.5 + head_len * 0.5),
            Self::Freehand { points, stroke } => {
                bounding_points(points).expand(stroke.width * 0.5 + 1.0)
            }
            Self::Highlighter { points, width, .. } => {
                bounding_points(points).expand(*width * 0.5 + 1.0)
            }
            Self::Text {
                pos, size, text, ..
            } => estimated_text_bounds(*pos, text, *size),
            Self::Counter { center, radius, .. } => {
                Erect::from_center_size(*center, Vec2::splat(radius * 2.0 + 2.0))
            }
        }
    }

    /// 整体平移（用于把画布内容随选区一起移动）。
    pub fn translate(&mut self, delta: Vec2) {
        match self {
            Self::Rect { rect, .. } | Self::Ellipse { rect, .. } => *rect = rect.translate(delta),
            Self::Arrow { from, to, .. } => {
                *from += delta;
                *to += delta;
            }
            Self::Freehand { points, .. } | Self::Highlighter { points, .. } => {
                for p in points.iter_mut() {
                    *p += delta;
                }
            }
            Self::Text { pos, .. } => *pos += delta,
            Self::Counter { center, .. } => *center += delta,
        }
    }
}

fn bounding_points(points: &[Pos2]) -> Erect {
    match points.first() {
        None => Erect::NOTHING,
        Some(first) => points
            .iter()
            .skip(1)
            .fold(Erect::from_min_max(*first, *first), |acc, p| {
                acc.union(Erect::from_min_max(*p, *p))
            }),
    }
}

/// 文本标注的保守包围盒（至少不小于实际栅格化的字形范围）。
///
/// * `\n` 分行，`\r` 按 `flatten` 的排版规则忽略；
/// * 行高与 [`crate::flatten`] 的 `LINE_HEIGHT` 一致（1.35em）；
/// * 每行宽度按字形估算：ASCII 取 1em 上限，非 ASCII（CJK/全角/emoji）取 1.2em。
///   这比旧实现的「全部字符 0.62em、固定一行高」宽/高都更保守，不会截掉下行或宽字符。
pub(crate) fn estimated_text_bounds(pos: Pos2, text: &str, size: f32) -> Erect {
    let size = if size.is_finite() && size > 0.0 {
        size
    } else {
        0.0
    };
    let mut lines = 0usize;
    let mut max_width = 0.0f32;
    for line in text.split('\n') {
        lines += 1;
        let mut width = 0.0f32;
        for ch in line.chars() {
            if ch == '\r' {
                continue;
            }
            width += if ch.is_ascii() { size } else { size * 1.2 };
        }
        max_width = max_width.max(width);
    }
    Erect::from_min_size(pos, Vec2::new(max_width, lines.max(1) as f32 * size * 1.35))
}

/// 撤回栈条目。
///
/// 矢量标注条目直接**持有**被加入的标注本身，这样重做时无需猜测内容，
/// 也让「撤回 → 重做」在两种效果上都成立。
#[derive(Clone, Debug)]
enum UndoEntry {
    /// 新增了一个矢量标注（持有副本以便重做）。
    Annotation(Annotation),
    /// 还原一块像素（马赛克 / 模糊）。
    Pixels {
        rect: Rect,
        before: Vec<u8>,
        after: Vec<u8>,
    },
}

impl UndoEntry {
    /// 该条目持有的像素快照字节数（Annotation 条目只保存一个很小的矢量描述，忽略不计）。
    fn pixel_bytes(&self) -> usize {
        match self {
            Self::Annotation(_) => 0,
            Self::Pixels { before, after, .. } => before.len().saturating_add(after.len()),
        }
    }
}

/// 一次编辑会话的完整状态：底图 + 标注 + 撤回栈。
/// 毛玻璃底图的压暗比例：和遮罩盖在桌面上的那层（`Color32::from_gray(115)`）保持一致。
pub const FROST_DIM: f32 = 115.0 / 255.0;

/// 像素撤销快照（before + after）在 undo/redo 栈中的累计字节预算。
///
/// 单条 Pixels 条目保存前后两块整矩形 RGBA：4K 全屏一次约 66MB；无预算时 100 条上限
/// 可达数 GB。预算超出后从最旧的 undo 条目开始淘汰，最近一步始终保留；条目数量上限
/// `undo_limit` 仍然独立生效。
pub const PIXEL_UNDO_BYTES_BUDGET: usize = 256 * 1024 * 1024;

/// 追加一条文字标注所需的输入（打包参数，避免 push_text 超过 4 个参数）。
#[derive(Clone, Debug)]
pub struct TextMark {
    /// 文字在文档局部坐标系中的位置。
    pub pos: Pos2,
    /// 文字内容（可多行）。
    pub text: String,
    /// 文字颜色。
    pub color: Color32,
    /// 字号（逻辑像素）。
    pub size: f32,
}

/// 一次编辑会话：冻结底图、矢量标注与撤销/重做栈。
pub struct Document {
    /// 文档左上角在虚拟桌面中的全局物理坐标。
    origin: Point,
    /// 底图（已被马赛克/模糊修改）。
    base: Frame,
    /// 第一次施加破坏性像素效果之前的底图快照。
    ///
    /// 懒创建：只有真的做过马赛克/模糊才持有第二份整图；用于 `clear_annotations`
    /// 一次性恢复初始底图（仅靠撤销栈做不到——它会按 `undo_limit` 丢弃旧条目）。
    pristine: Option<Frame>,
    annotations: Vec<Annotation>,
    undo_stack: Vec<UndoEntry>,
    redo_stack: Vec<UndoEntry>,
    texture: Option<egui::TextureHandle>,
    /// 面板底下的毛玻璃底图（按需计算；像素效果改变底图后必须失效重算）。
    frost: Option<egui::TextureHandle>,
    texture_dirty: bool,
    /// 序号标记的下一个编号。
    next_counter: u32,
    /// 撤回栈上限（来自配置，避免长会话把内存吃光）。
    undo_limit: usize,
    /// 像素撤销快照的累计字节预算（默认 [`PIXEL_UNDO_BYTES_BUDGET`]）。
    pixel_undo_budget: usize,
}

impl Document {
    /// 以一块已裁剪的图创建文档。
    #[must_use]
    pub fn new(origin: Point, base: Frame) -> Self {
        Self {
            origin,
            base,
            pristine: None,
            annotations: Vec::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            texture: None,
            frost: None,
            texture_dirty: true,
            next_counter: 1,
            undo_limit: 100,
            pixel_undo_budget: PIXEL_UNDO_BYTES_BUDGET,
        }
    }

    /// 设置撤回栈上限；超出部分按最旧的丢弃。
    ///
    /// 之所以需要上限：几十次「模糊整屏」这类像素效果的撤销条目各自持有一块像素，
    /// 无上限时长时间编辑会把内存撑到几百 MB。
    pub fn set_undo_limit(&mut self, limit: usize) {
        self.undo_limit = limit.clamp(1, 1000);
        self.trim_undo();
    }

    /// 设置像素撤销快照的累计字节预算并立即按新预算裁剪历史（测试/配置入口）。
    ///
    /// 超出预算时从最旧的 undo 条目开始丢弃，redo 栈从「最远的未来」一端裁剪；
    /// 当前最近一步（undo 栈顶）与下一步可重做条目（redo 栈顶）不会被预算淘汰，
    /// 即使单条快照本身就超过预算也是如此。
    pub fn set_pixel_undo_budget(&mut self, bytes: usize) {
        self.pixel_undo_budget = bytes;
        self.trim_undo();
    }

    fn trim_undo(&mut self) {
        while self.undo_stack.len() > self.undo_limit {
            self.undo_stack.remove(0);
        }
        while self.redo_stack.len() > self.undo_limit {
            self.redo_stack.remove(0);
        }

        // 先计入 undo + redo 两栈的全部像素快照；只按条数限制时 100 条 4K 全屏条目
        // 可以吃掉约 6.6GB，这里再按累计字节预算淘汰。
        let mut total = self
            .undo_stack
            .iter()
            .chain(self.redo_stack.iter())
            .fold(0usize, |sum, entry| sum.saturating_add(entry.pixel_bytes()));
        // 从最旧的 undo 条目（front）开始丢弃；保留 undo 栈顶——它对应最近一次 push，
        // 即使它自身超过预算也不能清掉，否则用户连刚做的操作都无法撤销。
        while total > self.pixel_undo_budget && self.undo_stack.len() > 1 {
            let removed = self.undo_stack.remove(0);
            total = total.saturating_sub(removed.pixel_bytes());
        }
        // undo 已经只剩当前一步（或为空）而仍超预算：从 redo 栈 front 淘汰。
        // redo 栈的弹出端是栈顶（下一步要重做的操作）；front 是重做顺序中最远的未来，
        // 丢弃 front 后剩余 redo 仍是连续可重做的一段，undo/redo 状态保持一致。
        while total > self.pixel_undo_budget && self.redo_stack.len() > 1 {
            let removed = self.redo_stack.remove(0);
            total = total.saturating_sub(removed.pixel_bytes());
        }
    }

    /// 文档左上角在虚拟桌面中的全局坐标。
    #[must_use]
    pub fn origin(&self) -> Point {
        self.origin
    }

    /// 局部坐标 → 全局坐标的平移量。
    #[must_use]
    pub fn offset(&self) -> Vec2 {
        Vec2::new(self.origin.x as f32, self.origin.y as f32)
    }

    /// 底图像素尺寸。
    #[must_use]
    pub fn size(&self) -> Size {
        self.base.size()
    }

    /// 当前已应用像素效果的底图（只读）。
    #[must_use]
    pub fn base(&self) -> &Frame {
        &self.base
    }

    /// 当前所有矢量标注（按绘制顺序）。
    #[must_use]
    pub fn annotations(&self) -> &[Annotation] {
        &self.annotations
    }

    /// 文档在局部坐标系中的边界矩形。
    #[must_use]
    pub fn local_bounds(&self) -> Erect {
        Erect::from_min_size(
            Pos2::ZERO,
            Vec2::new(self.size().w as f32, self.size().h as f32),
        )
    }

    /// 文档在全局坐标下的矩形。
    #[must_use]
    pub fn global_bounds(&self) -> Rect {
        Rect::new(self.origin.x, self.origin.y, self.size().w, self.size().h)
    }

    /// 局部 egui 坐标转全局桌面坐标。
    pub fn to_global(&self, local: Pos2) -> Pos2 {
        local + self.offset()
    }

    /// 全局桌面坐标转局部 egui 坐标。
    pub fn to_local(&self, global: Pos2) -> Pos2 {
        global - self.offset()
    }

    // ------------------------------------------------------------------
    // 纹理
    // ------------------------------------------------------------------

    /// 取（必要时重建）底图纹理。
    /// 面板底下那层毛玻璃（懒加载：整帧缩到 1/4、两遍盒式模糊、叠白 10%、压暗到和遮罩一致）。
    ///
    /// 冻结帧在整场遮罩会话里不变，所以这里只算一次；`base` 换新时请重建 `Document`。
    pub fn frost_texture(&mut self, ctx: &egui::Context) -> &egui::TextureHandle {
        if self.frost.is_none() {
            let small = crate::frost::frost(&self.base, 0.25, 6, 2, 0.10, FROST_DIM);
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [small.width() as usize, small.height() as usize],
                small.data(),
            );
            self.frost = Some(ctx.load_texture("cuter-frost", image, egui::TextureOptions::LINEAR));
        }
        self.frost.as_ref().expect("frost 刚在上面建过")
    }

    /// 取（必要时按当前底图重建）缓存的 egui 纹理。
    pub fn texture(&mut self, ctx: &egui::Context) -> &egui::TextureHandle {
        if self.texture_dirty || self.texture.is_none() {
            let image = frame_to_color_image(&self.base);
            match &mut self.texture {
                Some(handle) => handle.set(image, egui::TextureOptions::NEAREST),
                None => {
                    self.texture = Some(ctx.load_texture(
                        "cuter-document",
                        image,
                        egui::TextureOptions::NEAREST,
                    ));
                }
            }
            self.texture_dirty = false;
        }
        self.texture.as_ref().expect("刚刚写入过")
    }

    // ------------------------------------------------------------------
    // 编辑
    // ------------------------------------------------------------------

    /// 追加矢量标注。
    pub fn push_annotation(&mut self, annotation: Annotation) {
        self.undo_stack
            .push(UndoEntry::Annotation(annotation.clone()));
        self.annotations.push(annotation);
        self.redo_stack.clear();
        self.trim_undo();
    }

    /// 申请一个序号标记编号。
    pub fn take_counter_index(&mut self) -> u32 {
        let i = self.next_counter;
        self.next_counter += 1;
        i
    }

    /// 追加文字标注。
    pub fn push_text(&mut self, mark: TextMark) {
        if mark.text.is_empty() {
            return;
        }
        self.push_annotation(Annotation::Text {
            pos: mark.pos,
            text: mark.text,
            color: mark.color,
            size: mark.size,
        });
    }

    /// 对局部矩形施加马赛克（可撤回）。
    pub fn apply_mosaic(&mut self, rect: Rect, block: u32) {
        self.apply_pixel_effect(rect, |frame, rect| frame.mosaic(rect, block));
    }

    /// 对局部矩形施加模糊（可撤回）。
    pub fn apply_blur(&mut self, rect: Rect, radius: u32, passes: u32) {
        self.apply_pixel_effect(rect, |frame, rect| frame.blur(rect, radius, passes));
    }

    fn apply_pixel_effect(&mut self, rect: Rect, effect: impl FnOnce(&mut Frame, Rect)) {
        let rect = rect.intersect(self.base.bounds());
        if rect.is_empty() {
            return;
        }
        let before = self.base.crop(rect).into_data();
        effect(&mut self.base, rect);
        let after = self.base.crop(rect).into_data();
        if before == after {
            return;
        }
        if self.pristine.is_none() {
            // 这是第一次真正改动底图：当前 base 只在 rect 内被改过，用改动前的
            // 局部快照把 rect 还原出来，就得到整张初始底图的副本。
            let mut pristine = self.base.clone();
            if let Ok(patch) = Frame::from_rgba(rect.size(), before.clone()) {
                pristine.blit(&patch, rect.origin());
                self.pristine = Some(pristine);
            }
        }
        self.undo_stack.push(UndoEntry::Pixels {
            rect,
            before,
            after,
        });
        self.redo_stack.clear();
        self.texture_dirty = true;
        // 底图已经变了：缓存的毛玻璃预览随之失效。
        self.frost = None;
        self.trim_undo();
    }

    /// 是否至少有一条可撤销操作。
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    /// 是否至少有一条可重做操作。
    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// 撤销最近一次标注或像素效果；无可撤销项时返回 `false`。
    pub fn undo(&mut self) -> bool {
        let Some(entry) = self.undo_stack.pop() else {
            return false;
        };
        match &entry {
            UndoEntry::Annotation(_) => {
                self.annotations.pop();
            }
            UndoEntry::Pixels { rect, before, .. } => {
                self.restore_pixels(*rect, before);
            }
        }
        self.redo_stack.push(entry);
        true
    }

    /// 重做最近一次被撤销的操作；无可重做项时返回 `false`。
    pub fn redo(&mut self) -> bool {
        let Some(entry) = self.redo_stack.pop() else {
            return false;
        };
        match &entry {
            UndoEntry::Annotation(annotation) => {
                self.annotations.push(annotation.clone());
            }
            UndoEntry::Pixels { rect, after, .. } => {
                self.restore_pixels(*rect, after);
            }
        }
        self.undo_stack.push(entry);
        true
    }

    fn restore_pixels(&mut self, rect: Rect, bytes: &[u8]) {
        if let Ok(patch) = Frame::from_rgba(rect.size(), bytes.to_vec()) {
            self.base.blit(&patch, rect.origin());
            self.texture_dirty = true;
            // 撤销/重做像素效果同样改变了底图。
            self.frost = None;
        }
    }

    /// 清空所有标注，并一并撤销全部马赛克/模糊：底图恢复为初始快照，
    /// 撤销/重做历史全部清空。
    pub fn clear_annotations(&mut self) {
        self.annotations.clear();
        if let Some(pristine) = &self.pristine {
            self.base = pristine.clone();
            self.texture_dirty = true;
            self.frost = None;
        }
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    /// 放弃整块文档（用于切换选区）。
    pub fn reset(&mut self, origin: Point, base: Frame) {
        *self = Self::new(origin, base);
    }

    // ------------------------------------------------------------------
    // 绘制
    // ------------------------------------------------------------------

    /// 只绘制标注（不绘制底图——底图由调用方按需带明暗地绘制，见遮罩实现）。
    ///
    /// `offset` 是「文档坐标 → 目标绘制坐标系」的平移量。遮罩里两者同系，
    /// 传 [`Vec2::ZERO`]；独立预览窗口可以传别的位置。
    pub fn paint_annotations(&self, painter: &Painter, offset: Vec2) {
        // 标注可能被拖到选区之外，交给 egui 的裁剪矩形处理
        let clipped = painter.with_clip_rect(painter.clip_rect());
        for a in &self.annotations {
            a.paint(&clipped, offset);
        }
    }
}

/// `Frame` → egui 纹理数据。
///
/// `Frame` 存的是**直通 alpha**（见 `Frame::blend` / `to_rgba_image`），而 egui 的
/// `ColorImage::pixels` 是预乘 `Color32`，非不透明像素必须换算。
/// 屏幕截图恒为不透明，所以 alpha==255 时仍走 `from_rgba_premultiplied`
/// （此时预乘值等于直通值），省掉逐像素乘法；8M 像素下这能省下约 30 ms。
#[must_use]
pub fn frame_to_color_image(frame: &Frame) -> egui::ColorImage {
    let size = frame.size();
    let pixels: Vec<Color32> = frame
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            if p[3] == 255 {
                Color32::from_rgba_premultiplied(p[0], p[1], p[2], 255)
            } else {
                Color32::from_rgba_unmultiplied(p[0], p[1], p[2], p[3])
            }
        })
        .collect();
    egui::ColorImage {
        size: [size.w as usize, size.h as usize],
        pixels,
        source_size: Vec2::new(size.w as f32, size.h as f32),
    }
}

/// 工具参数集合：当前工具、颜色、线宽等，工具条直接编辑它。
///
/// `PartialEq` 是给"弹窗里改过样式吗"用的：改过才写配置，避免每帧都写盘。
#[derive(Clone, Debug, PartialEq)]
pub struct ToolSettings {
    /// 当前选中的标注工具。
    pub tool: ToolKind,
    /// 当前描边/文字颜色。
    pub color: Color32,
    /// 当前描边粗细（逻辑像素）。
    pub stroke_width: f32,
    /// 矩形/椭圆是否填充半透明底色。
    pub fill_shapes: bool,
    /// 文字字号。
    pub font_size: f32,
    /// 马赛克块大小（像素）。
    pub mosaic_block: u32,
    /// 模糊半径（像素）。
    pub blur_radius: u32,
    /// 序号徽标基准半径（像素）。
    pub counter_radius: f32,
}

impl Default for ToolSettings {
    fn default() -> Self {
        Self {
            tool: ToolKind::Rectangle,
            color: Color32::from_rgb(255, 59, 48),
            stroke_width: 3.0,
            fill_shapes: false,
            font_size: 20.0,
            mosaic_block: 12,
            blur_radius: 10,
            counter_radius: 14.0,
        }
    }
}

impl ToolSettings {
    /// 从配置初始化。
    #[must_use]
    pub fn from_config(cfg: &cuter_core::config::AnnotateConfig) -> Self {
        Self {
            tool: cfg.default_tool,
            color: Color32::from_rgb(
                cfg.stroke_color[0],
                cfg.stroke_color[1],
                cfg.stroke_color[2],
            ),
            stroke_width: cfg.stroke_width,
            fill_shapes: cfg.fill_shapes,
            font_size: cfg.font_size,
            mosaic_block: cfg.mosaic_block,
            blur_radius: cfg.blur_radius,
            counter_radius: 14.0,
        }
    }

    /// 按当前线宽与颜色构造描边样式。
    #[must_use]
    pub fn stroke(&self) -> Stroke {
        Stroke::new(self.stroke_width, self.color)
    }

    /// 荧光笔颜色：原色降低不透明度并提高亮度。
    #[must_use]
    pub fn highlighter_color(&self) -> Color32 {
        let [r, g, b, _] = self.color.to_array();
        Color32::from_rgba_unmultiplied(r, g, b, 110)
    }

    /// 当前工具的填充颜色；未启用填充时返回 `None`。
    #[must_use]
    pub fn fill_color(&self) -> Option<Color32> {
        if self.fill_shapes {
            let [r, g, b, _] = self.color.to_array();
            Some(Color32::from_rgba_unmultiplied(r, g, b, 60))
        } else {
            None
        }
    }
}

/// 常用颜色板（工具条取色弹窗）。
pub const PALETTE: [Color32; 16] = [
    Color32::from_rgb(255, 59, 48),
    Color32::from_rgb(255, 149, 0),
    Color32::from_rgb(255, 204, 0),
    Color32::from_rgb(52, 199, 89),
    Color32::from_rgb(0, 199, 190),
    Color32::from_rgb(0, 122, 255),
    Color32::from_rgb(88, 86, 214),
    Color32::from_rgb(175, 82, 222),
    Color32::WHITE,
    Color32::from_rgb(230, 230, 230),
    Color32::from_rgb(150, 150, 150),
    Color32::from_rgb(80, 80, 80),
    Color32::from_rgb(30, 30, 30),
    Color32::BLACK,
    Color32::from_rgb(255, 45, 85),
    Color32::from_rgb(162, 132, 94),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// 有纹理的底图：马赛克/模糊这类像素效果**必须**在有变化可观测的图上测，
    /// 纯色底图上做马赛克本来就不产生任何差异。
    fn doc() -> Document {
        let size = Size::new(40, 30);
        let mut base = Frame::new(size);
        for y in 0..size.h as i32 {
            for x in 0..size.w as i32 {
                let v = ((x * 7 + y * 13) % 251) as u8;
                base.set_pixel(x, y, [v, v.wrapping_add(97), v.wrapping_add(53), 255]);
            }
        }
        Document::new(Point::new(-100, 50), base)
    }

    /// 纯色底图：用来验证「无变化就不该产生撤回条目」。
    fn uniform_doc() -> Document {
        Document::new(
            Point::new(-100, 50),
            Frame::filled(Size::new(40, 30), [10, 20, 30, 255]),
        )
    }

    #[test]
    fn global_local_roundtrip_uses_origin() {
        let d = doc();
        assert_eq!(d.to_global(Pos2::new(1.0, 2.0)), Pos2::new(-99.0, 52.0));
        assert_eq!(d.to_local(Pos2::new(-99.0, 52.0)), Pos2::new(1.0, 2.0));
        assert_eq!(d.global_bounds(), Rect::new(-100, 50, 40, 30));
    }

    #[test]
    fn mosaic_is_undoable_and_redoable() {
        let mut d = doc();
        let original = d.base().clone();
        d.apply_mosaic(Rect::new(0, 0, 40, 30), 8);
        assert!(d.can_undo());
        assert_ne!(d.base().data(), original.data());

        assert!(d.undo());
        assert_eq!(d.base().data(), original.data());
        assert!(!d.can_undo());
        assert!(d.can_redo());

        assert!(d.redo());
        assert_ne!(d.base().data(), original.data());
    }

    #[test]
    fn mosaic_on_uniform_area_is_a_noop() {
        let mut d = uniform_doc();
        // 纯色区域做马赛克不会改变像素，不应产生撤回条目
        d.apply_mosaic(Rect::new(5, 5, 10, 10), 4);
        assert!(!d.can_undo(), "没有实际变化时不应压入撤回栈");
    }

    #[test]
    fn out_of_bounds_effect_is_ignored() {
        let mut d = doc();
        d.apply_mosaic(Rect::new(500, 500, 10, 10), 4);
        assert!(!d.can_undo());
    }

    #[test]
    fn annotations_are_undone_in_lifo_order() {
        let mut d = doc();
        d.push_annotation(Annotation::Rect {
            rect: Erect::from_min_size(Pos2::ZERO, Vec2::splat(5.0)),
            stroke: Stroke::new(1.0, Color32::RED),
            fill: None,
            rounding: 0.0,
        });
        d.push_annotation(Annotation::Arrow {
            from: Pos2::ZERO,
            to: Pos2::new(10.0, 10.0),
            stroke: Stroke::new(1.0, Color32::RED),
            head_len: 8.0,
        });
        assert_eq!(d.annotations().len(), 2);
        d.undo();
        assert_eq!(d.annotations().len(), 1);
        d.undo();
        assert!(d.annotations().is_empty());
        assert!(!d.undo());
    }

    #[test]
    fn counter_indices_are_monotonic() {
        let mut d = doc();
        assert_eq!(d.take_counter_index(), 1);
        assert_eq!(d.take_counter_index(), 2);
    }

    #[test]
    fn undo_limit_drops_the_oldest_entries() {
        let mut d = doc();
        d.set_undo_limit(3);
        for i in 0..6 {
            d.push_annotation(Annotation::Counter {
                center: Pos2::new(i as f32, 0.0),
                index: i + 1,
                color: Color32::RED,
                radius: 5.0,
            });
        }
        assert_eq!(
            d.annotations().len(),
            6,
            "上限只影响撤回能力，不影响已有标注"
        );

        let mut undone = 0;
        while d.undo() {
            undone += 1;
        }
        assert_eq!(undone, 3, "撤回次数应当被上限限制");
        assert_eq!(d.annotations().len(), 3, "最旧的 3 条应当已经无法撤回");
        assert!(!d.can_undo());
        assert!(d.can_redo());
    }

    #[test]
    fn undo_limit_is_clamped_and_never_zero() {
        let mut d = doc();
        d.set_undo_limit(0);
        // 0 会被夹到 1，否则撤销功能会彻底失效
        d.push_annotation(Annotation::Counter {
            center: Pos2::ZERO,
            index: 1,
            color: Color32::RED,
            radius: 5.0,
        });
        assert!(d.undo());
    }

    #[test]
    fn set_undo_limit_trims_existing_history() {
        let mut d = doc();
        for i in 0..5 {
            d.push_annotation(Annotation::Counter {
                center: Pos2::new(i as f32, 0.0),
                index: i + 1,
                color: Color32::RED,
                radius: 5.0,
            });
        }
        d.set_undo_limit(2);
        let mut undone = 0;
        while d.undo() {
            undone += 1;
        }
        assert_eq!(undone, 2, "调小上限应当立刻裁掉旧历史");
    }

    #[test]
    fn translate_moves_every_variant() {
        let delta = Vec2::new(3.0, -4.0);
        let mut variants = vec![
            Annotation::Rect {
                rect: Erect::from_min_size(Pos2::ZERO, Vec2::splat(4.0)),
                stroke: Stroke::new(1.0, Color32::RED),
                fill: None,
                rounding: 0.0,
            },
            Annotation::Ellipse {
                rect: Erect::from_min_size(Pos2::ZERO, Vec2::splat(4.0)),
                stroke: Stroke::new(1.0, Color32::RED),
                fill: None,
            },
            Annotation::Arrow {
                from: Pos2::ZERO,
                to: Pos2::new(1.0, 1.0),
                stroke: Stroke::new(1.0, Color32::RED),
                head_len: 2.0,
            },
            Annotation::Freehand {
                points: vec![Pos2::ZERO, Pos2::new(1.0, 1.0)],
                stroke: Stroke::new(1.0, Color32::RED),
            },
            Annotation::Highlighter {
                points: vec![Pos2::ZERO],
                color: Color32::YELLOW,
                width: 5.0,
            },
            Annotation::Text {
                pos: Pos2::ZERO,
                text: "x".into(),
                color: Color32::RED,
                size: 12.0,
            },
            Annotation::Counter {
                center: Pos2::ZERO,
                index: 1,
                color: Color32::RED,
                radius: 8.0,
            },
        ];
        for v in &mut variants {
            v.translate(delta);
        }
        // `bounds()` 会在几何之外再外扩 `stroke.width/2 + 1.0`（给抗锯齿留边），
        // 所以期望值必须把这个外扩一起算上。
        let expected = Erect::from_min_size(Pos2::ZERO, Vec2::splat(4.0))
            .translate(delta)
            .expand(1.5);
        assert_eq!(variants[0].bounds().min, expected.min);
        assert_eq!(variants[0].bounds().max, expected.max);
        assert_eq!(
            match &variants[6] {
                Annotation::Counter { center, .. } => *center,
                _ => unreachable!(),
            },
            Pos2::new(3.0, -4.0)
        );
    }

    #[test]
    fn bounds_of_empty_freehand_is_nothing() {
        let a = Annotation::Freehand {
            points: vec![],
            stroke: Stroke::new(1.0, Color32::RED),
        };
        assert!(a.bounds().is_negative());
    }

    #[test]
    fn color_image_matches_frame_size() {
        let f = Frame::filled(Size::new(7, 5), [1, 2, 3, 255]);
        let img = frame_to_color_image(&f);
        assert_eq!(img.size, [7, 5]);
        assert_eq!(img.pixels.len(), 35);
        assert_eq!(
            img.pixels[0],
            Color32::from_rgba_premultiplied(1, 2, 3, 255)
        );
    }

    #[test]
    fn frost_cache_is_invalidated_by_pixel_effects_and_undo_redo() {
        let ctx = egui::Context::default();
        let mut d = doc();
        {
            let _ = d.frost_texture(&ctx);
        }
        assert!(d.frost.is_some(), "首次调用应建立毛玻璃纹理");

        d.apply_mosaic(Rect::new(0, 0, 40, 30), 8);
        assert!(d.frost.is_none(), "马赛克改变底图后毛玻璃纹理必须失效");
        {
            let _ = d.frost_texture(&ctx);
        }

        assert!(d.undo());
        assert!(d.frost.is_none(), "撤销像素效果后毛玻璃纹理必须失效");
        {
            let _ = d.frost_texture(&ctx);
        }

        assert!(d.redo());
        assert!(d.frost.is_none(), "重做像素效果后毛玻璃纹理必须失效");
    }

    #[test]
    fn clear_annotations_reverts_pixel_effects_and_clears_history() {
        let ctx = egui::Context::default();
        let mut d = doc();
        d.set_undo_limit(2);
        let original = d.base().clone();
        d.apply_mosaic(Rect::new(0, 0, 40, 30), 8);
        d.apply_blur(Rect::new(2, 2, 20, 20), 3, 2);
        d.push_annotation(Annotation::Counter {
            center: Pos2::new(5.0, 5.0),
            index: 1,
            color: Color32::RED,
            radius: 5.0,
        });
        assert_ne!(d.base().data(), original.data());
        assert!(d.can_undo());
        {
            let _ = d.frost_texture(&ctx);
        }

        d.clear_annotations();
        assert!(d.annotations().is_empty());
        assert_eq!(
            d.base().data(),
            original.data(),
            "清空应恢复马赛克/模糊之前的初始底图"
        );
        assert!(!d.can_undo(), "破坏性像素效果的撤销条目应被清空");
        assert!(!d.can_redo());
        assert!(d.frost.is_none(), "恢复底图后毛玻璃缓存必须失效");
        assert!(d.texture_dirty, "恢复底图后底图纹理需要重建");

        // 清空后仍可继续编辑，再次清空仍回到同一张初始底图。
        d.apply_blur(Rect::new(0, 0, 40, 30), 2, 1);
        assert_ne!(d.base().data(), original.data());
        assert!(d.can_undo());
        d.clear_annotations();
        assert_eq!(d.base().data(), original.data());
        assert!(!d.can_undo());

        // 没有像素效果时清空只删标注并清历史，不改底图。
        let mut plain = doc();
        let untouched = plain.base().clone();
        plain.push_annotation(Annotation::Text {
            pos: Pos2::ZERO,
            text: "x".into(),
            color: Color32::RED,
            size: 12.0,
        });
        plain.clear_annotations();
        assert!(plain.annotations().is_empty());
        assert_eq!(plain.base().data(), untouched.data());
        assert!(!plain.can_undo());
    }

    #[test]
    fn text_bounds_cover_multiline_and_wide_characters() {
        let multi = Annotation::Text {
            pos: Pos2::new(10.0, 20.0),
            text: "abcd\nefgh".into(),
            color: Color32::WHITE,
            size: 20.0,
        };
        let b = multi.bounds();
        assert!(
            b.height() >= 2.0 * 20.0 * 1.35 - 0.01,
            "两行文本的包围盒高度不能仍按一行算：{b:?}"
        );
        assert!(b.width() >= 4.0 * 20.0 - 0.01, "宽度至少覆盖最长行：{b:?}");
        assert_eq!(b.min, Pos2::new(10.0, 20.0));

        let cjk = Annotation::Text {
            pos: Pos2::ZERO,
            text: "你好世界".into(),
            color: Color32::WHITE,
            size: 20.0,
        };
        let cb = cjk.bounds();
        assert!(
            cb.width() >= 4.0 * 20.0 - 0.01,
            "CJK 宽字符每字约 1em，不能被 0.62em 低估：{cb:?}"
        );
        assert_eq!(cb.height(), 20.0 * 1.35);

        // 行数增加，高度按行累加；\r 不占宽度也不算换行。
        let three_lines = Annotation::Text {
            pos: Pos2::ZERO,
            text: "a\r\nb\nc".into(),
            color: Color32::WHITE,
            size: 10.0,
        };
        let tb = three_lines.bounds();
        assert!(tb.height() >= 3.0 * 10.0 * 1.35 - 0.01);
        assert!(tb.width() >= 10.0 - 0.01);
    }

    #[test]
    fn color_image_converts_straight_alpha_to_premultiplied() {
        // Frame 存直通 alpha：半透明红 (255,0,0,128) 转成 egui 纹理时必须变成
        // 预乘 Color32，否则 GPU 会把它当预乘值再乘一次 alpha / 直接显示过亮的 RGB。
        let frame = Frame::filled(Size::new(2, 1), [255, 0, 0, 128]);
        let img = frame_to_color_image(&frame);
        let got = img.pixels[0].to_array();
        let expected = Color32::from_rgba_unmultiplied(255, 0, 0, 128).to_array();
        assert_eq!(got, expected, "半透明直通像素应换算为预乘 Color32");
        assert!(
            got[0] <= got[3],
            "egui Color32 必须满足预乘不变量 rgb<=a：{got:?}"
        );
        assert!(got[3] > 120 && got[3] < 136, "alpha 不应被改变：{got:?}");

        // 不透明像素仍走原快路径，结果与旧的 from_rgba_premultiplied 完全一致。
        let opaque = Frame::filled(Size::new(1, 1), [1, 2, 3, 255]);
        assert_eq!(
            frame_to_color_image(&opaque).pixels[0],
            Color32::from_rgba_premultiplied(1, 2, 3, 255)
        );
    }

    /// undo + redo 两栈当前持有的像素快照总字节数。
    fn pixel_history_bytes(d: &Document) -> usize {
        d.undo_stack
            .iter()
            .chain(d.redo_stack.iter())
            .fold(0usize, |sum, entry| sum.saturating_add(entry.pixel_bytes()))
    }

    #[test]
    fn pixel_undo_budget_evicts_oldest_and_keeps_redo_consistent() {
        let mut d = doc();
        d.set_undo_limit(100);
        // 40×30×4×2 = 9600 字节/条；预算 20000 只装得下 2 条。
        d.set_pixel_undo_budget(20_000);
        let mut snapshots = vec![d.base().data().to_vec()];
        assert_eq!(pixel_history_bytes(&d), 0);
        for radius in 1..=5u32 {
            d.apply_blur(Rect::new(0, 0, 40, 30), radius, 1);
            let now = d.base().data().to_vec();
            assert_ne!(
                now,
                *snapshots.last().unwrap(),
                "radius={radius} 应实际改变底图"
            );
            snapshots.push(now);
        }
        assert_eq!(d.undo_stack.len(), 2, "预算只应保留最近 2 条像素快照");
        assert_eq!(pixel_history_bytes(&d), 2 * 9600);
        assert!(pixel_history_bytes(&d) <= d.pixel_undo_budget);

        // 最旧的 3 步已被淘汰：只能撤销第 5、4 步，然后回到第 3 步后的状态。
        assert!(d.undo());
        assert_eq!(d.base().data(), snapshots[4].as_slice());
        assert!(d.undo());
        assert_eq!(d.base().data(), snapshots[3].as_slice());
        assert!(!d.undo(), "被预算淘汰的旧步骤不应还能撤销");
        assert!(d.can_redo());

        // 重做顺序与快照必须仍连续正确。
        assert!(d.redo());
        assert_eq!(d.base().data(), snapshots[4].as_slice());
        assert!(d.redo());
        assert_eq!(d.base().data(), snapshots[5].as_slice());
        assert!(!d.redo());
        assert_eq!(pixel_history_bytes(&d), 2 * 9600);
    }

    #[test]
    fn pixel_undo_budget_never_evicts_the_just_pushed_operation() {
        let mut d = doc();
        // 预算小于单条快照（9600 字节）：仍必须保留最近一步，旧步骤全部淘汰。
        d.set_pixel_undo_budget(100);
        let mut snapshots = vec![d.base().data().to_vec()];
        for radius in 1..=3u32 {
            d.apply_blur(Rect::new(0, 0, 40, 30), radius, 1);
            let now = d.base().data().to_vec();
            assert_ne!(now, *snapshots.last().unwrap());
            snapshots.push(now);
            assert_eq!(d.undo_stack.len(), 1, "只应保留当前刚 push 的一条");
            assert_eq!(pixel_history_bytes(&d), 9600);
        }
        assert!(d.undo(), "刚 push 的操作必须始终可撤销");
        assert_eq!(d.base().data(), snapshots[2].as_slice());
        assert!(!d.can_undo());
        assert!(d.redo());
        assert_eq!(d.base().data(), snapshots[3].as_slice());
        assert!(!d.can_redo());
    }

    #[test]
    fn lowering_pixel_undo_budget_after_undo_trims_both_stacks_consistently() {
        let mut d = doc();
        d.set_undo_limit(100);
        let mut snapshots = vec![d.base().data().to_vec()];
        for radius in 1..=4u32 {
            d.apply_blur(Rect::new(0, 0, 40, 30), radius, 1);
            let now = d.base().data().to_vec();
            assert_ne!(now, *snapshots.last().unwrap());
            snapshots.push(now);
        }
        assert_eq!(d.undo_stack.len(), 4);
        // 撤销第 4、3 步：undo=[op1,op2]，redo=[op4,op3]，当前状态为第 2 步后。
        assert!(d.undo());
        assert!(d.undo());
        assert_eq!(d.base().data(), snapshots[2].as_slice());
        assert_eq!(d.undo_stack.len(), 2);
        assert_eq!(d.redo_stack.len(), 2);

        // 预算 20000：总 38400 字节。淘汰 undo front(op1) 与 redo front(op4)，
        // 剩下 undo=[op2]、redo=[op3]，重做顺序仍是连续的 op2 → op3。
        d.set_pixel_undo_budget(20_000);
        assert_eq!(pixel_history_bytes(&d), 2 * 9600);
        assert_eq!(d.undo_stack.len(), 1);
        assert_eq!(d.redo_stack.len(), 1);

        assert!(d.undo());
        assert_eq!(d.base().data(), snapshots[1].as_slice());
        assert!(!d.can_undo());
        assert!(d.redo());
        assert_eq!(d.base().data(), snapshots[2].as_slice());
        assert!(d.redo());
        assert_eq!(d.base().data(), snapshots[3].as_slice());
        assert!(!d.can_redo());
        assert!(pixel_history_bytes(&d) <= 20_000);
    }

    #[test]
    fn pixel_undo_count_limit_still_applies_with_large_budget() {
        let mut d = doc();
        d.set_undo_limit(2);
        d.set_pixel_undo_budget(10 * 1024 * 1024);
        for radius in 1..=4u32 {
            d.apply_blur(Rect::new(0, 0, 40, 30), radius, 1);
        }
        assert_eq!(d.undo_stack.len(), 2, "undo_limit 仍必须按条数截断");
        let mut undone = 0;
        while d.undo() {
            undone += 1;
        }
        assert_eq!(undone, 2);
        assert!(d.can_redo());
    }
}
