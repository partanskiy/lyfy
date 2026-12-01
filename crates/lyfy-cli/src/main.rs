mod inputs;

use anyhow::{Result, ensure};
use clap::Parser;
use inputs::{
    cli::{Cli, Command},
    configuration, presentation, privileges, progress, reporting, save_privileges, signals,
};
use lyfy::Context;
use std::{io, process::ExitCode};

fn run() -> Result<u8> {
    let cli = Cli::parse();
    signals::install()?;
    if let Command::Apply {
        execution_source: Some(path),
        write,
        elevate,
    } = &cli.command
    {
        return inputs::apply_privileges::worker(path, *write, *elevate);
    }
    let apply_elevation = match &cli.command {
        Command::Apply { elevate, .. } => Some(*elevate),
        _ => None,
    };
    let capture_only = matches!(
        cli.command,
        Command::Save {
            capture_only: true,
            ..
        }
    );
    let launch = configuration::resolve(cli.options, &cli.command)?;
    if capture_only {
        use std::io::{IsTerminal, Write};
        ensure!(
            !std::io::stdout().is_terminal(),
            "capture transport requires redirected stdout"
        );
        ensure!(
            matches!(
                cli.command,
                Command::Save {
                    elevate: privileges::Elevation::Never,
                    dry_run: false,
                    ..
                }
            ),
            "capture transport requires elevate=never and cannot preview"
        );
        let context = Context::new(launch.config)?.with_access(launch.access)?;
        let mut display = progress::Save::new(&launch.progress);
        let mut error = None;
        let outcome = lyfy::execute_observed(&context, cli.command.into(), &mut |event| {
            if let lyfy::Observation::CaptureArchive(bytes) = event {
                if error.is_none()
                    && let Err(e) = std::io::stdout().lock().write_all(bytes)
                {
                    error = Some(e);
                }
            } else {
                display.observe(event);
            }
        })?;
        drop(display);
        if let Some(error) = error {
            return Err(error.into());
        }
        if let lyfy::Data::Save(result) = &outcome.data
            && !result.complete
        {
            eprintln!(
                "{}",
                presentation::save(result, presentation::terminal_color(&io::stderr()))
            );
        }
        return Ok(outcome.exit_code);
    }
    let lint = matches!(cli.command, Command::Lint { .. });
    ensure!(
        lint || launch.output_file.is_none(),
        "output_file is available for lint reports"
    );
    ensure!(
        lint || !["markdown", "sarif"].contains(&launch.format.as_str()),
        "Markdown and SARIF are lint report formats"
    );
    let elevation = match &cli.command {
        Command::Lint { elevate } => Some(*elevate),
        _ => None,
    };
    let capture = if let Command::Save { elevate, .. } = &cli.command {
        save_privileges::capture(&launch, *elevate)?
    } else {
        None
    };
    let request = cli.command.into();
    ensure!(
        launch.format == "text"
            || !launch.config.install_packages
            || !launch.config.packages_selected()
            || !matches!(request, lyfy::Request::Apply { write: true }),
        "interactive package transactions require format = text"
    );
    if lint {
        let destination = reporting::Destination::prepare(launch.output_file.as_deref())?;
        if let Some(outcome) = privileges::elevate(&launch, elevation.unwrap())? {
            if let lyfy::Data::Lint(report) = &outcome.data {
                destination.publish(&launch, report)?;
            }
            return Ok(outcome.exit_code);
        }
        let mut display = progress::Lint::new(&launch.progress);
        let context = Context::new(launch.config.clone())?.with_access(launch.access.clone())?;
        let outcome =
            lyfy::execute_observed(&context, request, &mut |event| display.observe(event))?;
        display.finish();
        if let lyfy::Data::Lint(report) = &outcome.data {
            destination.publish(&launch, report)?;
        }
        return Ok(outcome.exit_code);
    }
    let mut context = Context::new(launch.config)?.with_access(launch.access)?;
    if let Some(capture) = &capture {
        context = context.with_capture_source(capture.path().to_path_buf())?;
    }
    let outcome = if matches!(request, lyfy::Request::Save { .. }) {
        let mut display = progress::Save::new(&launch.progress);
        lyfy::execute_observed(&context, request, &mut |event| display.observe(event))?
    } else if let lyfy::Request::Apply { write } = request {
        match inputs::apply_privileges::run(&context, apply_elevation.unwrap(), write)? {
            Some(outcome) => outcome,
            None => lyfy::execute(&context, request)?,
        }
    } else {
        lyfy::execute(&context, request)?
    };
    let public = presentation::data(&outcome.data)?;
    let color = presentation::terminal_color(&io::stdout());
    let default =
        || toml::to_string_pretty(&public).or_else(|_| serde_json::to_string_pretty(&public));
    let text = match (launch.format.as_str(), &outcome.data) {
        ("text", lyfy::Data::Save(result)) => presentation::save(result, color),
        ("text", _) => presentation::plan(default()?, color),
        ("json", _) => serde_json::to_string_pretty(&public)?,
        ("yaml", _) => serde_yaml_ng::to_string(&public)?,
        _ => default()?,
    };
    println!("{text}");
    Ok(outcome.exit_code)
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            if let Some(interruption) = error.downcast_ref::<signals::Interrupted>() {
                return interruption.exit();
            }
            let label = console::Style::new()
                .bold()
                .red()
                .for_stderr()
                .force_styling(presentation::terminal_color(&io::stderr()));
            eprintln!("{}: {error:#}", label.apply_to("lyfy"));
            ExitCode::from(2)
        }
    }
}
