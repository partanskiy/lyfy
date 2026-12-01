//! Terminal feedback only. Never writes findings to stdout.
use super::presentation::safe;
use indicatif::{MultiProgress, ProgressBar, ProgressState, ProgressStyle};
use lyfy::{CheckStatus, Observation};
use std::{
    io::{self, IsTerminal, Write},
    time::Duration,
};

const TICK: Duration = Duration::from_millis(80);
const SPINNER: &str = " {spinner:.cyan} {clock:.dim} {wide_msg}";
const COUNTED: &str =
    " {spinner:.cyan} {clock:.dim} {wide_msg}\n   {wide_bar:.cyan/dim}  {pos}/{len}";
const CAPTURE: &str = " {spinner:.cyan} {clock:.dim} {wide_msg} {prefix:.dim}";

fn interactive(mode: &str) -> bool {
    mode == "auto"
        && io::stderr().is_terminal()
        && std::env::var("TERM").is_ok_and(|term| term != "dumb")
}

fn spinner(template: &str) -> ProgressStyle {
    ProgressStyle::with_template(template)
        .unwrap()
        .with_key(
            "clock",
            |state: &ProgressState, out: &mut dyn std::fmt::Write| {
                let seconds = state.elapsed().as_secs();
                let _ = write!(out, "{:02}:{:02}", seconds / 60, seconds % 60);
            },
        )
        .tick_strings(&["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏", " "])
}

pub struct Lint {
    terminal: Option<MultiProgress>,
    active: Option<ProgressBar>,
    plain: bool,
    stage: &'static str,
    access_notice: bool,
}
impl Lint {
    pub fn new(mode: &str) -> Self {
        let interactive = interactive(mode);
        Self {
            terminal: interactive.then(MultiProgress::new),
            active: None,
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
                    let bar = terminal.add(
                        ProgressBar::new_spinner()
                            .with_style(spinner(SPINNER))
                            .with_message(self.stage),
                    );
                    bar.enable_steady_tick(TICK);
                    self.active = Some(bar);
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
                if let (Some(terminal), Some(bar)) = (&self.terminal, self.active.take()) {
                    bar.finish_and_clear();
                    let style = if complete {
                        console::Style::new().green()
                    } else {
                        console::Style::new().yellow()
                    };
                    let _ = terminal.println(format!(
                        "  {}  {} ({:.1}s)",
                        style.for_stderr().apply_to(format_args!("{result:>10}")),
                        id.name(),
                        elapsed.as_secs_f64()
                    ));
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
                if let Some(bar) = &self.active {
                    if bar.length().is_none() {
                        bar.set_style(spinner(COUNTED).progress_chars("=>."));
                    }
                    bar.update(|state| {
                        state.set_len(total as u64);
                        state.set_pos(completed as u64);
                    });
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
            Observation::Diagnostic(diagnostic) => {
                self.notice(&format!("incomplete: {}", safe(&diagnostic.detail)))
            }
            Observation::Skipped(reason) if self.plain => {
                let _ = writeln!(io::stderr().lock(), "lyfy: skipped: {}", safe(reason));
            }
            _ => {}
        }
    }
    fn notice(&self, text: &str) {
        if let Some(terminal) = &self.terminal {
            let _ = terminal.println(format!("lyfy: {text}"));
        } else if self.plain {
            let _ = writeln!(io::stderr().lock(), "lyfy: {text}");
        }
    }
    pub fn finish(&mut self) {
        if let Some(bar) = self.active.take() {
            bar.finish_and_clear();
        }
        if let Some(terminal) = &self.terminal {
            let _ = terminal.clear();
        }
    }
}
impl Drop for Lint {
    fn drop(&mut self) {
        self.finish();
    }
}
pub struct Save {
    bar: Option<ProgressBar>,
    plain: bool,
    entries: usize,
}

impl Save {
    pub fn new(mode: &str) -> Self {
        let interactive = interactive(mode);
        let bar = interactive.then(|| {
            ProgressBar::new_spinner()
                .with_style(spinner(CAPTURE))
                .with_prefix("0 entries")
        });
        Self {
            bar,
            plain: mode != "never" && !interactive,
            entries: 0,
        }
    }

    pub fn observe(&mut self, event: Observation<'_>) {
        match event {
            Observation::SaveStage(stage) => {
                if let Some(bar) = &self.bar {
                    let first_stage = bar.message().is_empty();
                    bar.set_message(stage);
                    if first_stage {
                        bar.enable_steady_tick(TICK);
                    }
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
                if let Some(bar) = &self.bar {
                    bar.set_prefix(format!("{entries} entries"));
                } else if self.plain && entries % 100 == 0 {
                    let _ = writeln!(io::stderr().lock(), "lyfy: captured {entries} entries");
                }
            }
            _ => {}
        }
    }
}

impl Drop for Save {
    fn drop(&mut self) {
        if let Some(bar) = &self.bar {
            bar.finish_and_clear();
        }
    }
}
