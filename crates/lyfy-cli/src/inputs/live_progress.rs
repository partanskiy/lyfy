use super::{presentation, signals};
use console::{Style, Term, measure_text_width, truncate_str};
use std::{
    fmt,
    io::{self, Write},
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const TICK: Duration = Duration::from_millis(80);
const MAX_WIDTH: usize = 76;
const CLEAR: &str = "\r\x1b[J";
const SPINNER: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

#[derive(Clone, Copy)]
pub(super) enum Indicator {
    Spinner,
    Entries(usize),
    Packages { completed: usize, total: usize },
}

pub(super) struct Terminal {
    screen: Arc<Mutex<Screen>>,
    ticker: Option<JoinHandle<()>>,
}

struct Screen {
    frame: Option<Frame>,
    color: bool,
    closed: bool,
}

struct Frame {
    stage: &'static str,
    indicator: Indicator,
    started: Instant,
}

impl Terminal {
    pub(super) fn new() -> Self {
        let screen = Arc::new(Mutex::new(Screen {
            frame: None,
            color: presentation::terminal_color(&io::stderr()),
            closed: false,
        }));
        let exit_screen = Arc::downgrade(&screen);
        signals::clear_progress_on_exit(move || {
            if let Some(screen) = exit_screen.upgrade() {
                let mut screen = screen.lock().unwrap();
                screen.closed = true;
                screen.clear();
            }
        });
        let ticker_screen = Arc::clone(&screen);
        let ticker = thread::spawn(move || {
            loop {
                thread::park_timeout(TICK);
                let screen = ticker_screen.lock().unwrap();
                if screen.closed {
                    break;
                }
                screen.draw();
            }
        });
        Self {
            screen,
            ticker: Some(ticker),
        }
    }

    pub(super) fn show(&self, stage: &'static str, indicator: Indicator) {
        let mut screen = self.screen.lock().unwrap();
        if screen.closed {
            return;
        }
        let started = screen
            .frame
            .as_ref()
            .map_or_else(Instant::now, |f| f.started);
        screen.frame = Some(Frame {
            stage,
            indicator,
            started,
        });
        screen.draw();
    }

    pub(super) fn update(&self, indicator: Indicator) {
        if let Some(frame) = &mut self.screen.lock().unwrap().frame {
            frame.indicator = indicator;
        }
    }

    pub(super) fn clear(&self) {
        self.screen.lock().unwrap().clear();
    }

    pub(super) fn println(&self, message: fmt::Arguments<'_>) {
        let screen = self.screen.lock().unwrap();
        let mut output = io::stderr().lock();
        if screen.frame.is_some() {
            let _ = write!(output, "{CLEAR}");
        }
        let _ = writeln!(output, "{message}");
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        {
            let mut screen = self.screen.lock().unwrap();
            screen.closed = true;
            screen.clear();
        }
        if let Some(ticker) = self.ticker.take() {
            ticker.thread().unpark();
            let _ = ticker.join();
        }
    }
}

impl Screen {
    fn draw(&self) {
        let Some(frame) = &self.frame else {
            return;
        };
        let width = usize::from(Term::stderr().size().1.saturating_sub(1)).min(MAX_WIDTH);
        let line = render(
            frame.stage,
            frame.indicator,
            frame.started.elapsed(),
            width,
            self.color,
        );
        // Keep the cursor at the start of the transient line. A resize may reflow
        // its tail below that anchor, so erase to the end of the screen next time.
        // Save/restore also protects against wrapping if the width changes mid-write.
        let frame = format!("{CLEAR}\x1b7\x1b[?7l{line}\x1b8");
        let _ = io::stderr().lock().write_all(frame.as_bytes());
    }

    fn clear(&mut self) {
        if self.frame.take().is_some() {
            let _ = write!(io::stderr().lock(), "{CLEAR}");
        }
    }
}

fn render(
    stage: &str,
    indicator: Indicator,
    elapsed: Duration,
    width: usize,
    color: bool,
) -> String {
    let accent = Style::new().cyan().force_styling(color);
    let muted = Style::new().dim().force_styling(color);
    let tick = (elapsed.as_millis() / TICK.as_millis()) % SPINNER.len() as u128;
    let seconds = elapsed.as_secs();
    let clock = format!("{:02}:{:02}", seconds / 60, seconds % 60);
    let counter = match indicator {
        Indicator::Spinner => String::new(),
        Indicator::Entries(entries) => format!(" {entries} entries"),
        Indicator::Packages { completed, total } => format!(" {completed}/{total}"),
    };
    let reserved = 4 + clock.len() + counter.len();
    if width <= reserved {
        return truncate_str(counter.trim_start(), width, "").into_owned();
    }
    let available = width - reserved;
    let track = match indicator {
        Indicator::Packages { completed, total } => {
            let cells = available
                .saturating_sub(measure_text_width(stage) + 2)
                .min(16);
            (cells >= 6).then_some((cells, completed, total))
        }
        _ => None,
    };
    let stage_width = track.map_or(available, |(cells, _, _)| available - cells - 2);
    let label = truncate_str(stage, stage_width, "");
    let track = track.map_or_else(String::new, |(cells, completed, total)| {
        let filled = (completed.saturating_mul(cells) / total.max(1)).min(cells);
        format!(
            "  {}{}",
            accent.apply_to("#".repeat(filled)),
            muted.apply_to(".".repeat(cells - filled))
        )
    });
    format!(
        " {} {} {label}{track}{}",
        accent.apply_to(SPINNER[tick as usize]),
        muted.apply_to(clock),
        muted.apply_to(counter)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_frames_keep_the_counter_on_one_line() {
        let elapsed = Duration::from_secs(2 * 60 + 4);
        for width in [24, 31, 45, MAX_WIDTH] {
            for (indicator, count) in [
                (Indicator::Entries(1432), "1432 entries"),
                (
                    Indicator::Packages {
                        completed: 186,
                        total: 1305,
                    },
                    "186/1305",
                ),
            ] {
                let line = render(
                    "libalpm package files and mtree",
                    indicator,
                    elapsed,
                    width,
                    true,
                );
                assert!(measure_text_width(&line) <= width);
                assert!(!line.contains('\n'));
                assert!(console::strip_ansi_codes(&line).ends_with(count));
            }
        }
    }
}
