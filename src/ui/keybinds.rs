use crate::config::ThemePalette;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};

#[derive(Default)]
pub struct KeybindsOverlay {
    pub open: bool,
    scroll: u16,
}

impl KeybindsOverlay {
    pub fn toggle(&mut self) {
        self.open = !self.open;
        if self.open {
            self.scroll = 0;
        }
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => self.close(),
            KeyCode::Down | KeyCode::Char('j') => {
                self.scroll = self.scroll.saturating_add(1);
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.scroll = self.scroll.saturating_sub(1);
            }
            KeyCode::PageDown => {
                self.scroll = self.scroll.saturating_add(5);
            }
            KeyCode::PageUp => {
                self.scroll = self.scroll.saturating_sub(5);
            }
            _ => {}
        }
    }

    pub fn render(&self, frame: &mut Frame, bounds: Rect, theme: &ThemePalette) {
        if !self.open || bounds.width < 30 || bounds.height < 10 {
            return;
        }
        let w = 68.min(bounds.width.saturating_sub(4));
        let h = 24.min(bounds.height.saturating_sub(2));
        let area = Rect {
            x: bounds.x + bounds.width.saturating_sub(w) / 2,
            y: bounds.y + bounds.height.saturating_sub(h) / 2,
            width: w,
            height: h,
        };

        frame.render_widget(Clear, area);
        let block = Block::default()
            .title(Span::styled(
                " Keybindings (Esc / q / Alt+K to close) ",
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.border_active))
            .style(Style::default().bg(theme.surface).fg(theme.text));

        let inner = block.inner(area);
        frame.render_widget(block, area);

        let rows: &[(&str, &str)] = &[
            ("APPS & DESKTOP", ""),
            ("Super+T / Alt+T", "Open Terminal"),
            ("Super+E / Alt+E", "Open File Explorer"),
            ("Super+C / Alt+C / F2", "Open Settings"),
            ("Super+B / Alt+B", "Open Brag (system info)"),
            ("Super+A / Alt+A / Space", "Open App Launcher"),
            ("Super+K / Alt+K", "Toggle this Keybinds view"),
            ("F1", "Toggle bottom keyhints bar"),
            (
                "F12 / Super+P / Alt+P",
                "Toggle Input Passthrough (nested ssh-dm)",
            ),
            ("F10 / Super+Shift+Q", "Quit ssh-dm"),
            ("", ""),
            ("WINDOWS & WORKSPACES", ""),
            ("Super+Q / Alt+Q", "Close focused window"),
            ("Super+V / Alt+V", "Toggle Floating / Tiled"),
            ("Super+F / Alt+F", "Toggle Fullscreen"),
            ("Super/Alt + Arrows", "Focus window in direction"),
            (
                "Super/Alt + Shift + Arrows",
                "Move/swap window in direction",
            ),
            ("Super/Alt + 1..9 (or &..ç)", "Switch to workspace 1..9"),
            ("Super/Alt + Shift + 1..9", "Move window to workspace 1..9"),
            ("Ctrl+Space then key", "Leader prefix mode"),
            ("", ""),
            ("FILE EXPLORER", ""),
            ("Enter / Double-click", "Open folder or edit file"),
            ("Backspace / ← / [ / ]", "Parent / History Back / Forward"),
            ("Ctrl+L / g", "Type path directly"),
            ("o / e", "Open folder in Term / Edit file"),
            ("n / r / d / . / /", "New / Rename / Del / Hidden / Filter"),
            ("", ""),
            ("TERMINAL", ""),
            ("Shift+PgUp/PgDn / Wheel", "Scroll terminal scrollback"),
        ];

        let lines: Vec<Line> = rows
            .iter()
            .map(|(k, desc)| {
                if desc.is_empty() && !k.is_empty() {
                    Line::from(Span::styled(
                        format!(" {k}"),
                        Style::default()
                            .fg(theme.accent_alt)
                            .add_modifier(Modifier::BOLD),
                    ))
                } else if k.is_empty() {
                    Line::from("")
                } else {
                    Line::from(vec![
                        Span::styled(
                            format!(" {:<28} ", k),
                            Style::default()
                                .fg(theme.accent)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(*desc, Style::default().fg(theme.text)),
                    ])
                }
            })
            .collect();

        let max_scroll = lines.len().saturating_sub(inner.height as usize) as u16;
        let clamped_scroll = self.scroll.min(max_scroll);

        frame.render_widget(Paragraph::new(lines).scroll((clamped_scroll, 0)), inner);
    }
}
