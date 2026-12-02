use crate::config::ThemePalette;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction as LayoutDirection, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, List, ListItem, ListState, Paragraph};

#[derive(Debug, Clone)]
pub enum LaunchTarget {
    BuiltInTerminal,
    BuiltInFiles,
    BuiltInSettings,
    BuiltInBrag,
    Command(String),
}

#[derive(Debug, Clone)]
struct LauncherEntry {
    label: String,
    description: String,
    target: LaunchTarget,
}

pub struct AppLauncher {
    pub open: bool,
    query: String,
    entries: Vec<LauncherEntry>,
    filtered: Vec<usize>,
    list_state: ListState,
}

impl Default for AppLauncher {
    fn default() -> Self {
        Self::new()
    }
}

impl AppLauncher {
    pub fn new() -> Self {
        let entries = vec![
            LauncherEntry {
                label: "Terminal".into(),
                description: "New embedded PTY shell".into(),
                target: LaunchTarget::BuiltInTerminal,
            },
            LauncherEntry {
                label: "File Explorer".into(),
                description: "Built-in dual-pane file browser".into(),
                target: LaunchTarget::BuiltInFiles,
            },
            LauncherEntry {
                label: "Settings".into(),
                description: "Theme, layout & keybind editor".into(),
                target: LaunchTarget::BuiltInSettings,
            },
            LauncherEntry {
                label: "Brag".into(),
                description: "System info & OS ASCII art".into(),
                target: LaunchTarget::BuiltInBrag,
            },
            LauncherEntry {
                label: "btop".into(),
                description: "Run btop inside a terminal window".into(),
                target: LaunchTarget::Command("btop".into()),
            },
            LauncherEntry {
                label: "htop".into(),
                description: "Run htop inside a terminal window".into(),
                target: LaunchTarget::Command("htop".into()),
            },
            LauncherEntry {
                label: "nvim".into(),
                description: "Run Neovim inside a terminal window".into(),
                target: LaunchTarget::Command("nvim".into()),
            },
        ];
        let mut launcher = Self {
            open: false,
            query: String::new(),
            entries,
            filtered: Vec::new(),
            list_state: ListState::default(),
        };
        launcher.refilter();
        launcher
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
        if self.open {
            self.query.clear();
            self.refilter();
        }
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    fn refilter(&mut self) {
        let q = self.query.trim().to_ascii_lowercase();
        self.filtered = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                q.is_empty()
                    || e.label.to_ascii_lowercase().contains(&q)
                    || e.description.to_ascii_lowercase().contains(&q)
            })
            .map(|(i, _)| i)
            .collect();
        if self.filtered.is_empty() {
            self.list_state.select(None);
        } else {
            self.list_state.select(Some(0));
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Option<LaunchTarget> {
        match key.code {
            KeyCode::Esc => {
                self.close();
                None
            }
            KeyCode::Down => {
                if !self.filtered.is_empty() {
                    let cur = self.list_state.selected().unwrap_or(0);
                    let next = (cur + 1).min(self.filtered.len() - 1);
                    self.list_state.select(Some(next));
                }
                None
            }
            KeyCode::Up => {
                if !self.filtered.is_empty() {
                    let cur = self.list_state.selected().unwrap_or(0);
                    self.list_state.select(Some(cur.saturating_sub(1)));
                }
                None
            }
            KeyCode::Backspace => {
                self.query.pop();
                self.refilter();
                None
            }
            KeyCode::Enter => {
                let chosen = if let Some(sel) = self.list_state.selected()
                    && let Some(&idx) = self.filtered.get(sel)
                {
                    Some(self.entries[idx].target.clone())
                } else if !self.query.trim().is_empty() {
                    Some(LaunchTarget::Command(self.query.trim().to_string()))
                } else {
                    None
                };
                if chosen.is_some() {
                    self.close();
                }
                chosen
            }
            KeyCode::Char(c) => {
                self.query.push(c);
                self.refilter();
                None
            }
            _ => None,
        }
    }

    pub fn render(&mut self, frame: &mut Frame, bounds: Rect, theme: &ThemePalette) {
        if !self.open || bounds.width < 24 || bounds.height < 10 {
            return;
        }
        let w = 56.min(bounds.width.saturating_sub(4));
        let h = 14.min(bounds.height.saturating_sub(2));
        let area = Rect {
            x: bounds.x + bounds.width.saturating_sub(w) / 2,
            y: bounds.y + bounds.height.saturating_sub(h) / 2,
            width: w,
            height: h,
        };

        frame.render_widget(Clear, area);
        let block = Block::default()
            .title(Span::styled(
                " App Launcher & Command Palette ",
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

        let chunks = Layout::default()
            .direction(LayoutDirection::Vertical)
            .constraints([Constraint::Length(1), Constraint::Min(1)])
            .split(inner);

        let prompt = Paragraph::new(Line::from(vec![
            Span::styled(
                " > ",
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("{}_", self.query), Style::default().fg(theme.text)),
        ]));
        frame.render_widget(prompt, chunks[0]);

        if self.filtered.is_empty() && !self.query.trim().is_empty() {
            let run_custom = Paragraph::new(format!(
                " Run '{}' in new Terminal window (Enter)",
                self.query.trim()
            ))
            .style(Style::default().fg(theme.success));
            frame.render_widget(run_custom, chunks[1]);
        } else {
            let items: Vec<ListItem> = self
                .filtered
                .iter()
                .map(|&idx| {
                    let e = &self.entries[idx];
                    ListItem::new(Line::from(vec![
                        Span::styled(
                            format!(" {:<15} ", e.label),
                            Style::default().fg(theme.text).add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(e.description.clone(), Style::default().fg(theme.text_dim)),
                    ]))
                })
                .collect();
            let list = List::new(items).highlight_style(
                Style::default()
                    .bg(theme.selection_bg)
                    .fg(theme.selection_fg),
            );
            frame.render_stateful_widget(list, chunks[1], &mut self.list_state);
        }
    }
}
