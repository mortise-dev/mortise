//! Text of the command line tool (section 10 of the specification). The specification
//! draws no command line, so none of this text is in the spec. The sentences of the
//! findings are in `mortise-core/src/report/strings.rs`.

use mortise_core::{
    Check, Counted, MAX_ALLOWED_NAME, MAX_TEXT, PastError, PushLimit, ReadError,
    StaticAnalysisFault, TestDurationFault,
};

pub const HELP: &str = "\
Mortise checks the boundary rules of a Laravel app that uses nwidart/laravel-modules,
and sends what it read to Mortise Cloud.

Usage: mortise check [PATH] [OPTIONS]
       mortise push [PATH] [OPTIONS]
       mortise backfill [PATH] [OPTIONS]

PATH is the app folder. It defaults to the current folder.

Options of check:
  --coverage <clover.xml>     The coverage report. Wins over mortise.json
  --coverage-limit <0-100>    A module covered less is a warning. Wins over mortise.json
  --report-root <folder>      The app folder on the machine that wrote the report.
                              A file then counts only for the module folder under it
  --format text|json|github   How the findings are printed. Default: text
  --fail-on warnings          Warnings fail the check too

Options of push:
  --coverage <clover.xml>     The coverage report. Wins over mortise.json. Give it once
                              for each parallel test job: the reports merge by line
  --phpstan <report.json>     The report of phpstan analyse --error-format=json.
                              Wins over mortise.json
  --junit <report.xml>        The report of phpunit or pest --log-junit.
                              Wins over mortise.json
  --report-root <folder>      The app folder on the machine that wrote the reports.
                              A file then counts only for the module folder under it
  --environment <name>        This run deploys the commit to this environment
  --dry-run                   Print the document and send nothing. Needs no token
  --output <file>             Write the document to this file
  --commit <sha>              The commit that was read. Default: HEAD, or GITHUB_SHA
  --branch <name>             Default: the branch of the run, or of HEAD
  --pull-request <number>     The pull request. Default: the event of the run
  --base-branch <name>        The base branch of the pull request
  --base-commit <sha>         The tip of the base branch
  --repository <owner/name>   Default: GITHUB_REPOSITORY

Options of backfill:
  --weeks <number>            For a test run: read no commit older than this many weeks.
                              The cloud then takes what was sent as the history
  --dry-run                   Print the commits and send nothing. With --weeks, needs no token
  --branch <name>             The default branch. Default: the branch that is checked out
  --repository <owner/name>   Default: GITHUB_REPOSITORY

  -h, --help                  Print this help
  -V, --version               Print the version

push and backfill read the token from MORTISE_TOKEN and the host from MORTISE_CLOUD_URL
(default https://mortisecloud.com). They never print the token.

With MORTISE_TOKEN set, check asks Mortise Cloud which findings the team accepted. An
accepted finding is still printed, with its end date, and does not fail the check. When
the cloud does not answer, check warns and every finding counts. Without a token, check
makes no network request.

backfill sends one document for the last commit of each past week of the default
branch, as far back as Mortise Cloud asks. It needs the full history of git.

Exit codes:
  0  check: no finding fails the check, or mortise.json sets \"ci\": { \"fail\": false }
     push, backfill: sent; or not sent because the cloud is down or for a plan reason,
     with a warning
  1  check: a finding fails the check
  2  The command line is wrong, a report of --coverage cannot be read or merged, push
     or backfill has no token, or backfill is not in a git repository
  3  The folder cannot be read as an app
  4  push: the cloud refused the document, or it is over a limit of the cloud
     backfill: the cloud refused the token or a document
  5  The report or the document could not be written
";

pub const NO_COMMAND: &str = "No command was given.";

/// Said when `mortise.json` sets `ci.fail` to false and a finding would fail the check.
pub const CI_FAIL_OFF: &str =
    "mortise.json turns off \"Fail CI when a rule breaks\", so the check passes.";

/// Added to each line of a finding that Mortise Cloud accepts: ` Accepted in Mortise Cloud
/// until 31 Jan 2027.`
pub fn accepted_until(until: jiff::civil::Date) -> String {
    format!(" Accepted in Mortise Cloud until {}.", day(until))
}

/// `31 Jan 2027`.
pub fn day(date: jiff::civil::Date) -> String {
    date.strftime("%-d %b %Y").to_string()
}

/// The last line of a check that skipped accepted findings.
pub fn accepted_skipped(findings: usize) -> String {
    if findings == 1 {
        "1 finding is accepted in Mortise Cloud and did not fail the check.".to_owned()
    } else {
        format!("{findings} findings are accepted in Mortise Cloud and did not fail the check.")
    }
}

/// The settings of the cloud are wrong, so it was not asked.
pub const ACCEPTED_NOT_ASKED: &str = "mortise: Mortise Cloud was not asked which findings are \
     accepted. Every finding counts, as without Mortise Cloud.";

/// The cloud did not answer, or refused the request.
pub fn accepted_not_read(reason: &str) -> String {
    let reason = no_command(reason);
    format!(
        "mortise: Mortise Cloud did not say which findings are accepted ({reason}). \
         Every finding counts, as without Mortise Cloud. Check MORTISE_TOKEN and MORTISE_CLOUD_URL."
    )
}

/// Why a question is asked again: the answer stopped before its end.
pub const ANSWER_BROKE_OFF: &str = "the answer broke off";

/// `HTTP 422: The app folder does not match.`
pub fn http_answer(status: u16, problem: &str) -> String {
    if problem.is_empty() {
        format!("HTTP {status}")
    } else {
        format!("HTTP {status}: {problem}")
    }
}

pub const ACCEPTED_ANSWER_NOT_READ: &str = "mortise: Mortise Cloud says which findings are \
     accepted in a way that this version of Mortise does not know. Every finding counts, \
     as without Mortise Cloud. Update Mortise.";

/// `mortise: --format takes text, json or github, not xml. Run mortise --help for the options.`
pub fn usage_error(message: &str) -> String {
    format!("mortise: {message} Run mortise --help for the options.")
}

pub fn unknown_command(command: &str) -> String {
    format!("{command} is not a command. The commands are check, push and backfill.")
}

pub fn unknown_flag(command: &str, flag: &str) -> String {
    format!("{flag} is not an option of {command}.")
}

pub fn extra_argument(command: &str, argument: &str) -> String {
    format!("{command} takes one folder. {argument} is one too many.")
}

pub fn missing_value(flag: &str) -> String {
    format!("{flag} needs a value.")
}

/// `--output needs a value, and --dry-run looks like an option. ...`
pub fn flag_as_value(flag: &str, value: &str) -> String {
    format!(
        "{flag} needs a value, and {value} looks like an option. \
         For a value that starts with -, write {flag}={value}."
    )
}

pub fn takes_no_value(flag: &str) -> String {
    format!("{flag} takes no value.")
}

pub fn wrong_limit(value: &str) -> String {
    format!("--coverage-limit takes a number from 0 to 100, not {value}.")
}

pub fn wrong_format(value: &str) -> String {
    format!("--format takes text, json or github, not {value}.")
}

pub fn wrong_fail_on(value: &str) -> String {
    format!("--fail-on takes warnings, not {value}.")
}

pub fn wrong_sha(flag: &str, value: &str) -> String {
    format!("{flag} takes a full commit SHA of 40 lower-case hexadecimal characters, not {value}.")
}

pub fn wrong_environment(value: &str) -> String {
    format!(
        "--environment takes up to 32 lower-case letters, digits and hyphens, such as production, not {value}."
    )
}

pub fn wrong_pull_request(value: &str) -> String {
    format!("--pull-request takes a number from 1, not {value}.")
}

pub fn wrong_weeks(value: &str) -> String {
    format!("--weeks takes a number from 1, not {value}.")
}

pub fn wrong_report_root(value: &str) -> String {
    format!(
        "--report-root takes the app folder of the machine that wrote the reports as an \
         absolute Unix folder, such as /var/www/html, not {value}."
    )
}

pub fn wrong_repository(value: &str) -> String {
    format!("--repository takes owner/name, such as acme/shop-api, not {value}.")
}

/// `mortise: cannot read the coverage report /app/cov.xml: it has no coverage element. ...`
pub fn unreadable_report(error: &str) -> String {
    format!("mortise: {error}. Give --coverage the clover report that the tests wrote.")
}

pub fn not_written(error: &str) -> String {
    format!(
        "mortise: the report could not be written: {error}. Check the disk or the output, then run it again."
    )
}

pub fn coverage_ignored(message: &str) -> String {
    format!(
        "mortise: the coverage block of mortise.json is ignored: {message}. The default coverage applies."
    )
}

/// A file of PHPStan that gave no count. The push goes on without the count. `commit`
/// is the past commit that a backfill read it from.
///
/// `mortise: the PHPStan report build/phpstan.json cannot be read: it has no files object. ...`
pub fn static_analysis_fault(fault: &StaticAnalysisFault, commit: Option<&str>) -> String {
    // A past commit cannot be written again.
    let (of_commit, write_again, write_list) = match commit {
        Some(commit) => (format!(" of commit {commit}"), "", ""),
        None => (
            String::new(),
            " Write it again with phpstan analyse --generate-baseline, and keep it in the \
             app folder.",
            " Write its includes as a list with one file on each line.",
        ),
    };
    // A file name and a message come from the app. Neither can start a workflow command.
    let from_app = |text: &str| no_command(text);
    match fault {
        StaticAnalysisFault::Settings { message } => format!(
            "mortise: the phpstan block of mortise.json is ignored: {}. \
             Correct it, or give the report with --phpstan.",
            from_app(message)
        ),
        StaticAnalysisFault::Config { file, message } => format!(
            "mortise: the PHPStan config {}{of_commit} cannot be read: {}. The baseline \
             entries are left out.{write_list}",
            from_app(file),
            from_app(message)
        ),
        StaticAnalysisFault::Report { file, message } => format!(
            "mortise: the PHPStan report {} cannot be read: {}. The errors are left out. \
             Give --phpstan the file that phpstan analyse --error-format=json wrote.",
            from_app(file),
            from_app(message)
        ),
        StaticAnalysisFault::Baseline { file, message } => format!(
            "mortise: the PHPStan baseline {}{of_commit} cannot be read: {}. The baseline \
             entries are left out.{write_again}",
            from_app(file),
            from_app(message)
        ),
    }
}

/// A JUnit report that gave no test duration. The push goes on without it.
///
/// `mortise: the JUnit report build/junit.xml cannot be read: it has no testsuite element. ...`
pub fn test_duration_fault(fault: &TestDurationFault) -> String {
    // A file name and a message come from the app. Neither can start a workflow command.
    match fault {
        TestDurationFault::Settings { message } => format!(
            "mortise: the tests block of mortise.json is ignored: {}. \
             Correct it, or give the report with --junit.",
            no_command(message)
        ),
        TestDurationFault::Report { file, message } => format!(
            "mortise: the JUnit report {} cannot be read: {}. The test durations are left out. \
             Give --junit the file that phpunit --log-junit or pest --log-junit wrote.",
            no_command(file),
            no_command(message)
        ),
    }
}

pub fn unknown_rules(names: &[String]) -> String {
    let (noun, these) = if names.len() == 1 {
        ("the rule", "it")
    } else {
        ("the rules", "them")
    };
    format!(
        "mortise: mortise {} does not know {noun} {} in mortise.json and ignores {these}. A newer version may report more.",
        env!("CARGO_PKG_VERSION"),
        names
            .iter()
            // A name comes from the file of the app. In quotes, it cannot start a line.
            .map(|name| no_command(&format!("{name:?}")))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// `text` from the app with the markers of a GitHub Actions workflow command broken.
/// The runner reads a command anywhere on a line of the output.
fn no_command(text: &str) -> String {
    text.replace("::", ":\\:").replace("##[", "#\\#[")
}

/// `mortise: /tmp is not a Laravel app. Run mortise check in the folder of an app ...`
pub fn not_an_app(command: &str, error: &str) -> String {
    format!(
        "mortise: {error}. Run mortise {command} in the folder of an app that uses \
         nwidart/laravel-modules, or give that folder."
    )
}

pub fn invalid_rules_file(message: &str) -> String {
    format!("mortise: mortise.json cannot be read: {message}. The default rules apply.")
}

/// Stands for the token where text from the cloud names it.
pub const HIDDEN_TOKEN: &str = "[MORTISE_TOKEN]";

/// `dry_run` says what a run without a token can still show.
pub fn no_token(dry_run: &str) -> String {
    format!(
        "mortise: MORTISE_TOKEN is not set, so nothing can be sent. \
         Make a token for the app at https://mortisecloud.com/push?utm_source=mortise-cli \
         and give it to this run as MORTISE_TOKEN, or use {dry_run}."
    )
}

pub const DRY_RUN_OF_PUSH: &str = "--dry-run to see the document";

pub const DRY_RUN_OF_BACKFILL: &str = "--dry-run with --weeks to see the commits";

pub const WRONG_TOKEN: &str = "mortise: MORTISE_TOKEN holds a space or a control character, \
     which a token cannot have. Copy the token again from Mortise Cloud.";

/// On a pull request from a fork, GitHub gives the run no secrets.
pub const FORK_WITHOUT_TOKEN: &str = "mortise: this pull request comes from a fork, and GitHub \
     gives such a run no secrets, so MORTISE_TOKEN is not set. Nothing was sent; the build goes on.";

/// Not in the spec. The clone has only a part of the history.
pub const SHALLOW_CLONE: &str = "mortise: shallow clone: commits per module and the \
     coverage of the changed lines are not sent. Set `fetch-depth: 0` on `actions/checkout`.";

/// Not in the spec. Git cannot give the lines that the pull request changes.
pub fn no_patch_diff(base: &str) -> String {
    format!(
        "mortise: git cannot compare the checkout with the base commit {base}, so the coverage \
         of the changed lines is not sent. Fetch the base branch with the contents of its files."
    )
}

/// Not in the spec. The coverage report has counts for each file and no lines.
pub const NO_PATCH_LINES: &str = "mortise: the coverage report lists no line as a statement, \
     so the coverage of the changed lines is not sent. Write the report with PHPUnit, as Clover.";

pub const NO_EVENT_FILE: &str = "mortise: GITHUB_EVENT_PATH is not set on a pull request run, \
     so the pull request is unknown. Give --pull-request, --base-branch and --base-commit.";

/// Why an event file has no pull request.
pub const NO_NUMBER: &str = "it has no pull request number";

pub fn unreadable_event(path: &str, error: &str) -> String {
    format!(
        "mortise: the event file {path} cannot be read: {error}. \
         Give --pull-request, --base-branch and --base-commit."
    )
}

pub const COMMIT_UNKNOWN: &str = "mortise: the commit that was read is unknown: the app is not in \
     a git repository with a commit. Give --commit.";

/// The job checked out another commit than the one the run is for.
pub fn head_not_github_sha(head: &str, sha: &str) -> String {
    format!(
        "mortise: the checkout is at {head}, not at GITHUB_SHA {sha}. The document names {head}, \
         the commit that was read. Give --commit to name another."
    )
}

pub const PULL_REQUEST_NEEDS_BASE: &str =
    "mortise: a pull request needs its base. Give --base-branch and --base-commit too.";

pub const WRONG_CLOUD_URL: &str = "mortise: MORTISE_CLOUD_URL is not an https address, or it \
     names a user. The token is sent in clear only to this computer. Give an https address \
     without a user name.";

pub fn document_not_written(error: &str) -> String {
    format!(
        "mortise: the document could not be written: {error}. Check the disk or the output, then run it again."
    )
}

/// `mortise: the document has 2,100 modules. Mortise Cloud takes at most 2,000. Nothing was sent.`
pub fn over_limit(limit: &PushLimit) -> String {
    format!("mortise: {}. Nothing was sent.", limit_passed(limit))
}

/// `the document has 2,100 modules. Mortise Cloud takes at most 2,000`
pub fn limit_passed(limit: &PushLimit) -> String {
    match limit {
        PushLimit::TooMany { what, count, limit } => {
            let what = match what {
                Counted::Modules => "modules",
                Counted::Links => "links between modules",
                Counted::References => "references between modules",
                Counted::Findings => "findings",
                Counted::AllowedLists => "lists in allowed-use of mortise.json",
                Counted::AllowedEntries => "modules in one list of allowed-use of mortise.json",
                Counted::DocumentBytes => "bytes of JSON",
                Counted::BodyBytes => "bytes after gzip",
            };
            format!(
                "the document has {} {what}. Mortise Cloud takes at most {}",
                thousands(*count),
                thousands(*limit)
            )
        }
        PushLimit::TooLong { text } => {
            let start: String = text.chars().take(60).collect();
            format!(
                "the document names {start}..., which is longer than {} characters. \
                 Mortise Cloud takes no longer path or class name",
                thousands(MAX_TEXT)
            )
        }
        PushLimit::AllowedNameTooLong { name } => {
            let start: String = name.chars().take(60).collect();
            let start = no_command(&start);
            format!(
                "allowed-use of mortise.json names {start}..., which is longer than {} \
                 characters. Mortise Cloud takes no longer module name",
                thousands(MAX_ALLOWED_NAME)
            )
        }
    }
}

/// `Sent to Mortise Cloud: https://mortisecloud.com/orgs/acme/apps/shop-api/snapshots/snp_01`
pub fn sent(url: &str) -> String {
    format!("Sent to Mortise Cloud: {url}")
}

pub const SENT_WITHOUT_URL: &str = "Sent to Mortise Cloud.";

pub fn cloud_warning(warning: &str) -> String {
    format!("mortise: Mortise Cloud says: {warning}")
}

/// A billing state: the build goes on.
pub fn not_taken(status: u16, problem: &str) -> String {
    format!(
        "mortise: Mortise Cloud did not take the document (HTTP {status}): {problem} The build goes on."
    )
}

/// An outage: the build goes on.
pub fn unreachable(reason: &str) -> String {
    format!(
        "mortise: Mortise Cloud could not take the document after 4 tries: {reason}. \
         Nothing was sent; the build goes on. The next run sends its own commit."
    )
}

pub fn refused(status: u16, problem: &str) -> String {
    format!(
        "mortise: Mortise Cloud refused the document (HTTP {status}): {problem} \
         Check MORTISE_TOKEN and MORTISE_CLOUD_URL, or run mortise push --dry-run to see the document."
    )
}

/// `  /git/commit: Must be a full commit SHA of 40 hexadecimal characters.`
pub fn refused_member(pointer: &str, message: &str) -> String {
    format!("  {pointer}: {message}")
}

/// The clone has only a part of the history, so no past commit can be read.
pub const BACKFILL_SHALLOW: &str = "mortise: backfill needs the full history. \
     Set `fetch-depth: 0` on `actions/checkout`, then run the workflow again.";

pub fn backfill_without_git(path: &str) -> String {
    format!(
        "mortise: backfill reads the history of git, and {path} is not in a git repository \
         with a commit. Run it in a checkout of the app."
    )
}

pub const BACKFILL_BRANCH_UNKNOWN: &str = "mortise: the default branch is unknown: no branch is \
     checked out. Give --branch.";

pub const BACKFILL_NOT_NEEDED: &str = "History is already filled.";

pub const BACKFILL_NO_COMMITS: &str = "No past commits to send.";

pub const BACKFILL_NONE_READ: &str = "No past commit could be read as an app. Nothing was sent.";

pub const BACKFILL_SENT_NONE: &str = "Sent no past commits.";

/// `Sent 12 past commits, back to 31 Aug 2026.`
pub fn backfill_sent(commits: usize, oldest: &str) -> String {
    format!(
        "Sent {}, back to {oldest}.",
        count(commits, "past commit", "past commits")
    )
}

/// The answer is from a newer cloud than this Mortise knows.
pub const BACKFILL_ANSWER_NOT_READ: &str = "mortise: Mortise Cloud asks for past commits in a way \
     that this version of Mortise does not know. Nothing was sent; the build goes on. \
     Update Mortise to fill the history.";

/// A billing state: the build goes on.
pub fn backfill_not_taken(status: u16, problem: &str) -> String {
    format!(
        "mortise: Mortise Cloud takes no past commits for this app (HTTP {status}): {problem} \
         The build goes on."
    )
}

/// An outage: the build goes on.
pub fn backfill_not_asked(reason: &str) -> String {
    format!(
        "mortise: Mortise Cloud could not say which past commits to send after 4 tries: {reason}. \
         Nothing was sent; the build goes on. The next run asks again."
    )
}

/// The run is on another branch than the default branch of the app in the cloud.
pub fn backfill_other_branch(branch: &str, default: &str) -> String {
    format!(
        "mortise: this run reads the branch {branch}, and Mortise Cloud takes past commits of \
         {default}, the default branch of the app. Nothing was sent; the build goes on. \
         Run the backfill on {default}, or change the default branch in the settings of the app \
         in Mortise Cloud."
    )
}

/// The run had nothing to send, and the cloud does not know it.
pub fn backfill_not_told(reason: &str) -> String {
    format!(
        "mortise: Mortise Cloud could not be told that the run has nothing to send: {reason}. \
         The build goes on. The next run tells it again."
    )
}

pub fn backfill_refused(status: u16, problem: &str) -> String {
    format!(
        "mortise: Mortise Cloud refused the request (HTTP {status}): {problem} \
         Check MORTISE_TOKEN and MORTISE_CLOUD_URL."
    )
}

/// `mortise: commit 9b2e4c7 is left out: it has no composer.lock.`
pub fn backfill_left_out(commit: &str, reason: &str) -> String {
    format!("mortise: commit {commit} is left out: {reason}.")
}

/// Why a past commit gives no app, without the temporary folder its files were in.
pub fn past_error(error: &PastError, app_path: &str) -> String {
    match error {
        PastError::NoFolder => format!("it has no folder {app_path}"),
        PastError::NoFiles => "git could not give its files".to_owned(),
        PastError::TemporaryInside => {
            "the temporary folder of this computer is inside the repository".to_owned()
        }
        PastError::Outside => "it keeps its modules outside the app folder".to_owned(),
        PastError::NotAnApp(ReadError::NotLaravel { .. }) => "it holds no Laravel app".to_owned(),
        PastError::NotAnApp(ReadError::NoLock { .. }) => "it has no composer.lock".to_owned(),
        PastError::NotAnApp(ReadError::NoPackage { .. }) => {
            "it does not use nwidart/laravel-modules".to_owned()
        }
        PastError::NotAnApp(ReadError::InvalidLock { message, .. }) => {
            format!("its composer.lock is not valid JSON: {message}")
        }
        PastError::NotAnApp(ReadError::CoverageReport { .. } | ReadError::Io { .. }) => {
            "its files could not be read".to_owned()
        }
    }
}

pub fn backfill_invalid_rules(commit: &str, message: &str) -> String {
    format!(
        "mortise: the mortise.json of commit {commit} cannot be read: {message}. \
         The default rules apply to it."
    )
}

/// A billing state: the build goes on.
pub fn backfill_stopped_not_taken(commit: &str, status: u16, problem: &str) -> String {
    format!(
        "mortise: Mortise Cloud did not take commit {commit} (HTTP {status}): {problem} \
         The backfill stops here; the build goes on."
    )
}

/// An outage or a rate limit: the build goes on.
pub fn backfill_stopped_unreachable(commit: &str, reason: &str) -> String {
    format!(
        "mortise: Mortise Cloud could not take commit {commit} after 4 tries: {reason}. \
         The backfill stops here; the build goes on. The next run sends the rest."
    )
}

pub fn backfill_stopped_refused(commit: &str, status: u16, problem: &str) -> String {
    format!(
        "mortise: Mortise Cloud refused the document of commit {commit} (HTTP {status}): {problem} \
         Check MORTISE_TOKEN and MORTISE_CLOUD_URL."
    )
}

/// `2000000` as `2,000,000`.
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// The title of a line in the CI log.
pub fn check(check: Check) -> &'static str {
    match check {
        Check::NoCircularUse => "No circular use",
        Check::PublicSurfaceOnly => "Public surface only",
        // Not in the spec.
        Check::AllowedUse => "Allowed use",
        // Not in the spec.
        Check::OwnTablesOnly => "Own tables only",
        Check::ValidManifest => "Valid module.json",
        // Not in the spec.
        Check::UniqueModuleName => "Module names",
        Check::NamespaceMatchesFolder => "Namespace",
        Check::NoStaleStatus => "Statuses file",
        Check::CoverageLimit => "Coverage limit",
        Check::TranslationsComplete => "Translations",
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}
