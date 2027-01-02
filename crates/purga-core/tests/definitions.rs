//! Definition loading: every malformed file is reported and skipped, the
//! load-time checks refuse what the executor would, and layers replace by id.

use std::path::Path;

mod common;

use common::Sample;

use purga_core::definitions::{
    self, Catalog, Invalid, Layer, LayerFiles, LoadProblem, Origin, PathInvalid, Source,
    TargetInvalid,
};
use purga_core::model::Risk;
use purga_core::validator::{CommandPolicy, ValidationError};

fn source(layer: Layer, file: &str, text: &str) -> Source {
    Source {
        origin: Origin {
            layer,
            file: file.to_owned(),
        },
        text: text.to_owned(),
    }
}

/// The sample definition with another `select`.
fn selecting(select: &str) -> String {
    Sample {
        select,
        ..Sample::default()
    }
    .yaml()
}

/// The sample definition with another `clean`.
fn cleaning(clean: &str) -> String {
    Sample {
        clean,
        ..Sample::default()
    }
    .yaml()
}

fn load(sources: Vec<Source>) -> Catalog {
    definitions::load(sources, &CommandPolicy::built_in())
}

fn load_one(text: &str) -> Catalog {
    load(vec![source(Layer::User, "sample.yaml", text)])
}

fn invalid(text: &str) -> Option<Invalid> {
    let catalog = load_one(text);
    assert!(catalog.definitions.is_empty(), "{text}");

    match catalog.problems.as_slice() {
        [LoadProblem::Invalid { reason, .. }] => Some(reason.clone()),
        _ => None,
    }
}

fn target_invalid(text: &str) -> Option<TargetInvalid> {
    match invalid(text)? {
        Invalid::Target { reason, .. } => Some(reason),
        _ => None,
    }
}

fn assert_loads(text: &str) {
    let catalog = load_one(text);
    assert!(catalog.problems.is_empty(), "{:?}", catalog.problems);
    assert_eq!(catalog.definitions.len(), 1);
}

fn parse_fails(text: &str) {
    let catalog = load_one(text);
    assert!(catalog.definitions.is_empty(), "{text}");
    assert!(
        matches!(catalog.problems.as_slice(), [LoadProblem::Parse { .. }]),
        "{:?}",
        catalog.problems
    );
}

#[test]
fn built_in_pack_loads_without_problems() {
    let catalog = load(definitions::built_in_sources());

    assert_eq!(catalog.problems, Vec::new());

    for loaded in &catalog.definitions {
        assert_eq!(
            loaded.origin.file,
            format!("{}.yaml", loaded.definition.id),
            "a built-in file is named after its id"
        );
    }
}

#[test]
fn installed_loads_reread_user_overrides_and_keep_the_embedded_layer_intact() -> common::TestResult
{
    let config = common::home("installed-reload")?;
    let file = config.join("definitions/override.yaml");
    let expected = load(definitions::built_in_sources());
    let original = expected
        .definitions
        .first()
        .ok_or("no built-in definition")?;
    let sample = Sample {
        id: &original.definition.id,
        ..Sample::default()
    };

    common::write(&file, &sample.yaml())?;
    let overridden = definitions::load_installed(&config);
    assert!(overridden.problems.is_empty());
    assert_eq!(
        overridden
            .definitions
            .first()
            .map(|entry| entry.origin.layer),
        Some(Layer::User)
    );

    common::write(&file, "id: [")?;
    let broken = definitions::load_installed(&config);
    assert!(matches!(
        broken.problems.as_slice(),
        [LoadProblem::Parse { .. }]
    ));
    assert_eq!(broken.definitions, expected.definitions);

    std::fs::remove_file(file)?;
    let restored = definitions::load_installed(&config);
    assert!(restored.problems.is_empty());
    assert_eq!(restored.definitions, expected.definitions);

    Ok(())
}

#[test]
fn missing_risk_is_a_parse_error() {
    parse_fails(
        &Sample {
            risk: "",
            ..Sample::default()
        }
        .yaml(),
    );
}

#[test]
fn missing_detect_is_a_parse_error() {
    parse_fails(
        &Sample {
            detect: "",
            ..Sample::default()
        }
        .yaml(),
    );
}

#[test]
fn unknown_field_is_a_parse_error() {
    parse_fails(
        &Sample {
            extra: "    sudo: true\n",
            ..Sample::default()
        }
        .yaml(),
    );
}

#[test]
fn yaml_one_one_boolean_is_a_parse_error() {
    parse_fails(
        &Sample {
            extra: "    elevate: yes\n",
            ..Sample::default()
        }
        .yaml(),
    );
}

#[test]
fn duplicate_key_is_a_parse_error() {
    parse_fails(
        &Sample {
            extra: "    risk: unsafe\n",
            ..Sample::default()
        }
        .yaml(),
    );
}

#[test]
fn refuses_other_schema_version() {
    assert_eq!(
        invalid(
            &Sample {
                schema: "2",
                ..Sample::default()
            }
            .yaml()
        ),
        Some(Invalid::Schema(2))
    );
}

#[test]
fn refuses_id_that_is_not_kebab_case() {
    assert_eq!(
        invalid(
            &Sample {
                id: "Sample_Tool",
                ..Sample::default()
            }
            .yaml()
        ),
        Some(Invalid::Id(String::from("Sample_Tool")))
    );
}

#[test]
fn refuses_empty_detect() {
    assert_eq!(
        invalid(
            &Sample {
                detect: "{ any: [] }",
                ..Sample::default()
            }
            .yaml()
        ),
        Some(Invalid::Empty("detect.any"))
    );
}

#[test]
fn refuses_program_probe_with_a_path() {
    assert_eq!(
        invalid(
            &Sample {
                detect: "{ any: [{ program: bin/sample }] }",
                ..Sample::default()
            }
            .yaml()
        ),
        Some(Invalid::Program(String::from("bin/sample")))
    );
}

#[test]
fn refuses_no_targets() {
    let text = format!("{}targets: []\n", Sample::default().header());
    assert_eq!(invalid(&text), Some(Invalid::Empty("targets")));
}

#[test]
fn refuses_duplicate_target_id() {
    let sample = Sample::default();
    let text = format!(
        "{}targets:\n{}{}",
        sample.header(),
        sample.target(),
        sample.target()
    );

    assert_eq!(
        invalid(&text),
        Some(Invalid::DuplicateTarget(String::from("cache")))
    );
}

#[test]
fn refuses_empty_description() {
    let text = Sample {
        description: "\"  \"",
        ..Sample::default()
    }
    .yaml();

    assert_eq!(
        target_invalid(&text),
        Some(TargetInvalid::Empty("description"))
    );
}

#[test]
fn refuses_empty_os() {
    assert_eq!(
        target_invalid(
            &Sample {
                os: "[]",
                ..Sample::default()
            }
            .yaml()
        ),
        Some(TargetInvalid::Empty("os"))
    );
}

#[test]
fn accepts_elevated_delete() {
    let text = Sample {
        elevate: true,
        ..Sample::default()
    }
    .yaml();

    assert_loads(&text);
}

#[test]
fn accepts_the_root_base() {
    let text = selecting(r#"{ path: "{root}/var/lib/sample" }"#);
    assert_loads(&text);
}

#[test]
fn refuses_item_outside_a_tool_list() {
    let text = cleaning(r#"{ run_tool: [uv, cache, clean, "{item}"] }"#);
    assert_eq!(target_invalid(&text), Some(TargetInvalid::ItemWithoutList));
}

#[test]
fn refuses_tool_that_is_not_allowed() {
    let text = cleaning("{ run_tool: [rm, -rf, /] }");
    assert!(matches!(
        target_invalid(&text),
        Some(TargetInvalid::Command { .. })
    ));
}

#[test]
fn refuses_sudo_in_a_definition() {
    let text = cleaning("{ run_tool: [sudo, apt-get, clean] }");
    assert!(matches!(
        target_invalid(&text),
        Some(TargetInvalid::Command { .. })
    ));
}

#[test]
fn refuses_tool_list_cleaned_by_delete() {
    let text = selecting("{ tool_list: [docker, volume, ls, --quiet] }");
    assert_eq!(target_invalid(&text), Some(TargetInvalid::ListWithoutItem));
}

#[test]
fn refuses_tool_list_whose_tool_ignores_the_item() {
    let text = Sample {
        select: "{ tool_list: [docker, volume, ls, --quiet] }",
        clean: "{ run_tool: [docker, builder, prune, --force] }",
        ..Sample::default()
    }
    .yaml();

    assert_eq!(target_invalid(&text), Some(TargetInvalid::ListWithoutItem));
}

#[test]
fn refuses_tool_list_whose_listing_tool_is_not_allowed() {
    let text = Sample {
        select: r#"{ tool_list: [find, /, -name, "*.log"] }"#,
        clean: r#"{ run_tool: [docker, volume, rm, "{item}"] }"#,
        ..Sample::default()
    }
    .yaml();

    assert!(matches!(
        target_invalid(&text),
        Some(TargetInvalid::Command { .. })
    ));
}

#[test]
fn refuses_no_items_cleaned_by_delete() {
    let text = selecting("none");
    assert_eq!(
        target_invalid(&text),
        Some(TargetInvalid::NoItemsWithoutTool)
    );
}

#[test]
fn refuses_template_outside_the_closed_bases() {
    let estimated = Sample {
        select: "none",
        clean: "{ run_tool: [uv, cache, clean] }",
        extra: "    estimate: { usage: { path: /etc/sample } }\n",
        ..Sample::default()
    }
    .yaml();

    for text in [
        selecting("{ path: /etc/sample }"),
        selecting("{ children: { dir: /etc/sample } }"),
        selecting(
            "{ unlisted: { dir: /etc/sample, listed_by: [flatpak, list, --app, --columns=application] } }",
        ),
        estimated,
    ] {
        assert_eq!(
            target_invalid(&text),
            Some(TargetInvalid::Path(PathInvalid::Base(String::from(
                "/etc/sample"
            )))),
            "{text}"
        );
    }
}

#[test]
fn refuses_template_base_glued_to_a_name() {
    let text = selecting(r#"{ path: "{cache}sample" }"#);
    assert_eq!(
        target_invalid(&text),
        Some(TargetInvalid::Path(PathInvalid::Base(String::from(
            "{cache}sample"
        ))))
    );
}

#[test]
fn refuses_template_traversal() {
    let text = selecting(r#"{ path: "{cache}/../.ssh" }"#);
    assert_eq!(
        target_invalid(&text),
        Some(TargetInvalid::Path(PathInvalid::Traversal(String::from(
            "{cache}/../.ssh"
        ))))
    );
}

#[test]
fn refuses_template_with_a_second_placeholder() {
    let text = selecting(r#"{ path: "{cache}/{item}" }"#);
    assert_eq!(
        target_invalid(&text),
        Some(TargetInvalid::Path(PathInvalid::Placeholder(String::from(
            "{cache}/{item}"
        ))))
    );
}

#[test]
fn refuses_join_that_climbs_out() {
    let text =
        selecting(r#"{ path: { env: SAMPLE_HOME, default: "{home}/.sample", join: ../.ssh } }"#);

    assert_eq!(
        target_invalid(&text),
        Some(TargetInvalid::Path(PathInvalid::Join(String::from(
            "../.ssh"
        ))))
    );
}

#[test]
fn refuses_children_join_that_leaves_the_entry() {
    for join in [
        "../.ssh", "cache/..", "/etc", "\\etc", "C:/x", "{home}", "a//b",
    ] {
        let text = selecting(&format!(
            "{{ children: {{ dir: \"{{cache}}/sample\", join: '{join}' }} }}"
        ));

        assert_eq!(
            target_invalid(&text),
            Some(TargetInvalid::Path(PathInvalid::Join(join.to_owned()))),
            "{join}"
        );
    }
}

#[test]
fn refuses_join_that_names_the_folder_itself() {
    for join in [".", "./.", ".\\."] {
        for select in [
            format!(
                "{{ path: {{ env: SAMPLE_HOME, default: \"{{home}}/.sample\", join: '{join}' }} }}"
            ),
            format!("{{ children: {{ dir: \"{{cache}}/sample\", join: '{join}' }} }}"),
        ] {
            assert_eq!(
                target_invalid(&selecting(&select)),
                Some(TargetInvalid::Path(PathInvalid::Join(join.to_owned()))),
                "{select}"
            );
        }
    }

    let inside =
        selecting(r#"{ path: { env: SAMPLE_HOME, default: "{home}/.sample", join: ./cache } }"#);

    let catalog = load_one(&inside);

    assert!(catalog.problems.is_empty(), "{:?}", catalog.problems);
}

#[test]
fn refuses_environment_folder_without_markers() {
    let text = selecting(r#"{ path: { env: SAMPLE_HOME, default: "{home}/.sample" } }"#);

    assert_eq!(
        target_invalid(&text),
        Some(TargetInvalid::Path(PathInvalid::MarkersMissing(
            String::from("SAMPLE_HOME")
        )))
    );
}

#[test]
fn refuses_marker_that_leaves_the_folder() {
    for marker in ["../.ssh", "/etc", "{home}", "a//b", ".", "./x", "*", "x/*"] {
        let text = selecting(&format!(
            "{{ path: {{ env: SAMPLE_HOME, default: \"{{home}}/.sample\", markers: ['{marker}'] }} }}"
        ));

        assert_eq!(
            target_invalid(&text),
            Some(TargetInvalid::Path(PathInvalid::Marker(marker.to_owned()))),
            "{marker}"
        );
    }
}

#[test]
fn refuses_environment_dir_without_join() {
    let text =
        selecting(r#"{ children: { dir: { env: SAMPLE_HOME, default: "{home}/.sample" } } }"#);

    assert_eq!(
        target_invalid(&text),
        Some(TargetInvalid::Path(PathInvalid::DirWithoutJoin(
            String::from("SAMPLE_HOME")
        )))
    );
}

#[test]
fn refuses_markers_where_nothing_reads_them() {
    let joined = selecting(
        r#"{ path: { env: SAMPLE_HOME, default: "{home}/.sample", join: cache, markers: [db] } }"#,
    );

    assert_eq!(
        target_invalid(&joined),
        Some(TargetInvalid::Path(PathInvalid::MarkersUnused))
    );

    let probe = Sample {
        detect: r#"{ any: [{ path: { env: SAMPLE_HOME, default: "{home}/.sample", markers: [db] } }] }"#,
        ..Sample::default()
    }
    .yaml();

    assert_eq!(
        invalid(&probe),
        Some(Invalid::Detect(PathInvalid::MarkersUnused))
    );
}

#[test]
fn refuses_lowercase_environment_name() {
    let text = selecting(r#"{ path: { env: sample_home, default: "{home}/.sample" } }"#);
    assert_eq!(
        target_invalid(&text),
        Some(TargetInvalid::Path(PathInvalid::Env(String::from(
            "sample_home"
        ))))
    );
}

#[test]
fn refuses_query_tool_that_is_not_allowed() {
    let text = selecting(r#"{ path: { tool: [sh, -c, "rm -rf ~"], default: "{home}/.sample" } }"#);
    assert!(matches!(
        target_invalid(&text),
        Some(TargetInvalid::Command { .. })
    ));
}

#[test]
fn refuses_project_name_with_a_separator() {
    let text = projects(r#"["{home}"]"#, 4, "[build/output]");
    assert_eq!(
        target_invalid(&text),
        Some(TargetInvalid::Name(String::from("build/output")))
    );
}

#[test]
fn a_colon_in_a_name_is_refused_only_on_windows() {
    let text = projects(r#"["{home}"]"#, 4, "[\"C:build\"]");

    if cfg!(windows) {
        assert_eq!(
            target_invalid(&text),
            Some(TargetInvalid::Name(String::from("C:build")))
        );

        return;
    }

    let catalog = load_one(&text);

    assert!(catalog.problems.is_empty(), "{text}");
    assert_eq!(catalog.definitions.len(), 1);
}

#[test]
fn refuses_project_depth_zero() {
    let text = projects(r#"["{home}"]"#, 0, "[.venv]");
    assert_eq!(target_invalid(&text), Some(TargetInvalid::Depth(0)));
}

#[test]
fn refuses_empty_owner() {
    let text = Sample {
        extra: "    owners: [{ process: \"\" }]\n",
        ..Sample::default()
    }
    .yaml();

    assert_eq!(target_invalid(&text), Some(TargetInvalid::Empty("owners")));
}

#[test]
fn refuses_an_empty_name_and_a_tag_that_is_not_kebab_case() {
    assert_eq!(invalid(&named("\"  \"")), Some(Invalid::Empty("name")));
    assert_eq!(
        invalid(
            &Sample {
                tags: "[Bad_Tag]",
                ..Sample::default()
            }
            .yaml()
        ),
        Some(Invalid::Tag(String::from("Bad_Tag")))
    );
}

#[test]
fn refuses_each_malformed_target_name_and_list() {
    let cases = [
        (
            Sample {
                target_id: "Bad_Id",
                ..Sample::default()
            }
            .yaml(),
            TargetInvalid::Name(String::from("Bad_Id")),
        ),
        (
            selecting(
                r#"{ versions: { dir: "{data}/sample", keep_newest: 1, keep_launcher: bin/sample } }"#,
            ),
            TargetInvalid::Name(String::from("bin/sample")),
        ),
        (
            projects("[]", 2, "[.venv]"),
            TargetInvalid::Empty("projects.roots"),
        ),
        (
            projects(r#"["{home}"]"#, 2, "[]"),
            TargetInvalid::Empty("projects.names"),
        ),
    ];

    for (text, expected) in cases {
        assert_eq!(target_invalid(&text), Some(expected), "{text}");
    }
}

fn named(name: &str) -> String {
    Sample {
        name,
        ..Sample::default()
    }
    .yaml()
}

fn projects(roots: &str, depth: u32, names: &str) -> String {
    selecting(&format!(
        "{{ projects: {{ roots: {roots}, depth: {depth}, names: {names} }} }}"
    ))
}

#[test]
fn duplicate_id_in_one_layer_keeps_the_first_file() {
    let catalog = load(vec![
        source(Layer::User, "a.yaml", &named("First")),
        source(Layer::User, "b.yaml", &named("Second")),
    ]);

    assert_eq!(catalog.definitions.len(), 1);
    assert!(
        catalog
            .definitions
            .first()
            .is_some_and(|loaded| loaded.definition.name == "First")
    );

    assert!(matches!(
        catalog.problems.as_slice(),
        [LoadProblem::DuplicateId { id, .. }] if id == "sample"
    ));
}

#[test]
fn user_layer_replaces_built_in() {
    let catalog = load(vec![
        source(Layer::User, "sample.yaml", &named("User")),
        source(Layer::BuiltIn, "sample.yaml", &named("Built-in")),
    ]);

    assert_eq!(catalog.problems, Vec::new());
    assert!(
        catalog
            .definitions
            .first()
            .is_some_and(|loaded| loaded.definition.name == "User")
    );

    assert_eq!(catalog.definitions.len(), 1);
}

#[test]
fn broken_user_file_leaves_the_built_in_in_place() {
    let catalog = load(vec![
        source(Layer::BuiltIn, "sample.yaml", &named("Built-in")),
        source(
            Layer::User,
            "sample.yaml",
            &Sample {
                risk: "none",
                ..Sample::default()
            }
            .yaml(),
        ),
    ]);

    assert!(
        catalog
            .definitions
            .first()
            .is_some_and(|loaded| loaded.definition.name == "Built-in")
    );

    assert_eq!(catalog.problems.len(), 1);
}

#[test]
fn missing_layer_directory_is_empty() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("no-such-directory");
    let LayerFiles { sources, problems } = definitions::read_layer(Layer::User, &directory);

    assert!(sources.is_empty());
    assert!(problems.is_empty());
}

#[test]
fn refuses_probe_that_runs_a_tool() {
    let text = Sample {
        detect: r#"{ any: [{ path: { tool: [docker, system, df], default: "{home}/.sample" } }] }"#,
        ..Sample::default()
    }
    .yaml();

    assert_eq!(invalid(&text), Some(Invalid::ProbeRunsTool));
}

#[test]
fn refuses_tool_cleaning_path_items() {
    for selector in [
        "children: { dir: \"{cache}/sample\" }",
        "unlisted: { dir: \"{cache}/sample\", listed_by: [flatpak, list, --app, --columns=application] }",
    ] {
        let text = Sample {
            select: &format!("{{ {selector} }}"),
            clean: "{ run_tool: [uv, cache, clean] }",
            ..Sample::default()
        }
        .yaml();

        assert_eq!(
            target_invalid(&text),
            Some(TargetInvalid::ToolWithPathItems),
            "{selector}"
        );
    }
}

#[test]
fn an_estimate_needs_a_target_with_no_items_and_an_allowed_listing() {
    let estimated = |select: &str, clean: &str, estimate: &str| {
        Sample {
            select,
            clean,
            extra: &format!("    estimate: {estimate}\n"),
            ..Sample::default()
        }
        .yaml()
    };

    let collect_garbage = "{ run_tool: [nix-collect-garbage] }";

    assert_loads(&estimated(
        "none",
        collect_garbage,
        "{ listed_paths: [nix-store, --gc, --print-dead] }",
    ));

    assert_eq!(
        target_invalid(&estimated(
            r#"{ path: "{cache}/sample" }"#,
            "delete",
            "{ tool_sizes: { tool: [docker, system, df, --format, json], size: Reclaimable } }"
        )),
        Some(TargetInvalid::EstimateWithItems)
    );

    assert!(matches!(
        target_invalid(&estimated(
            "none",
            collect_garbage,
            "{ listed_paths: [nix-store, --gc] }"
        )),
        Some(TargetInvalid::Command { .. })
    ));
}

/// The sample definition cleaning with the built-in `docker system prune`.
fn pruning(risk: &str, elevate: bool) -> String {
    Sample {
        risk,
        elevate,
        select: "none",
        clean: "{ run_tool: [docker, system, prune, --all, --force] }",
        ..Sample::default()
    }
    .yaml()
}

#[test]
fn refuses_sudo_for_a_command_no_built_in_runs_with_it() {
    assert_eq!(
        target_invalid(&pruning("unsafe", true)),
        Some(TargetInvalid::Command {
            argv: String::from("docker system prune --all --force"),
            reason: ValidationError::ElevationNotAllowed(String::from(
                "docker system prune --all --force"
            )),
        })
    );
}

#[test]
fn refuses_a_risk_below_the_built_in_one_for_the_same_command() {
    assert_eq!(
        target_invalid(&pruning("risky", false)),
        Some(TargetInvalid::RiskBelowBuiltIn {
            argv: String::from("docker system prune --all --force"),
            floor: Risk::Unsafe,
        })
    );
}

#[test]
fn loads_a_built_in_command_with_its_own_rights_and_risk() {
    assert_loads(&pruning("unsafe", false));
    assert_loads(&pruning("protected", false));
}

/// Queries never run under `sudo`, so an elevated target may hold one.
#[test]
fn loads_an_elevated_target_that_also_queries() {
    assert_loads(
        &Sample {
            risk: "risky",
            elevate: true,
            select: "none",
            clean: r#"{ run_tool: [journalctl, "--vacuum-size=200M"] }"#,
            extra: "    estimate:\n      listed_paths: [nix-store, --gc, --print-dead]\n",
            ..Sample::default()
        }
        .yaml(),
    );
}
