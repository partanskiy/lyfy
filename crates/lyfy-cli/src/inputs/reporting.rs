//! Report encodings and file ownership are launch concerns, never core services.
use super::{configuration::Launch, presentation, sarif, signals};
use anyhow::{Context, Result, ensure};
use lyfy::{Report, RuleId, RuleSpec, Severity};
use serde::Serialize;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
#[derive(Serialize)]
struct Document<'a> {
    tool: Tool,
    summary: Summary,
    rules: Vec<RuleSpec>,
    #[serde(flatten)]
    report: &'a Report,
}
#[derive(Serialize)]
struct Tool {
    name: &'static str,
    version: &'static str,
}
#[derive(Serialize)]
struct Summary {
    complete: bool,
    exit_code: u8,
    errors: usize,
    warnings: usize,
    info: usize,
    fixed: usize,
}
fn document(report: &Report) -> Document<'_> {
    let count = |severity| {
        report
            .findings
            .iter()
            .filter(|f| !f.fixed && f.severity == severity)
            .count()
    };
    Document {
        tool: Tool {
            name: "lyfy",
            version: VERSION,
        },
        summary: Summary {
            complete: report.complete(),
            exit_code: report.exit_code(),
            errors: count(Severity::Error),
            warnings: count(Severity::Warning),
            info: count(Severity::Info),
            fixed: report.findings.iter().filter(|f| f.fixed).count(),
        },
        rules: RuleId::ALL.iter().map(|id| id.spec()).collect(),
        report,
    }
}
pub fn encode(report: &Report, format: &str, color: bool) -> Result<String> {
    let document = document(report);
    Ok(match format {
        "text" => presentation::text(report, color),
        "json" => serde_json::to_string_pretty(&document)?,
        "toml" => toml::to_string_pretty(&document)?,
        "yaml" => serde_yaml_ng::to_string(&document)?,
        "markdown" => markdown(report),
        "sarif" => serde_json::to_string_pretty(&sarif::encode(report))?,
        _ => anyhow::bail!("unsupported lint format: {format}"),
    })
}
// A file is reserved before scanning, and published without replacing any node.
// Both the temporary inode and the final report belong to the original caller.
pub struct Destination {
    pending: Option<PendingReport>,
}

struct PendingReport {
    file: Arc<Mutex<Option<tempfile::NamedTempFile>>>,
    path: PathBuf,
}
impl Destination {
    pub fn prepare(path: Option<&Path>) -> Result<Self> {
        let pending = if let Some(path) = path.filter(|path| *path != Path::new("-")) {
            ensure!(
                path.file_name().is_some(),
                "report destination must name a file"
            );
            match fs::symlink_metadata(path) {
                Ok(_) => anyhow::bail!("report destination already exists: {}", path.display()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => (),
                Err(error) => return Err(error).context("inspect report destination"),
            }
            let parent = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            Some(PendingReport {
                file: signals::report_file(parent)?,
                path: path.to_owned(),
            })
        } else {
            None
        };
        Ok(Self { pending })
    }
    pub fn publish(mut self, launch: &Launch, report: &Report) -> Result<()> {
        let color = self.pending.is_none() && presentation::terminal_color(&io::stdout());
        let text = encode(report, &launch.format, color)?;
        if let Some(PendingReport { file, path }) = self.pending.take() {
            let mut pending = file.lock().unwrap();
            let Some(mut file) = pending.take() else {
                return Ok(());
            };
            writeln!(file, "{text}")?;
            file.as_file().sync_all()?;
            file.persist_noclobber(&path)
                .with_context(|| format!("publish report without replacing {}", path.display()))?;
            eprintln!(
                "lyfy: report saved to {} (exit {})",
                presentation::safe(&path.display().to_string()),
                report.exit_code()
            );
        } else {
            writeln!(io::stdout().lock(), "{text}")?;
        }
        Ok(())
    }
}
fn md(value: &str) -> String {
    let value = presentation::safe(value)
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    value
        .chars()
        .flat_map(|ch| {
            if "`*_[]|#\\".contains(ch) {
                vec!['\\', ch]
            } else {
                vec![ch]
            }
        })
        .collect()
}

fn markdown(report: &Report) -> String {
    use std::fmt::Write;
    let mut out = format!(
        "# lyfy lint\n\nHost: {}. Target: {}. Exit code: {}. Coverage: {}.\n",
        md(&report.host),
        md(&report.target),
        report.exit_code(),
        if report.complete() {
            "complete"
        } else {
            "incomplete"
        }
    );
    for finding in &report.findings {
        let rule = finding.rule.spec();
        let _ = writeln!(
            out,
            "\n## {}: {}\n\n{}\n\n{}\n",
            finding.severity,
            finding.rule,
            md(rule.description),
            md(&finding.detail)
        );
        for path in &finding.paths {
            let _ = writeln!(out, "- {}", md(path));
        }
        for evidence in &finding.evidence {
            let _ = writeln!(
                out,
                "\nPackage {}: {}. Changed fields: {:?}. Backup configuration: {}.",
                md(&evidence.package),
                md(&evidence.path),
                evidence.differences,
                evidence.backup_configuration
            );
        }
        let _ = writeln!(
            out,
            "\nAction: {}. Automatic fix: {}. Fixed: {}.",
            md(rule.remedy),
            finding.fix.is_some(),
            finding.fixed
        );
    }
    for diagnostic in &report.diagnostics {
        let _ = writeln!(
            out,
            "\n## Incomplete: {}\n\n{}\n",
            diagnostic.check.name(),
            md(&diagnostic.detail)
        );
        for path in &diagnostic.paths {
            let _ = writeln!(out, "- {}", md(path));
        }
    }
    if !report.skipped.is_empty() {
        out.push_str("\n## Skipped checks\n\n");
        for reason in &report.skipped {
            let _ = writeln!(out, "- {}", md(reason));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_destination_created_during_the_scan_is_preserved() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("report.json");
        let destination = Destination::prepare(Some(&path)).unwrap();
        fs::write(&path, "another process owns this\n").unwrap();
        let launch = Launch {
            access: Default::default(),
            config: super::super::configuration::defaults(),
            format: "json".into(),
            output_file: Some(path.clone()),
            progress: "never".into(),
        };
        assert!(destination.publish(&launch, &Report::default()).is_err());
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            "another process owns this\n"
        );
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
    }
}
