use crate::apps::AppCommand;
use crate::apps::files::is_audio_ext;
use crate::config::{ThemePalette, is_linux_tty, rgb_to_ansi16};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, MouseButton, MouseEvent, MouseEventKind};
use image::imageops::FilterType;
use image::{DynamicImage, RgbaImage};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction as LayoutDirection, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use std::f32::consts::PI;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const NUM_BANDS: usize = 48;
const SAMPLE_RATE: f32 = 8000.0;
const FRAME_SAMPLES: usize = 800; // 100ms per frame (10 Hz)

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopMode {
    Off,
    One,
    All,
}

impl LoopMode {
    pub(crate) fn next(self) -> Self {
        match self {
            LoopMode::Off => LoopMode::All,
            LoopMode::All => LoopMode::One,
            LoopMode::One => LoopMode::Off,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            LoopMode::Off => "Loop: Off",
            LoopMode::All => "Loop: All",
            LoopMode::One => "Loop: One",
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum MusicHit {
    Prev,
    PlayPause,
    Next,
    Loop,
    Shuffle,
    SeekBar(Rect),
    VolumeBar(Rect),
}

struct SharedPlayerState {
    time_pos: f64,
    duration: f64,
    paused: bool,
    eof_reached: bool,
    volume: f64,
    spectrum_frames: Vec<[f32; NUM_BANDS]>,
    cover_art: Option<DynamicImage>,
}

impl Default for SharedPlayerState {
    fn default() -> Self {
        Self {
            time_pos: 0.0,
            duration: 0.0,
            paused: false,
            eof_reached: false,
            volume: 100.0,
            spectrum_frames: Vec::new(),
            cover_art: None,
        }
    }
}

pub struct MusicPlayerApp {
    playlist: Vec<PathBuf>,
    current_idx: usize,
    loop_mode: LoopMode,
    shuffle: bool,
    child: Option<Child>,
    sock_path: PathBuf,
    ipc: Arc<Mutex<Option<UnixStream>>>,
    shared: Arc<Mutex<SharedPlayerState>>,
    hits: Vec<(Rect, MusicHit)>,
    focused_btn: Option<usize>,
    last_tick: Instant,
    smoothed_bands: [f32; NUM_BANDS],
    cover_cache: Option<((u16, u16), RgbaImage)>,
    error: Option<String>,
}

impl MusicPlayerApp {
    pub fn open(path: PathBuf) -> Self {
        let mut playlist = Vec::new();
        if let Some(parent) = path.parent()
            && let Ok(rd) = fs::read_dir(parent)
        {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_file() && is_audio_ext(&p) {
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
        let sock_path = std::env::temp_dir().join(format!("ssh-dm-mpv-{unique}.sock"));

        let mut app = Self {
            playlist,
            current_idx,
            loop_mode: LoopMode::Off,
            shuffle: false,
            child: None,
            sock_path,
            ipc: Arc::new(Mutex::new(None)),
            shared: Arc::new(Mutex::new(SharedPlayerState::default())),
            hits: Vec::new(),
            focused_btn: None,
            last_tick: Instant::now(),
            smoothed_bands: [0.0; NUM_BANDS],
            cover_cache: None,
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
            .unwrap_or_else(|| "Music".to_string());
        format!("Music: {name}")
    }

    fn current_path(&self) -> Option<&Path> {
        self.playlist.get(self.current_idx).map(PathBuf::as_path)
    }

    fn start_track(&mut self) {
        self.stop_child();
        let Some(track) = self.current_path().map(Path::to_path_buf) else {
            return;
        };

        if let Ok(mut s) = self.shared.lock() {
            s.time_pos = 0.0;
            s.duration = 0.0;
            s.paused = false;
            s.eof_reached = false;
            s.spectrum_frames.clear();
            s.cover_art = None;
        }
        self.cover_cache = None;
        self.smoothed_bands = [0.0; NUM_BANDS];

        let _ = fs::remove_file(&self.sock_path);
        let sock_arg = format!("--input-ipc-server={}", self.sock_path.display());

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

        // Decode real audio spectrum frames and embedded cover art in background via ffmpeg.
        let shared = Arc::clone(&self.shared);
        let track_cover = track.clone();
        thread::spawn(move || {
            decode_spectrum_frames(&track, &shared);
        });
        let shared_cover = Arc::clone(&self.shared);
        thread::spawn(move || {
            extract_cover_art(&track_cover, &shared_cover);
        });
    }

    fn stop_child(&mut self) {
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
        if self.last_tick.elapsed() < Duration::from_millis(90) {
            return false;
        }
        self.last_tick = Instant::now();

        let pos = self.query_property("time-pos");
        let dur = self.query_property("duration");
        let paused = self.query_bool("pause");
        let eof = self.query_bool("eof-reached").unwrap_or(false);

        let mut target_bands = [0.0f32; NUM_BANDS];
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

            if !s.paused && !s.spectrum_frames.is_empty() {
                let frame_idx =
                    ((s.time_pos * 10.0) as usize).min(s.spectrum_frames.len().saturating_sub(1));
                target_bands = s.spectrum_frames[frame_idx];
            }
            (s.paused, s.time_pos, s.duration)
        } else {
            (false, 0.0, 0.0)
        };

        // Smooth decay for crisp visual motion.
        for i in 0..NUM_BANDS {
            if target_bands[i] > self.smoothed_bands[i] {
                self.smoothed_bands[i] = target_bands[i];
            } else {
                self.smoothed_bands[i] = (self.smoothed_bands[i] * 0.72).max(target_bands[i]);
            }
        }

        if eof && !is_paused && dur_now > 0.0 && pos_now >= dur_now - 1.5 {
            match self.loop_mode {
                LoopMode::One => {
                    self.send_cmd("{\"command\":[\"seek\",0,\"absolute\"]}");
                    self.send_cmd("{\"command\":[\"set_property\",\"pause\",false]}");
                }
                LoopMode::All => {
                    self.next_track(true);
                }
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

    fn seek_rel(&self, secs: f64) {
        let target = if let Ok(mut s) = self.shared.lock() {
            let max_t = if s.duration > 0.5 {
                s.duration - 0.5
            } else {
                (s.time_pos + secs).max(0.0)
            };
            let t = (s.time_pos + secs).clamp(0.0, max_t);
            s.time_pos = t;
            t
        } else {
            return;
        };
        self.send_cmd(&format!(
            "{{\"command\":[\"seek\",{target:.2},\"absolute+exact\"]}}"
        ));
    }

    fn seek_pct(&self, pct: f64) {
        let target = if let Ok(mut s) = self.shared.lock()
            && s.duration > 0.0
        {
            let t = (s.duration * pct).clamp(0.0, s.duration);
            s.time_pos = t;
            Some(t)
        } else {
            None
        };
        if let Some(t) = target {
            self.send_cmd(&format!(
                "{{\"command\":[\"seek\",{t:.2},\"absolute+exact\"]}}"
            ));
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
            self.send_cmd("{\"command\":[\"seek\",0,\"absolute\"]}");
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
                    if let MusicHit::VolumeBar(bar) = target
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
                    MusicHit::Prev => self.prev_track(),
                    MusicHit::PlayPause => self.toggle_pause(),
                    MusicHit::Next => self.next_track(true),
                    MusicHit::Loop => self.loop_mode = self.loop_mode.next(),
                    MusicHit::Shuffle => self.shuffle = !self.shuffle,
                    MusicHit::SeekBar(bar) => {
                        if bar.width > 0 {
                            let pct = (mouse.column - bar.x) as f64 / bar.width as f64;
                            self.seek_pct(pct);
                        }
                    }
                    MusicHit::VolumeBar(bar) => {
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
                Constraint::Length(2), // Track header
                Constraint::Min(4),    // Spectrogram bars
                Constraint::Length(2), // Progress bar + time
                Constraint::Length(2), // Transport buttons
            ])
            .split(area);

        // 1. Track header
        let track_name = self
            .current_path()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "No track".to_string());

        let (time_pos, duration, paused, volume) = self
            .shared
            .lock()
            .map(|s| (s.time_pos, s.duration, s.paused, s.volume))
            .unwrap_or((0.0, 0.0, false, 100.0));

        let status_label = if let Some(err) = &self.error {
            err.clone()
        } else if paused {
            format!(
                "Paused · Track {}/{} · Vol {:.0}%",
                self.current_idx + 1,
                self.playlist.len(),
                volume
            )
        } else {
            format!(
                "Playing · Track {}/{} · Vol {:.0}%",
                self.current_idx + 1,
                self.playlist.len(),
                volume
            )
        };

        let tty = is_linux_tty();
        let note_icon = if tty { "*" } else { "♪" };
        let header = vec![
            Line::from(Span::styled(
                format!(" {note_icon}  {track_name}"),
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

        // 2. Embedded Album Cover (if present) + Spectrogram + Vertical Volume Slider
        let spec_block = Block::default()
            .borders(Borders::TOP | Borders::BOTTOM)
            .border_style(Style::default().fg(theme.border_inactive));
        let spec_inner = spec_block.inner(chunks[1]);
        frame.render_widget(spec_block, chunks[1]);

        let (main_area, vol_area) = if spec_inner.width >= 26 && spec_inner.height >= 4 {
            let split = Layout::default()
                .direction(LayoutDirection::Horizontal)
                .constraints([
                    Constraint::Min(16),
                    Constraint::Length(1),
                    Constraint::Length(5),
                ])
                .split(spec_inner);
            (split[0], Some(split[2]))
        } else {
            (spec_inner, None)
        };

        let cover_img = self.shared.lock().ok().and_then(|s| s.cover_art.clone());
        if let Some(img) = cover_img
            && main_area.width >= 44
            && main_area.height >= 4
        {
            let cover_w = ((main_area.height * 2).min(main_area.width / 3)).max(16);
            let cols = Layout::default()
                .direction(LayoutDirection::Horizontal)
                .constraints([
                    Constraint::Length(cover_w),
                    Constraint::Length(2),
                    Constraint::Min(16),
                ])
                .split(main_area);

            let key = (cols[0].width, cols[0].height);
            if self.cover_cache.as_ref().is_none_or(|(k, _)| *k != key) {
                let resized = img
                    .resize(
                        cols[0].width as u32,
                        (cols[0].height as u32) * 2,
                        FilterType::Lanczos3,
                    )
                    .to_rgba8();
                self.cover_cache = Some((key, resized));
            }
            if let Some((_, rgba)) = &self.cover_cache {
                render_cover_halfblock(frame, cols[0], rgba, theme.bg);
            }
            render_spectrogram(frame, cols[2], &self.smoothed_bands, theme);
        } else {
            render_spectrogram(frame, main_area, &self.smoothed_bands, theme);
        }

        if let Some(v_area) = vol_area
            && let Some(bar_rect) = render_volume_bar(frame, v_area, volume, theme)
        {
            self.hits.push((bar_rect, MusicHit::VolumeBar(bar_rect)));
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
            self.hits.push((bar_area, MusicHit::SeekBar(bar_area)));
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
            (prev_label, MusicHit::Prev, theme.text, theme.surface),
            (play_label, MusicHit::PlayPause, theme.bar_bg, theme.accent),
            (next_label, MusicHit::Next, theme.text, theme.surface),
            (
                self.loop_mode.label(),
                MusicHit::Loop,
                if self.loop_mode == LoopMode::Off {
                    theme.text_dim
                } else {
                    theme.accent
                },
                theme.surface,
            ),
            (
                shuffle_label,
                MusicHit::Shuffle,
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
            let text = if matches!(hit, MusicHit::Loop) {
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

impl Drop for MusicPlayerApp {
    fn drop(&mut self) {
        self.stop_child();
    }
}

pub(crate) fn render_volume_bar(
    frame: &mut Frame,
    area: Rect,
    volume: f64,
    theme: &ThemePalette,
) -> Option<Rect> {
    if area.height < 4 || area.width < 4 {
        return None;
    }

    // Top label ("VOL"), vertical pill bar, bottom percentage ("100%").
    frame.render_widget(
        Paragraph::new("VOL").style(
            Style::default()
                .fg(theme.text_dim)
                .add_modifier(Modifier::BOLD),
        ),
        Rect::new(area.x + 1, area.y, area.width - 1, 1),
    );
    let pct_str = format!("{:>3.0}%", volume.clamp(0.0, 100.0));
    frame.render_widget(
        Paragraph::new(pct_str).style(Style::default().fg(theme.text_dim)),
        Rect::new(area.x, area.y + area.height - 1, area.width, 1),
    );

    let bar_h = area.height.saturating_sub(2);
    if bar_h == 0 {
        return None;
    }
    let bar_x = area.x + 1;
    let bar_w = 2u16.min(area.width.saturating_sub(1));
    let bar_rect = Rect::new(bar_x, area.y + 1, bar_w, bar_h);

    let max_px = (bar_h as f64) * 2.0;
    let filled_px = ((volume.clamp(0.0, 100.0) / 100.0) * max_px).round() as u16;
    let buf = frame.buffer_mut();

    for cy in 0..bar_h {
        let row_from_bottom = bar_h - 1 - cy;
        let bot_px = row_from_bottom * 2;
        let top_px = bot_px + 1;

        let top_c = if top_px < filled_px {
            theme.accent
        } else {
            theme.surface
        };
        let bot_c = if bot_px < filled_px {
            theme.accent
        } else {
            theme.surface
        };

        for dx in 0..bar_w {
            if let Some(cell) = buf.cell_mut((bar_x + dx, bar_rect.y + cy)) {
                cell.set_char('▀').set_fg(top_c).set_bg(bot_c);
            }
        }
    }

    Some(bar_rect)
}

fn render_spectrogram(
    frame: &mut Frame,
    area: Rect,
    bands: &[f32; NUM_BANDS],
    theme: &ThemePalette,
) {
    if area.width < 4 || area.height < 2 {
        return;
    }

    // Fit up to NUM_BANDS bars across the full available width.
    let usable_w = area.width.saturating_sub(2) as usize;
    let bar_count = (usable_w / 2).clamp(4, NUM_BANDS);
    let step = (usable_w / bar_count).max(2);
    let bar_w = if step >= 3 { step - 1 } else { 1 };
    let total_w = (bar_count * step).saturating_sub(step - bar_w) as u16;
    let start_x = area.x + area.width.saturating_sub(total_w) / 2;

    let buf = frame.buffer_mut();
    let max_px = (area.height as f32) * 2.0;

    for b in 0..bar_count {
        let src_idx = (b * NUM_BANDS) / bar_count;
        let level = bands[src_idx].clamp(0.0, 1.0);
        let filled_px = (level * max_px).round() as u16;
        let bx = start_x + (b * step) as u16;

        for cy in 0..area.height {
            let row_from_bottom = area.height - 1 - cy;
            let bot_px = row_from_bottom * 2;
            let top_px = bot_px + 1;

            let color = if row_from_bottom * 3 >= area.height * 2 {
                theme.accent_alt
            } else if row_from_bottom * 3 >= area.height {
                theme.accent
            } else {
                theme.border_active
            };

            let top_c = if top_px < filled_px { color } else { theme.bg };
            let bot_c = if bot_px < filled_px { color } else { theme.bg };

            for dx in 0..bar_w as u16 {
                if bx + dx < area.x + area.width
                    && let Some(cell) = buf.cell_mut((bx + dx, area.y + cy))
                {
                    cell.set_char('▀').set_fg(top_c).set_bg(bot_c);
                }
            }
        }
    }
}

fn extract_cover_art(path: &Path, shared: &Arc<Mutex<SharedPlayerState>>) {
    let Ok(output) = Command::new("ffmpeg")
        .arg("-v")
        .arg("error")
        .arg("-i")
        .arg(path)
        .arg("-an")
        .arg("-vcodec")
        .arg("png")
        .arg("-frames:v")
        .arg("1")
        .arg("-f")
        .arg("image2pipe")
        .arg("-")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
    else {
        return;
    };

    if !output.status.success() || output.stdout.is_empty() {
        return;
    }

    if let Ok(img) = image::load_from_memory(&output.stdout) {
        let thumb = img.thumbnail(240, 240);
        if let Ok(mut s) = shared.lock() {
            s.cover_art = Some(thumb);
        }
    }
}

fn render_cover_halfblock(frame: &mut Frame, area: Rect, img: &RgbaImage, bg: Color) {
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
            let top = blend_rgba(img.get_pixel(cx as u32, py_top).0, bg);
            let bot = if py_bot < img.height() {
                blend_rgba(img.get_pixel(cx as u32, py_bot).0, bg)
            } else {
                bg
            };
            if let Some(cell) = buf.cell_mut((x_off + cx, y_off + cy)) {
                cell.set_char('▀').set_fg(top).set_bg(bot);
            }
        }
    }
}

fn blend_rgba(px: [u8; 4], bg: Color) -> Color {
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

fn decode_spectrum_frames(path: &Path, shared: &Arc<Mutex<SharedPlayerState>>) {
    let Ok(mut child) = Command::new("ffmpeg")
        .arg("-v")
        .arg("error")
        .arg("-i")
        .arg(path)
        .arg("-ac")
        .arg("1")
        .arg("-ar")
        .arg("8000")
        .arg("-f")
        .arg("s16le")
        .arg("-")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return;
    };

    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        return;
    };

    // Precompute Goertzel coefficients for 24 log-spaced frequencies (70Hz..3600Hz).
    let coeffs: [f32; NUM_BANDS] = std::array::from_fn(|i| {
        let t = i as f32 / (NUM_BANDS - 1) as f32;
        let freq = 70.0 * (3600.0f32 / 70.0).powf(t);
        let omega = 2.0 * PI * freq / SAMPLE_RATE;
        2.0 * omega.cos()
    });

    let mut raw = vec![0u8; FRAME_SAMPLES * 2];
    let mut samples = [0.0f32; FRAME_SAMPLES];
    loop {
        if read_exact_or_eof(&mut stdout, &mut raw) == 0 {
            break;
        }
        for (i, chunk) in raw.as_chunks::<2>().0.iter().enumerate() {
            let s = i16::from_le_bytes(*chunk);
            samples[i] = s as f32 / 32768.0;
        }

        let mut bands = [0.0f32; NUM_BANDS];
        for (b, &coeff) in coeffs.iter().enumerate() {
            let mut s1 = 0.0f32;
            let mut s2 = 0.0f32;
            for &x in &samples {
                let s0 = x + coeff * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            let power = (s1 * s1 + s2 * s2 - coeff * s1 * s2).max(0.0).sqrt();
            // Log compression tuned so music fills most of the spectrogram height.
            let norm = ((power / 16.0) + 1.0).ln() / 1.15;
            bands[b] = norm.clamp(0.0, 1.0);
        }

        if let Ok(mut s) = shared.lock() {
            s.spectrum_frames.push(bands);
        }
    }
    let _ = child.wait();
}

pub(crate) fn read_exact_or_eof<R: Read>(reader: &mut R, buf: &mut [u8]) -> usize {
    let mut total = 0;
    while total < buf.len() {
        match reader.read(&mut buf[total..]) {
            Ok(0) | Err(_) => break,
            Ok(n) => total += n,
        }
    }
    total
}

pub(crate) fn parse_mpv_number(line: &str) -> Option<f64> {
    let idx = line.find("\"data\":")?;
    let rest = line[idx + 7..].trim_start();
    let end = rest
        .find(|c: char| !c.is_ascii_digit() && c != '.' && c != '-')
        .unwrap_or(rest.len());
    rest[..end].parse::<f64>().ok()
}

pub(crate) fn format_duration(secs: f64) -> String {
    let total = secs.max(0.0).round() as u64;
    let mins = total / 60;
    let s = total % 60;
    format!("{mins:02}:{s:02}")
}
