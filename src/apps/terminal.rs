use crate::apps::AppCommand;
use crate::apps::pty_keys::{key_event_to_bytes, mouse_event_to_sgr_bytes};
use crate::config::{ThemePalette, is_linux_tty};
use crate::wm::layout::WindowId;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use portable_pty::{Child, CommandBuilder, MasterPty, NativePtySystem, PtySize, PtySystem};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::widgets::Paragraph;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use tui_term::widget::{Cursor as TermCursor, PseudoTerminal};
use vt100::{MouseProtocolMode, Parser};

#[derive(Debug, Clone)]
pub enum PtySignal {
    Dirty,
    Exited(WindowId),
}

pub struct TerminalApp {
    label: String,
    parser: Arc<Mutex<Parser>>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    exited: Arc<AtomicBool>,
    close_on_exit: bool,
    cols: u16,
    rows: u16,
    scrollback_offset: usize,
    max_scrollback: usize,
    selection: Option<((u16, u16), (u16, u16))>,
    selecting: bool,
}

impl TerminalApp {
    #[allow(clippy::too_many_arguments)]
    pub fn spawn(
        id: WindowId,
        shell: &str,
        command: Option<&str>,
        cwd: Option<PathBuf>,
        cols: u16,
        rows: u16,
        scrollback: usize,
        close_on_exit: bool,
        themed_prompt: bool,
        notify_tx: mpsc::Sender<PtySignal>,
    ) -> Result<Self, String> {
        let cols = cols.max(10);
        let rows = rows.max(4);

        let pty_system = NativePtySystem::default();
        let pair = pty_system
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("Failed to open PTY: {e}"))?;

        let mut cmd = build_shell_command(shell, command, themed_prompt);

        if let Some(dir) = cwd {
            cmd.cwd(dir);
        } else if let Ok(dir) = std::env::current_dir() {
            cmd.cwd(dir);
        }

        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("SSH_DM", "1");

        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| format!("Failed to spawn shell '{shell}': {e}"))?;
        drop(pair.slave);

        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| format!("Failed to clone PTY reader: {e}"))?;
        let writer = Arc::new(Mutex::new(
            pair.master
                .take_writer()
                .map_err(|e| format!("Failed to take PTY writer: {e}"))?,
        ));
        let writer_clone = Arc::clone(&writer);

        let parser = Arc::new(Mutex::new(Parser::new(rows, cols, scrollback)));
        let parser_clone = Arc::clone(&parser);
        let exited = Arc::new(AtomicBool::new(false));
        let exited_clone = Arc::clone(&exited);

        thread::spawn(move || {
            let mut buf = [0u8; 8192];
            let mut filter = PtyOutputFilter::default();
            let mut normalized = Vec::with_capacity(8192);
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => {
                        exited_clone.store(true, Ordering::Relaxed);
                        let _ = notify_tx.send(PtySignal::Exited(id));
                        break;
                    }
                    Ok(n) => {
                        filter.process(&buf[..n], &mut normalized, |normalized, query| {
                            if let Ok(mut p) = parser_clone.lock() {
                                if !normalized.is_empty() {
                                    p.process(&normalized);
                                    normalized.clear();
                                }
                                match query {
                                    PtyQuery::CursorPosition => {
                                        let (row, col) = p.screen().cursor_position();
                                        let reply = format!("\x1b[{};{}R", row + 1, col + 1);
                                        write_to_pty(&writer_clone, reply.as_bytes());
                                    }
                                    PtyQuery::DeviceStatus => {
                                        write_to_pty(&writer_clone, b"\x1b[0n");
                                    }
                                    PtyQuery::DeviceAttributes => {
                                        write_to_pty(&writer_clone, b"\x1b[?62;22c");
                                    }
                                }
                            }
                        });
                        if !normalized.is_empty()
                            && let Ok(mut p) = parser_clone.lock()
                        {
                            p.process(&normalized);
                        }
                        let _ = notify_tx.send(PtySignal::Dirty);
                    }
                }
            }
        });

        let label = if let Some(c) = command {
            c.split_whitespace().next().unwrap_or("cmd").to_string()
        } else {
            std::path::Path::new(shell)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("shell")
                .to_string()
        };

        Ok(Self {
            label,
            parser,
            writer,
            master: pair.master,
            child,
            exited,
            close_on_exit,
            cols,
            rows,
            scrollback_offset: 0,
            max_scrollback: scrollback,
            selection: None,
            selecting: false,
        })
    }

    pub fn title(&self) -> String {
        if self.exited.load(Ordering::Relaxed) {
            format!("{} [exited]", self.label)
        } else if self.scrollback_offset > 0 {
            format!("{} [+{}]", self.label, self.scrollback_offset)
        } else {
            self.label.clone()
        }
    }

    pub fn is_exited(&self) -> bool {
        self.exited.load(Ordering::Relaxed)
    }

    pub fn should_auto_close(&self) -> bool {
        self.close_on_exit && self.is_exited()
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        let cols = cols.max(4);
        let rows = rows.max(2);
        if cols == self.cols && rows == self.rows {
            return;
        }
        self.cols = cols;
        self.rows = rows;
        let _ = self.master.resize(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        });
        if let Ok(mut p) = self.parser.lock() {
            p.screen_mut().set_size(rows, cols);
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> AppCommand {
        if self.is_exited() {
            if matches!(key.code, KeyCode::Enter | KeyCode::Char('q') | KeyCode::Esc) {
                return AppCommand::CloseSelf;
            }
            return AppCommand::None;
        }

        // Ctrl+Shift+C copies active selection via OSC 52 without sending SIGINT.
        if key
            .modifiers
            .contains(KeyModifiers::CONTROL | KeyModifiers::SHIFT)
            && matches!(key.code, KeyCode::Char('c') | KeyCode::Char('C'))
            && self.copy_selection()
        {
            return AppCommand::None;
        }

        // Shift+PageUp / Shift+PageDown for scrollback navigation.
        if key.modifiers.contains(KeyModifiers::SHIFT) {
            match key.code {
                KeyCode::PageUp => {
                    self.scroll_by(5);
                    return AppCommand::None;
                }
                KeyCode::PageDown => {
                    self.scroll_by(-5);
                    return AppCommand::None;
                }
                _ => {}
            }
        }

        // Snap back to live terminal bottom on input.
        if self.scrollback_offset > 0 {
            self.set_scrollback(0);
        }
        self.selection = None;
        self.selecting = false;

        let app_cursor = self
            .parser
            .lock()
            .map(|p| p.screen().application_cursor())
            .unwrap_or(false);
        let bytes = key_event_to_bytes(key, app_cursor);
        if !bytes.is_empty() {
            write_to_pty(&self.writer, &bytes);
        }
        AppCommand::None
    }

    pub fn handle_paste(&mut self, text: &str) {
        if self.is_exited() {
            return;
        }
        if self.scrollback_offset > 0 {
            self.set_scrollback(0);
        }
        let bracketed = self
            .parser
            .lock()
            .map(|p| p.screen().bracketed_paste())
            .unwrap_or(false);
        if bracketed {
            if let Ok(mut w) = self.writer.lock() {
                let _ = w.write_all(b"\x1b[200~");
                let _ = w.write_all(text.as_bytes());
                let _ = w.write_all(b"\x1b[201~");
                let _ = w.flush();
            }
        } else {
            write_to_pty(&self.writer, text.as_bytes());
        }
    }

    pub fn handle_mouse(&mut self, mouse: MouseEvent, inner_area: Rect) {
        if self.is_exited() {
            return;
        }
        let mode = self
            .parser
            .lock()
            .map(|p| p.screen().mouse_protocol_mode())
            .unwrap_or(MouseProtocolMode::None);

        let rel_col = mouse
            .column
            .saturating_sub(inner_area.x)
            .min(inner_area.width.saturating_sub(1));
        let rel_row = mouse
            .row
            .saturating_sub(inner_area.y)
            .min(inner_area.height.saturating_sub(1));

        // Shift+mouse or non-mouse-reporting apps use built-in selection + OSC 52 copy.
        let use_local_selection =
            matches!(mode, MouseProtocolMode::None) || mouse.modifiers.contains(KeyModifiers::SHIFT);

        if use_local_selection {
            match mouse.kind {
                MouseEventKind::ScrollUp => self.scroll_by(3),
                MouseEventKind::ScrollDown => self.scroll_by(-3),
                MouseEventKind::Down(MouseButton::Left) => {
                    self.selection = Some(((rel_row, rel_col), (rel_row, rel_col)));
                    self.selecting = true;
                }
                MouseEventKind::Drag(MouseButton::Left) if self.selecting => {
                    if let Some((start, _)) = self.selection {
                        self.selection = Some((start, (rel_row, rel_col)));
                    }
                }
                MouseEventKind::Up(MouseButton::Left) if self.selecting => {
                    self.selecting = false;
                    if let Some((start, end)) = self.selection {
                        if start == end {
                            self.selection = None;
                        } else {
                            self.copy_selection();
                        }
                    }
                }
                MouseEventKind::Down(MouseButton::Right) => {
                    self.copy_selection();
                }
                _ => {}
            }
            return;
        }

        let rel_col = mouse.column.saturating_sub(inner_area.x);
        let rel_row = mouse.row.saturating_sub(inner_area.y);
        if let Some(bytes) = mouse_event_to_sgr_bytes(mouse, rel_col, rel_row, mode) {
            write_to_pty(&self.writer, &bytes);
        }
    }

    fn copy_selection(&self) -> bool {
        let Some((start, end)) = self.selection else {
            return false;
        };
        let Ok(p) = self.parser.lock() else {
            return false;
        };
        let text = extract_selected_text(p.screen(), start, end);
        if text.is_empty() {
            return false;
        }
        copy_to_clipboard(&text);
        true
    }

    fn scroll_by(&mut self, delta: isize) {
        let next = if delta >= 0 {
            self.scrollback_offset.saturating_add(delta as usize)
        } else {
            self.scrollback_offset.saturating_sub((-delta) as usize)
        };
        self.set_scrollback(next.min(self.max_scrollback));
    }

    fn set_scrollback(&mut self, offset: usize) {
        if let Ok(mut p) = self.parser.lock() {
            p.screen_mut().set_scrollback(offset);
            self.scrollback_offset = p.screen().scrollback();
        }
    }

    pub fn render(&self, frame: &mut Frame, area: Rect, theme: &ThemePalette) {
        let base_style = Style::default().bg(theme.bg).fg(theme.text);
        frame.render_widget(Paragraph::new("").style(base_style), area);
        if let Ok(p) = self.parser.lock() {
            let widget = PseudoTerminal::new(p.screen())
                .style(base_style)
                .cursor(TermCursor::default().visibility(false));
            frame.render_widget(widget, area);

            // PseudoTerminal writes Color::Reset for default terminal cells, which
            // makes the outer terminal transparent; replace Reset with theme colors.
            let sel = self.selection.map(|(a, b)| normalize_selection(a, b));
            let buf = frame.buffer_mut();
            for y in area.y..area.y.saturating_add(area.height) {
                let rel_r = y - area.y;
                for x in area.x..area.x.saturating_add(area.width) {
                    let rel_c = x - area.x;
                    if let Some(cell) = buf.cell_mut((x, y)) {
                        if cell.bg == Color::Reset {
                            cell.set_bg(theme.bg);
                        }
                        if cell.fg == Color::Reset {
                            cell.set_fg(theme.text);
                        }
                        if let Some((start, end)) = sel
                            && is_in_selection((rel_r, rel_c), start, end)
                        {
                            cell.set_bg(theme.selection_bg).set_fg(theme.selection_fg);
                        }
                    }
                }
            }
        }
        if self.is_exited() && area.height >= 1 {
            let banner_area = Rect::new(area.x, area.y + area.height - 1, area.width, 1);
            frame.render_widget(
                Paragraph::new(" [Process exited — press Enter or q to close]")
                    .style(Style::default().bg(theme.surface).fg(theme.warning)),
                banner_area,
            );
        }
    }

    pub fn cursor_position(&self, inner_area: Rect) -> Option<(u16, u16)> {
        if self.scrollback_offset > 0 || self.is_exited() {
            return None;
        }
        let p = self.parser.lock().ok()?;
        let screen = p.screen();
        if screen.hide_cursor() {
            return None;
        }
        let (row, col) = screen.cursor_position();
        if row < inner_area.height && col < inner_area.width {
            Some((inner_area.x + col, inner_area.y + row))
        } else {
            None
        }
    }
}

impl Drop for TerminalApp {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

fn rgb(color: Color) -> (u8, u8, u8) {
    match color {
        Color::Rgb(r, g, b) => (r, g, b),
        _ => (200, 200, 200),
    }
}

fn bash_prompt_path() -> PathBuf {
    std::env::temp_dir().join(format!("ssh-dm-prompt-{}.sh", std::process::id()))
}

fn zsh_prompt_path() -> PathBuf {
    std::env::temp_dir().join(format!("ssh-dm-prompt-{}.zsh", std::process::id()))
}

fn ansi16_sgr(color: Color) -> &'static str {
    match color {
        Color::Red => "31",
        Color::Green => "32",
        Color::Yellow => "33",
        Color::Blue => "34",
        Color::Magenta => "35",
        Color::Cyan => "36",
        Color::LightRed => "91",
        Color::LightGreen => "92",
        Color::LightYellow => "93",
        Color::LightBlue => "94",
        Color::LightMagenta => "95",
        Color::LightCyan => "96",
        _ => "37",
    }
}

/// Write/update live theme prompt scripts so open & new shells match the active theme.
pub fn write_theme_prompt_files(theme: &ThemePalette) {
    let tty = is_linux_tty();
    let (bash_script, zsh_script) = if tty {
        let cu = ansi16_sgr(theme.accent_alt);
        let cd = ansi16_sgr(theme.accent);
        let cok = ansi16_sgr(theme.success);
        let cerr = ansi16_sgr(theme.danger);
        (
            format!(
                r#"_ssh_dm_ps1() {{
  local ec=$?
  local c_user='\[\e[1;{cu}m\]'
  local c_dir='\[\e[1;{cd}m\]'
  local c_ok='\[\e[1;{cok}m\]'
  local c_err='\[\e[1;{cerr}m\]'
  local c_rst='\[\e[0m\]'
  local arrow="$c_ok>$c_rst"
  if [ $ec -ne 0 ]; then arrow="$c_err>$c_rst"; fi
  PS1="${{c_user}}\u${{c_rst}} ${{c_dir}}\w${{c_rst}} ${{arrow}} "
}}
"#
            ),
            format!(
                r#"PROMPT="%B%F{{{cu}}}%n%f%b %B%F{{{cd}}}%~%f%b %(?.%B%F{{{cok}}}>%f%b.%B%F{{{cerr}}}>%f%b) "
"#
            ),
        )
    } else {
        let (ur, ug, ub) = rgb(theme.accent_alt);
        let (dr, dg, db) = rgb(theme.accent);
        let (sr, sg, sb) = rgb(theme.success);
        let (er, eg, eb) = rgb(theme.danger);
        (
            format!(
                r#"_ssh_dm_ps1() {{
  local ec=$?
  local c_user='\[\e[1;38;2;{ur};{ug};{ub}m\]'
  local c_dir='\[\e[1;38;2;{dr};{dg};{db}m\]'
  local c_ok='\[\e[1;38;2;{sr};{sg};{sb}m\]'
  local c_err='\[\e[1;38;2;{er};{eg};{eb}m\]'
  local c_rst='\[\e[0m\]'
  local arrow="$c_ok❯$c_rst"
  if [ $ec -ne 0 ]; then arrow="$c_err❯$c_rst"; fi
  PS1="${{c_user}}\u${{c_rst}} ${{c_dir}}\w${{c_rst}} ${{arrow}} "
}}
"#
            ),
            format!(
                r#"PROMPT="%B%F{{#{ur:02x}{ug:02x}{ub:02x}}}%n%f%b %B%F{{#{dr:02x}{dg:02x}{db:02x}}}%~%f%b %(?.%B%F{{#{sr:02x}{sg:02x}{sb:02x}}}❯%f%b.%B%F{{#{er:02x}{eg:02x}{eb:02x}}}❯%f%b) "
"#
            ),
        )
    };
    let _ = std::fs::write(bash_prompt_path(), bash_script);
    let _ = std::fs::write(zsh_prompt_path(), zsh_script);
}

/// Remove per-process temporary prompt/rc files created by ssh-dm on exit.
pub fn cleanup_temp_prompt_files() {
    let pid = std::process::id();
    let _ = std::fs::remove_file(bash_prompt_path());
    let _ = std::fs::remove_file(zsh_prompt_path());
    let _ = std::fs::remove_file(std::env::temp_dir().join(format!("ssh-dm-bashrc-{pid}")));
    let _ = std::fs::remove_dir_all(std::env::temp_dir().join(format!("ssh-dm-zsh-{pid}")));
}

fn build_shell_command(shell: &str, command: Option<&str>, themed_prompt: bool) -> CommandBuilder {
    if let Some(raw_cmd) = command {
        let mut c = CommandBuilder::new(shell);
        c.arg("-lc");
        c.arg(raw_cmd);
        return c;
    }

    if !themed_prompt {
        return CommandBuilder::new(shell);
    }

    let shell_name = std::path::Path::new(shell)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");

    if shell_name == "bash" {
        let rc_path = std::env::temp_dir().join(format!("ssh-dm-bashrc-{}", std::process::id()));
        let prompt_file = bash_prompt_path();
        let rc_content = format!(
            r#"[ -f /etc/bash.bashrc ] && . /etc/bash.bashrc
[ -f ~/.bashrc ] && . ~/.bashrc
unset -f starship_preexec starship_precmd _omp_hook 2>/dev/null
PROMPT_COMMAND='[ -f "{}" ] && . "{}" && _ssh_dm_ps1'
"#,
            prompt_file.display(),
            prompt_file.display()
        );
        if std::fs::write(&rc_path, rc_content).is_ok() {
            let mut c = CommandBuilder::new(shell);
            c.arg("--rcfile");
            c.arg(rc_path.to_string_lossy().as_ref());
            return c;
        }
    } else if shell_name == "zsh" {
        let zdotdir = std::env::temp_dir().join(format!("ssh-dm-zsh-{}", std::process::id()));
        let prompt_file = zsh_prompt_path();
        if std::fs::create_dir_all(&zdotdir).is_ok() {
            let zshrc = format!(
                r#"ZDOTDIR="$HOME"
[ -f "$HOME/.zshrc" ] && . "$HOME/.zshrc"
precmd_functions=(${{precmd_functions:#starship_precmd}})
preexec_functions=(${{preexec_functions:#starship_preexec}})
_ssh_dm_zsh_precmd() {{
  [ -f "{}" ] && . "{}"
}}
precmd_functions+=(_ssh_dm_zsh_precmd)
"#,
                prompt_file.display(),
                prompt_file.display()
            );
            if std::fs::write(zdotdir.join(".zshrc"), zshrc).is_ok() {
                let mut c = CommandBuilder::new(shell);
                c.env("ZDOTDIR", zdotdir.to_string_lossy().as_ref());
                return c;
            }
        }
    }

    CommandBuilder::new(shell)
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum FilterState {
    #[default]
    Normal,
    Esc,
    Csi,
}

fn normalize_selection(a: (u16, u16), b: (u16, u16)) -> ((u16, u16), (u16, u16)) {
    if a <= b { (a, b) } else { (b, a) }
}

fn is_in_selection(pos: (u16, u16), start: (u16, u16), end: (u16, u16)) -> bool {
    pos >= start && pos <= end
}

fn extract_selected_text(screen: &vt100::Screen, a: (u16, u16), b: (u16, u16)) -> String {
    let ((sr, sc), (er, ec)) = normalize_selection(a, b);
    let (rows, cols) = screen.size();
    let mut lines = Vec::new();
    for r in sr..=er.min(rows.saturating_sub(1)) {
        let c_start = if r == sr { sc } else { 0 };
        let c_end = if r == er {
            ec.min(cols.saturating_sub(1))
        } else {
            cols.saturating_sub(1)
        };
        let mut line = String::new();
        for c in c_start..=c_end {
            if let Some(cell) = screen.cell(r, c) {
                let s = cell.contents();
                if s.is_empty() {
                    if !cell.is_wide_continuation() {
                        line.push(' ');
                    }
                } else {
                    line.push_str(s);
                }
            }
        }
        lines.push(line.trim_end().to_string());
    }
    lines.join("\n")
}

fn copy_to_clipboard(text: &str) {
    // 1. OSC 52 works over SSH in modern terminals (Kitty, Alacritty, WezTerm, Foot, Windows Terminal, iTerm2).
    let encoded = base64_encode(text.as_bytes());
    let mut stdout = std::io::stdout();
    let _ = write!(stdout, "\x1b]52;c;{encoded}\x1b\\");
    let _ = stdout.flush();

    // 2. Fallback to local clipboard tools when running on a local Wayland/X11/macOS session.
    for (cmd, args) in [
        ("wl-copy", &[][..]),
        ("xclip", &["-selection", "clipboard"][..]),
        ("xsel", &["--clipboard", "--input"][..]),
        ("pbcopy", &[][..]),
    ] {
        if let Ok(mut child) = std::process::Command::new(cmd)
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            let _ = child.wait();
            break;
        }
    }
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn write_to_pty(writer: &Arc<Mutex<Box<dyn Write + Send>>>, bytes: &[u8]) {
    if let Ok(mut w) = writer.lock() {
        let _ = w.write_all(bytes);
        let _ = w.flush();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PtyQuery {
    CursorPosition,
    DeviceStatus,
    DeviceAttributes,
}

/// Rewrites `CSI ... f` (HVP) -> `CSI ... H` (CUP) for vt100 0.16 and detects terminal queries
/// (`CSI 6 n`, `CSI 5 n`, `CSI c` / `CSI 0 c`) so embedded apps receive prompt responses.
#[derive(Debug, Default)]
struct PtyOutputFilter {
    state: FilterState,
    csi_params: Vec<u8>,
}

impl PtyOutputFilter {
    fn process<F>(&mut self, input: &[u8], out: &mut Vec<u8>, mut on_query: F)
    where
        F: FnMut(&mut Vec<u8>, PtyQuery),
    {
        out.clear();
        out.reserve(input.len());
        for &b in input {
            match self.state {
                FilterState::Normal => {
                    if b == 0x1b {
                        self.state = FilterState::Esc;
                    }
                    out.push(b);
                }
                FilterState::Esc => {
                    if b == b'[' {
                        self.state = FilterState::Csi;
                        self.csi_params.clear();
                    } else {
                        self.state = FilterState::Normal;
                    }
                    out.push(b);
                }
                FilterState::Csi => {
                    if b.is_ascii_digit() || b == b';' {
                        if self.csi_params.len() < 32 {
                            self.csi_params.push(b);
                        }
                        out.push(b);
                    } else if b == b'f' {
                        self.state = FilterState::Normal;
                        out.push(b'H');
                    } else if b == b'n' && self.csi_params == b"6" {
                        self.state = FilterState::Normal;
                        out.push(b);
                        on_query(out, PtyQuery::CursorPosition);
                    } else if b == b'n' && self.csi_params == b"5" {
                        self.state = FilterState::Normal;
                        out.push(b);
                        on_query(out, PtyQuery::DeviceStatus);
                    } else if b == b'c' && (self.csi_params.is_empty() || self.csi_params == b"0") {
                        self.state = FilterState::Normal;
                        out.push(b);
                        on_query(out, PtyQuery::DeviceAttributes);
                    } else {
                        self.state = FilterState::Normal;
                        out.push(b);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_hvp_to_cup_across_chunks() {
        let mut filter = PtyOutputFilter::default();
        let mut out = Vec::new();
        let mut queries = Vec::new();

        filter.process(b"\x1b[1;1fhello\x1b[12;", &mut out, |_, q| queries.push(q));
        assert_eq!(&out, b"\x1b[1;1Hhello\x1b[12;");

        filter.process(b"34f\x1b[38;2;1;2;3mworld", &mut out, |_, q| queries.push(q));
        assert_eq!(&out, b"34H\x1b[38;2;1;2;3mworld");
        assert!(queries.is_empty());
    }

    #[test]
    fn detects_dsr_and_da_queries_across_chunks() {
        let mut filter = PtyOutputFilter::default();
        let mut out = Vec::new();
        let mut queries = Vec::new();

        filter.process(b"abc\x1b[6", &mut out, |_, q| queries.push(q));
        assert!(queries.is_empty());
        filter.process(b"n\x1b[5n\x1b[c", &mut out, |_, q| queries.push(q));
        assert_eq!(
            queries,
            vec![
                PtyQuery::CursorPosition,
                PtyQuery::DeviceStatus,
                PtyQuery::DeviceAttributes,
            ]
        );
    }

    #[test]
    fn encodes_base64_and_extracts_selected_text() {
        assert_eq!(base64_encode(b"hello"), "aGVsbG8=");
        assert_eq!(base64_encode(b"hi"), "aGk=");
        assert_eq!(base64_encode(b"abc"), "YWJj");

        let mut parser = Parser::new(4, 20, 0);
        parser.process(b"hello world\r\nsecond line");
        let text = extract_selected_text(parser.screen(), (0, 6), (1, 6));
        assert_eq!(text, "world\nsecond");
    }
}
