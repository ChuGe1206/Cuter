//! 遮罩窗口宿主的纯逻辑零件（阶段 2）。
//!
//! 设计依据见 `docs/superpowers/plans/2026-12-23-overlay-window-host.md`：
//! 不再用 eframe deferred child viewport 承载全屏遮罩，而是让已经存在、拥有 GL
//! 上下文的 eframe **根窗口**临时借作遮罩表面。Win32/DWM 的实际 cloaking、
//! 标题/层级恢复留在 `desktop.rs`；这里只放可单元测试的几何与阶段。

use cuter_core::geom::Rect;

/// 根窗口进入遮罩前的**物理像素**外框（GetWindowRect 语义）。
///
/// 设置窗口的恢复必须用它，而不是 egui 点；主屏 125% 缩放下两者差 1.25 倍。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SavedRootGeometry {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl SavedRootGeometry {
    #[must_use]
    pub const fn from_rect(rect: Rect) -> Self {
        Self {
            left: rect.x,
            top: rect.y,
            right: rect.x + rect.w as i32,
            bottom: rect.y + rect.h as i32,
        }
    }

    #[must_use]
    pub fn to_rect(self) -> Rect {
        Rect {
            x: self.left,
            y: self.top,
            w: (self.right - self.left).max(1) as u32,
            h: (self.bottom - self.top).max(1) as u32,
        }
    }
}

/// 根窗口作为遮罩的呈现阶段。Win32 的实际 cloaking 在 `CuterApp` / `desktop.rs`；
/// 这里保证阶段顺序不散落成魔法 bool。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootOverlayPhase {
    /// 已决定借用根窗口，正在等 eframe 消费旧的 `Visible(false)`，尚未 show。
    Preparing,
    /// 根窗口已由 DWM cloak 并 show，等待根 `ui` 完成冻结帧。
    Cloaked,
    /// 冻结帧已在 cloak 下绘制完成；下一帧 logic 取消 cloak 并确认焦点。
    Painted,
    /// 首帧已画完，根窗口已 reveal，可以交互。
    Revealed,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_geometry_round_trips_physical_pixels() {
        let original = Rect::new(-1600, 42, 780, 596);
        let saved = SavedRootGeometry::from_rect(original);
        assert_eq!(saved.to_rect(), original);
        assert_eq!(saved.left, -1600);
        assert_eq!(saved.bottom, 638);
    }

    #[test]
    fn saved_geometry_clamps_degenerate_rectangles_to_one_pixel() {
        let saved = SavedRootGeometry {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        assert_eq!(saved.to_rect(), Rect::new(0, 0, 1, 1));
    }

    #[test]
    fn root_overlay_phase_is_a_distinct_linear_sequence() {
        let phases = [
            RootOverlayPhase::Preparing,
            RootOverlayPhase::Cloaked,
            RootOverlayPhase::Painted,
            RootOverlayPhase::Revealed,
        ];
        assert_ne!(phases[0], phases[1]);
        assert_ne!(phases[1], phases[2]);
        assert_ne!(phases[2], phases[3]);
        assert_ne!(phases[0], phases[3]);
    }
}
