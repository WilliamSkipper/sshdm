pub mod layout;

use crate::config::TilingLayout;
use layout::{
    Direction, WindowId, centered_floating_rect, clamp_floating_rect, compute_tiled_rects,
};
use ratatui::layout::Rect;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowMode {
    Tiled,
    Floating(Rect),
}

#[derive(Debug, Clone)]
pub struct WindowMeta {
    pub workspace: usize,
    pub mode: WindowMode,
}

#[derive(Debug, Default, Clone)]
pub struct Workspace {
    pub tiled: Vec<WindowId>,
    pub floating: Vec<WindowId>,
    pub focused: Option<WindowId>,
    pub fullscreen: Option<WindowId>,
}

#[derive(Debug, Default, Clone)]
pub struct WorkspaceLayout {
    pub tiled: Vec<(WindowId, Rect)>,
    pub floating: Vec<(WindowId, Rect)>,
}

impl WorkspaceLayout {
    pub fn all_rects(&self) -> HashMap<WindowId, Rect> {
        let mut map = HashMap::with_capacity(self.tiled.len() + self.floating.len());
        for (id, r) in &self.tiled {
            map.insert(*id, *r);
        }
        for (id, r) in &self.floating {
            map.insert(*id, *r);
        }
        map
    }
}

pub struct WindowManager {
    next_id: WindowId,
    pub workspaces: [Workspace; 9],
    pub active_workspace: usize,
    pub windows: HashMap<WindowId, WindowMeta>,
}

impl Default for WindowManager {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowManager {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            workspaces: std::array::from_fn(|_| Workspace::default()),
            active_workspace: 0,
            windows: HashMap::new(),
        }
    }

    pub fn active_ws(&self) -> &Workspace {
        &self.workspaces[self.active_workspace]
    }

    pub fn active_ws_mut(&mut self) -> &mut Workspace {
        &mut self.workspaces[self.active_workspace]
    }

    pub fn focused_window(&self) -> Option<WindowId> {
        self.active_ws().focused
    }

    pub fn add_window(&mut self, mode: WindowMode) -> WindowId {
        let id = self.next_id;
        self.next_id += 1;
        let ws_idx = self.active_workspace;

        self.windows.insert(
            id,
            WindowMeta {
                workspace: ws_idx,
                mode,
            },
        );

        let ws = &mut self.workspaces[ws_idx];
        match mode {
            WindowMode::Tiled => ws.tiled.push(id),
            WindowMode::Floating(_) => ws.floating.push(id),
        }
        ws.focused = Some(id);
        ws.fullscreen = None;
        id
    }

    pub fn remove_window(&mut self, id: WindowId) {
        let Some(meta) = self.windows.remove(&id) else {
            return;
        };
        let ws = &mut self.workspaces[meta.workspace];
        ws.tiled.retain(|&w| w != id);
        ws.floating.retain(|&w| w != id);
        if ws.fullscreen == Some(id) {
            ws.fullscreen = None;
        }
        if ws.focused == Some(id) {
            ws.focused = ws
                .floating
                .last()
                .copied()
                .or_else(|| ws.tiled.last().copied());
        }
    }

    pub fn focus_window(&mut self, id: WindowId) {
        let Some(meta) = self.windows.get(&id) else {
            return;
        };
        let ws_idx = meta.workspace;
        self.active_workspace = ws_idx;
        let ws = &mut self.workspaces[ws_idx];
        ws.focused = Some(id);

        // Raise floating window to top of z-order when focused.
        if let Some(pos) = ws.floating.iter().position(|&w| w == id) {
            ws.floating.remove(pos);
            ws.floating.push(id);
        }
    }

    pub fn toggle_float(&mut self, id: WindowId, canvas: Rect) {
        let Some(meta) = self.windows.get_mut(&id) else {
            return;
        };
        let ws = &mut self.workspaces[meta.workspace];
        if ws.fullscreen == Some(id) {
            ws.fullscreen = None;
        }
        match meta.mode {
            WindowMode::Tiled => {
                ws.tiled.retain(|&w| w != id);
                ws.floating.push(id);
                meta.mode = WindowMode::Floating(centered_floating_rect(canvas, 70, 72));
            }
            WindowMode::Floating(_) => {
                ws.floating.retain(|&w| w != id);
                ws.tiled.push(id);
                meta.mode = WindowMode::Tiled;
            }
        }
    }

    pub fn toggle_fullscreen(&mut self, id: WindowId) {
        let Some(meta) = self.windows.get(&id) else {
            return;
        };
        let ws = &mut self.workspaces[meta.workspace];
        if ws.fullscreen == Some(id) {
            ws.fullscreen = None;
        } else {
            ws.fullscreen = Some(id);
            ws.focused = Some(id);
        }
    }

    pub fn set_floating_rect(&mut self, id: WindowId, rect: Rect, bounds: Rect) {
        if let Some(meta) = self.windows.get_mut(&id)
            && matches!(meta.mode, WindowMode::Floating(_))
        {
            meta.mode = WindowMode::Floating(clamp_floating_rect(rect, bounds));
        }
    }

    pub fn switch_workspace(&mut self, ws_number_1_based: u8) {
        let idx = ws_number_1_based.saturating_sub(1) as usize;
        if idx < self.workspaces.len() {
            self.active_workspace = idx;
        }
    }

    pub fn move_window_to_workspace(&mut self, id: WindowId, ws_number_1_based: u8) {
        let target_idx = ws_number_1_based.saturating_sub(1) as usize;
        if target_idx >= self.workspaces.len() {
            return;
        }
        let Some(meta) = self.windows.get_mut(&id) else {
            return;
        };
        let old_idx = meta.workspace;
        if old_idx == target_idx {
            return;
        }
        let mode = meta.mode;
        meta.workspace = target_idx;

        let old_ws = &mut self.workspaces[old_idx];
        old_ws.tiled.retain(|&w| w != id);
        old_ws.floating.retain(|&w| w != id);
        if old_ws.fullscreen == Some(id) {
            old_ws.fullscreen = None;
        }
        if old_ws.focused == Some(id) {
            old_ws.focused = old_ws
                .floating
                .last()
                .copied()
                .or_else(|| old_ws.tiled.last().copied());
        }

        let new_ws = &mut self.workspaces[target_idx];
        match mode {
            WindowMode::Tiled => new_ws.tiled.push(id),
            WindowMode::Floating(_) => new_ws.floating.push(id),
        }
        new_ws.focused = Some(id);
        self.active_workspace = target_idx;
    }

    pub fn compute_layout(
        &self,
        canvas: Rect,
        gap_x: u16,
        gap_y: u16,
        tiling_layout: TilingLayout,
    ) -> WorkspaceLayout {
        let ws = self.active_ws();
        if let Some(fs_id) = ws.fullscreen
            && let Some(meta) = self.windows.get(&fs_id)
        {
            return match meta.mode {
                WindowMode::Tiled => WorkspaceLayout {
                    tiled: vec![(fs_id, canvas)],
                    floating: Vec::new(),
                },
                WindowMode::Floating(_) => WorkspaceLayout {
                    tiled: Vec::new(),
                    floating: vec![(fs_id, canvas)],
                },
            };
        }

        let tiled = compute_tiled_rects(canvas, &ws.tiled, gap_x, gap_y, tiling_layout);
        let mut floating = Vec::with_capacity(ws.floating.len());
        for &id in &ws.floating {
            if let Some(meta) = self.windows.get(&id)
                && let WindowMode::Floating(rect) = meta.mode
            {
                floating.push((id, clamp_floating_rect(rect, canvas)));
            }
        }
        WorkspaceLayout { tiled, floating }
    }

    pub fn focus_direction(&mut self, dir: Direction, rects: &HashMap<WindowId, Rect>) {
        let Some(cur_id) = self.focused_window() else {
            return;
        };
        if let Some(target) = nearest_in_direction(cur_id, dir, rects) {
            self.focus_window(target);
        }
    }

    pub fn swap_direction(
        &mut self,
        dir: Direction,
        rects: &HashMap<WindowId, Rect>,
        canvas: Rect,
    ) {
        let Some(cur_id) = self.focused_window() else {
            return;
        };
        if let Some(meta) = self.windows.get_mut(&cur_id)
            && let WindowMode::Floating(orig) = meta.mode
        {
            let next = match dir {
                Direction::Left => Rect {
                    x: orig.x.saturating_sub(4),
                    ..orig
                },
                Direction::Right => Rect {
                    x: orig.x.saturating_add(4),
                    ..orig
                },
                Direction::Up => Rect {
                    y: orig.y.saturating_sub(2),
                    ..orig
                },
                Direction::Down => Rect {
                    y: orig.y.saturating_add(2),
                    ..orig
                },
            };
            meta.mode = WindowMode::Floating(clamp_floating_rect(next, canvas));
            return;
        }
        let Some(target_id) = nearest_in_direction(cur_id, dir, rects) else {
            return;
        };
        let ws = self.active_ws_mut();
        if let (Some(a), Some(b)) = (
            ws.tiled.iter().position(|&w| w == cur_id),
            ws.tiled.iter().position(|&w| w == target_id),
        ) {
            ws.tiled.swap(a, b);
        }
    }

    pub fn active_window_ids(&self) -> Vec<WindowId> {
        let ws = self.active_ws();
        let mut ids = ws.tiled.clone();
        ids.extend_from_slice(&ws.floating);
        ids
    }
}

fn nearest_in_direction(
    cur_id: WindowId,
    dir: Direction,
    rects: &HashMap<WindowId, Rect>,
) -> Option<WindowId> {
    let cur = rects.get(&cur_id)?;
    let cx = cur.x as i32 + (cur.width as i32) / 2;
    let cy = cur.y as i32 + (cur.height as i32) / 2;

    let mut best: Option<(i64, WindowId)> = None;
    for (&id, r) in rects {
        if id == cur_id {
            continue;
        }
        let rx = r.x as i32 + (r.width as i32) / 2;
        let ry = r.y as i32 + (r.height as i32) / 2;
        let dx = rx - cx;
        let dy = ry - cy;

        let valid = match dir {
            Direction::Left => dx < 0,
            Direction::Right => dx > 0,
            Direction::Up => dy < 0,
            Direction::Down => dy > 0,
        };
        if !valid {
            continue;
        }

        // Penalize off-axis distance slightly more so directional focus feels natural.
        let dist = match dir {
            Direction::Left | Direction::Right => (dx.abs() as i64) + (dy.abs() as i64) * 2,
            Direction::Up | Direction::Down => (dy.abs() as i64) + (dx.abs() as i64) * 2,
        };
        if best.is_none_or(|(b_dist, _)| dist < b_dist) {
            best = Some((dist, id));
        }
    }
    best.map(|(_, id)| id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_switching_and_moving_windows() {
        let mut wm = WindowManager::new();
        let w1 = wm.add_window(WindowMode::Tiled);
        let w2 = wm.add_window(WindowMode::Tiled);
        assert_eq!(wm.active_workspace, 0);
        assert_eq!(wm.focused_window(), Some(w2));

        wm.move_window_to_workspace(w2, 2);
        assert_eq!(wm.active_workspace, 1);
        assert_eq!(wm.workspaces[0].tiled, vec![w1]);
        assert_eq!(wm.workspaces[1].tiled, vec![w2]);
        assert_eq!(wm.workspaces[0].focused, Some(w1));
    }

    #[test]
    fn toggle_float_moves_between_lists() {
        let mut wm = WindowManager::new();
        let canvas = Rect::new(0, 1, 100, 40);
        let w1 = wm.add_window(WindowMode::Tiled);
        wm.toggle_float(w1, canvas);
        assert!(wm.active_ws().tiled.is_empty());
        assert_eq!(wm.active_ws().floating, vec![w1]);
        wm.toggle_float(w1, canvas);
        assert_eq!(wm.active_ws().tiled, vec![w1]);
        assert!(wm.active_ws().floating.is_empty());
    }
}
