//! The findings as text: the lines that `mortise check` prints, and that the window
//! copies. Both call this code, so the two cannot drift.
//!
//! A finding is placed on a file and a line. A finding of files that read internals, or
//! that use a module outside their list, gives one line per file, so that each file is
//! marked.

mod strings;

use std::collections::BTreeMap;

use crate::{AppSnapshot, Check, Detail, Finding, RULES_FILE, Severity};

/// One line of the report: a finding, or a file of one, placed where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportLine {
    pub severity: Severity,
    pub check: Check,
    /// Relative to the app folder, with `/` between the parts.
    pub path: String,
    /// The line in `path`, when the finding has one.
    pub line: Option<u32>,
    /// True when `path` is a file. A module folder is not.
    pub file: bool,
    pub sentence: String,
}

impl ReportLine {
    /// `Modules/Checkout/app/Services/InvoiceSync.php:7: problem: Checkout reads ...`
    pub fn text(&self) -> String {
        let place = match self.line {
            Some(line) => format!("{}:{line}", self.path),
            None => self.path.clone(),
        };
        format!(
            "{place}: {}: {}",
            strings::severity(self.severity),
            self.sentence
        )
    }
}

/// What `mortise check --format text` prints on standard output: one line per finding
/// or file, then the summary line. Each line ends with a line end.
pub fn report_text(app: &AppSnapshot) -> String {
    let mut text = lines_text(app.findings.list.iter(), app);
    text.push_str(&report_summary(app));
    text.push('\n');
    text
}

/// The lines of the findings counted on one module, in the format of `report_text`,
/// without the summary line.
pub fn module_report_text(app: &AppSnapshot, module: &str) -> String {
    lines_text(app.findings.of(module), app)
}

fn lines_text<'a>(findings: impl Iterator<Item = &'a Finding>, app: &AppSnapshot) -> String {
    let mut text = String::new();
    for line in findings.flat_map(|finding| report_lines(finding, app)) {
        text.push_str(&printable(&line.text()));
        text.push('\n');
    }
    text
}

/// `2 problems, 1 warning. 7 modules checked against 2 rules and 4 checks.`
pub fn report_summary(app: &AppSnapshot) -> String {
    let findings = &app.findings;
    let (rules, checks) = findings.rules_and_checks();
    strings::summary(
        findings.problems(),
        findings.warnings(),
        app.modules.len(),
        rules,
        checks,
    )
}

/// Text that comes from the app or the command line, made safe to print. A control
/// character or a line separator, such as a line end in a file name, is written as its
/// escape (`\n`). So no content of the app starts a line that CI reads as a workflow
/// command.
pub fn printable(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
                c.escape_default().to_string()
            } else {
                c.to_string()
            }
        })
        .collect()
}

/// The lines of one finding.
pub fn report_lines(finding: &Finding, app: &AppSnapshot) -> Vec<ReportLine> {
    let module = finding.module.as_deref().unwrap_or_default();
    let line = |path: &str, line: Option<u32>, file: bool, sentence: String| ReportLine {
        severity: finding.severity,
        check: finding.check,
        path: path.to_owned(),
        line,
        file,
        sentence,
    };
    let folder = app
        .module(module)
        .map(|found| app.path_shown(&found.dir))
        .unwrap_or_else(|| module.to_owned());
    let in_folder = |sentence: String| line(&folder, None, false, sentence);

    match &finding.detail {
        // On the first file of the link the window opens the circle on.
        Detail::CircularUse { files } => {
            let sentence = strings::circle(files);
            let first = app
                .circle_neighbour(module)
                .and_then(|to| app.link(module, to))
                // The first reference, as the Boundary panel lists them.
                .and_then(|link| link.refs.first());
            vec![match first {
                Some(first) => line(&first.file, Some(first.line), true, sentence),
                None => in_folder(sentence),
            }]
        }
        Detail::ReadsInternals { of, .. } => {
            // Each file, at the first line that names an internal class.
            let mut files: BTreeMap<&str, (u32, Vec<&str>)> = BTreeMap::new();
            let refs = app.link(module, of).map(|link| link.refs.as_slice());
            for reference in refs.unwrap_or_default().iter().filter(|r| r.internal) {
                let (first, classes) = files
                    .entry(&reference.file)
                    .or_insert((reference.line, Vec::new()));
                *first = (*first).min(reference.line);
                if !classes.contains(&reference.class.as_str()) {
                    classes.push(&reference.class);
                }
            }
            let folders = &app.rules.public_folders;
            let accepted = app.module(of).is_some_and(|of| of.surface.is_some());
            files
                .into_iter()
                .map(|(file, (first, mut classes))| {
                    classes.sort_unstable();
                    let sentence =
                        strings::reads_internals(module, of, &classes, folders, accepted);
                    line(file, Some(first), true, sentence)
                })
                .collect()
        }
        Detail::OutsideAllowedUse { of, .. } => {
            // Each file, at the first line that names a class of `of`.
            let mut files: BTreeMap<&str, u32> = BTreeMap::new();
            let refs = app.link(module, of).map(|link| link.refs.as_slice());
            for reference in refs.unwrap_or_default() {
                let first = files.entry(&reference.file).or_insert(reference.line);
                *first = (*first).min(reference.line);
            }
            let list = app
                .rules
                .allowed_use
                .as_ref()
                .and_then(|allowed| allowed.modules.get(module))
                .map(Vec::as_slice)
                .unwrap_or_default();
            let sentence = strings::outside_allowed_use(module, of, list);
            files
                .into_iter()
                .map(|(file, first)| line(file, Some(first), true, sentence.clone()))
                .collect()
        }
        Detail::ReadsTables { of, .. } => {
            // Each file, at the first line that names a table of `of`.
            let mut files: BTreeMap<&str, (u32, Vec<&str>)> = BTreeMap::new();
            let reads = app
                .table_reads
                .iter()
                .find(|reads| reads.from == module && &reads.to == of)
                .map(|reads| reads.reads.as_slice());
            for read in reads.unwrap_or_default() {
                let (first, tables) = files.entry(&read.file).or_insert((read.line, Vec::new()));
                *first = (*first).min(read.line);
                if !tables.contains(&read.table.as_str()) {
                    tables.push(&read.table);
                }
            }
            files
                .into_iter()
                .map(|(file, (first, mut tables))| {
                    tables.sort_unstable();
                    line(
                        file,
                        Some(first),
                        true,
                        strings::reads_tables(module, of, &tables),
                    )
                })
                .collect()
        }
        Detail::UnknownAllowedModule { entry } => vec![line(
            RULES_FILE,
            None,
            true,
            strings::unknown_allowed_module(entry),
        )],
        Detail::InvalidManifest {
            file,
            message,
            line: at,
        } => {
            let at = u32::try_from(*at).ok();
            vec![line(
                file,
                at,
                true,
                strings::invalid_manifest(module, message),
            )]
        }
        Detail::NoManifestName { file } => {
            vec![line(file, None, true, strings::no_manifest_name(module))]
        }
        // Each folder, on its module.json, which holds the name.
        Detail::SharedModuleName { folders } => {
            let sentence = strings::shared_module_name(module, folders);
            folders
                .iter()
                .map(|folder| {
                    line(
                        &format!("{folder}/module.json"),
                        None,
                        true,
                        sentence.clone(),
                    )
                })
                .collect()
        }
        Detail::NamespaceMismatch { namespace, folder } => vec![line(
            folder,
            None,
            false,
            strings::namespace_mismatch(module, namespace, folder),
        )],
        Detail::StaleStatus { entry, file } => {
            vec![line(file, None, true, strings::stale_status(entry, file))]
        }
        Detail::LowCoverage { percent, limit } => {
            vec![in_folder(strings::low_coverage(module, *percent, *limit))]
        }
        Detail::MissingTranslations {
            locale,
            keys,
            files,
            ..
        } => vec![in_folder(strings::missing_translations(
            module, locale, *keys, *files,
        ))],
    }
}
