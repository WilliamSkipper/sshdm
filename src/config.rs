use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::Color;
use ratatui::widgets::BorderType;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

/// Returns true when running directly on a raw Linux virtual console (`TERM=linux`).
pub fn is_linux_tty() -> bool {
    std::env::var("TERM").is_ok_and(|t| t == "linux")
}

/// Map a 24-bit RGB color to the nearest standard 16-color ANSI palette entry for raw TTYs.
pub fn rgb_to_ansi16(r: u8, g: u8, b: u8) -> Color {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    if max < 48 {
        return Color::Black;
    }
    if max - min < 36 {
        return if max > 185 {
            Color::White
        } else if max > 110 {
            Color::Gray
        } else {
            Color::DarkGray
        };
    }
    let bright = max > 170;
    let hr = r > max / 2 + 20;
    let hg = g > max / 2 + 20;
    let hb = b > max / 2 + 20;
    match (hr, hg, hb, bright) {
        (true, false, false, true) => Color::LightRed,
        (true, false, false, false) => Color::Red,
        (false, true, false, true) => Color::LightGreen,
        (false, true, false, false) => Color::Green,
        (true, true, false, true) => Color::LightYellow,
        (true, true, false, false) => Color::Yellow,
        (false, false, true, true) => Color::LightBlue,
        (false, false, true, false) => Color::Blue,
        (true, false, true, true) => Color::LightMagenta,
        (true, false, true, false) => Color::Magenta,
        (false, true, true, true) => Color::LightCyan,
        (false, true, true, false) => Color::Cyan,
        (true, true, true, true) => Color::White,
        _ => Color::Gray,
    }
}

/// Keyboard enhancement protocol handling mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum KittyMode {
    #[default]
    Auto,
    Always,
    Never,
}

impl KittyMode {
    pub fn all() -> &'static [KittyMode] {
        &[KittyMode::Auto, KittyMode::Always, KittyMode::Never]
    }

    pub fn label(self) -> &'static str {
        match self {
            KittyMode::Auto => "Auto",
            KittyMode::Always => "Always",
            KittyMode::Never => "Never",
        }
    }
}

/// Built-in color themes inspired by btop and modern TUI desktops.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeName {
    #[default]
    CatppuccinMocha,
    CatppuccinMacchiato,
    CatppuccinLatte,
    BtopClassic,
    TokyoNight,
    Dracula,
    Gruvbox,
    Nord,
    OneDark,
    RosePine,
    Kanagawa,
    SolarizedDark,
    MonokaiPro,
    Everforest,
    Cyberpunk,
    Synthwave84,
    Matrix,
    AmberCrt,
    AyuMirage,
    AyuDark,
    Oxocarbon,
    Horizon,
    NightOwl,
    Palenight,
    Cobalt2,
    Crimson,
    BloodMoon,
    RubyNoir,
}

impl ThemeName {
    pub fn all() -> &'static [ThemeName] {
        &[
            ThemeName::CatppuccinMocha,
            ThemeName::CatppuccinMacchiato,
            ThemeName::CatppuccinLatte,
            ThemeName::BtopClassic,
            ThemeName::TokyoNight,
            ThemeName::Dracula,
            ThemeName::Gruvbox,
            ThemeName::Nord,
            ThemeName::OneDark,
            ThemeName::RosePine,
            ThemeName::Kanagawa,
            ThemeName::SolarizedDark,
            ThemeName::MonokaiPro,
            ThemeName::Everforest,
            ThemeName::Cyberpunk,
            ThemeName::Synthwave84,
            ThemeName::Matrix,
            ThemeName::AmberCrt,
            ThemeName::AyuMirage,
            ThemeName::AyuDark,
            ThemeName::Oxocarbon,
            ThemeName::Horizon,
            ThemeName::NightOwl,
            ThemeName::Palenight,
            ThemeName::Cobalt2,
            ThemeName::Crimson,
            ThemeName::BloodMoon,
            ThemeName::RubyNoir,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            ThemeName::CatppuccinMocha => "Catppuccin Mocha",
            ThemeName::CatppuccinMacchiato => "Catppuccin Macchiato",
            ThemeName::CatppuccinLatte => "Catppuccin Latte (Light)",
            ThemeName::BtopClassic => "Btop Classic",
            ThemeName::TokyoNight => "Tokyo Night",
            ThemeName::Dracula => "Dracula",
            ThemeName::Gruvbox => "Gruvbox",
            ThemeName::Nord => "Nord",
            ThemeName::OneDark => "One Dark",
            ThemeName::RosePine => "Rose Pine",
            ThemeName::Kanagawa => "Kanagawa",
            ThemeName::SolarizedDark => "Solarized Dark",
            ThemeName::MonokaiPro => "Monokai Pro",
            ThemeName::Everforest => "Everforest",
            ThemeName::Cyberpunk => "Cyberpunk 2077",
            ThemeName::Synthwave84 => "Synthwave '84",
            ThemeName::Matrix => "Matrix",
            ThemeName::AmberCrt => "Amber CRT",
            ThemeName::AyuMirage => "Ayu Mirage",
            ThemeName::AyuDark => "Ayu Dark",
            ThemeName::Oxocarbon => "Oxocarbon",
            ThemeName::Horizon => "Horizon",
            ThemeName::NightOwl => "Night Owl",
            ThemeName::Palenight => "Palenight",
            ThemeName::Cobalt2 => "Cobalt2",
            ThemeName::Crimson => "Crimson",
            ThemeName::BloodMoon => "Blood Moon",
            ThemeName::RubyNoir => "Ruby Noir",
        }
    }

    pub fn tty_palette(self) -> ThemePalette {
        let p = self.palette();
        let accent = match p.accent {
            Color::Rgb(r, g, b) => rgb_to_ansi16(r, g, b),
            other => other,
        };
        let accent_alt = match p.accent_alt {
            Color::Rgb(r, g, b) => rgb_to_ansi16(r, g, b),
            other => other,
        };
        let border_active = match p.border_active {
            Color::Rgb(r, g, b) => rgb_to_ansi16(r, g, b),
            other => other,
        };
        let is_light = matches!(self, ThemeName::CatppuccinLatte);
        ThemePalette {
            bg: if is_light { Color::White } else { Color::Black },
            surface: if is_light { Color::Gray } else { Color::Black },
            bar_bg: if is_light { Color::Gray } else { Color::Black },
            bar_fg: if is_light { Color::Black } else { Color::White },
            accent,
            accent_alt,
            border_active,
            border_inactive: Color::DarkGray,
            text: if is_light { Color::Black } else { Color::White },
            text_dim: Color::Gray,
            danger: Color::LightRed,
            success: Color::LightGreen,
            warning: Color::LightYellow,
            selection_bg: Color::DarkGray,
            selection_fg: Color::White,
        }
    }

    pub fn palette(self) -> ThemePalette {
        match self {
            ThemeName::CatppuccinMocha => ThemePalette {
                bg: Color::Rgb(30, 30, 46),
                surface: Color::Rgb(42, 43, 64),
                bar_bg: Color::Rgb(17, 17, 27),
                bar_fg: Color::Rgb(205, 214, 244),
                accent: Color::Rgb(203, 166, 247),
                accent_alt: Color::Rgb(137, 180, 250),
                border_active: Color::Rgb(203, 166, 247),
                border_inactive: Color::Rgb(88, 91, 118),
                text: Color::Rgb(205, 214, 244),
                text_dim: Color::Rgb(147, 153, 178),
                danger: Color::Rgb(243, 139, 168),
                success: Color::Rgb(166, 227, 161),
                warning: Color::Rgb(249, 226, 175),
                selection_bg: Color::Rgb(78, 74, 110),
                selection_fg: Color::Rgb(255, 255, 255),
            },
            ThemeName::CatppuccinMacchiato => ThemePalette {
                bg: Color::Rgb(36, 39, 58),
                surface: Color::Rgb(50, 54, 78),
                bar_bg: Color::Rgb(24, 25, 38),
                bar_fg: Color::Rgb(202, 211, 245),
                accent: Color::Rgb(198, 160, 246),
                accent_alt: Color::Rgb(245, 169, 127),
                border_active: Color::Rgb(198, 160, 246),
                border_inactive: Color::Rgb(91, 96, 124),
                text: Color::Rgb(202, 211, 245),
                text_dim: Color::Rgb(147, 154, 183),
                danger: Color::Rgb(237, 135, 150),
                success: Color::Rgb(166, 218, 149),
                warning: Color::Rgb(238, 212, 159),
                selection_bg: Color::Rgb(82, 78, 114),
                selection_fg: Color::Rgb(255, 255, 255),
            },
            ThemeName::CatppuccinLatte => ThemePalette {
                bg: Color::Rgb(239, 241, 245),
                surface: Color::Rgb(220, 224, 232),
                bar_bg: Color::Rgb(204, 208, 218),
                bar_fg: Color::Rgb(54, 58, 79),
                accent: Color::Rgb(136, 57, 239),
                accent_alt: Color::Rgb(30, 102, 245),
                border_active: Color::Rgb(136, 57, 239),
                border_inactive: Color::Rgb(156, 160, 176),
                text: Color::Rgb(54, 58, 79),
                text_dim: Color::Rgb(108, 111, 133),
                danger: Color::Rgb(210, 15, 57),
                success: Color::Rgb(64, 160, 43),
                warning: Color::Rgb(223, 142, 29),
                selection_bg: Color::Rgb(186, 172, 218),
                selection_fg: Color::Rgb(24, 24, 37),
            },
            ThemeName::BtopClassic => ThemePalette {
                bg: Color::Rgb(10, 14, 16),
                surface: Color::Rgb(18, 26, 28),
                bar_bg: Color::Rgb(5, 8, 9),
                bar_fg: Color::Rgb(225, 240, 235),
                accent: Color::Rgb(0, 235, 150),
                accent_alt: Color::Rgb(80, 210, 255),
                border_active: Color::Rgb(0, 235, 150),
                border_inactive: Color::Rgb(46, 72, 68),
                text: Color::Rgb(225, 240, 235),
                text_dim: Color::Rgb(115, 145, 140),
                danger: Color::Rgb(255, 85, 85),
                success: Color::Rgb(0, 235, 150),
                warning: Color::Rgb(245, 205, 80),
                selection_bg: Color::Rgb(20, 76, 58),
                selection_fg: Color::Rgb(255, 255, 255),
            },
            ThemeName::TokyoNight => ThemePalette {
                bg: Color::Rgb(20, 24, 42),
                surface: Color::Rgb(32, 38, 66),
                bar_bg: Color::Rgb(12, 15, 28),
                bar_fg: Color::Rgb(192, 206, 255),
                accent: Color::Rgb(122, 162, 247),
                accent_alt: Color::Rgb(187, 154, 247),
                border_active: Color::Rgb(122, 162, 247),
                border_inactive: Color::Rgb(62, 72, 114),
                text: Color::Rgb(196, 210, 255),
                text_dim: Color::Rgb(118, 130, 176),
                danger: Color::Rgb(247, 118, 142),
                success: Color::Rgb(158, 206, 106),
                warning: Color::Rgb(224, 175, 104),
                selection_bg: Color::Rgb(50, 74, 138),
                selection_fg: Color::Rgb(255, 255, 255),
            },
            ThemeName::Dracula => ThemePalette {
                bg: Color::Rgb(40, 36, 58),
                surface: Color::Rgb(54, 48, 78),
                bar_bg: Color::Rgb(26, 22, 40),
                bar_fg: Color::Rgb(248, 248, 242),
                accent: Color::Rgb(255, 121, 198),
                accent_alt: Color::Rgb(189, 147, 249),
                border_active: Color::Rgb(255, 121, 198),
                border_inactive: Color::Rgb(106, 88, 144),
                text: Color::Rgb(248, 248, 242),
                text_dim: Color::Rgb(158, 148, 196),
                danger: Color::Rgb(255, 85, 85),
                success: Color::Rgb(80, 250, 123),
                warning: Color::Rgb(241, 250, 140),
                selection_bg: Color::Rgb(96, 68, 126),
                selection_fg: Color::Rgb(255, 255, 255),
            },
            ThemeName::Gruvbox => ThemePalette {
                bg: Color::Rgb(40, 32, 26),
                surface: Color::Rgb(58, 46, 36),
                bar_bg: Color::Rgb(26, 20, 16),
                bar_fg: Color::Rgb(235, 219, 178),
                accent: Color::Rgb(250, 189, 47),
                accent_alt: Color::Rgb(254, 128, 25),
                border_active: Color::Rgb(250, 189, 47),
                border_inactive: Color::Rgb(118, 96, 76),
                text: Color::Rgb(235, 219, 178),
                text_dim: Color::Rgb(168, 153, 132),
                danger: Color::Rgb(251, 73, 52),
                success: Color::Rgb(184, 187, 38),
                warning: Color::Rgb(254, 128, 25),
                selection_bg: Color::Rgb(104, 78, 46),
                selection_fg: Color::Rgb(255, 245, 215),
            },
            ThemeName::Nord => ThemePalette {
                bg: Color::Rgb(42, 50, 66),
                surface: Color::Rgb(56, 66, 88),
                bar_bg: Color::Rgb(30, 36, 48),
                bar_fg: Color::Rgb(236, 239, 244),
                accent: Color::Rgb(136, 192, 208),
                accent_alt: Color::Rgb(129, 161, 193),
                border_active: Color::Rgb(136, 192, 208),
                border_inactive: Color::Rgb(76, 92, 118),
                text: Color::Rgb(236, 239, 244),
                text_dim: Color::Rgb(150, 166, 192),
                danger: Color::Rgb(191, 97, 106),
                success: Color::Rgb(163, 190, 140),
                warning: Color::Rgb(235, 203, 139),
                selection_bg: Color::Rgb(68, 88, 118),
                selection_fg: Color::Rgb(255, 255, 255),
            },
            ThemeName::OneDark => ThemePalette {
                bg: Color::Rgb(34, 38, 46),
                surface: Color::Rgb(46, 52, 64),
                bar_bg: Color::Rgb(24, 27, 34),
                bar_fg: Color::Rgb(196, 204, 216),
                accent: Color::Rgb(198, 120, 221),
                accent_alt: Color::Rgb(224, 108, 117),
                border_active: Color::Rgb(198, 120, 221),
                border_inactive: Color::Rgb(76, 82, 99),
                text: Color::Rgb(196, 204, 216),
                text_dim: Color::Rgb(128, 136, 152),
                danger: Color::Rgb(224, 108, 117),
                success: Color::Rgb(152, 195, 121),
                warning: Color::Rgb(229, 192, 123),
                selection_bg: Color::Rgb(76, 62, 98),
                selection_fg: Color::Rgb(255, 255, 255),
            },
            ThemeName::RosePine => ThemePalette {
                bg: Color::Rgb(30, 24, 42),
                surface: Color::Rgb(44, 36, 62),
                bar_bg: Color::Rgb(20, 16, 30),
                bar_fg: Color::Rgb(228, 222, 246),
                accent: Color::Rgb(235, 188, 186),
                accent_alt: Color::Rgb(196, 167, 231),
                border_active: Color::Rgb(235, 188, 186),
                border_inactive: Color::Rgb(96, 80, 120),
                text: Color::Rgb(228, 222, 246),
                text_dim: Color::Rgb(152, 140, 178),
                danger: Color::Rgb(235, 111, 146),
                success: Color::Rgb(156, 207, 216),
                warning: Color::Rgb(246, 193, 119),
                selection_bg: Color::Rgb(88, 66, 108),
                selection_fg: Color::Rgb(255, 248, 248),
            },
            ThemeName::Kanagawa => ThemePalette {
                bg: Color::Rgb(28, 28, 38),
                surface: Color::Rgb(42, 42, 58),
                bar_bg: Color::Rgb(18, 18, 26),
                bar_fg: Color::Rgb(220, 215, 186),
                accent: Color::Rgb(230, 195, 132),
                accent_alt: Color::Rgb(255, 160, 102),
                border_active: Color::Rgb(230, 195, 132),
                border_inactive: Color::Rgb(84, 84, 109),
                text: Color::Rgb(220, 215, 186),
                text_dim: Color::Rgb(142, 140, 124),
                danger: Color::Rgb(215, 75, 78),
                success: Color::Rgb(152, 187, 108),
                warning: Color::Rgb(255, 160, 102),
                selection_bg: Color::Rgb(78, 70, 56),
                selection_fg: Color::Rgb(255, 250, 228),
            },
            ThemeName::SolarizedDark => ThemePalette {
                bg: Color::Rgb(0, 48, 60),
                surface: Color::Rgb(7, 66, 80),
                bar_bg: Color::Rgb(0, 32, 42),
                bar_fg: Color::Rgb(168, 186, 186),
                accent: Color::Rgb(42, 185, 175),
                accent_alt: Color::Rgb(181, 137, 0),
                border_active: Color::Rgb(42, 185, 175),
                border_inactive: Color::Rgb(42, 92, 104),
                text: Color::Rgb(168, 186, 186),
                text_dim: Color::Rgb(105, 134, 142),
                danger: Color::Rgb(220, 50, 47),
                success: Color::Rgb(133, 153, 0),
                warning: Color::Rgb(181, 137, 0),
                selection_bg: Color::Rgb(14, 96, 112),
                selection_fg: Color::Rgb(245, 240, 225),
            },
            ThemeName::MonokaiPro => ThemePalette {
                bg: Color::Rgb(45, 40, 48),
                surface: Color::Rgb(60, 54, 64),
                bar_bg: Color::Rgb(30, 26, 32),
                bar_fg: Color::Rgb(252, 252, 250),
                accent: Color::Rgb(255, 216, 102),
                accent_alt: Color::Rgb(255, 97, 136),
                border_active: Color::Rgb(255, 216, 102),
                border_inactive: Color::Rgb(104, 94, 108),
                text: Color::Rgb(252, 252, 250),
                text_dim: Color::Rgb(152, 146, 154),
                danger: Color::Rgb(255, 97, 136),
                success: Color::Rgb(169, 220, 118),
                warning: Color::Rgb(252, 152, 103),
                selection_bg: Color::Rgb(92, 74, 92),
                selection_fg: Color::Rgb(255, 255, 255),
            },
            ThemeName::Everforest => ThemePalette {
                bg: Color::Rgb(35, 46, 42),
                surface: Color::Rgb(48, 64, 58),
                bar_bg: Color::Rgb(24, 32, 29),
                bar_fg: Color::Rgb(218, 208, 178),
                accent: Color::Rgb(167, 212, 128),
                accent_alt: Color::Rgb(131, 198, 152),
                border_active: Color::Rgb(167, 212, 128),
                border_inactive: Color::Rgb(74, 96, 86),
                text: Color::Rgb(218, 208, 178),
                text_dim: Color::Rgb(138, 156, 144),
                danger: Color::Rgb(230, 126, 128),
                success: Color::Rgb(167, 212, 128),
                warning: Color::Rgb(219, 188, 127),
                selection_bg: Color::Rgb(66, 94, 80),
                selection_fg: Color::Rgb(245, 240, 220),
            },
            ThemeName::Cyberpunk => ThemePalette {
                bg: Color::Rgb(18, 10, 26),
                surface: Color::Rgb(32, 16, 46),
                bar_bg: Color::Rgb(10, 5, 16),
                bar_fg: Color::Rgb(248, 242, 255),
                accent: Color::Rgb(252, 238, 10),
                accent_alt: Color::Rgb(255, 0, 128),
                border_active: Color::Rgb(252, 238, 10),
                border_inactive: Color::Rgb(118, 30, 96),
                text: Color::Rgb(245, 238, 255),
                text_dim: Color::Rgb(172, 118, 192),
                danger: Color::Rgb(255, 42, 109),
                success: Color::Rgb(5, 217, 232),
                warning: Color::Rgb(252, 238, 10),
                selection_bg: Color::Rgb(98, 18, 86),
                selection_fg: Color::Rgb(252, 238, 10),
            },
            ThemeName::Synthwave84 => ThemePalette {
                bg: Color::Rgb(38, 26, 52),
                surface: Color::Rgb(52, 36, 72),
                bar_bg: Color::Rgb(24, 16, 36),
                bar_fg: Color::Rgb(255, 240, 250),
                accent: Color::Rgb(255, 118, 212),
                accent_alt: Color::Rgb(254, 214, 92),
                border_active: Color::Rgb(255, 118, 212),
                border_inactive: Color::Rgb(112, 72, 146),
                text: Color::Rgb(250, 238, 255),
                text_dim: Color::Rgb(168, 134, 198),
                danger: Color::Rgb(254, 68, 80),
                success: Color::Rgb(114, 241, 184),
                warning: Color::Rgb(254, 214, 92),
                selection_bg: Color::Rgb(92, 52, 122),
                selection_fg: Color::Rgb(255, 255, 255),
            },
            ThemeName::Matrix => ThemePalette {
                bg: Color::Rgb(4, 12, 6),
                surface: Color::Rgb(10, 26, 14),
                bar_bg: Color::Rgb(2, 6, 3),
                bar_fg: Color::Rgb(140, 255, 160),
                accent: Color::Rgb(0, 255, 85),
                accent_alt: Color::Rgb(120, 255, 140),
                border_active: Color::Rgb(0, 255, 85),
                border_inactive: Color::Rgb(26, 96, 46),
                text: Color::Rgb(140, 255, 160),
                text_dim: Color::Rgb(52, 152, 76),
                danger: Color::Rgb(255, 70, 70),
                success: Color::Rgb(0, 255, 85),
                warning: Color::Rgb(190, 255, 80),
                selection_bg: Color::Rgb(18, 72, 34),
                selection_fg: Color::Rgb(220, 255, 228),
            },
            ThemeName::AmberCrt => ThemePalette {
                bg: Color::Rgb(18, 11, 4),
                surface: Color::Rgb(32, 20, 7),
                bar_bg: Color::Rgb(10, 6, 2),
                bar_fg: Color::Rgb(255, 196, 78),
                accent: Color::Rgb(255, 176, 0),
                accent_alt: Color::Rgb(255, 126, 20),
                border_active: Color::Rgb(255, 176, 0),
                border_inactive: Color::Rgb(118, 74, 14),
                text: Color::Rgb(255, 196, 78),
                text_dim: Color::Rgb(168, 112, 34),
                danger: Color::Rgb(255, 90, 40),
                success: Color::Rgb(255, 205, 60),
                warning: Color::Rgb(255, 165, 0),
                selection_bg: Color::Rgb(88, 54, 10),
                selection_fg: Color::Rgb(255, 238, 182),
            },
            ThemeName::AyuMirage => ThemePalette {
                bg: Color::Rgb(31, 36, 48),
                surface: Color::Rgb(42, 49, 64),
                bar_bg: Color::Rgb(21, 25, 34),
                bar_fg: Color::Rgb(208, 206, 198),
                accent: Color::Rgb(255, 204, 102),
                accent_alt: Color::Rgb(255, 143, 64),
                border_active: Color::Rgb(255, 204, 102),
                border_inactive: Color::Rgb(80, 90, 112),
                text: Color::Rgb(208, 206, 198),
                text_dim: Color::Rgb(132, 140, 156),
                danger: Color::Rgb(242, 135, 121),
                success: Color::Rgb(186, 230, 126),
                warning: Color::Rgb(255, 204, 102),
                selection_bg: Color::Rgb(78, 72, 54),
                selection_fg: Color::Rgb(255, 248, 228),
            },
            ThemeName::AyuDark => ThemePalette {
                bg: Color::Rgb(11, 14, 20),
                surface: Color::Rgb(20, 24, 34),
                bar_bg: Color::Rgb(6, 8, 12),
                bar_fg: Color::Rgb(196, 194, 186),
                accent: Color::Rgb(255, 180, 84),
                accent_alt: Color::Rgb(255, 119, 51),
                border_active: Color::Rgb(255, 180, 84),
                border_inactive: Color::Rgb(60, 68, 84),
                text: Color::Rgb(196, 194, 186),
                text_dim: Color::Rgb(112, 120, 136),
                danger: Color::Rgb(240, 113, 120),
                success: Color::Rgb(170, 217, 76),
                warning: Color::Rgb(255, 180, 84),
                selection_bg: Color::Rgb(68, 52, 34),
                selection_fg: Color::Rgb(255, 245, 225),
            },
            ThemeName::Oxocarbon => ThemePalette {
                bg: Color::Rgb(22, 22, 24),
                surface: Color::Rgb(38, 38, 42),
                bar_bg: Color::Rgb(14, 14, 16),
                bar_fg: Color::Rgb(242, 244, 248),
                accent: Color::Rgb(255, 126, 182),
                accent_alt: Color::Rgb(190, 149, 255),
                border_active: Color::Rgb(255, 126, 182),
                border_inactive: Color::Rgb(84, 84, 90),
                text: Color::Rgb(242, 244, 248),
                text_dim: Color::Rgb(146, 146, 152),
                danger: Color::Rgb(238, 83, 150),
                success: Color::Rgb(66, 190, 101),
                warning: Color::Rgb(255, 171, 145),
                selection_bg: Color::Rgb(78, 46, 66),
                selection_fg: Color::Rgb(255, 255, 255),
            },
            ThemeName::Horizon => ThemePalette {
                bg: Color::Rgb(28, 30, 38),
                surface: Color::Rgb(42, 44, 56),
                bar_bg: Color::Rgb(20, 21, 28),
                bar_fg: Color::Rgb(218, 220, 224),
                accent: Color::Rgb(233, 86, 120),
                accent_alt: Color::Rgb(250, 179, 142),
                border_active: Color::Rgb(233, 86, 120),
                border_inactive: Color::Rgb(88, 88, 106),
                text: Color::Rgb(218, 220, 224),
                text_dim: Color::Rgb(142, 144, 160),
                danger: Color::Rgb(244, 62, 92),
                success: Color::Rgb(41, 211, 152),
                warning: Color::Rgb(250, 183, 149),
                selection_bg: Color::Rgb(84, 48, 64),
                selection_fg: Color::Rgb(255, 255, 255),
            },
            ThemeName::NightOwl => ThemePalette {
                bg: Color::Rgb(2, 24, 43),
                surface: Color::Rgb(12, 44, 70),
                bar_bg: Color::Rgb(1, 15, 28),
                bar_fg: Color::Rgb(214, 222, 235),
                accent: Color::Rgb(199, 146, 234),
                accent_alt: Color::Rgb(255, 203, 139),
                border_active: Color::Rgb(199, 146, 234),
                border_inactive: Color::Rgb(40, 76, 112),
                text: Color::Rgb(214, 222, 235),
                text_dim: Color::Rgb(118, 140, 156),
                danger: Color::Rgb(239, 83, 80),
                success: Color::Rgb(173, 219, 103),
                warning: Color::Rgb(255, 203, 139),
                selection_bg: Color::Rgb(54, 48, 92),
                selection_fg: Color::Rgb(255, 255, 255),
            },
            ThemeName::Palenight => ThemePalette {
                bg: Color::Rgb(41, 45, 62),
                surface: Color::Rgb(56, 62, 84),
                bar_bg: Color::Rgb(28, 31, 44),
                bar_fg: Color::Rgb(198, 206, 222),
                accent: Color::Rgb(199, 146, 234),
                accent_alt: Color::Rgb(255, 203, 107),
                border_active: Color::Rgb(199, 146, 234),
                border_inactive: Color::Rgb(86, 94, 126),
                text: Color::Rgb(198, 206, 222),
                text_dim: Color::Rgb(128, 138, 166),
                danger: Color::Rgb(240, 113, 120),
                success: Color::Rgb(195, 232, 141),
                warning: Color::Rgb(255, 203, 107),
                selection_bg: Color::Rgb(82, 68, 116),
                selection_fg: Color::Rgb(255, 255, 255),
            },
            ThemeName::Cobalt2 => ThemePalette {
                bg: Color::Rgb(18, 38, 66),
                surface: Color::Rgb(26, 56, 96),
                bar_bg: Color::Rgb(12, 26, 46),
                bar_fg: Color::Rgb(255, 255, 255),
                accent: Color::Rgb(255, 198, 0),
                accent_alt: Color::Rgb(255, 157, 0),
                border_active: Color::Rgb(255, 198, 0),
                border_inactive: Color::Rgb(54, 92, 140),
                text: Color::Rgb(240, 246, 255),
                text_dim: Color::Rgb(142, 178, 218),
                danger: Color::Rgb(255, 98, 140),
                success: Color::Rgb(58, 217, 0),
                warning: Color::Rgb(255, 198, 0),
                selection_bg: Color::Rgb(42, 86, 142),
                selection_fg: Color::Rgb(255, 255, 255),
            },
            ThemeName::Crimson => ThemePalette {
                bg: Color::Rgb(28, 10, 14),
                surface: Color::Rgb(46, 16, 24),
                bar_bg: Color::Rgb(16, 5, 8),
                bar_fg: Color::Rgb(252, 228, 232),
                accent: Color::Rgb(235, 52, 76),
                accent_alt: Color::Rgb(255, 118, 134),
                border_active: Color::Rgb(235, 52, 76),
                border_inactive: Color::Rgb(112, 36, 48),
                text: Color::Rgb(248, 222, 228),
                text_dim: Color::Rgb(172, 112, 124),
                danger: Color::Rgb(255, 70, 90),
                success: Color::Rgb(140, 220, 145),
                warning: Color::Rgb(255, 190, 95),
                selection_bg: Color::Rgb(96, 24, 38),
                selection_fg: Color::Rgb(255, 245, 248),
            },
            ThemeName::BloodMoon => ThemePalette {
                bg: Color::Rgb(18, 5, 7),
                surface: Color::Rgb(34, 10, 13),
                bar_bg: Color::Rgb(10, 2, 4),
                bar_fg: Color::Rgb(255, 218, 218),
                accent: Color::Rgb(255, 48, 48),
                accent_alt: Color::Rgb(255, 122, 72),
                border_active: Color::Rgb(255, 48, 48),
                border_inactive: Color::Rgb(102, 24, 24),
                text: Color::Rgb(255, 214, 214),
                text_dim: Color::Rgb(172, 94, 94),
                danger: Color::Rgb(255, 48, 48),
                success: Color::Rgb(255, 175, 95),
                warning: Color::Rgb(255, 145, 65),
                selection_bg: Color::Rgb(92, 16, 18),
                selection_fg: Color::Rgb(255, 240, 240),
            },
            ThemeName::RubyNoir => ThemePalette {
                bg: Color::Rgb(26, 18, 24),
                surface: Color::Rgb(42, 28, 36),
                bar_bg: Color::Rgb(16, 11, 14),
                bar_fg: Color::Rgb(245, 232, 236),
                accent: Color::Rgb(224, 36, 94),
                accent_alt: Color::Rgb(245, 152, 168),
                border_active: Color::Rgb(224, 36, 94),
                border_inactive: Color::Rgb(102, 64, 78),
                text: Color::Rgb(242, 228, 234),
                text_dim: Color::Rgb(158, 124, 136),
                danger: Color::Rgb(255, 68, 102),
                success: Color::Rgb(155, 215, 155),
                warning: Color::Rgb(250, 195, 120),
                selection_bg: Color::Rgb(92, 30, 52),
                selection_fg: Color::Rgb(255, 245, 248),
            },
        }
    }
}

/// Resolved color palette for rendering the desktop and built-in apps.
#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub bg: Color,
    pub surface: Color,
    pub bar_bg: Color,
    pub bar_fg: Color,
    pub accent: Color,
    pub accent_alt: Color,
    pub border_active: Color,
    pub border_inactive: Color,
    pub text: Color,
    pub text_dim: Color,
    pub danger: Color,
    pub success: Color,
    pub warning: Color,
    pub selection_bg: Color,
    pub selection_fg: Color,
}

/// Window border style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum BorderStyle {
    #[default]
    Rounded,
    Plain,
    Thick,
}

impl BorderStyle {
    pub fn all() -> &'static [BorderStyle] {
        &[BorderStyle::Rounded, BorderStyle::Plain, BorderStyle::Thick]
    }

    pub fn label(self) -> &'static str {
        match self {
            BorderStyle::Rounded => "Rounded",
            BorderStyle::Plain => "Plain",
            BorderStyle::Thick => "Thick",
        }
    }

    pub fn to_ratatui(self) -> BorderType {
        match self {
            BorderStyle::Rounded => BorderType::Rounded,
            BorderStyle::Plain => BorderType::Plain,
            BorderStyle::Thick => BorderType::Thick,
        }
    }
}

/// General desktop & terminal behavior settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    pub shell: String,
    pub editor: String,
    pub scrollback_lines: usize,
    pub close_terminal_on_exit: bool,
    pub mouse_enabled: bool,
    pub kitty_keyboard: KittyMode,
    pub leader_key: Option<String>,
    pub themed_prompt: bool,
    pub enable_super: bool,
    pub enable_alt: bool,
    pub azerty_mode: bool,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/bash".to_string());
        let editor = std::env::var("EDITOR").unwrap_or_else(|_| "nano".to_string());
        Self {
            shell,
            editor,
            scrollback_lines: 2000,
            close_terminal_on_exit: true,
            mouse_enabled: true,
            kitty_keyboard: KittyMode::Auto,
            leader_key: Some("Ctrl+Space".to_string()),
            themed_prompt: true,
            enable_super: true,
            enable_alt: true,
            azerty_mode: false,
        }
    }
}

/// Tiling window layout algorithm (Hyprland-style).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum TilingLayout {
    #[default]
    Dwindle,
    MasterLeft,
    MasterTop,
    Columns,
    Rows,
    Grid,
}

impl TilingLayout {
    pub fn all() -> &'static [TilingLayout] {
        &[
            TilingLayout::Dwindle,
            TilingLayout::MasterLeft,
            TilingLayout::MasterTop,
            TilingLayout::Columns,
            TilingLayout::Rows,
            TilingLayout::Grid,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            TilingLayout::Dwindle => "Dwindle (Fibonacci)",
            TilingLayout::MasterLeft => "Master (Left)",
            TilingLayout::MasterTop => "Master (Top)",
            TilingLayout::Columns => "Columns",
            TilingLayout::Rows => "Rows",
            TilingLayout::Grid => "Grid",
        }
    }
}

/// Visual appearance settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceConfig {
    pub theme: ThemeName,
    pub border_style: BorderStyle,
    pub tiling_layout: TilingLayout,
    pub gaps_horizontal: u16,
    pub gaps_vertical: u16,
    pub show_keyhints: bool,
    pub show_sys_stats: bool,
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            theme: ThemeName::CatppuccinMocha,
            border_style: BorderStyle::Rounded,
            tiling_layout: TilingLayout::Dwindle,
            gaps_horizontal: 1,
            gaps_vertical: 0,
            show_keyhints: true,
            show_sys_stats: true,
        }
    }
}

/// Window manager & desktop actions that can be bound to key chords.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    OpenTerminal,
    OpenFiles,
    OpenSettings,
    OpenBrag,
    OpenLauncher,
    ShowKeybinds,
    CloseWindow,
    ToggleFloat,
    ToggleFullscreen,
    ToggleKeyhints,
    TogglePassthrough,
    FocusLeft,
    FocusDown,
    FocusUp,
    FocusRight,
    MoveLeft,
    MoveDown,
    MoveUp,
    MoveRight,
    SwitchWorkspace1,
    SwitchWorkspace2,
    SwitchWorkspace3,
    SwitchWorkspace4,
    SwitchWorkspace5,
    SwitchWorkspace6,
    SwitchWorkspace7,
    SwitchWorkspace8,
    SwitchWorkspace9,
    MoveToWorkspace1,
    MoveToWorkspace2,
    MoveToWorkspace3,
    MoveToWorkspace4,
    MoveToWorkspace5,
    MoveToWorkspace6,
    MoveToWorkspace7,
    MoveToWorkspace8,
    MoveToWorkspace9,
    QuitDesktop,
}

impl Action {
    pub fn workspace_switch_number(self) -> Option<u8> {
        match self {
            Action::SwitchWorkspace1 => Some(1),
            Action::SwitchWorkspace2 => Some(2),
            Action::SwitchWorkspace3 => Some(3),
            Action::SwitchWorkspace4 => Some(4),
            Action::SwitchWorkspace5 => Some(5),
            Action::SwitchWorkspace6 => Some(6),
            Action::SwitchWorkspace7 => Some(7),
            Action::SwitchWorkspace8 => Some(8),
            Action::SwitchWorkspace9 => Some(9),
            _ => None,
        }
    }

    pub fn workspace_move_number(self) -> Option<u8> {
        match self {
            Action::MoveToWorkspace1 => Some(1),
            Action::MoveToWorkspace2 => Some(2),
            Action::MoveToWorkspace3 => Some(3),
            Action::MoveToWorkspace4 => Some(4),
            Action::MoveToWorkspace5 => Some(5),
            Action::MoveToWorkspace6 => Some(6),
            Action::MoveToWorkspace7 => Some(7),
            Action::MoveToWorkspace8 => Some(8),
            Action::MoveToWorkspace9 => Some(9),
            _ => None,
        }
    }
}

/// Keybinding map from Action -> list of human-readable chord strings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct KeybindConfig {
    pub bindings: BTreeMap<Action, Vec<String>>,
}

impl Default for KeybindConfig {
    fn default() -> Self {
        use Action::*;
        let mut bindings = BTreeMap::new();
        let defaults: &[(Action, &[&str])] = &[
            (OpenTerminal, &["Super+t", "Alt+t"]),
            (OpenFiles, &["Super+e", "Alt+e"]),
            (OpenSettings, &["Super+c", "Alt+c", "F2"]),
            (OpenBrag, &["Super+b", "Alt+b"]),
            (
                OpenLauncher,
                &[
                    "Super+a",
                    "Alt+a",
                    "Super+Space",
                    "Alt+Space",
                    "Super+d",
                    "Alt+d",
                ],
            ),
            (ShowKeybinds, &["Super+k", "Alt+k"]),
            (CloseWindow, &["Super+q", "Alt+q"]),
            (ToggleFloat, &["Super+v", "Alt+v"]),
            (ToggleFullscreen, &["Super+f", "Alt+f"]),
            (ToggleKeyhints, &["F1"]),
            (TogglePassthrough, &["F12", "Super+p", "Alt+p"]),
            (FocusLeft, &["Super+h", "Alt+h", "Super+Left", "Alt+Left"]),
            (FocusDown, &["Super+j", "Alt+j", "Super+Down", "Alt+Down"]),
            (FocusUp, &["Super+Up", "Alt+Up"]),
            (
                FocusRight,
                &["Super+l", "Alt+l", "Super+Right", "Alt+Right"],
            ),
            (
                MoveLeft,
                &[
                    "Super+Shift+h",
                    "Alt+Shift+h",
                    "Super+Shift+Left",
                    "Alt+Shift+Left",
                ],
            ),
            (
                MoveDown,
                &[
                    "Super+Shift+j",
                    "Alt+Shift+j",
                    "Super+Shift+Down",
                    "Alt+Shift+Down",
                ],
            ),
            (
                MoveUp,
                &[
                    "Super+Shift+k",
                    "Alt+Shift+k",
                    "Super+Shift+Up",
                    "Alt+Shift+Up",
                ],
            ),
            (
                MoveRight,
                &[
                    "Super+Shift+l",
                    "Alt+Shift+l",
                    "Super+Shift+Right",
                    "Alt+Shift+Right",
                ],
            ),
            (SwitchWorkspace1, &["Super+1", "Alt+1"]),
            (SwitchWorkspace2, &["Super+2", "Alt+2"]),
            (SwitchWorkspace3, &["Super+3", "Alt+3"]),
            (SwitchWorkspace4, &["Super+4", "Alt+4"]),
            (SwitchWorkspace5, &["Super+5", "Alt+5"]),
            (SwitchWorkspace6, &["Super+6", "Alt+6"]),
            (SwitchWorkspace7, &["Super+7", "Alt+7"]),
            (SwitchWorkspace8, &["Super+8", "Alt+8"]),
            (SwitchWorkspace9, &["Super+9", "Alt+9"]),
            (
                MoveToWorkspace1,
                &["Super+Shift+1", "Alt+Shift+1", "Super+Ctrl+1", "Alt+Ctrl+1"],
            ),
            (
                MoveToWorkspace2,
                &["Super+Shift+2", "Alt+Shift+2", "Super+Ctrl+2", "Alt+Ctrl+2"],
            ),
            (
                MoveToWorkspace3,
                &["Super+Shift+3", "Alt+Shift+3", "Super+Ctrl+3", "Alt+Ctrl+3"],
            ),
            (
                MoveToWorkspace4,
                &["Super+Shift+4", "Alt+Shift+4", "Super+Ctrl+4", "Alt+Ctrl+4"],
            ),
            (
                MoveToWorkspace5,
                &["Super+Shift+5", "Alt+Shift+5", "Super+Ctrl+5", "Alt+Ctrl+5"],
            ),
            (
                MoveToWorkspace6,
                &["Super+Shift+6", "Alt+Shift+6", "Super+Ctrl+6", "Alt+Ctrl+6"],
            ),
            (
                MoveToWorkspace7,
                &["Super+Shift+7", "Alt+Shift+7", "Super+Ctrl+7", "Alt+Ctrl+7"],
            ),
            (
                MoveToWorkspace8,
                &["Super+Shift+8", "Alt+Shift+8", "Super+Ctrl+8", "Alt+Ctrl+8"],
            ),
            (
                MoveToWorkspace9,
                &["Super+Shift+9", "Alt+Shift+9", "Super+Ctrl+9", "Alt+Ctrl+9"],
            ),
            (
                QuitDesktop,
                &["F10", "Super+Shift+q", "Super+Shift+e", "Alt+Shift+q"],
            ),
        ];

        for (action, keys) in defaults {
            bindings.insert(*action, keys.iter().map(|s| (*s).to_string()).collect());
        }
        Self { bindings }
    }
}

/// Top-level ssh-dm configuration.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Config {
    pub general: GeneralConfig,
    pub appearance: AppearanceConfig,
    pub keybinds: KeybindConfig,
}

impl Config {
    pub fn config_path() -> Option<PathBuf> {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| dirs::home_dir().map(|h| h.join(".config")))
            .map(|d| d.join("ssh-dm").join("config.toml"))
    }

    pub fn load_from_path(override_path: Option<&std::path::Path>) -> Self {
        let path = match override_path {
            Some(p) => p.to_path_buf(),
            None => match Self::config_path() {
                Some(p) => p,
                None => return Self::default(),
            },
        };
        let Ok(contents) = fs::read_to_string(&path) else {
            let def = Self::default();
            if override_path.is_none() {
                let _ = def.save();
            }
            return def;
        };
        let mut cfg: Config = toml::from_str(&contents).unwrap_or_default();
        let defaults = KeybindConfig::default();

        // Migrate older saved configs that predate ShowKeybinds (Alt+K / Super+K).
        if !cfg.keybinds.bindings.contains_key(&Action::ShowKeybinds) {
            if let Some(up) = cfg.keybinds.bindings.get_mut(&Action::FocusUp) {
                up.retain(|k| {
                    !k.eq_ignore_ascii_case("Super+k") && !k.eq_ignore_ascii_case("Alt+k")
                });
                if up.is_empty() {
                    *up = vec!["Super+Up".to_string(), "Alt+Up".to_string()];
                }
            }
            if let Some(def) = defaults.bindings.get(&Action::ShowKeybinds) {
                cfg.keybinds
                    .bindings
                    .insert(Action::ShowKeybinds, def.clone());
            }
        }

        // Ensure any newly added actions get their default bindings.
        for (action, keys) in defaults.bindings {
            cfg.keybinds.bindings.entry(action).or_insert(keys);
        }
        cfg
    }

    pub fn save(&self) -> Result<PathBuf, String> {
        let path = Self::config_path()
            .ok_or_else(|| "Could not determine config directory".to_string())?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Failed to create config dir: {e}"))?;
        }
        let encoded =
            toml::to_string_pretty(self).map_err(|e| format!("Failed to serialize config: {e}"))?;
        fs::write(&path, encoded).map_err(|e| format!("Failed to write config file: {e}"))?;
        Ok(path)
    }

    pub fn theme_palette(&self) -> ThemePalette {
        if is_linux_tty() {
            self.appearance.theme.tty_palette()
        } else {
            self.appearance.theme.palette()
        }
    }
}

/// Parsed key chord used for fast matching against crossterm `KeyEvent`s.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyChord {
    pub code: KeyCode,
    pub modifiers: KeyModifiers,
}

impl KeyChord {
    pub fn parse(spec: &str) -> Result<Self, String> {
        let mut modifiers = KeyModifiers::empty();
        let parts: Vec<&str> = spec
            .split('+')
            .map(|p| p.trim())
            .filter(|p| !p.is_empty())
            .collect();
        if parts.is_empty() {
            return Err("Empty key chord".to_string());
        }

        for &mod_part in &parts[..parts.len() - 1] {
            match mod_part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => modifiers |= KeyModifiers::CONTROL,
                "alt" | "meta" | "opt" => modifiers |= KeyModifiers::ALT,
                "shift" => modifiers |= KeyModifiers::SHIFT,
                "super" | "win" | "cmd" => modifiers |= KeyModifiers::SUPER,
                other => return Err(format!("Unknown modifier '{other}'")),
            }
        }

        let key_part = parts[parts.len() - 1];
        let code = match key_part.to_ascii_lowercase().as_str() {
            "space" => KeyCode::Char(' '),
            "enter" | "return" => KeyCode::Enter,
            "esc" | "escape" => KeyCode::Esc,
            "tab" => KeyCode::Tab,
            "backspace" => KeyCode::Backspace,
            "left" => KeyCode::Left,
            "right" => KeyCode::Right,
            "up" => KeyCode::Up,
            "down" => KeyCode::Down,
            "home" => KeyCode::Home,
            "end" => KeyCode::End,
            "pageup" | "pgup" => KeyCode::PageUp,
            "pagedown" | "pgdn" => KeyCode::PageDown,
            "insert" => KeyCode::Insert,
            "delete" | "del" => KeyCode::Delete,
            f if f.starts_with('f') && f.len() > 1 => {
                let n: u8 = f[1..]
                    .parse()
                    .map_err(|_| format!("Invalid function key '{key_part}'"))?;
                KeyCode::F(n)
            }
            _ => {
                let mut chars = key_part.chars();
                let ch = chars.next().ok_or_else(|| "Empty key name".to_string())?;
                if chars.next().is_some() {
                    return Err(format!("Unknown key '{key_part}'"));
                }
                KeyCode::Char(ch.to_ascii_lowercase())
            }
        };

        Ok(Self { code, modifiers })
    }

    pub fn matches(&self, event: &KeyEvent) -> bool {
        // Normalize shifted alpha characters so `Alt+Shift+q` matches both `'Q'` and `'q'`.
        let mut ev_mods = event.modifiers;
        let ev_code = match event.code {
            KeyCode::Char(c) if c.is_ascii_uppercase() => {
                ev_mods |= KeyModifiers::SHIFT;
                KeyCode::Char(c.to_ascii_lowercase())
            }
            KeyCode::Char(c) => KeyCode::Char(c.to_ascii_lowercase()),
            KeyCode::BackTab => {
                ev_mods |= KeyModifiers::SHIFT;
                KeyCode::Tab
            }
            other => other,
        };

        // Ignore keypad/caps modifiers when comparing shortcuts.
        let mask =
            KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT | KeyModifiers::SUPER;
        (ev_mods & mask) == (self.modifiers & mask) && ev_code == self.code
    }

    /// Format a `KeyEvent` into a canonical human-readable chord string.
    pub fn format_key_event(event: &KeyEvent) -> Option<String> {
        let mut parts: Vec<String> = Vec::new();
        let mut mods = event.modifiers;
        if let KeyCode::Char(c) = event.code
            && c.is_ascii_uppercase()
        {
            mods |= KeyModifiers::SHIFT;
        }
        if mods.contains(KeyModifiers::SUPER) {
            parts.push("Super".into());
        }
        if mods.contains(KeyModifiers::CONTROL) {
            parts.push("Ctrl".into());
        }
        if mods.contains(KeyModifiers::ALT) {
            parts.push("Alt".into());
        }
        if mods.contains(KeyModifiers::SHIFT) {
            parts.push("Shift".into());
        }

        let key_name = match event.code {
            KeyCode::Char(' ') => "Space".into(),
            KeyCode::Char(c) => c.to_ascii_lowercase().to_string(),
            KeyCode::Enter => "Enter".into(),
            KeyCode::Esc => "Esc".into(),
            KeyCode::Tab => "Tab".into(),
            KeyCode::BackTab => {
                if !mods.contains(KeyModifiers::SHIFT) {
                    parts.push("Shift".into());
                }
                "Tab".into()
            }
            KeyCode::Backspace => "Backspace".into(),
            KeyCode::Left => "Left".into(),
            KeyCode::Right => "Right".into(),
            KeyCode::Up => "Up".into(),
            KeyCode::Down => "Down".into(),
            KeyCode::Home => "Home".into(),
            KeyCode::End => "End".into(),
            KeyCode::PageUp => "PageUp".into(),
            KeyCode::PageDown => "PageDown".into(),
            KeyCode::Insert => "Insert".into(),
            KeyCode::Delete => "Delete".into(),
            KeyCode::F(n) => format!("F{n}"),
            _ => return None,
        };

        parts.push(key_name);
        Some(parts.join("+"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toml_roundtrip_preserves_defaults() {
        let cfg = Config::default();
        let encoded = toml::to_string_pretty(&cfg).expect("serialize");
        let decoded: Config = toml::from_str(&encoded).expect("deserialize");
        assert_eq!(decoded.appearance.theme, cfg.appearance.theme);
        assert_eq!(decoded.general.scrollback_lines, 2000);
        assert_eq!(
            decoded.keybinds.bindings.get(&Action::OpenTerminal),
            cfg.keybinds.bindings.get(&Action::OpenTerminal)
        );
    }

    #[test]
    fn key_chord_parsing_and_matching() {
        let super_t = KeyChord::parse("Super+t").expect("parse Super+t");
        let ev = KeyEvent::new(KeyCode::Char('t'), KeyModifiers::SUPER);
        assert!(super_t.matches(&ev));

        let alt_shift_q = KeyChord::parse("Alt+Shift+q").expect("parse Alt+Shift+q");
        let ev_upper = KeyEvent::new(KeyCode::Char('Q'), KeyModifiers::ALT);
        assert!(alt_shift_q.matches(&ev_upper));

        let ctrl_space = KeyChord::parse("Ctrl+Space").expect("parse Ctrl+Space");
        let ev_space = KeyEvent::new(KeyCode::Char(' '), KeyModifiers::CONTROL);
        assert!(ctrl_space.matches(&ev_space));

        assert!(KeyChord::parse("BadMod+x").is_err());
    }
}
