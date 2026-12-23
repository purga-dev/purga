//! Which key runs which action in the tree.

use ratatui::crossterm::event::KeyCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Down,
    Up,
    Open,
    Close,
    Check,
    CheckSafe,
    UncheckAll,
    Clean,
    Rescan,
    Help,
    Quit,
}

impl Action {
    pub const ALL: [Self; 11] = [
        Self::Down,
        Self::Up,
        Self::Open,
        Self::Close,
        Self::Check,
        Self::CheckSafe,
        Self::UncheckAll,
        Self::Clean,
        Self::Rescan,
        Self::Help,
        Self::Quit,
    ];

    pub fn describe(self) -> &'static str {
        match self {
            Self::Down => "move down",
            Self::Up => "move up",
            Self::Open => "open the row",
            Self::Close => "close the row",
            Self::Check => "check or uncheck the row",
            Self::CheckSafe => "check every safe target",
            Self::UncheckAll => "uncheck everything",
            Self::Clean => "review the checked items and clean them",
            Self::Rescan => "scan again",
            Self::Help => "show the keys",
            Self::Quit => "quit",
        }
    }

    pub fn for_key(key: KeyCode) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|action| action.defaults().contains(&key))
    }

    /// `Quit` also lists `ctrl-c`, which [`App::handle`](super::app::App::handle) checks before any binding.
    pub fn labels(self) -> Vec<String> {
        let mut labels: Vec<String> = self.defaults().iter().map(|key| label(*key)).collect();
        if self == Self::Quit {
            labels.push("ctrl-c".to_owned());
        }

        labels
    }

    fn defaults(self) -> &'static [KeyCode] {
        match self {
            Self::Down => &[KeyCode::Down, KeyCode::Char('j')],
            Self::Up => &[KeyCode::Up, KeyCode::Char('k')],
            Self::Open => &[KeyCode::Right, KeyCode::Char('l')],
            Self::Close => &[KeyCode::Left, KeyCode::Char('h')],
            Self::Check => &[KeyCode::Char(' ')],
            Self::CheckSafe => &[KeyCode::Char('a')],
            Self::UncheckAll => &[KeyCode::Char('u')],
            Self::Clean => &[KeyCode::Enter, KeyCode::Char('d')],
            Self::Rescan => &[KeyCode::Char('r')],
            Self::Help => &[KeyCode::Char('?')],
            Self::Quit => &[KeyCode::Char('q'), KeyCode::Esc],
        }
    }
}

fn label(key: KeyCode) -> String {
    let name = match key {
        KeyCode::Up => "↑",
        KeyCode::Down => "↓",
        KeyCode::Left => "←",
        KeyCode::Right => "→",
        KeyCode::Char(' ') => "space",
        KeyCode::Char(character) => return character.to_string(),
        KeyCode::Enter => "enter",
        KeyCode::Esc => "esc",
        other => return other.to_string(),
    };

    name.to_owned()
}
