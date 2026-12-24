//! Which key runs which action in the tree, and the `keys.yaml` that
//! rebinds them.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::Path;

use ratatui::crossterm::event::KeyCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Down,
    Up,
    First,
    Last,
    PageUp,
    PageDown,
    Open,
    Close,
    CollapseAll,
    ExpandAll,
    Check,
    CheckSafe,
    CheckAll,
    UncheckAll,
    Sort,
    Reverse,
    Clean,
    Rescan,
    Help,
    Quit,
}

impl Action {
    pub const ALL: [Self; 20] = [
        Self::Down,
        Self::Up,
        Self::First,
        Self::Last,
        Self::PageUp,
        Self::PageDown,
        Self::Open,
        Self::Close,
        Self::CollapseAll,
        Self::ExpandAll,
        Self::Check,
        Self::CheckSafe,
        Self::CheckAll,
        Self::UncheckAll,
        Self::Sort,
        Self::Reverse,
        Self::Clean,
        Self::Rescan,
        Self::Help,
        Self::Quit,
    ];

    /// The name `keys.yaml` gives the action.
    pub fn name(self) -> &'static str {
        match self {
            Self::Down => "down",
            Self::Up => "up",
            Self::First => "first",
            Self::Last => "last",
            Self::PageUp => "page_up",
            Self::PageDown => "page_down",
            Self::Open => "open",
            Self::Close => "close",
            Self::CollapseAll => "collapse_all",
            Self::ExpandAll => "expand_all",
            Self::Check => "check",
            Self::CheckSafe => "check_safe",
            Self::CheckAll => "check_all",
            Self::UncheckAll => "uncheck_all",
            Self::Sort => "sort",
            Self::Reverse => "reverse",
            Self::Clean => "clean",
            Self::Rescan => "rescan",
            Self::Help => "help",
            Self::Quit => "quit",
        }
    }

    pub fn describe(self) -> &'static str {
        match self {
            Self::Down => "move down",
            Self::Up => "move up",
            Self::First => "first row",
            Self::Last => "last row",
            Self::PageUp => "one page up",
            Self::PageDown => "one page down",
            Self::Open => "open the row",
            Self::Close => "close the row",
            Self::CollapseAll => "collapse every row",
            Self::ExpandAll => "expand every row",
            Self::Check => "check or uncheck the row",
            Self::CheckSafe => "check every safe target",
            Self::CheckAll => "check all but unconfirmed protected targets, asks first",
            Self::UncheckAll => "uncheck everything",
            Self::Sort => "sort by size, by risk or by name",
            Self::Reverse => "reverse the order",
            Self::Clean => "review the checked items and clean them",
            Self::Rescan => "scan again",
            Self::Help => "show the keys",
            Self::Quit => "quit",
        }
    }

    fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.name() == name)
    }

    fn defaults(self) -> &'static [KeyCode] {
        match self {
            Self::Down => &[KeyCode::Down, KeyCode::Char('j')],
            Self::Up => &[KeyCode::Up, KeyCode::Char('k')],
            Self::First => &[KeyCode::Home, KeyCode::Char('g')],
            Self::Last => &[KeyCode::End, KeyCode::Char('G')],
            Self::PageUp => &[KeyCode::PageUp],
            Self::PageDown => &[KeyCode::PageDown],
            Self::Open => &[KeyCode::Right, KeyCode::Char('l')],
            Self::Close => &[KeyCode::Left, KeyCode::Char('h')],
            Self::CollapseAll => &[KeyCode::Char('z')],
            Self::ExpandAll => &[KeyCode::Char('Z')],
            Self::Check => &[KeyCode::Char(' ')],
            Self::CheckSafe => &[KeyCode::Char('a')],
            Self::CheckAll => &[KeyCode::Char('A')],
            Self::UncheckAll => &[KeyCode::Char('u')],
            Self::Sort => &[KeyCode::Char('s')],
            Self::Reverse => &[KeyCode::Char('S')],
            Self::Clean => &[KeyCode::Enter, KeyCode::Char('d')],
            Self::Rescan => &[KeyCode::Char('r')],
            Self::Help => &[KeyCode::Char('?')],
            Self::Quit => &[KeyCode::Char('q'), KeyCode::Esc],
        }
    }
}

/// The key names `keys.yaml` accepts besides a single character.
const NAMED_KEYS: [(&str, KeyCode); 14] = [
    ("space", KeyCode::Char(' ')),
    ("enter", KeyCode::Enter),
    ("esc", KeyCode::Esc),
    ("tab", KeyCode::Tab),
    ("backspace", KeyCode::Backspace),
    ("delete", KeyCode::Delete),
    ("up", KeyCode::Up),
    ("down", KeyCode::Down),
    ("left", KeyCode::Left),
    ("right", KeyCode::Right),
    ("home", KeyCode::Home),
    ("end", KeyCode::End),
    ("pageup", KeyCode::PageUp),
    ("pagedown", KeyCode::PageDown),
];

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum KeysError {
    #[error("{0}")]
    Read(String),
    #[error("\"{0}\" is not an action")]
    UnknownAction(String),
    #[error("\"{0}\" is not a key")]
    UnknownKey(String),
    #[error("\"{0}\" has no key")]
    NoKey(&'static str),
    #[error("\"{key}\" is bound to both \"{first}\" and \"{second}\"")]
    Twice {
        key: String,
        first: &'static str,
        second: &'static str,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub struct Keymap {
    bindings: Vec<(KeyCode, Action)>,
}

impl Default for Keymap {
    fn default() -> Self {
        let bindings = Action::ALL
            .into_iter()
            .flat_map(|action| action.defaults().iter().map(move |key| (*key, action)))
            .collect();

        Self { bindings }
    }
}

impl Keymap {
    /// The defaults when `path` does not exist.
    pub fn load(path: &Path) -> Result<Self, KeysError> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(KeysError::Read(error.to_string())),
        }
    }

    /// An action the text names gets exactly its keys; every other action
    /// keeps the defaults the text did not take.
    pub fn parse(text: &str) -> Result<Self, KeysError> {
        let file: Option<BTreeMap<String, Vec<String>>> =
            serde_saphyr::from_str(text).map_err(|error| KeysError::Read(error.to_string()))?;

        let mut bindings: Vec<(KeyCode, Action)> = Vec::new();
        let mut rebound: Vec<Action> = Vec::new();
        for (name, keys) in file.unwrap_or_default() {
            let action =
                Action::named(&name).ok_or_else(|| KeysError::UnknownAction(name.clone()))?;

            rebound.push(action);

            for key in keys {
                bind(&mut bindings, action, &key)?;
            }
        }

        let kept: Vec<(KeyCode, Action)> = Self::default()
            .bindings
            .into_iter()
            .filter(|(key, action)| {
                !rebound.contains(action) && bindings.iter().all(|(taken, _)| taken != key)
            })
            .collect();

        bindings.extend(kept);

        if let Some(bare) = Action::ALL
            .into_iter()
            .find(|action| bindings.iter().all(|(_, bound)| bound != action))
        {
            return Err(KeysError::NoKey(bare.name()));
        }

        Ok(Self { bindings })
    }

    /// A character no binding takes is tried again as the Latin key at its
    /// place on the keyboard, so the keys work with a Cyrillic layout on.
    pub fn action(&self, key: KeyCode) -> Option<Action> {
        self.bound(key).or_else(|| match key {
            KeyCode::Char(typed) => self.bound(KeyCode::Char(latin(typed)?)),
            _ => None,
        })
    }

    fn bound(&self, key: KeyCode) -> Option<Action> {
        self.bindings
            .iter()
            .find(|(bound, _)| *bound == key)
            .map(|(_, action)| *action)
    }

    /// `action`'s keys, in the order they were bound.
    pub fn keys(&self, action: Action) -> impl Iterator<Item = KeyCode> + '_ {
        self.bindings
            .iter()
            .filter(move |(_, bound)| *bound == action)
            .map(|(key, _)| *key)
    }

    /// The labels of `action`'s keys, in the order they were bound;
    /// `Quit` also lists `ctrl-c`, which [`App::handle`](super::app::App::handle) checks before any binding.
    pub fn labels(&self, action: Action) -> Vec<String> {
        let mut labels: Vec<String> = self.keys(action).map(label).collect();

        if action == Action::Quit {
            labels.push("ctrl-c".to_owned());
        }

        labels
    }
}

fn bind(
    bindings: &mut Vec<(KeyCode, Action)>,
    action: Action,
    name: &str,
) -> Result<(), KeysError> {
    let key = parse_key(name).ok_or_else(|| KeysError::UnknownKey(name.to_owned()))?;

    match bindings.iter().find(|(bound, _)| *bound == key) {
        None => bindings.push((key, action)),
        Some((_, other)) if *other == action => {}
        Some((_, other)) => {
            return Err(KeysError::Twice {
                key: name.to_owned(),
                first: other.name(),
                second: action.name(),
            });
        }
    }

    Ok(())
}

/// The Cyrillic letters of the Russian, Ukrainian and Belarusian layouts beside the QWERTY keys
/// they share a place with; `і` is on `s` as in Ukrainian, Belarusian has it on `b`.
/// https://gitlab.freedesktop.org/xkeyboard-config/xkeyboard-config/-/blob/2ec770a0085bf776de749e185ca40e50213fb21f/symbols/ru
/// https://gitlab.freedesktop.org/xkeyboard-config/xkeyboard-config/-/blob/2ec770a0085bf776de749e185ca40e50213fb21f/symbols/ua
/// https://gitlab.freedesktop.org/xkeyboard-config/xkeyboard-config/-/blob/2ec770a0085bf776de749e185ca40e50213fb21f/symbols/by
const CYRILLIC: [(&str, &str); 2] = [
    (
        "йцукенгшщзхъфывапролджэячсмитьбюёіїєўґ",
        "qwertyuiop[]asdfghjkl;'zxcvbnm,.`s]'o\\",
    ),
    (
        "ЙЦУКЕНГШЩЗХЪФЫВАПРОЛДЖЭЯЧСМИТЬБЮЁІЇЄЎҐ",
        "QWERTYUIOP{}ASDFGHJKL:\"ZXCVBNM<>~S}\"O|",
    ),
];

fn latin(typed: char) -> Option<char> {
    CYRILLIC.iter().find_map(|(cyrillic, qwerty)| {
        let place = cyrillic.chars().position(|letter| letter == typed)?;

        qwerty.chars().nth(place)
    })
}

fn parse_key(name: &str) -> Option<KeyCode> {
    let mut characters = name.chars();
    if let (Some(single), None) = (characters.next(), characters.next()) {
        return Some(KeyCode::Char(single));
    }

    NAMED_KEYS
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(name))
        .map(|(_, key)| *key)
}

pub fn label(key: KeyCode) -> String {
    match key {
        KeyCode::Up => String::from("↑"),
        KeyCode::Down => String::from("↓"),
        KeyCode::Left => String::from("←"),
        KeyCode::Right => String::from("→"),
        KeyCode::Char(character) if character != ' ' => character.to_string(),
        other => NAMED_KEYS
            .iter()
            .find(|(_, known)| *known == other)
            .map_or_else(|| other.to_string(), |(name, _)| (*name).to_owned()),
    }
}

/// Whether `key` is `wanted`, or the Cyrillic letter at its place, for the
/// answers no `keys.yaml` rebinds.
pub fn typed(key: KeyCode, wanted: char) -> bool {
    match key {
        KeyCode::Char(character) => character == wanted || latin(character) == Some(wanted),
        _ => false,
    }
}
