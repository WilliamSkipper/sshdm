use crate::apps::AppCommand;
use crate::config::{ThemePalette, is_linux_tty, rgb_to_ansi16};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, RgbaImage};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction as LayoutDirection, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Debug, Clone)]
pub struct FileEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size: u64,
    pub is_parent: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PromptMode {
    None,
    Filter(String),
    GoToPath(String),
    NewEntry(String),
    Rename(String),
    ConfirmDelete,
}

#[derive(Debug, Clone)]
enum FileHit {
    Back,
    Forward,
    Up,
    Home,
    ToggleHidden,
    EditPath,
    Breadcrumb(PathBuf),
}

pub struct FileExplorerApp {
    cwd: PathBuf,
    editor: String,
    entries: Vec<FileEntry>,
    filtered: Vec<usize>,
    list_state: ListState,
    show_hidden: bool,
    filter_query: String,
    prompt: PromptMode,
    preview_title: String,
    preview_lines: Vec<String>,
    preview_image: Option<DynamicImage>,
    preview_image_cache: Option<((u16, u16), RgbaImage)>,
    status_msg: Option<String>,
    last_click: Option<(usize, Instant)>,
    back_stack: Vec<PathBuf>,
    forward_stack: Vec<PathBuf>,
    hits: Vec<(Rect, FileHit)>,
    list_rect: Rect,
}

impl FileExplorerApp {
    pub fn new(start_dir: Option<PathBuf>, editor: String) -> Self {
        let cwd = start_dir
            .filter(|p| p.is_dir())
            .or_else(|| std::env::current_dir().ok())
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("/"));

        let mut app = Self {
            cwd,
            editor,
            entries: Vec::new(),
            filtered: Vec::new(),
            list_state: ListState::default(),
            show_hidden: false,
            filter_query: String::new(),
            prompt: PromptMode::None,
            preview_title: String::new(),
            preview_lines: Vec::new(),
            preview_image: None,
            preview_image_cache: None,
            status_msg: None,
            last_click: None,
            back_stack: Vec::new(),
            forward_stack: Vec::new(),
            hits: Vec::new(),
            list_rect: Rect::default(),
        };
        app.reload();
        app
    }

    pub fn title(&self) -> String {
        format!("Files: {}", self.cwd.display())
    }

    pub fn reload(&mut self) {
        let mut list = Vec::new();
        if let Some(parent) = self.cwd.parent() {
            list.push(FileEntry {
                name: "..".to_string(),
                path: parent.to_path_buf(),
                is_dir: true,
                size: 0,
                is_parent: true,
            });
        }
        list.extend(read_sorted_entries(&self.cwd, self.show_hidden));
        self.entries = list;
        self.apply_filter();
    }

    fn apply_filter(&mut self) {
        let q = self.filter_query.to_ascii_lowercase();
        self.filtered = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                if e.is_parent {
                    q.is_empty()
                } else {
                    q.is_empty() || e.name.to_ascii_lowercase().contains(&q)
                }
            })
            .map(|(i, _)| i)
            .collect();

        if self.filtered.is_empty() {
            self.list_state.select(None);
        } else {
            let cur = self.list_state.selected().unwrap_or(0);
            self.list_state
                .select(Some(cur.min(self.filtered.len().saturating_sub(1))));
        }
        self.refresh_preview();
    }

    fn selected_entry(&self) -> Option<&FileEntry> {
        let sel = self.list_state.selected()?;
        let idx = *self.filtered.get(sel)?;
        self.entries.get(idx)
    }

    fn refresh_preview(&mut self) {
        self.preview_image = None;
        self.preview_image_cache = None;

        let Some(entry) = self.selected_entry().cloned() else {
            self.preview_title = "Preview".to_string();
            self.preview_lines = vec!["(empty)".to_string()];
            return;
        };

        if entry.is_parent {
            self.preview_title = "Parent Directory".to_string();
            self.preview_lines = vec![format!("{}", entry.path.display())];
            return;
        }

        self.preview_title = entry.name.clone();
        if entry.is_dir {
            let sub = read_sorted_entries(&entry.path, self.show_hidden);
            if sub.is_empty() {
                self.preview_lines = vec!["(empty directory)".to_string()];
            } else {
                self.preview_lines = sub
                    .into_iter()
                    .take(80)
                    .map(|e| {
                        if e.is_dir {
                            format!("▸ {}/", e.name)
                        } else {
                            format!("  {}  ({})", e.name, format_size(e.size))
                        }
                    })
                    .collect();
            }
            return;
        }

        if is_image_ext(&entry.path) {
            if entry.size <= 25 * 1024 * 1024 {
                match image::open(&entry.path) {
                    Ok(img) => {
                        let (w, h) = img.dimensions();
                        self.preview_title = format!("{} ({w}x{h})", entry.name);
                        self.preview_image = Some(if w > 480 || h > 480 {
                            img.thumbnail(480, 480)
                        } else {
                            img
                        });
                        self.preview_lines.clear();
                        return;
                    }
                    Err(e) => {
                        self.preview_lines = vec![format!("[Image decode error: {e}]")];
                        return;
                    }
                }
            } else {
                self.preview_lines = vec![format!(
                    "[Image too large to preview — {}]",
                    format_size(entry.size)
                )];
                return;
            }
        }

        self.preview_lines = read_file_preview(&entry.path, entry.size);
    }

    fn move_selection(&mut self, delta: isize) {
        if self.filtered.is_empty() {
            return;
        }
        let len = self.filtered.len() as isize;
        let cur = self.list_state.selected().unwrap_or(0) as isize;
        let next = (cur + delta).clamp(0, len - 1) as usize;
        self.list_state.select(Some(next));
        self.refresh_preview();
    }

    fn navigate_to(&mut self, dir: PathBuf, record_history: bool) {
        if !dir.is_dir() {
            self.status_msg = Some(format!("Not a directory: {}", dir.display()));
            return;
        }
        if dir == self.cwd {
            return;
        }
        if record_history {
            self.back_stack.push(self.cwd.clone());
            self.forward_stack.clear();
        }
        self.cwd = dir;
        self.filter_query.clear();
        self.list_state.select(Some(0));
        self.reload();
    }

    fn go_back(&mut self) {
        if let Some(prev) = self.back_stack.pop() {
            self.forward_stack.push(self.cwd.clone());
            self.navigate_to(prev, false);
        } else {
            self.go_parent();
        }
    }

    fn go_forward(&mut self) {
        if let Some(next) = self.forward_stack.pop() {
            self.back_stack.push(self.cwd.clone());
            self.navigate_to(next, false);
        }
    }

    fn go_home(&mut self) {
        if let Some(home) = dirs::home_dir() {
            self.navigate_to(home, true);
        }
    }

    fn open_selected(&mut self) -> AppCommand {
        let Some(entry) = self.selected_entry().cloned() else {
            return AppCommand::None;
        };
        if entry.is_parent {
            self.go_parent();
            return AppCommand::None;
        }
        if entry.is_dir {
            self.navigate_to(entry.path, true);
            AppCommand::None
        } else if is_image_ext(&entry.path) {
            AppCommand::OpenImage(entry.path)
        } else if is_video_ext(&entry.path) {
            AppCommand::OpenVideo(entry.path)
        } else if is_audio_ext(&entry.path) {
            AppCommand::OpenMusic(entry.path)
        } else {
            let cmd = format!(
                "{} {}",
                self.editor,
                shell_escape(&entry.path.to_string_lossy())
            );
            AppCommand::OpenTerminal {
                cwd: Some(self.cwd.clone()),
                command: Some(cmd),
            }
        }
    }

    fn go_parent(&mut self) {
        if let Some(parent) = self.cwd.parent().map(Path::to_path_buf) {
            let old_name = self
                .cwd
                .file_name()
                .map(|n| n.to_string_lossy().to_string());
            self.navigate_to(parent, true);
            if let Some(name) = old_name
                && let Some(pos) = self
                    .filtered
                    .iter()
                    .position(|&i| self.entries[i].name == name)
            {
                self.list_state.select(Some(pos));
                self.refresh_preview();
            }
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> AppCommand {
        self.status_msg = None;

        match &mut self.prompt {
            PromptMode::Filter(buf) => {
                match key.code {
                    KeyCode::Esc => {
                        self.filter_query.clear();
                        self.prompt = PromptMode::None;
                        self.apply_filter();
                    }
                    KeyCode::Enter => {
                        self.prompt = PromptMode::None;
                    }
                    KeyCode::Backspace => {
                        buf.pop();
                        self.filter_query = buf.clone();
                        self.apply_filter();
                    }
                    KeyCode::Char(c) => {
                        buf.push(c);
                        self.filter_query = buf.clone();
                        self.apply_filter();
                    }
                    _ => {}
                }
                return AppCommand::None;
            }
            PromptMode::GoToPath(buf) => {
                match key.code {
                    KeyCode::Esc => self.prompt = PromptMode::None,
                    KeyCode::Backspace => {
                        buf.pop();
                    }
                    KeyCode::Enter => {
                        let raw = buf.trim().to_string();
                        self.prompt = PromptMode::None;
                        if !raw.is_empty() {
                            let expanded = expand_tilde(&raw);
                            let target = if expanded.is_absolute() {
                                expanded
                            } else {
                                self.cwd.join(expanded)
                            };
                            self.navigate_to(target, true);
                        }
                    }
                    KeyCode::Char(c) => buf.push(c),
                    _ => {}
                }
                return AppCommand::None;
            }
            PromptMode::NewEntry(buf) => {
                match key.code {
                    KeyCode::Esc => self.prompt = PromptMode::None,
                    KeyCode::Backspace => {
                        buf.pop();
                    }
                    KeyCode::Enter => {
                        let name = buf.trim().to_string();
                        self.prompt = PromptMode::None;
                        if !name.is_empty() {
                            let target = self.cwd.join(name.trim_end_matches('/'));
                            let res = if name.ends_with('/') {
                                fs::create_dir_all(&target)
                            } else {
                                File::create(&target).map(|_| ())
                            };
                            match res {
                                Ok(_) => self.reload(),
                                Err(e) => self.status_msg = Some(format!("Create failed: {e}")),
                            }
                        }
                    }
                    KeyCode::Char(c) => buf.push(c),
                    _ => {}
                }
                return AppCommand::None;
            }
            PromptMode::Rename(buf) => {
                match key.code {
                    KeyCode::Esc => self.prompt = PromptMode::None,
                    KeyCode::Backspace => {
                        buf.pop();
                    }
                    KeyCode::Enter => {
                        let new_name = buf.trim().to_string();
                        self.prompt = PromptMode::None;
                        if !new_name.is_empty()
                            && let Some(entry) = self.selected_entry().cloned()
                            && !entry.is_parent
                        {
                            let target = self.cwd.join(&new_name);
                            match fs::rename(&entry.path, &target) {
                                Ok(_) => self.reload(),
                                Err(e) => self.status_msg = Some(format!("Rename failed: {e}")),
                            }
                        }
                    }
                    KeyCode::Char(c) => buf.push(c),
                    _ => {}
                }
                return AppCommand::None;
            }
            PromptMode::ConfirmDelete => {
                match key.code {
                    KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                        self.prompt = PromptMode::None;
                        if let Some(entry) = self.selected_entry().cloned()
                            && !entry.is_parent
                        {
                            let res = if entry.is_dir {
                                fs::remove_dir_all(&entry.path)
                            } else {
                                fs::remove_file(&entry.path)
                            };
                            match res {
                                Ok(_) => self.reload(),
                                Err(e) => self.status_msg = Some(format!("Delete failed: {e}")),
                            }
                        }
                    }
                    _ => self.prompt = PromptMode::None,
                }
                return AppCommand::None;
            }
            PromptMode::None => {}
        }

        // Ctrl+L opens path bar like Nautilus.
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('l') | KeyCode::Char('L'))
        {
            self.prompt = PromptMode::GoToPath(self.cwd.to_string_lossy().to_string());
            return AppCommand::None;
        }

        // Ctrl+H toggles hidden files like Nautilus.
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('h') | KeyCode::Char('H'))
        {
            self.show_hidden = !self.show_hidden;
            self.reload();
            return AppCommand::None;
        }

        match key.code {
            KeyCode::Down | KeyCode::Char('j') => self.move_selection(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_selection(-1),
            KeyCode::PageDown => self.move_selection(10),
            KeyCode::PageUp => self.move_selection(-10),
            KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => return self.open_selected(),
            KeyCode::Backspace | KeyCode::Left | KeyCode::Char('h') => self.go_parent(),
            KeyCode::Char('[') => self.go_back(),
            KeyCode::Char(']') => self.go_forward(),
            KeyCode::Char('~') => self.go_home(),
            KeyCode::Char('g') => {
                self.prompt = PromptMode::GoToPath(self.cwd.to_string_lossy().to_string());
            }
            KeyCode::Char('.') => {
                self.show_hidden = !self.show_hidden;
                self.reload();
            }
            KeyCode::Char('/') => {
                self.prompt = PromptMode::Filter(self.filter_query.clone());
            }
            KeyCode::Char('n') => {
                self.prompt = PromptMode::NewEntry(String::new());
            }
            KeyCode::Char('r') => {
                if let Some(entry) = self.selected_entry()
                    && !entry.is_parent
                {
                    self.prompt = PromptMode::Rename(entry.name.clone());
                }
            }
            KeyCode::Char('d') | KeyCode::Delete => {
                if let Some(entry) = self.selected_entry()
                    && !entry.is_parent
                {
                    self.prompt = PromptMode::ConfirmDelete;
                }
            }
            KeyCode::Char('o') => {
                return AppCommand::OpenTerminal {
                    cwd: Some(self.cwd.clone()),
                    command: None,
                };
            }
            KeyCode::Char('e') => {
                if let Some(entry) = self.selected_entry().cloned()
                    && !entry.is_dir
                {
                    let cmd = format!(
                        "{} {}",
                        self.editor,
                        shell_escape(&entry.path.to_string_lossy())
                    );
                    return AppCommand::OpenTerminal {
                        cwd: Some(self.cwd.clone()),
                        command: Some(cmd),
                    };
                }
            }
            _ => {}
        }
        AppCommand::None
    }

    pub fn handle_mouse(&mut self, mouse: MouseEvent, _inner_area: Rect) -> AppCommand {
        match mouse.kind {
            MouseEventKind::ScrollUp => {
                self.move_selection(-3);
                AppCommand::None
            }
            MouseEventKind::ScrollDown => {
                self.move_selection(3);
                AppCommand::None
            }
            MouseEventKind::Down(MouseButton::Left) => {
                for (rect, target) in self.hits.clone() {
                    if point_in_rect(mouse.column, mouse.row, rect) {
                        match target {
                            FileHit::Back => self.go_back(),
                            FileHit::Forward => self.go_forward(),
                            FileHit::Up => self.go_parent(),
                            FileHit::Home => self.go_home(),
                            FileHit::ToggleHidden => {
                                self.show_hidden = !self.show_hidden;
                                self.reload();
                            }
                            FileHit::EditPath => {
                                self.prompt =
                                    PromptMode::GoToPath(self.cwd.to_string_lossy().to_string());
                            }
                            FileHit::Breadcrumb(path) => self.navigate_to(path, true),
                        }
                        return AppCommand::None;
                    }
                }

                if point_in_rect(mouse.column, mouse.row, self.list_rect) {
                    let row_idx = (mouse.row - self.list_rect.y) as usize;
                    let idx = self.list_state.offset() + row_idx;
                    if idx < self.filtered.len() {
                        let now = Instant::now();
                        let is_double = self.last_click.is_some_and(|(prev, t)| {
                            prev == idx && now.duration_since(t).as_millis() < 450
                        });
                        self.list_state.select(Some(idx));
                        self.refresh_preview();
                        self.last_click = Some((idx, now));
                        if is_double {
                            return self.open_selected();
                        }
                    }
                }
                AppCommand::None
            }
            _ => AppCommand::None,
        }
    }

    pub fn render(&mut self, frame: &mut Frame, area: Rect, _focused: bool, theme: &ThemePalette) {
        self.hits.clear();
        if area.height < 4 || area.width < 12 {
            return;
        }

        let chunks = Layout::default()
            .direction(LayoutDirection::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Min(1),
                Constraint::Length(1),
            ])
            .split(area);

        self.render_nav_bar(frame, chunks[0], theme);

        // Body: File List + optional Preview
        let show_preview = chunks[1].width >= 50;
        let (list_area, preview_area) = if show_preview {
            let cols = Layout::default()
                .direction(LayoutDirection::Horizontal)
                .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
                .split(chunks[1]);
            (cols[0], Some(cols[1]))
        } else {
            (chunks[1], None)
        };

        self.list_rect = list_area;
        let tty = is_linux_tty();
        let dir_glyph = if tty { ">" } else { "▸" };
        let up_glyph = if tty { "^" } else { "↑" };
        let items: Vec<ListItem> = self
            .filtered
            .iter()
            .map(|&idx| {
                let e = &self.entries[idx];
                if e.is_parent {
                    ListItem::new(Line::from(vec![
                        Span::styled(format!(" {up_glyph} "), Style::default().fg(theme.warning)),
                        Span::styled(
                            "../ (parent)",
                            Style::default()
                                .fg(theme.warning)
                                .add_modifier(Modifier::BOLD),
                        ),
                    ]))
                } else if e.is_dir {
                    ListItem::new(Line::from(vec![
                        Span::styled(format!(" {dir_glyph} "), Style::default().fg(theme.accent)),
                        Span::styled(
                            format!("{}/", e.name),
                            Style::default()
                                .fg(theme.accent)
                                .add_modifier(Modifier::BOLD),
                        ),
                    ]))
                } else {
                    ListItem::new(Line::from(vec![
                        Span::raw("   "),
                        Span::styled(e.name.clone(), Style::default().fg(theme.text)),
                        Span::styled(
                            format!("  {}", format_size(e.size)),
                            Style::default().fg(theme.text_dim),
                        ),
                    ]))
                }
            })
            .collect();

        let list = List::new(items).highlight_style(
            Style::default()
                .bg(theme.selection_bg)
                .fg(theme.selection_fg)
                .add_modifier(Modifier::BOLD),
        );
        frame.render_stateful_widget(list, list_area, &mut self.list_state);

        if let Some(prev_area) = preview_area {
            let block = Block::default()
                .borders(Borders::LEFT)
                .border_style(Style::default().fg(theme.border_inactive))
                .title(Span::styled(
                    format!(" {} ", self.preview_title),
                    Style::default().fg(theme.accent_alt),
                ));
            let inner = block.inner(prev_area);
            frame.render_widget(block, prev_area);

            if let Some(img) = &self.preview_image {
                if inner.width > 0 && inner.height > 0 {
                    let key = (inner.width, inner.height);
                    let need_resize = self
                        .preview_image_cache
                        .as_ref()
                        .is_none_or(|(k, _)| *k != key);
                    if need_resize {
                        let resized = img
                            .resize(
                                inner.width as u32,
                                (inner.height as u32) * 2,
                                FilterType::Lanczos3,
                            )
                            .to_rgba8();
                        self.preview_image_cache = Some((key, resized));
                    }
                    if let Some((_, rgba)) = &self.preview_image_cache {
                        render_halfblock_image(frame, inner, rgba, theme.bg);
                    }
                }
            } else {
                let preview_text = self.preview_lines.join("\n");
                let preview = Paragraph::new(preview_text)
                    .style(Style::default().fg(theme.text_dim))
                    .wrap(Wrap { trim: false });
                frame.render_widget(preview, inner);
            }
        }

        // Footer prompt / hints
        let footer_text = match &self.prompt {
            PromptMode::Filter(q) => format!(" Filter: {q}_   (Esc clear, Enter keep)"),
            PromptMode::GoToPath(p) => {
                format!(" Go to path: {p}_   (Enter open, Esc cancel)")
            }
            PromptMode::NewEntry(n) => {
                format!(" New (end with / for dir): {n}_   (Enter create, Esc cancel)")
            }
            PromptMode::Rename(n) => format!(" Rename to: {n}_   (Enter save, Esc cancel)"),
            PromptMode::ConfirmDelete => {
                let name = self
                    .selected_entry()
                    .map(|e| e.name.as_str())
                    .unwrap_or("item");
                format!(" Delete '{name}'? [y/N]")
            }
            PromptMode::None => {
                if let Some(msg) = &self.status_msg {
                    format!(" {msg}")
                } else {
                    " [Bksp/←] Up  [[] Back  []] Fwd  [.] Hidden  [Ctrl+L/g] Path  [o] Term  [e] Edit  [n] New  [r] Ren  [d] Del".to_string()
                }
            }
        };

        let footer_style = match &self.prompt {
            PromptMode::ConfirmDelete => Style::default()
                .fg(theme.danger)
                .add_modifier(Modifier::BOLD),
            PromptMode::None if self.status_msg.is_some() => Style::default().fg(theme.warning),
            PromptMode::None => Style::default().fg(theme.text_dim),
            _ => Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        };
        frame.render_widget(Paragraph::new(footer_text).style(footer_style), chunks[2]);
    }

    fn render_nav_bar(&mut self, frame: &mut Frame, area: Rect, theme: &ThemePalette) {
        frame.render_widget(
            Paragraph::new("").style(Style::default().bg(theme.surface)),
            area,
        );
        let mut x = area.x;
        let max_x = area.x.saturating_add(area.width);

        let tty = is_linux_tty();
        let nav_btns: &[(&str, bool, FileHit)] = &[
            (" < ", !self.back_stack.is_empty(), FileHit::Back),
            (" > ", !self.forward_stack.is_empty(), FileHit::Forward),
            (
                if tty { " ^ " } else { " ↑ " },
                self.cwd.parent().is_some(),
                FileHit::Up,
            ),
            (" ~ ", true, FileHit::Home),
        ];

        for (label, enabled, hit) in nav_btns {
            let style = if *enabled {
                Style::default()
                    .bg(theme.surface)
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().bg(theme.surface).fg(theme.text_dim)
            };
            let start = x;
            let len = draw_seg(frame, &mut x, area.y, max_x, label, style);
            if len > 0 {
                self.hits
                    .push((Rect::new(start, area.y, len, 1), hit.clone()));
            }
        }

        // Right-aligned [Hidden] and [Path] buttons
        let path_btn = " Path ";
        let path_w = path_btn.chars().count() as u16;
        let path_x = max_x.saturating_sub(path_w + 1);
        if path_x > x + 4 {
            let mut px = path_x;
            let len = draw_seg(
                frame,
                &mut px,
                area.y,
                max_x,
                path_btn,
                Style::default()
                    .bg(theme.selection_bg)
                    .fg(theme.accent_alt)
                    .add_modifier(Modifier::BOLD),
            );
            if len > 0 {
                self.hits
                    .push((Rect::new(path_x, area.y, len, 1), FileHit::EditPath));
            }
        }

        let hidden_btn = " Hidden ";
        let hidden_w = hidden_btn.chars().count() as u16;
        let hidden_x = path_x.saturating_sub(hidden_w + 1);
        let right_edge = if hidden_x > x + 4 {
            let mut hx = hidden_x;
            let style = if self.show_hidden {
                Style::default()
                    .bg(theme.selection_bg)
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().bg(theme.surface).fg(theme.text_dim)
            };
            let len = draw_seg(frame, &mut hx, area.y, path_x, hidden_btn, style);
            if len > 0 {
                self.hits
                    .push((Rect::new(hidden_x, area.y, len, 1), FileHit::ToggleHidden));
            }
            hidden_x
        } else {
            path_x
        };

        // Clickable breadcrumb segments between nav buttons and right-aligned buttons
        let crumb_max = right_edge.saturating_sub(1);
        let crumbs = build_breadcrumbs(&self.cwd);
        x = x.saturating_add(1);
        for (i, (label, path)) in crumbs.into_iter().enumerate() {
            if x >= crumb_max {
                break;
            }
            if i > 0 {
                let _ = draw_seg(
                    frame,
                    &mut x,
                    area.y,
                    crumb_max,
                    if tty { " / " } else { " › " },
                    Style::default().bg(theme.surface).fg(theme.text_dim),
                );
            }
            let start = x;
            let is_last = path == self.cwd;
            let style = if is_last {
                Style::default()
                    .bg(theme.surface)
                    .fg(theme.text)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().bg(theme.surface).fg(theme.accent)
            };
            let len = draw_seg(frame, &mut x, area.y, crumb_max, &label, style);
            if len > 0 {
                self.hits
                    .push((Rect::new(start, area.y, len, 1), FileHit::Breadcrumb(path)));
            }
        }
    }
}

fn is_image_ext(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tiff" | "tif"
    )
}

pub(crate) fn is_video_ext(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp4" | "mkv" | "webm" | "avi" | "mov" | "m4v" | "flv" | "wmv" | "ts"
    )
}

pub fn is_audio_ext(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp3" | "flac" | "wav" | "ogg" | "opus" | "m4a" | "aac" | "wma"
    )
}

fn blend_rgba_over_bg(px: [u8; 4], bg: Color) -> Color {
    let (br, bg_g, bb) = match bg {
        Color::Rgb(r, g, b) => (r as u16, g as u16, b as u16),
        Color::White => (255, 255, 255),
        _ => (0, 0, 0),
    };
    let a = px[3] as u16;
    let (r, g, b) = if a == 255 {
        (px[0], px[1], px[2])
    } else if a == 0 {
        (br as u8, bg_g as u8, bb as u8)
    } else {
        let inv = 255 - a;
        (
            ((px[0] as u16 * a + br * inv) / 255) as u8,
            ((px[1] as u16 * a + bg_g * inv) / 255) as u8,
            ((px[2] as u16 * a + bb * inv) / 255) as u8,
        )
    };
    if is_linux_tty() {
        rgb_to_ansi16(r, g, b)
    } else {
        Color::Rgb(r, g, b)
    }
}

fn render_halfblock_image(frame: &mut Frame, area: Rect, img: &RgbaImage, bg: Color) {
    let iw = img.width() as u16;
    let ih = img.height() as u16;
    let cell_h = ih.div_ceil(2);
    let x_off = area.x + area.width.saturating_sub(iw) / 2;
    let y_off = area.y + area.height.saturating_sub(cell_h) / 2;

    let buf = frame.buffer_mut();
    for cy in 0..cell_h.min(area.height) {
        let py_top = (cy * 2) as u32;
        let py_bot = py_top + 1;
        for cx in 0..iw.min(area.width) {
            let top = blend_rgba_over_bg(img.get_pixel(cx as u32, py_top).0, bg);
            let bot = if py_bot < img.height() {
                blend_rgba_over_bg(img.get_pixel(cx as u32, py_bot).0, bg)
            } else {
                bg
            };
            if let Some(cell) = buf.cell_mut((x_off + cx, y_off + cy)) {
                cell.set_char('▀').set_fg(top).set_bg(bot);
            }
        }
    }
}

fn build_breadcrumbs(cwd: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut acc = PathBuf::new();
    for comp in cwd.components() {
        acc.push(comp.as_os_str());
        let label = match comp {
            std::path::Component::RootDir => "/".to_string(),
            _ => comp.as_os_str().to_string_lossy().to_string(),
        };
        out.push((label, acc.clone()));
    }
    out
}

fn expand_tilde(input: &str) -> PathBuf {
    if input == "~"
        && let Some(home) = dirs::home_dir()
    {
        return home;
    }
    if let Some(rest) = input.strip_prefix("~/")
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest);
    }
    PathBuf::from(input)
}

fn point_in_rect(col: u16, row: u16, r: Rect) -> bool {
    col >= r.x
        && col < r.x.saturating_add(r.width)
        && row >= r.y
        && row < r.y.saturating_add(r.height)
}

fn draw_seg(frame: &mut Frame, x: &mut u16, y: u16, max_x: u16, text: &str, style: Style) -> u16 {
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

pub fn read_sorted_entries(dir: &Path, show_hidden: bool) -> Vec<FileEntry> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let meta = entry.metadata();
        let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
        let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        entries.push(FileEntry {
            name,
            path,
            is_dir,
            size,
            is_parent: false,
        });
    }
    entries.sort_by(|a, b| {
        b.is_dir.cmp(&a.is_dir).then_with(|| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        })
    });
    entries
}

pub fn read_file_preview(path: &Path, size: u64) -> Vec<String> {
    let Ok(mut file) = File::open(path) else {
        return vec!["(cannot open file)".to_string()];
    };
    let mut buf = vec![0u8; (size.min(8192)) as usize];
    let Ok(n) = file.read(&mut buf) else {
        return vec!["(read error)".to_string()];
    };
    buf.truncate(n);
    if buf.contains(&0) {
        return vec![format!("[Binary file — {}]", format_size(size))];
    }
    match String::from_utf8(buf) {
        Ok(text) => text.lines().take(120).map(str::to_string).collect(),
        Err(_) => vec![format!("[Non-UTF8 file — {}]", format_size(size))],
    }
}

fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1}G", b / GB)
    } else if b >= MB {
        format!("{:.1}M", b / MB)
    } else if b >= KB {
        format!("{:.1}K", b / KB)
    } else {
        format!("{bytes}B")
    }
}

fn shell_escape(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn sorts_directories_first_and_filters_hidden() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let tmp = std::env::temp_dir().join(format!("ssh_dm_files_test_{unique}"));
        fs::create_dir_all(tmp.join("z_dir")).unwrap();
        fs::write(tmp.join("a_file.txt"), b"hello\nworld").unwrap();
        fs::write(tmp.join(".hidden"), b"secret").unwrap();

        let visible = read_sorted_entries(&tmp, false);
        assert_eq!(visible.len(), 2);
        assert!(visible[0].is_dir);
        assert_eq!(visible[0].name, "z_dir");
        assert_eq!(visible[1].name, "a_file.txt");

        let all = read_sorted_entries(&tmp, true);
        assert_eq!(all.len(), 3);

        let preview = read_file_preview(&tmp.join("a_file.txt"), 11);
        assert_eq!(preview, vec!["hello", "world"]);

        fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn nautilus_history_back_and_forward_works() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let tmp = std::env::temp_dir().join(format!("ssh_dm_nav_test_{unique}"));
        let sub = tmp.join("sub");
        fs::create_dir_all(&sub).unwrap();

        let mut app = FileExplorerApp::new(Some(tmp.clone()), "nano".into());
        assert_eq!(app.cwd, tmp);
        assert_eq!(app.entries[0].name, "..");

        app.navigate_to(sub.clone(), true);
        assert_eq!(app.cwd, sub);

        app.go_back();
        assert_eq!(app.cwd, tmp);

        app.go_forward();
        assert_eq!(app.cwd, sub);

        fs::remove_dir_all(&tmp).unwrap();
    }
}
