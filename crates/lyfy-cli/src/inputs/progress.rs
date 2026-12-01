//! Terminal feedback only. Never writes findings to stdout.
use super::{
    live_progress::{Indicator, Terminal},
    presentation,
};
use lyfy::{CheckStatus, Observation};
use std::io::{self, IsTerminal, Write};

fn interactive(mode: &str) -> bool {
    mode == "auto"
        && io::stderr().is_terminal()
        && std::env::var("TERM").is_ok_and(|term| term != "dumb")
}

pub struct Lint {
    terminal: Option<Terminal>,
    plain: bool,
    stage: &'static str,
    access_notice: bool,
}
impl Lint {
    pub fn new(mode: &str) -> Self {
        let interactive = interactive(mode);
        Self {
            terminal: interactive.then(Terminal::new),
            plain: mode != "never" && !interactive,
            stage: "",
            access_notice: false,
        }
    }
    pub fn observe(&mut self, event: Observation<'_>) {
        match event {
            Observation::CheckStarted(id) => {
                self.stage = id.name();
                if let Some(terminal) = &self.terminal {
                    terminal.show(self.stage, Indicator::Spinner);
                } else if self.plain {
                    let _ = writeln!(io::stderr().lock(), "lyfy: checking {}...", self.stage);
                }
            }
            Observation::CheckFinished {
                id,
                status,
                elapsed,
            } => {
                let complete = status == CheckStatus::Complete;
                let result = if complete { "done" } else { "incomplete" };
                if let Some(terminal) = &self.terminal {
                    terminal.clear();
                    let style = if complete {
                        console::Style::new().green()
                    } else {
                        console::Style::new().yellow()
                    };
                    let _ = writeln!(
                        io::stderr().lock(),
                        "  {}  {} ({:.1}s)",
                        style
                            .force_styling(presentation::terminal_color(&io::stderr()))
                            .apply_to(format_args!("{result:>10}")),
                        id.name(),
                        elapsed.as_secs_f64()
                    );
                } else if self.plain {
                    let _ = writeln!(
                        io::stderr().lock(),
                        "lyfy: {result} {} ({:.1}s)",
                        id.name(),
                        elapsed.as_secs_f64()
                    );
                }
            }
            Observation::Progress { completed, total } => {
                if let Some(terminal) = &self.terminal {
                    terminal.update(Indicator::Packages { completed, total });
                } else if self.plain && (completed % 100 == 0 || completed == total) {
                    let _ = writeln!(
                        io::stderr().lock(),
                        "lyfy: {}: {completed}/{total} packages",
                        self.stage
                    );
                }
            }
            Observation::AccessDenied(_) if !self.access_notice => {
                self.access_notice = true;
                self.notice(
                    "limited access; scan continues. Full coverage requires lyfy lint --elevate.",
                );
            }
            Observation::Diagnostic(diagnostic) => self.notice(&format!(
                "incomplete: {}",
                presentation::safe(&diagnostic.detail)
            )),
            Observation::Skipped(reason) if self.plain => {
                let _ = writeln!(
                    io::stderr().lock(),
                    "lyfy: skipped: {}",
                    presentation::safe(reason)
                );
            }
            _ => {}
        }
    }
    fn notice(&self, text: &str) {
        if let Some(terminal) = &self.terminal {
            terminal.println(format_args!("lyfy: {text}"));
        } else if self.plain {
            let _ = writeln!(io::stderr().lock(), "lyfy: {text}");
        }
    }
    pub fn finish(&mut self) {
        self.terminal = None;
    }
}
pub struct Save {
    terminal: Option<Terminal>,
    plain: bool,
    entries: usize,
}

impl Save {
    pub fn new(mode: &str) -> Self {
        let interactive = interactive(mode);
        Self {
            terminal: interactive.then(Terminal::new),
            plain: mode != "never" && !interactive,
            entries: 0,
        }
    }

    pub fn observe(&mut self, event: Observation<'_>) {
        match event {
            Observation::SaveStage(stage) => {
                if let Some(terminal) = &self.terminal {
                    terminal.show(stage, Indicator::Entries(self.entries));
                } else if self.plain {
                    let _ = writeln!(
                        io::stderr().lock(),
                        "lyfy: {stage} ({} entries)",
                        self.entries
                    );
                }
            }
            Observation::SaveProgress { entries } => {
                self.entries = entries;
                if let Some(terminal) = &self.terminal {
                    terminal.update(Indicator::Entries(entries));
                } else if self.plain && entries % 100 == 0 {
                    let _ = writeln!(io::stderr().lock(), "lyfy: captured {entries} entries");
                }
            }
            _ => {}
        }
    }
}
