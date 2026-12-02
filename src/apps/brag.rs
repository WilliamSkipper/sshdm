use crate::apps::AppCommand;
use crate::config::{ThemeName, ThemePalette};
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction as LayoutDirection, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use std::fs;
use sysinfo::System;

pub struct BragApp {
    os_id: String,
    os_pretty: String,
    user_host: String,
    kernel: String,
    uptime: String,
    shell: String,
    terminal: String,
    cpu: String,
    memory: String,
    theme_name: ThemeName,
}

impl BragApp {
    pub fn new(shell: String, theme_name: ThemeName) -> Self {
        let mut app = Self {
            os_id: String::new(),
            os_pretty: String::new(),
            user_host: String::new(),
            kernel: String::new(),
            uptime: String::new(),
            shell,
            terminal: String::new(),
            cpu: String::new(),
            memory: String::new(),
            theme_name,
        };
        app.refresh();
        app
    }

    pub fn sync_theme(&mut self, theme_name: ThemeName) {
        self.theme_name = theme_name;
    }

    pub fn title(&self) -> String {
        "Brag".to_string()
    }

    pub fn refresh(&mut self) {
        let (os_id, os_pretty) = read_os_release();
        self.os_id = os_id;
        self.os_pretty = os_pretty;

        let user = std::env::var("USER")
            .or_else(|_| std::env::var("LOGNAME"))
            .unwrap_or_else(|_| "user".to_string());
        let host = System::host_name().unwrap_or_else(|_| "localhost".to_string());
        self.user_host = format!("{user}@{host}");

        self.kernel = System::kernel_version().unwrap_or_else(|_| "unknown".to_string());
        self.uptime = format_uptime(System::uptime().unwrap_or(0));
        self.terminal = std::env::var("TERM_PROGRAM")
            .or_else(|_| std::env::var("TERM"))
            .unwrap_or_else(|_| "tty".to_string());

        if let Ok(mut sys) = System::new() {
            sys.refresh_cpu_all();
            sys.refresh_memory();

            let brand = sys
                .cpus()
                .first()
                .map(|c| c.brand().trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "CPU".to_string());
            let cores = sys.cpus().len();
            self.cpu = format!("{brand} ({cores} cores)");

            let used_gib = sys.used_memory() as f64 / (1024.0 * 1024.0 * 1024.0);
            let total_gib = sys.total_memory() as f64 / (1024.0 * 1024.0 * 1024.0);
            let pct = if total_gib > 0.0 {
                (used_gib / total_gib) * 100.0
            } else {
                0.0
            };
            self.memory = format!("{used_gib:.1} GiB / {total_gib:.1} GiB ({pct:.0}%)");
        } else {
            self.cpu = "unknown".to_string();
            self.memory = "unknown".to_string();
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> AppCommand {
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => return AppCommand::CloseSelf,
            KeyCode::Char('r') => self.refresh(),
            _ => {}
        }
        AppCommand::None
    }

    pub fn render(&self, frame: &mut Frame, area: Rect, theme: &ThemePalette) {
        if area.height < 6 || area.width < 24 {
            return;
        }
        frame.render_widget(
            Paragraph::new("").style(Style::default().bg(theme.bg)),
            area,
        );

        let logo = os_ascii_logo(&self.os_id);
        let logo_w = logo.iter().map(|l| l.chars().count()).max().unwrap_or(20) as u16 + 3;

        let show_logo = area.width >= logo_w + 28;
        let (logo_area, info_area) = if show_logo {
            let cols = Layout::default()
                .direction(LayoutDirection::Horizontal)
                .constraints([Constraint::Length(logo_w), Constraint::Min(20)])
                .split(Rect::new(
                    area.x + 1,
                    area.y + 1,
                    area.width.saturating_sub(2),
                    area.height.saturating_sub(2),
                ));
            (Some(cols[0]), cols[1])
        } else {
            (
                None,
                Rect::new(
                    area.x + 1,
                    area.y + 1,
                    area.width.saturating_sub(2),
                    area.height.saturating_sub(2),
                ),
            )
        };

        if let Some(l_area) = logo_area {
            let logo_lines: Vec<Line> = logo
                .iter()
                .enumerate()
                .map(|(i, row)| {
                    let color = if i < logo.len() / 2 {
                        theme.accent
                    } else {
                        theme.accent_alt
                    };
                    Line::from(Span::styled(
                        (*row).to_string(),
                        Style::default().fg(color).add_modifier(Modifier::BOLD),
                    ))
                })
                .collect();
            frame.render_widget(Paragraph::new(logo_lines), l_area);
        }

        let sep = "─".repeat(self.user_host.chars().count().max(12));
        let mut lines = vec![
            Line::from(Span::styled(
                self.user_host.clone(),
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from(Span::styled(
                sep,
                Style::default().fg(theme.border_inactive),
            )),
            kv_line("OS", &self.os_pretty, theme),
            kv_line("Kernel", &self.kernel, theme),
            kv_line("Uptime", &self.uptime, theme),
            kv_line("DE", "ssh-dm", theme),
            kv_line("Shell", &self.shell, theme),
            kv_line("Terminal", &self.terminal, theme),
            kv_line("CPU", &self.cpu, theme),
            kv_line("Memory", &self.memory, theme),
            kv_line("Theme", self.theme_name.label(), theme),
            Line::from(""),
            Line::from(vec![
                Span::styled("███", Style::default().fg(theme.bar_bg)),
                Span::styled("███", Style::default().fg(theme.danger)),
                Span::styled("███", Style::default().fg(theme.success)),
                Span::styled("███", Style::default().fg(theme.warning)),
                Span::styled("███", Style::default().fg(theme.accent)),
                Span::styled("███", Style::default().fg(theme.accent_alt)),
                Span::styled("███", Style::default().fg(theme.border_active)),
                Span::styled("███", Style::default().fg(theme.text)),
            ]),
            Line::from(""),
            Line::from(Span::styled(
                "[r] Refresh  [q] Close",
                Style::default().fg(theme.text_dim),
            )),
        ];

        // Keep lines nicely fitting if window is short.
        if info_area.height < lines.len() as u16 {
            lines.truncate(info_area.height as usize);
        }
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), info_area);
    }
}

fn kv_line<'a>(key: &str, val: &str, theme: &ThemePalette) -> Line<'a> {
    Line::from(vec![
        Span::styled(
            format!("{key:<9} "),
            Style::default()
                .fg(theme.accent_alt)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(val.to_string(), Style::default().fg(theme.text)),
    ])
}

fn read_os_release() -> (String, String) {
    let Ok(contents) = fs::read_to_string("/etc/os-release") else {
        return (
            std::env::consts::OS.to_string(),
            std::env::consts::OS.to_string(),
        );
    };
    let mut id = String::new();
    let mut pretty = String::new();
    for line in contents.lines() {
        if let Some(v) = line.strip_prefix("ID=") {
            id = v.trim_matches('"').to_ascii_lowercase();
        } else if let Some(v) = line.strip_prefix("PRETTY_NAME=") {
            pretty = v.trim_matches('"').to_string();
        }
    }
    if pretty.is_empty() {
        pretty = if id.is_empty() {
            "Linux".to_string()
        } else {
            id.clone()
        };
    }
    (id, pretty)
}

fn format_uptime(secs: u64) -> String {
    let days = secs / 86400;
    let hours = (secs % 86400) / 3600;
    let mins = (secs % 3600) / 60;
    if days > 0 {
        format!("{days}d {hours}h {mins}m")
    } else if hours > 0 {
        format!("{hours}h {mins}m")
    } else {
        format!("{mins}m")
    }
}

fn os_ascii_logo(os_id: &str) -> &'static [&'static str] {
    match os_id {
        "arch" | "archarm" | "cachyos" | "endeavouros" | "manjaro" => &[
            "        /\\        ",
            "       /  \\       ",
            "      /\\   \\      ",
            "     /      \\     ",
            "    /   ,,   \\    ",
            "   /   |  |  -\\   ",
            "  /_-''    ''-_\\  ",
        ],
        "ubuntu" | "pop" | "linuxmint" => &[
            "         _         ",
            "     ---(_)        ",
            " _/  ---  \\        ",
            "(_) |   |          ",
            "  \\  --- _/        ",
            "     ---(_)        ",
        ],
        "debian" => &[
            "    _,met$$$$$gg.   ",
            " ,g$$$$$$$$$$$$$$$P.",
            ",g$$P\"\"       \"\"\"Y$$",
            "$$P'              `$",
            "$$P       ,ggs.     ",
            "`d$'     ,$P\"'   .  ",
            " $$P      d$'     , ",
            " `$$.    `$$.   .'  ",
            "  `Y$$b.   `\"\"\"'    ",
        ],
        "fedora" => &[
            "      _____       ",
            "     /   __)\\     ",
            "     |  /  \\ \\    ",
            "  ___|  |__/ /    ",
            " / (_    _)_/     ",
            "/ /  |  |         ",
            "\\ \\__/  |         ",
            " \\(_____/         ",
        ],
        "nixos" => &[
            "    \\\\  \\\\ //     ",
            "   ==\\\\__\\\\/ //   ",
            "     //   \\\\//    ",
            "  ==//     //==   ",
            "   //\\\\___//      ",
            "  // /\\\\  \\\\==    ",
            "    // \\\\  \\\\     ",
        ],
        "alpine" => &[
            "      /\\ /\\       ",
            "     /  \\  \\      ",
            "    /    \\  \\     ",
            "   /      \\  \\    ",
            "  /   /\\   \\  \\   ",
            " /___/  \\___\\__\\  ",
        ],
        _ => &[
            "      .---.       ",
            "     /     \\      ",
            "     \\.@-@./      ",
            "     /`\\_/`\\      ",
            "    //  _  \\\\     ",
            "   | \\     )|_    ",
            "  /`\\_`>  <_/ \\   ",
            "  \\__/'---'\\__/   ",
        ],
    }
}
