pub mod brag;
pub mod files;
pub mod media;
pub mod music;
pub mod pty_keys;
pub mod settings;
pub mod terminal;
pub mod video;

use crate::config::{Config, ThemePalette};
use brag::BragApp;
use crossterm::event::{KeyEvent, MouseEvent};
use files::FileExplorerApp;
use media::ImageViewerApp;
use music::MusicPlayerApp;
use ratatui::Frame;
use ratatui::layout::Rect;
use settings::SettingsApp;
use std::path::PathBuf;
use terminal::TerminalApp;
use video::VideoPlayerApp;

/// Commands an app can emit to the desktop / window manager.
#[derive(Debug, Clone)]
pub enum AppCommand {
    None,
    CloseSelf,
    OpenTerminal {
        cwd: Option<PathBuf>,
        command: Option<String>,
    },
    OpenImage(PathBuf),
    OpenMusic(PathBuf),
    OpenVideo(PathBuf),
    ApplyConfig(Config),
    SaveConfig(Config),
    ResetConfig,
}

/// Unified built-in app instance owned by a window.
pub enum AppInstance {
    Terminal(TerminalApp),
    Files(Box<FileExplorerApp>),
    Image(Box<ImageViewerApp>),
    Music(Box<MusicPlayerApp>),
    Video(Box<VideoPlayerApp>),
    Brag(BragApp),
    Settings(SettingsApp),
}

impl AppInstance {
    pub fn title(&self) -> String {
        match self {
            AppInstance::Terminal(t) => t.title(),
            AppInstance::Files(f) => f.title(),
            AppInstance::Image(i) => i.title(),
            AppInstance::Music(m) => m.title(),
            AppInstance::Video(v) => v.title(),
            AppInstance::Brag(b) => b.title(),
            AppInstance::Settings(_) => "Settings".to_string(),
        }
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        if let AppInstance::Terminal(t) = self {
            t.resize(cols, rows);
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> AppCommand {
        match self {
            AppInstance::Terminal(t) => t.handle_key(key),
            AppInstance::Files(f) => f.handle_key(key),
            AppInstance::Image(i) => i.handle_key(key),
            AppInstance::Music(m) => m.handle_key(key),
            AppInstance::Video(v) => v.handle_key(key),
            AppInstance::Brag(b) => b.handle_key(key),
            AppInstance::Settings(s) => s.handle_key(key),
        }
    }

    pub fn handle_paste(&mut self, text: &str) {
        if let AppInstance::Terminal(t) = self {
            t.handle_paste(text);
        }
    }

    pub fn handle_mouse(&mut self, mouse: MouseEvent, inner_area: Rect) -> AppCommand {
        match self {
            AppInstance::Terminal(t) => {
                t.handle_mouse(mouse, inner_area);
                AppCommand::None
            }
            AppInstance::Files(f) => f.handle_mouse(mouse, inner_area),
            AppInstance::Image(i) => i.handle_mouse(mouse, inner_area),
            AppInstance::Music(m) => m.handle_mouse(mouse, inner_area),
            AppInstance::Video(v) => v.handle_mouse(mouse, inner_area),
            AppInstance::Brag(_) => AppCommand::None,
            AppInstance::Settings(s) => s.handle_mouse(mouse, inner_area),
        }
    }

    pub fn render(&mut self, frame: &mut Frame, area: Rect, focused: bool, theme: &ThemePalette) {
        match self {
            AppInstance::Terminal(t) => t.render(frame, area, theme),
            AppInstance::Files(f) => f.render(frame, area, focused, theme),
            AppInstance::Image(i) => i.render(frame, area, theme),
            AppInstance::Music(m) => m.render(frame, area, theme),
            AppInstance::Video(v) => v.render(frame, area, theme),
            AppInstance::Brag(b) => b.render(frame, area, theme),
            AppInstance::Settings(s) => s.render(frame, area, focused, theme),
        }
    }

    pub fn cursor_position(&self, inner_area: Rect) -> Option<(u16, u16)> {
        match self {
            AppInstance::Terminal(t) => t.cursor_position(inner_area),
            _ => None,
        }
    }
}
