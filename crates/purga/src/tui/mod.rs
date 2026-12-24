//! The interactive tree: scan, check, review, clean.

pub mod app;
pub mod keys;
pub mod view;

use std::io::{self, Write};
use std::time::{Duration, Instant};

use purga_core::apply::{self, ApplyError, Mode};
use purga_core::detect;
use purga_core::host::{Host, ToolError};
use purga_core::model::Selection;
use purga_core::places::Places;
use purga_core::validator::Validator;
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind,
};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{self, EnterAlternateScreen};

use self::app::{App, CleanRun, Request, Screen};
use self::keys::Keymap;
use crate::cli;
use crate::format::count;

/// Take the terminal, run until the user quits, and give it back.
pub fn run(host: &dyn Host) -> io::Result<()> {
    // `try_init` turns raw mode on before it enters the alternate screen,
    //  so a failure there would leave the shell raw.
    //  https://github.com/ratatui/ratatui/blob/e665c36cb14752a61cd777fbd06dbef8474f2add/ratatui/src/init.rs#L397-L403
    let mut terminal = ratatui::try_init().inspect_err(|_| ratatui::restore())?;

    let result = capture_mouse().and_then(|()| {
        Session {
            terminal: &mut terminal,
            host,
        }
        .run()
    });

    release_mouse();
    ratatui::restore();

    result
}

/// Take the mouse from the terminal, and give it back on a panic before
/// the panic hook `ratatui` installed restores the rest.
/// https://github.com/ratatui/ratatui/blob/e665c36cb14752a61cd777fbd06dbef8474f2add/ratatui/src/init.rs#L397-L398
fn capture_mouse() -> io::Result<()> {
    let restore = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        release_mouse();
        restore(info);
    }));

    execute!(io::stdout(), EnableMouseCapture)
}

/// Best effort: the terminal is being given back, so a failure here has
/// nowhere better to go.
fn release_mouse() {
    let _ = execute!(io::stdout(), DisableMouseCapture);
}

struct Session<'run> {
    terminal: &'run mut DefaultTerminal,
    host: &'run dyn Host,
}

/// Load the definitions and `keys.yaml` afresh and scan with them, so a
/// file edited while the tree is open counts on the next scan; a refused
/// `keys.yaml` leaves the default keys and says why.
pub fn scan(host: &dyn Host) -> App {
    let catalog = cli::load_catalog(host);
    let report = detect::scan(&catalog, host, &Validator::for_host(host));
    let problems = catalog.problems.iter().map(ToString::to_string).collect();
    let keys = Keymap::load(&Places::for_host(host).config.join("keys.yaml"));

    App::new(report, problems).with_keys(keys)
}

/// A fresh [`scan`] shown in the order `previous` was sorted by.
pub fn rescan(host: &dyn Host, previous: &App) -> App {
    let mut app = scan(host);
    app.order = previous.order;

    app
}

impl Session<'_> {
    fn run(&mut self) -> io::Result<()> {
        let mut app = self.scanning(scan)?;

        loop {
            self.terminal.draw(|frame| view::draw(frame, &mut app))?;

            let request = match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => app.handle(key),
                Event::Mouse(mouse) => app.mouse(mouse, Instant::now()),
                _ => continue,
            };

            match request {
                Request::Nothing => {}
                Request::Quit => return Ok(()),
                Request::Rescan => app = self.scanning(|host| rescan(host, &app))?,
                Request::Apply(selection) => self.clean(&mut app, &selection)?,
            }
        }
    }

    /// Run `scan` behind a message.
    fn scanning(&mut self, scan: impl FnOnce(&dyn Host) -> App) -> io::Result<App> {
        self.terminal
            .draw(|frame| view::draw_message(frame, "Scanning…"))?;

        Ok(scan(self.host))
    }

    /// Apply `selection` behind a message, then drop the keys typed while
    /// it ran, so none of them dismisses the result, even when reading them fails.
    fn clean(&mut self, app: &mut App, selection: &Selection) -> io::Result<()> {
        let message = format!("Cleaning {}…", count(selection.items.len(), "item"));
        self.terminal
            .draw(|frame| view::draw_message(frame, &message))?;

        let run = clean(selection, self.host, &mut || {
            validate_sudo(self.terminal, self.host, &message)
        })?;

        app.screen = Screen::Clean(run);

        while matches!(event::poll(Duration::ZERO), Ok(true)) && event::read().is_ok() {}

        Ok(())
    }
}

/// `sudo` asks for its password on the plain terminal, so the tree
/// steps aside while it runs and comes back showing `message`.
fn validate_sudo(
    terminal: &mut DefaultTerminal,
    host: &dyn Host,
    message: &str,
) -> io::Result<Result<(), ToolError>> {
    release_mouse();
    ratatui::try_restore()?;
    terminal.show_cursor()?;
    writeln!(
        io::stdout(),
        "purga: a checked item runs under `sudo`, which may ask for your password"
    )?;

    let validated = host.validate_sudo();

    terminal::enable_raw_mode()?;
    execute!(io::stdout(), EnterAlternateScreen, EnableMouseCapture)?;
    terminal.clear()?;
    terminal.draw(|frame| view::draw_message(frame, message))?;

    Ok(validated)
}

/// Cleans `selection` against the definitions as they are now, as
/// `purga apply` does, so a definition edited since the scan refuses what it
/// no longer offers; a refusal of the whole run is returned in `stopped`.
pub fn clean(
    selection: &Selection,
    host: &dyn Host,
    validate_sudo: &mut dyn FnMut() -> io::Result<Result<(), ToolError>>,
) -> io::Result<CleanRun> {
    let total = selection.items.len();
    let unchanged = |message: String| {
        Ok(CleanRun {
            finished: Vec::new(),
            stopped: Some(message),
            total,
        })
    };

    let catalog = cli::load_catalog(host);
    let plan = match apply::plan(selection, &catalog, host) {
        Ok(plan) => plan,
        Err(error) => return unchanged(format!("nothing was changed: {error}")),
    };

    if plan.needs_elevation()
        && let Err(error) = validate_sudo()?
    {
        return unchanged(format!(
            "`sudo` has no credential, nothing was changed: {error}"
        ));
    }

    let run = match plan.run(Mode::Apply) {
        Ok(report) => CleanRun {
            finished: report.outcomes,
            stopped: None,
            total,
        },
        Err(error) => {
            let finished = match &error {
                ApplyError::Log { report, .. } => report.outcomes.clone(),
                ApplyError::Schema(_) | ApplyError::Home { .. } => Vec::new(),
            };

            CleanRun {
                finished,
                stopped: Some(format!("the run stopped: {error}")),
                total,
            }
        }
    };

    Ok(run)
}
