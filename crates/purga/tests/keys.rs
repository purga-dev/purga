//! `keys.yaml`: which key runs which action, and which files are refused.

#[path = "../../purga-core/tests/common/mod.rs"]
mod common;

use common::{TestResult, home};
use purga::tui::keys::{self, Action, Keymap, KeysError};
use ratatui::crossterm::event::KeyCode;

#[test]
fn the_defaults_bind_letters_and_arrows() {
    let keys = Keymap::default();

    assert_eq!(keys.action(KeyCode::Char('j')), Some(Action::Down));
    assert_eq!(keys.action(KeyCode::Down), Some(Action::Down));
    assert_eq!(keys.action(KeyCode::Esc), Some(Action::Quit));
    assert_eq!(keys.labels(Action::Clean), ["enter", "d"]);
}

#[test]
fn a_named_action_gets_exactly_its_keys() -> TestResult {
    let keys = Keymap::parse("down: [n, Tab]\n")?;

    assert_eq!(keys.action(KeyCode::Char('n')), Some(Action::Down));
    assert_eq!(keys.action(KeyCode::Tab), Some(Action::Down));
    assert_eq!(keys.labels(Action::Down), ["n", "tab"]);

    assert_eq!(keys.action(KeyCode::Char('j')), None);
    assert_eq!(keys.action(KeyCode::Char('k')), Some(Action::Up));

    Ok(())
}

#[test]
fn a_key_taken_from_another_action_leaves_it_the_rest() -> TestResult {
    let keys = Keymap::parse("quit: [j]\n")?;

    assert_eq!(keys.action(KeyCode::Char('j')), Some(Action::Quit));
    assert_eq!(keys.action(KeyCode::Char('q')), None);
    assert_eq!(keys.labels(Action::Down), ["↓"]);

    Ok(())
}

#[test]
fn ctrl_c_stays_listed_for_quit_whatever_the_file_says() -> TestResult {
    let keys = Keymap::parse("quit: [x]\n")?;

    assert_eq!(keys.labels(Action::Quit), ["x", "ctrl-c"]);
    assert_eq!(keys.labels(Action::Help), ["?"]);

    Ok(())
}

#[test]
fn an_empty_file_keeps_the_defaults() -> TestResult {
    assert_eq!(Keymap::parse("")?, Keymap::default());
    assert_eq!(Keymap::parse("# nothing yet\n")?, Keymap::default());
    assert_eq!(Keymap::parse("---\n")?, Keymap::default());

    Ok(())
}

#[test]
fn a_missing_file_keeps_the_defaults() -> TestResult {
    let home = home("keys-missing")?;

    assert_eq!(Keymap::load(&home.join("keys.yaml"))?, Keymap::default());

    Ok(())
}

#[test]
fn a_wrong_file_is_refused_with_its_reason() {
    assert_eq!(
        Keymap::parse("jump: [x]\n"),
        Err(KeysError::UnknownAction(String::from("jump")))
    );

    assert_eq!(
        Keymap::parse("down: [ctrl-x]\n"),
        Err(KeysError::UnknownKey(String::from("ctrl-x")))
    );

    assert_eq!(Keymap::parse("down: []\n"), Err(KeysError::NoKey("down")));
    assert_eq!(
        Keymap::parse("open: [space]\n"),
        Err(KeysError::NoKey("check"))
    );

    assert_eq!(
        Keymap::parse("down: ['?']\n"),
        Err(KeysError::NoKey("help"))
    );

    assert_eq!(
        Keymap::parse("down: [x]\nup: [x]\n"),
        Err(KeysError::Twice {
            key: String::from("x"),
            first: "down",
            second: "up",
        })
    );

    assert!(matches!(
        Keymap::parse("down: j\n"),
        Err(KeysError::Read(_))
    ));
}

#[test]
fn a_refusal_reads_as_its_reason() {
    let reasons = [
        ("jump: [x]\n", "\"jump\" is not an action"),
        ("down: [ctrl-x]\n", "\"ctrl-x\" is not a key"),
        ("open: [space]\n", "\"check\" has no key"),
        (
            "down: [x]\nup: [x]\n",
            "\"x\" is bound to both \"down\" and \"up\"",
        ),
    ];

    for (file, reason) in reasons {
        let refused = Keymap::parse(file).map_err(|error| error.to_string());
        assert_eq!(refused, Err(reason.to_owned()));
    }

    let unreadable = Keymap::parse("down: j\n").map_err(|error| error.to_string());
    assert!(
        matches!(&unreadable, Err(reason) if reason.contains("line 1 column")),
        "{unreadable:?}"
    );
}

#[test]
fn a_file_that_is_not_text_is_refused() -> TestResult {
    let path = home("keys-binary")?.join("keys.yaml");
    std::fs::write(&path, [0xff])?;

    assert!(matches!(Keymap::load(&path), Err(KeysError::Read(_))));

    Ok(())
}

#[test]
fn a_key_repeated_for_one_action_is_bound_once() -> TestResult {
    let keys = Keymap::parse("down: [x, x]\n")?;

    assert_eq!(keys.labels(Action::Down), ["x"]);

    Ok(())
}

/// Other keys for the two actions whose only key a name test takes.
const PAGE_KEYS: &str = "page_up: [x]\npage_down: [y]\n";

#[test]
fn each_key_name_binds_its_key() -> TestResult {
    let named = [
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

    for (name, key) in named {
        let keys = Keymap::parse(&format!("check: [{name}]\n{PAGE_KEYS}"))?;
        assert_eq!(keys.action(key), Some(Action::Check), "{name}");
    }

    Ok(())
}

#[test]
fn the_readme_names_every_action_and_its_example_parses() -> TestResult {
    let readme = include_str!("../../../README.md");
    let (_, after_heading) = readme
        .split_once("### Key bindings\n")
        .ok_or("no key bindings section")?;

    let section = after_heading
        .split_once("\n#")
        .map_or(after_heading, |(body, _)| body);

    let (_, after) = section.split_once("```yaml\n").ok_or("no yaml example")?;
    let (example, _) = after.split_once("```").ok_or("unclosed yaml example")?;
    Keymap::parse(example)?;

    let mut file = String::new();
    for action in Action::ALL {
        let start = format!("`{}` (", action.name());
        let (_, after) = section
            .split_once(&start)
            .ok_or_else(|| format!("{start} is missing from README.md"))?;

        let (keys, _) = after.split_once(')').ok_or("unclosed key list")?;
        let quoted: Vec<String> = keys
            .split(", ")
            .map(|key| format!("'{}'", key.trim_matches('`')))
            .collect();

        file.push_str(&format!("{}: [{}]\n", action.name(), quoted.join(", ")));
    }

    let listed = Keymap::parse(&file)?;
    let defaults = Keymap::default();
    let named = [
        KeyCode::Up,
        KeyCode::Down,
        KeyCode::Left,
        KeyCode::Right,
        KeyCode::Home,
        KeyCode::End,
        KeyCode::PageUp,
        KeyCode::PageDown,
        KeyCode::Enter,
        KeyCode::Esc,
    ];

    for key in named.into_iter().chain((' '..='~').map(KeyCode::Char)) {
        assert_eq!(listed.action(key), defaults.action(key), "{key:?}\n{file}");
    }

    let (_, after_names) = section
        .split_once("A key is one character or a name: ")
        .ok_or("no list of key names")?;

    let (names, _) = after_names
        .split_once(". ")
        .ok_or("unended list of key names")?;

    for name in names.split(", ") {
        Keymap::parse(&format!("check: [{}]\n{PAGE_KEYS}", name.trim_matches('`')))?;
    }

    Ok(())
}

#[test]
fn a_cyrillic_letter_runs_the_action_of_the_latin_key_in_its_place() -> TestResult {
    let keys = Keymap::default();

    assert_eq!(keys.action(KeyCode::Char('о')), Some(Action::Down));
    assert_eq!(keys.action(KeyCode::Char('ф')), Some(Action::CheckSafe));
    assert_eq!(keys.action(KeyCode::Char('й')), Some(Action::Quit));

    assert_eq!(keys.action(KeyCode::Char('λ')), None);

    let rebound = Keymap::parse("help: [H]\nrescan: [s]\nsort: [o]\ncheck: [ы]\n")?;
    assert_eq!(rebound.action(KeyCode::Char('Р')), Some(Action::Help));
    assert_eq!(rebound.action(KeyCode::Char('і')), Some(Action::Rescan));
    assert_eq!(rebound.action(KeyCode::Char('ы')), Some(Action::Check));

    let file = "open: [o]\nclose: [']']\nhelp: [\"'\"]\ncheck: ['\\']\nrescan: ['|']\n";
    let punctuation = Keymap::parse(file)?;

    assert_eq!(punctuation.action(KeyCode::Char('ў')), Some(Action::Open));

    assert_eq!(punctuation.action(KeyCode::Char('ї')), Some(Action::Close));
    assert_eq!(punctuation.action(KeyCode::Char('є')), Some(Action::Help));
    assert_eq!(punctuation.action(KeyCode::Char('ґ')), Some(Action::Check));
    assert_eq!(punctuation.action(KeyCode::Char('Ґ')), Some(Action::Rescan));

    Ok(())
}

#[test]
fn y_is_also_the_cyrillic_letter_in_its_place() {
    assert!(keys::typed(KeyCode::Char('y'), 'y'));
    assert!(keys::typed(KeyCode::Char('н'), 'y'));
    assert!(!keys::typed(KeyCode::Char('n'), 'y'));
    assert!(!keys::typed(KeyCode::Enter, 'y'));
}
