//! Static analysis from PHPStan: the errors of its JSON report, and the entries of its
//! baseline. Mortise runs no PHPStan. It reads the two files and keeps counts only: no
//! message, no path and no rule identifier.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::app::{lexical, shown};
use crate::modules::in_folder;
use crate::modules::module::Module;

/// What PHPStan says of one module, as counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaticAnalysis {
    /// The messages of the report in files under the module's folder. `None` when no
    /// report was read.
    pub errors: Option<u32>,
    /// The sum of `count` of the baseline entries whose `path` is under the module's
    /// folder. `None` when no baseline was read.
    pub baseline: Option<u32>,
}

/// What a read takes from PHPStan.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum StaticAnalysisRead {
    /// Nothing. The window shows no static analysis.
    #[default]
    Nothing,
    /// The baseline only: for a past commit, which has no report.
    Baseline,
    /// The baseline and the report. `report` is the report given for this read, relative
    /// to the app folder or absolute. It wins over the one that `mortise.json` names.
    All { report: Option<PathBuf> },
}

/// Why a file of PHPStan gave no count. Each `file` is relative to the app folder when
/// it is inside it. Each message is the parser's or the reader's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StaticAnalysisFault {
    /// The `phpstan` object of `mortise.json` cannot be read.
    Settings { message: String },
    /// The report cannot be read, so no module has `errors`.
    Report { file: String, message: String },
    /// A baseline cannot be read, so no module has `baseline`.
    Baseline { file: String, message: String },
}

/// The `phpstan` object of `mortise.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub(crate) struct PhpstanSettings {
    /// The JSON report, relative to the app folder or absolute.
    #[serde(default)]
    pub(crate) report: Option<PathBuf>,
}

/// Sets the static analysis of each module of the app in `root`, and gives what could
/// not be read. `in_file` is the `phpstan` object of `mortise.json`, or why it is ignored.
pub(crate) fn read(
    root: &Path,
    modules: &mut [Module],
    take: &StaticAnalysisRead,
    in_file: Result<PhpstanSettings, String>,
) -> Vec<StaticAnalysisFault> {
    let given = match take {
        StaticAnalysisRead::Nothing => return Vec::new(),
        StaticAnalysisRead::Baseline => None,
        StaticAnalysisRead::All { report } => Some(report),
    };
    let mut faults = Vec::new();

    let report = given.and_then(|given| {
        let named = match in_file {
            Ok(settings) => settings.report,
            Err(message) => {
                faults.push(StaticAnalysisFault::Settings { message });
                None
            }
        };
        let path = root.join(given.clone().or(named)?);
        let files = std::fs::read(&path)
            .map_err(|error| error.to_string())
            .and_then(|json| read_report(&json));
        files
            .map_err(|message| {
                faults.push(StaticAnalysisFault::Report {
                    file: shown(root, &path),
                    message,
                });
            })
            .ok()
    });

    // Every baseline must be read: a sum without one of them reads as the whole.
    let baselines = find_baselines(root);
    let mut entries: Option<Vec<(PathBuf, u32)>> = (!baselines.is_empty()).then(Vec::new);
    for path in baselines {
        let read = std::fs::read_to_string(&path)
            .map_err(|error| error.to_string())
            .and_then(|neon| read_baseline(&neon));
        match read {
            Ok(found) => {
                // A path in a baseline is relative to the folder of the baseline.
                let folder = path.parent().unwrap_or(root);
                if let Some(entries) = &mut entries {
                    entries.extend(
                        found
                            .into_iter()
                            .map(|(file, count)| (lexical(&folder.join(file)), count)),
                    );
                }
            }
            Err(message) => {
                faults.push(StaticAnalysisFault::Baseline {
                    file: shown(root, &path),
                    message,
                });
                entries = None;
            }
        }
    }

    for module in modules {
        let errors = report.as_ref().map(|files| {
            // The report has the paths of the machine that ran PHPStan.
            let folder = shown(root, &module.dir);
            files
                .iter()
                .filter(|(file, _)| in_folder(file, &folder))
                .fold(0_u32, |sum, (_, messages)| sum.saturating_add(*messages))
        });
        let baseline = entries.as_ref().map(|entries| {
            let dir = lexical(&module.dir);
            entries
                .iter()
                .filter(|(file, _)| file.starts_with(&dir))
                .fold(0_u32, |sum, (_, count)| sum.saturating_add(*count))
        });
        module.static_analysis =
            (errors.is_some() || baseline.is_some()).then_some(StaticAnalysis { errors, baseline });
    }
    faults
}

/// The messages of each file in a report that `phpstan analyse --error-format=json`
/// wrote: the path as the report has it, with `/` between the parts, and how many
/// messages it has.
fn read_report(json: &[u8]) -> Result<Vec<(String, u32)>, String> {
    let report: serde_json::Value =
        serde_json::from_slice(json).map_err(|error| error.to_string())?;
    match report.get("files") {
        Some(serde_json::Value::Object(files)) => files
            .iter()
            .map(|(file, of_file)| {
                let messages = of_file
                    .get("messages")
                    .and_then(serde_json::Value::as_array)
                    .ok_or("a file of it has no list of messages")?;
                // A file of a trait is named once for each class that uses it:
                // `Trait.php (in context of class Modules\Billing\Models\Invoice)`.
                let path = file.split(" (in context of ").next().unwrap_or(file);
                Ok((
                    path.replace('\\', "/"),
                    u32::try_from(messages.len()).unwrap_or(u32::MAX),
                ))
            })
            .collect(),
        // PHP writes an empty list for a report without errors.
        Some(serde_json::Value::Array(files)) if files.is_empty() => Ok(Vec::new()),
        _ => Err("it has no files object".to_owned()),
    }
}

/// The baselines of an app: the `includes` of `phpstan.neon`, or of `phpstan.neon.dist`
/// when there is no `phpstan.neon`, that end in `baseline.neon`. Without one,
/// `phpstan-baseline.neon` in the app folder, when it is there.
fn find_baselines(root: &Path) -> Vec<PathBuf> {
    let included: Vec<PathBuf> = ["phpstan.neon", "phpstan.neon.dist"]
        .iter()
        .find_map(|name| std::fs::read_to_string(root.join(name)).ok())
        .map(|neon| {
            includes(&neon)
                .into_iter()
                .filter(|include| include.ends_with("baseline.neon"))
                .map(|include| root.join(include))
                .collect()
        })
        .unwrap_or_default();
    if !included.is_empty() {
        return included;
    }
    let usual = root.join("phpstan-baseline.neon");
    if usual.is_file() {
        vec![usual]
    } else {
        Vec::new()
    }
}

/// How far a line is indented, and its text without the indent. `None` for an empty
/// line and for a comment.
fn line(line: &str) -> Option<(usize, &str)> {
    let text = line.trim_start_matches([' ', '\t']);
    let indent = line.len() - text.len();
    let text = text.trim_end();
    (!text.is_empty() && !text.starts_with('#')).then_some((indent, text))
}

/// A NEON value on one line, as text: without its quotes, or without the comment after it.
fn scalar(text: &str) -> String {
    let text = text.trim();
    let mut chars = text.chars();
    match chars.next() {
        Some('\'') => {
            // `''` is a quote inside single quotes.
            let mut value = String::new();
            while let Some(c) = chars.next() {
                if c != '\'' {
                    value.push(c);
                } else if chars.clone().next() == Some('\'') {
                    chars.next();
                    value.push('\'');
                } else {
                    break;
                }
            }
            value
        }
        Some('"') => {
            let mut value = String::new();
            while let Some(c) = chars.next() {
                match c {
                    '"' => break,
                    '\\' => value.extend(chars.next()),
                    c => value.push(c),
                }
            }
            value
        }
        _ => text
            .split(" #")
            .next()
            .unwrap_or(text)
            .trim_end()
            .to_owned(),
    }
}

/// The files that the `includes` list of a PHPStan config names. Mortise reads this
/// small part of NEON itself: a list with one entry on each line, or one between `[` and `]`.
fn includes(neon: &str) -> Vec<String> {
    let mut lines = neon.lines().filter_map(line);
    let Some(rest) = lines.find_map(|(indent, text)| {
        (indent == 0)
            .then(|| text.strip_prefix("includes:"))
            .flatten()
    }) else {
        return Vec::new();
    };
    let rest = rest.trim();
    if let Some(list) = rest.strip_prefix('[') {
        let list = list.split(']').next().unwrap_or(list);
        return list
            .split(',')
            .map(scalar)
            .filter(|include| !include.is_empty())
            .collect();
    }
    lines
        .map_while(|(_, text)| text.strip_prefix('-'))
        .map(scalar)
        .collect()
}

/// The `path` and the `count` of each entry of `ignoreErrors` in a baseline, in the form
/// that `phpstan analyse --generate-baseline` writes. An entry without a `path` or
/// without a `count` gives nothing: it has no file, or no number to add.
fn read_baseline(neon: &str) -> Result<Vec<(String, u32)>, String> {
    let mut lines = neon.lines().filter_map(line);
    let Some((list_indent, rest)) = lines.find_map(|(indent, text)| {
        text.strip_prefix("ignoreErrors:")
            .map(|rest| (indent, scalar(rest)))
    }) else {
        return Ok(Vec::new());
    };
    let not_a_list = || "its ignoreErrors is not a list of entries that Mortise reads".to_owned();
    match rest.as_str() {
        "" => {}
        "[]" => return Ok(Vec::new()),
        _ => return Err(not_a_list()),
    }

    let mut entries = Vec::new();
    let mut entry_indent = None;
    // The path and the count of the entry that is being read.
    let mut entry: (Option<String>, Option<u32>) = (None, None);
    let mut keep = |entry: &mut (Option<String>, Option<u32>)| {
        if let (Some(path), Some(count)) = (entry.0.take(), entry.1.take()) {
            entries.push((path, count));
        }
    };
    for (indent, text) in lines.take_while(|(indent, _)| *indent > list_indent) {
        let mut key_line = text;
        if indent == *entry_indent.get_or_insert(indent) {
            keep(&mut entry);
            entry = (None, None);
            // `-` alone, or with the first key of the entry after it.
            key_line = text.strip_prefix('-').ok_or_else(not_a_list)?.trim_start();
            match key_line.chars().next() {
                // An entry written between `{` and `}` is not read. Say so: a sum
                // without it reads as the whole.
                Some('{' | '[') => return Err(not_a_list()),
                // A message alone, for every file.
                Some('\'' | '"') => continue,
                _ => {}
            }
        }
        let Some((key, value)) = key_line.split_once(':') else {
            continue;
        };
        match key.trim() {
            "path" => entry.0 = Some(scalar(value)),
            "count" => {
                let count = scalar(value);
                entry.1 = Some(
                    count
                        .parse()
                        .map_err(|_| format!("the count {count:?} of an entry is no number"))?,
                );
            }
            _ => {}
        }
    }
    keep(&mut entry);
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_gives_the_messages_of_each_file() {
        let report = br#"{
            "totals": { "errors": 0, "file_errors": 3 },
            "files": {
                "/app/Modules/Billing/app/Models/Invoice.php": {
                    "errors": 2,
                    "messages": [{ "message": "a", "line": 3 }, { "message": "b", "line": 9 }]
                },
                "C:\\app\\Modules\\Users\\app\\Lists.php (in context of class Modules\\Billing\\Models\\Invoice)": {
                    "errors": 1,
                    "messages": [{ "message": "c", "line": 1 }]
                }
            },
            "errors": []
        }"#;
        assert_eq!(
            read_report(report),
            Ok(vec![
                ("/app/Modules/Billing/app/Models/Invoice.php".to_owned(), 2),
                ("C:/app/Modules/Users/app/Lists.php".to_owned(), 1),
            ])
        );
        assert_eq!(
            read_report(
                br#"{"totals": {"errors": 0, "file_errors": 0}, "files": [], "errors": []}"#
            ),
            Ok(Vec::new())
        );
        for (wrong, why) in [
            (&br#"{"files": ["a.php"]}"#[..], "it has no files object"),
            (br#"{"totals": {}}"#, "it has no files object"),
            (
                br#"{"files": {"a.php": {"errors": 1}}}"#,
                "a file of it has no list of messages",
            ),
        ] {
            assert_eq!(read_report(wrong), Err(why.to_owned()));
        }
        assert!(read_report(b"Note: Using configuration file phpstan.neon.").is_err());
    }

    #[test]
    fn a_baseline_gives_the_path_and_the_count_of_each_entry() {
        let baseline = "parameters:\n\tignoreErrors:\n\t\t-\n\t\t\tmessage: '#^Call to method count\\(\\) on mixed\\.$#'\n\t\t\tidentifier: method.nonObject\n\t\t\tcount: 2\n\t\t\tpath: Modules/Billing/app/Models/Invoice.php\n\n\t\t-\n\t\t\tmessage: \"#^Variable \\\\$path: it's unused$#\"\n\t\t\tcount: 3 # three\n\t\t\tpath: 'Modules/Users/app/It''s.php'\n\t\t# A message alone, an entry with paths, and one without a count.\n\t\t- '#everywhere#'\n\t\t- message: '#count: 9#'\n\t\t  paths:\n\t\t\t- Modules/Billing/app/A.php\n\t\t-\n\t\t\tmessage: '#x#'\n\t\t\tpath: Modules/Billing/app/B.php\n\treportUnmatchedIgnoredErrors: false\nservices:\n\t-\n\t\tcount: 7\n\t\tpath: Modules/Billing/app/C.php\n";
        assert_eq!(
            read_baseline(baseline),
            Ok(vec![
                ("Modules/Billing/app/Models/Invoice.php".to_owned(), 2),
                ("Modules/Users/app/It's.php".to_owned(), 3),
            ])
        );
        for empty in [
            "",
            "parameters:\n\tlevel: 5\n",
            "parameters:\n\tignoreErrors: []\n",
            "parameters:\n\tignoreErrors:\n",
        ] {
            assert_eq!(read_baseline(empty), Ok(Vec::new()), "{empty:?}");
        }
        let not_a_list = "its ignoreErrors is not a list of entries that Mortise reads";
        for (wrong, why) in [
            (
                "parameters:\n\tignoreErrors:\n\t\t- { message: '#x#', count: 1, path: a.php }\n",
                not_a_list,
            ),
            ("parameters:\n\tignoreErrors: ['#x#']\n", not_a_list),
            ("parameters:\n\tignoreErrors:\n\t\tkey: value\n", not_a_list),
            (
                "parameters:\n\tignoreErrors:\n\t\t-\n\t\t\tcount: many\n\t\t\tpath: a.php\n",
                "the count \"many\" of an entry is no number",
            ),
        ] {
            assert_eq!(read_baseline(wrong), Err(why.to_owned()), "{wrong:?}");
        }
    }

    #[test]
    fn the_baselines_are_the_includes_of_the_config_then_the_usual_file() {
        assert_eq!(
            includes(
                "# The config.\nincludes:\n    - vendor/larastan/larastan/extension.neon\n    - 'phpstan-baseline.neon' # made\n    - tests/more-baseline.neon\n\nparameters:\n    paths:\n        - app\n"
            ),
            [
                "vendor/larastan/larastan/extension.neon",
                "phpstan-baseline.neon",
                "tests/more-baseline.neon"
            ]
        );
        assert_eq!(
            includes("includes: [a.neon, \"b-baseline.neon\"]\nparameters:\n"),
            ["a.neon", "b-baseline.neon"]
        );
        assert!(includes("parameters:\n    includes:\n        - a.neon\n").is_empty());

        let app = tempfile::tempdir().unwrap();
        let root = app.path();
        let write = |file: &str, content: &str| std::fs::write(root.join(file), content).unwrap();
        assert!(find_baselines(root).is_empty());
        write("phpstan-baseline.neon", "");
        assert_eq!(find_baselines(root), [root.join("phpstan-baseline.neon")]);
        // A config without a baseline among its includes leaves the usual file.
        write("phpstan.neon.dist", "includes:\n    - extension.neon\n");
        assert_eq!(find_baselines(root), [root.join("phpstan-baseline.neon")]);
        write("phpstan.neon.dist", "includes:\n    - old-baseline.neon\n");
        assert_eq!(find_baselines(root), [root.join("old-baseline.neon")]);
        // `phpstan.neon` is the config that PHPStan takes when both are there.
        write(
            "phpstan.neon",
            "includes:\n    - a/baseline.neon\n    - b-baseline.neon\n",
        );
        assert_eq!(
            find_baselines(root),
            [root.join("a/baseline.neon"), root.join("b-baseline.neon")]
        );
    }
}
