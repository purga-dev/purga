//! The `keys` of `config.yaml`: which key runs which action, and which files are refused.

#[path = "../../purga-core/tests/common/mod.rs"]
mod common;

use common::{TestResult, home};
use crokey::KeyCombination;
use purga::tui::keys::{self, Action, Keymap, KeysError};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// The combination the tree looks up when `code` is pressed with nothing held.
fn pressed(code: KeyCode) -> KeyCombination {
    keys::combination(KeyEvent::from(code))
}

/// The action `keys` runs when `typed` is pressed with nothing held.
fn letter(keys: &Keymap, typed: char) -> Option<Action> {
    keys.action(pressed(KeyCode::Char(typed)))
}

#[test]
fn the_defaults_bind_letters_and_arrows() {
    let keys = Keymap::default();

    assert_eq!(keys.action(pressed(KeyCode::Char('j'))), Some(Action::Down));
    assert_eq!(keys.action(pressed(KeyCode::Down)), Some(Action::Down));
    assert_eq!(keys.action(pressed(KeyCode::Esc)), Some(Action::Quit));

    assert_eq!(keys.labels(Action::Clean), ["Enter", "d"]);
    assert_eq!(keys.labels(Action::Last), ["End", "G"]);
}

#[test]
fn a_named_action_gets_exactly_its_keys() -> TestResult {
    let keys = Keymap::parse("keys:\n  down: [n, Tab]\n")?;

    assert_eq!(keys.action(pressed(KeyCode::Char('n'))), Some(Action::Down));
    assert_eq!(keys.action(pressed(KeyCode::Tab)), Some(Action::Down));
    assert_eq!(keys.labels(Action::Down), ["n", "Tab"]);

    assert_eq!(keys.action(pressed(KeyCode::Char('j'))), None);
    assert_eq!(keys.action(pressed(KeyCode::Char('k'))), Some(Action::Up));

    Ok(())
}

#[test]
fn a_key_taken_from_another_action_leaves_it_the_rest() -> TestResult {
    let keys = Keymap::parse("keys:\n  quit: [j]\n")?;

    assert_eq!(keys.action(pressed(KeyCode::Char('j'))), Some(Action::Quit));
    assert_eq!(keys.action(pressed(KeyCode::Char('q'))), None);
    assert_eq!(keys.labels(Action::Down), ["Down"]);

    Ok(())
}

#[test]
fn ctrl_with_caps_lock_runs_the_lowercase_key() {
    for typed in ['C', 'С'] {
        let caps_lock = KeyEvent::new(KeyCode::Char(typed), KeyModifiers::CONTROL);

        assert_eq!(
            Keymap::default().action(keys::combination(caps_lock)),
            Some(Action::Quit),
            "{typed}"
        );
    }
}

#[test]
fn ctrl_c_is_a_quit_key_the_file_can_rebind() -> TestResult {
    let ctrl_c = keys::combination(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert_eq!(Keymap::default().action(ctrl_c), Some(Action::Quit));
    assert_eq!(
        Keymap::default().labels(Action::Quit),
        ["q", "Esc", "ctrl-c"]
    );

    let keys = Keymap::parse("keys:\n  quit: [x]\n  help: [ctrl-c]\n")?;
    assert_eq!(keys.action(ctrl_c), Some(Action::Help));
    assert_eq!(keys.labels(Action::Quit), ["x"]);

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

    assert_eq!(Keymap::load(&home.join("config.yaml"))?, Keymap::default());

    Ok(())
}

#[test]
fn the_built_in_config_binds_every_action() {
    Keymap::default();
}

#[test]
fn a_misspelled_section_is_refused_with_its_name() {
    let refused = Keymap::parse("kyes:\n  quit: [x]\n").map_err(|error| error.to_string());

    assert!(
        matches!(&refused, Err(reason) if reason.contains("kyes")),
        "{refused:?}"
    );
}

#[test]
fn a_wrong_file_is_refused_with_its_reason() {
    assert_eq!(
        Keymap::parse("keys:\n  jump: [x]\n"),
        Err(KeysError::UnknownAction(String::from("jump")))
    );

    assert_eq!(
        Keymap::parse("keys:\n  down: [hyper-x]\n"),
        Err(KeysError::UnknownKey(String::from("hyper-x")))
    );

    assert_eq!(
        Keymap::parse("keys:\n  down: []\n"),
        Err(KeysError::NoKey("down"))
    );

    assert_eq!(
        Keymap::parse("keys:\n  open: [space]\n"),
        Err(KeysError::NoKey("check"))
    );

    assert_eq!(
        Keymap::parse("keys:\n  down: ['?']\n"),
        Err(KeysError::NoKey("help"))
    );

    assert_eq!(
        Keymap::parse("keys:\n  down: [x]\n  up: [x]\n"),
        Err(KeysError::Twice {
            key: String::from("x"),
            first: "down",
            second: "up",
        })
    );

    assert!(matches!(
        Keymap::parse("keys:\n  down: j\n"),
        Err(KeysError::Read(_))
    ));
}

#[test]
fn a_key_the_tree_does_not_take_is_refused() {
    for name in [
        "shift-down",
        "shift-enter",
        "shift-f5",
        "backtab",
        "cmd-j",
        "a-b",
        "ctrl-shift-g",
        "ctrl-i",
        "ctrl-m",
        "ctrl-1",
        "ctrl-space",
        "ctrl-ж",
        "ctrl-enter",
        "ctrl-tab",
        "ctrl-backspace",
        "ctrl-esc",
        "alt-esc",
    ] {
        assert_eq!(
            Keymap::parse(&format!("keys:\n  down: [{name}]\n")),
            Err(KeysError::UnknownKey(name.to_owned())),
        );
    }
}

#[test]
fn a_capital_letter_is_refused_with_its_shift_spelling() -> TestResult {
    for (name, spelling) in [("Q", "shift-q"), ("alt-Q", "alt-shift-q")] {
        let refused = Keymap::parse(&format!("keys:\n  quit: [q, {name}]\n"));
        let reason = format!("\"{name}\" holds a capital letter, write it {spelling}");

        assert_eq!(refused.map_err(|error| error.to_string()), Err(reason));
    }

    let keys =
        Keymap::parse("keys:\n  quit: [shift-Q, Shift-R, alt-Shift-S, alt-shift-t, ctrl-C]\n")?;
    let ctrl_c = keys::combination(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert_eq!(keys.action(ctrl_c), Some(Action::Quit));
    assert_eq!(keys.labels(Action::Quit).len(), 5);

    Ok(())
}

#[test]
fn a_refusal_reads_as_its_reason() {
    let reasons = [
        ("keys:\n  jump: [x]\n", "\"jump\" is not an action"),
        ("keys:\n  down: [hyper-x]\n", "\"hyper-x\" is not a key"),
        ("keys:\n  open: [space]\n", "\"check\" has no key"),
        (
            "keys:\n  down: [x]\n  up: [x]\n",
            "\"x\" is bound to both \"down\" and \"up\"",
        ),
    ];

    for (file, reason) in reasons {
        let refused = Keymap::parse(file).map_err(|error| error.to_string());
        assert_eq!(refused, Err(reason.to_owned()));
    }

    let unreadable = Keymap::parse("keys:\n  down: j\n").map_err(|error| error.to_string());
    assert!(
        matches!(&unreadable, Err(reason) if reason.contains("line 2 column")),
        "{unreadable:?}"
    );
}

#[test]
fn a_file_that_is_not_text_is_refused() -> TestResult {
    let path = home("keys-binary")?.join("config.yaml");
    std::fs::write(&path, [0xff])?;

    assert!(matches!(Keymap::load(&path), Err(KeysError::Read(_))));

    Ok(())
}

#[test]
fn a_key_repeated_for_one_action_is_bound_once() -> TestResult {
    let keys = Keymap::parse("keys:\n  down: [x, x]\n")?;

    assert_eq!(keys.labels(Action::Down), ["x"]);

    Ok(())
}

/// Other keys for the two actions whose only key a name test takes.
const PAGE_KEYS: &str = "  page_up: [x]\n  page_down: [y]\n";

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
        let keys = Keymap::parse(&format!("keys:\n  check: [{name}]\n{PAGE_KEYS}"))?;
        assert_eq!(keys.action(pressed(key)), Some(Action::Check), "{name}");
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

    let mut file = String::from("keys:\n");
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

        file.push_str(&format!("  {}: [{}]\n", action.name(), quoted.join(", ")));
    }

    let listed = Keymap::parse(&file)?;
    let defaults = Keymap::default();
    for action in Action::ALL {
        let mut readme_keys: Vec<_> = listed.keys(action).collect();
        let mut default_keys: Vec<_> = defaults.keys(action).collect();
        readme_keys.sort_by_key(|key| key.to_string());
        default_keys.sort_by_key(|key| key.to_string());

        assert_eq!(readme_keys, default_keys, "{action:?}\n{file}");
    }

    let (_, after_names) = section
        .split_once("A key is one character or a name: ")
        .ok_or("no list of key names")?;

    let (names, _) = after_names
        .split_once(". ")
        .ok_or("unended list of key names")?;

    for name in names.split(", ") {
        Keymap::parse(&format!(
            "keys:\n  check: [{}]\n{PAGE_KEYS}",
            name.trim_matches('`')
        ))?;
    }

    Ok(())
}

#[test]
fn a_cyrillic_letter_runs_the_action_of_the_latin_key_in_its_place() -> TestResult {
    let keys = Keymap::default();

    assert_eq!(letter(&keys, 'о'), Some(Action::Down));
    assert_eq!(letter(&keys, 'ф'), Some(Action::CheckSafe));
    assert_eq!(letter(&keys, 'й'), Some(Action::Quit));

    assert_eq!(letter(&keys, 'ß'), None);

    let held = |keys: &Keymap, typed: char, modifiers: KeyModifiers| {
        keys.action(keys::combination(KeyEvent::new(
            KeyCode::Char(typed),
            modifiers,
        )))
    };

    assert_eq!(held(&keys, 'в', KeyModifiers::ALT), None);
    assert_eq!(held(&keys, 'й', KeyModifiers::ALT), None);
    assert_eq!(held(&keys, 'в', KeyModifiers::CONTROL), None);
    assert_eq!(held(&keys, 'с', KeyModifiers::CONTROL), Some(Action::Quit));

    let alt = Keymap::parse("keys:\n  clean: [alt-x]\n")?;
    assert_eq!(held(&alt, 'ч', KeyModifiers::ALT), Some(Action::Clean));

    let rebound =
        Keymap::parse("keys:\n  help: [shift-h]\n  rescan: [s]\n  sort: [o]\n  check: [ы]\n")?;
    assert_eq!(letter(&rebound, 'Р'), Some(Action::Help));
    assert_eq!(letter(&rebound, 'і'), Some(Action::Rescan));
    assert_eq!(letter(&rebound, 'ы'), Some(Action::Check));

    let file =
        "keys:\n  open: [o]\n  close: [']']\n  help: [\"'\"]\n  check: ['\\']\n  rescan: ['|']\n";
    let punctuation = Keymap::parse(file)?;

    assert_eq!(letter(&punctuation, 'ў'), Some(Action::Open));

    assert_eq!(letter(&punctuation, 'ї'), Some(Action::Close));
    assert_eq!(letter(&punctuation, 'є'), Some(Action::Help));
    assert_eq!(letter(&punctuation, 'ґ'), Some(Action::Check));
    assert_eq!(letter(&punctuation, 'Ґ'), Some(Action::Rescan));

    Ok(())
}

#[test]
fn y_is_also_the_letter_of_a_layout_in_its_place() -> TestResult {
    let keys = Keymap::default();

    assert!(keys.typed(pressed(KeyCode::Char('y')), 'y'));
    assert!(keys.typed(pressed(KeyCode::Char('н')), 'y'));
    assert!(keys.typed(pressed(KeyCode::Char('υ')), 'y'));

    assert!(!keys.typed(pressed(KeyCode::Char('n')), 'y'));
    assert!(!keys.typed(pressed(KeyCode::Enter), 'y'));

    let own = Keymap::parse("layouts:\n  - letters: \"нω\"\n    keys: \"ky\"\n")?;

    assert!(own.typed(pressed(KeyCode::Char('ω')), 'y'));
    assert!(!own.typed(pressed(KeyCode::Char('н')), 'y'));
    assert_eq!(letter(&own, 'н'), Some(Action::Up));

    Ok(())
}

#[derive(serde::Deserialize)]
struct BuiltIn {
    layouts: Vec<Layout>,
}

#[derive(serde::Deserialize)]
struct Layout {
    letters: String,
}

/// Every built-in layout types the letter xkb puts on each default letter key
/// and on the `y` answer, and nothing where it types plain ASCII or no letter.
/// The letters below are read from xkeyboard-config 2.46, not from
/// `config.yaml`, so a pair swapped in the data fails here.
#[test]
fn each_built_in_layout_types_its_own_letter_for_every_default_key() -> TestResult {
    let default_keys = "jkgGlhzZaAusSdr?qy";
    let expected = [
        ("Russian", "олпПдряЯфФгыЫвк йн"),
        ("Ukrainian", "олпПдряЯфФгіІвк йн"),
        // `і` sits on `s` in Ukrainian, which comes first, so it reaches `s` here too.
        ("Belarusian", "олпПдряЯфФгыіЫІвк йн"),
        ("Greek", "ξκγΓληζΖαΑθσΣδρ  υ"),
        ("Hebrew", "חלע ךיז ש וד גר  ט"),
        ("Georgian", "ჯკგ ლჰზძა უსშდრ ქყ"),
        ("Armenian", "իտաԱհնժԺջՋւվՎգսՌճո"),
        ("Arabic", "تنلﻷمائ شِعسٍيق؟ضغ"),
        ("Thai", "่าเฌส้ผ ฟฤีหฆกพฦๆั"),
        // `य़` is escaped: Unicode normalization splits the literal letter into `य` and a nukta.
        ("Hindi", "रकुउतपॆऎोओहेए्ी\u{95f}ौब"),
        // Hindi, Gujarati, Tamil and Punjabi type the Bangla `।` of `G` on `>`, so it is left out.
        ("Bangla", "কত্ দাঁঃৃৗজুূিপ ঙচ"),
        // `ર` sits on both `j` and `J`, and `j` keeps it.
        ("Gujarati", "રકુઉતપ  ોઓહેએ્ી ૌબ"),
        ("Tamil", "ரகுஉதபெஎோஓஹேஏ்ீ ௌ "),
        ("Telugu", "రకుఉతపెఎోఓహేఏ్ీ ౌబ"),
        ("Kannada", "ರಕುಉತಪೆಎೋಓಹೇಏ್ೀ ೌಬ"),
        ("Malayalam", "രകുഉതപെഎോഓഹേഏ്ീ ൌബ"),
        ("Odia", "ରକୁଉତପ  ୋଓହେଏ୍ୀ ୌବ"),
        ("Punjabi", "ਰਕੁਉਤਪ ਁੋਓਹੇਏ੍ੀ ੌਬ"),
        ("Sinhala", "ජකගඝලහඤඥඅආඋසශදර ඍය"),
        ("Khmer", "្កងអលហឋឍា៿ុសៃដរ ឆយ"),
        ("Lao", "່າເ ສ້ຜ₭ັ ີຫ ກພ ົິ"),
        ("Burmese", "ြုါွူ့ဖဇေဗကျှိမ ဆပ"),
        ("Amharic", "ጀከገጘለሀዘዠ   ሰሠደረ ቀየ"),
        ("Tibetan", "་གང༿ལམཟ༴འཱུས༟དར༻ཅཡ"),
        ("Dhivehi", "ޖކގޣލހޒޡަާުސށދރ؟ްޔ"),
        ("Japanese kana", "マノキ リクツッチ ナト シス・タン"),
        ("Cherokee", "ᏚᎸᎦᏥᎵᎯᎬᏃᎠᏌᎤᏍᏎᏗᏛᏉᎪᏯ"),
    ];

    let built_in: BuiltIn = serde_saphyr::from_str(include_str!("../config.yaml"))?;
    let keys = Keymap::default();
    let defaults: String = Action::ALL
        .into_iter()
        .flat_map(|action| keys.labels(action))
        .filter_map(|label| label.parse::<char>().ok())
        .filter(char::is_ascii_graphic)
        .chain(['y'])
        .collect();

    assert_eq!(defaults, default_keys);
    assert_eq!(built_in.layouts.len(), expected.len());

    let mut found = Vec::new();
    for (layout, (name, _)) in built_in.layouts.iter().zip(expected) {
        let typed_for = |wanted: char| -> String {
            let reaching: String = layout
                .letters
                .chars()
                .filter(|typed| {
                    let key = pressed(KeyCode::Char(*typed));

                    keys.typed(key, wanted)
                        || keys
                            .action(key)
                            .is_some_and(|action| Some(action) == letter(&keys, wanted))
                })
                .collect();

            if reaching.is_empty() {
                " ".to_owned()
            } else {
                reaching
            }
        };

        found.push((name, defaults.chars().map(typed_for).collect::<String>()));
    }

    assert_eq!(
        found,
        expected.map(|(name, letters)| (name, letters.to_owned()))
    );

    Ok(())
}

#[test]
fn a_layout_of_your_own_comes_first() -> TestResult {
    let keys = Keymap::parse("layouts:\n  - letters: \"аА\"\n    keys: \"dD\"\n")?;

    assert_eq!(letter(&keys, 'а'), Some(Action::Clean));
    assert_eq!(letter(&keys, 'ф'), Some(Action::CheckSafe));

    assert_eq!(
        Keymap::parse("layouts:\n  - letters: \"аб\"\n    keys: \"d\"\n"),
        Err(KeysError::Uneven {
            letters: 2,
            keys: 1
        })
    );

    Ok(())
}
