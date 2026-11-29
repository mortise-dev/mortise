//! Static analysis from PHPStan: the errors of its JSON report, and the entries of its
//! baseline. Mortise runs no PHPStan. It reads the two files and keeps counts only: no
//! message, no path and no rule identifier.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::app::{lexical, shown};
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

/// The largest report, baseline or config that is read, in bytes.
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// The bytes of a file of the app. A path of the app can name a pipe or a device, which
/// could block the read or never end, so only a regular file is opened, up to a limit.
fn read_file(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    if !std::fs::metadata(path)?.is_file() {
        return Err(std::io::Error::other("it is not a file"));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(std::io::Error::other("it is larger than 64 MiB"));
    }
    Ok(bytes)
}

/// The text of a file of the app, read as [`read_file`] reads.
fn read_text(path: &Path) -> std::io::Result<String> {
    String::from_utf8(read_file(path)?)
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "it is not UTF-8"))
}

/// A path as text with `/` between the parts, as a report names a file.
fn text(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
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
        let files = read_file(&path)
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
    let errors = report.map(|files| {
        let folders: Vec<Folder> = modules
            .iter()
            .map(|module| Folder {
                relative: shown(root, &module.dir),
                absolute: text(&lexical(&module.dir)),
            })
            .collect();
        let name = root.file_name().map(|name| name.to_string_lossy());
        errors_by_folder(
            &text(&lexical(root)),
            name.as_deref().unwrap_or_default(),
            &folders,
            &files,
        )
    });

    // Every baseline must be read: a sum without one of them reads as the whole.
    let mut baseline_fault = |path: &Path, message: String| {
        faults.push(StaticAnalysisFault::Baseline {
            file: shown(root, path),
            message,
        });
    };
    let baselines = find_baselines(root).unwrap_or_else(|(config, message)| {
        baseline_fault(&config, message);
        Vec::new()
    });
    let mut entries: Option<Vec<(PathBuf, u32)>> = (!baselines.is_empty()).then(Vec::new);
    for path in baselines {
        // A past commit stands for nothing that is not in it. Its files are in `root`.
        let outside =
            *take == StaticAnalysisRead::Baseline && !lexical(&path).starts_with(lexical(root));
        let read = if outside {
            Err("it is outside the app folder of the commit".to_owned())
        } else {
            read_text(&path)
                .map_err(|error| error.to_string())
                .and_then(|neon| read_baseline(&neon))
        };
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
                baseline_fault(&path, message);
                entries = None;
            }
        }
    }

    for (index, module) in modules.iter_mut().enumerate() {
        let errors = errors.as_ref().map(|errors| errors[index]);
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

/// The folder of a module, as text with `/` between the parts.
struct Folder {
    /// Relative to the app folder, when the module is inside it.
    relative: String,
    /// On this computer.
    absolute: String,
}

/// How many messages `files` of a report has under each of `folders`. `here` is the app
/// folder on this computer and `name` the name of that folder.
///
/// A file counts for a module when it is in its folder, counted from the app folder: not
/// when a folder of that name is deeper in another path, such as under `vendor`. The report
/// has the paths of the machine that ran PHPStan. When no file of it is in `here`, the
/// app folder of that machine is found from the paths.
fn errors_by_folder(
    here: &str,
    name: &str,
    folders: &[Folder],
    files: &[(String, u32)],
) -> Vec<u32> {
    let under = |file: &str, folder: &str| {
        file.strip_prefix(folder)
            .is_some_and(|rest| rest.starts_with('/'))
    };
    let app = if files.iter().any(|(file, _)| under(file, here)) {
        Some(here)
    } else {
        // The part of a path before the first module folder in it. The app folder is the
        // one with the name of this app, else the shortest: a folder of the same name
        // deeper in the tree is not the app.
        let named = format!("/{name}");
        let inside: Vec<String> = folders
            .iter()
            .filter(|folder| {
                !folder.relative.starts_with("..") && folder.relative != folder.absolute
            })
            .map(|folder| format!("/{}/", folder.relative))
            .collect();
        files
            .iter()
            .filter_map(|(file, _)| {
                let at = inside.iter().filter_map(|folder| file.find(folder)).min()?;
                Some(&file[..at])
            })
            .min_by_key(|app| (!app.ends_with(&named), app.len(), *app))
    };
    folders
        .iter()
        .map(|folder| {
            let in_app = app.map(|app| format!("{app}/{}", folder.relative));
            files
                .iter()
                .filter(|(file, _)| {
                    under(file, &folder.relative)
                        || under(file, &folder.absolute)
                        || in_app.as_ref().is_some_and(|in_app| under(file, in_app))
                })
                .fold(0_u32, |sum, (_, messages)| sum.saturating_add(*messages))
        })
        .collect()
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
/// `phpstan-baseline.neon` in the app folder, when it is there. A config that is there
/// and cannot be read is an error, with its path: another file must not stand in for it.
fn find_baselines(root: &Path) -> Result<Vec<PathBuf>, (PathBuf, String)> {
    for name in ["phpstan.neon", "phpstan.neon.dist"] {
        let config = root.join(name);
        let neon = match read_text(&config) {
            Ok(neon) => neon,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err((config, error.to_string())),
        };
        let included: Vec<PathBuf> = match includes(&neon) {
            Ok(included) => included
                .into_iter()
                .filter(|include| include.ends_with("baseline.neon"))
                .map(|include| root.join(include))
                .collect(),
            Err(message) => return Err((config, message)),
        };
        if !included.is_empty() {
            return Ok(included);
        }
        break;
    }
    let usual = root.join("phpstan-baseline.neon");
    Ok(if usual.is_file() {
        vec![usual]
    } else {
        Vec::new()
    })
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
    // A comment alone, as after a key: `ignoreErrors: # made by PHPStan`.
    if text.starts_with('#') {
        return String::new();
    }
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
/// small part of NEON itself: a list with one entry on each line, or one between `[` and
/// `]`. An error when a list between `[` and `]` does not end.
fn includes(neon: &str) -> Result<Vec<String>, String> {
    const KEY: &str = "includes:";
    // The key starts a line: it is not a key of another object.
    let mut at = 0;
    let after = neon.split_inclusive('\n').find_map(|line| {
        at += line.len();
        line.starts_with(KEY)
            .then(|| &neon[at - line.len() + KEY.len()..])
    });
    let Some(after) = after else {
        return Ok(Vec::new());
    };
    let first = after.lines().next().unwrap_or_default();
    let open = first.trim_start();
    if open.starts_with('[') {
        let list = &after[first.len() - open.len() + 1..];
        return flow_list(list).ok_or_else(|| "its includes list does not end".to_owned());
    }
    Ok(after
        .lines()
        .skip(1)
        .filter_map(line)
        .map_while(|(_, text)| text.strip_prefix('-'))
        .map(scalar)
        .collect())
}

/// The entries of a NEON list of text between `[` and `]`, from the text after `[`. An
/// entry ends at a `,` or at the end of a line. `None` when no `]` ends the list.
fn flow_list(text: &str) -> Option<Vec<String>> {
    let mut entries = Vec::new();
    // The entry that is being read, and whether it was in quotes.
    let (mut entry, mut quoted) = (String::new(), false);
    let mut chars = text.chars().peekable();
    loop {
        match chars.next()? {
            quote @ ('\'' | '"') if !quoted && entry.trim().is_empty() => {
                entry.clear();
                quoted = true;
                loop {
                    match chars.next()? {
                        // `''` is a quote inside single quotes.
                        '\'' if quote == '\'' && chars.peek() == Some(&'\'') => {
                            entry.extend(chars.next());
                        }
                        '\\' if quote == '"' => entry.push(chars.next()?),
                        c if c == quote => break,
                        c => entry.push(c),
                    }
                }
            }
            end @ (',' | '\n' | ']') => {
                let found = std::mem::take(&mut entry);
                let found = if quoted {
                    found
                } else {
                    found.trim().to_owned()
                };
                if quoted || !found.is_empty() {
                    entries.push(found);
                }
                quoted = false;
                if end == ']' {
                    return Some(entries);
                }
            }
            // A comment, to the end of its line.
            '#' if quoted || entry.trim().is_empty() || entry.ends_with([' ', '\t']) => {
                while chars.peek().is_some_and(|c| *c != '\n') {
                    chars.next();
                }
            }
            // What stands after a closing quote is not part of the entry.
            _ if quoted => {}
            c => entry.push(c),
        }
    }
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
        // An empty file is an empty baseline. Any other file without the list is not
        // a baseline that Mortise reads, such as one that was cut short.
        return match neon.lines().find_map(line) {
            None => Ok(Vec::new()),
            Some(_) => Err("it has no ignoreErrors list".to_owned()),
        };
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
    fn a_file_counts_for_a_module_from_the_app_folder_only() {
        let folder = |name: &str| Folder {
            relative: format!("Modules/{name}"),
            absolute: format!("/ci/shop/Modules/{name}"),
        };
        let folders = [folder("Billing"), folder("Users")];
        let count = |files: &[&str]| {
            let files: Vec<(String, u32)> =
                files.iter().map(|file| ((*file).to_owned(), 1)).collect();
            errors_by_folder("/ci/shop", "shop", &folders, &files)
        };
        // On this computer: the app beside it, and a folder of the same name under
        // `vendor` or in the tests of another module, count nowhere else.
        assert_eq!(
            count(&[
                "/ci/shop/Modules/Billing/app/Invoice.php",
                "/ci/other/Modules/Billing/app/Invoice.php",
                "/ci/shop/vendor/acme/Modules/Billing/Invoice.php",
                "/ci/shop/Modules/Users/tests/Modules/Billing/Fake.php",
                "/ci/shop/Modules/BillingMore/app/Invoice.php",
                "Modules/Users/app/User.php",
            ]),
            [1, 2]
        );
        // On another machine, the app folder is the shortest start before a module folder.
        assert_eq!(
            count(&[
                "/var/www/html/vendor/acme/Modules/Billing/Invoice.php",
                "/var/www/html/Modules/Billing/app/Invoice.php",
                "/var/www/html/Modules/Users/app/User.php",
            ]),
            [1, 1]
        );
        // Of two apps there, the one with the name of this app.
        assert_eq!(
            count(&[
                "/repo/api/Modules/Billing/app/Invoice.php",
                "/repo/shop/Modules/Billing/app/Invoice.php",
                "/repo/shop/Modules/Billing/app/Paid.php",
            ]),
            [2, 0]
        );
        assert_eq!(count(&["/var/www/html/app/Kernel.php"]), [0, 0]);
    }

    #[test]
    fn a_baseline_gives_the_path_and_the_count_of_each_entry() {
        let baseline = "parameters:\n\tignoreErrors: # made by PHPStan\n\t\t-\n\t\t\tmessage: '#^Call to method count\\(\\) on mixed\\.$#'\n\t\t\tidentifier: method.nonObject\n\t\t\tcount: 2\n\t\t\tpath: Modules/Billing/app/Models/Invoice.php\n\n\t\t-\n\t\t\tmessage: \"#^Variable \\\\$path: it's unused$#\"\n\t\t\tcount: 3 # three\n\t\t\tpath: 'Modules/Users/app/It''s.php'\n\t\t# A message alone, an entry with paths, and one without a count.\n\t\t- '#everywhere#'\n\t\t- message: '#count: 9#'\n\t\t  paths:\n\t\t\t- Modules/Billing/app/A.php\n\t\t-\n\t\t\tmessage: '#x#'\n\t\t\tpath: Modules/Billing/app/B.php\n\treportUnmatchedIgnoredErrors: false\nservices:\n\t-\n\t\tcount: 7\n\t\tpath: Modules/Billing/app/C.php\n";
        assert_eq!(
            read_baseline(baseline),
            Ok(vec![
                ("Modules/Billing/app/Models/Invoice.php".to_owned(), 2),
                ("Modules/Users/app/It's.php".to_owned(), 3),
            ])
        );
        for empty in [
            "",
            "# Nothing to ignore.\n",
            "parameters:\n\tignoreErrors: []\n",
            "parameters:\n\tignoreErrors: # none\n",
        ] {
            assert_eq!(read_baseline(empty), Ok(Vec::new()), "{empty:?}");
        }
        let not_a_list = "its ignoreErrors is not a list of entries that Mortise reads";
        for (wrong, why) in [
            // Cut short, or no baseline at all.
            ("parameters: [", "it has no ignoreErrors list"),
            ("parameters:\n\tlevel: 5\n", "it has no ignoreErrors list"),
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
        let list = |neon: &str| includes(neon).unwrap();
        assert_eq!(
            list(
                "# The config.\nincludes:\n    - vendor/larastan/larastan/extension.neon\n    - 'phpstan-baseline.neon' # made\n    - tests/more-baseline.neon\n\nparameters:\n    paths:\n        - app\n"
            ),
            [
                "vendor/larastan/larastan/extension.neon",
                "phpstan-baseline.neon",
                "tests/more-baseline.neon"
            ]
        );
        // Between `[` and `]`: on one line or on several, with quotes and comments.
        assert_eq!(
            list("includes: [a.neon, \"tools/team,one-baseline.neon\"]\nparameters:\n"),
            ["a.neon", "tools/team,one-baseline.neon"]
        );
        assert_eq!(
            list(
                "includes: [ # ours\n    config/extra-baseline.neon\n    'it''s.neon', b.neon # last\n]\n"
            ),
            ["config/extra-baseline.neon", "it's.neon", "b.neon"]
        );
        assert_eq!(
            includes("includes: [\n    a-baseline.neon\n"),
            Err("its includes list does not end".to_owned())
        );
        assert!(list("parameters:\n    includes:\n        - a.neon\n").is_empty());

        let app = tempfile::tempdir().unwrap();
        let root = app.path();
        let write = |file: &str, content: &str| std::fs::write(root.join(file), content).unwrap();
        let find = || find_baselines(root).unwrap();
        assert!(find().is_empty());
        write("phpstan-baseline.neon", "");
        assert_eq!(find(), [root.join("phpstan-baseline.neon")]);
        // A config without a baseline among its includes leaves the usual file.
        write("phpstan.neon.dist", "includes:\n    - extension.neon\n");
        assert_eq!(find(), [root.join("phpstan-baseline.neon")]);
        write("phpstan.neon.dist", "includes:\n    - old-baseline.neon\n");
        assert_eq!(find(), [root.join("old-baseline.neon")]);
        // `phpstan.neon` is the config that PHPStan takes when both are there.
        write(
            "phpstan.neon",
            "includes:\n    - a/baseline.neon\n    - b-baseline.neon\n",
        );
        assert_eq!(
            find(),
            [root.join("a/baseline.neon"), root.join("b-baseline.neon")]
        );
        // A config that is there and cannot be read: the other one does not stand in.
        std::fs::write(root.join("phpstan.neon"), [0xff, 0xfe]).unwrap();
        assert_eq!(
            find_baselines(root),
            Err((root.join("phpstan.neon"), "it is not UTF-8".to_owned()))
        );
    }
}
