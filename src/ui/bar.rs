use crate::config::{ThemePalette, is_linux_tty};
use crate::wm::WindowManager;
use crate::wm::layout::{HitMap, HitTarget};
use chrono::Local;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

pub struct SysStats {
    pub cpu_pct: f32,
    pub mem_pct: f32,
    pub is_ssh: bool,
}

pub struct TopBarState<'a> {
    pub wm: &'a WindowManager,
    pub theme: &'a ThemePalette,
    pub leader_active: bool,
    pub passthrough_active: bool,
    pub show_sys_stats: bool,
    pub stats: &'a SysStats,
}

pub fn render_top_bar(
    frame: &mut Frame,
    area: Rect,
    state: &TopBarState<'_>,
    hit_map: &mut HitMap,
) {
    let wm = state.wm;
    let theme = state.theme;
    let leader_active = state.leader_active;
    let show_sys_stats = state.show_sys_stats;
    let stats = state.stats;
    if area.height == 0 || area.width == 0 {
        return;
    }

    // Paint full bar background first.
    frame.render_widget(
        Paragraph::new("").style(Style::default().bg(theme.bar_bg).fg(theme.bar_fg)),
        area,
    );

    let mut x = area.x.saturating_add(1);
    let max_x = area.x.saturating_add(area.width);

    // Workspace pills (show 1..=5 plus any occupied 6..=9)
    for ws_idx in 0..9usize {
        let ws = &wm.workspaces[ws_idx];
        let occupied = !ws.tiled.is_empty() || !ws.floating.is_empty();
        let active = ws_idx == wm.active_workspace;
        if ws_idx >= 5 && !occupied && !active {
            continue;
        }
        let ws_num = (ws_idx + 1) as u8;
        let label = if occupied && !active {
            if is_linux_tty() {
                format!(" {ws_num}* ")
            } else {
                format!(" {ws_num}• ")
            }
        } else {
            format!(" {ws_num} ")
        };
        let style = if active {
            Style::default()
                .bg(theme.accent)
                .fg(theme.bar_bg)
                .add_modifier(Modifier::BOLD)
        } else if occupied {
            Style::default()
                .bg(theme.surface)
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().bg(theme.bar_bg).fg(theme.text_dim)
        };
        let start_x = x;
        let drawn = draw_segment(frame, &mut x, area.y, max_x, &label, style);
        if drawn > 0 {
            hit_map.push(
                Rect::new(start_x, area.y, drawn, 1),
                HitTarget::WorkspacePill(ws_num),
            );
        }
        x = x.saturating_add(1);
    }

    // Build right-aligned status segments first to know remaining center space.
    let mut right_items: Vec<(String, Style)> = Vec::new();
    if state.passthrough_active {
        right_items.push((
            " PASSTHROUGH (F12) ".to_string(),
            Style::default()
                .bg(theme.warning)
                .fg(theme.bar_bg)
                .add_modifier(Modifier::BOLD),
        ));
    }
    if leader_active {
        right_items.push((
            " LEADER ".to_string(),
            Style::default()
                .bg(theme.warning)
                .fg(theme.bar_bg)
                .add_modifier(Modifier::BOLD),
        ));
    }

    if show_sys_stats {
        right_items.push((
            format!(" CPU {:>2.0}% MEM {:>2.0}% ", stats.cpu_pct, stats.mem_pct),
            Style::default().bg(theme.bar_bg).fg(theme.text_dim),
        ));
    }
    if stats.is_ssh {
        right_items.push((
            " SSH ".to_string(),
            Style::default()
                .bg(theme.danger)
                .fg(theme.bar_bg)
                .add_modifier(Modifier::BOLD),
        ));
    }
    let clock = Local::now().format(" %H:%M ").to_string();
    right_items.push((
        clock,
        Style::default()
            .bg(theme.bar_bg)
            .fg(theme.bar_fg)
            .add_modifier(Modifier::BOLD),
    ));

    let total_right_w: u16 = right_items
        .iter()
        .map(|(s, _)| s.chars().count() as u16 + 1)
        .sum();
    let right_start = max_x.saturating_sub(total_right_w);

    // Draw right-aligned segments
    let mut rx = right_start.max(x);
    for (label, style) in right_items {
        if rx >= max_x {
            break;
        }
        let _ = draw_segment(frame, &mut rx, area.y, max_x, &label, style);
        rx = rx.saturating_add(1);
    }
}

pub fn render_bottom_hints(frame: &mut Frame, area: Rect, theme: &ThemePalette) {
    if area.height == 0 || area.width == 0 {
        return;
    }
    let sep_str = if is_linux_tty() { " | " } else { " · " };
    let sep = Span::styled(sep_str, Style::default().fg(theme.border_inactive));
    let hints = Line::from(vec![
        Span::styled(" Alt+ ", Style::default().fg(theme.text_dim)),
        Span::styled("t", Style::default().fg(theme.accent)),
        Span::styled(" Term", Style::default().fg(theme.text_dim)),
        sep.clone(),
        Span::styled("e", Style::default().fg(theme.accent)),
        Span::styled(" Files", Style::default().fg(theme.text_dim)),
        sep.clone(),
        Span::styled("a", Style::default().fg(theme.accent)),
        Span::styled(" Apps", Style::default().fg(theme.text_dim)),
        sep.clone(),
        Span::styled("c", Style::default().fg(theme.accent)),
        Span::styled(" Settings", Style::default().fg(theme.text_dim)),
        sep.clone(),
        Span::styled("k", Style::default().fg(theme.accent)),
        Span::styled(" Keybinds", Style::default().fg(theme.text_dim)),
        sep.clone(),
        Span::styled("q", Style::default().fg(theme.accent)),
        Span::styled(" Close", Style::default().fg(theme.text_dim)),
        sep,
        Span::styled("F10", Style::default().fg(theme.danger)),
        Span::styled(" Quit", Style::default().fg(theme.text_dim)),
    ]);
    frame.render_widget(
        Paragraph::new(hints).style(Style::default().bg(theme.bar_bg)),
        area,
    );
}

fn draw_segment(
    frame: &mut Frame,
    x: &mut u16,
    y: u16,
    max_x: u16,
    text: &str,
    style: Style,
) -> u16 {
    if *x >= max_x {
        return 0;
    }
    let avail = max_x - *x;
    let clipped: String = text.chars().take(avail as usize).collect();
    let len = clipped.chars().count() as u16;
    if len == 0 {
        return 0;
    }
    frame.render_widget(
        Paragraph::new(clipped).style(style),
        Rect::new(*x, y, len, 1),
    );
    *x = x.saturating_add(len);
    len
}
