use crate::config::TilingLayout;
use ratatui::layout::Rect;

pub type WindowId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Down,
    Up,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitTarget {
    WorkspacePill(u8),
    WindowTitlebar(WindowId),
    WindowResizeCorner(WindowId),
    WindowBody(WindowId, Rect),
}

/// Ordered list of hit regions recorded during rendering.
/// Lookup iterates in reverse so top-most floating windows win.
#[derive(Debug, Default, Clone)]
pub struct HitMap {
    regions: Vec<(Rect, HitTarget)>,
}

impl HitMap {
    pub fn clear(&mut self) {
        self.regions.clear();
    }

    pub fn push(&mut self, rect: Rect, target: HitTarget) {
        if rect.width > 0 && rect.height > 0 {
            self.regions.push((rect, target));
        }
    }

    pub fn hit_test(&self, col: u16, row: u16) -> Option<HitTarget> {
        for (rect, target) in self.regions.iter().rev() {
            if col >= rect.x
                && col < rect.x.saturating_add(rect.width)
                && row >= rect.y
                && row < rect.y.saturating_add(rect.height)
            {
                return Some(*target);
            }
        }
        None
    }
}

/// Compute tiled window rectangles according to the chosen `TilingLayout`.
pub fn compute_tiled_rects(
    canvas: Rect,
    ids: &[WindowId],
    gap_x: u16,
    gap_y: u16,
    layout: TilingLayout,
) -> Vec<(WindowId, Rect)> {
    let mut out = Vec::with_capacity(ids.len());
    if ids.is_empty() || canvas.width == 0 || canvas.height == 0 {
        return out;
    }

    let inner = Rect {
        x: canvas.x.saturating_add(gap_x),
        y: canvas.y.saturating_add(gap_y),
        width: canvas.width.saturating_sub(gap_x.saturating_mul(2)),
        height: canvas.height.saturating_sub(gap_y.saturating_mul(2)),
    };

    if inner.width == 0 || inner.height == 0 {
        return out;
    }

    if ids.len() == 1 {
        out.push((ids[0], inner));
        return out;
    }

    match layout {
        TilingLayout::Dwindle => split_recursive(inner, ids, gap_x, gap_y, &mut out),
        TilingLayout::Columns => split_columns(inner, ids, gap_x, &mut out),
        TilingLayout::Rows => split_rows(inner, ids, gap_y, &mut out),
        TilingLayout::MasterLeft => {
            let usable = inner.width.saturating_sub(gap_x);
            let master_w = (usable / 2).max(4);
            let stack_w = usable.saturating_sub(master_w).max(4);
            let master = Rect::new(inner.x, inner.y, master_w, inner.height);
            let stack = Rect::new(
                inner.x.saturating_add(master_w).saturating_add(gap_x),
                inner.y,
                stack_w,
                inner.height,
            );
            out.push((ids[0], master));
            split_rows(stack, &ids[1..], gap_y, &mut out);
        }
        TilingLayout::MasterTop => {
            let usable = inner.height.saturating_sub(gap_y);
            let master_h = (usable / 2).max(3);
            let stack_h = usable.saturating_sub(master_h).max(3);
            let master = Rect::new(inner.x, inner.y, inner.width, master_h);
            let stack = Rect::new(
                inner.x,
                inner.y.saturating_add(master_h).saturating_add(gap_y),
                inner.width,
                stack_h,
            );
            out.push((ids[0], master));
            split_columns(stack, &ids[1..], gap_x, &mut out);
        }
        TilingLayout::Grid => split_grid(inner, ids, gap_x, gap_y, &mut out),
    }
    out
}

fn split_columns(area: Rect, ids: &[WindowId], gap_x: u16, out: &mut Vec<(WindowId, Rect)>) {
    let n = ids.len() as u16;
    let total_gaps = gap_x.saturating_mul(n.saturating_sub(1));
    let usable = area.width.saturating_sub(total_gaps);
    let base_w = (usable / n).max(3);
    let rem = usable % n;
    let mut x = area.x;
    for (i, &id) in ids.iter().enumerate() {
        let extra = if (i as u16) < rem { 1 } else { 0 };
        let w = base_w.saturating_add(extra).min(area.x + area.width - x);
        out.push((id, Rect::new(x, area.y, w.max(1), area.height)));
        x = x
            .saturating_add(w)
            .saturating_add(gap_x)
            .min(area.x + area.width);
    }
}

fn split_rows(area: Rect, ids: &[WindowId], gap_y: u16, out: &mut Vec<(WindowId, Rect)>) {
    let n = ids.len() as u16;
    let total_gaps = gap_y.saturating_mul(n.saturating_sub(1));
    let usable = area.height.saturating_sub(total_gaps);
    let base_h = (usable / n).max(2);
    let rem = usable % n;
    let mut y = area.y;
    for (i, &id) in ids.iter().enumerate() {
        let extra = if (i as u16) < rem { 1 } else { 0 };
        let h = base_h.saturating_add(extra).min(area.y + area.height - y);
        out.push((id, Rect::new(area.x, y, area.width, h.max(1))));
        y = y
            .saturating_add(h)
            .saturating_add(gap_y)
            .min(area.y + area.height);
    }
}

fn split_grid(
    area: Rect,
    ids: &[WindowId],
    gap_x: u16,
    gap_y: u16,
    out: &mut Vec<(WindowId, Rect)>,
) {
    let n = ids.len();
    let cols = (n as f64).sqrt().ceil() as usize;
    let rows = n.div_ceil(cols);
    let total_gap_y = gap_y.saturating_mul(rows.saturating_sub(1) as u16);
    let usable_h = area.height.saturating_sub(total_gap_y);
    let base_h = (usable_h / rows as u16).max(2);
    let rem_h = usable_h % rows as u16;

    let mut y = area.y;
    for (r, chunk) in ids.chunks(cols).enumerate() {
        let extra = if (r as u16) < rem_h { 1 } else { 0 };
        let h = base_h.saturating_add(extra).min(area.y + area.height - y);
        let row_rect = Rect::new(area.x, y, area.width, h.max(1));
        split_columns(row_rect, chunk, gap_x, out);
        y = y
            .saturating_add(h)
            .saturating_add(gap_y)
            .min(area.y + area.height);
    }
}

fn split_recursive(
    area: Rect,
    ids: &[WindowId],
    gap_x: u16,
    gap_y: u16,
    out: &mut Vec<(WindowId, Rect)>,
) {
    if ids.len() == 1 {
        out.push((ids[0], area));
        return;
    }

    // Terminal cells are ~1:2 (width:height), so split horizontally when wider than 2*height.
    let split_horizontal = area.width >= area.height.saturating_mul(2);

    if split_horizontal && area.width >= gap_x.saturating_add(6) {
        let usable = area.width.saturating_sub(gap_x);
        let left_w = (usable / 2).max(3);
        let right_w = usable.saturating_sub(left_w).max(3);
        let left = Rect {
            x: area.x,
            y: area.y,
            width: left_w,
            height: area.height,
        };
        let right = Rect {
            x: area.x.saturating_add(left_w).saturating_add(gap_x),
            y: area.y,
            width: right_w,
            height: area.height,
        };
        out.push((ids[0], left));
        split_recursive(right, &ids[1..], gap_x, gap_y, out);
    } else if area.height >= gap_y.saturating_add(4) {
        let usable = area.height.saturating_sub(gap_y);
        let top_h = (usable / 2).max(2);
        let bot_h = usable.saturating_sub(top_h).max(2);
        let top = Rect {
            x: area.x,
            y: area.y,
            width: area.width,
            height: top_h,
        };
        let bot = Rect {
            x: area.x,
            y: area.y.saturating_add(top_h).saturating_add(gap_y),
            width: area.width,
            height: bot_h,
        };
        out.push((ids[0], top));
        split_recursive(bot, &ids[1..], gap_x, gap_y, out);
    } else {
        // Fallback when terminal is extremely tiny: stack remaining in same area.
        out.push((ids[0], area));
        split_recursive(area, &ids[1..], gap_x, gap_y, out);
    }
}

pub fn centered_floating_rect(bounds: Rect, pct_w: u16, pct_h: u16) -> Rect {
    let w = ((bounds.width as u32 * pct_w as u32) / 100)
        .max(24.min(bounds.width as u32))
        .min(bounds.width as u32) as u16;
    let h = ((bounds.height as u32 * pct_h as u32) / 100)
        .max(8.min(bounds.height as u32))
        .min(bounds.height as u32) as u16;
    let x = bounds.x + bounds.width.saturating_sub(w) / 2;
    let y = bounds.y + bounds.height.saturating_sub(h) / 2;
    Rect {
        x,
        y,
        width: w,
        height: h,
    }
}

pub fn clamp_floating_rect(rect: Rect, bounds: Rect) -> Rect {
    if bounds.width == 0 || bounds.height == 0 {
        return Rect::default();
    }
    let min_w = 24.min(bounds.width);
    let min_h = 8.min(bounds.height);
    let width = rect.width.clamp(min_w, bounds.width);
    let height = rect.height.clamp(min_h, bounds.height);
    let max_x = bounds.x.saturating_add(bounds.width.saturating_sub(width));
    let max_y = bounds
        .y
        .saturating_add(bounds.height.saturating_sub(height));
    let x = rect.x.clamp(bounds.x, max_x);
    let y = rect.y.clamp(bounds.y, max_y);
    Rect {
        x,
        y,
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dwindle_tiles_multiple_windows_without_overlap() {
        let canvas = Rect::new(0, 1, 120, 40);
        for layout in TilingLayout::all() {
            let rects = compute_tiled_rects(canvas, &[1, 2, 3, 4], 1, 0, *layout);
            assert_eq!(rects.len(), 4);

            for i in 0..rects.len() {
                let r1 = rects[i].1;
                assert!(r1.width > 0 && r1.height > 0);
                for (j, (_, r2)) in rects.iter().enumerate().skip(i + 1) {
                    let overlap_x = r1.x < r2.x + r2.width && r2.x < r1.x + r1.width;
                    let overlap_y = r1.y < r2.y + r2.height && r2.y < r1.y + r1.height;
                    assert!(
                        !(overlap_x && overlap_y),
                        "layout {layout:?}: windows {i} and {j} overlapped"
                    );
                }
            }
        }
    }

    #[test]
    fn clamp_floating_enforces_bounds_and_minimums() {
        let bounds = Rect::new(0, 1, 80, 24);
        let tiny = Rect::new(100, 50, 5, 2);
        let clamped = clamp_floating_rect(tiny, bounds);
        assert_eq!(clamped.width, 24);
        assert_eq!(clamped.height, 8);
        assert!(clamped.x + clamped.width <= bounds.x + bounds.width);
        assert!(clamped.y + clamped.height <= bounds.y + bounds.height);
    }
}
