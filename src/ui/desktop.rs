use crate::apps::brag::BragApp;
use crate::apps::files::FileExplorerApp;
use crate::apps::media::ImageViewerApp;
use crate::apps::music::MusicPlayerApp;
use crate::apps::settings::SettingsApp;
use crate::apps::terminal::{PtySignal, TerminalApp, write_theme_prompt_files};
use crate::apps::video::VideoPlayerApp;
use crate::apps::{AppCommand, AppInstance};
use crate::config::{Action, Config, ThemePalette, is_linux_tty};
use crate::input::{InputRouter, RouteResult};
use crate::ui::bar::{SysStats, TopBarState, render_bottom_hints, render_top_bar};
use crate::ui::keybinds::KeybindsOverlay;
use crate::ui::launcher::{AppLauncher, LaunchTarget};
use crate::wm::layout::{Direction, HitMap, HitTarget, WindowId};
use crate::wm::{WindowManager, WindowMode};
use crossterm::event::{Event, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction as LayoutDirection, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use sysinfo::System;

#[derive(Debug, Clone, Copy)]
enum DragState {
    Move {
        id: WindowId,
        offset_x: u16,
        offset_y: u16,
    },
    Resize {
        id: WindowId,
        start_col: u16,
        start_row: u16,
        orig_rect: Rect,
    },
}

pub struct DesktopApp {
    pub config: Config,
    pub router: InputRouter,
    pub wm: WindowManager,
    pub apps: HashMap<WindowId, AppInstance>,
    pub launcher: AppLauncher,
    pub keybinds_overlay: KeybindsOverlay,
    pub hit_map: HitMap,
    pub should_quit: bool,
    pty_tx: mpsc::Sender<PtySignal>,
    pty_rx: mpsc::Receiver<PtySignal>,
    last_canvas: Rect,
    drag: Option<DragState>,
    sys: Option<System>,
    last_stats_refresh: Instant,
    sys_stats: SysStats,
}

impl DesktopApp {
    pub fn new(config: Config) -> Self {
        let (pty_tx, pty_rx) = mpsc::channel();
        let router = InputRouter::from_config(&config);
        let mut sys = System::new().ok();
        if let Some(s) = &mut sys {
            s.refresh_cpu_usage();
            s.refresh_memory();
        }
        let is_ssh =
            std::env::var_os("SSH_CONNECTION").is_some() || std::env::var_os("SSH_TTY").is_some();

        write_theme_prompt_files(&config.theme_palette());
        Self {
            config,
            router,
            wm: WindowManager::new(),
            apps: HashMap::new(),
            launcher: AppLauncher::new(),
            keybinds_overlay: KeybindsOverlay::default(),
            hit_map: HitMap::default(),
            should_quit: false,
            pty_tx,
            pty_rx,
            last_canvas: Rect::new(0, 1, 80, 22),
            drag: None,
            sys,
            last_stats_refresh: Instant::now(),
            sys_stats: SysStats {
                cpu_pct: 0.0,
                mem_pct: 0.0,
                is_ssh,
            },
        }
    }

    pub fn spawn_initial_terminal(&mut self) {
        self.open_terminal(None, None);
    }

    pub fn tick_background(&mut self) -> bool {
        let mut dirty = false;
        while let Ok(sig) = self.pty_rx.try_recv() {
            dirty = true;
            if let PtySignal::Exited(id) = sig
                && let Some(AppInstance::Terminal(term)) = self.apps.get(&id)
                && term.should_auto_close()
            {
                self.close_window(id);
            }
        }

        for app in self.apps.values_mut() {
            match app {
                AppInstance::Music(m) => {
                    if m.tick() {
                        dirty = true;
                    }
                }
                AppInstance::Video(v) => {
                    if v.tick() {
                        dirty = true;
                    }
                }
                _ => {}
            }
        }

        if self.config.appearance.show_sys_stats
            && self.last_stats_refresh.elapsed() >= Duration::from_secs(2)
            && let Some(sys) = &mut self.sys
        {
            self.last_stats_refresh = Instant::now();
            sys.refresh_cpu_usage();
            sys.refresh_memory();
            let cpu = sys.global_cpu_usage();
            let total_mem = sys.total_memory().max(1) as f32;
            let used_mem = sys.used_memory() as f32;
            self.sys_stats.cpu_pct = cpu;
            self.sys_stats.mem_pct = (used_mem / total_mem) * 100.0;
            dirty = true;
        }
        dirty
    }

    pub fn handle_event(&mut self, event: Event) {
        match event {
            Event::Key(key) => self.handle_key(key),
            Event::Paste(text) => {
                if let Some(id) = self.wm.focused_window()
                    && let Some(app) = self.apps.get_mut(&id)
                {
                    app.handle_paste(&text);
                }
            }
            Event::Mouse(mouse) => self.handle_mouse(mouse),
            Event::Resize(_, _) => {}
            _ => {}
        }
    }

    fn handle_key(&mut self, key: KeyEvent) {
        match self.router.route(&key) {
            RouteResult::Action(action) => {
                if action != Action::ShowKeybinds {
                    self.keybinds_overlay.close();
                }
                if action != Action::OpenLauncher {
                    self.launcher.close();
                }
                self.execute_action(action);
                return;
            }
            RouteResult::LeaderActivated | RouteResult::LeaderCancelled => return,
            RouteResult::ForwardLeader(ev) => {
                if let Some(id) = self.wm.focused_window()
                    && let Some(app) = self.apps.get_mut(&id)
                {
                    let cmd = app.handle_key(ev);
                    self.handle_app_command(id, cmd);
                }
                return;
            }
            RouteResult::PassThrough => {}
        }

        if self.keybinds_overlay.open {
            self.keybinds_overlay.handle_key(key);
            return;
        }

        if self.launcher.open {
            if let Some(target) = self.launcher.handle_key(key) {
                match target {
                    LaunchTarget::BuiltInTerminal => self.open_terminal(None, None),
                    LaunchTarget::BuiltInFiles => self.open_files(None),
                    LaunchTarget::BuiltInSettings => self.open_settings(),
                    LaunchTarget::BuiltInBrag => self.open_brag(),
                    LaunchTarget::Command(cmd) => self.open_terminal(None, Some(cmd)),
                }
            }
            return;
        }

        if let Some(id) = self.wm.focused_window()
            && let Some(app) = self.apps.get_mut(&id)
        {
            let cmd = app.handle_key(key);
            self.handle_app_command(id, cmd);
        }
    }

    fn handle_mouse(&mut self, mouse: MouseEvent) {
        // Handle ongoing floating drag / resize first.
        if let Some(drag) = self.drag {
            match mouse.kind {
                MouseEventKind::Drag(MouseButton::Left) => {
                    match drag {
                        DragState::Move {
                            id,
                            offset_x,
                            offset_y,
                        } => {
                            if let Some(meta) = self.wm.windows.get(&id)
                                && let WindowMode::Floating(orig) = meta.mode
                            {
                                let next = Rect {
                                    x: mouse.column.saturating_sub(offset_x),
                                    y: mouse.row.saturating_sub(offset_y),
                                    width: orig.width,
                                    height: orig.height,
                                };
                                self.wm.set_floating_rect(id, next, self.last_canvas);
                            }
                        }
                        DragState::Resize {
                            id,
                            start_col,
                            start_row,
                            orig_rect,
                        } => {
                            let dx = mouse.column as i32 - start_col as i32;
                            let dy = mouse.row as i32 - start_row as i32;
                            let new_w = (orig_rect.width as i32 + dx).max(24) as u16;
                            let new_h = (orig_rect.height as i32 + dy).max(8) as u16;
                            let next = Rect {
                                x: orig_rect.x,
                                y: orig_rect.y,
                                width: new_w,
                                height: new_h,
                            };
                            self.wm.set_floating_rect(id, next, self.last_canvas);
                        }
                    }
                    return;
                }
                MouseEventKind::Up(MouseButton::Left) => {
                    self.drag = None;
                    return;
                }
                _ => {}
            }
        }

        if self.launcher.open || self.keybinds_overlay.open {
            return;
        }

        let target = self.hit_map.hit_test(mouse.column, mouse.row);
        if matches!(mouse.kind, MouseEventKind::Up(MouseButton::Left))
            && !matches!(target, Some(HitTarget::WindowBody(_, _)))
            && let Some(fid) = self.wm.focused_window()
            && let Some(app) = self.apps.get_mut(&fid)
        {
            let cmd = app.handle_mouse(mouse, Rect::default());
            self.handle_app_command(fid, cmd);
            return;
        }
        let Some(target) = target else {
            return;
        };

        if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) {
            match target {
                HitTarget::WorkspacePill(n) => {
                    self.wm.switch_workspace(n);
                    return;
                }
                HitTarget::WindowTitlebar(id) => {
                    self.wm.focus_window(id);
                    if let Some(meta) = self.wm.windows.get(&id)
                        && let WindowMode::Floating(r) = meta.mode
                    {
                        self.drag = Some(DragState::Move {
                            id,
                            offset_x: mouse.column.saturating_sub(r.x),
                            offset_y: mouse.row.saturating_sub(r.y),
                        });
                    }
                    return;
                }
                HitTarget::WindowResizeCorner(id) => {
                    self.wm.focus_window(id);
                    if let Some(meta) = self.wm.windows.get(&id)
                        && let WindowMode::Floating(r) = meta.mode
                    {
                        self.drag = Some(DragState::Resize {
                            id,
                            start_col: mouse.column,
                            start_row: mouse.row,
                            orig_rect: r,
                        });
                    }
                    return;
                }
                HitTarget::WindowBody(id, inner) => {
                    self.wm.focus_window(id);
                    if let Some(app) = self.apps.get_mut(&id) {
                        let cmd = app.handle_mouse(mouse, inner);
                        self.handle_app_command(id, cmd);
                    }
                    return;
                }
            }
        }

        // Forward scroll / move / drag / right-click inside window body.
        if let HitTarget::WindowBody(id, inner) = target
            && let Some(app) = self.apps.get_mut(&id)
        {
            let cmd = app.handle_mouse(mouse, inner);
            self.handle_app_command(id, cmd);
        }
    }

    fn execute_action(&mut self, action: Action) {
        if let Some(ws) = action.workspace_switch_number() {
            self.wm.switch_workspace(ws);
            return;
        }
        if let Some(ws) = action.workspace_move_number() {
            if let Some(id) = self.wm.focused_window() {
                self.wm.move_window_to_workspace(id, ws);
            }
            return;
        }

        match action {
            Action::OpenTerminal => self.open_terminal(None, None),
            Action::OpenFiles => self.open_files(None),
            Action::OpenSettings => self.open_settings(),
            Action::OpenBrag => self.open_brag(),
            Action::OpenLauncher => {
                self.keybinds_overlay.close();
                self.launcher.toggle();
            }
            Action::ShowKeybinds => {
                self.launcher.close();
                self.keybinds_overlay.toggle();
            }
            Action::CloseWindow => {
                if let Some(id) = self.wm.focused_window() {
                    self.close_window(id);
                }
            }
            Action::ToggleFloat => {
                if let Some(id) = self.wm.focused_window() {
                    self.wm.toggle_float(id, self.last_canvas);
                }
            }
            Action::ToggleFullscreen => {
                if let Some(id) = self.wm.focused_window() {
                    self.wm.toggle_fullscreen(id);
                }
            }
            Action::ToggleKeyhints => {
                self.config.appearance.show_keyhints = !self.config.appearance.show_keyhints;
                let _ = self.config.save();
            }
            Action::TogglePassthrough => {
                self.router.passthrough = !self.router.passthrough;
                self.router.leader_active = false;
                self.keybinds_overlay.close();
                self.launcher.close();
            }
            Action::FocusLeft => self.focus_dir(Direction::Left),
            Action::FocusDown => self.focus_dir(Direction::Down),
            Action::FocusUp => self.focus_dir(Direction::Up),
            Action::FocusRight => self.focus_dir(Direction::Right),
            Action::MoveLeft => self.swap_dir(Direction::Left),
            Action::MoveDown => self.swap_dir(Direction::Down),
            Action::MoveUp => self.swap_dir(Direction::Up),
            Action::MoveRight => self.swap_dir(Direction::Right),
            Action::QuitDesktop => {
                let _ = self.config.save();
                self.should_quit = true;
            }
            _ => {}
        }
    }

    fn focus_dir(&mut self, dir: Direction) {
        let layout = self.wm.compute_layout(
            self.last_canvas,
            self.config.appearance.gaps_horizontal,
            self.config.appearance.gaps_vertical,
            self.config.appearance.tiling_layout,
        );
        self.wm.focus_direction(dir, &layout.all_rects());
    }

    fn swap_dir(&mut self, dir: Direction) {
        let layout = self.wm.compute_layout(
            self.last_canvas,
            self.config.appearance.gaps_horizontal,
            self.config.appearance.gaps_vertical,
            self.config.appearance.tiling_layout,
        );
        self.wm
            .swap_direction(dir, &layout.all_rects(), self.last_canvas);
    }

    fn handle_app_command(&mut self, id: WindowId, cmd: AppCommand) {
        match cmd {
            AppCommand::None => {}
            AppCommand::CloseSelf => self.close_window(id),
            AppCommand::OpenTerminal { cwd, command } => self.open_terminal(cwd, command),
            AppCommand::OpenImage(path) => self.open_image(path),
            AppCommand::OpenMusic(path) => self.open_music(path),
            AppCommand::OpenVideo(path) => self.open_video(path),
            AppCommand::ApplyConfig(cfg) => self.apply_config(cfg),
            AppCommand::SaveConfig(cfg) => {
                self.apply_config(cfg.clone());
                let _ = cfg.save();
            }
            AppCommand::ResetConfig => {
                let def = Config::default();
                self.apply_config(def);
            }
        }
    }

    fn apply_config(&mut self, cfg: Config) {
        let _ = cfg.save();
        write_theme_prompt_files(&cfg.theme_palette());
        let passthrough = self.router.passthrough;
        self.router = InputRouter::from_config(&cfg);
        self.router.passthrough = passthrough;
        self.config = cfg.clone();
        for app in self.apps.values_mut() {
            match app {
                AppInstance::Settings(s) => s.sync_config(cfg.clone()),
                AppInstance::Brag(b) => b.sync_theme(cfg.appearance.theme),
                _ => {}
            }
        }
    }

    pub fn open_terminal(&mut self, cwd: Option<PathBuf>, command: Option<String>) {
        let id = self.wm.add_window(WindowMode::Tiled);
        let approx_cols = (self.last_canvas.width / 2).max(40);
        let approx_rows = self.last_canvas.height.saturating_sub(2).max(12);
        match TerminalApp::spawn(
            id,
            &self.config.general.shell,
            command.as_deref(),
            cwd,
            approx_cols,
            approx_rows,
            self.config.general.scrollback_lines,
            self.config.general.close_terminal_on_exit,
            self.config.general.themed_prompt,
            self.pty_tx.clone(),
        ) {
            Ok(term) => {
                self.apps.insert(id, AppInstance::Terminal(term));
            }
            Err(_) => {
                self.wm.remove_window(id);
            }
        }
    }

    pub fn open_files(&mut self, start_dir: Option<PathBuf>) {
        let id = self.wm.add_window(WindowMode::Tiled);
        let app = FileExplorerApp::new(start_dir, self.config.general.editor.clone());
        self.apps.insert(id, AppInstance::Files(Box::new(app)));
    }

    pub fn open_image(&mut self, path: PathBuf) {
        let id = self.wm.add_window(WindowMode::Tiled);
        let app = ImageViewerApp::open(path);
        self.apps.insert(id, AppInstance::Image(Box::new(app)));
    }

    pub fn open_music(&mut self, path: PathBuf) {
        let id = self.wm.add_window(WindowMode::Tiled);
        let app = MusicPlayerApp::open(path);
        self.apps.insert(id, AppInstance::Music(Box::new(app)));
    }

    pub fn open_video(&mut self, path: PathBuf) {
        let id = self.wm.add_window(WindowMode::Tiled);
        let app = VideoPlayerApp::open(path);
        self.apps.insert(id, AppInstance::Video(Box::new(app)));
    }

    pub fn open_settings(&mut self) {
        // Focus existing Settings window on active workspace if already open.
        for id in self.wm.active_window_ids() {
            if matches!(self.apps.get(&id), Some(AppInstance::Settings(_))) {
                self.wm.focus_window(id);
                return;
            }
        }
        let id = self.wm.add_window(WindowMode::Tiled);
        let app = SettingsApp::new(self.config.clone());
        self.apps.insert(id, AppInstance::Settings(app));
    }

    pub fn open_brag(&mut self) {
        let id = self.wm.add_window(WindowMode::Tiled);
        let app = BragApp::new(
            self.config.general.shell.clone(),
            self.config.appearance.theme,
        );
        self.apps.insert(id, AppInstance::Brag(app));
    }

    pub fn close_window(&mut self, id: WindowId) {
        self.wm.remove_window(id);
        self.apps.remove(&id);
        if self.wm.focused_window().is_none() {
            self.router.passthrough = false;
        }
    }

    pub fn render(&mut self, frame: &mut Frame) {
        let full = frame.area();
        let theme = self.config.theme_palette();
        self.hit_map.clear();

        // Fill desktop background.
        frame.render_widget(
            Paragraph::new("").style(Style::default().bg(theme.bg)),
            full,
        );

        let show_hints = self.config.appearance.show_keyhints && full.height >= 8;
        let chunks = if show_hints {
            Layout::default()
                .direction(LayoutDirection::Vertical)
                .constraints([
                    Constraint::Length(1),
                    Constraint::Min(1),
                    Constraint::Length(1),
                ])
                .split(full)
        } else {
            Layout::default()
                .direction(LayoutDirection::Vertical)
                .constraints([Constraint::Length(1), Constraint::Min(1)])
                .split(full)
        };

        let bar_area = chunks[0];
        let canvas = chunks[1];
        self.last_canvas = canvas;

        render_top_bar(
            frame,
            bar_area,
            &TopBarState {
                wm: &self.wm,
                theme: &theme,
                leader_active: self.router.leader_active,
                passthrough_active: self.router.passthrough,
                show_sys_stats: self.config.appearance.show_sys_stats,
                stats: &self.sys_stats,
            },
            &mut self.hit_map,
        );

        let layout = self.wm.compute_layout(
            canvas,
            self.config.appearance.gaps_horizontal,
            self.config.appearance.gaps_vertical,
            self.config.appearance.tiling_layout,
        );
        let focused = self.wm.focused_window();

        // Empty workspace splash
        if layout.tiled.is_empty() && layout.floating.is_empty() {
            render_empty_desktop(frame, canvas, &theme);
        }

        // Render tiled windows first, then floating windows on top.
        for &(id, rect) in &layout.tiled {
            self.render_window(frame, id, rect, false, focused == Some(id), &theme);
        }
        for &(id, rect) in &layout.floating {
            frame.render_widget(Clear, rect);
            self.render_window(frame, id, rect, true, focused == Some(id), &theme);
        }

        if show_hints {
            render_bottom_hints(frame, chunks[2], &theme);
        }

        if self.keybinds_overlay.open {
            self.keybinds_overlay.render(frame, canvas, &theme);
        } else if self.launcher.open {
            self.launcher.render(frame, canvas, &theme);
        } else if let Some(foc_id) = focused {
            // Only show hardware cursor if focused terminal's cursor isn't covered by a higher floating window.
            let focused_is_floating = layout.floating.iter().any(|(id, _)| *id == foc_id);
            let focused_rect = layout
                .floating
                .iter()
                .chain(layout.tiled.iter())
                .find(|(id, _)| *id == foc_id)
                .map(|(_, r)| *r);

            if let Some(rect) = focused_rect
                && let Some(app) = self.apps.get(&foc_id)
            {
                let inner = content_area(Block::default().borders(Borders::ALL).inner(rect), app);
                if let Some((cx, cy)) = app.cursor_position(inner) {
                    let obscured = !focused_is_floating
                        && layout.floating.iter().any(|(_, fr)| {
                            cx >= fr.x
                                && cx < fr.x + fr.width
                                && cy >= fr.y
                                && cy < fr.y + fr.height
                        });
                    if !obscured {
                        frame.set_cursor_position((cx, cy));
                    }
                }
            }
        }
    }

    fn render_window(
        &mut self,
        frame: &mut Frame,
        id: WindowId,
        rect: Rect,
        is_floating: bool,
        is_focused: bool,
        theme: &ThemePalette,
    ) {
        if rect.width < 4 || rect.height < 3 {
            return;
        }
        let Some(app) = self.apps.get_mut(&id) else {
            return;
        };

        let border_color = if is_focused {
            theme.border_active
        } else {
            theme.border_inactive
        };
        let title_text = app.title();
        let max_title = rect.width.saturating_sub(4) as usize;
        let clipped_title: String = title_text.chars().take(max_title).collect();

        let border_type = if is_linux_tty() {
            BorderType::Plain
        } else {
            self.config.appearance.border_style.to_ratatui()
        };
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(border_type)
            .border_style(
                Style::default()
                    .fg(border_color)
                    .add_modifier(if is_focused {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            )
            .style(Style::default().bg(theme.bg))
            .title(Line::from(vec![Span::styled(
                format!(" {clipped_title} "),
                Style::default()
                    .fg(if is_focused {
                        theme.text
                    } else {
                        theme.text_dim
                    })
                    .add_modifier(if is_focused {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            )]));

        let inner = block.inner(rect);
        let content = content_area(inner, app);
        frame.render_widget(block, rect);

        self.hit_map.push(
            Rect::new(rect.x, rect.y, rect.width, 1),
            HitTarget::WindowTitlebar(id),
        );

        if is_floating {
            let rx = rect.x + rect.width - 1;
            let ry = rect.y + rect.height - 1;
            let corner = if is_linux_tty() { "*" } else { "◢" };
            frame.render_widget(
                Paragraph::new(corner).style(Style::default().fg(border_color)),
                Rect::new(rx, ry, 1, 1),
            );
            self.hit_map.push(
                Rect::new(rx.saturating_sub(1), ry, 2, 1),
                HitTarget::WindowResizeCorner(id),
            );
        }

        self.hit_map
            .push(content, HitTarget::WindowBody(id, content));
        app.resize(content.width, content.height);
        app.render(frame, content, is_focused, theme);
    }
}

fn content_area(inner: Rect, app: &AppInstance) -> Rect {
    if matches!(app, AppInstance::Terminal(_)) && inner.width >= 6 {
        Rect::new(inner.x + 1, inner.y, inner.width - 2, inner.height)
    } else {
        inner
    }
}

fn render_empty_desktop(frame: &mut Frame, canvas: Rect, theme: &ThemePalette) {
    if canvas.height < 8 || canvas.width < 36 {
        return;
    }
    let lines = vec![
        Line::from(Span::styled(
            "ssh-dm — Terminal Desktop Environment",
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(Span::styled(
            "Super+T / Alt+T      Open Terminal",
            Style::default().fg(theme.text),
        )),
        Line::from(Span::styled(
            "Super+E / Alt+E      Open File Explorer",
            Style::default().fg(theme.text),
        )),
        Line::from(Span::styled(
            "Super+C / Alt+C / F2 Open Settings",
            Style::default().fg(theme.text),
        )),
        Line::from(Span::styled(
            "Super/Alt+Space      App Launcher",
            Style::default().fg(theme.text),
        )),
    ];
    let box_h = 8u16;
    let box_w = 42u16.min(canvas.width);
    let area = Rect {
        x: canvas.x + canvas.width.saturating_sub(box_w) / 2,
        y: canvas.y + canvas.height.saturating_sub(box_h) / 2,
        width: box_w,
        height: box_h,
    };
    frame.render_widget(Paragraph::new(lines), area);
}
