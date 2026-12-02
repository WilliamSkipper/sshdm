use crate::apps::AppCommand;
use crate::config::{BorderStyle, Config, KittyMode, ThemeName, ThemePalette, TilingLayout};
use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction as LayoutDirection, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem, ListState, Paragraph, Tabs};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    Appearance,
    General,
}

impl SettingsTab {
    fn index(self) -> usize {
        match self {
            SettingsTab::Appearance => 0,
            SettingsTab::General => 1,
        }
    }

    fn toggle(self) -> Self {
        match self {
            SettingsTab::Appearance => SettingsTab::General,
            SettingsTab::General => SettingsTab::Appearance,
        }
    }
}

pub struct SettingsApp {
    config: Config,
    tab: SettingsTab,
    list_state: ListState,
    editing_text: Option<(usize, String)>,
    status_msg: Option<String>,
}

impl SettingsApp {
    pub fn new(config: Config) -> Self {
        let mut list_state = ListState::default();
        list_state.select(Some(0));
        Self {
            config,
            tab: SettingsTab::Appearance,
            list_state,
            editing_text: None,
            status_msg: None,
        }
    }

    pub fn sync_config(&mut self, config: Config) {
        self.config = config;
    }

    fn item_count(&self) -> usize {
        match self.tab {
            SettingsTab::Appearance => 7,
            SettingsTab::General => 11,
        }
    }

    fn move_selection(&mut self, delta: isize) {
        let count = self.item_count() as isize;
        if count == 0 {
            return;
        }
        let cur = self.list_state.selected().unwrap_or(0) as isize;
        let next = (cur + delta).clamp(0, count - 1) as usize;
        self.list_state.select(Some(next));
    }

    fn switch_tab(&mut self, tab: SettingsTab) {
        self.tab = tab;
        self.list_state.select(Some(0));
        self.editing_text = None;
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> AppCommand {
        self.status_msg = None;

        // Inline text edit mode for Shell / Editor / Leader key.
        if let Some((field_idx, ref mut buf)) = self.editing_text {
            match key.code {
                KeyCode::Esc => {
                    self.editing_text = None;
                }
                KeyCode::Backspace => {
                    buf.pop();
                }
                KeyCode::Enter => {
                    let val = buf.trim().to_string();
                    self.editing_text = None;
                    match field_idx {
                        0 if !val.is_empty() => self.config.general.shell = val,
                        1 if !val.is_empty() => self.config.general.editor = val,
                        6 => {
                            self.config.general.leader_key =
                                if val.is_empty() { None } else { Some(val) };
                        }
                        _ => {}
                    }
                    return AppCommand::ApplyConfig(self.config.clone());
                }
                KeyCode::Char(c) => buf.push(c),
                _ => {}
            }
            return AppCommand::None;
        }

        match key.code {
            KeyCode::Tab | KeyCode::BackTab => self.switch_tab(self.tab.toggle()),
            KeyCode::Down | KeyCode::Char('j') => self.move_selection(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_selection(-1),
            KeyCode::Left | KeyCode::Char('h') => return self.adjust_current(-1),
            KeyCode::Right | KeyCode::Char('l') | KeyCode::Enter | KeyCode::Char(' ') => {
                return self.adjust_current(1);
            }
            KeyCode::Char('s') => {
                self.status_msg = Some("Saved config.toml".to_string());
                return AppCommand::SaveConfig(self.config.clone());
            }
            KeyCode::Char('R') => {
                self.config = Config::default();
                self.status_msg = Some("Reset to defaults".to_string());
                return AppCommand::ResetConfig;
            }
            _ => {}
        }

        AppCommand::None
    }

    fn adjust_current(&mut self, dir: isize) -> AppCommand {
        let idx = self.list_state.selected().unwrap_or(0);
        match self.tab {
            SettingsTab::Appearance => {
                match idx {
                    0 => {
                        let all = ThemeName::all();
                        let cur = all
                            .iter()
                            .position(|&t| t == self.config.appearance.theme)
                            .unwrap_or(0) as isize;
                        let next = (cur + dir).rem_euclid(all.len() as isize) as usize;
                        self.config.appearance.theme = all[next];
                    }
                    1 => {
                        let all = BorderStyle::all();
                        let cur = all
                            .iter()
                            .position(|&b| b == self.config.appearance.border_style)
                            .unwrap_or(0) as isize;
                        let next = (cur + dir).rem_euclid(all.len() as isize) as usize;
                        self.config.appearance.border_style = all[next];
                    }
                    2 => {
                        let all = TilingLayout::all();
                        let cur = all
                            .iter()
                            .position(|&l| l == self.config.appearance.tiling_layout)
                            .unwrap_or(0) as isize;
                        let next = (cur + dir).rem_euclid(all.len() as isize) as usize;
                        self.config.appearance.tiling_layout = all[next];
                    }
                    3 => {
                        let g = self.config.appearance.gaps_horizontal as isize + dir;
                        self.config.appearance.gaps_horizontal = g.clamp(0, 6) as u16;
                    }
                    4 => {
                        let g = self.config.appearance.gaps_vertical as isize + dir;
                        self.config.appearance.gaps_vertical = g.clamp(0, 4) as u16;
                    }
                    5 => {
                        self.config.appearance.show_keyhints = !self.config.appearance.show_keyhints
                    }
                    6 => {
                        self.config.appearance.show_sys_stats =
                            !self.config.appearance.show_sys_stats
                    }
                    _ => {}
                }
                AppCommand::ApplyConfig(self.config.clone())
            }
            SettingsTab::General => {
                match idx {
                    0 => {
                        self.editing_text = Some((0, self.config.general.shell.clone()));
                        return AppCommand::None;
                    }
                    1 => {
                        self.editing_text = Some((1, self.config.general.editor.clone()));
                        return AppCommand::None;
                    }
                    2 => {
                        let s = self.config.general.scrollback_lines as isize + dir * 500;
                        self.config.general.scrollback_lines = s.clamp(500, 20000) as usize;
                    }
                    3 => {
                        self.config.general.close_terminal_on_exit =
                            !self.config.general.close_terminal_on_exit;
                    }
                    4 => self.config.general.mouse_enabled = !self.config.general.mouse_enabled,
                    5 => {
                        let all = KittyMode::all();
                        let cur = all
                            .iter()
                            .position(|&m| m == self.config.general.kitty_keyboard)
                            .unwrap_or(0) as isize;
                        let next = (cur + dir).rem_euclid(all.len() as isize) as usize;
                        self.config.general.kitty_keyboard = all[next];
                    }
                    6 => {
                        self.editing_text = Some((
                            6,
                            self.config.general.leader_key.clone().unwrap_or_default(),
                        ));
                        return AppCommand::None;
                    }
                    7 => {
                        self.config.general.themed_prompt = !self.config.general.themed_prompt;
                    }
                    8 => {
                        self.config.general.enable_super = !self.config.general.enable_super;
                    }
                    9 => {
                        self.config.general.enable_alt = !self.config.general.enable_alt;
                    }
                    10 => {
                        self.config.general.azerty_mode = !self.config.general.azerty_mode;
                    }
                    _ => {}
                }
                AppCommand::ApplyConfig(self.config.clone())
            }
        }
    }

    pub fn handle_mouse(&mut self, mouse: MouseEvent, inner_area: Rect) -> AppCommand {
        match mouse.kind {
            MouseEventKind::ScrollUp => self.move_selection(-1),
            MouseEventKind::ScrollDown => self.move_selection(1),
            MouseEventKind::Down(MouseButton::Left) => {
                if mouse.row == inner_area.y {
                    let rel_x = mouse.column.saturating_sub(inner_area.x);
                    if rel_x < 14 {
                        self.switch_tab(SettingsTab::Appearance);
                    } else {
                        self.switch_tab(SettingsTab::General);
                    }
                    return AppCommand::None;
                }
                let list_start_y = inner_area.y.saturating_add(2);
                let list_end_y = inner_area
                    .y
                    .saturating_add(inner_area.height.saturating_sub(1));
                if mouse.row >= list_start_y && mouse.row < list_end_y {
                    let idx = self.list_state.offset() + (mouse.row - list_start_y) as usize;
                    if idx < self.item_count() {
                        self.list_state.select(Some(idx));
                    }
                }
            }
            _ => {}
        }
        AppCommand::None
    }

    pub fn render(&mut self, frame: &mut Frame, area: Rect, _focused: bool, theme: &ThemePalette) {
        if area.height < 4 || area.width < 20 {
            return;
        }

        let chunks = Layout::default()
            .direction(LayoutDirection::Vertical)
            .constraints([
                Constraint::Length(2),
                Constraint::Min(1),
                Constraint::Length(1),
            ])
            .split(area);

        let tabs = Tabs::new(vec!["Appearance", "General"])
            .select(self.tab.index())
            .style(Style::default().fg(theme.text_dim))
            .highlight_style(
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
            );
        frame.render_widget(tabs, chunks[0]);

        let selected = self.list_state.selected();
        let items: Vec<ListItem> = match self.tab {
            SettingsTab::Appearance => vec![
                {
                    let is_sel = selected == Some(0);
                    let row_bg = if is_sel { theme.selection_bg } else { theme.bg };
                    let label_style = if is_sel {
                        Style::default()
                            .bg(row_bg)
                            .fg(theme.selection_fg)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(theme.text)
                    };
                    let val_style = if is_sel {
                        Style::default()
                            .bg(row_bg)
                            .fg(theme.selection_fg)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default()
                            .fg(theme.accent)
                            .add_modifier(Modifier::BOLD)
                    };
                    ListItem::new(Line::from(vec![
                        Span::styled(format!(" {:<24} ", "Theme"), label_style),
                        Span::styled(self.config.appearance.theme.label().to_string(), val_style),
                        Span::styled("  ", Style::default().bg(row_bg)),
                        Span::styled("██", Style::default().bg(row_bg).fg(theme.accent)),
                        Span::styled(" ", Style::default().bg(row_bg)),
                        Span::styled("██", Style::default().bg(row_bg).fg(theme.accent_alt)),
                        Span::styled(" ", Style::default().bg(row_bg)),
                        Span::styled("██", Style::default().bg(row_bg).fg(theme.border_active)),
                        Span::styled(" ", Style::default().bg(row_bg)),
                        Span::styled("██", Style::default().bg(row_bg).fg(theme.success)),
                    ]))
                },
                setting_row(
                    "Border Style",
                    self.config.appearance.border_style.label(),
                    selected == Some(1),
                    theme,
                ),
                setting_row(
                    "Window Layout",
                    self.config.appearance.tiling_layout.label(),
                    selected == Some(2),
                    theme,
                ),
                setting_row(
                    "Horizontal Gaps",
                    &self.config.appearance.gaps_horizontal.to_string(),
                    selected == Some(3),
                    theme,
                ),
                setting_row(
                    "Vertical Gaps",
                    &self.config.appearance.gaps_vertical.to_string(),
                    selected == Some(4),
                    theme,
                ),
                setting_row(
                    "Bottom Keyhints",
                    bool_label(self.config.appearance.show_keyhints),
                    selected == Some(5),
                    theme,
                ),
                setting_row(
                    "Top Bar Sys Stats",
                    bool_label(self.config.appearance.show_sys_stats),
                    selected == Some(6),
                    theme,
                ),
            ],
            SettingsTab::General => vec![
                setting_row(
                    "Default Shell",
                    &self.editing_value(0, &self.config.general.shell),
                    selected == Some(0),
                    theme,
                ),
                setting_row(
                    "Default Editor",
                    &self.editing_value(1, &self.config.general.editor),
                    selected == Some(1),
                    theme,
                ),
                setting_row(
                    "Scrollback Lines",
                    &self.config.general.scrollback_lines.to_string(),
                    selected == Some(2),
                    theme,
                ),
                setting_row(
                    "Close Term on Exit",
                    bool_label(self.config.general.close_terminal_on_exit),
                    selected == Some(3),
                    theme,
                ),
                setting_row(
                    "Mouse Enabled",
                    bool_label(self.config.general.mouse_enabled),
                    selected == Some(4),
                    theme,
                ),
                setting_row(
                    "Kitty Keyboard",
                    self.config.general.kitty_keyboard.label(),
                    selected == Some(5),
                    theme,
                ),
                setting_row(
                    "Leader Key",
                    &self.editing_value(
                        6,
                        self.config
                            .general
                            .leader_key
                            .as_deref()
                            .unwrap_or("(disabled)"),
                    ),
                    selected == Some(6),
                    theme,
                ),
                setting_row(
                    "Themed Prompt",
                    bool_label(self.config.general.themed_prompt),
                    selected == Some(7),
                    theme,
                ),
                setting_row(
                    "Enable Super Key",
                    bool_label(self.config.general.enable_super),
                    selected == Some(8),
                    theme,
                ),
                setting_row(
                    "Enable Alt Key",
                    bool_label(self.config.general.enable_alt),
                    selected == Some(9),
                    theme,
                ),
                setting_row(
                    "AZERTY Mode (TTY)",
                    bool_label(self.config.general.azerty_mode),
                    selected == Some(10),
                    theme,
                ),
            ],
        };

        let list = List::new(items);
        frame.render_stateful_widget(list, chunks[1], &mut self.list_state);

        let footer = if self.editing_text.is_some() {
            Paragraph::new(" Type value and press Enter (Esc to cancel)").style(
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            )
        } else if let Some(msg) = &self.status_msg {
            Paragraph::new(format!(" {msg}")).style(Style::default().fg(theme.success))
        } else {
            Paragraph::new(" [Tab] Section  [Left/Right/Enter] Change  [R] Reset  (auto-saved)")
                .style(Style::default().fg(theme.text_dim))
        };
        frame.render_widget(footer, chunks[2]);
    }

    fn editing_value(&self, field_idx: usize, current: &str) -> String {
        if let Some((idx, buf)) = &self.editing_text
            && *idx == field_idx
        {
            format!("{buf}_")
        } else {
            current.to_string()
        }
    }
}

fn setting_row<'a>(label: &str, value: &str, selected: bool, theme: &ThemePalette) -> ListItem<'a> {
    let label_style = if selected {
        Style::default()
            .bg(theme.selection_bg)
            .fg(theme.selection_fg)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(theme.text)
    };
    let val_style = if selected {
        Style::default()
            .bg(theme.selection_bg)
            .fg(theme.selection_fg)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(theme.accent)
            .add_modifier(Modifier::BOLD)
    };
    ListItem::new(Line::from(vec![
        Span::styled(format!(" {:<24} ", label), label_style),
        Span::styled(value.to_string(), val_style),
    ]))
}

fn bool_label(b: bool) -> &'static str {
    if b { "ON" } else { "OFF" }
}
