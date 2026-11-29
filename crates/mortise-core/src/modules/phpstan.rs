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
    /// The config of PHPStan cannot be read, so no baseline is known and no module has
    /// `baseline`.
    Config { file: String, message: String },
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
        // The flag may name any file. A path from `mortise.json` stays in the app.
        let (file, path) = match (given, named) {
            (Some(given), _) => {
                let path = root.join(given);
                (shown(root, &path), Ok(path))
            }
            (None, Some(named)) => (text(&named), inside(root, &named)),
            (None, None) => return None,
        };
        let files = path.and_then(|path| {
            let json = read_file(&path).map_err(|error| error.to_string())?;
            read_report(&json)
        });
        files
            .map_err(|message| faults.push(StaticAnalysisFault::Report { file, message }))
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

    // Every baseline must be read: a sum without one of them reads as the whole. Each
    // file adds to the sums and is dropped, so many baselines need no more memory than one.
    let baselines = find_baselines(root).unwrap_or_else(|fault| {
        faults.push(fault);
        Vec::new()
    });
    let dirs: Vec<PathBuf> = modules.iter().map(|module| lexical(&module.dir)).collect();
    let mut sums: Option<Vec<u64>> = (!baselines.is_empty()).then(|| vec![0; dirs.len()]);
    for path in baselines {
        let read = read_text(&path)
            .map_err(|error| error.to_string())
            .and_then(|neon| read_baseline(&neon));
        match read {
            Ok(entries) => {
                // A path in a baseline is relative to the folder of the baseline.
                let folder = path.parent().unwrap_or(root);
                for (file, count) in entries {
                    let file = lexical(&folder.join(file));
                    for (sum, dir) in sums.iter_mut().flatten().zip(&dirs) {
                        if file.starts_with(dir) {
                            *sum = sum.saturating_add(u64::from(count));
                        }
                    }
                }
            }
            Err(message) => {
                faults.push(StaticAnalysisFault::Baseline {
                    file: shown(root, &path),
                    message,
                });
                sums = None;
            }
        }
    }

    for (index, module) in modules.iter_mut().enumerate() {
        let errors = errors.as_ref().map(|errors| errors[index]);
        let baseline = sums
            .as_ref()
            .map(|sums| u32::try_from(sums[index]).unwrap_or(u32::MAX));
        module.static_analysis =
            (errors.is_some() || baseline.is_some()).then_some(StaticAnalysis { errors, baseline });
    }
    faults
}

/// The file that `named` stands for, a path that a file of the repository holds. It
/// must be relative and stay inside the app folder: such a path is never opened when it
/// is absolute, on another drive or server, or leads out of the app.
fn inside(root: &Path, named: &Path) -> Result<PathBuf, String> {
    use std::path::Component;
    let wrong = || Err("it is not a relative path inside the app folder".to_owned());
    // Checked on the text, before any access to a disk or a network.
    if named
        .components()
        .any(|part| matches!(part, Component::Prefix(_) | Component::RootDir))
    {
        return wrong();
    }
    let path = lexical(&root.join(named));
    if !path.starts_with(lexical(root)) {
        return wrong();
    }
    // A link in the app may lead out of it.
    if let (Ok(real), Ok(real_root)) = (std::fs::canonicalize(&path), std::fs::canonicalize(root))
        && !real.starts_with(real_root)
    {
        return wrong();
    }
    Ok(path)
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
/// and cannot be read is a fault: another file must not stand in for it.
fn find_baselines(root: &Path) -> Result<Vec<PathBuf>, StaticAnalysisFault> {
    let not_there = |error: &std::io::Error| error.kind() == std::io::ErrorKind::NotFound;
    for name in ["phpstan.neon", "phpstan.neon.dist"] {
        let config = root.join(name);
        let included = match read_text(&config) {
            Ok(neon) => includes(&neon),
            Err(error) if not_there(&error) => continue,
            Err(error) => Err(error.to_string()),
        };
        let included = included.map_err(|message| StaticAnalysisFault::Config {
            file: name.to_owned(),
            message,
        })?;
        let baselines = included
            .into_iter()
            .filter(|include| include.ends_with("baseline.neon"))
            .map(|include| {
                inside(root, Path::new(&include)).map_err(|message| StaticAnalysisFault::Baseline {
                    file: include,
                    message,
                })
            })
            .collect::<Result<Vec<PathBuf>, _>>()?;
        if !baselines.is_empty() {
            return Ok(baselines);
        }
        break;
    }
    // Whatever has the name goes to the reader, which says why a folder is no baseline.
    let usual = root.join("phpstan-baseline.neon");
    match std::fs::symlink_metadata(&usual) {
        Ok(_) => Ok(vec![usual]),
        Err(error) if not_there(&error) => Ok(Vec::new()),
        Err(error) => Err(StaticAnalysisFault::Baseline {
            file: shown(root, &usual),
            message: error.to_string(),
        }),
    }
}

/// A line that is neither empty nor a comment: its number from 1, how far it is
/// indented, and its text without the indent.
fn lines(neon: &str) -> impl Iterator<Item = (usize, usize, &str)> {
    neon.lines().enumerate().filter_map(|(index, line)| {
        let text = line.trim_start_matches([' ', '\t']);
        let indent = line.len() - text.len();
        let text = text.trim_end();
        (!text.is_empty() && !text.starts_with('#')).then_some((index + 1, indent, text))
    })
}

/// A NEON value on one line, as text: without its quotes, or without the comment after
/// it. `None` when the quotes do not end, when more than a comment stands after them, or
/// when the value has an escape that Mortise does not read.
fn scalar(text: &str) -> Option<String> {
    let text = text.trim();
    let mut chars = text.chars();
    let quote = match chars.next() {
        Some(quote @ ('\'' | '"')) => quote,
        // A comment alone, as after a key: `ignoreErrors: # made by PHPStan`.
        Some('#') | None => return Some(String::new()),
        Some(_) => {
            let value = text.split(" #").next().unwrap_or(text);
            return Some(value.trim_end().to_owned());
        }
    };
    let mut value = String::new();
    loop {
        match chars.next()? {
            // `''` is a quote inside single quotes.
            '\'' if quote == '\'' && chars.clone().next() == Some('\'') => {
                value.extend(chars.next());
            }
            '\\' if quote == '"' => match chars.next()? {
                c @ ('\\' | '"' | '/') => value.push(c),
                'n' => value.push('\n'),
                't' => value.push('\t'),
                'u' => {
                    let code: String = chars.by_ref().take(4).collect();
                    value.push(char::from_u32(u32::from_str_radix(&code, 16).ok()?)?);
                }
                _ => return None,
            },
            c if c == quote => break,
            c => value.push(c),
        }
    }
    let after = chars.as_str().trim_start();
    (after.is_empty() || after.starts_with('#')).then_some(value)
}

/// The files that the `includes` list of a PHPStan config names. A person writes the
/// config, so Mortise reads only this key, and only as a list with one file on each
/// line. Any other form is an error: a list that is read in part would name the wrong
/// baselines.
fn includes(neon: &str) -> Result<Vec<String>, String> {
    let wrong = |number: usize| {
        format!("line {number} of its includes is not a file on a line of its own, after `-`")
    };
    // The key starts a line: it is not a key of another object.
    let mut lines =
        lines(neon).skip_while(|(_, indent, text)| *indent > 0 || !text.starts_with("includes:"));
    let Some((number, _, key)) = lines.next() else {
        return Ok(Vec::new());
    };
    if scalar(&key["includes:".len()..]).as_deref() != Some("") {
        return Err(wrong(number));
    }
    let mut files = Vec::new();
    for (number, indent, text) in lines {
        let Some(entry) = text.strip_prefix('-') else {
            // The next key of the config ends the list.
            return if indent == 0 {
                Ok(files)
            } else {
                Err(wrong(number))
            };
        };
        match scalar(entry) {
            Some(file) if !file.is_empty() && !entry.trim_start().starts_with(['{', '[']) => {
                files.push(file);
            }
            _ => return Err(wrong(number)),
        }
    }
    Ok(files)
}

/// The `path` and the `count` of each entry of `ignoreErrors` in a baseline. PHPStan
/// writes a baseline, so Mortise reads only the form that
/// `phpstan analyse --generate-baseline` writes, and an empty file. Any other line is an
/// error, with its number: a baseline that is read in part would give a count too low.
fn read_baseline(neon: &str) -> Result<Vec<(String, u32)>, String> {
    let wrong = |number: usize| format!("line {number} is not in the form that PHPStan writes");
    let mut lines = lines(neon);
    match lines.next() {
        None => return Ok(Vec::new()),
        Some((_, 0, "parameters:")) => {}
        Some((number, ..)) => return Err(wrong(number)),
    }
    let Some((number, list_indent, list)) = lines.next() else {
        return Err("it has no ignoreErrors list".to_owned());
    };
    let rest = list.strip_prefix("ignoreErrors:").and_then(scalar);
    match rest.as_deref() {
        Some("") if list_indent > 0 => {}
        // The list of a baseline without errors. Nothing stands after it.
        Some("[]") if list_indent > 0 => {
            return lines
                .next()
                .map_or(Ok(Vec::new()), |(number, ..)| Err(wrong(number)));
        }
        _ => return Err(wrong(number)),
    }

    let mut entries = Vec::new();
    // The line and the indent of the entry that is being read, its path and its count.
    let mut entry: Option<(usize, usize, Option<String>, Option<u32>)> = None;
    // An entry of PHPStan has both a path and a count.
    let mut keep = |entry: Option<(usize, usize, Option<String>, Option<u32>)>| match entry {
        None => Ok(()),
        Some((_, _, Some(path), Some(count))) => {
            entries.push((path, count));
            Ok(())
        }
        Some((number, ..)) => Err(wrong(number)),
    };
    for (number, indent, text) in lines {
        let entry_indent = entry.as_ref().map(|(_, indent, ..)| *indent);
        if text == "-" && indent > list_indent && entry_indent.is_none_or(|of| of == indent) {
            keep(entry.replace((number, indent, None, None)))?;
            continue;
        }
        let (Some((_, _, path, count)), Some((key, value))) = (&mut entry, text.split_once(':'))
        else {
            return Err(wrong(number));
        };
        if entry_indent.is_none_or(|of| indent <= of) {
            return Err(wrong(number));
        }
        let value = scalar(value).ok_or_else(|| wrong(number))?;
        match key {
            // A `%` in a path is written twice.
            "path" if path.is_none() => *path = Some(value.replace("%%", "%")),
            "count" if count.is_none() => {
                *count = Some(value.parse().map_err(|_| wrong(number))?);
            }
            "message" | "rawMessage" | "identifier" => {}
            _ => return Err(wrong(number)),
        }
    }
    keep(entry)?;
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
    fn a_baseline_is_read_only_in_the_form_that_phpstan_writes() {
        let entry = |keys: &str| format!("parameters:\n\tignoreErrors:\n\t\t-\n{keys}");
        let baseline = "parameters:\n\tignoreErrors: # made by PHPStan\n\t\t-\n\t\t\tmessage: '#^Call to method count\\(\\) on mixed\\.$#'\n\t\t\tidentifier: method.nonObject\n\t\t\tcount: 2\n\t\t\tpath: Modules/Billing/app/Models/Invoice.php\n\n\t\t-\n\t\t\trawMessage: \"Variable $path: it's \\\"unused\\\"\"\n\t\t\tcount: 3 # three\n\t\t\tpath: 'Modules/Users/app/50%%, it''s.php'\n";
        assert_eq!(
            read_baseline(baseline),
            Ok(vec![
                ("Modules/Billing/app/Models/Invoice.php".to_owned(), 2),
                ("Modules/Users/app/50%, it's.php".to_owned(), 3),
            ])
        );
        for empty in [
            "",
            "# Nothing to ignore.\n",
            "parameters:\n\tignoreErrors: []\n",
            "parameters:\n\tignoreErrors:\n",
        ] {
            assert_eq!(read_baseline(empty), Ok(Vec::new()), "{empty:?}");
        }
        assert_eq!(
            read_baseline("parameters:\n"),
            Err("it has no ignoreErrors list".to_owned())
        );
        // Each is valid NEON or a file cut short. None is the form of PHPStan, so none
        // gives a count. The number is the line that is refused.
        for (wrong, line) in [
            ("parameters: [".to_owned(), 1),
            ("includes:\n\t- a.neon\n".to_owned(), 1),
            ("parameters:\n\tlevel: 5\n".to_owned(), 2),
            ("parameters:\n\tignoreErrors: ['#x#']\n".to_owned(), 2),
            (
                "parameters:\n\tignoreErrors: []\n\tlevel: 5\n".to_owned(),
                3,
            ),
            (
                "parameters:\n\tignoreErrors:\n\t\tkey: value\n".to_owned(),
                3,
            ),
            (
                "parameters:\n\tignoreErrors:\n\t\t- '#everywhere#'\n".to_owned(),
                3,
            ),
            (
                "parameters:\n\tignoreErrors:\n\t\t- { message: '#x#', count: 1, path: a.php }\n"
                    .to_owned(),
                3,
            ),
            // An entry without a count, or without a path.
            (entry("\t\t\tmessage: '#x#'\n\t\t\tpath: a.php\n"), 3),
            (
                entry("\t\t\tcount: 1\n\t\t\tpath: a.php\n\t\t-\n\t\t\tcount: 1\n"),
                6,
            ),
            (entry("\t\t\tcount: many\n\t\t\tpath: a.php\n"), 4),
            (
                entry("\t\t\tcount: 1\n\t\t\tcount: 2\n\t\t\tpath: a.php\n"),
                5,
            ),
            (entry("\t\t\tcount: 1\n\t\t\tpaths:\n\t\t\t\t- a.php\n"), 5),
            // Quotes that do not end, and text after quotes.
            (
                entry("\t\t\tcount: 1\n\t\t\tpath: 'Modules/Billing/X.php\n"),
                5,
            ),
            (entry("\t\t\tcount: 1\n\t\t\tpath: 'a.php' b\n"), 5),
            (entry("\t\t\tmessage: \"#x\\q#\"\n"), 4),
            // A key after the list.
            (
                entry("\t\t\tcount: 1\n\t\t\tpath: a.php\n\treportUnmatchedIgnoredErrors: false\n"),
                6,
            ),
            (entry("\t\t\tcount: 1\n\t\t\tpath: a.php\nservices:\n"), 6),
        ] {
            assert_eq!(
                read_baseline(&wrong),
                Err(format!(
                    "line {line} is not in the form that PHPStan writes"
                )),
                "{wrong:?}"
            );
        }
    }

    #[test]
    fn the_baselines_are_the_includes_of_the_config_then_the_usual_file() {
        assert_eq!(
            includes(
                "# The config.\nincludes:\n    - vendor/larastan/larastan/extension.neon\n    - 'phpstan-baseline.neon' # made\n    - tests/more-baseline.neon\n\nparameters:\n    paths:\n        - app\n"
            ),
            Ok(vec![
                "vendor/larastan/larastan/extension.neon".to_owned(),
                "phpstan-baseline.neon".to_owned(),
                "tests/more-baseline.neon".to_owned(),
            ])
        );
        // The key of another object is not the list.
        assert_eq!(
            includes("parameters:\n    includes:\n        - a.neon\n"),
            Ok(Vec::new())
        );
        // A list in another form is refused, not read in part.
        for (wrong, line) in [
            ("includes: [a.neon, b-baseline.neon]\n", 1),
            ("includes: broken\n", 1),
            ("includes:\n    - a.neon\n    - [b-baseline.neon]\n", 3),
            ("includes:\n    - 'a-baseline.neon\n", 2),
            ("includes:\n    - a.neon\n    b-baseline.neon\n", 3),
        ] {
            assert_eq!(
                includes(wrong),
                Err(format!(
                    "line {line} of its includes is not a file on a line of its own, after `-`"
                )),
                "{wrong:?}"
            );
        }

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
            Err(StaticAnalysisFault::Config {
                file: "phpstan.neon".to_owned(),
                message: "it is not UTF-8".to_owned(),
            })
        );
        // A baseline that the config names is opened only inside the app folder: not
        // above it, not by an absolute path, and not on a server.
        for outside in [
            "../team-baseline.neon",
            "config/../../team-baseline.neon",
            "/etc/team-baseline.neon",
            #[cfg(windows)]
            r"\\server\share\team-baseline.neon",
            #[cfg(windows)]
            "//server/share/team-baseline.neon",
            #[cfg(windows)]
            r"D:team-baseline.neon",
        ] {
            write("phpstan.neon", &format!("includes:\n    - '{outside}'\n"));
            assert_eq!(
                find_baselines(root),
                Err(StaticAnalysisFault::Baseline {
                    file: outside.to_owned(),
                    message: "it is not a relative path inside the app folder".to_owned(),
                }),
            );
        }
    }
}
