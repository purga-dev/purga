//! The desktop app's two halves the script meets: [`interface_root`], the
//! folder its `main.js` is loaded from, and [`module`], the `purga` module it
//! imports, whose [`scan`] and [`apply`] do the work of `purga scan --json`
//! and `purga apply` over the same JSON. In the app's own window the script
//! reaches the machine through these two functions and nothing else.

use std::fs;
use std::io;
use std::path::PathBuf;

use gpui_shell::{HostError, HostModule, HostValue};
use serde_json::Value;

use purga_core::apply::{self, ApplyError, Mode, Outcome};
use purga_core::definitions;
use purga_core::detect;
use purga_core::host::Host;
use purga_core::model::{Risk, Selection};
use purga_core::places::Places;
use purga_core::validator::Validator;

/// The interface the app ships with.
const BUNDLED_INTERFACE: &str = include_str!("../app/main.js");

/// The script file the window loads from a folder.
const INTERFACE_FILE: &str = "main.js";

/// The folder of the user's own interface, under the config folder.
const INTERFACE_FOLDER: &str = "app";

/// The folder of the bundled copy, under the state folder. Its name differs
/// from [`INTERFACE_FOLDER`], so a state folder set to the config folder never
/// turns the copy into the user's own interface.
const BUNDLED_FOLDER: &str = "bundled-app";

/// What the script sees of the module, checked against the registered names
/// when the app starts.
const DECLARATIONS: &str = r"
/** The report of `purga scan --json`, and each definition file that could not be loaded. */
export function scan(): Promise<{ report: unknown; warnings: string[] }>;
/** Cleans `selection`, the text of a `purga apply` selection file: what happened to each item, and the error that stopped the clean, if one did. */
export function apply(selection: string): Promise<{ outcomes: unknown[]; error: string | null }>;
";

/// The folder whose `main.js` the window loads: the config folder's `app/`
/// when the user put one there, else the bundled interface, written under the
/// state folder on each start so it always matches this build. The copy is
/// written beside it and renamed over it, so a second app starting at the same
/// time never loads half a file.
pub fn interface_root(host: &dyn Host) -> io::Result<PathBuf> {
    let places = Places::for_host(host);
    let own = places.config.join(INTERFACE_FOLDER);
    if own.join(INTERFACE_FILE).is_file() {
        return Ok(own);
    }

    let bundled = places.state.join(BUNDLED_FOLDER);
    fs::create_dir_all(&bundled)?;

    let written = bundled.join(format!("{INTERFACE_FILE}.{}", std::process::id()));
    fs::write(&written, BUNDLED_INTERFACE)?;
    fs::rename(&written, bundled.join(INTERFACE_FILE))?;

    Ok(bundled)
}

/// The module over the machine `host` makes, one host per call. Both
/// functions do their work on GPUI's background executor.
pub fn module<H: Host + Send + 'static>(host: impl Fn() -> H + Clone + 'static) -> HostModule {
    let scan_host = host.clone();

    HostModule::new("purga")
        .declarations(DECLARATIONS)
        .async_function("scan", move |_| {
            let host = scan_host();

            Ok(async move { scan(&host).map(to_host).map_err(HostError::new) })
        })
        .async_function("apply", move |arguments| {
            let host = host();
            let selection = arguments.string(0)?.to_owned();

            Ok(async move {
                apply(&host, &selection)
                    .map(to_host)
                    .map_err(HostError::new)
            })
        })
}

/// Every installed definition scanned, as `purga scan --json` prints it,
/// with each held-back reason as a sentence in its `text`. A path JSON cannot
/// hold, one that is not UTF-8, fails the scan as it fails `purga scan --json`.
pub fn scan(host: &dyn Host) -> Result<Value, String> {
    let catalog = definitions::load_installed(&Places::for_host(host).config);
    let report = detect::scan(&catalog, host, &Validator::for_host(host));
    let warnings: Vec<String> = catalog.problems.iter().map(ToString::to_string).collect();

    let shown = serde_json::to_value(&report).map_err(|error| error.to_string())?;
    let mut scanned = serde_json::json!({ "report": shown, "warnings": warnings });
    for (index, held) in report.not_cleaned.iter().enumerate() {
        let pointer = format!("/report/not_cleaned/{index}/reason");
        say(scanned.pointer_mut(&pointer), &held.reason);
    }

    Ok(scanned)
}

/// The items of `selection`, the JSON text of a selection file, that a fresh
/// scan still offers, cleaned. A clean that needs `sudo` is refused, since the
/// app has no terminal to ask for the password in, and so is one with an
/// `unsafe` or `protected` target, which the window leaves to `purga apply`
/// even when a definition changed after its scan. When the operations log
/// fails partway, what was already cleaned comes back with the error, as
/// `purga apply` prints it.
pub fn apply(host: &dyn Host, selection: &str) -> Result<Value, String> {
    let selection: Selection =
        serde_json::from_str(selection).map_err(|error| error.to_string())?;

    let catalog = definitions::load_installed(&Places::for_host(host).config);
    let plan = apply::plan(&selection, &catalog, host).map_err(|error| error.to_string())?;
    if plan.needs_elevation() {
        return Err(String::from(
            "this clean needs `sudo`; run it with `purga apply` in a terminal",
        ));
    }

    if plan.offers(Risk::Unsafe) || plan.offers(Risk::Protected) {
        return Err(String::from(
            "this clean has an `unsafe` or `protected` target; run it with `purga apply` in a terminal",
        ));
    }

    let (report, error) = match plan.run(Mode::Apply) {
        Ok(report) => (report, None),
        Err(error) => {
            let message = error.to_string();
            let ApplyError::Log { report, .. } = error else {
                return Err(message);
            };

            (report, Some(message))
        }
    };

    let mut applied = serde_json::json!({ "outcomes": &report.outcomes, "error": error });
    for (index, item) in report.outcomes.iter().enumerate() {
        if let Outcome::Refused { refusal } = &item.outcome {
            let pointer = format!("/outcomes/{index}/outcome/refusal");
            say(applied.pointer_mut(&pointer), refusal);
        }
    }

    Ok(applied)
}

/// Puts the sentence `purga` prints for a reason under its `text`, which the
/// JSON leaves out, so the window words it as the terminal does.
fn say(reason: Option<&mut Value>, sentence: &impl ToString) {
    if let Some(Value::Object(fields)) = reason {
        fields.insert(String::from("text"), Value::String(sentence.to_string()));
    }
}

/// A JSON value as the script receives it.
fn to_host(value: Value) -> HostValue {
    match value {
        Value::Null => HostValue::Null,
        Value::Bool(flag) => HostValue::Bool(flag),
        Value::Number(number) => HostValue::Number(number.as_f64().unwrap_or_default()),
        Value::String(text) => HostValue::Str(text),
        Value::Array(values) => HostValue::Array(values.into_iter().map(to_host).collect()),
        Value::Object(fields) => HostValue::Object(
            fields
                .into_iter()
                .map(|(name, field)| (name, to_host(field)))
                .collect(),
        ),
    }
}
