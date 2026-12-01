use lyfy::{Report, Severity};
use std::fmt::Write;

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
    let status = match report.exit_code() {
        0 => "passed",
        1 => "needs attention",
        _ => "incomplete scan",
    };
    let title = format!("lyfy lint: {status}");
    let _ = writeln!(
        out,
        "{}",
        console::Style::new()
            .bold()
            .for_stdout()
            .force_styling(color)
            .apply_to(title)
    );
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
    for diagnostic in &report.diagnostics {
        let _ = writeln!(
            out,
            "INCOMPLETE [{}]: {}",
            diagnostic.check.name(),
            safe(&diagnostic.detail)
        );
        for path in &diagnostic.paths {
            let _ = writeln!(out, "  - {}", safe(path));
        }
    }
    if !report.skipped.is_empty() {
        let _ = writeln!(out, "\nSkipped or blocked checks:");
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

