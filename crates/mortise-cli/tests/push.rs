//! `mortise push` against a stub of the cloud on this computer: its exit codes, the GitHub
//! Actions environment, and what it sends. The document itself is tested in `mortise-core`.
//! No test reaches the network.

mod common;

use std::io::Read;
use std::path::Path;
use std::process::{Command, Output};

use common::{TOKEN, fixture, git, mortise, requests, stderr, stdout, stub};
use serde_json::Value;

const SHA: &str = "9b2e4c71d0a85f3e6c1b7a24d8e0f5a3c9d61e2b";

/// `mortise push` with these variables. The cloud is a closed port unless `vars` names one.
fn push(args: &[&str], vars: &[(&str, &str)]) -> Output {
    mortise("push", args, vars)
}

/// A pull request from a fork, on GitHub Actions.
fn github_pull_request() -> Vec<(&'static str, String)> {
    let event =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/events/pull_request_from_fork.json");
    [
        ("GITHUB_ACTIONS", "true"),
        ("GITHUB_EVENT_NAME", "pull_request"),
        ("GITHUB_SHA", SHA),
        ("GITHUB_REF", "refs/pull/42/merge"),
        ("GITHUB_REPOSITORY", "acme/shop-api"),
        ("GITHUB_RUN_ID", "12093847561"),
        ("GITHUB_RUN_ATTEMPT", "2"),
        ("GITHUB_SERVER_URL", "https://github.com"),
    ]
    .into_iter()
    .map(|(name, value)| (name, value.to_owned()))
    .chain([("GITHUB_EVENT_PATH", event.to_str().unwrap().to_owned())])
    .collect()
}

fn vars<'a>(owned: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
    owned
        .iter()
        .map(|(name, value)| (*name, value.as_str()))
        .collect()
}

#[test]
fn a_dry_run_on_a_pull_request_fills_the_envelope_and_sends_nothing() {
    let github = github_pull_request();
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("push.json");
    let output = push(
        &[
            "--dry-run",
            fixture().to_str().unwrap(),
            "--output",
            file.to_str().unwrap(),
        ],
        &vars(&github),
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    // The document goes to the file, not to standard output.
    assert_eq!(stdout(&output), "");
    let document: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    assert_eq!(document["app_path"], "fixtures/shop-api");
    // The checkout of the tests is not at GITHUB_SHA: the commit read wins, with a warning.
    let head = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(fixture())
        .output()
        .unwrap();
    let head = String::from_utf8(head.stdout).unwrap().trim().to_owned();
    // The committer date as git prints it, with the offset of the committer.
    let committed = Command::new("git")
        .args(["show", "-s", "--no-show-signature", "--format=%cI", "HEAD"])
        .current_dir(fixture())
        .output()
        .unwrap();
    let committed: jiff::Timestamp = String::from_utf8(committed.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(
        stderr(&output).contains(&format!(
            "the checkout is at {head}, not at GITHUB_SHA {SHA}"
        )),
        "{}",
        stderr(&output)
    );
    assert_eq!(
        document["git"],
        serde_json::json!({
            "repository": "acme/shop-api",
            "commit": head,
            "head_commit": "c41f0d9a7e3b52816d4c0a9f1e7b3d5a2c8e6f40",
            "branch": "split-invoices",
            "base_branch": "main",
            "base_commit": "e07a3d5c19b84f2a6d0c7e1b9f3a5d8c2e4b6a10",
            "pull_request": 42,
            "shallow": document["git"]["shallow"],
            "committed_at": committed.strftime("%Y-%m-%dT%H:%M:%SZ").to_string(),
        })
    );
    assert_eq!(document["backfill"], Value::Null);
    // Without --junit, no module has a test duration.
    let modules = document["snapshot"]["modules"].as_array().unwrap();
    assert!(
        modules
            .iter()
            .all(|module| module["test_duration_ms"] == Value::Null)
    );
    assert_eq!(
        document["ci"],
        serde_json::json!({
            "provider": "github-actions",
            "run_id": "12093847561",
            "run_attempt": 2,
            "run_url": "https://github.com/acme/shop-api/actions/runs/12093847561",
        })
    );

    // Without the event file, the flags give the pull request; without them it is an error.
    let without_event: Vec<_> = vars(&github)
        .into_iter()
        .filter(|(name, _)| *name != "GITHUB_EVENT_PATH")
        .collect();
    let path = fixture();
    let path = path.to_str().unwrap();
    let flags = [
        "--pull-request",
        "7",
        "--base-branch",
        "main",
        "--base-commit",
        SHA,
    ];
    // `artisan` is no report of PHPStan, and the report of PHPStan is none of JUnit: a
    // warning each, no errors, no test durations, and the push goes on.
    let (artisan, phpstan) = (
        fixture().join("artisan"),
        fixture().join("build/phpstan.json"),
    );
    let (artisan, phpstan) = (artisan.to_str().unwrap(), phpstan.to_str().unwrap());
    let reports = ["--phpstan", artisan, "--junit", phpstan];
    let output = push(
        &[&["--dry-run", path][..], &flags, &reports].concat(),
        &without_event,
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let document: Value = serde_json::from_str(&stdout(&output)).unwrap();
    assert_eq!(document["git"]["pull_request"], 7);
    assert!(
        stderr(&output).contains(
            "mortise: the PHPStan report artisan cannot be read: expected value at line 1 \
             column 1. The errors are left out."
        ),
        "{}",
        stderr(&output)
    );
    assert!(
        stderr(&output).contains(
            "mortise: the JUnit report build/phpstan.json cannot be read: its root element is not \
             testsuites or testsuite. \
             The test durations are left out."
        ),
        "{}",
        stderr(&output)
    );
    let modules = document["snapshot"]["modules"].as_array().unwrap();
    assert!(
        modules
            .iter()
            .all(|module| module["test_duration_ms"] == Value::Null)
    );
    let billing = modules.iter().find(|module| module["name"] == "Billing");
    assert_eq!(
        billing.unwrap()["static_analysis"],
        serde_json::json!({ "errors": null, "baseline": 3 })
    );
    let output = push(&["--dry-run", path], &without_event);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("GITHUB_EVENT_PATH is not set"));
}

#[test]
fn without_a_token_a_fork_passes_and_any_other_run_fails() {
    let github = github_pull_request();
    let path = fixture();
    let output = push(&[path.to_str().unwrap()], &vars(&github));
    assert_eq!(output.status.code(), Some(0));
    assert!(
        stderr(&output).contains("comes from a fork"),
        "{}",
        stderr(&output)
    );

    let mut on_push = vars(&github);
    on_push.push(("GITHUB_EVENT_NAME", "push"));
    let output = push(&[path.to_str().unwrap()], &on_push);
    assert_eq!(output.status.code(), Some(2));
    let message = stderr(&output);
    assert!(message.contains("MORTISE_TOKEN is not set"));
    assert!(message.contains("https://mortisecloud.com/push?utm_source=mortise-cli"));
}

#[test]
fn an_accepted_document_prints_the_snapshot_url() {
    let (url, taken) = stub(vec![(
        202,
        "",
        r#"{"id": "snp_1", "status": "queued", "duplicate": false, "replaced": false,
            "warnings": ["Deploy markers come with Team.", "mortise_01jd8k2x9q4m_secretsecretsecret is old."],
            "url": "https://cloud.test/snapshots/snp_1"}"#,
    )]);
    let output = push(
        &[
            fixture().to_str().unwrap(),
            "--commit",
            SHA,
            "--environment",
            "production",
        ],
        &[
            ("MORTISE_TOKEN", TOKEN),
            ("MORTISE_CLOUD_URL", &url),
            // A proxy would see the token of a plain http request: none is used for it.
            ("HTTP_PROXY", "http://127.0.0.1:9"),
            ("ALL_PROXY", "http://127.0.0.1:9"),
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "Sent to Mortise Cloud: https://cloud.test/snapshots/snp_1\n"
    );
    assert!(stderr(&output).contains("Deploy markers come with Team."));
    // A warning that echoes the token shows a mark instead.
    assert!(stderr(&output).contains("Mortise Cloud says: [MORTISE_TOKEN] is old."));
    assert!(!stderr(&output).contains("secret") && !stdout(&output).contains("secret"));

    let [request] = requests(&taken).try_into().ok().unwrap();
    assert_eq!(request.line, "POST /api/v1/snapshots HTTP/1.1");
    assert_eq!(
        request.header("authorization"),
        Some(format!("Bearer {TOKEN}").as_str())
    );
    assert_eq!(request.header("content-type"), Some("application/json"));
    assert_eq!(request.header("content-encoding"), Some("gzip"));
    let mut json = String::new();
    flate2::read::GzDecoder::new(request.body.as_slice())
        .read_to_string(&mut json)
        .unwrap();
    let document: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(document["environment"], "production");
    // The repository does not hold the commit that the flag names.
    assert_eq!(document["git"]["committed_at"], Value::Null);
    assert_eq!(document["ci"]["provider"], "other");
}

#[test]
fn a_shallow_clone_is_sent_without_commits_per_module_and_says_so() {
    // A repository with two commits, and a clone that has only the last one.
    let origin = common::copy_of_fixture();
    git(origin.path(), &["init", "-q"]);
    git(origin.path(), &["add", "-A"]);
    git(origin.path(), &["commit", "-q", "-m", "first"]);
    // The second commit adds two statements. The tests of one job run the first.
    let first = common::git_says(origin.path(), &["rev-parse", "HEAD"]);
    let added = "Modules/Billing/app/Added.php";
    std::fs::write(origin.path().join(added), "<?php\n\n$a = 1;\nreturn $a;\n").unwrap();
    let report = |third: u32, fourth: u32| {
        format!(
            r#"<coverage><file name="/ci/{added}"><line num="3" type="stmt" count="{third}"/><line num="4" type="stmt" count="{fourth}"/><metrics statements="2" coveredstatements="1"/></file></coverage>"#
        )
    };
    let job = origin.path().join("build/coverage/clover.xml");
    std::fs::write(&job, report(1, 0)).unwrap();
    git(origin.path(), &["add", "-A"]);
    git(origin.path(), &["commit", "-q", "-m", "second"]);
    // The report of a parallel job that runs the second statement only, and one without lines.
    let reports = tempfile::tempdir().unwrap();
    let other_job = reports.path().join("other.xml");
    std::fs::write(&other_job, report(0, 1)).unwrap();
    let counts_only = reports.path().join("counts.xml");
    std::fs::write(
        &counts_only,
        format!(
            r#"<coverage><file name="/ci/{added}"><metrics statements="2" coveredstatements="1"/></file></coverage>"#
        ),
    )
    .unwrap();

    // In the full clone, a pull request on the first commit has the coverage of those lines.
    let path = origin.path().to_str().unwrap();
    let pull = [
        "--dry-run",
        path,
        "--pull-request",
        "7",
        "--base-branch",
        "main",
    ];
    let dry_run = |args: &[&str]| {
        let output = push(&[&pull[..], args].concat(), &[]);
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        let document: Value = serde_json::from_str(&stdout(&output)).unwrap();
        let modules = document["snapshot"]["modules"].as_array().unwrap();
        let billing = modules.iter().find(|module| module["name"] == "Billing");
        (billing.unwrap().clone(), stderr(&output))
    };
    let (billing, notice) = dry_run(&["--base-commit", &first]);
    assert_eq!(
        billing["patch_coverage"],
        serde_json::json!({ "covered": 1, "statements": 2 })
    );
    assert_eq!(notice, "");
    // The reports of two parallel jobs merge by line, for the module and for the patch.
    let (job, other_job) = (job.to_str().unwrap(), other_job.to_str().unwrap());
    let merged = [
        "--base-commit",
        &first,
        "--coverage",
        job,
        "--coverage",
        other_job,
    ];
    let (billing, _) = dry_run(&merged);
    let both = serde_json::json!({ "covered": 2, "statements": 2 });
    assert_eq!(
        (&billing["coverage"], &billing["patch_coverage"]),
        (&both, &both)
    );
    // With the app folder of the machine that ran the tests, a file counts from there only.
    let (billing, _) = dry_run(&["--base-commit", &first, "--report-root", "/ci"]);
    assert_eq!(
        billing["patch_coverage"],
        serde_json::json!({ "covered": 1, "statements": 2 })
    );
    // Two reports that spell the same file in two ways merge by its path from there.
    let dotted = reports.path().join("dotted.xml");
    std::fs::write(&dotted, report(0, 1).replace("/ci/", "/ci/./")).unwrap();
    let (billing, _) = dry_run(
        &[
            &merged[..5],
            &[dotted.to_str().unwrap(), "--report-root", "/ci"],
        ]
        .concat(),
    );
    assert_eq!(
        (&billing["coverage"], &billing["patch_coverage"]),
        (&both, &both)
    );
    // A report whose lines are all outside the folder still has lines: 0 of 0.
    let (billing, notice) = dry_run(&["--base-commit", &first, "--report-root=/elsewhere"]);
    assert_eq!(notice, "");
    assert_eq!(
        (&billing["coverage"], &billing["patch_coverage"]),
        (
            &Value::Null,
            &serde_json::json!({ "covered": 0, "statements": 0 })
        )
    );
    // A report without lines cannot be merged: a usage error, before any request.
    let output = push(
        &[
            &pull[..],
            &["--coverage", job, "--coverage"],
            &[counts_only.to_str().unwrap()],
        ]
        .concat(),
        &[],
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains(&format!(
            "its lines of /ci/{added} give 0 of 0 statements covered and its metrics 1 of 2, \
             so it cannot be merged by line."
        )),
        "{}",
        stderr(&output)
    );
    // A base commit that the clone does not hold: no figure, and one notice.
    let (billing, notice) = dry_run(&["--base-commit", SHA]);
    assert_eq!(billing["patch_coverage"], Value::Null);
    assert_eq!(
        notice.trim(),
        format!(
            "mortise: git cannot compare the checkout with the base commit {SHA}, so the \
             coverage of the changed lines is not sent. Fetch the base branch with the \
             contents of its files."
        )
    );
    let folder = tempfile::tempdir().unwrap();
    let clone = folder.path().join("clone");
    // Without `--no-local`, git copies a path as it is and ignores the depth.
    let origin = origin.path().to_str().unwrap();
    git(
        folder.path(),
        &["clone", "-q", "--no-local", "--depth", "1", origin, "clone"],
    );

    let (url, taken) = stub(vec![(202, "", r#"{"id": "snp_1", "status": "queued"}"#)]);
    let output = push(
        &[clone.to_str().unwrap()],
        &[("MORTISE_TOKEN", TOKEN), ("MORTISE_CLOUD_URL", &url)],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let notice = "mortise: shallow clone: commits per module and the coverage of the changed \
                  lines are not sent. Set `fetch-depth: 0` on `actions/checkout`.";
    assert_eq!(
        stderr(&output).matches(notice).count(),
        1,
        "{}",
        stderr(&output)
    );

    let [request] = requests(&taken).try_into().ok().unwrap();
    let mut json = String::new();
    flate2::read::GzDecoder::new(request.body.as_slice())
        .read_to_string(&mut json)
        .unwrap();
    let document: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(document["git"]["shallow"], true);
    let modules = document["snapshot"]["modules"].as_array().unwrap();
    assert!(modules.iter().all(|module| module["churn"].is_null()));
    assert!(document["snapshot"]["co_changes"].is_null());
    // The run is for no pull request.
    assert!(
        modules
            .iter()
            .all(|module| module["patch_coverage"].is_null())
    );
}

#[test]
fn a_refused_document_fails_and_a_plan_limit_does_not() {
    for (status, body, code, said) in [
        (
            401,
            r#"{"title": "The token is not valid", "code": "invalid_token"}"#,
            4,
            "The token is not valid.",
        ),
        (
            422,
            r#"{"title": "The push document does not match the schema", "detail": "1 member is not valid.",
                "errors": [{"pointer": "/git/commit", "message": "Must be a full commit SHA."},
                           {"pointer": "/token", "message": "secretsecretsecret was sent."}]}"#,
            4,
            "  /git/commit: Must be a full commit SHA.",
        ),
        (
            402,
            r#"{"title": "Deploys come with Team"}"#,
            0,
            "The build goes on.",
        ),
    ] {
        let (url, taken) = stub(vec![(status, "", body)]);
        let output = push(
            &[fixture().to_str().unwrap()],
            &[("MORTISE_TOKEN", TOKEN), ("MORTISE_CLOUD_URL", &url)],
        );
        assert_eq!(
            output.status.code(),
            Some(code),
            "{status}: {}",
            stderr(&output)
        );
        assert!(
            stderr(&output).contains(said),
            "{status}: {}",
            stderr(&output)
        );
        assert!(!stderr(&output).contains("secret"), "{}", stderr(&output));
        assert_eq!(requests(&taken).len(), 1, "{status} is not tried again");
    }
}

#[test]
fn a_rate_limit_and_an_outage_are_tried_again_then_the_build_goes_on() {
    let wait = "Retry-After: 0\r\n";
    let (url, taken) = stub(vec![
        (429, wait, "{}"),
        (503, wait, "{}"),
        (502, wait, ""),
        (500, wait, ""),
    ]);
    let output = push(
        &[fixture().to_str().unwrap()],
        &[("MORTISE_TOKEN", TOKEN), ("MORTISE_CLOUD_URL", &url)],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("after 4 tries: HTTP 500"),
        "{}",
        stderr(&output)
    );
    assert_eq!(requests(&taken).len(), 4);
}

#[test]
fn a_document_over_a_limit_is_not_sent() {
    let app = common::copy_of_fixture();
    let class = format!("Modules\\Billing\\Models\\{}", "Long".repeat(275));
    std::fs::write(
        app.path().join("Modules/Checkout/app/Services/Long.php"),
        format!("<?php\n\nnamespace Modules\\Checkout\\Services;\n\nuse {class};\n"),
    )
    .unwrap();
    // The copy is in no repository, so the commit is given.
    let output = push(
        &[app.path().to_str().unwrap(), "--commit", SHA],
        &[("MORTISE_TOKEN", TOKEN)],
    );
    assert_eq!(output.status.code(), Some(4), "{}", stderr(&output));
    assert!(stderr(&output).contains("longer than 1,024 characters"));

    // A `mortise.json` over a limit of the rule allowed use is not sent either.
    std::fs::remove_file(app.path().join("Modules/Checkout/app/Services/Long.php")).unwrap();
    let (url, taken) = stub(vec![(202, "", r#"{"id": "snp_1", "status": "queued"}"#)]);
    std::fs::write(
        app.path().join("mortise.json"),
        format!(
            r###"{{"rules": {{"allowed-use": {{"modules": {{"Billing": ["##[set-output name=a]::{}"]}}}}}}}}"###,
            "Long".repeat(64)
        ),
    )
    .unwrap();
    let output = push(
        &[app.path().to_str().unwrap(), "--commit", SHA],
        &[("MORTISE_TOKEN", TOKEN), ("MORTISE_CLOUD_URL", &url)],
    );
    assert_eq!(output.status.code(), Some(4), "{}", stderr(&output));
    assert!(stderr(&output).ends_with(
        "which is longer than 255 characters. Mortise Cloud takes no longer module name. \
         Nothing was sent.\n"
    ));
    // The name cannot give the GitHub runner a workflow command.
    let said = stderr(&output);
    assert!(!said.contains("##[") && !said.contains("::"), "{said}");
    assert!(requests(&taken).is_empty());
}
