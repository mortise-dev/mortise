//! Reading one app folder into a snapshot.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::boundary::links::{self, Cycle, Link, ModuleSource};
use crate::boundary::rules::{self, CoverageSettings, Rules, RulesSource};
use crate::boundary::tables::{self, ModuleTables, TableReads};
use crate::findings::{self, DEFAULT_COVERAGE_LIMIT, Findings, Subject};
use crate::modules::clover::{self, Coverage};
use crate::modules::code::propose_codes;
use crate::modules::composer::{Lock, Version};
use crate::modules::git::{self, CoChange, Git};
use crate::modules::junit::{self, TestDurationFault, TestDurationRead};
use crate::modules::kind::Kinds;
use crate::modules::layout::Layout;
use crate::modules::module::{Module, ModuleState, ReadCache, find_modules};
use crate::modules::phpstan::{self, StaticAnalysisFault, StaticAnalysisRead};
use crate::modules::{ReportRoot, in_folder, report_folder};
use crate::package::PackageData;

#[cfg(feature = "watch")]
pub(crate) mod live;

const LARAVEL: &str = "laravel/framework";
const PACKAGE: &str = "nwidart/laravel-modules";
const ACTUATOR: &str = "nwidart/laravel-actuator";

/// The largest file that [`read_regular`] reads, in bytes.
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// The bytes of a file that a path of the app names. Such a path can name a pipe or a
/// device, which could block the read or never end, so only a regular file is opened, up
/// to 64 MiB.
pub(crate) fn read_regular(path: &Path) -> std::io::Result<Vec<u8>> {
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

/// The bytes of the file `name` in the folder `base`, such as `composer.lock` in the app
/// folder. The path passes [`inside_app`], so no link is followed, and [`read_regular`]
/// reads it. A path that fails the check is an error with the reason.
pub(crate) fn read_in(base: &Path, name: &str) -> std::io::Result<Vec<u8>> {
    read_regular(&inside_app(base, Path::new(name)).map_err(std::io::Error::other)?)
}

/// True when `name` in the folder `base` is a regular file reached through no link.
pub(crate) fn is_file_in(base: &Path, name: &str) -> bool {
    inside_app(base, Path::new(name)).is_ok_and(|path| path.is_file())
}

/// The path that Mortise opens for `path`, a folder or a file that `config/modules.php`
/// of the app in `root` names. `None` when it opens nothing there.
///
/// Inside the app folder the path must pass [`inside_app`], and the path it checked is
/// opened. Outside, it is a layout the user chose, read where the system finds it, but no
/// part below the deepest folder it shares with the app folder may be a link. On Windows
/// a junction counts as a link. The parts are asked for one by one, without following a
/// link, so a junction, a short name or another spelling of a folder never leads past a
/// link. Before that walk, the text refuses what the walk itself would open: a path that
/// is not absolute, a server other than the share of the app folder, a device of Windows.
pub(crate) fn reach(root: &Path, path: &Path) -> Option<PathBuf> {
    use std::path::{Component, Prefix};
    let root = lexical(root);
    if let Ok(inside) = lexical(path).strip_prefix(&root) {
        return inside_app(&root, inside).ok();
    }
    // Windows resolves `..` on the text. Unix resolves it as it walks, below.
    let path = if cfg!(windows) {
        lexical(path)
    } else {
        path.to_owned()
    };
    // A server and a share are found in any case.
    let server = |part: Component<'_>| match part {
        Component::Prefix(prefix) => match prefix.kind() {
            Prefix::UNC(host, share) | Prefix::VerbatimUNC(host, share) => Some(format!(
                r"{}\{}",
                host.to_string_lossy().to_lowercase(),
                share.to_string_lossy().to_lowercase()
            )),
            _ => None,
        },
        _ => None,
    };
    let share = root.components().next().and_then(server);
    let refused = !path.is_absolute()
        || path.components().any(|part| match part {
            Component::Prefix(prefix) => {
                !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
                    && (server(part).is_none() || server(part) != share)
            }
            Component::Normal(name) => cfg!(windows) && is_device(&name.to_string_lossy()),
            _ => false,
        });
    if refused {
        return None;
    }
    // The folders that the path shares with the app folder, as written: the user chose them.
    let shared = path
        .components()
        .zip(root.components())
        .take_while(|(part, of_root)| part == of_root)
        .count();
    let mut parts = path.components();
    let mut walked: PathBuf = parts.by_ref().take(shared).collect();
    let mut below = 0;
    for part in parts {
        match part {
            Component::Normal(name) => {
                walked.push(name);
                below += 1;
                if std::fs::symlink_metadata(&walked).is_ok_and(|found| found.is_symlink()) {
                    return None;
                }
            }
            Component::ParentDir if below > 0 => {
                walked.pop();
                below -= 1;
            }
            // Unix follows `link/..` to the parent of the target: a shared folder that is
            // a link is resolved first, where the system would go.
            Component::ParentDir => {
                if std::fs::symlink_metadata(&walked).is_ok_and(|found| found.is_symlink()) {
                    walked = std::fs::canonicalize(&walked).ok()?;
                }
                walked.pop();
            }
            Component::Prefix(_) | Component::RootDir => walked.push(part),
            Component::CurDir => {}
        }
    }
    Some(walked)
}

/// The file in the app in `root` that `named` stands for, a path that a file of the
/// repository holds. It must be relative, stay inside the app folder and pass through no
/// link. The error is the reason, as text for a fault.
///
/// The form of the path is checked on its text, before any access to a disk or a
/// network: on Windows a path on a server, on a drive or from the root, in any spelling,
/// and the name of a device are refused there. A link is refused without being
/// followed: its target can be anywhere. Use it for every path that the repository
/// chooses, and [`read_regular`] to read what it gives: open the path it returns, not
/// `named`, which can still hold a `..`.
pub(crate) fn inside_app(root: &Path, named: &Path) -> Result<PathBuf, String> {
    use std::path::Component;
    let wrong = || Err("it is not a relative path inside the app folder".to_owned());
    // A prefix is `C:`, `\\server\share`, `\\?\` or `\\.\`. `C:x` and `\x` are not
    // absolute on Windows, and still leave the app folder.
    let leaves = named.components().any(|part| match part {
        Component::Prefix(_) | Component::RootDir => true,
        Component::Normal(name) => cfg!(windows) && is_device(&name.to_string_lossy()),
        Component::CurDir | Component::ParentDir => false,
    });
    if leaves {
        return wrong();
    }
    let path = lexical(&root.join(named));
    if !path.starts_with(lexical(root)) {
        return wrong();
    }
    // Each part is asked for itself, from the app folder down, so no link is followed.
    // The path is walked as it is written: a system that follows `link/..` to the parent
    // of the target meets the link here first. Every part of `path` is among them.
    let mut part = lexical(root);
    for name in named.components() {
        match name {
            Component::ParentDir => {
                part.pop();
                continue;
            }
            Component::Normal(name) => part.push(name),
            _ => continue,
        }
        if std::fs::symlink_metadata(&part).is_ok_and(|found| found.file_type().is_symlink()) {
            return Err("it goes through a link".to_owned());
        }
    }
    Ok(path)
}

/// True when Windows reads `name`, one part of a path, as a device: `NUL`, `con.txt`,
/// `COM1`, `NUL:`. The part before the first `.` or `:` counts, in any case, without the
/// spaces at its end.
fn is_device(name: &str) -> bool {
    let stem = name
        .split(['.', ':'])
        .next()
        .unwrap_or(name)
        .trim_end_matches(' ');
    let numbered = |port: &str| {
        stem.get(..3)
            .is_some_and(|start| start.eq_ignore_ascii_case(port))
            && matches!(
                &stem[3..],
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
    };
    ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"]
        .iter()
        .any(|device| stem.eq_ignore_ascii_case(device))
        || numbered("COM")
        || numbered("LPT")
}

/// The coverage report an app's coverage figures come from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoverageReport {
    /// The clover file. Absolute.
    pub path: PathBuf,
    /// When the file was written, in seconds since 1970.
    pub written: Option<i64>,
    /// The files of the report with their statement lines, from the same read as the
    /// coverage of the modules. Empty unless [`ReadOptions::statement_lines`] asked for
    /// them. They never leave the computer.
    #[serde(skip)]
    pub(crate) files: Vec<clover::FileCoverage>,
    /// The paths of `files` are from the app folder, as [`ReadOptions::report_root`] gave
    /// them.
    #[serde(skip)]
    pub(crate) from_app: bool,
    /// A file of the report has statement lines, also one that the read dropped because it
    /// is outside [`ReadOptions::report_root`].
    #[serde(skip)]
    pub(crate) has_lines: bool,
}

/// Everything Mortise knows about an app from one read of its folder.
///
/// A snapshot is never changed. A later read gives a new one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSnapshot {
    /// The app folder: the one that holds `artisan`. Absolute.
    pub root: PathBuf,
    /// The name of the app folder.
    pub name: String,
    /// The version of `laravel/framework`. Absent when the lock file does not list it.
    pub laravel: Option<Version>,
    /// The version of `nwidart/laravel-modules`.
    pub package: Version,
    /// The version of `nwidart/laravel-actuator`, when the app has it.
    pub actuator: Option<Version>,
    /// `APP_URL` from `.env`, to propose the base URL of an environment.
    pub app_url: Option<String>,
    /// `APP_ENV` from `.env`. It tells Mortise to ask before a command in production.
    /// `APP_URL` and `APP_ENV` are the only lines Mortise reads from that file. A `.env`
    /// that is a link is not read and counts as `production`.
    pub app_env: Option<String>,
    pub layout: Layout,
    /// The modules, sorted by name.
    pub modules: Vec<Module>,
    /// The coverage report, when one was found.
    pub coverage_report: Option<CoverageReport>,
    pub git: Git,
    /// The pairs of modules that changed in the same commits of the last 30 days, sorted
    /// by the names. `None` when the folder is not in a git repository, or git could not
    /// give its history.
    #[serde(default)]
    pub co_changes: Option<Vec<CoChange>>,
    /// Which module uses which, by the name of the module that uses and then of the
    /// one that is used.
    pub links: Vec<Link>,
    /// The groups of modules that are on and use each other.
    pub cycles: Vec<Cycle>,
    /// Which module reads the tables of which, by `from` and then `to`. Empty when the
    /// rule own tables only is off.
    #[serde(default)]
    pub table_reads: Vec<TableReads>,
    /// The boundary rules the links were checked against.
    pub rules: Rules,
    pub rules_source: RulesSource,
    /// Why the `coverage` object of `mortise.json` is ignored, when it cannot be read.
    /// The parser's message. Coverage then comes from the settings.
    pub coverage_ignored: Option<String>,
    /// The files of PHPStan that gave no count, and why. Empty when the read took no
    /// static analysis.
    #[serde(default)]
    pub static_analysis_faults: Vec<StaticAnalysisFault>,
    /// The PHPStan report that `mortise.json` names, also when it is not there yet or
    /// cannot be read. Absolute. `None` for a path outside the app folder or through a
    /// link, and for a report given to the read. The window watches it.
    #[serde(default)]
    pub static_analysis_report: Option<PathBuf>,
    /// Why no test duration was read. Empty when the read took none.
    #[serde(default)]
    pub test_duration_faults: Vec<TestDurationFault>,
    /// The keys under `rules` in `mortise.json` that this version does not know, so that
    /// a newer version may report more.
    #[serde(default)]
    pub unknown_rules: Vec<String>,
    /// What the rules and the checks on files found.
    pub findings: Findings,
    /// What `mortise check` without flags finds in this folder. It leaves out what the
    /// package said, and takes coverage from `mortise.json` and the flags of the read,
    /// not from the settings of the window.
    #[serde(default)]
    pub check_findings: Findings,
    /// The coverage report `mortise check` reads, when it is another file than
    /// `coverage_report`. Absolute.
    #[serde(default)]
    pub check_coverage_report: Option<PathBuf>,
    /// A module covered less than this many per cent is a warning.
    pub coverage_limit: u8,
    /// What the package said in the reads the user started, from [`ReadOptions::package`].
    /// The read fills in the tables of each module's ran migrations.
    pub package_data: PackageData,
}

impl AppSnapshot {
    /// How many modules are turned on.
    pub fn modules_on(&self) -> usize {
        self.modules
            .iter()
            .filter(|module| module.state == ModuleState::On)
            .count()
    }

    /// Files in all modules together.
    pub fn files(&self) -> u64 {
        self.modules.iter().map(|module| module.files).sum()
    }

    /// Lines of PHP in all modules together.
    pub fn lines(&self) -> u64 {
        self.modules.iter().map(|module| module.lines).sum()
    }

    /// Tests in all modules together.
    pub fn tests(&self) -> u32 {
        self.modules.iter().map(|module| module.tests).sum()
    }

    /// The coverage of all modules together. `None` when no module has a figure.
    pub fn coverage(&self) -> Option<Coverage> {
        let mut total: Option<Coverage> = None;
        for coverage in self.modules.iter().filter_map(|module| module.coverage) {
            total.get_or_insert_default().add(coverage);
        }
        total
    }

    /// The link from one module to another, if the first uses the second.
    pub fn link(&self, from: &str, to: &str) -> Option<&Link> {
        self.links
            .iter()
            .find(|link| link.from == from && link.to == to)
    }

    /// The module of the circle of `module` that `module` uses directly: the link a
    /// circle finding opens on. `None` when `module` is in no circle.
    pub fn circle_neighbour(&self, module: &str) -> Option<&str> {
        crate::boundary::links::circle_neighbour(&self.links, module)
    }

    /// The links of modules that `name` uses.
    pub fn uses<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Link> {
        self.links.iter().filter(move |link| link.from == name)
    }

    /// The links of modules that use `name`.
    pub fn used_by<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Link> {
        self.links.iter().filter(move |link| link.to == name)
    }

    /// The links that break a rule.
    pub fn problem_links(&self) -> impl Iterator<Item = &Link> {
        self.links
            .iter()
            .filter(|link| link.is_problem(&self.rules))
    }

    /// The modules that carry a circle `name` is in without carrying it, by name. Empty
    /// while "No circular use" is off, because then no circle is a finding.
    pub fn circles_counted_elsewhere<'a>(&'a self, name: &str) -> Vec<&'a str> {
        let mut carriers: Vec<&str> = Vec::new();
        if self.rules.no_circular_use {
            for cycle in &self.cycles {
                let member = cycle.modules.iter().any(|module| module == name);
                if member && cycle.carrier != name && !carriers.contains(&cycle.carrier.as_str()) {
                    carriers.push(&cycle.carrier);
                }
            }
        }
        carriers.sort_unstable();
        carriers
    }

    /// The module with this name.
    pub fn module(&self, name: &str) -> Option<&Module> {
        self.modules.iter().find(|module| module.name == name)
    }

    /// The code of every module, by module name. Store it, and pass it to the next read.
    pub fn codes(&self) -> BTreeMap<String, String> {
        self.modules
            .iter()
            .map(|module| (module.name.clone(), module.code.clone()))
            .collect()
    }

    /// The modules folder as the user writes it: relative to the app folder when it
    /// is inside it, with `/` between the parts.
    pub fn modules_dir_shown(&self) -> String {
        self.path_shown(&self.layout.modules_dir)
    }

    /// A path as the user writes it: relative to the app folder when it is inside it.
    pub fn path_shown(&self, path: &Path) -> String {
        shown(&self.root, path)
    }
}

/// `path` relative to `root` when it is inside it, else whole. Parts are joined with `/`
/// on every platform, so a line opens in an editor and in a CI log on Windows too.
/// `.` and `..` are resolved by name first, so `Modules/../../shared` is outside.
pub(crate) fn shown(root: &Path, path: &Path) -> String {
    use std::path::{Component, Prefix};
    let path = lexical(path);
    let rest = path.strip_prefix(lexical(root)).unwrap_or(&path);
    let mut start = String::new();
    let mut parts: Vec<String> = Vec::new();
    for component in rest.components() {
        match component {
            // `C:` or `\\server\share` on Windows. A verbatim `\\?\D:` or `\\?\UNC\server\share`
            // names the same folder as `D:` or `\\server\share`, and only those take `/`.
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => {
                    start = format!("{}:", char::from(drive));
                }
                Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
                    start = format!("//{}/{}", server.to_string_lossy(), share.to_string_lossy());
                }
                // Any other verbatim path or a device keeps its spelling: it needs `\`.
                Prefix::Verbatim(_) | Prefix::DeviceNS(_) => {
                    return path.to_string_lossy().into_owned();
                }
            },
            Component::RootDir => start.push('/'),
            other => parts.push(other.as_os_str().to_string_lossy().into_owned()),
        }
    }
    start + &parts.join("/")
}

/// `path` with `.` and `..` resolved by name, without asking the file system.
/// A `..` at the root stays at the root; a `..` at the start of a relative path stays.
pub(crate) fn lexical(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut parts: Vec<Component<'_>> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match parts.last() {
                Some(Component::Normal(_)) => {
                    parts.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => parts.push(component),
            },
            other => parts.push(other),
        }
    }
    parts.iter().collect()
}

/// Why a folder could not be read as an app.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    /// The folder has no `artisan` file and no `composer.json` that requires `laravel/framework`.
    #[error("{} is not a Laravel app", root.display())]
    NotLaravel { root: PathBuf },
    /// The folder has no `composer.lock`, so no version can be read.
    #[error("{} has no composer.lock", root.display())]
    NoLock { root: PathBuf },
    /// `composer.lock` has no entry for `nwidart/laravel-modules`.
    #[error("{} does not use nwidart/laravel-modules", root.display())]
    NoPackage { root: PathBuf },
    /// `composer.lock` is not valid JSON.
    #[error("{} is not valid JSON: {message}", path.display())]
    InvalidLock { path: PathBuf, message: String },
    /// The coverage report given for the read, such as with `mortise check --coverage`,
    /// cannot be read or is no clover report.
    #[error("cannot read the coverage report {}: {message}", path.display())]
    CoverageReport { path: PathBuf, message: String },
    #[error("cannot read {}: {source}", path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

/// `APP_ENV` from the `.env` file of the app in `root`, read now. A confirmation
/// checks it again just before a destructive command starts. A `.env` that is a link is
/// not read and counts as `production`: it can be the file of a production server.
pub fn read_app_env(root: &Path) -> Option<String> {
    read_env(root).1
}

/// `APP_URL` and `APP_ENV` from the `.env` file of the app, in one read.
/// No other line is looked at.
fn read_env(root: &Path) -> (Option<String>, Option<String>) {
    let path = root.join(".env");
    match read_in(root, ".env").map(String::from_utf8) {
        Ok(Ok(env)) => (env_value(&env, "APP_URL"), env_value(&env, "APP_ENV")),
        // Not read, so a command asks first, as in production.
        _ if std::fs::symlink_metadata(path).is_ok_and(|found| found.is_symlink()) => {
            (None, Some("production".to_owned()))
        }
        _ => (None, None),
    }
}

/// The value of one name in the text of a `.env` file. As in dotenv, a later line
/// of the same name replaces an earlier one.
fn env_value(env: &str, name: &str) -> Option<String> {
    let value = env.lines().rev().find_map(|line| {
        let line = line.trim_start();
        let line = line.strip_prefix("export ").unwrap_or(line);
        line.strip_prefix(name)?.trim_start().strip_prefix('=')
    })?;
    let value = value.trim();
    let value = match value.chars().next() {
        // A quoted value ends at the closing quote.
        Some(quote @ ('"' | '\'')) => value[1..].split(quote).next().unwrap_or_default(),
        // A plain value ends where a comment starts.
        _ => value.split(" #").next().unwrap_or_default().trim_end(),
    };
    (!value.is_empty()).then(|| value.to_owned())
}

/// Reads the app in `root`. Reads only: nothing in the folder is changed and nothing is run.
pub fn read_app(root: &Path) -> Result<AppSnapshot, ReadError> {
    read_app_with(root, &BTreeMap::new())
}

/// Reads the app in `root`, keeping the codes its modules already have.
///
/// `codes` maps a module name to its code. A module that is not in it gets a new
/// code that differs from all of them.
pub fn read_app_with(
    root: &Path,
    codes: &BTreeMap<String, String>,
) -> Result<AppSnapshot, ReadError> {
    read_app_cached(
        root,
        codes,
        &ReadOptions::default(),
        &mut ReadCache::default(),
    )
}

/// What the user set for an app in Mortise, as far as reading it is concerned.
///
/// The coverage limit and report come, first to last, from `coverage_given`, from the
/// `coverage` object of `mortise.json`, and from `coverage_limit` and `coverage_report`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadOptions {
    /// A module covered less than this many per cent is a warning.
    pub coverage_limit: u8,
    /// The clover report, relative to the app folder or absolute. `None` looks in
    /// `phpunit.xml` and the usual places.
    pub coverage_report: Option<PathBuf>,
    /// Coverage given for this read only, such as the flags of `mortise check`. A value
    /// that is set wins over `mortise.json`.
    pub coverage_given: CoverageSettings,
    /// More clover reports of the same checkout, given for this read only, such as those of
    /// parallel test jobs. They are merged by line with the report of `coverage_given`, which
    /// they need. The snapshot names that first report. Only `mortise push` gives them.
    pub more_coverage_reports: Vec<PathBuf>,
    /// What the package said in the reads the user started. Kept in memory only.
    pub package: PackageData,
    /// Read no coverage report, even one that is there: for a commit whose tests did
    /// not run.
    pub no_coverage: bool,
    /// Keep the statement lines of each file of the coverage report, for the coverage of
    /// the lines that a pull request changes. Only `mortise push` asks.
    pub statement_lines: bool,
    /// What the read takes from PHPStan. Nothing, unless the caller asks.
    pub static_analysis: StaticAnalysisRead,
    /// What the read takes from a JUnit report. Nothing, unless the caller asks.
    pub test_durations: TestDurationRead,
    /// The app folder of the machine that made the reports, given for this read only. A file
    /// of a report then counts only for the module whose folder holds it from there, and
    /// two reports merge by that path. `None` looks for the folder of the module anywhere in
    /// the path of the file.
    pub report_root: Option<ReportRoot>,
}

impl Default for ReadOptions {
    fn default() -> Self {
        Self {
            coverage_limit: DEFAULT_COVERAGE_LIMIT,
            coverage_report: None,
            coverage_given: CoverageSettings::default(),
            more_coverage_reports: Vec::new(),
            package: PackageData::default(),
            no_coverage: false,
            statement_lines: false,
            static_analysis: StaticAnalysisRead::default(),
            test_durations: TestDurationRead::default(),
            report_root: None,
        }
    }
}

/// The app folder `root`, absolute, as the reads reach it, so that each check of a path
/// inside it judges the folder that is read. Unix follows `link/..` to the parent of the
/// link's target, while the checks resolve `..` on the text, so a root with a `..` has its
/// links resolved there. Windows resolves `..` on the text before any link, as the checks do.
pub(crate) fn real_root(root: &Path) -> std::io::Result<PathBuf> {
    let root = std::path::absolute(root)?;
    let climbs = root
        .components()
        .any(|part| part == std::path::Component::ParentDir);
    if cfg!(windows) || !climbs {
        return Ok(root);
    }
    std::fs::canonicalize(root)
}

/// Reads the app in `root`. Files that did not change since they were put in
/// `cache` are not read again.
pub fn read_app_cached(
    root: &Path,
    codes: &BTreeMap<String, String>,
    options: &ReadOptions,
    cache: &mut ReadCache,
) -> Result<AppSnapshot, ReadError> {
    let root = real_root(root).map_err(|source| ReadError::Io {
        path: root.to_owned(),
        source,
    })?;

    if !is_file_in(&root, "artisan") && !requires_laravel(&root) {
        return Err(ReadError::NotLaravel { root });
    }

    let lock_path = root.join("composer.lock");
    let lock = match read_in(&root, "composer.lock") {
        Ok(json) => Lock::parse(&json).map_err(|error| ReadError::InvalidLock {
            path: lock_path,
            message: error.to_string(),
        })?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(ReadError::NoLock { root });
        }
        Err(source) => {
            return Err(ReadError::Io {
                path: lock_path,
                source,
            });
        }
    };
    let Some(package) = lock.version(PACKAGE) else {
        return Err(ReadError::NoPackage { root });
    };

    let (layout, config) = Layout::read(&root);
    let kinds = Kinds::new(config.as_ref(), &layout.app_folder);
    let (found, status_entries) = find_modules(&root, &layout, &kinds, cache);

    // A code is kept once given. Only modules without one get a proposal.
    let taken: BTreeSet<String> = codes.values().cloned().collect();
    let new_names = found
        .iter()
        .map(|module| module.name.as_str())
        .filter(|name| !codes.contains_key(*name));
    let mut proposed = propose_codes(new_names, &taken).into_iter();
    let codes: Vec<String> = found
        .iter()
        .map(|module| match codes.get(&module.name) {
            Some(code) => code.clone(),
            None => proposed.next().unwrap_or_default(),
        })
        .collect();

    // A module's folder as git and the coverage report name it.
    let folders: Vec<String> = found
        .iter()
        .map(|module| shown(&root, &module.dir))
        .collect();

    // The rules, and the coverage settings that the app keeps beside them.
    let rules::RulesFile {
        rules,
        source: rules_source,
        coverage: in_file,
        coverage_ignored,
        phpstan: phpstan_in_file,
        tests: tests_in_file,
        unknown_rules,
    } = rules::load_file(&root);
    // `mortise check` without flags takes coverage from `mortise.json` only, never from
    // the settings of the window.
    let check_limit = options
        .coverage_given
        .limit
        .or(in_file.limit)
        .unwrap_or(DEFAULT_COVERAGE_LIMIT);
    let coverage_limit = options
        .coverage_given
        .limit
        .or(in_file.limit)
        .unwrap_or(options.coverage_limit);

    // The report the user named, if it is there; else the one Mortise finds.
    let resolve = |named: Option<&PathBuf>| {
        named
            .map(|path| root.join(path))
            .filter(|path| path.is_file())
            .or_else(|| clover::find_report(&root))
    };
    let lines = if options.statement_lines {
        clover::Lines::Keep
    } else {
        clover::Lines::Skip
    };
    // With the app folder of the machine that made a report, each file is named by its
    // path from the app folder, before any merge. A file outside it is dropped.
    let report_root = options.report_root.as_ref();
    let from_root = |files: Vec<clover::FileCoverage>| match report_root {
        None => files,
        Some(report_root) => files
            .into_iter()
            .filter_map(|mut file| {
                file.path = report_root.path_in_app(&file.path)?;
                Some(file)
            })
            .collect(),
    };
    let has_lines = std::cell::Cell::new(false);
    let from_app = |files: Vec<clover::FileCoverage>| {
        has_lines.set(has_lines.get() || files.iter().any(|file| !file.lines.is_empty()));
        from_root(files)
    };
    let parse = |path: PathBuf| {
        let xml = read_regular(&path).ok()?;
        Some((path, from_app(clover::read_report(&xml, lines).0)))
    };
    let named = in_file.report.as_ref().or(options.coverage_report.as_ref());
    // A report given for this read must be read; a fault is an error, not a fallback.
    let report = match &options.coverage_given.report {
        _ if options.no_coverage => None,
        Some(given) => {
            let mut paths: Vec<PathBuf> = std::iter::once(given)
                .chain(&options.more_coverage_reports)
                .map(|path| root.join(path))
                .collect();
            let fault = |path: &Path, message: String| ReadError::CoverageReport {
                path: path.to_owned(),
                message,
            };
            let read = |path: &Path, lines| {
                let xml = std::fs::read(path).map_err(|error| fault(path, error.to_string()))?;
                match clover::read_report(&xml, lines) {
                    (files, None) => Ok(from_app(files)),
                    (_, Some(message)) => Err(fault(path, message)),
                }
            };
            let files = if let [path] = &paths[..] {
                read(path, lines)?
            } else {
                // A merge goes by line, so each report must give the lines of each file
                // exactly. Each report is merged once read, so only one is in memory with
                // the merged files.
                let mut merge = clover::Merge::default();
                for (at, path) in paths.iter().enumerate() {
                    merge.add(at, read(path, clover::Lines::Exact)?);
                }
                merge.files()
            };
            Some((paths.swap_remove(0), files))
        }
        None => resolve(named).and_then(parse),
    };
    let has_lines = has_lines.get();
    // The report of `mortise check` can differ only when the window named one and
    // `mortise.json` names none. It is read only when it is another file.
    let check_report = match &options.coverage_report {
        Some(_)
            if !options.no_coverage
                && options.coverage_given.report.is_none()
                && in_file.report.is_none() =>
        {
            let path = resolve(None);
            (path != resolve(named)).then(|| path.and_then(parse))
        }
        _ => None,
    };
    let check_coverage_report = check_report
        .as_ref()
        .and_then(|check_report| check_report.as_ref().map(|(path, _)| path.clone()));
    let (report_path, report) = report.unzip();
    let report_folders: Vec<Option<String>> = found
        .iter()
        .map(|module| report_folder(&root, &module.dir, report_root.is_some()))
        .collect();
    let coverage_of = |report: Option<&Vec<clover::FileCoverage>>, folder: &Option<String>| {
        let folder = folder.as_deref()?;
        let mut total: Option<Coverage> = None;
        for file in report? {
            if in_folder(&file.path, folder, report_root.is_some()) {
                total.get_or_insert_default().add(file.coverage);
            }
        }
        total
    };

    // The classes that the files of a module declare, with or without those of its tests.
    fn declared(module: &crate::modules::module::FoundModule, tests: bool) -> BTreeSet<&str> {
        module
            .scan
            .sources
            .iter()
            .filter(|source| tests || !source.is_test)
            .flat_map(|source| &source.analysis.declares)
            .map(|declared| declared.class.as_str())
            .collect()
    }
    // Which module uses which, checked against the rules of the app.
    let sources: Vec<ModuleSource<'_>> = found
        .iter()
        .zip(&folders)
        .map(|(module, folder)| ModuleSource {
            name: &module.name,
            on: module.state != ModuleState::Off,
            namespace: &module.namespace,
            surface: module.surface.as_ref(),
            files: module
                .scan
                .sources
                .iter()
                // A test is not a boundary of the running app.
                .filter(|source| !source.is_test)
                .map(|source| {
                    (
                        format!("{folder}/{}", source.relative),
                        source.analysis.refs.as_slice(),
                    )
                })
                .collect(),
            declared: declared(module, true),
            declared_outside_tests: declared(module, false),
        })
        .collect();
    let (links, cycles) = links::build(&sources, &rules);
    let public_classes = links::public_classes(&sources, &rules);
    drop(sources);

    // Which module reads the tables of which, only for the rule that judges it.
    let table_reads = if rules.own_tables_only {
        let modules: Vec<ModuleTables<'_>> = found
            .iter()
            .zip(&folders)
            .map(|(module, folder)| {
                // A test is not a boundary of the running app, as for the links.
                let sources = || module.scan.sources.iter().filter(|source| !source.is_test);
                ModuleTables {
                    name: &module.name,
                    on: module.state != ModuleState::Off,
                    files: sources()
                        .map(|source| {
                            (
                                format!("{folder}/{}", source.relative),
                                source.analysis.tables.as_slice(),
                            )
                        })
                        .collect(),
                    creates: sources()
                        .filter(|source| source.is_migration)
                        .flat_map(|source| &source.analysis.creates)
                        .map(String::as_str)
                        .collect(),
                }
            })
            .collect();
        tables::build(&modules)
    } else {
        Vec::new()
    };

    let git = git::read(&root);
    let (churn, co_changes, uncommitted) = match git {
        Git::Repository { .. } => {
            let dirs: Vec<PathBuf> = found.iter().map(|module| module.dir.clone()).collect();
            let names: Vec<&str> = found.iter().map(|module| module.name.as_str()).collect();
            let history = git::history(&root, &folders, &dirs, &names);
            let uncommitted = git::uncommitted(&root, &dirs);
            (history.churn, history.co_changes, uncommitted)
        }
        _ => (BTreeMap::new(), None, vec![None; found.len()]),
    };

    let mut modules: Vec<Module> = found
        .into_iter()
        .zip(codes)
        .zip(folders.iter().zip(&report_folders))
        .zip(uncommitted)
        .zip(public_classes)
        .map(
            |((((module, code), (folder, report_folder)), uncommitted), public_classes)| Module {
                name: module.name,
                code,
                dir: module.dir,
                state: module.state,
                description: module.description,
                priority: module.priority,
                manifest: module.manifest,
                surface: module.surface,
                public_classes,
                namespace: module.namespace,
                files: module.scan.files,
                lines: module.scan.lines,
                kinds: module.scan.kinds,
                commands: module.scan.commands.into_iter().collect(),
                tests: module.scan.tests,
                coverage: coverage_of(report.as_ref(), report_folder),
                static_analysis: None,
                patch_coverage: None,
                test_duration_ms: None,
                churn: churn.get(folder).copied(),
                uncommitted,
            },
        )
        .collect();
    let (static_analysis_faults, static_analysis_report) = phpstan::read(
        &root,
        &mut modules,
        &options.static_analysis,
        phpstan_in_file,
        report_root,
    );
    let test_duration_faults = junit::read(
        &root,
        &mut modules,
        &options.test_durations,
        tests_in_file,
        report_root,
    );

    let findings = findings::find(&Subject {
        root: &root,
        modules: &modules,
        links: &links,
        cycles: &cycles,
        table_reads: &table_reads,
        rules: &rules,
        status_entries: &status_entries,
        statuses_file: &shown(&root, &layout.statuses_file),
        has_coverage_report: report_path.is_some(),
        coverage_limit,
        package: &options.package,
    });
    // The findings of `mortise check` without flags in this folder: without what the
    // package said, and with the coverage of `mortise.json`.
    let check_modules: Option<Vec<Module>> = check_report.as_ref().map(|check_report| {
        let files = check_report.as_ref().map(|(_, files)| files);
        modules
            .iter()
            .zip(&report_folders)
            .map(|(module, folder)| Module {
                coverage: coverage_of(files, folder),
                ..module.clone()
            })
            .collect()
    });
    let check_findings = if check_report.is_none()
        && check_limit == coverage_limit
        && options.package.translations.is_none()
    {
        Findings {
            todo: Vec::new(),
            ..findings.clone()
        }
    } else {
        findings::find(&Subject {
            root: &root,
            modules: check_modules.as_deref().unwrap_or(&modules),
            links: &links,
            cycles: &cycles,
            table_reads: &table_reads,
            rules: &rules,
            status_entries: &status_entries,
            statuses_file: &shown(&root, &layout.statuses_file),
            has_coverage_report: match &check_report {
                Some(check_report) => check_report.is_some(),
                None => report_path.is_some(),
            },
            coverage_limit: check_limit,
            package: &PackageData::default(),
        })
    };

    let package_data = options.package.with_tables(&modules);
    let (app_url, app_env) = read_env(&root);
    Ok(AppSnapshot {
        name: root
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| root.display().to_string()),
        laravel: lock.version(LARAVEL),
        package,
        actuator: lock.version(ACTUATOR),
        app_url,
        app_env,
        layout,
        modules,
        coverage_report: report_path.map(|path| CoverageReport {
            written: std::fs::metadata(&path)
                .and_then(|metadata| metadata.modified())
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|since| since.as_secs() as i64),
            path,
            // Only a read that asked for the lines keeps the files.
            files: if options.statement_lines {
                report.unwrap_or_default()
            } else {
                Vec::new()
            },
            from_app: report_root.is_some(),
            has_lines,
        }),
        git,
        co_changes,
        links,
        cycles,
        table_reads,
        rules,
        rules_source,
        coverage_ignored,
        static_analysis_faults,
        static_analysis_report,
        test_duration_faults,
        unknown_rules,
        findings,
        check_findings,
        check_coverage_report,
        coverage_limit,
        package_data,
        root,
    })
}

fn requires_laravel(root: &Path) -> bool {
    read_in(root, "composer.json")
        .ok()
        .and_then(|json| serde_json::from_slice::<serde_json::Value>(&json).ok())
        .is_some_and(|composer| {
            ["require", "require-dev"]
                .iter()
                .any(|section| composer.get(section).and_then(|s| s.get(LARAVEL)).is_some())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn a_path_of_windows_that_leaves_the_app_is_refused_on_its_text() {
        // The folder does not exist: nothing but the text can refuse these.
        let root = Path::new(r"C:\ci\app");
        for named in [
            r"\\host\share\clover.xml",
            "//host/share/clover.xml",
            r"\\?\C:\clover.xml",
            r"\\?\UNC\host\share\clover.xml",
            r"\\.\pipe\clover",
            r"C:\clover.xml",
            "C:clover.xml",
            r"\clover.xml",
            "/clover.xml",
            r"build\..\..\clover.xml",
            "build/NUL",
            "build/con:clover.xml",
        ] {
            assert!(inside_app(root, Path::new(named)).is_err(), "{named}");
        }
        assert_eq!(
            inside_app(root, Path::new("build/../clover.xml")),
            Ok(root.join("clover.xml"))
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_folder_of_the_layout_on_a_server_or_a_device_is_refused_on_its_text() {
        // The folders do not exist: nothing but the text can refuse these.
        let root = Path::new(r"C:\ci\app");
        for named in [
            r"\\host\share\Modules",
            "//host/share/Modules",
            r"\\?\UNC\host\share\Modules",
            r"\\.\pipe\Modules",
            r"\\?\GLOBALROOT\Device\Modules",
            r"D:\shared\NUL",
            // Relative to the current folder of the drive, or of the current drive.
            "C:Modules",
            r"\Modules",
        ] {
            assert_eq!(reach(root, Path::new(named)), None, "{named}");
        }
        // A short name, as on the runners of GitHub, is a name like another.
        let root = Path::new(r"C:\Users\RUNNER~1\AppData\Local\Temp\app");
        for named in [
            r"C:\Users\RUNNER~1\AppData\Local\Temp\shared\Modules",
            r"D:\Modules",
            r"\\?\D:\Modules",
        ] {
            assert_eq!(reach(root, Path::new(named)), Some(PathBuf::from(named)));
        }
        // Another server than the share of the app folder is refused on its text. The
        // same share, in any case, passes the text and is walked: not run here, it needs
        // a server.
        let root = Path::new(r"\\host\share\app");
        assert_eq!(reach(root, Path::new(r"\\other\share\Modules")), None);
        assert_eq!(reach(root, Path::new(r"\\host\other\Modules")), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_beside_the_app_that_is_not_there_yet_is_reached_to_be_watched() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("app");
        std::fs::create_dir(&root).unwrap();
        assert_eq!(
            reach(&root, &root.join("../Modules")),
            Some(folder.path().join("Modules"))
        );
    }

    #[test]
    fn a_device_of_windows_is_known_by_the_start_of_its_name() {
        for device in [
            "NUL",
            "nul",
            "con.txt",
            "Aux.tar.gz",
            "COM1",
            "lpt9.neon",
            "PRN ",
            "NUL:",
            "con:x.xml",
        ] {
            assert!(is_device(device), "{device}");
        }
        for file in [
            "null",
            "console.json",
            "COM0",
            "COM10",
            "com",
            "phpstan.nul",
        ] {
            assert!(!is_device(file), "{file}");
        }
    }

    #[test]
    fn a_path_is_shown_with_slashes_and_whole_when_outside_the_app() {
        let (root, outside, whole) = if cfg!(windows) {
            (r"C:\ci\app", r"D:\shared\Modules", "D:/shared/Modules")
        } else {
            ("/ci/app", "/shared/Modules", "/shared/Modules")
        };
        let root = Path::new(root);
        assert_eq!(
            shown(root, &root.join("Modules").join("Billing")),
            "Modules/Billing"
        );
        assert_eq!(shown(root, Path::new(outside)), whole);
        // `base_path('../shared/Modules')` climbs out of the app.
        assert_eq!(
            shown(root, &root.join("..").join("shared").join("Modules")),
            if cfg!(windows) {
                "C:/ci/shared/Modules"
            } else {
                "/ci/shared/Modules"
            }
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_verbatim_or_unc_path_is_shown_as_a_path_that_opens() {
        let root = Path::new(r"\\server\share\repo");
        assert_eq!(
            shown(root, Path::new(r"\\server\share\shared\Modules")),
            "//server/share/shared/Modules"
        );
        assert_eq!(
            shown(root, Path::new(r"\\?\D:\shared\Modules")),
            "D:/shared/Modules"
        );
        assert_eq!(
            shown(root, Path::new(r"\\?\UNC\server\share\shared")),
            "//server/share/shared"
        );
        let volume = r"\\?\Volume{0}\shared";
        assert_eq!(shown(root, Path::new(volume)), volume);
    }

    #[test]
    fn the_url_and_the_environment_of_the_app_are_read_from_their_lines() {
        let env = "APP_NAME=Shop\nAPP_ENV=production\nAPP_URLS=no\nAPP_URL=https://shop-api.test\nDB_PASSWORD=secret\n";
        assert_eq!(
            env_value(env, "APP_URL").as_deref(),
            Some("https://shop-api.test")
        );
        assert_eq!(
            env_value("APP_URL=\"http://localhost:8000\" # dev", "APP_URL").as_deref(),
            Some("http://localhost:8000")
        );
        assert_eq!(
            env_value("APP_URL = http://localhost # dev", "APP_URL").as_deref(),
            Some("http://localhost")
        );
        assert_eq!(
            env_value("export APP_URL='http://a.test'", "APP_URL").as_deref(),
            Some("http://a.test")
        );
        assert_eq!(env_value("APP_URL=", "APP_URL"), None);
        assert_eq!(env_value("# APP_URL=http://old.test", "APP_URL"), None);
        assert_eq!(env_value("APP_ENV=local", "APP_URL"), None);
        assert_eq!(env_value(env, "APP_ENV").as_deref(), Some("production"));
        assert_eq!(
            env_value("APP_URL=http://a.test\nAPP_URL=http://b.test", "APP_URL").as_deref(),
            Some("http://b.test")
        );
    }
}
