//! `mortise check`: reads one app at one commit and fails when a finding breaks it.
//!
//! The findings come from `mortise-core` as the window shows them, and so does their
//! text (`mortise_core::report_lines`). This file prints it, or writes it for GitHub.
//! With `MORTISE_TOKEN` set, a finding that Mortise Cloud accepts is marked and does not
//! count (`accepted.rs`).

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;

use mortise_core::{
    CheckExit, CoverageSettings, ReadCache, ReadError, ReadOptions, ReportLine, ReportRoot,
    RulesSource, Severity, printable, read_app_cached, report_lines, report_summary,
};

use crate::{accepted, say, strings};

pub(crate) struct Options {
    /// The app folder.
    pub(crate) path: PathBuf,
    /// The clover report, relative to the current folder. Wins over `mortise.json`.
    pub(crate) coverage: Option<PathBuf>,
    /// Wins over `mortise.json`.
    pub(crate) coverage_limit: Option<u8>,
    /// The app folder of the machine that made the report.
    pub(crate) report_root: Option<ReportRoot>,
    pub(crate) format: Format,
    /// Warnings fail the check too.
    pub(crate) fail_on_warnings: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    /// One line per problem: `file:line: problem: sentence`.
    Text,
    /// `Findings` as serde writes it.
    Json,
    /// GitHub Actions workflow commands, which mark each line in the pull request.
    Github,
}

/// Runs the check and gives the exit code.
pub(crate) fn run(options: &Options) -> u8 {
    // A path in a flag is relative to the current folder, as the shell completes it.
    let report = options
        .coverage
        .as_ref()
        .map(|path| std::path::absolute(path).unwrap_or_else(|_| path.clone()));
    let read_options = ReadOptions {
        coverage_given: CoverageSettings {
            limit: options.coverage_limit,
            report,
        },
        report_root: options.report_root.clone(),
        ..ReadOptions::default()
    };
    let app = match read_app_cached(
        &options.path,
        &BTreeMap::new(),
        &read_options,
        &mut ReadCache::default(),
    ) {
        Ok(app) => app,
        // A report given with --coverage that cannot be read is a wrong value of the flag.
        Err(error @ ReadError::CoverageReport { .. }) => {
            say(&strings::unreadable_report(&error.to_string()));
            return crate::USAGE;
        }
        Err(error) => {
            say(&strings::not_an_app("check", &error.to_string()));
            return crate::NOT_AN_APP;
        }
    };
    if let RulesSource::Invalid(message) = &app.rules_source {
        say(&strings::invalid_rules_file(message));
    }
    if let Some(message) = &app.coverage_ignored {
        say(&strings::coverage_ignored(message));
    }
    if !app.unknown_rules.is_empty() {
        say(&strings::unknown_rules(&app.unknown_rules));
    }

    // For each finding, the last day that Mortise Cloud accepts it.
    let accepted = accepted::read(&app);
    let skipped = accepted.iter().flatten().count();
    let findings = &app.findings;
    let report = match options.format {
        Format::Json if skipped > 0 => {
            let mut json = serde_json::to_value(findings).expect("findings are plain data");
            let list = json["list"].as_array_mut().into_iter().flatten();
            for (finding, until) in list.zip(&accepted) {
                if let Some(until) = until {
                    finding["accepted_until"] = until.to_string().into();
                }
            }
            serde_json::to_string_pretty(&json).expect("findings are plain data") + "\n"
        }
        Format::Json => {
            serde_json::to_string_pretty(findings).expect("findings are plain data") + "\n"
        }
        Format::Text | Format::Github => {
            let mut text = String::new();
            for (finding, until) in findings.list.iter().zip(&accepted) {
                let suffix = until.map(strings::accepted_until).unwrap_or_default();
                for line in report_lines(finding, &app) {
                    let shown = if options.format == Format::Github {
                        github(&line, until.is_some(), &suffix)
                    } else {
                        line.text() + &suffix
                    };
                    text.push_str(&printable(&shown));
                    text.push('\n');
                }
            }
            text.push_str(&report_summary(&app));
            text.push('\n');
            text
        }
    };
    let mut out = std::io::stdout().lock();
    match out.write_all(report.as_bytes()).and_then(|()| out.flush()) {
        // A closed pipe, as with `| head`, is not an error of the check.
        Err(error) if error.kind() != std::io::ErrorKind::BrokenPipe => {
            say(&strings::not_written(&error.to_string()));
            return crate::NOT_WRITTEN;
        }
        _ => {}
    }

    // An accepted finding does not count, with or without --fail-on warnings.
    let exit = if skipped == 0 {
        findings.check_exit(app.rules.fail_ci, options.fail_on_warnings)
    } else {
        let mut counted = findings.clone();
        let mut accepted = accepted.iter();
        counted
            .list
            .retain(|_| accepted.next().is_some_and(Option::is_none));
        counted.check_exit(app.rules.fail_ci, options.fail_on_warnings)
    };
    if skipped > 0 {
        say(&strings::accepted_skipped(skipped));
    }
    if exit == CheckExit::FailCiOff {
        say(strings::CI_FAIL_OFF);
    }
    exit.code()
}

/// `::error file=...,line=7,title=Public surface only::Checkout reads ...`. A finding that
/// Mortise Cloud accepts is a notice, and `suffix` says until when.
fn github(line: &ReportLine, accepted: bool, suffix: &str) -> String {
    let command = match line.severity {
        _ if accepted => "notice",
        Severity::Problem => "error",
        Severity::Warning => "warning",
    };
    let mut properties = Vec::new();
    if line.file {
        properties.push(format!("file={}", property(&line.path)));
        if let Some(at) = line.line {
            properties.push(format!("line={at}"));
        }
    }
    properties.push(format!("title={}", property(strings::check(line.check))));
    format!(
        "::{command} {}::{}",
        properties.join(","),
        data(&format!("{}{suffix}", line.sentence))
    )
}

/// The message of a workflow command, escaped as the GitHub runner reads it. Other
/// control characters are escaped for every format, by `printable`.
fn data(text: &str) -> String {
    text.replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

/// A property of a workflow command, escaped as the GitHub runner reads it.
fn property(text: &str) -> String {
    data(text).replace(':', "%3A").replace(',', "%2C")
}
