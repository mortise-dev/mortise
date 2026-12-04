//! `mortise check` on the fixture shop-api: its exit codes and its three formats.
//! The rules themselves are tested in `mortise-core`.

mod common;

use std::process::Output;

use common::{TOKEN, fixture, stderr, stdout};

/// A copy of shop-api with this `mortise.json`.
fn copy_with(rules: &str) -> tempfile::TempDir {
    let app = common::copy_of_fixture();
    std::fs::write(app.path().join("mortise.json"), rules).unwrap();
    app
}

/// `mortise check` without a token: Mortise Cloud is not asked.
fn check(args: &[&str]) -> Output {
    common::mortise("check", args, &[])
}

/// What `mortise check` prints for shop-api when no finding is accepted.
const SHOP_API: &str = "\
Modules/Checkout/app/Listeners/RequestShipment.php:6: problem: Checkout and Shipping use each other. 2 files in Checkout, 4 files in Shipping.
Modules/Checkout/app/Http/Controllers/OrderController.php:5: problem: Checkout reads Modules\\Billing\\Models\\Invoice directly. Billing offers Contracts and Events.
Modules/Checkout/app/Listeners/CreateInvoiceOnPaid.php:5: problem: Checkout reads Modules\\Billing\\Models\\Invoice directly. Billing offers Contracts and Events.
Modules/Checkout/app/Services/InvoiceSync.php:5: problem: Checkout reads Modules\\Billing\\Models\\Invoice directly. Billing offers Contracts and Events.
Modules/Notifications: warning: Notifications is 39% covered. The limit is 50%.
2 problems, 1 warning. 7 modules checked against 2 rules and 5 checks.
";

#[test]
fn text_gives_one_line_per_problem_and_a_problem_fails() {
    let output = check(&[fixture().to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(stdout(&output), SHOP_API);
}

#[test]
fn a_finding_accepted_in_mortise_cloud_is_marked_and_does_not_fail_the_check() {
    let app = common::copy_of_fixture();
    let path = app.path().to_str().unwrap();
    // The cloud lists only the acceptances that are active today.
    let both = r#"{"findings": [
        {"key": "NoCircularUse|*|Checkout,Shipping", "until": "2099-01-31"},
        {"key": "PublicSurfaceOnly|Checkout|Billing", "until": "2099-02-01"},
        {"key": "PublicSurfaceOnly|Checkout|Orders", "until": "2099-02-01"}
    ]}"#;
    // The cloud no longer lists one acceptance, and an answer kept on the way lists another
    // that ended in 2000.
    let expired = r#"{"findings": [
        {"key": "NoCircularUse|*|Checkout,Shipping", "until": "2099-01-31"},
        {"key": "PublicSurfaceOnly|Checkout|Billing", "until": "2000-01-01"}
    ]}"#;
    let (url, taken) = common::stub(vec![
        (200, "", both),
        (200, "", both),
        (200, "", both),
        (200, "", expired),
    ]);
    // Without a token nothing is asked, though the host is set.
    let output = common::mortise("check", &[path], &[("MORTISE_CLOUD_URL", &url)]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        (stdout(&output).as_str(), stderr(&output).as_str()),
        (SHOP_API, "")
    );

    let cloud = |args: &[&str]| {
        let mut all = vec![path];
        all.extend(args);
        common::mortise(
            "check",
            &all,
            &[
                ("MORTISE_CLOUD_URL", &url),
                ("MORTISE_TOKEN", TOKEN),
                ("GITHUB_ACTIONS", "true"),
                ("GITHUB_REPOSITORY", "acme/shop-api"),
            ],
        )
    };
    let output = cloud(&[]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "\
Modules/Checkout/app/Listeners/RequestShipment.php:6: problem: Checkout and Shipping use each other. 2 files in Checkout, 4 files in Shipping. Accepted in Mortise Cloud until 31 Jan 2099.
Modules/Checkout/app/Http/Controllers/OrderController.php:5: problem: Checkout reads Modules\\Billing\\Models\\Invoice directly. Billing offers Contracts and Events. Accepted in Mortise Cloud until 1 Feb 2099.
Modules/Checkout/app/Listeners/CreateInvoiceOnPaid.php:5: problem: Checkout reads Modules\\Billing\\Models\\Invoice directly. Billing offers Contracts and Events. Accepted in Mortise Cloud until 1 Feb 2099.
Modules/Checkout/app/Services/InvoiceSync.php:5: problem: Checkout reads Modules\\Billing\\Models\\Invoice directly. Billing offers Contracts and Events. Accepted in Mortise Cloud until 1 Feb 2099.
Modules/Notifications: warning: Notifications is 39% covered. The limit is 50%.
2 problems, 1 warning. 7 modules checked against 2 rules and 5 checks.
"
    );
    assert_eq!(
        stderr(&output),
        "2 findings are accepted in Mortise Cloud and did not fail the check.\n"
    );

    // The warning is not accepted, so it still fails the check when warnings do.
    let output = cloud(&["--format", "github", "--fail-on", "warnings"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stdout(&output).lines().next(),
        Some(
            "::notice file=Modules/Checkout/app/Listeners/RequestShipment.php,line=6,title=No circular use::Checkout and Shipping use each other. 2 files in Checkout, 4 files in Shipping. Accepted in Mortise Cloud until 31 Jan 2099."
        )
    );

    let output = cloud(&["--format", "json"]);
    let printed: serde_json::Value = serde_json::from_str(&stdout(&output)).unwrap();
    let until: Vec<&str> = printed["list"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| finding["accepted_until"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(until, ["2099-01-31", "2099-02-01", ""]);

    // An acceptance that ended is not listed, and its finding fails the check again.
    let output = cloud(&[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).starts_with("1 finding is accepted"));

    // The request carries the token, the repository and the app folder, and nothing else.
    let requests = common::requests(&taken);
    assert_eq!(requests.len(), 4);
    let request = &requests[0];
    assert_eq!(
        request.line,
        "GET /api/v1/accepted-findings?repository=acme%2Fshop-api&app_path=. HTTP/1.1"
    );
    assert_eq!(
        request.header("authorization"),
        Some(&*format!("Bearer {TOKEN}"))
    );
    assert!(request.body.is_empty());
}

#[test]
fn a_cloud_that_does_not_answer_leaves_every_finding_counted() {
    let app = common::copy_of_fixture();
    let path = app.path().to_str().unwrap();
    let wait = "Retry-After: 0\r\n";
    let mismatch = r#"{"title": "The app folder ##[x] does not match.", "status": 422}"#;
    let (url, taken) = common::stub(vec![
        (503, wait, ""),
        (503, wait, ""),
        (503, wait, ""),
        (503, wait, ""),
        (422, "", mismatch),
        (
            200,
            "",
            r#"{"findings": [{"key": "NoCircularUse|*|Checkout,Shipping"}]}"#,
        ),
    ]);
    for (host, said) in [
        (url.as_str(), "(HTTP 503)"),
        // Text from the cloud cannot start a workflow command.
        (
            url.as_str(),
            "(HTTP 422: The app folder #\\#[x] does not match.)",
        ),
        (
            url.as_str(),
            "in a way that this version of Mortise does not know",
        ),
        ("http://mortisecloud.com", "is not an https address"),
        // The address is not repeated: it could hold the token.
        (
            format!("https://{TOKEN}@mortisecloud.com").as_str(),
            "names a user",
        ),
    ] {
        let output = common::mortise(
            "check",
            &[path],
            &[("MORTISE_CLOUD_URL", host), ("MORTISE_TOKEN", TOKEN)],
        );
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(stdout(&output), SHOP_API);
        let warning = stderr(&output);
        assert!(warning.contains(said), "{warning}");
        assert!(warning.contains("Every finding counts"), "{warning}");
        assert!(!warning.contains("secretsecret"), "{warning}");
    }
    // An address that is not UTF-8 is wrong, not missing: the token does not go to the
    // default host.
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_mortise"))
            .args(["check", path])
            .env_clear()
            .env("MORTISE_TOKEN", TOKEN)
            .env(
                "MORTISE_CLOUD_URL",
                std::ffi::OsStr::from_bytes(b"https://mortise\xffcloud.com"),
            )
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(stderr(&output).contains("is not an https address"));
    }
    // Outside a repository and outside GitHub Actions, the request names the app folder only.
    assert!(
        common::requests(&taken)[0]
            .line
            .starts_with("GET /api/v1/accepted-findings?app_path=. ")
    );
}

#[test]
fn github_marks_each_file_that_reads_an_internal_class() {
    let output = check(&[fixture().to_str().unwrap(), "--format", "github"]);
    assert_eq!(output.status.code(), Some(1));
    let out = stdout(&output);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines[..5],
        [
            "::error file=Modules/Checkout/app/Listeners/RequestShipment.php,line=6,title=No circular use::Checkout and Shipping use each other. 2 files in Checkout, 4 files in Shipping.",
            r"::error file=Modules/Checkout/app/Http/Controllers/OrderController.php,line=5,title=Public surface only::Checkout reads Modules\Billing\Models\Invoice directly. Billing offers Contracts and Events.",
            r"::error file=Modules/Checkout/app/Listeners/CreateInvoiceOnPaid.php,line=5,title=Public surface only::Checkout reads Modules\Billing\Models\Invoice directly. Billing offers Contracts and Events.",
            r"::error file=Modules/Checkout/app/Services/InvoiceSync.php,line=5,title=Public surface only::Checkout reads Modules\Billing\Models\Invoice directly. Billing offers Contracts and Events.",
            // A module folder is not a file, and `%` is escaped.
            "::warning title=Coverage limit::Notifications is 39%25 covered. The limit is 50%25.",
        ]
    );
}

#[test]
fn without_a_problem_the_check_passes_unless_warnings_fail_it() {
    let app = copy_with(
        r#"{"rules": {"no-circular-use": false, "public-surface-only": {"enabled": false}}}"#,
    );
    let path = app.path().to_str().unwrap();

    let output = check(&[path]);
    assert_eq!(output.status.code(), Some(0), "{}", stdout(&output));
    assert_eq!(
        check(&[path, "--fail-on", "warnings"]).status.code(),
        Some(1)
    );
    // Under a limit of 30 Notifications is no longer a warning.
    let output = check(&[path, "--fail-on", "warnings", "--coverage-limit", "30"]);
    assert_eq!(output.status.code(), Some(0), "{}", stdout(&output));
    // The report was made in `/var/www/html`. From another folder no file of it counts.
    let output = check(&[path, "--fail-on", "warnings", "--report-root", "/srv/shop"]);
    assert_eq!(output.status.code(), Some(0), "{}", stdout(&output));
    // A relative folder names no folder of that machine.
    let output = check(&[path, "--report-root", "."]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains(
            "--report-root takes the app folder of the machine that wrote the reports as an \
             absolute Unix folder, such as /var/www/html, not ."
        ),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_use_outside_the_list_marks_each_file_in_every_format() {
    let layered = fixture().with_file_name("layered");
    let path = layered.to_str().unwrap();
    let output = check(&[path]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "\
Modules/Audit/app/Listeners/RecordCharge.php:5: problem: Audit uses Billing. mortise.json lets Audit use no module.
Modules/Audit/app/Services/ChargeTrail.php:6: problem: Audit uses Billing. mortise.json lets Audit use no module.
mortise.json: warning: mortise.json names Reports in allowed-use, and the app has no module of that name. Correct the name in mortise.json.
1 problem, 1 warning. 5 modules checked against 3 rules and 4 checks.
"
    );

    let output = check(&[path, "--format", "github"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stdout(&output).lines().take(3).collect::<Vec<_>>(),
        [
            "::error file=Modules/Audit/app/Listeners/RecordCharge.php,line=5,title=Allowed use::Audit uses Billing. mortise.json lets Audit use no module.",
            "::error file=Modules/Audit/app/Services/ChargeTrail.php,line=6,title=Allowed use::Audit uses Billing. mortise.json lets Audit use no module.",
            "::warning file=mortise.json,title=Allowed use::mortise.json names Reports in allowed-use, and the app has no module of that name. Correct the name in mortise.json.",
        ]
    );

    let output = check(&[path, "--format=json"]);
    assert_eq!(output.status.code(), Some(1));
    let printed: mortise_core::Findings = serde_json::from_str(&stdout(&output)).unwrap();
    assert_eq!(printed, mortise_core::read_app(&layered).unwrap().findings);

    // With ci.fail off the same break passes.
    let app = tempfile::tempdir().unwrap();
    common::copy_dir(&layered, app.path());
    let rules = app.path().join("mortise.json");
    let json = std::fs::read_to_string(&rules).unwrap();
    std::fs::write(&rules, json.replacen('{', r#"{"ci": {"fail": false},"#, 1)).unwrap();
    let output = check(&[app.path().to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(stdout(&output).contains("1 problem, 1 warning."));
    assert!(stderr(&output).contains("mortise.json turns off"));
}

#[test]
fn a_rule_this_version_does_not_know_is_a_warning_and_changes_no_exit_code() {
    let app = copy_with(r#"{"rules": {"max-depth": {"limit": 3}}}"#);
    let output = check(&[app.path().to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(
        stderr(&output),
        format!(
            "mortise: mortise {} does not know the rule \"max-depth\" in mortise.json and ignores it. A newer version may report more.\n",
            env!("CARGO_PKG_VERSION")
        )
    );
    // A passing check still passes. The names are quoted and cannot start a workflow command.
    let app = copy_with(
        r#"{"rules": {"no-circular-use": false, "public-surface-only": {"enabled": false}, "::error::x": 1, "a##[b": 2, "": 3}}"#,
    );
    let output = check(&[app.path().to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let said = stderr(&output);
    assert!(
        said.contains(r#"the rules ":\:error:\:x", "a#\#[b", "" in"#),
        "{said}"
    );
}

#[test]
fn a_folder_that_is_not_an_app_exits_3() {
    let folder = tempfile::tempdir().unwrap();
    let output = check(&[folder.path().to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(3));
    assert!(stdout(&output).is_empty());
    assert!(stderr(&output).contains("is not a Laravel app"));
}

#[test]
fn a_wrong_command_line_exits_2() {
    let output = check(&[fixture().to_str().unwrap(), "--format", "sarif"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stdout(&output).is_empty());
    assert!(stderr(&output).contains("--format takes text, json or github, not sarif."));

    // A flag left without its value does not take the next flag as its value.
    let output = check(&["--coverage", "--format", "github"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("--coverage needs a value, and --format looks like an option.")
    );

    // A report given with --coverage must be a clover report: no other report is used instead.
    let folder = tempfile::tempdir().unwrap();
    let report = folder.path().join("clover.xml");
    std::fs::write(&report, "<phpunit/>").unwrap();
    let args = [fixture(), "--coverage".into(), report];
    let args: Vec<&str> = args.iter().map(|arg| arg.to_str().unwrap()).collect();
    let output = check(&args);
    assert_eq!(output.status.code(), Some(2));
    assert!(stdout(&output).is_empty());
    assert!(stderr(&output).contains("it has no coverage element"));
}

#[test]
fn content_of_the_app_cannot_start_a_line_of_its_own() {
    let app = copy_with("{}");
    std::fs::write(
        app.path().join("modules_statuses.json"),
        r#"{"Billing": true, "Old\n::error::injected": true}"#,
    )
    .unwrap();
    for (format, escaped) in [
        ("text", r"Old\n::error::injected"),
        ("github", "Old%0A::error::injected"),
    ] {
        let output = check(&[app.path().to_str().unwrap(), "--format", format]);
        let out = stdout(&output);
        assert!(out.contains(escaped), "{out}");
        assert!(
            !out.lines()
                .any(|line| line.starts_with("::error::injected")),
            "{out}"
        );
    }
}

#[test]
fn a_read_of_the_tables_of_another_module_marks_each_file_and_fails() {
    let tables = fixture().with_file_name("tables");
    let output = check(&[tables.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "\
Modules/Checkout/app/Models/LegacyInvoice.php:9: problem: Checkout reads invoices, a table that Billing creates.
Modules/Checkout/app/Services/Totals.php:11: problem: Checkout reads invoices and payments, tables that Billing creates.
Modules/Checkout/app/Services/Totals.php:13: problem: Checkout reads orders, a table that Orders creates.
Modules/Checkout/database/migrations/2026_01_03_000000_create_carts_table.php:11: problem: Checkout reads orders, a table that Orders creates.
2 problems, 0 warnings. 4 modules checked against 3 rules and 4 checks.
"
    );
}
