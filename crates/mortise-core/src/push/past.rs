//! Past commits of the checkout: which ones a backfill reads, and the app as it was at one.
//!
//! Each commit is read on its own. Nothing is compared and nothing is kept: the files of
//! a commit go to a temporary folder outside the app, are read as any app is, and are
//! removed. The working tree and the index of the checkout stay as they are.

use std::collections::BTreeMap;
use std::path::Path;

use crate::app::{
    AppSnapshot, ReadError, ReadOptions, inside_app, lexical, read_app_cached, shown,
};
use crate::modules::git::{export, git, git_local, history_at};
use crate::modules::layout::read_layout;
use crate::modules::module::ReadCache;
use crate::modules::phpstan::StaticAnalysisRead;

/// A commit in the history of the checkout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastCommit {
    /// The full SHA.
    pub commit: String,
    /// Its committer date, in seconds since 1970.
    pub committed_at: i64,
}

/// Why a past commit gives no app.
#[derive(Debug, thiserror::Error)]
pub enum PastError {
    /// The commit has no app folder at the path of the app.
    #[error("the commit has no app folder")]
    NoFolder,
    /// Git could not write the files of the commit, such as when a clone without file
    /// contents cannot download them.
    #[error("git could not give the files of the commit")]
    NoFiles,
    /// The temporary folder of the computer is inside the repository. Mortise writes no
    /// file of a past commit there.
    #[error("the temporary folder is inside the repository")]
    TemporaryInside,
    /// The commit keeps its modules or its statuses file outside the app folder. Those
    /// files are not in the commit, so they are not read.
    #[error("the commit keeps its modules outside the app folder")]
    Outside,
    /// The files are there, and are not an app that Mortise reads.
    #[error(transparent)]
    NotAnApp(#[from] ReadError),
}

/// The last commit of each week on the first-parent history of `from`, a full SHA, newest
/// first, among the commits committed at or after `since` (seconds since 1970). A week is an
/// ISO week in UTC, Monday to Sunday, by committer date. `None` when git fails.
///
/// Git answers from the commits the checkout holds and downloads nothing.
pub fn weekly_commits(root: &Path, from: &str, since: i64) -> Option<Vec<PastCommit>> {
    // Only a SHA reaches git: the walk starts at one commit, whatever is checked out now.
    if from.is_empty() || !from.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let list = git_local(
        root,
        &[
            "--no-replace-objects",
            "rev-list",
            "--first-parent",
            // Each line: the committer date, a space, the SHA. The whole history is
            // walked: a commit before the period can stand before one in it, such as
            // after a clock was set right.
            "--timestamp",
            from,
            "--",
        ],
    )?;
    let commits = list.lines().filter_map(|line| {
        let (time, commit) = line.split_once(' ')?;
        Some(PastCommit {
            commit: commit.to_owned(),
            committed_at: time.parse().ok()?,
        })
    });
    Some(last_of_each_week(commits, since))
}

/// The week a time is in: weeks counted from Monday 29 December 1969, 00:00 UTC.
fn week(time: i64) -> i64 {
    // 1 January 1970 was a Thursday, 3 days after a Monday.
    (time.div_euclid(86_400) + 3).div_euclid(7)
}

/// Of `commits`, in the order of the history with the newest first, the one with the
/// latest time in each week, newest week first. Of two with the same time, the one
/// nearer to the tip. A commit before `since` is left out.
fn last_of_each_week(commits: impl Iterator<Item = PastCommit>, since: i64) -> Vec<PastCommit> {
    let mut weeks: BTreeMap<i64, PastCommit> = BTreeMap::new();
    for commit in commits.filter(|commit| commit.committed_at >= since) {
        match weeks.entry(week(commit.committed_at)) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(commit);
            }
            std::collections::btree_map::Entry::Occupied(mut entry) => {
                if commit.committed_at > entry.get().committed_at {
                    entry.insert(commit);
                }
            }
        }
    }
    weeks.into_values().rev().collect()
}

/// Reads the app as it was at `commit`. `root` is the app folder in the checkout, and
/// `app_path` its path from the top of the repository, as in
/// [`Repository`](super::Repository).
///
/// The snapshot has no coverage and no errors of PHPStan, and the churn of each module and the pairs of modules
/// that changed together count the 30 days before the commit. Its paths are in a temporary folder that is gone when this returns: make
/// the push document from it, which keeps no absolute path.
///
/// Where the checkout has links, a link of the commit is a link there too, so a read
/// refuses it as in the checkout. It leads to the file of the commit that it names, or to
/// no file.
///
/// A clone without file contents downloads the files of the app folder at this commit,
/// in one request.
pub fn read_past_app(
    root: &Path,
    app_path: &str,
    commit: &PastCommit,
) -> Result<AppSnapshot, PastError> {
    let sha = commit.commit.as_str();
    // Only a SHA reaches git: another text could read as an option or a path.
    if sha.is_empty() || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(PastError::NoFolder);
    }
    // A clone without file contents still holds the folders of every commit, so it
    // downloads nothing for this.
    // The tree of the commit that the document names, not of one that stands in for it.
    let id = |name: &str| {
        let args = ["--no-replace-objects", "rev-parse", "-q", "--verify", name];
        git(root, &args).map(|id| id.trim().to_owned())
    };
    let named = if app_path == "." {
        sha.to_owned()
    } else {
        format!("{sha}:{app_path}")
    };
    // A folder, not a file of that name.
    let tree = id(&named)
        .and_then(|found| id(&format!("{found}^{{tree}}")))
        .ok_or(PastError::NoFolder)?;

    // The files of a past commit never go into the checkout.
    let real = |path: &Path| std::fs::canonicalize(path).ok();
    let top = git_local(root, &["rev-parse", "--show-toplevel"])
        .and_then(|top| real(Path::new(top.trim_end_matches(['\n', '\r']))));
    if let (Some(top), Some(temporary)) = (top, real(&std::env::temp_dir()))
        && temporary.starts_with(top)
    {
        return Err(PastError::TemporaryInside);
    }
    let folder = tempfile::tempdir().map_err(|_| PastError::NoFiles)?;
    // The app keeps the name of its folder, which the snapshot shows.
    let name = std::fs::canonicalize(root)
        .ok()
        .and_then(|root| root.file_name().map(ToOwned::to_owned))
        .unwrap_or_else(|| "app".into());
    // An app below the top of the repository keeps its place, under the `.gitignore`
    // and `.ignore` files of the folders above it, which the read of an app obeys.
    let files = if app_path == "." {
        folder.path().join("files").join(name)
    } else {
        let top = folder.path().join("files");
        let mut above = String::new();
        for part in app_path.split('/') {
            // Both files that the read of an app obeys.
            for file in [".gitignore", ".ignore"] {
                let name = format!("{sha}:{above}{file}");
                let blob = ["--no-replace-objects", "cat-file", "blob", &name];
                if let Some(rules) = git(root, &blob) {
                    let folder = top.join(&above);
                    std::fs::create_dir_all(&folder)
                        .and_then(|()| std::fs::write(folder.join(file), rules))
                        .map_err(|_| PastError::NoFiles)?;
                }
            }
            above = format!("{above}{part}/");
        }
        top.join(app_path)
    };
    std::fs::create_dir_all(&files).map_err(|_| PastError::NoFiles)?;
    let (index, no_hooks) = (folder.path().join("index"), folder.path().join("hooks"));
    if !export(root, &tree, &files, &index, &no_hooks) {
        return Err(PastError::NoFiles);
    }
    // Git wrote each link as a file that holds its target. Where the checkout has links,
    // a link of the commit is a link here too. One that names a file of the commit, through
    // no other link, leads to that file. Any other leads to no file: what it names is not
    // in the commit.
    let plain = git(root, &["config", "--bool", "core.symlinks"])
        .is_some_and(|value| value.trim() == "false");
    if !plain {
        // The paths from the folder of the tree, not from the app folder where git runs.
        let list = [
            "--no-replace-objects",
            "ls-tree",
            "--full-tree",
            "-r",
            "-z",
            &tree,
        ];
        let list = git_local(root, &list).ok_or(PastError::NoFiles)?;
        let (nowhere, made) = (folder.path().join("nowhere"), folder.path().join("link"));
        let mut links = Vec::new();
        // Each entry: the mode, the type and the object, then a tab and the path. A name
        // that is not UTF-8 reads as another name here, so it stays a file.
        for (about, path) in list.split('\0').filter_map(|entry| entry.split_once('\t')) {
            if about.starts_with("120000 ") && !path.contains(char::REPLACEMENT_CHARACTER) {
                let target = std::fs::read_to_string(files.join(path)).ok();
                relink(&made, &nowhere, &files.join(path));
                links.push((path, target));
            }
        }
        // Every link is a link now, so `inside_app` refuses a target through one.
        for (path, target) in links {
            let named = target.map(|target| {
                Path::new(path)
                    .parent()
                    .unwrap_or(Path::new(""))
                    .join(target)
            });
            if let Some(Ok(file)) = named.map(|named| inside_app(&files, &named)) {
                relink(&made, &file, &files.join(path));
            }
        }
    }
    // A path in `config/modules.php` can lead out of the app folder, to files of today.
    // A commit stands for nothing that is not in it, so nothing is read from there.
    let layout = read_layout(&files);
    let inside = |path: &Path| lexical(path).starts_with(lexical(&files));
    if !inside(&layout.modules_dir) || !inside(&layout.statuses_file) {
        return Err(PastError::Outside);
    }

    let options = ReadOptions {
        no_coverage: true,
        // No PHPStan ran on a past commit. Its baseline is in the commit.
        static_analysis: StaticAnalysisRead::Baseline,
        ..ReadOptions::default()
    };
    let mut app = read_app_cached(
        &files,
        &BTreeMap::new(),
        &options,
        &mut ReadCache::default(),
    )?;
    // The temporary folder is in no repository. The history is in the checkout.
    let folders: Vec<String> = app
        .modules
        .iter()
        .map(|module| shown(&app.root, &module.dir))
        .collect();
    let names: Vec<&str> = app.modules.iter().map(|m| m.name.as_str()).collect();
    let history = history_at(root, sha, commit.committed_at, &folders, &names);
    for (module, folder) in app.modules.iter_mut().zip(&folders) {
        module.churn = history.churn.get(folder).copied();
        module.uncommitted = None;
    }
    app.co_changes = history.co_changes;
    Ok(app)
}

/// Puts a link to `target` in the place of `path`, through `made`, a free path on the same
/// disk. Where the system lets no program make a link, as Windows without developer mode,
/// `path` stays as it is.
fn relink(made: &Path, target: &Path, path: &Path) {
    #[cfg(unix)]
    let link = std::os::unix::fs::symlink(target, made);
    #[cfg(windows)]
    let link = if target.is_dir() {
        std::os::windows::fs::symlink_dir(target, made)
    } else {
        std::os::windows::fs::symlink_file(target, made)
    };
    if link.and_then(|()| std::fs::rename(made, path)).is_err() {
        let _ = std::fs::remove_file(made);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_week_runs_from_monday_to_sunday_in_utc_and_keeps_its_last_commit() {
        let commit = |name: &str, committed_at: i64| PastCommit {
            commit: name.to_owned(),
            committed_at,
        };
        // Monday 23 November 2026, 00:00 UTC.
        let monday = 1_795_392_000;
        let day = 86_400;
        let history = [
            commit("monday-first-second", monday),
            // A merge can bring an older date nearer to the tip.
            commit("friday-before", monday - 3 * day),
            commit("sunday-last-second", monday - 1),
            commit("sunday-same-second-further", monday - 1),
            commit("two-weeks-before", monday - 10 * day),
            commit("before-the-period", monday - 30 * day),
        ];
        let picked = last_of_each_week(history.into_iter(), monday - 20 * day);
        let names: Vec<&str> = picked.iter().map(|commit| commit.commit.as_str()).collect();
        assert_eq!(
            names,
            [
                "monday-first-second",
                "sunday-last-second",
                "two-weeks-before"
            ]
        );
    }
}
