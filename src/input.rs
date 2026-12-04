use crate::config::{Action, Config, KeyChord};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

/// Compiled keybinding lookup table plus Leader-key state.
#[derive(Debug, Clone)]
pub struct InputRouter {
    bindings: Vec<(KeyChord, Action)>,
    leader: Option<KeyChord>,
    pub leader_active: bool,
    pub passthrough: bool,
    enable_super: bool,
    enable_alt: bool,
    azerty_mode: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteResult {
    /// Matched a desktop / WM action directly.
    Action(Action),
    /// Entered leader mode (show indicator in top bar).
    LeaderActivated,
    /// Exited leader mode without triggering an action.
    LeaderCancelled,
    /// User pressed the leader key a second time; forward it to the focused app.
    ForwardLeader(KeyEvent),
    /// Not a WM shortcut; forward to modal or focused app.
    PassThrough,
}

impl InputRouter {
    pub fn from_config(config: &Config) -> Self {
        let mut bindings = Vec::new();
        for (action, specs) in &config.keybinds.bindings {
            for spec in specs {
                if let Ok(chord) = KeyChord::parse(spec) {
                    bindings.push((chord, *action));
                }
            }
        }
        let leader = config
            .general
            .leader_key
            .as_deref()
            .and_then(|s| KeyChord::parse(s).ok());

        Self {
            bindings,
            leader,
            leader_active: false,
            passthrough: false,
            enable_super: config.general.enable_super,
            enable_alt: config.general.enable_alt,
            azerty_mode: config.general.azerty_mode,
        }
    }

    pub fn route(&mut self, event: &KeyEvent) -> RouteResult {
        // Ignore key release/repeat if Kitty flags ever emit them unexpectedly.
        if event.kind == KeyEventKind::Release {
            return RouteResult::PassThrough;
        }

        // In passthrough mode, forward every key to the focused app except TogglePassthrough.
        if self.passthrough {
            for (chord, action) in &self.bindings {
                if *action != Action::TogglePassthrough {
                    continue;
                }
                if !self.enable_super && chord.modifiers.contains(KeyModifiers::SUPER) {
                    continue;
                }
                if !self.enable_alt && chord.modifiers.contains(KeyModifiers::ALT) {
                    continue;
                }
                if chord.matches(event) {
                    return RouteResult::Action(Action::TogglePassthrough);
                }
            }
            return RouteResult::PassThrough;
        }

        if self.leader_active {
            self.leader_active = false;
            if let Some(leader) = &self.leader
                && leader.matches(event)
            {
                return RouteResult::ForwardLeader(*event);
            }
            if let Some(action) = match_leader_key(event) {
                return RouteResult::Action(action);
            }
            return RouteResult::LeaderCancelled;
        }

        if let Some(leader) = &self.leader
            && leader.matches(event)
        {
            self.leader_active = true;
            return RouteResult::LeaderActivated;
        }

        if let Some(action) =
            azerty_workspace_action(event, self.enable_super, self.enable_alt, self.azerty_mode)
        {
            return RouteResult::Action(action);
        }

        for (chord, action) in &self.bindings {
            if !self.enable_super && chord.modifiers.contains(KeyModifiers::SUPER) {
                continue;
            }
            if !self.enable_alt && chord.modifiers.contains(KeyModifiers::ALT) {
                continue;
            }
            if chord.matches(event) {
                return RouteResult::Action(*action);
            }
        }

        RouteResult::PassThrough
    }
}

fn azerty_workspace_action(
    event: &KeyEvent,
    enable_super: bool,
    enable_alt: bool,
    azerty_mode: bool,
) -> Option<Action> {
    let mods = event.modifiers;
    let has_alt = enable_alt && mods.contains(KeyModifiers::ALT);
    let has_super = enable_super && mods.contains(KeyModifiers::SUPER);
    if !has_alt && !has_super {
        return None;
    }

    let KeyCode::Char(c) = event.code else {
        return None;
    };

    // In non-Kitty terminals (e.g. kmscon/TTY) on AZERTY, Alt+Shift+<key> emits Alt+'1'..'9' without SHIFT.
    if azerty_mode
        && ('1'..='9').contains(&c)
        && !mods.contains(KeyModifiers::CONTROL)
        && let Some(ws) = c.to_digit(10)
    {
        return Some(workspace_action(ws as u8, true));
    }

    let has_shift = mods.contains(KeyModifiers::SHIFT);
    let ws = match c {
        '&' => 1,
        'é' | 'É' => 2,
        '"' => 3,
        '\'' => 4,
        '(' => 5,
        '§' => 6,
        '-' if has_shift => 6,
        'è' | 'È' => 7,
        '!' => 8,
        '_' if has_shift => 8,
        'ç' | 'Ç' => 9,
        _ => return None,
    };

    let move_win = mods.contains(KeyModifiers::SHIFT) || mods.contains(KeyModifiers::CONTROL);
    Some(workspace_action(ws, move_win))
}

fn workspace_action(ws: u8, move_window: bool) -> Action {
    match (ws, move_window) {
        (1, false) => Action::SwitchWorkspace1,
        (2, false) => Action::SwitchWorkspace2,
        (3, false) => Action::SwitchWorkspace3,
        (4, false) => Action::SwitchWorkspace4,
        (5, false) => Action::SwitchWorkspace5,
        (6, false) => Action::SwitchWorkspace6,
        (7, false) => Action::SwitchWorkspace7,
        (8, false) => Action::SwitchWorkspace8,
        (9, false) => Action::SwitchWorkspace9,
        (1, true) => Action::MoveToWorkspace1,
        (2, true) => Action::MoveToWorkspace2,
        (3, true) => Action::MoveToWorkspace3,
        (4, true) => Action::MoveToWorkspace4,
        (5, true) => Action::MoveToWorkspace5,
        (6, true) => Action::MoveToWorkspace6,
        (7, true) => Action::MoveToWorkspace7,
        (8, true) => Action::MoveToWorkspace8,
        (9, true) => Action::MoveToWorkspace9,
        _ => Action::SwitchWorkspace1,
    }
}

/// Built-in leader sub-keys (like tmux prefix): `Leader` then `t`/`e`/`c`/`q`/`v`/`f`/etc.
fn match_leader_key(event: &KeyEvent) -> Option<Action> {
    match event.code {
        KeyCode::Char('t') | KeyCode::Char('T') => Some(Action::OpenTerminal),
        KeyCode::Char('e') | KeyCode::Char('E') => Some(Action::OpenFiles),
        KeyCode::Char('c') | KeyCode::Char('C') => Some(Action::OpenSettings),
        KeyCode::Char('b') | KeyCode::Char('B') => Some(Action::OpenBrag),
        KeyCode::Char(' ') | KeyCode::Char('d') | KeyCode::Char('p') => Some(Action::OpenLauncher),
        KeyCode::Char('q') | KeyCode::Char('x') => Some(Action::CloseWindow),
        KeyCode::Char('v') => Some(Action::ToggleFloat),
        KeyCode::Char('f') => Some(Action::ToggleFullscreen),
        KeyCode::Char('h') | KeyCode::Left => Some(Action::FocusLeft),
        KeyCode::Char('j') | KeyCode::Down => Some(Action::FocusDown),
        KeyCode::Char('k') | KeyCode::Up => Some(Action::FocusUp),
        KeyCode::Char('l') | KeyCode::Right => Some(Action::FocusRight),
        KeyCode::Char('1') => Some(Action::SwitchWorkspace1),
        KeyCode::Char('2') => Some(Action::SwitchWorkspace2),
        KeyCode::Char('3') => Some(Action::SwitchWorkspace3),
        KeyCode::Char('4') => Some(Action::SwitchWorkspace4),
        KeyCode::Char('5') => Some(Action::SwitchWorkspace5),
        KeyCode::Char('6') => Some(Action::SwitchWorkspace6),
        KeyCode::Char('7') => Some(Action::SwitchWorkspace7),
        KeyCode::Char('8') => Some(Action::SwitchWorkspace8),
        KeyCode::Char('9') => Some(Action::SwitchWorkspace9),
        KeyCode::Char('Q') => Some(Action::QuitDesktop),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;

    #[test]
    fn leader_sequence_routes_actions() {
        let cfg = Config::default();
        let mut router = InputRouter::from_config(&cfg);

        let leader = KeyEvent::new(KeyCode::Char(' '), KeyModifiers::CONTROL);
        assert_eq!(router.route(&leader), RouteResult::LeaderActivated);
        assert!(router.leader_active);

        let key_t = KeyEvent::new(KeyCode::Char('t'), KeyModifiers::NONE);
        assert_eq!(
            router.route(&key_t),
            RouteResult::Action(Action::OpenTerminal)
        );
        assert!(!router.leader_active);
    }

    #[test]
    fn super_and_alt_both_trigger_open_terminal() {
        let cfg = Config::default();
        let mut router = InputRouter::from_config(&cfg);

        let super_t = KeyEvent::new(KeyCode::Char('t'), KeyModifiers::SUPER);
        assert_eq!(
            router.route(&super_t),
            RouteResult::Action(Action::OpenTerminal)
        );

        let alt_t = KeyEvent::new(KeyCode::Char('t'), KeyModifiers::ALT);
        assert_eq!(
            router.route(&alt_t),
            RouteResult::Action(Action::OpenTerminal)
        );

        let super_3 = KeyEvent::new(KeyCode::Char('3'), KeyModifiers::SUPER);
        assert_eq!(
            router.route(&super_3),
            RouteResult::Action(Action::SwitchWorkspace3)
        );

        let alt_5 = KeyEvent::new(KeyCode::Char('5'), KeyModifiers::ALT);
        assert_eq!(
            router.route(&alt_5),
            RouteResult::Action(Action::SwitchWorkspace5)
        );

        let alt_shift_3 =
            KeyEvent::new(KeyCode::Char('3'), KeyModifiers::ALT | KeyModifiers::SHIFT);
        assert_eq!(
            router.route(&alt_shift_3),
            RouteResult::Action(Action::MoveToWorkspace3)
        );

        let alt_ctrl_2 = KeyEvent::new(
            KeyCode::Char('2'),
            KeyModifiers::ALT | KeyModifiers::CONTROL,
        );
        assert_eq!(
            router.route(&alt_ctrl_2),
            RouteResult::Action(Action::MoveToWorkspace2)
        );

        let f10 = KeyEvent::new(KeyCode::F(10), KeyModifiers::NONE);
        assert_eq!(router.route(&f10), RouteResult::Action(Action::QuitDesktop));

        let azerty_1 = KeyEvent::new(KeyCode::Char('&'), KeyModifiers::ALT);
        assert_eq!(
            router.route(&azerty_1),
            RouteResult::Action(Action::SwitchWorkspace1)
        );

        let azerty_move_7 =
            KeyEvent::new(KeyCode::Char('è'), KeyModifiers::ALT | KeyModifiers::SHIFT);
        assert_eq!(
            router.route(&azerty_move_7),
            RouteResult::Action(Action::MoveToWorkspace7)
        );
    }

    #[test]
    fn passthrough_forwards_wm_keys_except_toggle() {
        let cfg = Config::default();
        let mut router = InputRouter::from_config(&cfg);
        let f12 = KeyEvent::new(KeyCode::F(12), KeyModifiers::NONE);
        let alt_t = KeyEvent::new(KeyCode::Char('t'), KeyModifiers::ALT);
        let alt_1 = KeyEvent::new(KeyCode::Char('1'), KeyModifiers::ALT);
        let f10 = KeyEvent::new(KeyCode::F(10), KeyModifiers::NONE);
        let leader = KeyEvent::new(KeyCode::Char(' '), KeyModifiers::CONTROL);
        let alt_p = KeyEvent::new(KeyCode::Char('p'), KeyModifiers::ALT);

        assert_eq!(
            router.route(&f12),
            RouteResult::Action(Action::TogglePassthrough)
        );

        router.passthrough = true;
        assert_eq!(router.route(&alt_t), RouteResult::PassThrough);
        assert_eq!(router.route(&alt_1), RouteResult::PassThrough);
        assert_eq!(router.route(&f10), RouteResult::PassThrough);
        assert_eq!(router.route(&leader), RouteResult::PassThrough);
        assert!(!router.leader_active);
        assert_eq!(
            router.route(&f12),
            RouteResult::Action(Action::TogglePassthrough)
        );
        assert_eq!(
            router.route(&alt_p),
            RouteResult::Action(Action::TogglePassthrough)
        );
    }
}
