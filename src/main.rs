mod apps;
mod config;
mod input;
mod ui;
mod wm;

use config::{Config, KittyMode};
use crossterm::cursor::SetCursorStyle;
use crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
    supports_keyboard_enhancement,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use std::io::{self, Stdout};
use std::time::Duration;
use ui::desktop::DesktopApp;

struct TerminalGuard {
    kitty_pushed: bool,
    mouse_enabled: bool,
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        restore_terminal(self.kitty_pushed, self.mouse_enabled);
    }
}

fn restore_terminal(kitty_pushed: bool, mouse_enabled: bool) {
    let mut stdout = io::stdout();
    if kitty_pushed {
        let _ = execute!(stdout, PopKeyboardEnhancementFlags);
    }
    if mouse_enabled {
        let _ = execute!(stdout, DisableMouseCapture);
    }
    let _ = execute!(
        stdout,
        SetCursorStyle::DefaultUserShape,
        DisableBracketedPaste,
        LeaveAlternateScreen
    );
    let _ = disable_raw_mode();
    apps::terminal::cleanup_temp_prompt_files();
}

fn print_help() {
    println!(
        "ssh-dm {} — Terminal Desktop Environment\n\n\
         USAGE:\n  ssh-dm [OPTIONS]\n\n\
         OPTIONS:\n  -h, --help           Show this help message\n  -V, --version        Show version\n  --config <PATH>      Use a custom config.toml path\n  --debug-keys         Print raw terminal key events\n\n\
         CONFIG:\n  ~/.config/ssh-dm/config.toml",
        env!("CARGO_PKG_VERSION")
    );
}

fn main() {
    if let Err(err) = run() {
        let msg = err.to_string();
        if !msg.contains("cursor position could not be read") {
            eprintln!("ssh-dm: {err}");
            std::process::exit(1);
        }
    }
}

fn run() -> io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print_help();
        return Ok(());
    }
    if args.iter().any(|a| a == "-V" || a == "--version") {
        println!("ssh-dm {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if std::env::var_os("SSH_DM").is_some() {
        return Ok(());
    }
    let debug_keys = args.iter().any(|a| a == "--debug-keys");
    let custom_config = args
        .windows(2)
        .find(|w| w[0] == "--config")
        .map(|w| std::path::PathBuf::from(&w[1]));
    let config = Config::load_from_path(custom_config.as_deref());

    let enable_kitty = match config.general.kitty_keyboard {
        KittyMode::Always => true,
        KittyMode::Never => false,
        KittyMode::Auto => supports_keyboard_enhancement().unwrap_or(false),
    };
    let enable_mouse = config.general.mouse_enabled;

    let orig_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal(enable_kitty, enable_mouse);
        orig_hook(info);
    }));

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let _ = execute!(stdout, SetCursorStyle::SteadyBar, EnableBracketedPaste);
    let mouse_enabled = enable_mouse && execute!(stdout, EnableMouseCapture).is_ok();

    let mut kitty_pushed = false;
    if enable_kitty
        && execute!(
            stdout,
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        )
        .is_ok()
    {
        kitty_pushed = true;
    }

    let _guard = TerminalGuard {
        kitty_pushed,
        mouse_enabled,
    };

    if debug_keys {
        return run_debug_keys(kitty_pushed);
    }

    let backend = CrosstermBackend::new(stdout);
    let mut terminal: Terminal<CrosstermBackend<Stdout>> = Terminal::new(backend)?;
    terminal.clear()?;

    let mut desktop = DesktopApp::new(config);
    desktop.spawn_initial_terminal();

    loop {
        terminal.draw(|frame| desktop.render(frame))?;
        if desktop.should_quit {
            break;
        }

        // Wait up to 33ms (~30Hz max idle check for PTY output / clock) and drain all queued events.
        match event::poll(Duration::from_millis(33)) {
            Ok(true) => {
                while let Ok(true) = event::poll(Duration::ZERO) {
                    match event::read() {
                        Ok(ev) => {
                            desktop.handle_event(ev);
                            if desktop.should_quit {
                                break;
                            }
                        }
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                        Err(e) => return Err(e),
                    }
                }
            }
            Ok(false) => {}
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }

        let _ = desktop.tick_background();
        if desktop.should_quit {
            break;
        }
    }

    Ok(())
}

fn run_debug_keys(kitty_pushed: bool) -> io::Result<()> {
    use crossterm::event::{Event, KeyCode};
    use std::io::Write;
    let mut stdout = io::stdout();
    write!(
        stdout,
        "\r\nssh-dm --debug-keys (kitty_protocol={kitty_pushed})\r\nPress any key combo to inspect what crossterm receives (press Esc twice or Ctrl+C to quit):\r\n\r\n"
    )?;
    stdout.flush()?;
    let mut esc_count = 0u8;
    loop {
        if let Event::Key(k) = event::read()? {
            let formatted = config::KeyChord::format_key_event(&k).unwrap_or_else(|| "?".into());
            write!(
                stdout,
                "code={:?}  mods={:?}  kind={:?}  chord={}\r\n",
                k.code, k.modifiers, k.kind, formatted
            )?;
            stdout.flush()?;
            if k.code == KeyCode::Esc && k.modifiers.is_empty() {
                esc_count += 1;
                if esc_count >= 2 {
                    break;
                }
            } else {
                esc_count = 0;
            }
            if k.code == KeyCode::Char('c')
                && k.modifiers
                    .contains(crossterm::event::KeyModifiers::CONTROL)
            {
                break;
            }
        }
    }
    Ok(())
}
