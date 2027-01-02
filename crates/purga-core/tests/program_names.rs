//! Keep program-specific examples and rules out of the engine and interfaces.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use purga_core::definitions;

fn check(path: &Path, names: &BTreeSet<String>, hits: &mut Vec<String>) -> std::io::Result<()> {
    if path.is_dir() {
        for entry in fs::read_dir(path)? {
            check(&entry?.path(), names, hits)?;
        }
        return Ok(());
    }

    if !matches!(
        path.extension().and_then(|ext| ext.to_str()),
        Some("rs" | "js")
    ) {
        return Ok(());
    }

    let text = fs::read_to_string(path)?;
    for (index, line) in text.lines().enumerate() {
        let line = source_text(line).to_lowercase();
        for name in names {
            if mentions(&line, name) {
                hits.push(format!("{}:{}: {name}", path.display(), index + 1));
            }
        }
    }
    Ok(())
}

fn source_text(line: &str) -> &str {
    let comment = line.trim_start().trim_start_matches('/').trim_start();
    if line.trim_start().starts_with("//") && comment.starts_with("https://") {
        return comment
            .split_once(char::is_whitespace)
            .map_or("", |(_, rest)| rest);
    }
    line
}

fn mentions(line: &str, name: &str) -> bool {
    // A selector, a common noun and a verb also occur in definitions.
    // Still catch them as literal program names and in paths.
    if matches!(name, "projects" | "code" | "go") {
        return line.contains(&format!("\"{name}\"")) || line.contains(&format!("/{name}/"));
    }
    let word = |letter: char| letter.is_alphanumeric() || letter == '_';
    line.match_indices(name).any(|(start, _)| {
        let left = line.get(..start).unwrap_or_default();
        let right = line.get(start + name.len()..).unwrap_or_default();
        !(name.starts_with(word) && left.ends_with(word)
            || name.ends_with(word) && right.starts_with(word))
    })
}

#[test]
fn a_link_does_not_hide_a_later_program_name() {
    let line = r#"let pair = ("https://example.invalid", "myapp");"#;
    assert!(mentions(source_text(line), "myapp"));
    assert!(!mentions(
        source_text("/// https://example.invalid/myapp"),
        "myapp"
    ));
    assert!(mentions(
        source_text("// https://example.invalid myapp"),
        "myapp"
    ));
}

#[test]
fn punctuation_in_an_owner_already_separates_words() {
    assert!(mentions("/tmp/_sample/bin", "/_sample/"));
    assert!(!mentions("othermyapp", "myapp"));
    assert!(!mentions("myapp2", "myapp"));
}

#[test]
fn program_names_stay_in_definitions() -> std::io::Result<()> {
    let mut names = BTreeSet::new();
    for definition in definitions::built_in_definitions() {
        names.insert(definition.id.to_lowercase());
        for target in definition.targets {
            for owner in target.owners {
                names.insert(owner.name().trim().to_lowercase());
            }
        }
    }

    let mut hits = Vec::new();
    let core = Path::new(env!("CARGO_MANIFEST_DIR"));
    check(&core.join("src"), &names, &mut hits)?;
    // A published crate has no sibling interfaces.
    if core.join("../../Cargo.toml").is_file() && core.ends_with("crates/purga-core") {
        check(&core.join("../purga/src"), &names, &mut hits)?;
        check(&core.join("../purga-app/src"), &names, &mut hits)?;
        check(&core.join("../purga-app/app/main.js"), &names, &mut hits)?;
    }
    assert!(hits.is_empty(), "{}", hits.join("\n"));
    Ok(())
}
