use console::Style;
use lyfy::{Report, Severity};
use std::{fmt::Write, io::IsTerminal};

pub fn terminal_color(stream: &impl IsTerminal) -> bool {
    stream.is_terminal()
        && std::env::var_os("NO_COLOR").is_none()
        && std::env::var("TERM").is_ok_and(|term| term != "dumb")
}

fn heading(color: bool) -> Style {
    Style::new().bold().cyan().force_styling(color)
}

fn title(command: &str, status: &str, tone: Style, color: bool) -> String {
    format!(
        "{}: {}",
        heading(color).apply_to(command),
        tone.bold().force_styling(color).apply_to(status),
    )
}

pub fn data(data: &lyfy::Data) -> serde_json::Result<serde_json::Value> {
    fn redact(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(fields) => {
                if let Some(serde_json::Value::Object(attributes)) = fields.get_mut("attributes") {
                    for value in attributes.values_mut() {
                        let bytes = value.as_array().map_or(0, Vec::len);
                        *value = serde_json::json!({"bytes":bytes,"value":"omitted"});
                    }
                }
                for value in fields.values_mut() {
                    redact(value);
                }
            }
            serde_json::Value::Array(values) => values.iter_mut().for_each(redact),
            _ => {}
        }
    }
    let mut value = serde_json::to_value(data)?;
    redact(&mut value);
    Ok(value)
}

pub fn text(report: &Report, color: bool) -> String {
    let mut out = String::new();
    let (status, tone) = match report.exit_code() {
        0 => ("passed", Style::new().green()),
        1 => ("needs attention", Style::new().yellow()),
        _ => ("incomplete scan", Style::new().red()),
    };
    let _ = writeln!(out, "{}", title("lyfy lint", status, tone, color));
    let _ = writeln!(
        out,
        "Host: {}  Target: {}",
        safe(&report.host),
        safe(&report.target)
    );
    let counts = [Severity::Error, Severity::Warning, Severity::Info].map(|severity| {
        report
            .findings
            .iter()
            .filter(|f| !f.fixed && f.severity == severity)
            .count()
    });
    let _ = writeln!(
        out,
        "{} error(s), {} warning(s), {} info; {} coverage diagnostic(s)\n",
        counts[0],
        counts[1],
        counts[2],
        report.diagnostics.len()
    );
    for severity in [Severity::Error, Severity::Warning, Severity::Info] {
        for finding in report.findings.iter().filter(|f| f.severity == severity) {
            let rule = finding.rule.spec();
            let label = format!(
                "{} [{}]{}",
                severity,
                finding.rule,
                if finding.fixed { " (fixed)" } else { "" }
            );
            let style = match severity {
                Severity::Error => console::Style::new().red(),
                Severity::Warning => console::Style::new().yellow(),
                Severity::Info => console::Style::new().cyan(),
            };
            let _ = writeln!(
                out,
                "{}: {}",
                style
                    .bold()
                    .for_stdout()
                    .force_styling(color)
                    .apply_to(label),
                rule.description
            );
            let _ = writeln!(out, "  {}", safe(&finding.detail));
            for path in &finding.paths {
                let _ = writeln!(out, "  - {}", safe(path));
            }
            for evidence in &finding.evidence {
                let _ = writeln!(
                    out,
                    "    {} ({}): {:?}{}",
                    safe(&evidence.path),
                    safe(&evidence.package),
                    evidence.differences,
                    if evidence.backup_configuration {
                        " [backup configuration; edits may be intentional]"
                    } else {
                        ""
                    }
                );
            }
            let _ = writeln!(
                out,
                "  Category: {:?}. Action: {}",
                rule.category, rule.remedy
            );
            let _ = writeln!(
                out,
                "  fmt: {}\n",
                if finding.fix.is_some() {
                    "automatic action available; conditions rechecked before write"
                } else {
                    "manual review required"
                }
            );
        }
    }
    let incomplete = Style::new().bold().yellow().force_styling(color);
    for diagnostic in &report.diagnostics {
        let _ = writeln!(
            out,
            "{} [{}]: {}",
            incomplete.apply_to("INCOMPLETE"),
            diagnostic.check.name(),
            safe(&diagnostic.detail)
        );
        for path in &diagnostic.paths {
            let _ = writeln!(out, "  - {}", safe(path));
        }
    }
    if !report.skipped.is_empty() {
        let _ = writeln!(
            out,
            "\n{}",
            heading(color).apply_to("Skipped or blocked checks:")
        );
        for reason in &report.skipped {
            let _ = writeln!(out, "  - {}", safe(reason));
        }
    }
    let _ = writeln!(
        out,
        "\nChecks: {} completed, {} incomplete/blocked. Fail threshold: {}.",
        report
            .checks
            .iter()
            .filter(|check| check.status == lyfy::CheckStatus::Complete)
            .count(),
        report
            .checks
            .iter()
            .filter(|check| matches!(
                check.status,
                lyfy::CheckStatus::Incomplete | lyfy::CheckStatus::Blocked
            ))
            .count(),
        report.fail_on
    );
    out
}

// Escape controls from filenames and external tools without losing Unicode names.
pub fn safe(text: &str) -> String {
    text.chars()
        .flat_map(|ch| {
            if ch.is_control() {
                ch.escape_default().collect::<Vec<_>>()
            } else {
                vec![ch]
            }
        })
        .collect()
}

pub fn save(result: &lyfy::Saved, color: bool) -> String {
    let (status, tone) = if !result.complete && !result.created {
        (
            "incomplete capture; no snapshot published",
            Style::new().red(),
        )
    } else if !result.complete {
        ("saved with diagnostics", Style::new().yellow())
    } else if result.dry_run {
        ("preview", Style::new().cyan())
    } else if result.created {
        ("saved", Style::new().green())
    } else {
        ("unchanged", Style::new())
    };
    let mut out = format!(
        "{}\nHost: {}\n",
        title("lyfy save", status, tone, color),
        safe(&result.host)
    );
    if let Some(snapshot) = &result.snapshot {
        let label = if result.dry_run {
            "Previous snapshot"
        } else {
            "Snapshot"
        };
        let _ = writeln!(out, "{label}: {}", safe(snapshot));
    }
    let _ = writeln!(
        out,
        "{} entries; {} added, {} modified, {} deleted",
        result.entries, result.added, result.modified, result.deletions
    );
    for file in &result.files {
        let (mark, tone) = match file.kind {
            lyfy::SaveChangeKind::Added => ('+', Style::new().green()),
            lyfy::SaveChangeKind::Modified => ('~', Style::new().yellow()),
            lyfy::SaveChangeKind::Deleted => ('-', Style::new().red()),
        };
        let fields = if file.fields.is_empty() {
            String::new()
        } else {
            format!(" ({})", file.fields.join(", "))
        };
        let _ = writeln!(
            out,
            "{} {}{fields}",
            tone.bold().force_styling(color).apply_to(mark),
            safe(&file.key)
        );
    }
    if result.packages_changed {
        let _ = writeln!(out, "Package inventory changed.");
    }
    let caution = Style::new().bold().yellow().force_styling(color);
    if !result.coverage.is_empty() {
        let count = |status| {
            result
                .coverage
                .iter()
                .filter(|item| item.status == status)
                .count()
        };
        let _ = writeln!(
            out,
            "Recovery coverage: {} accounted, {} excluded, {} unresolved",
            count(lyfy::CoverageStatus::Accounted),
            count(lyfy::CoverageStatus::Excluded),
            count(lyfy::CoverageStatus::Unresolved)
        );
        for item in result
            .coverage
            .iter()
            .filter(|item| item.status == lyfy::CoverageStatus::Unresolved)
        {
            let _ = writeln!(
                out,
                "{} {}: {}",
                caution.apply_to("UNRESOLVED"),
                safe(&item.key),
                safe(&item.reason)
            );
        }
    }
    for diagnostic in &result.diagnostics {
        let _ = writeln!(
            out,
            "{} {}: {}",
            caution.apply_to("INCOMPLETE"),
            safe(&diagnostic.path),
            safe(&diagnostic.detail)
        );
    }
    for mount in &result.mounts {
        let mount_heading = format!("Mount {} at {}", safe(&mount.name), safe(&mount.path));
        let _ = writeln!(out, "\n{}", heading(color).apply_to(mount_heading));
        if let Some(result) = &mount.result {
            out.push_str(&save(result, color));
        }
        if let Some(error) = &mount.error {
            let failure = Style::new().bold().red().force_styling(color);
            let _ = writeln!(out, "{}: {}", failure.apply_to("FAILED"), safe(error));
        }
    }
    if let Some(path) = &result.manifest {
        let _ = writeln!(
            out,
            "Confirmed generations: {}",
            safe(&path.to_string_lossy())
        );
    }
    if let Some(path) = &result.exported {
        let _ = writeln!(out, "Export: {}", safe(&path.to_string_lossy()));
    }
    for replica in &result.replicas {
        let _ = writeln!(
            out,
            "Replica {}: {:?}",
            safe(&replica.backend),
            replica.status
        );
        if let Some(error) = &replica.error {
            let _ = writeln!(out, "  {}", safe(error));
        }
    }
    if result.dry_run {
        let _ = writeln!(
            out,
            "Preview complete; run lyfy save to publish the current state."
        );
    }
    out
}

// Enhance the existing human-readable plan without changing its serialization.
pub fn plan(text: String, color: bool) -> String {
    if !color {
        return text;
    }

    let section = heading(true);
    let attention = Style::new().bold().yellow().force_styling(true);
    let json = text.starts_with('{');
    let mut rendered = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches('\n');
        let field = body.trim_start();
        let style = if json {
            match field
                .strip_prefix('"')
                .and_then(|text| text.split_once("\": "))
            {
                Some(("conflict", value)) if value.trim_end_matches(',') != "null" => {
                    Some(&attention)
                }
                Some((
                    "plan" | "report" | "changes" | "dependencies" | "diagnostics" | "coverage",
                    _,
                )) => Some(&section),
                _ => None,
            }
        } else if field.starts_with("conflict = ") {
            Some(&attention)
        } else if field.starts_with('[') && field.ends_with(']') {
            Some(&section)
        } else {
            None
        };
        if let Some(style) = style {
            let _ = write!(rendered, "{}{}", style.apply_to(body), &line[body.len()..]);
        } else {
            rendered.push_str(line);
        }
    }
    rendered
}
#[cfg(test)]
mod tests {
    #[test]
    fn filesystem_text_cannot_inject_terminal_controls() {
        assert_eq!(super::safe("имя\n\u{1b}[2J"), "имя\\n\\u{1b}[2J");
    }

    #[test]
    fn plan_highlighting_preserves_the_serialized_result() {
        for plan in [
            "[plan]\nchanges = []\n",
            "{\n  \"plan\": {\n    \"changes\": [],\n    \"conflict\": \"review\"\n  }\n}",
        ] {
            let styled = super::plan(plan.to_owned(), true);
            assert_ne!(styled, plan);
            assert_eq!(console::strip_ansi_codes(&styled), plan);
        }
    }
}
