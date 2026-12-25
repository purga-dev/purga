//! Which key runs which action in the tree, and the `keys.yaml` that
//! rebinds them.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::Path;

use crokey::{KeyCombination, KeyCombinationFormat, OneToThree, key};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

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

    fn defaults(self) -> Vec<KeyCombination> {
        match self {
            Self::Down => vec![key!(down), key!(j)],
            Self::Up => vec![key!(up), key!(k)],
            Self::First => vec![key!(home), key!(g)],
            Self::Last => vec![key!(end), key!(shift - g)],
            Self::PageUp => vec![key!(pageup)],
            Self::PageDown => vec![key!(pagedown)],
            Self::Open => vec![key!(right), key!(l)],
            Self::Close => vec![key!(left), key!(h)],
            Self::CollapseAll => vec![key!(z)],
            Self::ExpandAll => vec![key!(shift - z)],
            Self::Check => vec![key!(space)],
            Self::CheckSafe => vec![key!(a)],
            Self::CheckAll => vec![key!(shift - a)],
            Self::UncheckAll => vec![key!(u)],
            Self::Sort => vec![key!(s)],
            Self::Reverse => vec![key!(shift - s)],
            Self::Clean => vec![key!(enter), key!(d)],
            Self::Rescan => vec![key!(r)],
            Self::Help => vec![key!('?')],
            Self::Quit => vec![key!(q), key!(esc), key!(ctrl - c)],
        }
    }
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum KeysError {
    #[error("{0}")]
    Read(String),
    #[error("\"{0}\" is not an action")]
    UnknownAction(String),
    #[error("\"{0}\" is not a key")]
    UnknownKey(String),
    #[error("\"{key}\" holds a capital letter, write it {spelling}")]
    Capital { key: String, spelling: String },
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
    bindings: Vec<(KeyCombination, Action)>,
}

impl Default for Keymap {
    fn default() -> Self {
        let bindings = Action::ALL
            .into_iter()
            .flat_map(|action| action.defaults().into_iter().map(move |key| (key, action)))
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

        let mut bindings: Vec<(KeyCombination, Action)> = Vec::new();
        let mut rebound: Vec<Action> = Vec::new();
        for (name, keys) in file.unwrap_or_default() {
            let action =
                Action::named(&name).ok_or_else(|| KeysError::UnknownAction(name.clone()))?;

            rebound.push(action);

            for key in keys {
                bind(&mut bindings, action, &key)?;
            }
        }

        let kept: Vec<(KeyCombination, Action)> = Self::default()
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
    pub fn action(&self, key: KeyCombination) -> Option<Action> {
        self.bound(key).or_else(|| match key.codes {
            OneToThree::One(KeyCode::Char(typed)) => self.bound(
                KeyCombination::one_key(KeyCode::Char(latin(typed)?), key.modifiers).normalized(),
            ),
            _ => None,
        })
    }

    fn bound(&self, key: KeyCombination) -> Option<Action> {
        self.bindings
            .iter()
            .find(|(bound, _)| *bound == key)
            .map(|(_, action)| *action)
    }

    /// `action`'s keys, in the order they were bound.
    pub fn keys(&self, action: Action) -> impl Iterator<Item = KeyCombination> + '_ {
        self.bindings
            .iter()
            .filter(move |(_, bound)| *bound == action)
            .map(|(key, _)| *key)
    }

    /// The labels of `action`'s keys, in the order they were bound.
    pub fn labels(&self, action: Action) -> Vec<String> {
        self.keys(action).map(label).collect()
    }
}

fn bind(
    bindings: &mut Vec<(KeyCombination, Action)>,
    action: Action,
    name: &str,
) -> Result<(), KeysError> {
    let key = crokey::parse(name)
        .or_else(|error| single_char(name).ok_or(error))
        .ok()
        .map(KeyCombination::normalized)
        .filter(|key| pressable(*key))
        .ok_or_else(|| KeysError::UnknownKey(name.to_owned()))?;

    if let Some(spelling) = shift_spelling(name, key) {
        return Err(KeysError::Capital {
            key: name.to_owned(),
            spelling,
        });
    }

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

/// A key named by one letter outside ASCII, such as `ж`, which `crokey`
/// refuses since it checks the name's length in bytes.
/// https://github.com/Canop/crokey/blob/8b5b5752f5bb965fa6c650fdd328ee7fb4e6c3e8/src/parse.rs#L84
fn single_char(name: &str) -> Option<KeyCombination> {
    let mut chars = name.chars();
    let (Some(letter), None) = (chars.next(), chars.next()) else {
        return None;
    };

    Some(KeyCombination::one_key(
        KeyCode::Char(letter),
        KeyModifiers::NONE,
    ))
}

/// `alt-G` spelled with `shift-`, since `crokey` lowercases the whole name
/// and would bind it to `alt-g`. A name holding Shift already says it, and
/// one holding Ctrl reads the same either way, since a terminal sends Ctrl
/// and Ctrl+Shift with a letter as one byte.
/// https://github.com/Canop/crokey/blob/8b5b5752f5bb965fa6c650fdd328ee7fb4e6c3e8/src/parse.rs#L106
fn shift_spelling(name: &str, key: KeyCombination) -> Option<String> {
    let held = name.strip_suffix(|letter: char| letter.is_ascii_uppercase())?;
    let letter = name[held.len()..].to_ascii_lowercase();
    let folded = !key
        .modifiers
        .intersects(KeyModifiers::SHIFT | KeyModifiers::CONTROL);

    (folded && (held.is_empty() || held.ends_with('-'))).then(|| format!("{held}shift-{letter}"))
}

/// Whether the tree takes `key`: `combination` keeps one key and only Ctrl
/// and Alt, so `shift-down` or `a-b` would never run. A character held with
/// Ctrl is taken only as a lowercase Latin letter, since a Unix terminal
/// sends Ctrl+Shift with a letter as Ctrl with it, and Ctrl+I and Ctrl+M as
/// Tab and Enter. It also sends Enter, Tab, Backspace and Esc held with Ctrl,
/// and Esc held with Alt, as if nothing were held.
/// https://github.com/crossterm-rs/crossterm/blob/36d95b26a26e64b0f8c12edfe11f410a6d56a812/src/event/sys/unix/parse.rs#L77-L109
fn pressable(key: KeyCombination) -> bool {
    let OneToThree::One(code) = key.codes else {
        return false;
    };

    if key.modifiers.contains(KeyModifiers::CONTROL)
        && let KeyCode::Char(letter) = code
        && !(letter.is_ascii_lowercase() && letter != 'i' && letter != 'm')
    {
        return false;
    }

    let folded = match code {
        KeyCode::Enter | KeyCode::Tab | KeyCode::Backspace => KeyModifiers::CONTROL,
        KeyCode::Esc => KeyModifiers::CONTROL | KeyModifiers::ALT,
        _ => KeyModifiers::NONE,
    };

    if key.modifiers.intersects(folded) {
        return false;
    }

    combination(KeyEvent::new(code, key.modifiers)) == key
}

/// How a key reads in the tree: `G` for Shift and g, `ctrl-c`, `Space`.
pub fn label(key: KeyCombination) -> String {
    KeyCombinationFormat::default()
        .with_lowercase_modifiers()
        .with_implicit_shift()
        .to_string(key)
}

/// The combination a pressed key looks up. Shift comes back only from a
/// letter's case, since Windows also reports it for a symbol such as `?`.
/// Windows reports AltGr as Ctrl and Alt held together, so a symbol typed
/// that way, such as `#` on a French keyboard, holds neither and still
/// reaches its key; a letter or a digit keeps both, so Ctrl+Alt+y never confirms.
/// A letter held with Ctrl is read lowercase, since Windows applies Caps Lock
/// to it and a Unix terminal sends it lowercase.
/// https://github.com/crossterm-rs/crossterm/blob/36d95b26a26e64b0f8c12edfe11f410a6d56a812/src/event/sys/windows/parse.rs#L79-L98
/// https://github.com/crossterm-rs/crossterm/blob/36d95b26a26e64b0f8c12edfe11f410a6d56a812/src/event/sys/windows/parse.rs#L193-L200
pub fn combination(key: KeyEvent) -> KeyCombination {
    let ctrl_alt = KeyModifiers::CONTROL | KeyModifiers::ALT;
    let mut held = key.modifiers & ctrl_alt;
    let mut code = key.code;
    if let KeyCode::Char(typed) = code {
        if held == ctrl_alt && !typed.is_alphanumeric() {
            held = KeyModifiers::NONE;
        }

        if held.contains(KeyModifiers::CONTROL) {
            code = KeyCode::Char(typed.to_lowercase().next().unwrap_or(typed));
        }
    }

    KeyCombination::one_key(code, held).normalized()
}

/// Whether `key` is `wanted` with nothing held, or the Cyrillic letter at
/// its place, for the answers no `keys.yaml` rebinds.
pub fn typed(key: KeyCombination, wanted: char) -> bool {
    key.as_letter()
        .is_some_and(|letter| letter == wanted || latin(letter) == Some(wanted))
}
