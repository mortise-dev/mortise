//! The push document: one read of an app, in the shape that Mortise Cloud takes.
//!
//! The shape is a contract with the cloud (`mortise-cloud/docs/spec/02-snapshot-contract.md`,
//! version 1). A member that is removed, renamed or changes its type needs a new
//! [`SCHEMA_VERSION`]. `tests/push.rs` compares the document of a fixture with a committed file.

mod past;
mod patch;
mod repository;

use std::path::{Component, Path, PathBuf};

use serde::Serialize;

use crate::app::{AppSnapshot, CoverageReport, lexical};
use crate::boundary::links::{Cycle, Link};
use crate::boundary::rules::{Rules, RulesSource};
use crate::findings::{Check, Detail, Finding, Findings};
use crate::modules::composer::Version;
use crate::modules::layout::Layout;
use crate::modules::module::Module;

pub use past::{PastCommit, PastError, read_past_app, weekly_commits};
pub use patch::{NoPatchCoverage, read_patch_coverage};
pub use repository::{Repository, commit_time, read_repository};

/// The version of the push document that this Mortise writes.
pub const SCHEMA_VERSION: u32 = 1;

/// The most modules, links, references and findings that the cloud takes.
const MAX_MODULES: usize = 2_000;
const MAX_LINKS: usize = 50_000;
const MAX_REFERENCES: usize = 100_000;
const MAX_FINDINGS: usize = 50_000;
/// The most public classes of one module that the cloud takes.
const MAX_PUBLIC_CLASSES: usize = 1_000;
/// A pair of modules is sent when at least this many commits changed both.
const MIN_CO_CHANGE_COMMITS: u32 = 3;
/// The most pairs of modules that changed together. The pairs with the most commits stay.
const MAX_CO_CHANGES: usize = 100;
/// The longest path or class name, in characters.
pub const MAX_TEXT: usize = 1_024;
/// The most lists of the rule allowed use, and the most entries of one list.
const MAX_ALLOWED_LISTS: usize = 2_000;
const MAX_ALLOWED_ENTRIES: usize = 2_000;
/// The longest name in the rule allowed use, in characters: a module with a list, or
/// an entry of a list.
pub const MAX_ALLOWED_NAME: usize = 255;
/// The largest document, as JSON before compression, in bytes.
const MAX_DOCUMENT_BYTES: usize = 16 * 1024 * 1024;
/// The largest body as sent, after gzip, in bytes.
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;

/// What `mortise push` sends: an envelope, and the snapshot of the app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PushDocument {
    pub schema_version: u32,
    /// When Mortise read the app, RFC 3339.
    pub generated_at: String,
    pub tool: PushTool,
    /// The app folder relative to the repository root, `/` between parts. `.` at the root.
    pub app_path: String,
    pub git: PushGit,
    pub ci: PushCi,
    /// Set only when this run deploys the commit, such as `production`.
    pub environment: Option<String>,
    /// Set only by a run that sends past commits. `None` on every other push.
    pub backfill: Option<PushBackfill>,
    pub snapshot: PushSnapshot,
}

/// The program that wrote the document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PushTool {
    /// Always `mortise`.
    pub name: String,
    pub version: String,
}

/// The commit that was read, and the pull request it belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PushGit {
    /// `owner/name` on GitHub.
    pub repository: Option<String>,
    /// The full SHA of the commit that was read. On a GitHub pull request, the merge commit.
    pub commit: String,
    /// The last commit of the pull request branch.
    pub head_commit: Option<String>,
    /// The branch pushed to, or the head branch of the pull request.
    pub branch: Option<String>,
    pub base_branch: Option<String>,
    /// The tip of the base branch that the merge commit was made with.
    pub base_commit: Option<String>,
    pub pull_request: Option<u64>,
    /// True when the clone was shallow. Churn and the pairs of modules that changed
    /// together are then left out.
    pub shallow: bool,
    /// The committer date of `commit`, RFC 3339 in UTC. `None` when git gives none.
    pub committed_at: Option<String>,
}

/// The place of a document in a run that sends past commits: number `position` of the
/// `of` documents the run plans to send. Both count from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PushBackfill {
    pub position: u32,
    pub of: u32,
}

/// The CI run, for a link back from the cloud.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PushCi {
    /// `github-actions` or `other`.
    pub provider: String,
    pub run_id: Option<String>,
    pub run_attempt: Option<u32>,
    pub run_url: Option<String>,
}

/// The envelope of a document, as the caller knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushContext {
    pub generated_at: String,
    /// The version of Mortise that read the app.
    pub tool_version: String,
    pub app_path: String,
    pub git: PushGit,
    pub ci: PushCi,
    pub environment: Option<String>,
    pub backfill: Option<PushBackfill>,
}

/// [`AppSnapshot`] without what must not leave CI: no absolute path, nothing from `.env`,
/// no state of the working copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PushSnapshot {
    pub name: String,
    pub laravel: Option<Version>,
    pub package: Version,
    pub actuator: Option<Version>,
    /// Its folders relative to the app.
    pub layout: Layout,
    /// Each folder relative to the app. `uncommitted` is always `None`. `public_classes`
    /// is `None` when the list is over a limit of the cloud. `patch_coverage` is set only
    /// when [`read_patch_coverage`] ran on the app first.
    pub modules: Vec<Module>,
    /// Its path relative to the app.
    pub coverage_report: Option<CoverageReport>,
    pub links: Vec<Link>,
    pub cycles: Vec<Cycle>,
    pub rules: Rules,
    pub rules_source: RulesSource,
    pub coverage_ignored: Option<String>,
    pub findings: Findings,
    pub coverage_limit: u8,
    /// The pairs of modules that changed in the same commits of 30 days, the most commits
    /// first, then by the names. `None` when the clone was shallow or git gave no history.
    pub co_changes: Option<Vec<PushCoChange>>,
}

/// Two modules that changed in the same commits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PushCoChange {
    /// The names of the two modules, the first before the second in byte order.
    pub modules: [String; 2],
    /// The commits that changed a file of both modules.
    pub commits: u32,
    /// True when a link joins the two modules, in either direction.
    pub linked: bool,
}

/// Builds the push document of `app`.
///
/// Every field of the snapshot is named here, so a new one does not compile until it is
/// kept or dropped.
pub fn push_document(app: AppSnapshot, context: PushContext) -> PushDocument {
    let AppSnapshot {
        root,
        name,
        laravel,
        package,
        actuator,
        app_url: _,
        app_env: _,
        layout,
        modules,
        coverage_report,
        git: _,
        co_changes,
        links,
        cycles,
        table_reads: _,
        rules,
        rules_source,
        coverage_ignored,
        static_analysis_faults: _,
        static_analysis_report: _,
        test_duration_faults: _,
        unknown_rules: _,
        findings,
        check_findings: _,
        check_coverage_report: _,
        coverage_limit,
        package_data: _,
    } = app;
    let shallow = context.git.shallow;
    let layout = Layout {
        modules_dir: relative(&root, &layout.modules_dir),
        statuses_file: relative(&root, &layout.statuses_file),
        ..layout
    };
    let modules = modules
        .into_iter()
        .map(|module| Module {
            dir: relative(&root, &module.dir),
            // Churn from a shallow clone counts only the commits it has.
            churn: if shallow { None } else { module.churn },
            // Files not committed mean nothing in CI.
            uncommitted: None,
            // A list over a limit is left out, not cut: a cut list reads as the full one.
            public_classes: module.public_classes.filter(|classes| {
                classes.len() <= MAX_PUBLIC_CLASSES
                    && classes
                        .iter()
                        .all(|class| class.chars().count() <= MAX_TEXT)
            }),
            ..module
        })
        .collect();
    let coverage_report = coverage_report.map(|report| CoverageReport {
        path: relative(&root, &report.path),
        ..report
    });
    // The core writes a path inside the app relative to it, and one outside it, such as
    // in a modules folder elsewhere, as it is. Every one becomes relative here.
    let mut links = links;
    for reference in links.iter_mut().flat_map(|link| &mut link.refs) {
        relative_text(&root, &mut reference.file);
    }
    let mut findings = findings;
    for finding in &mut findings.list {
        match &mut finding.detail {
            Detail::InvalidManifest { file, .. }
            | Detail::NoManifestName { file }
            | Detail::StaleStatus { file, .. } => relative_text(&root, file),
            Detail::NamespaceMismatch { folder, .. } => relative_text(&root, folder),
            Detail::SharedModuleName { folders } => {
                for folder in folders {
                    relative_text(&root, folder);
                }
            }
            Detail::CircularUse { .. }
            | Detail::ReadsInternals { .. }
            | Detail::OutsideAllowedUse { .. }
            | Detail::UnknownAllowedModule { .. }
            | Detail::ReadsTables { .. }
            | Detail::LowCoverage { .. }
            | Detail::MissingTranslations { .. } => {}
        }
    }
    // Pairs from a shallow clone count only the commits it has.
    let co_changes = co_changes.filter(|_| !shallow).map(|mut pairs| {
        pairs.retain(|pair| pair.commits >= MIN_CO_CHANGE_COMMITS);
        pairs.sort_by(|a, b| {
            b.commits
                .cmp(&a.commits)
                .then_with(|| a.modules.cmp(&b.modules))
        });
        pairs.truncate(MAX_CO_CHANGES);
        let pairs = pairs.into_iter().map(|pair| PushCoChange {
            linked: links.iter().any(|link| {
                let [first, second] = &pair.modules;
                (&link.from == first && &link.to == second)
                    || (&link.from == second && &link.to == first)
            }),
            modules: pair.modules,
            commits: pair.commits,
        });
        pairs.collect()
    });
    PushDocument {
        schema_version: SCHEMA_VERSION,
        generated_at: context.generated_at,
        tool: PushTool {
            name: "mortise".to_owned(),
            version: context.tool_version,
        },
        app_path: context.app_path,
        git: context.git,
        ci: context.ci,
        environment: context.environment,
        backfill: context.backfill,
        snapshot: PushSnapshot {
            name,
            laravel,
            package,
            actuator,
            layout,
            modules,
            coverage_report,
            links,
            cycles,
            rules,
            rules_source,
            coverage_ignored,
            findings,
            coverage_limit,
            co_changes,
        },
    }
}

/// The key of `finding` as Mortise Cloud computes it from the push document of the app in
/// `root` (`mortise-cloud/docs/spec/06-regression.md`, "The finding key"):
/// `check|module|subject`, with `-` for a finding of the app. A key holds no count, so a
/// finding that got worse keeps its key.
///
/// `None` when the key could stand for another finding too, so that no acceptance covers
/// it: a read of tables, a name that holds `|`, a module of a circle whose name holds `,`,
/// and a module named `-` or `*`.
pub fn finding_key(root: &Path, finding: &Finding) -> Option<String> {
    // `-` stands for the app and `*` for a circle. A circle does not name its module.
    let module = finding.module.as_deref().unwrap_or("-");
    let circle = matches!(finding.detail, Detail::CircularUse { .. });
    if !circle && finding.module.is_some() && matches!(module, "-" | "*") {
        return None;
    }
    let (module, subject) = match &finding.detail {
        // A circle is counted on one of its modules, which can change while the circle
        // stays. So the key names every module of it, sorted, and none as its module.
        Detail::CircularUse { files } => {
            let mut members: Vec<&str> = files.iter().map(|(module, _)| module.as_str()).collect();
            if members.iter().any(|member| member.contains(',')) {
                return None;
            }
            members.sort_unstable();
            ("*", members.join(","))
        }
        // The cloud keys it `OwnTablesOnly|<module>|ReadsTables`, without the owner.
        Detail::ReadsTables { .. } => return None,
        Detail::ReadsInternals { of, .. } | Detail::OutsideAllowedUse { of, .. } => {
            (module, of.clone())
        }
        Detail::UnknownAllowedModule { entry } | Detail::StaleStatus { entry, .. } => {
            (module, entry.clone())
        }
        // The path as the push document writes it.
        Detail::InvalidManifest { file, .. } | Detail::NoManifestName { file } => {
            let mut file = file.clone();
            relative_text(root, &mut file);
            (module, file)
        }
        Detail::NamespaceMismatch { .. } | Detail::LowCoverage { .. } => (module, String::new()),
        Detail::MissingTranslations { locale, .. } => (module, locale.clone()),
        // The cloud keys a detail that its table does not list by the name of the variant.
        // One module has one finding of this kind.
        Detail::SharedModuleName { .. } => (module, "SharedModuleName".to_owned()),
    };
    let key = format!("{}|{module}|{subject}", check_name(finding.check));
    // A `|` in a name would move the parts of the key.
    (key.matches('|').count() == 2).then_some(key)
}

/// The name of a check as the push document writes it.
fn check_name(check: Check) -> String {
    match serde_json::to_value(check) {
        Ok(serde_json::Value::String(name)) => name,
        _ => unreachable!("a check is written as its name"),
    }
}

/// What the cloud would refuse for its size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushLimit {
    /// More items than the cloud takes.
    TooMany {
        what: Counted,
        count: usize,
        limit: usize,
    },
    /// A path, or a class name of a reference, longer than [`MAX_TEXT`] characters.
    TooLong { text: String },
    /// A name in the rule allowed use longer than [`MAX_ALLOWED_NAME`] characters.
    AllowedNameTooLong { name: String },
}

/// What a [`PushLimit::TooMany`] counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counted {
    Modules,
    Links,
    References,
    Findings,
    /// Lists of the rule allowed use.
    AllowedLists,
    /// Entries of the longest list of the rule allowed use.
    AllowedEntries,
    /// Bytes of the JSON before compression.
    DocumentBytes,
    /// Bytes of the body as sent.
    BodyBytes,
}

impl PushDocument {
    /// The first limit of the contract that the document is over, if any. The sizes in
    /// bytes are checked by [`byte_limit`] once the document is written.
    pub fn over_limit(&self) -> Option<PushLimit> {
        let snapshot = &self.snapshot;
        let references = snapshot.links.iter().map(|link| link.refs.len()).sum();
        // Any string of `mortise.json` can be a name here, so the lists are bounded too.
        let allowed = snapshot
            .rules
            .allowed_use
            .as_ref()
            .map(|rule| &rule.modules);
        let allowed_lists = allowed.map_or(0, |lists| lists.len());
        let allowed_entries = allowed
            .and_then(|lists| lists.values().map(Vec::len).max())
            .unwrap_or(0);
        let counts = [
            (Counted::Modules, snapshot.modules.len(), MAX_MODULES),
            (Counted::Links, snapshot.links.len(), MAX_LINKS),
            (Counted::References, references, MAX_REFERENCES),
            (
                Counted::Findings,
                snapshot.findings.list.len(),
                MAX_FINDINGS,
            ),
            (Counted::AllowedLists, allowed_lists, MAX_ALLOWED_LISTS),
            (
                Counted::AllowedEntries,
                allowed_entries,
                MAX_ALLOWED_ENTRIES,
            ),
        ];
        if let Some((what, count, limit)) = counts.into_iter().find(|(_, n, max)| n > max) {
            return Some(PushLimit::TooMany { what, count, limit });
        }
        // Every path the schema bounds, and the class names of references.
        let path = |path: &PathBuf| path.to_string_lossy().into_owned();
        let layout = [&snapshot.layout.modules_dir, &snapshot.layout.statuses_file];
        let finding_paths =
            snapshot
                .findings
                .list
                .iter()
                .flat_map(|finding| match &finding.detail {
                    Detail::InvalidManifest { file, .. }
                    | Detail::NoManifestName { file }
                    | Detail::StaleStatus { file, .. } => vec![file.clone()],
                    Detail::NamespaceMismatch { folder, .. } => vec![folder.clone()],
                    Detail::SharedModuleName { folders } => folders.clone(),
                    _ => Vec::new(),
                });
        let long_name = allowed
            .into_iter()
            .flatten()
            .flat_map(|(module, list)| std::iter::once(module).chain(list))
            .find(|name| name.chars().count() > MAX_ALLOWED_NAME);
        if let Some(name) = long_name {
            return Some(PushLimit::AllowedNameTooLong { name: name.clone() });
        }
        std::iter::once(self.app_path.clone())
            .chain(layout.into_iter().map(path))
            .chain(snapshot.modules.iter().map(|module| path(&module.dir)))
            .chain(
                snapshot
                    .coverage_report
                    .iter()
                    .map(|report| path(&report.path)),
            )
            .chain(
                snapshot
                    .links
                    .iter()
                    .flat_map(|link| &link.refs)
                    .flat_map(|reference| [reference.file.clone(), reference.class.clone()]),
            )
            .chain(finding_paths)
            .find(|text| text.chars().count() > MAX_TEXT)
            .map(|text| PushLimit::TooLong { text })
    }
}

/// The limit a written document is over: `document` bytes of JSON, `body` bytes as sent.
pub fn byte_limit(document: usize, body: usize) -> Option<PushLimit> {
    let too_many =
        |what, count, limit| (count > limit).then_some(PushLimit::TooMany { what, count, limit });
    too_many(Counted::DocumentBytes, document, MAX_DOCUMENT_BYTES)
        .or_else(|| too_many(Counted::BodyBytes, body, MAX_BODY_BYTES))
}

/// `path` relative to `root`, with `/` between parts. A path outside `root` climbs out
/// with `..`. Without a common start, such as on another Windows drive, only the file
/// name is kept: no absolute path leaves CI.
fn relative(root: &Path, path: &Path) -> PathBuf {
    // Parts compare as components, so `//server/share` is the same start as `\\server\share`.
    let root = lexical(root);
    let path = lexical(path);
    let root: Vec<Component<'_>> = root.components().collect();
    let path: Vec<Component<'_>> = path.components().collect();
    let common = root.iter().zip(&path).take_while(|(a, b)| a == b).count();
    let name = |part: &Component<'_>| part.as_os_str().to_string_lossy().into_owned();
    if common == 0 {
        return PathBuf::from(path.last().map(name).unwrap_or_else(|| ".".into()));
    }
    let mut relative: Vec<String> = vec!["..".into(); root.len() - common];
    relative.extend(path[common..].iter().map(name));
    if relative.is_empty() {
        return PathBuf::from(".");
    }
    PathBuf::from(relative.join("/"))
}

/// `text`, a path as the core writes it, made relative to `root` when it is absolute.
fn relative_text(root: &Path, text: &mut String) {
    let path = Path::new(text.as_str());
    if path.is_absolute() || path.has_root() {
        *text = relative(root, path).to_string_lossy().into_owned();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::findings::Severity;

    #[test]
    fn a_finding_key_is_the_one_the_cloud_computes_from_the_document() {
        let root = Path::new("/ci/repo/app");
        let key = |check, module: Option<&str>, detail| {
            finding_key(
                root,
                &Finding {
                    severity: Severity::Problem,
                    check,
                    module: module.map(str::to_owned),
                    detail,
                },
            )
        };
        let circle = |members: [&str; 2]| Detail::CircularUse {
            files: members
                .iter()
                .map(|member| (member.to_string(), 1))
                .collect(),
        };
        assert_eq!(
            key(
                Check::NoCircularUse,
                Some("Shipping"),
                circle(["Shipping", "Checkout"])
            ),
            Some("NoCircularUse|*|Checkout,Shipping".into())
        );
        let internals = |of: &str| Detail::ReadsInternals {
            of: of.into(),
            files: 3,
            classes: vec!["Modules\\Billing\\Models\\Invoice".into()],
        };
        assert_eq!(
            key(
                Check::PublicSurfaceOnly,
                Some("Checkout"),
                internals("Billing")
            ),
            Some("PublicSurfaceOnly|Checkout|Billing".into())
        );
        let unknown = Detail::UnknownAllowedModule {
            entry: "Payments".into(),
        };
        assert_eq!(
            key(Check::AllowedUse, None, unknown),
            Some("AllowedUse|-|Payments".into())
        );
        // The path is the one the document holds: relative to the app.
        let manifest = Detail::NoManifestName {
            file: "/ci/repo/app/Modules/Users/module.json".into(),
        };
        assert_eq!(
            key(Check::ValidManifest, Some("Users"), manifest),
            Some("ValidManifest|Users|Modules/Users/module.json".into())
        );
        let coverage = Detail::LowCoverage {
            percent: 39,
            limit: 50,
        };
        assert_eq!(
            key(Check::CoverageLimit, Some("Notifications"), coverage),
            Some("CoverageLimit|Notifications|".into())
        );
        // A detail the table of the cloud does not list is keyed by its name.
        let shared = Detail::SharedModuleName {
            folders: vec!["Modules/Users".into(), "Modules/users".into()],
        };
        assert_eq!(
            key(Check::UniqueModuleName, Some("Users"), shared),
            Some("UniqueModuleName|Users|SharedModuleName".into())
        );

        // A key that could stand for another finding too gives none.
        let tables = Detail::ReadsTables {
            of: "Billing".into(),
            files: 1,
            tables: vec!["invoices".into()],
        };
        assert_eq!(key(Check::OwnTablesOnly, Some("Checkout"), tables), None);
        // `A,B` and `C` would read as `A` and `B,C`.
        assert_eq!(
            key(Check::NoCircularUse, Some("C"), circle(["A,B", "C"])),
            None
        );
        assert_eq!(
            key(
                Check::PublicSurfaceOnly,
                Some("Checkout"),
                internals("Bill|ing")
            ),
            None
        );
        // A module named `-` would read as the app.
        assert_eq!(
            key(Check::PublicSurfaceOnly, Some("-"), internals("Billing")),
            None
        );
    }

    #[test]
    fn a_path_outside_the_app_climbs_out_and_never_stays_absolute() {
        let root = Path::new("/ci/repo/app");
        let shown = |path: &str| relative(root, Path::new(path));
        assert_eq!(
            shown("/ci/repo/app/Modules/Billing"),
            Path::new("Modules/Billing")
        );
        assert_eq!(shown("/ci/repo/app"), Path::new("."));
        assert_eq!(
            shown("/ci/repo/build/../coverage/clover.xml"),
            Path::new("../coverage/clover.xml")
        );
        // A relative path has no common start with an absolute root.
        assert_eq!(shown("clover.xml"), Path::new("clover.xml"));
    }

    #[cfg(windows)]
    #[test]
    fn a_unc_path_as_the_core_writes_it_keeps_its_folders() {
        let root = Path::new(r"\\server\share\repo");
        let mut text = "//server/share/shared/Modules/Billing/app/Invoice.php".to_owned();
        relative_text(root, &mut text);
        assert_eq!(text, "../shared/Modules/Billing/app/Invoice.php");
    }
}
