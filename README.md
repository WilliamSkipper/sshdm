# `ssh-dm`

A self-contained **Terminal Desktop Environment** written in Rust. Designed for SSH sessions, TTYs, and local terminal emulators, `ssh-dm` runs entirely inside your terminal—never spawning external GUI windows—and gives you Hyprland-style tiling/floating windows, workspaces, and built-in desktop apps.

![ssh-dm screenshot](assets/screenshot.jpg)

## Features

- **Hybrid Window Manager**: Automatic tiling (`Dwindle`, `Master Left`, `Master Top`, `Columns`, `Rows`, `Grid`), toggleable floating windows (drag titlebars and resize corners with mouse or keyboard), fullscreen mode, and 9 workspaces.
- **Embedded PTY Terminals**: Run shells (`bash`, `zsh`, etc.) and interactive TUI apps (`btop`, `nvim`, `lazygit`) inside individual windows with scrollback, mouse forwarding, and live theme-matched prompts.
- **Nautilus-style File Explorer**: Dual-pane file browser with clickable breadcrumbs, back/forward history, `Ctrl+L` path bar, file operations (`n`ew, `r`ename, `d`elete), text previews, and truecolor half-block (`▀`) photo previews.
- **Built-in Media & System Apps**:
  - **Image Viewer**: Truecolor half-block viewer with zoom (`+`/`-`/wheel) and pan.
  - **Music Player**: `mpv` + `ffmpeg` 48-band live spectrogram, embedded album cover, seekable progress bar, vertical volume slider, and `Prev`/`Play`/`Next`/`Loop`/`Shuffle` controls.
  - **Video Player**: Synced truecolor half-block video playback with the same transport & volume controls.
  - **Brag**: Fastfetch-style system info & OS ASCII art viewer.
- **28 Built-in Themes & Live Settings**: Catppuccin (Mocha/Macchiato/Latte), Tokyo Night, Dracula, Gruvbox, Nord, One Dark, Rose Pine, Kanagawa, Solarized Dark, Monokai Pro, Everforest, Cyberpunk 2077, Synthwave '84, Matrix, Amber CRT, Crimson, Blood Moon, Ruby Noir, and more.
- **SSH & Linux TTY Ready**: Supports `Super` (Kitty keyboard protocol), `Alt`, and `Ctrl+Space` Leader fallback, Belgian/AZERTY mode, and automatic 16-color ANSI + ASCII fallback on `TERM=linux`.

## Installation

### Pre-built binary (Linux & macOS)

Install the latest release into `~/.local/bin` (override with `INSTALL_DIR=/usr/local/bin`):

```bash
curl -fsSL https://raw.githubusercontent.com/WilliamSkipper/sshdm/main/install.sh | sh
```

Or download and extract an archive directly:

```bash
curl -fsSL https://github.com/WilliamSkipper/sshdm/releases/latest/download/ssh-dm-linux-x86_64.tar.gz | tar -xz
./ssh-dm
```

### From source

```bash
git clone https://github.com/WilliamSkipper/sshdm.git
cd sshdm
cargo build --release
```

The compiled binary is at `target/release/ssh-dm` (or install globally with `cargo install --path .`).

### Optional runtime dependencies

- `mpv` & `ffmpeg` / `ffprobe` — required only for Music Player and Video Player playback and spectrogram/cover art extraction.

## Usage

```bash
ssh-dm                  # Launch desktop environment
ssh-dm --config <path>  # Use a custom config.toml
ssh-dm --debug-keys     # Inspect raw key events received by your terminal
ssh-dm --help           # Show CLI options
```

## Default Keybindings

| Shortcut                      | Action                          |
| ----------------------------- | ------------------------------- |
| `Super+T` / `Alt+T`           | Open Terminal                   |
| `Super+E` / `Alt+E`           | Open File Explorer              |
| `Super+C` / `Alt+C` / `F2`    | Open Settings                   |
| `Super+B` / `Alt+B`           | Open Brag (system info)         |
| `Super+A` / `Alt+A` / `Space` | Open App Launcher               |
| `Super+K` / `Alt+K`           | Show all keybindings            |
| `Super+Q` / `Alt+Q`           | Close focused window            |
| `Super+V` / `Alt+V`           | Toggle Floating / Tiled         |
| `Super+F` / `Alt+F`           | Toggle Fullscreen               |
| `Super/Alt + Arrows`          | Focus window in direction       |
| `Super/Alt + Shift + Arrows`  | Move/swap window in direction   |
| `Super/Alt + 1..9`            | Switch workspace `1..9`         |
| `Super/Alt + Shift + 1..9`    | Move window to workspace `1..9` |
| `Ctrl+Space`                  | Leader prefix mode              |
| `F1`                          | Toggle bottom keyhints bar      |
| `F12` / `Super+P` / `Alt+P`   | Toggle Input Passthrough (nested) |
| `F10` / `Super+Shift+Q`       | Quit `ssh-dm`                   |

## Configuration

Configuration is automatically created and saved at:

```text
~/.config/ssh-dm/config.toml
```

(Respects `$XDG_CONFIG_HOME` if set.)

## License

MIT — see [LICENSE](LICENSE).
