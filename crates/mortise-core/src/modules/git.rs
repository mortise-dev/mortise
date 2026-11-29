//! What git knows about an app: the branch, how often each module changed, and which
//! modules changed in the same commits.
//!
//! Mortise runs the `git` program and only reads. Without git, or outside a
//! repository, this data is absent and nothing else is affected.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;

use serde::{Deserialize, Serialize};

/// The window for "commits in 30 days".
pub const CHURN_DAYS: u32 = 30;

/// The git state of an app folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Git {
    /// The folder is in a repository.
    Repository {
        /// The branch that is checked out. `None` when HEAD is detached.
        branch: Option<String>,
        /// The short id of the commit that is checked out. `None` before the first commit.
        commit: Option<String>,
    },
    /// The folder is not in a git repository.
    NotARepository,
    /// The `git` program could not be started.
    NoGit,
}

/// How often a folder changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Churn {
    /// Commits that touched the folder in the last [`CHURN_DAYS`] days.
    pub commits: u32,
    /// When the folder was last touched by a commit, in seconds since 1970.
    /// `None` when no commit ever touched it.
    pub last_commit: Option<i64>,
}

/// A commit that touches more modules than this counts for no pair of modules: it is a
/// change across the app, such as a rename or a run of a code style tool.
const MAX_MODULES_TOGETHER: usize = 10;

/// Two modules that changed in the same commits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoChange {
    /// The names of the two modules, the first before the second in byte order.
    pub modules: [String; 2],
    /// Commits of the last [`CHURN_DAYS`] days that touched a file of both modules.
    pub commits: u32,
}

/// What the commits of [`CHURN_DAYS`] days say about the modules of an app.
#[derive(Debug)]
pub(crate) struct History {
    /// The churn of each folder.
    pub churn: BTreeMap<String, Churn>,
    /// Every pair of modules with a commit that touched both, sorted by the names.
    /// `None` when git could not give the commits or their files, such as in a clone
    /// without the folders of older commits that cannot reach its remote.
    pub co_changes: Option<Vec<CoChange>>,
}

/// Git in `root` with `args`, set up so that it only reads.
fn command(root: &Path, args: &[&str]) -> std::process::Command {
    let mut command = crate::program::command("git");
    command
        .arg("-C")
        .arg(root)
        // Paths as they are, not quoted and escaped.
        .args(["--no-pager", "-c", "core.quotepath=false"])
        // Never start a file system monitor that the repository configures.
        .args(["-c", "core.fsmonitor=false"])
        .args(args)
        // Never take a lock or write the index: Mortise only reads.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        // A program that git starts, such as one that checks a signature, gets no token.
        .env_remove("MORTISE_TOKEN")
        .stderr(Stdio::null());
    command
}

/// The output of a git command, or `None` when it fails.
fn output(mut command: std::process::Command) -> Option<String> {
    let output = command.output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Runs git in `root` and gives its output, or `None` when it fails.
pub(crate) fn git(root: &Path, args: &[&str]) -> Option<String> {
    output(command(root, args))
}

/// The output of `command`, with `input` on its standard input, or `None` when it fails.
fn output_with_input(mut command: std::process::Command, input: &str) -> Option<String> {
    command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = command.spawn().ok()?;
    let mut stdin = child.stdin.take()?;
    // Git may print before it read every line, so the input is written beside the read.
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let _ = stdin.write_all(input.as_bytes());
        });
        let output = child.wait_with_output().ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    })
}

/// As [`git`], for a question about one object: git answers from the objects the
/// checkout holds and downloads none. A partial clone would otherwise fetch a missing
/// object from its remote and write it. Git before 2.34 does not know
/// `GIT_NO_LAZY_FETCH`, so no transport is allowed either, which every Git obeys.
#[cfg(feature = "push")]
pub(crate) fn git_local(root: &Path, args: &[&str]) -> Option<String> {
    let mut command = command(root, args);
    command
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "none");
    output(command)
}

/// Writes the files of `tree`, a tree of the repository of `root`, into the folder `into`,
/// which is outside the repository. `index` is a file for git to keep beside it. The
/// working tree and the index of the repository stay as they are. A clone without file
/// contents downloads the files of this tree it lacks, in one request. False when git fails.
///
/// The files are those of a checkout of the tree, without what could run a program or
/// lead out of `into`: no filter program and no hook of the computer runs, and a link is
/// written as a file that holds its target. `no_hooks` is a folder that does not exist.
#[cfg(feature = "push")]
pub(crate) fn export(root: &Path, tree: &str, into: &Path, index: &Path, no_hooks: &Path) -> bool {
    // Every filter that a setting of the computer or the repository names, such as the
    // one of Git LFS. An empty program is no filter.
    let filters: std::collections::BTreeSet<String> = git(
        root,
        &["config", "--name-only", "--get-regexp", r"^filter\."],
    )
    .unwrap_or_default()
    .lines()
    .filter_map(|key| Some(key.strip_prefix("filter.")?.rsplit_once('.')?.0.to_owned()))
    .collect();
    let mut settings = vec![
        // Every file of the tree, whatever the checkout leaves out.
        "core.sparseCheckout=false".to_owned(),
        // The bytes as they are committed.
        "core.autocrlf=false".to_owned(),
        "core.symlinks=false".to_owned(),
        // The index is one file beside `into`, with no part in the repository.
        "core.splitIndex=false".to_owned(),
        // A hook would run with the environment of this process, which holds the token.
        format!("core.hooksPath={}", no_hooks.display()),
    ];
    for filter in &filters {
        settings.push(format!("filter.{filter}.smudge="));
        settings.push(format!("filter.{filter}.process="));
        settings.push(format!("filter.{filter}.required=false"));
    }
    let mut args: Vec<&str> = settings
        .iter()
        .flat_map(|setting| ["-c", setting.as_str()])
        .collect();
    args.extend(["--no-replace-objects", "read-tree", "-m", "-u", tree]);
    let mut command = command(root, &args);
    command
        .env("GIT_INDEX_FILE", index)
        .env("GIT_WORK_TREE", into)
        .stdout(Stdio::null());
    command.status().is_ok_and(|status| status.success())
}

/// The lines of each file that a pull request adds or changes, by the path of the file
/// relative to the app folder: the first and the last line of each run of such lines, in
/// rising order. The numbers are those of the file at the head.
#[cfg(feature = "push")]
pub(crate) type AddedLines = BTreeMap<String, Vec<(u32, u32)>>;

/// The lines that `head` adds or changes against `base`, in the files under the app
/// folder `root` that `keep` takes. Both are full SHAs. The lines are compared with the
/// commit where the history of `head` left that of `base`, so a change on the base branch
/// is no change of the pull request. A deleted line and a deleted file give nothing.
///
/// `None` when the clone lacks a commit, the history between the two, or the contents of
/// a file that changed. Git downloads nothing for this.
#[cfg(feature = "push")]
pub(crate) fn added_lines(
    root: &Path,
    base: &str,
    head: &str,
    keep: impl Fn(&str) -> bool,
) -> Option<AddedLines> {
    use std::io::BufRead;

    // Only a SHA reaches git: another text could read as an option.
    let sha = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_hexdigit());
    if !sha(base) || !sha(head) {
        return None;
    }
    // The commits that the document names, not ones that stand in for them.
    let start = git_local(root, &["--no-replace-objects", "merge-base", base, head])?;
    let mut command = command(
        root,
        &[
            "--no-replace-objects",
            "diff",
            // The changed lines only, each run of them as its own hunk.
            "--unified=0",
            "--inter-hunk-context=0",
            // A moved file counts as added, as for the commits per module. Finding a
            // rename compares file contents.
            "--no-renames",
            // A deleted file has no line at the head. A link that became a file, or a file
            // that became a link, is a deleted file and an added one.
            "--diff-filter=AMT",
            // Every file gets its lines, also one that `.gitattributes` marks `-diff`.
            "--text",
            // No setting of the computer starts a program or changes what is printed.
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--ignore-submodules=all",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            // The files of the app folder, by their path from it.
            "--relative",
            start.trim(),
            head,
            "--",
        ],
    );
    command
        // This variable could add lines of context around each change.
        .env_remove("GIT_DIFF_OPTS")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "none")
        .stdout(Stdio::piped());
    let mut child = command.spawn().ok()?;
    // The diff of a large pull request is read line by line and never held as a whole.
    let mut diff = std::io::BufReader::new(child.stdout.take()?);
    let mut added = AddedLines::new();
    // The file of the hunks being read, when `keep` takes it.
    let mut file: Option<String> = None;
    // The lines of the hunk that are still to come. A line of a file can read as a
    // header of the diff, so the lines of a hunk are counted, not looked at.
    let mut in_hunk = 0_u64;
    let mut line = Vec::new();
    loop {
        line.clear();
        match diff.read_until(b'\n', &mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
        if in_hunk > 0 {
            // `\ No newline at end of file` is no line of the file.
            if !line.starts_with(b"\\") {
                in_hunk -= 1;
            }
        } else if let Some(path) = line.strip_prefix(b"+++ ") {
            // Git puts a tab after a name with a space in it, and quotes a name with a
            // quote, a backslash, a tab or a line break in it.
            let path = String::from_utf8_lossy(path);
            let path = path.trim_end_matches(['\n', '\r']);
            let path = path.strip_suffix('\t').unwrap_or(path);
            let path = unquote(path);
            file = path
                .strip_prefix("b/")
                .filter(|path| keep(path))
                .map(str::to_owned);
        } else if let Some((removed, first, count)) = hunk(&line) {
            in_hunk = u64::from(removed) + u64::from(count);
            if let Some(file) = &file
                && count > 0
            {
                let last = first.saturating_add(count - 1);
                added.entry(file.clone()).or_default().push((first, last));
            }
        }
    }
    child
        .wait()
        .is_ok_and(|status| status.success())
        .then_some(added)
}

/// `path` as git quotes it in a header of a diff: between `"`, with `\` before a quote, a
/// backslash and a control character, and the bytes of other characters in octal, such
/// as `\303\251`. A path without quotes is as it is.
#[cfg(feature = "push")]
fn unquote(path: &str) -> std::borrow::Cow<'_, str> {
    let Some(inner) = path
        .strip_prefix('"')
        .and_then(|path| path.strip_suffix('"'))
    else {
        return path.into();
    };
    let mut bytes = Vec::with_capacity(inner.len());
    let mut rest = inner.bytes();
    while let Some(byte) = rest.next() {
        if byte != b'\\' {
            bytes.push(byte);
            continue;
        }
        let escaped = match rest.next() {
            Some(b'a') => 0x07,
            Some(b'b') => 0x08,
            Some(b't') => b'\t',
            Some(b'n') => b'\n',
            Some(b'v') => 0x0b,
            Some(b'f') => 0x0c,
            Some(b'r') => b'\r',
            Some(digit @ b'0'..=b'7') => {
                let mut value = u32::from(digit - b'0');
                for _ in 0..2 {
                    match rest.clone().next() {
                        Some(digit @ b'0'..=b'7') => {
                            rest.next();
                            value = value * 8 + u32::from(digit - b'0');
                        }
                        _ => break,
                    }
                }
                value as u8
            }
            Some(other) => other,
            None => break,
        };
        bytes.push(escaped);
    }
    String::from_utf8_lossy(&bytes).into_owned().into()
}

/// The header of a hunk, `@@ -12,3 +14,2 @@`: how many lines it removes, the first line
/// it adds and how many lines it adds. A count that is left out is 1.
#[cfg(feature = "push")]
fn hunk(line: &[u8]) -> Option<(u32, u32, u32)> {
    let line = std::str::from_utf8(line.strip_prefix(b"@@ -")?).ok()?;
    let (old, rest) = line.split_once(" +")?;
    let (new, _) = rest.split_once(" @@")?;
    let range = |range: &str| -> Option<(u32, u32)> {
        match range.split_once(',') {
            Some((first, count)) => Some((first.parse().ok()?, count.parse().ok()?)),
            None => Some((range.parse().ok()?, 1)),
        }
    };
    let ((_, removed), (first, count)) = (range(old)?, range(new)?);
    Some((removed, first, count))
}

/// Reads the branch and commit of the app in `root`.
pub(crate) fn read(root: &Path) -> Git {
    let started = crate::program::command("git")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok();
    if !started {
        return Git::NoGit;
    }
    if git(root, &["rev-parse", "--is-inside-work-tree"])
        .as_deref()
        .map(str::trim)
        != Some("true")
    {
        return Git::NotARepository;
    }
    let text = |args: &[&str]| {
        git(root, args)
            .map(|out| out.trim().to_owned())
            .filter(|out| !out.is_empty())
    };
    Git::Repository {
        // Works before the first commit too, and fails for a detached HEAD.
        branch: text(&["symbolic-ref", "--short", "-q", "HEAD"]),
        commit: text(&["rev-parse", "--short", "-q", "--verify", "HEAD"]),
    }
}

/// Counts the commits of the last [`CHURN_DAYS`] days for each folder, finds when each
/// was last touched, and counts the commits that touched two modules. `folders` name
/// the folders as the churn is kept, and `dirs` are the same folders on disk, also
/// outside `root`. `names` holds the module name of each folder. A folder that is not
/// in the repository of `root`, or that is in a repository of its own, has no churn and
/// counts for no pair.
pub(crate) fn history(
    root: &Path,
    folders: &[String],
    dirs: &[PathBuf],
    names: &[&str],
) -> History {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |now| now.as_secs() as i64);
    let found = prefix(root).and_then(|prefix| {
        // The folders as the file system reads them, also through a link.
        let base = std::fs::canonicalize(root).ok()?;
        let found = dirs.iter().map(|dir| {
            let dir = std::fs::canonicalize(dir).ok()?;
            let found = in_repository(&prefix, from_base(&base, &dir)?)?;
            // A `.git` in the folder or above it, below the top, starts another repository.
            let depth = found.path.split('/').count();
            let mut below_top = dir.ancestors().take(depth);
            if below_top.any(|folder| folder.join(".git").exists()) {
                return None;
            }
            Some(found)
        });
        Some(found.collect())
    });
    history_from(
        root,
        "HEAD",
        period_before(now),
        None,
        folders,
        found,
        names,
    )
}

/// As [`history`], as it was at `commit`, a full SHA committed at `time`: the commits of
/// the [`CHURN_DAYS`] days before it, in its own history.
#[cfg(feature = "push")]
pub(crate) fn history_at(
    root: &Path,
    commit: &str,
    time: i64,
    folders: &[String],
    names: &[&str],
) -> History {
    // The folders of a past commit, which the checkout may not hold: by their names.
    let found = prefix(root).map(|prefix| {
        let found = folders.iter().map(|folder| {
            let folder = Path::new(folder);
            let parts = folder.components().map(|part| match part {
                Component::Normal(name) => Some(name.to_owned()),
                _ => None,
            });
            in_repository(&prefix, parts.collect::<Option<_>>()?)
        });
        found.collect()
    });
    // An older commit can carry a later date, such as after a clock was set right. It is
    // not in the 30 days before this one.
    history_from(
        root,
        commit,
        period_before(time),
        Some(time),
        folders,
        found,
        names,
    )
}

/// A module folder in the repository.
#[derive(Debug)]
struct Found {
    /// The folder relative to the app folder, with `/` and `..`, as git takes a path.
    pathspec: OsString,
    /// The folder relative to the top of the repository, with `/`, as `git log` prints it.
    path: String,
}

/// The folder of the app relative to the top of its repository, as names. Empty at the
/// top. `None` when git cannot tell.
fn prefix(root: &Path) -> Option<Vec<String>> {
    let prefix = git(root, &["rev-parse", "--show-prefix"])?;
    // Only the line break that ends the output: a name can end with one too.
    let prefix = prefix.strip_suffix('\n')?;
    let prefix = match cfg!(windows) {
        true => prefix.strip_suffix('\r').unwrap_or(prefix),
        false => prefix,
    };
    Some(
        prefix
            .split('/')
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect(),
    )
}

/// The names that lead from `base` to `dir`, both whole paths, with `..` for each step up.
/// `None` when the two have no common start, such as on two drives.
fn from_base(base: &Path, dir: &Path) -> Option<Vec<OsString>> {
    let base: Vec<Component<'_>> = base.components().collect();
    let dir: Vec<Component<'_>> = dir.components().collect();
    let common = base.iter().zip(&dir).take_while(|(a, b)| a == b).count();
    if common == 0 {
        return None;
    }
    let up = (common..base.len()).map(|_| OsString::from(".."));
    let down = dir[common..].iter().map(|part| part.as_os_str().to_owned());
    Some(up.chain(down).collect())
}

/// The folder at `parts` from the app folder, whose path from the top of the repository
/// starts with `prefix`. `None` when it is the top or is above it.
fn in_repository(prefix: &[String], parts: Vec<OsString>) -> Option<Found> {
    let mut path = prefix.to_vec();
    let mut pathspec = OsString::new();
    for part in parts {
        match part.to_str() {
            Some("..") => {
                path.pop()?;
            }
            _ => path.push(part.to_string_lossy().into_owned()),
        }
        if !pathspec.is_empty() {
            pathspec.push("/");
        }
        pathspec.push(part);
    }
    (!path.is_empty() && !pathspec.is_empty()).then(|| Found {
        pathspec,
        path: path.join("/"),
    })
}

/// The start of the [`CHURN_DAYS`] days before `time`. Both are seconds since 1970.
fn period_before(time: i64) -> i64 {
    time - i64::from(CHURN_DAYS) * 86_400
}

/// The end of a `git log` call that gives each commit as a marker with its time, then
/// the files it touched, relative to the top of the repository. Each part ends with a
/// NUL, so a path is as it is: git would otherwise put a path with a quote or a tab in
/// quotes. [`each_commit`] reads the output.
const LOG_OF_FILES: [&str; 7] = [
    "--format=%x01%ct",
    "-z",
    // The first commit of a repository lists its files, whatever `log.showRoot` says.
    "--root",
    // A setting can print the state of the signature, and start a program for it.
    "--no-show-signature",
    "--name-only",
    // A moved file counts for the folder it left and the one it joined. Finding a
    // rename compares file contents, which a clone without blobs has to download.
    "--no-renames",
    "--",
];

/// Adds one commit that touched the modules `names` to the count of each pair of them.
/// Two folders can carry one module name: that is one module here.
fn count_together<'a>(pairs: &mut BTreeMap<[&'a str; 2], u32>, mut names: Vec<&'a str>) {
    names.sort_unstable();
    names.dedup();
    if names.len() > MAX_MODULES_TOGETHER {
        return;
    }
    for (index, first) in names.iter().enumerate() {
        for second in &names[index + 1..] {
            *pairs.entry([first, second]).or_default() += 1;
        }
    }
}

/// Reads `log`, the output of a `git log` that ends with [`LOG_OF_FILES`] and `folders`.
/// Calls `count` for each commit with its time and the folders it touched, as places in
/// `folders`, sorted and each once. One commit is held at a time.
///
/// The output is a row of parts that each end with a NUL, which no path holds. A commit
/// starts with a header, `\x01` and its time. Its first path follows one line break, and
/// the next paths follow nothing. Git lists only paths below a folder of `folders`, so a
/// path has a `/` and is never a number: no path reads as a header, also when its name
/// starts with `\x01` or with a line break.
fn each_commit(log: &str, folders: &[String], mut count: impl FnMut(i64, &[usize])) {
    let mut commit: Option<(i64, Vec<usize>)> = None;
    let mut done = |commit: Option<(i64, Vec<usize>)>| {
        if let Some((time, mut touched)) = commit {
            touched.sort_unstable();
            touched.dedup();
            count(time, &touched);
        }
    };
    let mut first = false;
    for part in log.split('\0') {
        let time = part
            .strip_prefix('\u{1}')
            .and_then(|time| time.parse().ok());
        if let Some(time) = time {
            done(commit.replace((time, Vec::new())));
            first = true;
            continue;
        }
        // Exactly one line break is the separator. A second one belongs to the path.
        let file = match std::mem::take(&mut first) {
            true => part.strip_prefix('\n').unwrap_or(part),
            false => part,
        };
        let folder = folders.iter().position(|folder| {
            file.strip_prefix(folder.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
        });
        if let (Some(folder), Some((_, touched))) = (folder, commit.as_mut()) {
            touched.push(folder);
        }
    }
    done(commit);
}

/// The churn of `folders`, and the pairs of the modules `names` that changed together,
/// in the history of `from`, counting the commits dated at
/// `since` or later, in seconds since 1970. The date of every commit of the history is
/// read: a commit dated before `since` does not hide older commits that are dated after
/// it, such as after a clock was set right. With `until`, the history is that of a past
/// commit, and no commit after that date counts. `found` holds where git finds each of
/// `folders`, and is `None` when git cannot tell for any.
fn history_from(
    root: &Path,
    from: &str,
    since: i64,
    until: Option<i64>,
    folders: &[String],
    found: Option<Vec<Option<Found>>>,
    names: &[&str],
) -> History {
    let mut churn: BTreeMap<String, Churn> = BTreeMap::new();
    let mut together: BTreeMap<[&str; 2], u32> = BTreeMap::new();
    let Some(found) = found else {
        return History {
            churn,
            co_changes: None,
        };
    };
    // Each folder in the repository, by its place in `folders`.
    let inside: Vec<(usize, Found)> = found
        .into_iter()
        .enumerate()
        .filter_map(|(place, found)| Some((place, found?)))
        .collect();
    if inside.is_empty() {
        return History {
            churn,
            co_changes: Some(Vec::new()),
        };
    }
    let paths: Vec<String> = inside.iter().map(|(_, found)| found.path.clone()).collect();

    // A path is a path: a name that starts with `:` or holds `*` is no pattern.
    let mut options = vec!["--literal-pathspecs"];
    // A past commit is counted in its own history, not in one that stands in for it.
    if until.is_some() {
        options.push("--no-replace-objects");
    }
    // A number of this size is seconds since 1970 to git.
    let until = until.map(|until| format!("--until={until}"));
    // First the commits of the period, by their date alone. `--since` stops at the first
    // commit before the date. Git from 2.37 can walk the whole history and keep the
    // commits after it. An older Git gives every commit, and those before the date are
    // dropped here.
    let whole = format!("--since-as-filter={since}");
    let dated = |since: Option<&str>| {
        let mut args = options.to_vec();
        args.extend(["log", from]);
        args.extend(since);
        args.extend(until.as_deref());
        // The app can hold a file named as the commit, such as `HEAD`.
        args.extend(["--format=%H %ct", "--no-show-signature", "--"]);
        git(root, &args)
    };
    let dated = dated(Some(&whole)).or_else(|| dated(None));
    // Without the commits or their files, the pairs are not known. They are not none.
    let mut read = dated.is_some();
    let dated = dated.unwrap_or_default();
    let mut commits = String::new();
    for (commit, time) in dated.lines().filter_map(|line| line.split_once(' ')) {
        if time.parse::<i64>().is_ok_and(|time| time >= since) {
            commits.push_str(commit);
            commits.push('\n');
        }
    }
    // Then the files of those commits only. Asking for the folders in the walk itself
    // would compare the trees of every commit of the history. Without a commit, git
    // would take `HEAD`.
    let log = if commits.is_empty() {
        String::new()
    } else {
        let mut args = options.to_vec();
        args.extend(["log", "--no-walk", "--stdin"]);
        args.extend(LOG_OF_FILES);
        let mut command = command(root, &args);
        command.args(inside.iter().map(|(_, found)| &found.pathspec));
        let log = output_with_input(command, &commits);
        read &= log.is_some();
        log.unwrap_or_default()
    };
    each_commit(&log, &paths, |time, touched| {
        let touched: Vec<usize> = touched.iter().map(|path| inside[*path].0).collect();
        for folder in &touched {
            let entry = churn.entry(folders[*folder].clone()).or_default();
            entry.commits += 1;
            // The commits come in no order of time.
            entry.last_commit = entry.last_commit.max(Some(time));
        }
        let touched = touched.iter().filter_map(|folder| names.get(*folder));
        count_together(&mut together, touched.copied().collect());
    });

    // A folder that was quiet in the window: when was it touched at all? As in the
    // window, a commit counts also on a branch whose change a merge did not keep, and
    // a merge does not.
    for (folder, found) in &inside {
        let folder = &folders[*folder];
        if churn.contains_key(folder) {
            continue;
        }
        let mut args = options.to_vec();
        args.extend(["log", "-1", "--full-history", "--no-merges"]);
        args.extend(["--format=%ct", "--no-show-signature", from]);
        args.extend(until.as_deref());
        args.push("--");
        let mut command = command(root, &args);
        command.arg(&found.pathspec);
        let last = output(command).and_then(|time| time.trim().parse().ok());
        churn.insert(
            folder.clone(),
            Churn {
                commits: 0,
                last_commit: last,
            },
        );
    }
    let co_changes = together.into_iter().map(|(modules, commits)| CoChange {
        modules: modules.map(str::to_owned),
        commits,
    });
    History {
        churn,
        co_changes: read.then(|| co_changes.collect()),
    }
}

/// For each folder in `dirs`, the files git cannot restore: changed, staged,
/// added, deleted and untracked. Ignored files are left out. `None` for a folder
/// git cannot tell about: outside the repository of `root`, a repository of its
/// own such as a submodule, or every folder when git fails.
pub(crate) fn uncommitted(root: &Path, dirs: &[PathBuf]) -> Vec<Option<u32>> {
    let unknown = vec![None; dirs.len()];
    let Some(top) = git(root, &["rev-parse", "--show-toplevel"])
        .and_then(|top| std::fs::canonicalize(top.trim_end_matches(['\n', '\r'])).ok())
    else {
        return unknown;
    };
    // Each folder relative to the top of the repository, with `/`, as git prints
    // the paths of a status. A folder in a repository of its own, such as a
    // submodule, has a `.git` in it or above it below the top: this status does not
    // list its files.
    let relative: Vec<Option<String>> = dirs
        .iter()
        .map(|dir| {
            let dir = std::fs::canonicalize(dir).ok()?;
            let nested = dir
                .ancestors()
                .take_while(|folder| *folder != top)
                .any(|folder| folder.join(".git").exists());
            if nested {
                return None;
            }
            let parts: Vec<String> = dir
                .strip_prefix(&top)
                .ok()?
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            (!parts.is_empty()).then(|| parts.join("/"))
        })
        .collect();
    let mut counts: Vec<Option<u32>> = relative
        .iter()
        .map(|folder| folder.as_ref().map(|_| 0))
        .collect();
    let mut args = vec![
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=all",
        "--no-renames",
        "--",
    ];
    args.extend(relative.iter().flatten().map(String::as_str));
    if args.len() == 6 {
        return counts;
    }
    let Some(status) = git(&top, &args) else {
        return unknown;
    };
    for entry in status.split('\0') {
        // `XY path`: two status letters, a space, the path from the top.
        let Some(path) = entry.get(3..) else {
            continue;
        };
        for (folder, count) in relative.iter().zip(counts.iter_mut()) {
            let Some(rest) = folder
                .as_deref()
                .and_then(|folder| path.strip_prefix(folder))
            else {
                continue;
            };
            match rest {
                // The folder itself is listed: it is a repository of its own, whose
                // files this status does not list.
                "" | "/" => *count = None,
                _ if rest.starts_with('/') => {
                    if let Some(count) = count {
                        *count += 1;
                    }
                }
                _ => {}
            }
        }
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_commit_counts_for_each_pair_of_its_modules_unless_it_touches_more_than_ten() {
        let names: Vec<String> = (0..11).map(|n| format!("Module{n:02}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut pairs = BTreeMap::new();
        // Two folders of one module name are one module.
        count_together(&mut pairs, vec!["Checkout", "Billing", "Checkout"]);
        count_together(&mut pairs, vec!["Billing"]);
        count_together(&mut pairs, names.clone());
        assert_eq!(pairs, BTreeMap::from([(["Billing", "Checkout"], 1)]));
        count_together(&mut pairs, names[..10].to_vec());
        assert_eq!(pairs.len(), 1 + 45);
    }
}
