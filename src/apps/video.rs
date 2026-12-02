use crate::apps::AppCommand;
use crate::apps::files::is_video_ext;
use crate::apps::music::{
    LoopMode, format_duration, parse_mpv_number, read_exact_or_eof, render_volume_bar,
};
use crate::config::{ThemePalette, is_linux_tty, rgb_to_ansi16};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, MouseButton, MouseEvent, MouseEventKind};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction as LayoutDirection, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy)]
enum VideoHit {
    Prev,
    PlayPause,
    Next,
    Loop,
    Shuffle,
    SeekBar(Rect),
    VolumeBar(Rect),
}

struct VideoFrame {
    width: u16,
    height: u16,
    rgb: Vec<u8>,
}

struct SharedVideoState {
    time_pos: f64,
    duration: f64,
    paused: bool,
    eof_reached: bool,
    volume: f64,
    seek_target: f64,
    frame: Option<VideoFrame>,
}

impl Default for SharedVideoState {
    fn default() -> Self {
        Self {
            time_pos: 0.0,
            duration: 0.0,
            paused: false,
            eof_reached: false,
            volume: 100.0,
            seek_target: 0.0,
            frame: None,
        }
    }
}

pub struct VideoPlayerApp {
    playlist: Vec<PathBuf>,
    current_idx: usize,
    loop_mode: LoopMode,
    shuffle: bool,
    child: Option<Child>,
    sock_path: PathBuf,
    ipc: Arc<Mutex<Option<UnixStream>>>,
    shared: Arc<Mutex<SharedVideoState>>,
    stop_flag: Arc<AtomicBool>,
    seek_gen: Arc<AtomicU64>,
    hits: Vec<(Rect, VideoHit)>,
    focused_btn: Option<usize>,
    last_tick: Instant,
    error: Option<String>,
}

impl VideoPlayerApp {
    pub fn open(path: PathBuf) -> Self {
        let mut playlist = Vec::new();
        if let Some(parent) = path.parent()
            && let Ok(rd) = fs::read_dir(parent)
        {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_file() && is_video_ext(&p) {
                    playlist.push(p);
                }
            }
        }
        playlist.sort();
        if playlist.is_empty() {
            playlist.push(path.clone());
        }
        let current_idx = playlist.iter().position(|p| p == &path).unwrap_or(0);

        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let sock_path = std::env::temp_dir().join(format!("ssh-dm-mpv-vid-{unique}.sock"));

        let mut app = Self {
            playlist,
            current_idx,
            loop_mode: LoopMode::Off,
            shuffle: false,
            child: None,
            sock_path,
            ipc: Arc::new(Mutex::new(None)),
            shared: Arc::new(Mutex::new(SharedVideoState::default())),
            stop_flag: Arc::new(AtomicBool::new(false)),
            seek_gen: Arc::new(AtomicU64::new(0)),
            hits: Vec::new(),
            focused_btn: None,
            last_tick: Instant::now(),
            error: None,
        };
        app.start_track();
        app
    }

    pub fn title(&self) -> String {
        let name = self
            .playlist
            .get(self.current_idx)
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "Video".to_string());
        format!("Video: {name}")
    }

    fn current_path(&self) -> Option<&Path> {
        self.playlist.get(self.current_idx).map(PathBuf::as_path)
    }

    fn start_track(&mut self) {
        self.stop_child();
        let Some(track) = self.current_path().map(Path::to_path_buf) else {
            return;
        };

        self.stop_flag = Arc::new(AtomicBool::new(false));
        self.seek_gen.fetch_add(1, Ordering::Relaxed);

        if let Ok(mut s) = self.shared.lock() {
            s.time_pos = 0.0;
            s.duration = 0.0;
            s.paused = false;
            s.eof_reached = false;
            s.seek_target = 0.0;
            s.frame = None;
        }

        let _ = fs::remove_file(&self.sock_path);
        let sock_arg = format!("--input-ipc-server={}", self.sock_path.display());

        // mpv handles audio + exact timeline/seek/volume via IPC.
        let spawn_res = Command::new("mpv")
            .arg("--no-video")
            .arg("--no-terminal")
            .arg("--really-quiet")
            .arg("--keep-open=yes")
            .arg(&sock_arg)
            .arg(&track)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();

        match spawn_res {
            Ok(child) => {
                self.child = Some(child);
                self.error = None;
                let sock = self.sock_path.clone();
                let ipc = Arc::clone(&self.ipc);
                thread::spawn(move || {
                    for _ in 0..40 {
                        if let Ok(mut stream) = UnixStream::connect(&sock) {
                            let _ = stream.set_read_timeout(Some(Duration::from_millis(80)));
                            let _ =
                                stream.write_all(b"{\"command\":[\"disable_event\",\"all\"]}\n");
                            let mut discard = String::new();
                            if let Ok(cloned) = stream.try_clone() {
                                let _ = BufReader::new(cloned).read_line(&mut discard);
                            }
                            if let Ok(mut guard) = ipc.lock() {
                                *guard = Some(stream);
                            }
                            break;
                        }
                        thread::sleep(Duration::from_millis(50));
                    }
                });
            }
            Err(e) => {
                self.error = Some(format!("Failed to start mpv: {e}"));
            }
        }

        let shared = Arc::clone(&self.shared);
        let stop = Arc::clone(&self.stop_flag);
        let seek_gen = Arc::clone(&self.seek_gen);
        thread::spawn(move || {
            stream_video_frames(&track, &shared, &stop, &seek_gen);
        });
    }

    fn stop_child(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Ok(mut guard) = self.ipc.lock()
            && let Some(mut stream) = guard.take()
        {
            let _ = stream.write_all(b"{\"command\":[\"quit\"]}\n");
        }
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = fs::remove_file(&self.sock_path);
    }

    fn send_cmd(&self, json_line: &str) {
        if let Ok(mut guard) = self.ipc.lock()
            && let Some(stream) = guard.as_mut()
        {
            let _ = stream.write_all(json_line.as_bytes());
            let _ = stream.write_all(b"\n");
            if let Ok(cloned) = stream.try_clone() {
                let mut line = String::new();
                let _ = BufReader::new(cloned).read_line(&mut line);
            }
        }
    }

    fn query_raw(&self, prop: &str) -> Option<String> {
        let mut guard = self.ipc.lock().ok()?;
        let stream = guard.as_mut()?;
        let cmd = format!("{{\"command\":[\"get_property\",\"{prop}\"]}}\n");
        stream.write_all(cmd.as_bytes()).ok()?;
        let mut reader = BufReader::new(stream.try_clone().ok()?);
        for _ in 0..8 {
            let mut line = String::new();
            if reader.read_line(&mut line).ok()? == 0 {
                return None;
            }
            if !line.contains("\"event\"") {
                return Some(line);
            }
        }
        None
    }

    fn query_property(&self, prop: &str) -> Option<f64> {
        let line = self.query_raw(prop)?;
        parse_mpv_number(&line)
    }

    fn query_bool(&self, prop: &str) -> Option<bool> {
        let line = self.query_raw(prop)?;
        if line.contains("\"data\":true") {
            Some(true)
        } else if line.contains("\"data\":false") {
            Some(false)
        } else {
            None
        }
    }

    pub fn tick(&mut self) -> bool {
        if self.last_tick.elapsed() < Duration::from_millis(65) {
            return false;
        }
        self.last_tick = Instant::now();

        let pos = self.query_property("time-pos");
        let dur = self.query_property("duration");
        let paused = self.query_bool("pause");
        let eof = self.query_bool("eof-reached").unwrap_or(false);

        let (is_paused, pos_now, dur_now) = if let Ok(mut s) = self.shared.lock() {
            if let Some(p) = pos {
                s.time_pos = p;
            }
            if let Some(d) = dur {
                s.duration = d;
            }
            if let Some(pa) = paused {
                s.paused = pa;
            }
            s.eof_reached = eof;
            (s.paused, s.time_pos, s.duration)
        } else {
            (false, 0.0, 0.0)
        };

        if eof && !is_paused && dur_now > 0.0 && pos_now >= dur_now - 1.5 {
            match self.loop_mode {
                LoopMode::One => {
                    self.seek_abs(0.0);
                    self.send_cmd("{\"command\":[\"set_property\",\"pause\",false]}");
                }
                LoopMode::All => self.next_track(true),
                LoopMode::Off => {
                    if self.current_idx + 1 < self.playlist.len() || self.shuffle {
                        self.next_track(false);
                    }
                }
            }
        }

        true
    }

    fn toggle_pause(&mut self) {
        let next_pause = self
            .shared
            .lock()
            .map(|mut s| {
                s.paused = !s.paused;
                s.paused
            })
            .unwrap_or(false);
        self.send_cmd(&format!(
            "{{\"command\":[\"set_property\",\"pause\",{next_pause}]}}"
        ));
    }

    fn seek_abs(&self, target: f64) {
        if let Ok(mut s) = self.shared.lock() {
            s.time_pos = target;
            s.seek_target = target;
        }
        self.seek_gen.fetch_add(1, Ordering::Relaxed);
        self.send_cmd(&format!(
            "{{\"command\":[\"seek\",{target:.2},\"absolute+exact\"]}}"
        ));
    }

    fn seek_rel(&self, secs: f64) {
        let target = if let Ok(s) = self.shared.lock() {
            let max_t = if s.duration > 0.5 {
                s.duration - 0.5
            } else {
                (s.time_pos + secs).max(0.0)
            };
            (s.time_pos + secs).clamp(0.0, max_t)
        } else {
            return;
        };
        self.seek_abs(target);
    }

    fn seek_pct(&self, pct: f64) {
        let dur = self.shared.lock().map(|s| s.duration).unwrap_or(0.0);
        if dur > 0.0 {
            let target = (dur * pct).clamp(0.0, dur);
            self.seek_abs(target);
        }
    }

    fn set_volume(&self, vol: f64) {
        let clamped = vol.clamp(0.0, 100.0);
        if let Ok(mut s) = self.shared.lock() {
            s.volume = clamped;
        }
        self.send_cmd(&format!(
            "{{\"command\":[\"set_property\",\"volume\",{clamped:.0}]}}"
        ));
    }

    fn adjust_volume(&self, delta: f64) {
        let vol = self
            .shared
            .lock()
            .map(|mut s| {
                s.volume = (s.volume + delta).clamp(0.0, 100.0);
                s.volume
            })
            .unwrap_or(100.0);
        self.send_cmd(&format!(
            "{{\"command\":[\"set_property\",\"volume\",{vol:.0}]}}"
        ));
    }

    fn next_track(&mut self, wrap: bool) {
        if self.playlist.is_empty() {
            return;
        }
        if self.shuffle && self.playlist.len() > 1 {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos() as usize)
                .unwrap_or(1);
            let mut next = nanos % self.playlist.len();
            if next == self.current_idx {
                next = (next + 1) % self.playlist.len();
            }
            self.current_idx = next;
            self.start_track();
            return;
        }
        if self.current_idx + 1 < self.playlist.len() {
            self.current_idx += 1;
            self.start_track();
        } else if wrap {
            self.current_idx = 0;
            self.start_track();
        }
    }

    fn prev_track(&mut self) {
        if self.playlist.is_empty() {
            return;
        }
        let pos = self.shared.lock().map(|s| s.time_pos).unwrap_or(0.0);
        if pos > 3.0 {
            self.seek_abs(0.0);
            return;
        }
        if self.current_idx > 0 {
            self.current_idx -= 1;
        } else {
            self.current_idx = self.playlist.len() - 1;
        }
        self.start_track();
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> AppCommand {
        if key.kind == KeyEventKind::Repeat
            && matches!(
                key.code,
                KeyCode::Char(' ')
                    | KeyCode::Char('l')
                    | KeyCode::Char('s')
                    | KeyCode::Char('n')
                    | KeyCode::Char('p')
            )
        {
            return AppCommand::None;
        }
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => return AppCommand::CloseSelf,
            KeyCode::Tab => {
                self.focused_btn = Some(match self.focused_btn {
                    Some(i) => (i + 1) % 5,
                    None => 0,
                });
            }
            KeyCode::BackTab => {
                self.focused_btn = Some(match self.focused_btn {
                    Some(i) => (i + 4) % 5,
                    None => 4,
                });
            }
            KeyCode::Enter => match self.focused_btn {
                Some(0) => self.prev_track(),
                Some(1) | None => self.toggle_pause(),
                Some(2) => self.next_track(true),
                Some(3) => self.loop_mode = self.loop_mode.next(),
                Some(4) => self.shuffle = !self.shuffle,
                _ => {}
            },
            KeyCode::Char(' ') => self.toggle_pause(),
            KeyCode::Right | KeyCode::Char('f') => self.seek_rel(5.0),
            KeyCode::Left | KeyCode::Char('b') => self.seek_rel(-5.0),
            KeyCode::Char('n') | KeyCode::Char('>') => self.next_track(true),
            KeyCode::Char('p') | KeyCode::Char('<') => self.prev_track(),
            KeyCode::Char('l') => self.loop_mode = self.loop_mode.next(),
            KeyCode::Char('s') => self.shuffle = !self.shuffle,
            KeyCode::Char('+') | KeyCode::Char('=') | KeyCode::Up => self.adjust_volume(5.0),
            KeyCode::Char('-') | KeyCode::Down => self.adjust_volume(-5.0),
            _ => {}
        }
        AppCommand::None
    }

    pub fn handle_mouse(&mut self, mouse: MouseEvent, _inner: Rect) -> AppCommand {
        match mouse.kind {
            MouseEventKind::ScrollUp => {
                self.adjust_volume(5.0);
                return AppCommand::None;
            }
            MouseEventKind::ScrollDown => {
                self.adjust_volume(-5.0);
                return AppCommand::None;
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                for (rect, target) in self.hits.clone() {
                    if let VideoHit::VolumeBar(bar) = target
                        && mouse.column >= rect.x
                        && mouse.column < rect.x + rect.width
                        && mouse.row >= rect.y
                        && mouse.row < rect.y + rect.height
                        && bar.height > 0
                    {
                        let from_bottom = (bar.y + bar.height - 1).saturating_sub(mouse.row);
                        let pct = (from_bottom as f64 + 0.5) / bar.height as f64;
                        self.set_volume(pct * 100.0);
                        break;
                    }
                }
                return AppCommand::None;
            }
            MouseEventKind::Down(MouseButton::Left) => {}
            _ => return AppCommand::None,
        }
        for (rect, target) in self.hits.clone() {
            if mouse.column >= rect.x
                && mouse.column < rect.x + rect.width
                && mouse.row >= rect.y
                && mouse.row < rect.y + rect.height
            {
                match target {
                    VideoHit::Prev => self.prev_track(),
                    VideoHit::PlayPause => self.toggle_pause(),
                    VideoHit::Next => self.next_track(true),
                    VideoHit::Loop => self.loop_mode = self.loop_mode.next(),
                    VideoHit::Shuffle => self.shuffle = !self.shuffle,
                    VideoHit::SeekBar(bar) => {
                        if bar.width > 0 {
                            let pct = (mouse.column - bar.x) as f64 / bar.width as f64;
                            self.seek_pct(pct);
                        }
                    }
                    VideoHit::VolumeBar(bar) => {
                        if bar.height > 0 {
                            let from_bottom = (bar.y + bar.height - 1).saturating_sub(mouse.row);
                            let pct = (from_bottom as f64 + 0.5) / bar.height as f64;
                            self.set_volume(pct * 100.0);
                        }
                    }
                }
                break;
            }
        }
        AppCommand::None
    }

    pub fn render(&mut self, frame: &mut Frame, area: Rect, theme: &ThemePalette) {
        self.hits.clear();
        if area.height < 6 || area.width < 20 {
            return;
        }
        frame.render_widget(
            Paragraph::new("").style(Style::default().bg(theme.bg)),
            area,
        );

        let chunks = Layout::default()
            .direction(LayoutDirection::Vertical)
            .constraints([
                Constraint::Length(2), // Title header
                Constraint::Min(4),    // Video + Volume bar
                Constraint::Length(2), // Seek bar + duration
                Constraint::Length(2), // Transport buttons + hints
            ])
            .split(area);

        // 1. Header
        let video_name = self
            .current_path()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "No video".to_string());

        let (time_pos, duration, paused, volume) = self
            .shared
            .lock()
            .map(|s| (s.time_pos, s.duration, s.paused, s.volume))
            .unwrap_or((0.0, 0.0, false, 100.0));

        let status_label = if let Some(err) = &self.error {
            err.clone()
        } else if paused {
            format!(
                "Paused · Video {}/{} · Vol {:.0}%",
                self.current_idx + 1,
                self.playlist.len(),
                volume
            )
        } else {
            format!(
                "Playing · Video {}/{} · Vol {:.0}%",
                self.current_idx + 1,
                self.playlist.len(),
                volume
            )
        };

        let tty = is_linux_tty();
        let play_icon = if tty { ">" } else { "▶" };
        let header = vec![
            Line::from(Span::styled(
                format!(" {play_icon}  {video_name}"),
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from(Span::styled(
                format!(" {status_label}"),
                Style::default().fg(theme.text_dim),
            )),
        ];
        frame.render_widget(Paragraph::new(header), chunks[0]);

        // 2. Video picture + Vertical Volume Bar
        let vid_block = Block::default()
            .borders(Borders::TOP | Borders::BOTTOM)
            .border_style(Style::default().fg(theme.border_inactive));
        let vid_inner = vid_block.inner(chunks[1]);
        frame.render_widget(vid_block, chunks[1]);

        let (canvas_area, vol_area) = if vid_inner.width >= 26 && vid_inner.height >= 4 {
            let split = Layout::default()
                .direction(LayoutDirection::Horizontal)
                .constraints([
                    Constraint::Min(16),
                    Constraint::Length(1),
                    Constraint::Length(5),
                ])
                .split(vid_inner);
            (split[0], Some(split[2]))
        } else {
            (vid_inner, None)
        };

        if let Ok(s) = self.shared.lock()
            && let Some(vframe) = &s.frame
        {
            render_rgb_halfblock(frame, canvas_area, vframe, theme.bg);
        }

        if let Some(v_area) = vol_area
            && let Some(bar_rect) = render_volume_bar(frame, v_area, volume, theme)
        {
            self.hits.push((bar_rect, VideoHit::VolumeBar(bar_rect)));
        }

        // 3. Progress bar + duration
        let pct = if duration > 0.0 {
            (time_pos / duration).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let time_text = format!(
            " {} / {} ",
            format_duration(time_pos),
            format_duration(duration)
        );
        let time_w = time_text.chars().count() as u16;
        let bar_area = Rect::new(
            chunks[2].x + 1,
            chunks[2].y,
            chunks[2].width.saturating_sub(time_w + 2),
            1,
        );
        if bar_area.width > 4 {
            let filled = ((bar_area.width as f64) * pct).round() as u16;
            let empty = bar_area.width.saturating_sub(filled);
            let bar_line = Line::from(vec![
                Span::styled(
                    (if tty { "=" } else { "━" }).repeat(filled as usize),
                    Style::default().fg(theme.accent),
                ),
                Span::styled(
                    (if tty { "-" } else { "─" }).repeat(empty as usize),
                    Style::default().fg(theme.border_inactive),
                ),
                Span::styled(time_text, Style::default().fg(theme.text)),
            ]);
            frame.render_widget(
                Paragraph::new(bar_line),
                Rect::new(bar_area.x, bar_area.y, chunks[2].width - 1, 1),
            );
            self.hits.push((bar_area, VideoHit::SeekBar(bar_area)));
        }

        // 4. Transport buttons
        let play_label = if tty {
            if paused { " > Play " } else { " || Pause " }
        } else if paused {
            " ▶ Play "
        } else {
            " ⏸ Pause "
        };
        let prev_label = if tty { " << Prev " } else { " ⏮ Prev " };
        let next_label = if tty { " Next >> " } else { " ⏭ Next " };
        let shuffle_label = if self.shuffle {
            " Shuffle: On "
        } else {
            " Shuffle: Off "
        };
        let btns = vec![
            (prev_label, VideoHit::Prev, theme.text, theme.surface),
            (play_label, VideoHit::PlayPause, theme.bar_bg, theme.accent),
            (next_label, VideoHit::Next, theme.text, theme.surface),
            (
                self.loop_mode.label(),
                VideoHit::Loop,
                if self.loop_mode == LoopMode::Off {
                    theme.text_dim
                } else {
                    theme.accent
                },
                theme.surface,
            ),
            (
                shuffle_label,
                VideoHit::Shuffle,
                if self.shuffle {
                    theme.accent_alt
                } else {
                    theme.text_dim
                },
                theme.surface,
            ),
        ];

        let mut bx = chunks[3].x + 1;
        let max_x = chunks[3].x + chunks[3].width;
        for (idx, (label, hit, fg, bg)) in btns.into_iter().enumerate() {
            let text = if matches!(hit, VideoHit::Loop) {
                format!(" {label} ")
            } else {
                label.to_string()
            };
            let w = text.chars().count() as u16;
            if bx + w > max_x {
                break;
            }
            let r = Rect::new(bx, chunks[3].y, w, 1);
            let is_focused = self.focused_btn == Some(idx);
            let style = if is_focused {
                Style::default()
                    .fg(theme.bar_bg)
                    .bg(theme.accent_alt)
                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
            } else {
                Style::default().fg(fg).bg(bg).add_modifier(Modifier::BOLD)
            };
            frame.render_widget(Paragraph::new(text).style(style), r);
            self.hits.push((r, hit));
            bx += w + 1;
        }

        if chunks[3].height >= 2 {
            frame.render_widget(
                Paragraph::new(
                    " [Tab] Focus  [Enter] Activate  [Space] Play/Pause  [←/→] ±5s  [p/n] Prev/Next  [l] Loop  [s] Shuffle  [q] Close",
                )
                .style(Style::default().fg(theme.text_dim)),
                Rect::new(chunks[3].x, chunks[3].y + 1, chunks[3].width, 1),
            );
        }
    }
}

impl Drop for VideoPlayerApp {
    fn drop(&mut self) {
        self.stop_child();
    }
}

fn probe_video_dims(path: &Path) -> (u16, u16) {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output();

    let (vw, vh) = out
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| {
            let parts: Vec<&str> = s.trim().split(',').collect();
            if parts.len() == 2 {
                Some((parts[0].parse::<u32>().ok()?, parts[1].parse::<u32>().ok()?))
            } else {
                None
            }
        })
        .unwrap_or((16, 9));

    let target_w = 240u32;
    let mut target_h = ((target_w * vh) / vw.max(1)).clamp(24, 160);
    if !target_h.is_multiple_of(2) {
        target_h += 1;
    }
    (target_w as u16, target_h as u16)
}

fn stream_video_frames(
    path: &Path,
    shared: &Arc<Mutex<SharedVideoState>>,
    stop: &Arc<AtomicBool>,
    seek_gen: &Arc<AtomicU64>,
) {
    let (fw, fh) = probe_video_dims(path);
    let frame_bytes = (fw as usize) * (fh as usize) * 3;
    let fps = 15.0f64;

    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let cur_gen = seek_gen.load(Ordering::Relaxed);
        let start_sec = shared.lock().map(|s| s.seek_target).unwrap_or(0.0);

        let Ok(mut child) = Command::new("ffmpeg")
            .arg("-ss")
            .arg(format!("{start_sec:.2}"))
            .arg("-v")
            .arg("error")
            .arg("-i")
            .arg(path)
            .arg("-vf")
            .arg(format!("fps={fps},scale={fw}:{fh}:flags=lanczos"))
            .arg("-f")
            .arg("rawvideo")
            .arg("-pix_fmt")
            .arg("rgb24")
            .arg("-")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            break;
        };

        let Some(mut stdout) = child.stdout.take() else {
            let _ = child.kill();
            break;
        };

        let mut frame_idx = 0u64;
        loop {
            if stop.load(Ordering::Relaxed) || seek_gen.load(Ordering::Relaxed) != cur_gen {
                break;
            }
            let mut buf = vec![0u8; frame_bytes];
            if read_exact_or_eof(&mut stdout, &mut buf) < frame_bytes {
                break;
            }
            let frame_pts = start_sec + (frame_idx as f64) / fps;
            frame_idx += 1;

            // Pace video frames to mpv's audio time-pos.
            loop {
                if stop.load(Ordering::Relaxed) || seek_gen.load(Ordering::Relaxed) != cur_gen {
                    break;
                }
                let (paused, time_pos) = shared
                    .lock()
                    .map(|s| (s.paused, s.time_pos))
                    .unwrap_or((false, 0.0));
                if !paused && frame_pts <= time_pos + 0.08 {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }

            if stop.load(Ordering::Relaxed) || seek_gen.load(Ordering::Relaxed) != cur_gen {
                break;
            }
            if let Ok(mut s) = shared.lock() {
                s.frame = Some(VideoFrame {
                    width: fw,
                    height: fh,
                    rgb: buf,
                });
            }
        }

        let _ = child.kill();
        let _ = child.wait();

        if seek_gen.load(Ordering::Relaxed) == cur_gen {
            // Reached end of stream naturally; wait for loop/seek/stop.
            while !stop.load(Ordering::Relaxed) && seek_gen.load(Ordering::Relaxed) == cur_gen {
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

fn render_rgb_halfblock(frame: &mut Frame, area: Rect, vframe: &VideoFrame, bg: Color) {
    if area.width < 2 || area.height < 2 || vframe.width == 0 || vframe.height == 0 {
        return;
    }
    let fw = vframe.width as usize;
    let fh = vframe.height as usize;

    // Fit preserving aspect ratio inside area.width x (area.height * 2).
    let max_w = area.width as usize;
    let max_h_px = (area.height as usize) * 2;
    let (draw_w, draw_h_px) = if max_w * fh <= max_h_px * fw {
        (max_w, (max_w * fh / fw).max(2))
    } else {
        ((max_h_px * fw / fh).max(2), max_h_px)
    };
    let cell_h = draw_h_px.div_ceil(2);
    let x_off = area.x + area.width.saturating_sub(draw_w as u16) / 2;
    let y_off = area.y + area.height.saturating_sub(cell_h as u16) / 2;

    let tty = is_linux_tty();
    let buf = frame.buffer_mut();
    for cy in 0..cell_h.min(area.height as usize) {
        let py_top = cy * 2;
        let py_bot = py_top + 1;
        let has_bot = py_bot < draw_h_px;

        for cx in 0..draw_w.min(area.width as usize) {
            let top = sample_bilinear(vframe, cx, py_top, draw_w, draw_h_px, tty);
            let bot = if has_bot {
                sample_bilinear(vframe, cx, py_bot, draw_w, draw_h_px, tty)
            } else {
                bg
            };

            if let Some(cell) = buf.cell_mut((x_off + cx as u16, y_off + cy as u16)) {
                cell.set_char('▀').set_fg(top).set_bg(bot);
            }
        }
    }
}

fn sample_bilinear(
    vframe: &VideoFrame,
    dx: usize,
    dy: usize,
    dw: usize,
    dh: usize,
    tty: bool,
) -> Color {
    let fw = vframe.width as usize;
    let fh = vframe.height as usize;
    let fx = (dx as f32 + 0.5) * (fw as f32) / (dw as f32) - 0.5;
    let fy = (dy as f32 + 0.5) * (fh as f32) / (dh as f32) - 0.5;

    let x0 = (fx.floor().max(0.0) as usize).min(fw - 1);
    let y0 = (fy.floor().max(0.0) as usize).min(fh - 1);
    let x1 = (x0 + 1).min(fw - 1);
    let y1 = (y0 + 1).min(fh - 1);
    let tx = (fx - x0 as f32).clamp(0.0, 1.0);
    let ty = (fy - y0 as f32).clamp(0.0, 1.0);

    let p00 = (y0 * fw + x0) * 3;
    let p10 = (y0 * fw + x1) * 3;
    let p01 = (y1 * fw + x0) * 3;
    let p11 = (y1 * fw + x1) * 3;

    let mut rgb = [0u8; 3];
    for (c, out) in rgb.iter_mut().enumerate() {
        let top = vframe.rgb[p00 + c] as f32 * (1.0 - tx) + vframe.rgb[p10 + c] as f32 * tx;
        let bot = vframe.rgb[p01 + c] as f32 * (1.0 - tx) + vframe.rgb[p11 + c] as f32 * tx;
        *out = (top * (1.0 - ty) + bot * ty).round().clamp(0.0, 255.0) as u8;
    }

    if tty {
        rgb_to_ansi16(rgb[0], rgb[1], rgb[2])
    } else {
        Color::Rgb(rgb[0], rgb[1], rgb[2])
    }
}
