//! Patch coverage: of the statements on the lines that a pull request adds or changes in
//! a module, how many the coverage report lists and how many of them a test ran.
//!
//! The lines come from git, the statements from the coverage report. Only counts leave:
//! no path and no line number.

use std::path::Path;

use crate::app::{AppSnapshot, lexical, shown};
use crate::modules::clover::Coverage;
use crate::modules::git::{added_lines, git};

use super::PushGit;

/// Why a push has no patch coverage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoPatchCoverage {
    /// The run is for no pull request.
    NotAPullRequest,
    /// The app has no coverage report.
    NoReport,
    /// The clone is shallow, so the history between the base and the checkout is not there.
    Shallow,
    /// Git cannot compare the checkout with the base commit: the clone lacks the commit,
    /// the history between the two, or the contents of a file that changed.
    NoDiff,
    /// The coverage report lists no line as a statement.
    NoLines,
}

/// Sets the patch coverage of each module of `app`, which `mortise push` read from the
/// checkout, on the pull request that `envelope` names.
///
/// The changed lines are those that the commit that is checked out adds or changes
/// against `envelope.base_commit`. The report belongs to the files of the checkout, so its line
/// numbers are those of that commit. A statement counts when the report lists its line and
/// the line is added or changed. A file of the report is the file of the checkout that the
/// longest end of its path names, and it belongs to the module whose folder holds it. A
/// file that the report does not list counts nowhere, and so does a file outside every
/// module.
///
/// A module whose folder is outside the app folder keeps `None`: the changed lines are
/// read for the app folder only.
pub fn read_patch_coverage(
    app: &mut AppSnapshot,
    envelope: &PushGit,
) -> Result<(), NoPatchCoverage> {
    let (Some(_), Some(base)) = (envelope.pull_request, &envelope.base_commit) else {
        return Err(NoPatchCoverage::NotAPullRequest);
    };
    let report = app
        .coverage_report
        .as_mut()
        .ok_or(NoPatchCoverage::NoReport)?;
    if envelope.shallow {
        return Err(NoPatchCoverage::Shallow);
    }
    // The lines of the same read as the coverage of the modules. They go no further.
    let files = std::mem::take(&mut report.files);
    if files.iter().all(|file| file.lines.is_empty()) {
        return Err(NoPatchCoverage::NoLines);
    }

    let root = lexical(&app.root);
    // The folder of each module as the diff and the report name it, when it is in the app.
    let folders: Vec<Option<String>> = app
        .modules
        .iter()
        .map(|module| {
            lexical(&module.dir)
                .starts_with(&root)
                .then(|| shown(&app.root, &module.dir))
        })
        .collect();
    let in_a_module = |path: &str| {
        folders
            .iter()
            .flatten()
            .any(|folder| in_module(path, folder))
    };
    let head =
        git(&app.root, &["rev-parse", "-q", "--verify", "HEAD"]).ok_or(NoPatchCoverage::NoDiff)?;
    let added =
        added_lines(&app.root, base, head.trim(), in_a_module).ok_or(NoPatchCoverage::NoDiff)?;

    let mut totals: Vec<Option<Coverage>> = folders
        .iter()
        .map(|folder| folder.as_ref().map(|_| Coverage::default()))
        .collect();
    for file in &files {
        let Some(ranges) = in_checkout(&app.root, &file.path).and_then(|path| {
            let ranges = added.get(path)?;
            Some((path, ranges))
        }) else {
            continue;
        };
        let (path, ranges) = ranges;
        let mut patch = Coverage::default();
        for (line, ran) in &file.lines {
            // The ranges rise, so the first one that ends at the line or after it decides.
            let at = ranges.partition_point(|(_, last)| last < line);
            if ranges.get(at).is_some_and(|(first, _)| first <= line) {
                patch.statements += 1;
                patch.covered += u64::from(*ran);
            }
        }
        for (total, folder) in totals.iter_mut().zip(&folders) {
            if let (Some(total), Some(folder)) = (total, folder)
                && in_module(path, folder)
            {
                total.add(patch);
            }
        }
    }
    for (module, total) in app.modules.iter_mut().zip(totals) {
        module.patch_coverage = total;
    }
    Ok(())
}

/// True when `path`, a file relative to the app folder, is in `folder`, a module's folder
/// relative to it.
fn in_module(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// The file of the checkout that `path`, a file as the report names it, stands for: the
/// longest end of `path` that names a file in the app folder `root`, relative to it. The
/// report has the paths of the machine that ran the tests, which can be a container. A
/// file of the report that is also in the app under a longer path, such as a copy in
/// `vendor` or in a test fixture, is that file and no other.
fn in_checkout<'a>(root: &Path, path: &'a str) -> Option<&'a str> {
    let whole = (!path.starts_with('/') && !path.contains(':')).then_some(path);
    let ends = path.match_indices('/').map(|(at, _)| &path[at + 1..]);
    whole.into_iter().chain(ends).find(|end| {
        !end.is_empty()
            && end
                .split('/')
                .all(|part| !part.is_empty() && part != "." && part != "..")
            && root.join(end).is_file()
    })
}
