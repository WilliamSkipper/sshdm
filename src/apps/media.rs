use crate::apps::AppCommand;
use crate::config::{ThemePalette, is_linux_tty, rgb_to_ansi16};
use crossterm::event::{KeyCode, KeyEvent, MouseEvent, MouseEventKind};
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, RgbaImage};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction as LayoutDirection, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::Paragraph;
use std::path::PathBuf;

pub struct ImageViewerApp {
    name: String,
    orig_dims: (u32, u32),
    image: Option<DynamicImage>,
    error: Option<String>,
    zoom_pct: u16,
    pan_x: i32,
    pan_y: i32,
    cache: Option<((u16, u16, u16), RgbaImage)>,
}

impl ImageViewerApp {
    pub fn open(path: PathBuf) -> Self {
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "Image".to_string());

        match image::open(&path) {
            Ok(img) => {
                let dims = img.dimensions();
                let pre = if dims.0 > 1280 || dims.1 > 1280 {
                    img.thumbnail(1280, 1280)
                } else {
                    img
                };
                Self {
                    name,
                    orig_dims: dims,
                    image: Some(pre),
                    error: None,
                    zoom_pct: 100,
                    pan_x: 0,
                    pan_y: 0,
                    cache: None,
                }
            }
            Err(e) => Self {
                name,
                orig_dims: (0, 0),
                image: None,
                error: Some(format!("Failed to open image: {e}")),
                zoom_pct: 100,
                pan_x: 0,
                pan_y: 0,
                cache: None,
            },
        }
    }

    pub fn title(&self) -> String {
        if self.orig_dims.0 > 0 {
            format!(
                "Image: {} ({}x{})",
                self.name, self.orig_dims.0, self.orig_dims.1
            )
        } else {
            format!("Image: {}", self.name)
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> AppCommand {
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => return AppCommand::CloseSelf,
            KeyCode::Char('+') | KeyCode::Char('=') => {
                self.zoom_pct = (self.zoom_pct + 25).min(400);
                self.cache = None;
            }
            KeyCode::Char('-') | KeyCode::Char('_') => {
                self.zoom_pct = self.zoom_pct.saturating_sub(25).max(25);
                self.cache = None;
            }
            KeyCode::Char('0') => {
                self.zoom_pct = 100;
                self.pan_x = 0;
                self.pan_y = 0;
                self.cache = None;
            }
            KeyCode::Left | KeyCode::Char('h') => self.pan_x -= 4,
            KeyCode::Right | KeyCode::Char('l') => self.pan_x += 4,
            KeyCode::Up | KeyCode::Char('k') => self.pan_y -= 4,
            KeyCode::Down | KeyCode::Char('j') => self.pan_y += 4,
            _ => {}
        }
        AppCommand::None
    }

    pub fn handle_mouse(&mut self, mouse: MouseEvent, _inner: Rect) -> AppCommand {
        match mouse.kind {
            MouseEventKind::ScrollUp => {
                self.zoom_pct = (self.zoom_pct + 25).min(400);
                self.cache = None;
            }
            MouseEventKind::ScrollDown => {
                self.zoom_pct = self.zoom_pct.saturating_sub(25).max(25);
                self.cache = None;
            }
            _ => {}
        }
        AppCommand::None
    }

    pub fn render(&mut self, frame: &mut Frame, area: Rect, theme: &ThemePalette) {
        if area.height < 2 || area.width < 4 {
            return;
        }
        frame.render_widget(
            Paragraph::new("").style(Style::default().bg(theme.bg)),
            area,
        );

        let chunks = Layout::default()
            .direction(LayoutDirection::Vertical)
            .constraints([Constraint::Min(1), Constraint::Length(1)])
            .split(area);

        let view = chunks[0];
        if let Some(err) = &self.error {
            frame.render_widget(
                Paragraph::new(format!(" {err}")).style(Style::default().fg(theme.danger)),
                view,
            );
        } else if let Some(img) = &self.image {
            let target_w = ((view.width as u32 * self.zoom_pct as u32) / 100).max(2);
            let target_h = ((view.height as u32 * 2 * self.zoom_pct as u32) / 100).max(2);
            let key = (view.width, view.height, self.zoom_pct);
            if self.cache.as_ref().is_none_or(|(k, _)| *k != key) {
                let resized = img
                    .resize(target_w, target_h, FilterType::Lanczos3)
                    .to_rgba8();
                self.cache = Some((key, resized));
            }
            if let Some((_, rgba)) = &self.cache {
                draw_halfblock(frame, view, rgba, self.pan_x, self.pan_y, theme.bg);
            }
        }

        let footer = format!(
            " {}x{} · {}% · [+/-] Zoom  [Arrows] Pan  [0] Fit  [q] Close",
            self.orig_dims.0, self.orig_dims.1, self.zoom_pct
        );
        frame.render_widget(
            Paragraph::new(footer).style(
                Style::default()
                    .bg(theme.surface)
                    .fg(theme.text_dim)
                    .add_modifier(Modifier::BOLD),
            ),
            chunks[1],
        );
    }
}

fn draw_halfblock(
    frame: &mut Frame,
    area: Rect,
    img: &RgbaImage,
    pan_x: i32,
    pan_y: i32,
    bg: Color,
) {
    let iw = img.width() as i32;
    let ih = img.height() as i32;
    let aw = area.width as i32;
    let ah_px = (area.height as i32) * 2;

    let origin_x = (aw - iw) / 2 - pan_x;
    let origin_y = (ah_px - ih) / 2 - pan_y;

    let buf = frame.buffer_mut();
    for cy in 0..area.height as i32 {
        for cx in 0..aw {
            let ix = cx - origin_x;
            let iy_top = cy * 2 - origin_y;
            let iy_bot = iy_top + 1;

            let top = if ix >= 0 && ix < iw && iy_top >= 0 && iy_top < ih {
                blend(img.get_pixel(ix as u32, iy_top as u32).0, bg)
            } else {
                bg
            };
            let bot = if ix >= 0 && ix < iw && iy_bot >= 0 && iy_bot < ih {
                blend(img.get_pixel(ix as u32, iy_bot as u32).0, bg)
            } else {
                bg
            };

            if let Some(cell) = buf.cell_mut((area.x + cx as u16, area.y + cy as u16)) {
                cell.set_char('▀').set_fg(top).set_bg(bot);
            }
        }
    }
}

fn blend(px: [u8; 4], bg: Color) -> Color {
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
