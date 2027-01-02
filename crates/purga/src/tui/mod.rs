//! The interactive tree: scan, check, review, clean.

pub mod app;
pub mod keys;
pub mod view;

use std::cell::RefCell;
use std::io::{self, Write};
use std::ops::ControlFlow;
use std::time::{Duration, Instant};

use purga_core::apply::{self, ApplyError, ApplyReport, Mode, Outcome};
use purga_core::detect::{self, ScanProgress};
use purga_core::host::{Host, ToolError};
use purga_core::model::Selection;
use purga_core::places::Places;
use purga_core::validator::Validator;
use ratatui::backend::Backend;
use ratatui::crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind,
};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{self, EnterAlternateScreen};
use ratatui::{DefaultTerminal, Frame, Terminal};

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

/// Load the definitions and `config.yaml` afresh and scan with them, so a
/// file edited while the tree is open counts on the next scan; a refused
/// `config.yaml` leaves the default keys and says why. `show` is called
/// before each definition is read; once it fails it is not called again and
/// the scan goes on, since the tree drawn next returns the error of a
/// terminal that stays broken.
pub fn scan(
    host: &dyn Host,
    show: &mut dyn FnMut(ScanProgress<'_>) -> io::Result<()>,
) -> io::Result<App> {
    let catalog = cli::load_catalog(host).map_err(io::Error::other)?;

    let mut drawing = true;
    let report = detect::scan_with(
        &catalog,
        host,
        &Validator::for_host(host),
        &mut |progress| {
            if drawing {
                drawing = show(progress).is_ok();
            }
        },
    );

    let keys = Keymap::load(&Places::for_host(host).config.join("config.yaml"));

    Ok(App::new(report).with_keys(keys))
}

/// A fresh [`scan`] shown in the order `previous` was sorted by, with its
/// keys when `config.yaml` can't be used.
pub fn rescan(
    host: &dyn Host,
    previous: &App,
    show: &mut dyn FnMut(ScanProgress<'_>) -> io::Result<()>,
) -> io::Result<App> {
    let mut app = scan(host, show)?;
    app.order = previous.order;

    if app.keys_problem.is_some() {
        app.keys = previous.keys.clone();
    }

    Ok(app)
}

impl Session<'_> {
    fn run(&mut self) -> io::Result<()> {
        let mut app = self.scanning(scan)?;
        let mut draw = true;

        loop {
            if draw {
                self.terminal.draw(|frame| view::draw(frame, &mut app))?;
            }

            let request = app.event(event::read()?, Instant::now());
            draw = request != Request::Unchanged;

            match request {
                Request::Nothing | Request::Unchanged => {}
                Request::Quit => return Ok(()),
                Request::Rescan => app = self.scanning(|host, show| rescan(host, &app, show))?,
                Request::Apply(selection) => self.clean(&mut app, &selection)?,
            }
        }
    }

    /// Run `scan` behind a message, then behind the definition it reads and
    /// a bar.
    fn scanning(
        &mut self,
        scan: impl FnOnce(
            &dyn Host,
            &mut dyn FnMut(ScanProgress<'_>) -> io::Result<()>,
        ) -> io::Result<App>,
    ) -> io::Result<App> {
        self.terminal
            .draw(|frame| view::draw_message(frame, "Scanning…"))?;

        scan(self.host, &mut |progress| {
            draw_or_clear(self.terminal, |frame| view::draw_scan(frame, progress))
        })
    }

    /// Apply `selection` behind a message, drawing each item as it starts and
    /// stopping before it on a key [`App::stops`] takes, then drop the keys
    /// typed while the last item ran, so none of them dismisses the result,
    /// even when reading them fails.
    fn clean(&mut self, app: &mut App, selection: &Selection) -> io::Result<()> {
        let message = format!("Cleaning {}…", count(selection.items.len(), "item"));
        self.terminal
            .draw(|frame| view::draw_message(frame, &message))?;

        let terminal = RefCell::new(&mut *self.terminal);
        let run = clean(
            selection,
            self.host,
            &mut || validate_sudo(&mut terminal.borrow_mut(), self.host, &message),
            &mut |run| {
                let drawn = draw_or_clear(&mut terminal.borrow_mut(), |frame| {
                    view::draw_clean(frame, run, &app.keys);
                });

                stop_or_drawn(drawn, || stop_typed(app))
            },
        )?;

        app.screen = Screen::Clean(run);

        while matches!(event::poll(Duration::ZERO), Ok(true)) && event::read().is_ok() {}

        Ok(())
    }
}

/// Stops the run when `stop_typed` reads a stop key, even when this draw
/// failed; otherwise returns the error of the key read, then of `drawn`, or
/// goes on.
pub fn stop_or_drawn(
    drawn: io::Result<()>,
    stop_typed: impl FnOnce() -> io::Result<bool>,
) -> io::Result<ControlFlow<()>> {
    if stop_typed()? {
        return Ok(ControlFlow::Break(()));
    }

    drawn.map(|()| ControlFlow::Continue(()))
}

/// Whether a key [`App::stops`] takes was typed since the last look; every
/// other key is dropped.
fn stop_typed(app: &App) -> io::Result<bool> {
    while event::poll(Duration::ZERO)? {
        if let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
            && app.stops(key)
        {
            return Ok(true);
        }
    }

    Ok(false)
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
        "purga: a checked item runs under sudo, which may ask for your password"
    )?;

    let validated = host.validate_sudo();

    terminal::enable_raw_mode()?;
    execute!(io::stdout(), EnterAlternateScreen, EnableMouseCapture)?;
    terminal.clear()?;
    terminal.draw(|frame| view::draw_message(frame, message))?;

    Ok(validated)
}

/// Draws `render`; a failed draw drops its half written frame and clears the
/// screen, so the next draw paints every cell. On a failed backend write
/// ratatui returns before it swaps the buffers, so the next frame would be
/// drawn over the failed one.
/// <https://github.com/ratatui/ratatui/blob/e665c36cb14752a61cd777fbd06dbef8474f2add/ratatui-core/src/terminal/render.rs#L294-L305>
pub fn draw_or_clear<B: Backend<Error = io::Error>>(
    terminal: &mut Terminal<B>,
    render: impl FnOnce(&mut Frame),
) -> io::Result<()> {
    terminal.draw(render).map(drop).or_else(|error| {
        terminal.current_buffer_mut().reset();

        terminal.clear().and(Err(error))
    })
}

/// Cleans `selection` against the definitions as they are now, as
/// `purga apply` does, so a definition edited since the scan refuses what it
/// no longer offers, and passes `show` the run before each item, stopping
/// there when it breaks; a refusal of the whole run, or that stop, is
/// returned in `stopped`. After a failed `show` the run goes on undrawn and
/// is still returned, since the result screen drawn next returns the error
/// of a terminal that stays broken.
pub fn clean(
    selection: &Selection,
    host: &dyn Host,
    validate_sudo: &mut dyn FnMut() -> io::Result<Result<(), ToolError>>,
    show: &mut dyn FnMut(&CleanRun) -> io::Result<ControlFlow<()>>,
) -> io::Result<CleanRun> {
    let total = selection.items.len();
    let unchanged = |message: String| {
        Ok(CleanRun {
            finished: Vec::new(),
            now: None,
            stopped: Some(message),
            total,
        })
    };

    let catalog = cli::load_catalog(host).map_err(io::Error::other)?;
    let plan = match apply::plan(selection, &catalog, host) {
        Ok(plan) => plan,
        Err(error) => return unchanged(format!("nothing was changed: {error}")),
    };

    if plan.needs_elevation()
        && let Err(error) = validate_sudo()?
    {
        return unchanged(match error {
            ToolError::Status(_) => {
                String::from("sudo did not give permission, so nothing was cleaned.")
            }
            other => format!("sudo could not run, so nothing was cleaned: {other}"),
        });
    }

    let mut drawing = true;
    let mut stop = false;
    let result = plan.run_with(Mode::Apply, &mut |finished, next| {
        if drawing {
            match show(&CleanRun {
                finished: finished.to_vec(),
                now: Some(next.clone()),
                stopped: None,
                total,
            }) {
                Ok(flow) => stop = flow.is_break(),
                Err(_) => drawing = false,
            }
        }

        if stop {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    });

    let run = match result {
        Ok(report) => CleanRun {
            stopped: stop.then(|| stop_message(&report)),
            finished: report.outcomes,
            now: None,
            total,
        },
        Err(error) => {
            let finished = match &error {
                ApplyError::Log { report, .. } => report.outcomes.clone(),
                ApplyError::Schema(_) | ApplyError::Home { .. } => Vec::new(),
            };

            CleanRun {
                finished,
                now: None,
                stopped: Some(format!("the run stopped: {error}")),
                total,
            }
        }
    };

    Ok(run)
}

fn stop_message(report: &ApplyReport) -> String {
    let untouched = report
        .outcomes
        .iter()
        .filter(|item| item.outcome == Outcome::Untouched)
        .count();

    format!(
        "you stopped the run: {} untouched",
        count(untouched, "item")
    )
}
