//! Test coverage from a clover report, as PHPUnit writes it.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use serde::{Deserialize, Serialize};

use crate::app::{inside_app, read_regular};

/// Covered and total statements.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Coverage {
    pub covered: u64,
    pub statements: u64,
}

impl Coverage {
    /// The whole per cent, rounded: 54 for 54.4%. `None` when there is nothing to cover.
    pub fn percent(self) -> Option<u8> {
        (self.statements > 0)
            .then(|| ((self.covered as f64 / self.statements as f64) * 100.0).round() as u8)
    }

    pub(crate) fn add(&mut self, other: Coverage) {
        self.covered += other.covered;
        self.statements += other.statements;
    }
}

/// The coverage of one file in a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileCoverage {
    /// The path as the report has it, with `/` between the parts. It is the path
    /// on the machine that ran the tests, which can be a container.
    pub(crate) path: String,
    pub(crate) coverage: Coverage,
    /// The lines of the file that the report lists as a statement: the number of the
    /// line, and whether a test ran it. Empty when the report has no lines.
    pub(crate) lines: Vec<(u32, bool)>,
}

/// Finds the clover report of an app: the file `phpunit.xml` names, or one of the
/// places where such a report is usually written. Each is a path inside the app folder
/// ([`inside_app`]): another `outputFile` is passed over as a file that is not there.
pub(crate) fn find_report(root: &Path) -> Option<PathBuf> {
    let inside = |path: &str| inside_app(root, Path::new(path)).ok();
    let configured = ["phpunit.xml", "phpunit.xml.dist"]
        .iter()
        .filter_map(|name| read_regular(&inside(name)?).ok())
        .find_map(|xml| report_in_phpunit_config(&xml));
    let usual = [
        "build/coverage/clover.xml",
        "build/logs/clover.xml",
        "coverage/clover.xml",
        "clover.xml",
    ];
    configured
        .iter()
        .map(String::as_str)
        .chain(usual)
        .filter_map(inside)
        .find(|path| path.is_file())
}

/// The `outputFile` of `<coverage><report><clover>` in a PHPUnit config.
fn report_in_phpunit_config(xml: &[u8]) -> Option<String> {
    let mut reader = Reader::from_reader(xml);
    let mut inside: Vec<String> = Vec::new();
    loop {
        match reader.read_event().ok()? {
            Event::Start(tag) => inside.push(tag.name().as_ref().to_owned()),
            Event::End(_) => {
                inside.pop();
            }
            Event::Empty(tag) if tag.name().as_ref() == "clover" => {
                let in_report = inside.last().is_some_and(|parent| parent == "report");
                if in_report && let Some(file) = attribute(&tag, "outputFile") {
                    return Some(file);
                }
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

/// What a read of a clover report keeps of the statement lines of each file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lines {
    /// No line: the counts of each file only.
    Skip,
    /// The lines, as far as they can be read. A line without a valid number is passed over,
    /// and one without a valid count reads as not run.
    Keep,
    /// The lines of a report that is merged with others by line, which must describe each
    /// file exactly. A `stmt` line without a valid `num` or `count`, a number that one file
    /// lists twice, or lines that do not match the metrics of the file are a fault.
    Exact,
}

/// Reads the statements of every file in a clover report, and the statement lines of each
/// file as `lines` asks. A report that is not valid XML gives what was read before the
/// fault, and the fault. So does a file without a `coverage` element, which is no clover
/// report, one that ends before its elements close, which was cut short, and a file whose
/// lines are not exact when `lines` is [`Lines::Exact`].
pub(crate) fn read_report(xml: &[u8], lines_read: Lines) -> (Vec<FileCoverage>, Option<String>) {
    let keep_lines = lines_read != Lines::Skip;
    let exact = lines_read == Lines::Exact;
    let mut reader = Reader::from_reader(xml);
    let mut files: Vec<FileCoverage> = Vec::new();
    // The file being read, and how deep inside it the reader is.
    let mut file: Option<(String, usize)> = None;
    // The statement lines of that file, until its metrics are read. PHPUnit writes the
    // lines first. A report that writes the metrics first adds its lines to the file.
    let mut lines: Vec<(u32, bool)> = Vec::new();
    let mut listed = false;
    let mut clover = false;
    // The elements open at this point. A report cut short ends with some still open.
    let mut open = 0usize;
    loop {
        let event = match reader.read_event() {
            Ok(Event::Eof) => break,
            Err(error) => return (files, Some(error.to_string())),
            Ok(event) => event,
        };
        match &event {
            Event::Start(_) => open += 1,
            Event::End(_) => open = open.saturating_sub(1),
            _ => {}
        }
        match event {
            Event::Start(tag) if tag.name().as_ref() == "coverage" => clover = true,
            Event::Start(tag) if tag.name().as_ref() == "file" => {
                file = attribute(&tag, "name").map(|name| (name.replace('\\', "/"), 0));
                lines.clear();
                listed = false;
            }
            Event::Start(tag) => {
                if let Some((path, depth)) = &mut file {
                    // `<line ...></line>` is the same line as `<line .../>`.
                    if *depth == 0
                        && keep_lines
                        && tag.name().as_ref() == "line"
                        && statement(&tag, &mut files, &mut lines, listed, exact).is_err()
                    {
                        return (files, Some(no_valid_line(path)));
                    }
                    *depth += 1;
                }
            }
            Event::End(tag) if tag.name().as_ref() == "file" => {
                // The lines of a file are complete once it ends.
                if exact
                    && listed
                    && let Some(fault) = files.last().and_then(inexact)
                {
                    return (files, Some(fault));
                }
                file = None;
            }
            Event::End(_) => {
                if let Some((_, depth)) = &mut file {
                    *depth = depth.saturating_sub(1);
                }
            }
            // The metrics of the file itself, not those of a class inside it.
            Event::Empty(tag) if tag.name().as_ref() == "metrics" => {
                if let Some((path, 0)) = &file {
                    let number = |name: &str| {
                        attribute(&tag, name)
                            .and_then(|value| value.parse().ok())
                            .unwrap_or(0)
                    };
                    files.push(FileCoverage {
                        path: path.clone(),
                        coverage: Coverage {
                            covered: number("coveredstatements"),
                            statements: number("statements"),
                        },
                        lines: std::mem::take(&mut lines),
                    });
                    listed = true;
                }
            }
            Event::Empty(tag) if keep_lines && tag.name().as_ref() == "line" => {
                if let Some((path, 0)) = &file
                    && statement(&tag, &mut files, &mut lines, listed, exact).is_err()
                {
                    return (files, Some(no_valid_line(path)));
                }
            }
            _ => {}
        }
    }
    let fault = if !clover {
        Some("it has no coverage element".to_owned())
    } else if open > 0 {
        Some("it ends before its elements close".to_owned())
    } else {
        None
    };
    (files, fault)
}

fn no_valid_line(path: &str) -> String {
    format!(
        "it lists a stmt line of {path} without a valid num or count, so it cannot be merged by line"
    )
}

/// Merges the reports that parallel test jobs wrote for one checkout, by line, one report
/// at a time: a report that was added is not kept, only the files merged so far.
///
/// A file that only one report lists keeps its entries as they are. A file that more than one
/// report lists gets every statement line of its copies once, and a line counts as run when
/// a test of any copy ran it. Its counts come from those lines. The files keep the order in
/// which they first appear.
#[derive(Debug, Default)]
pub(crate) struct Merge {
    files: Vec<Merged>,
    place: HashMap<String, usize>,
}

/// The entries of one path, while one report lists it, then its lines once a second does.
#[derive(Debug)]
enum Merged {
    One {
        report: usize,
        copies: Vec<FileCoverage>,
    },
    Lines {
        path: String,
        lines: BTreeMap<u32, bool>,
    },
}

impl Merge {
    /// Adds the files of report number `report`, read with [`Lines::Exact`]. The reports
    /// come in rising order.
    pub(crate) fn add(&mut self, report: usize, files: Vec<FileCoverage>) {
        for file in files {
            let Some(&at) = self.place.get(&file.path) else {
                self.place.insert(file.path.clone(), self.files.len());
                self.files.push(Merged::One {
                    report,
                    copies: vec![file],
                });
                continue;
            };
            let slot = &mut self.files[at];
            if let Merged::One {
                report: first,
                copies,
            } = slot
            {
                if *first == report {
                    copies.push(file);
                    continue;
                }
                let mut lines = BTreeMap::new();
                for copy in std::mem::take(copies) {
                    fold(&mut lines, copy);
                }
                *slot = Merged::Lines {
                    path: file.path.clone(),
                    lines,
                };
            }
            if let Merged::Lines { lines, .. } = slot {
                fold(lines, file);
            }
        }
    }

    /// The merged files.
    pub(crate) fn files(self) -> Vec<FileCoverage> {
        self.files
            .into_iter()
            .flat_map(|merged| match merged {
                Merged::One { copies, .. } => copies,
                Merged::Lines { path, lines } => vec![FileCoverage {
                    path,
                    coverage: Coverage {
                        covered: lines.values().filter(|ran| **ran).count() as u64,
                        statements: lines.len() as u64,
                    },
                    lines: lines.into_iter().collect(),
                }],
            })
            .collect()
    }
}

/// Adds the lines of `file` to `lines`.
fn fold(lines: &mut BTreeMap<u32, bool>, file: FileCoverage) {
    for (number, ran) in file.lines {
        *lines.entry(number).or_default() |= ran;
    }
}

/// Keeps `tag`, a line of the file being read, when it holds a statement: in the file
/// already pushed when its metrics were `listed`, else in `lines`. A line of type
/// `method` is the first line of a method, and no statement. With `exact`, a statement
/// without a valid number or count is an error.
fn statement(
    tag: &BytesStart<'_>,
    files: &mut [FileCoverage],
    lines: &mut Vec<(u32, bool)>,
    listed: bool,
    exact: bool,
) -> Result<(), ()> {
    if attribute(tag, "type").as_deref() != Some("stmt") {
        return Ok(());
    }
    let number = attribute(tag, "num").and_then(|num| num.parse().ok());
    let count = attribute(tag, "count").and_then(|count| count.parse::<u64>().ok());
    let line = match (number, count) {
        (Some(number), Some(count)) => (number, count > 0),
        _ if exact => return Err(()),
        // A line without a valid count reads as not run.
        (Some(number), None) => (number, false),
        (None, _) => return Ok(()),
    };
    match files.last_mut() {
        Some(file) if listed => file.lines.push(line),
        _ => lines.push(line),
    }
    Ok(())
}

/// Why the lines of `file` do not describe it exactly, if they do not: a number listed
/// twice, or lines that do not match the metrics. PHPUnit writes no `stmt` line where a
/// method starts, so a statement on that line is in the metrics only.
fn inexact(file: &FileCoverage) -> Option<String> {
    let path = &file.path;
    let mut numbers: Vec<u32> = file.lines.iter().map(|(number, _)| *number).collect();
    numbers.sort_unstable();
    if let Some(pair) = numbers.windows(2).find(|pair| pair[0] == pair[1]) {
        let number = pair[0];
        return Some(format!(
            "it lists line {number} of {path} twice, so it cannot be merged by line"
        ));
    }
    let statements = file.lines.len() as u64;
    let covered = file.lines.iter().filter(|(_, ran)| *ran).count() as u64;
    let metrics = file.coverage;
    (statements != metrics.statements || covered != metrics.covered).then(|| {
        format!(
            "its lines of {path} give {covered} of {statements} statements covered and its \
             metrics {} of {}, so it cannot be merged by line",
            metrics.covered, metrics.statements
        )
    })
}

fn attribute(tag: &BytesStart<'_>, name: &str) -> Option<String> {
    tag.attributes()
        .filter_map(Result::ok)
        .find(|attribute| attribute.key.as_ref() == name)
        .and_then(|attribute| attribute.normalized_value(XmlVersion::Implicit1_0).ok())
        .map(|value| value.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPORT: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<coverage generated="1763800000">
  <project timestamp="1763800000">
    <file name="/var/www/html/Modules/Billing/app/Models/Invoice.php">
      <class name="Modules\Billing\Models\Invoice" namespace="global">
        <metrics complexity="3" methods="2" coveredmethods="1" statements="99" coveredstatements="1" elements="12" coveredelements="9"/>
      </class>
      <line num="9" type="method" name="total" count="4"/>
      <line num="12" type="stmt" count="1"/>
      <line num="13" type="stmt" count="0"/>
      <line num="14" type="stmt" count="2"></line>
      <metrics loc="40" ncloc="30" classes="1" methods="2" coveredmethods="1" statements="10" coveredstatements="8" elements="12" coveredelements="9"/>
    </file>
    <package name="Modules\Checkout">
      <file name="C:\code\shop\Modules\Checkout\app\Services\Cart.php">
        <metrics loc="20" statements="4" coveredstatements="1"/>
        <line num="7" type="stmt" count="3"/>
      </file>
    </package>
    <metrics files="2" statements="14" coveredstatements="9"/>
  </project>
</coverage>"#;

    #[test]
    fn reads_the_statements_of_each_file_and_not_of_its_classes() {
        let (files, fault) = read_report(REPORT.as_bytes(), Lines::Keep);
        assert_eq!(fault, None);
        // A read that does not ask for the lines keeps none.
        let (counts, _) = read_report(REPORT.as_bytes(), Lines::Skip);
        assert!(counts.iter().all(|file| file.lines.is_empty()));
        assert_eq!(counts[0].coverage, files[0].coverage);
        assert_eq!(
            files,
            [
                FileCoverage {
                    path: "/var/www/html/Modules/Billing/app/Models/Invoice.php".into(),
                    coverage: Coverage {
                        covered: 8,
                        statements: 10
                    },
                    // A line of type `method` is no statement.
                    lines: vec![(12, true), (13, false), (14, true)],
                },
                FileCoverage {
                    path: "C:/code/shop/Modules/Checkout/app/Services/Cart.php".into(),
                    coverage: Coverage {
                        covered: 1,
                        statements: 4
                    },
                    // The lines of a report that writes the metrics first.
                    lines: vec![(7, true)],
                },
            ]
        );
    }

    #[test]
    fn parallel_reports_merge_by_line_and_need_exact_lines() {
        let exact = |files: &str| {
            let xml = format!("<coverage><project>{files}</project></coverage>");
            read_report(xml.as_bytes(), Lines::Exact)
        };
        let report = |files: &str| {
            let (files, fault) = exact(files);
            assert_eq!(fault, None);
            files
        };
        let file = |path: &str, lines: &[(u32, u32)], statements: usize, covered: usize| {
            let lines: String = lines
                .iter()
                .map(|(num, count)| format!(r#"<line num="{num}" type="stmt" count="{count}"/>"#))
                .collect();
            format!(
                r#"<file name="/ci/{path}">{lines}<metrics statements="{statements}" coveredstatements="{covered}"/></file>"#
            )
        };
        let coverage = |covered, statements| Coverage {
            covered,
            statements,
        };
        let merged = |reports: Vec<Vec<FileCoverage>>| {
            let mut merge = Merge::default();
            for (at, files) in reports.into_iter().enumerate() {
                merge.add(at, files);
            }
            merge.files()
        };
        let counts = |files: Vec<FileCoverage>| -> Vec<(String, Coverage)> {
            files
                .into_iter()
                .map(|file| (file.path, file.coverage))
                .collect()
        };

        // Two jobs run other lines of Invoice.php. Each lists a file the other lacks.
        let first = report(
            &(file("Invoice.php", &[(12, 1), (13, 0), (14, 2)], 3, 2)
                + &file("Cart.php", &[(7, 3)], 1, 1)),
        );
        let second = report(
            &(file("Invoice.php", &[(12, 0), (13, 5), (15, 0)], 3, 1)
                + &file("Tax.php", &[(3, 1)], 1, 1)),
        );
        let files = merged(vec![first, second]);
        assert_eq!(
            files[0].lines,
            [(12, true), (13, true), (14, true), (15, false)]
        );
        assert_eq!(
            counts(files),
            [
                // The union of the lines, not the sum or the larger of the counts.
                ("/ci/Invoice.php".to_owned(), coverage(3, 4)),
                ("/ci/Cart.php".to_owned(), coverage(1, 1)),
                ("/ci/Tax.php".to_owned(), coverage(1, 1)),
            ]
        );

        // Entries that one report alone lists stay as they are.
        let once = file("Invoice.php", &[(12, 1)], 1, 1);
        let twice = report(&(once.clone() + &once));
        let other = report(&file("Tax.php", &[(3, 1)], 1, 1));
        assert_eq!(
            merged(vec![twice.clone(), other.clone()]),
            [twice, other].concat()
        );

        // A report to merge fails on a line it cannot give exactly. Read alone, it does not.
        let fault = |files: &str| exact(files).1.unwrap();
        let no_count = r#"<file name="/ci/Tax.php"><line num="3" type="stmt"/><metrics statements="1" coveredstatements="0"/></file>"#;
        assert_eq!(
            fault(no_count),
            "it lists a stmt line of /ci/Tax.php without a valid num or count, so it cannot be \
             merged by line"
        );
        let xml = format!("<coverage>{no_count}</coverage>");
        let (kept, _) = read_report(xml.as_bytes(), Lines::Keep);
        assert_eq!(kept[0].lines, [(3, false)]);
        assert_eq!(
            fault(&file("Tax.php", &[(3, 1), (3, 1)], 2, 2)),
            "it lists line 3 of /ci/Tax.php twice, so it cannot be merged by line"
        );
        // PHPUnit writes no stmt line where a method starts: the metrics count one more.
        assert_eq!(
            fault(&file("Tax.php", &[(3, 1)], 2, 2)),
            "its lines of /ci/Tax.php give 1 of 1 statements covered and its metrics 2 of 2, \
             so it cannot be merged by line"
        );
        assert!(fault(&file("Tax.php", &[(3, 0)], 1, 1)).starts_with("its lines of"));
    }

    #[test]
    fn a_broken_report_gives_what_was_read_and_the_fault() {
        let broken = REPORT.replace("</file>\n    <package", "</fil>\n    <package");
        let (files, fault) = read_report(broken.as_bytes(), Lines::Skip);
        assert_eq!(files.len(), 1);
        assert!(fault.is_some());
        // A report cut short, as by a failed upload, is no report either.
        let cut = &REPORT[..REPORT.find("<package").unwrap()];
        let (files, fault) = read_report(cut.as_bytes(), Lines::Skip);
        assert_eq!(files.len(), 1);
        assert_eq!(fault.as_deref(), Some("it ends before its elements close"));
        for not_clover in [&b"not xml at all"[..], b"", b"<phpunit/>"] {
            let (files, fault) = read_report(not_clover, Lines::Skip);
            assert!(files.is_empty());
            assert_eq!(fault.as_deref(), Some("it has no coverage element"));
        }
    }

    #[test]
    fn per_cent_is_rounded_and_absent_without_statements() {
        assert_eq!(
            Coverage {
                covered: 8,
                statements: 10
            }
            .percent(),
            Some(80)
        );
        assert_eq!(
            Coverage {
                covered: 544,
                statements: 1000
            }
            .percent(),
            Some(54)
        );
        assert_eq!(
            Coverage {
                covered: 545,
                statements: 1000
            }
            .percent(),
            Some(55)
        );
        assert_eq!(Coverage::default().percent(), None);
    }

    #[test]
    fn the_report_named_in_phpunit_xml_comes_first() {
        let app = tempfile::tempdir().unwrap();
        let write = |path: &str, content: &str| {
            let path = app.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        };
        assert_eq!(find_report(app.path()), None);

        write("build/logs/clover.xml", "<coverage/>");
        assert_eq!(
            find_report(app.path()),
            Some(app.path().join("build/logs/clover.xml"))
        );

        write(
            "phpunit.xml",
            r#"<phpunit><coverage><report><html outputDirectory="x"/><clover outputFile="storage/cov.xml"/></report></coverage></phpunit>"#,
        );
        // Named, but not written yet: the usual place still counts.
        assert_eq!(
            find_report(app.path()),
            Some(app.path().join("build/logs/clover.xml"))
        );
        write("storage/cov.xml", "<coverage/>");
        assert_eq!(
            find_report(app.path()),
            Some(app.path().join("storage/cov.xml"))
        );
    }
}
