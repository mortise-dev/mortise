//! `mortise check`: reads one app at one commit and fails when a finding breaks it.
//!
//! The findings come from `mortise-core` as the window shows them, and so does their
//! text (`mortise_core::report_text`). This file prints it, or writes it for GitHub.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;

use mortise_core::{
    CheckExit, CoverageSettings, ReadCache, ReadError, ReadOptions, ReportLine, ReportRoot,
    RulesSource, Severity, printable, read_app_cached, report_lines, report_summary, report_text,
};

use crate::{say, strings};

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

    let findings = &app.findings;
    let report = match options.format {
        Format::Json => {
            let mut json = serde_json::to_string_pretty(findings).expect("findings are plain data");
            json.push('\n');
            json
        }
        Format::Text => report_text(&app),
        Format::Github => {
            let mut text = String::new();
            for line in findings
                .list
                .iter()
                .flat_map(|finding| report_lines(finding, &app))
            {
                text.push_str(&printable(&github(&line)));
                text.push('\n');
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

    let exit = findings.check_exit(app.rules.fail_ci, options.fail_on_warnings);
    if exit == CheckExit::FailCiOff {
        say(strings::CI_FAIL_OFF);
    }
    exit.code()
}

/// `::error file=...,line=7,title=Public surface only::Checkout reads ...`
fn github(line: &ReportLine) -> String {
    let command = match line.severity {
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
        data(&line.sentence)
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
