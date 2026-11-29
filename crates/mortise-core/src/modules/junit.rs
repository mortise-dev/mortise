//! Test durations from a JUnit report, as PHPUnit and Pest write it with `--log-junit`.
//! Mortise runs no tests. It reads the report and keeps one sum for each module.

use std::path::{Path, PathBuf};

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use serde::{Deserialize, Serialize};

use crate::app::{inside_app, read_regular, shown};
use crate::modules::module::Module;
use crate::modules::{ReportRoot, in_folder, report_folder};

/// What a read takes from a JUnit report.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum TestDurationRead {
    /// Nothing. Every module has no test duration.
    #[default]
    Nothing,
    /// The report. `report` is the one given for this read, relative to the app folder or
    /// absolute. It wins over the one that `tests.junit` of `mortise.json` names.
    Report { report: Option<PathBuf> },
}

/// Why no test duration was read. `file` is relative to the app folder when it is inside
/// it. Each message is the parser's or the reader's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TestDurationFault {
    /// The `tests` object of `mortise.json` cannot be read.
    Settings { message: String },
    /// The report cannot be read, so no module has a test duration.
    Report { file: String, message: String },
}

/// The `tests` object of `mortise.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub(crate) struct TestsSettings {
    /// The JUnit report, relative to the app folder.
    #[serde(default)]
    pub(crate) junit: Option<PathBuf>,
}

/// Sets the test duration of each module of the app in `root`, and gives what could not
/// be read. `in_file` is the `tests` object of `mortise.json`, or why it is ignored.
/// `report_root` is the app folder of the machine that made the report, when the user
/// names it.
pub(crate) fn read(
    root: &Path,
    modules: &mut [Module],
    take: &TestDurationRead,
    in_file: Result<TestsSettings, String>,
    report_root: Option<&ReportRoot>,
) -> Vec<TestDurationFault> {
    let TestDurationRead::Report { report: given } = take else {
        return Vec::new();
    };
    let mut faults = Vec::new();
    let named = in_file
        .map_err(|message| faults.push(TestDurationFault::Settings { message }))
        .ok()
        .and_then(|settings| settings.junit);
    // The flag may name any file. A path from `mortise.json` stays in the app.
    let (file, path) = match (given, named) {
        (Some(given), _) => {
            let path = root.join(given);
            (shown(root, &path), Ok(path))
        }
        (None, Some(named)) => (
            named.to_string_lossy().replace('\\', "/"),
            inside_app(root, &named),
        ),
        (None, None) => return faults,
    };
    let cases = path.and_then(|path| {
        let xml = read_regular(&path).map_err(|error| error.to_string())?;
        read_report(&xml)
    });
    let cases = match cases {
        Ok(cases) => cases,
        Err(message) => {
            faults.push(TestDurationFault::Report { file, message });
            return faults;
        }
    };
    // The rule of the coverage report. With the app folder of the machine that made it,
    // each file is named by its path from the app folder, and a file outside it is dropped.
    let cases: Vec<(String, u64)> = match report_root {
        None => cases,
        Some(report_root) => cases
            .into_iter()
            .filter_map(|(file, nanos)| Some((report_root.path_in_app(&file)?, nanos)))
            .collect(),
    };
    for module in modules {
        let from_app = report_root.is_some();
        let folder = report_folder(root, &module.dir, from_app);
        let nanos = cases
            .iter()
            .filter(|(file, _)| {
                folder
                    .as_deref()
                    .is_some_and(|folder| in_folder(file, folder, from_app))
            })
            .fold(0_u64, |sum, (_, nanos)| sum.saturating_add(*nanos));
        // Rounded once, after the sum: half a millisecond goes up.
        let millis = nanos.saturating_add(500_000) / 1_000_000;
        module.test_duration_ms = Some(u32::try_from(millis).unwrap_or(u32::MAX));
    }
    faults
}

/// The file and the `time` in nanoseconds of each `<testcase>` inside a `<testsuite>` of a
/// JUnit report. A test case whose `file` names no PHP file is left out, and one without a
/// `time` takes 0. A report that is cut short, has another root, or has an attribute that
/// cannot be read gives the fault: a sum without some of its test cases reads as the whole.
fn read_report(xml: &[u8]) -> Result<Vec<(String, u64)>, String> {
    let mut reader = Reader::from_reader(xml);
    let mut cases = Vec::new();
    // For each element that is open, whether it is a `<testsuite>`.
    let mut open: Vec<bool> = Vec::new();
    let (mut root, mut suite) = (false, false);
    loop {
        let (tag, empty) = match reader.read_event().map_err(|error| error.to_string())? {
            Event::Eof => break,
            Event::Start(tag) => (tag, false),
            Event::Empty(tag) => (tag, true),
            Event::End(_) => {
                open.pop();
                continue;
            }
            _ => continue,
        };
        let name = tag.name();
        let name = name.as_ref();
        if open.is_empty() {
            if root || !matches!(name, "testsuites" | "testsuite") {
                return Err("its root element is not testsuites or testsuite".to_owned());
            }
            root = true;
        }
        suite |= name == "testsuite";
        if name == "testcase" && open.contains(&true) {
            let nanos = match attribute(&tag, "time")? {
                None => 0,
                Some(time) => time
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
                    // A cast from a float saturates.
                    .map(|seconds| (seconds * 1e9).round() as u64)
                    .ok_or("a test case has a time that is no number of seconds")?,
            };
            if let Some(file) = attribute(&tag, "file")?.as_deref().and_then(php_file) {
                cases.push((file, nanos));
            }
        }
        if !empty {
            open.push(name == "testsuite");
        }
    }
    if !open.is_empty() {
        return Err("it ends before its elements close".to_owned());
    }
    if !root {
        return Err("its root element is not testsuites or testsuite".to_owned());
    }
    if !suite {
        return Err("it has no testsuite element".to_owned());
    }
    Ok(cases)
}

/// The PHP file that `file` of a test case names, with `/` between the parts. Pest adds
/// `::` and the name of the test after the file, which is cut. A value that ends in no
/// `.php` file, such as the class that Pest names for a PHPUnit test class, names none.
fn php_file(file: &str) -> Option<String> {
    let end = file
        .find(".php::")
        .map_or(file.len(), |at| at + ".php".len());
    let path = &file[..end];
    path.ends_with(".php").then(|| path.replace('\\', "/"))
}

/// The value of the attribute `name`, or the fault of an attribute that cannot be read.
fn attribute(tag: &BytesStart<'_>, name: &str) -> Result<Option<String>, String> {
    for attribute in tag.attributes() {
        let attribute = attribute.map_err(|error| error.to_string())?;
        if attribute.key.as_ref() == name {
            let value = attribute
                .normalized_value(XmlVersion::Implicit1_0)
                .map_err(|error| error.to_string())?;
            return Ok(Some(value.into_owned()));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::{php_file, read_report};

    #[test]
    fn a_report_that_is_cut_short_or_holds_a_wrong_value_gives_a_fault() {
        let suite = |case: &str| format!("<testsuites><testsuite>{case}</testsuite></testsuites>");
        let case = |time: &str| {
            suite(&format!(
                r#"<testcase file="/app/Modules/A/tests/ATest.php" time="{time}"/>"#
            ))
        };
        let file = "/app/Modules/A/tests/ATest.php".to_owned();
        assert_eq!(
            read_report(case(" 0.00145").as_bytes()),
            Ok(vec![(file.clone(), 1_450_000)])
        );
        // A test case outside a suite counts nowhere, and one without a time counts 0.
        let outside = r#"<testsuites><testcase file="/a.php" time="1"/><testsuite><testcase file="/a.php"/></testsuite></testsuites>"#;
        assert_eq!(
            read_report(outside.as_bytes()),
            Ok(vec![("/a.php".to_owned(), 0)])
        );
        for time in ["", "fast", "-1", "inf", "NaN", "1e400"] {
            assert_eq!(
                read_report(case(time).as_bytes()),
                Err("a test case has a time that is no number of seconds".to_owned()),
                "{time}"
            );
        }
        let cut = case("1");
        let cut = &cut[..cut.find("</testsuite>").unwrap()];
        let wrong = [
            (cut.to_owned(), "it ends before its elements close"),
            ("<testsuites/>".to_owned(), "it has no testsuite element"),
            (
                "not xml at all".to_owned(),
                "its root element is not testsuites or testsuite",
            ),
            (
                "<coverage><testsuite/></coverage>".to_owned(),
                "its root element is not testsuites or testsuite",
            ),
            (
                "<testsuite/><testsuite/>".to_owned(),
                "its root element is not testsuites or testsuite",
            ),
        ];
        for (report, fault) in wrong {
            assert_eq!(
                read_report(report.as_bytes()),
                Err(fault.to_owned()),
                "{report}"
            );
        }
        // An attribute that cannot be read is a fault, not a missing time.
        for time in ["time=1", r#"time="&unknown;""#] {
            let report = suite(&format!(r#"<testcase file="/a.php" {time}/>"#));
            assert!(read_report(report.as_bytes()).is_err(), "{report}");
        }
    }

    #[test]
    fn a_test_case_names_a_php_file_or_none() {
        for (file, named) in [
            (
                "/app/Modules/A/tests/ATest.php",
                Some("/app/Modules/A/tests/ATest.php"),
            ),
            (
                "C:\\app\\Modules\\A\\ATest.php",
                Some("C:/app/Modules/A/ATest.php"),
            ),
            // Pest: the file, then the test, whose name can hold another file.
            (
                "Modules/A/ATest.php::it reads B.php::x",
                Some("Modules/A/ATest.php"),
            ),
            // PHPUnit on Unix: `::` in a folder name.
            (
                "/tmp/build::linux/Modules/A/ATest.php",
                Some("/tmp/build::linux/Modules/A/ATest.php"),
            ),
            // Pest names a PHPUnit class by the class.
            ("Rate (Acme\\Modules\\B\\Tests\\Rate)::Weight", None),
        ] {
            assert_eq!(php_file(file).as_deref(), named, "{file}");
        }
    }
}
