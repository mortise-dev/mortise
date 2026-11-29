//! The push document of shop-api, whose shape is a contract with Mortise Cloud (its request R8).
//!
//! The schema is `website/public/schema/push-document-1.json`, the file the docs site publishes at its
//! `$id`, with the same members as the cloud's copy. `push/example-shop-api.json` is a copy of `mortise-cloud/docs/spec/contract` at `fedac7e`.
//! `push/shop-api.json` is the document this Mortise writes. After a change to a type in the document, write it again with
//! `UPDATE_SNAPSHOTS=1 cargo test -p mortise-core --test push` and review the change: a member that
//! is removed, renamed or changes its type needs a new `SCHEMA_VERSION`.

use std::path::{Path, PathBuf};

use mortise_core::Detail;

use mortise_core::{
    AppSnapshot, CoChange, Counted, NoPatchCoverage, PushBackfill, PushCi, PushContext, PushGit,
    PushLimit, ReadCache, ReadOptions, ReportRoot, StaticAnalysis, StaticAnalysisFault,
    StaticAnalysisRead, TestDurationFault, TestDurationRead, commit_time, push_document, read_app,
    read_app_cached, read_patch_coverage,
};
use serde_json::{Value, json};

/// The public URL of schema version 1. A new version gets a new file and URL; this one stays.
const SCHEMA_ID: &str = "https://mortise-dev.github.io/mortise/schema/push-document-1.json";

fn here(file: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/push")
        .join(file)
}

fn json(file: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(here(file)).unwrap()).unwrap()
}

/// The envelope of the cloud's example, from a shallow clone.
fn context() -> PushContext {
    let sha = |s: &str| Some(s.to_owned());
    PushContext {
        generated_at: "2026-11-24T14:03:11Z".to_owned(),
        tool_version: "0.2.0".to_owned(),
        app_path: ".".to_owned(),
        git: PushGit {
            repository: sha("acme/shop-api"),
            commit: "9b2e4c71d0a85f3e6c1b7a24d8e0f5a3c9d61e2b".to_owned(),
            head_commit: sha("c41f0d9a7e3b52816d4c0a9f1e7b3d5a2c8e6f40"),
            branch: sha("split-invoices"),
            base_branch: sha("main"),
            base_commit: sha("e07a3d5c19b84f2a6d0c7e1b9f3a5d8c2e4b6a10"),
            pull_request: Some(42),
            shallow: true,
            committed_at: sha("2026-11-24T14:01:52Z"),
        },
        ci: PushCi {
            provider: "github-actions".to_owned(),
            run_id: sha("12093847561"),
            run_attempt: Some(1),
            run_url: sha("https://github.com/acme/shop-api/actions/runs/12093847561"),
        },
        environment: None,
        backfill: None,
    }
}

/// Every member of `expected` is in `actual` with the same value, except the members named
/// in `skip`. `actual` may have more members: version 1 allows an optional member anywhere.
fn holds(actual: &Value, expected: &Value, skip: &[&str], at: &str) {
    match (actual, expected) {
        (Value::Object(actual), Value::Object(expected)) => {
            for (name, value) in expected
                .iter()
                .filter(|(name, _)| !skip.contains(&name.as_str()))
            {
                let Some(found) = actual.get(name) else {
                    panic!("{at}/{name} is missing");
                };
                holds(found, value, skip, &format!("{at}/{name}"));
            }
        }
        (Value::Array(actual), Value::Array(expected)) => {
            assert_eq!(actual.len(), expected.len(), "{at} has another length");
            for (index, (found, value)) in actual.iter().zip(expected).enumerate() {
                holds(found, value, skip, &format!("{at}/{index}"));
            }
        }
        _ => assert_eq!(actual, expected, "{at} differs"),
    }
}

/// Whether `value` is valid against the cloud's schema, with what is wrong when it is not.
fn validate(value: &Value) -> Result<(), String> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../website/public/schema/push-document-1.json");
    let schema_json: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let id = schema_json["$id"].as_str().unwrap().to_owned();
    assert_eq!(id, SCHEMA_ID);
    let mut schemas = boon::Schemas::new();
    let mut compiler = boon::Compiler::new();
    compiler.enable_format_assertions();
    compiler.add_resource(&id, schema_json).unwrap();
    let schema = compiler.compile(&id, &mut schemas).unwrap();
    schemas
        .validate(value, schema)
        .map_err(|error| format!("{error:#}"))
}

/// Panics when `value` is not valid against the cloud's schema.
fn assert_valid(value: &Value) {
    if let Err(error) = validate(value) {
        panic!("not valid against the schema: {error}");
    }
}

/// Reads the app in `root` as `mortise push` does, with these reports of PHPStan and JUnit given.
fn read_as_push(root: &Path, report: Option<&str>, junit: Option<&str>) -> AppSnapshot {
    let options = ReadOptions {
        static_analysis: StaticAnalysisRead::All {
            report: report.map(PathBuf::from),
        },
        test_durations: TestDurationRead::Report {
            report: junit.map(PathBuf::from),
        },
        ..ReadOptions::default()
    };
    read_app_cached(
        root,
        &Default::default(),
        &options,
        &mut ReadCache::default(),
    )
    .unwrap()
}

/// The test duration of each module, by name, in the order of the read.
fn test_durations(app: &AppSnapshot) -> Vec<(&str, Option<u32>)> {
    let modules = app.modules.iter();
    modules
        .map(|module| (module.name.as_str(), module.test_duration_ms))
        .collect()
}

/// The static analysis of the module `name`.
fn static_analysis(app: &AppSnapshot, name: &str) -> Option<(Option<u32>, Option<u32>)> {
    let module = app.modules.iter().find(|module| module.name == name);
    module
        .unwrap()
        .static_analysis
        .map(|StaticAnalysis { errors, baseline }| (errors, baseline))
}

#[test]
fn the_document_of_shop_api_keeps_its_shape() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/shop-api");
    let app = read_as_push(
        &fixture,
        Some("build/phpstan.json"),
        Some("build/junit.xml"),
    );
    assert_eq!(app.static_analysis_faults, []);
    assert_eq!(app.test_duration_faults, []);
    // The test cases of the PHPUnit report under each module's folder, from a container. A
    // module without one has 0. The test of the app itself, 5 seconds, counts nowhere. The
    // two of Catalog take 1.45 and 0.05 ms: the sum is rounded once, to 2.
    let phpunit = [
        ("Billing", Some(243)),
        ("Catalog", Some(2)),
        ("Checkout", Some(0)),
        ("Inventory", Some(0)),
        ("Notifications", Some(0)),
        ("Shipping", Some(0)),
        ("Users", Some(0)),
    ];
    assert_eq!(test_durations(&app), phpunit);
    // Pest names a file relative to the app, then `::` and the test, which can hold a path.
    // It names a PHPUnit class that it runs by the class, so that test counts nowhere.
    let pest = read_as_push(&fixture, None, Some("build/pest-junit.xml"));
    let pest = test_durations(&pest);
    assert_eq!(&pest[..2], [("Billing", Some(32)), ("Catalog", Some(0))]);
    assert_eq!(&pest[5..], [("Shipping", Some(0)), ("Users", Some(250))]);
    // The messages and the baseline counts of the files under each module's folder. The
    // report and the baseline also name a file of the app itself, which counts nowhere.
    assert_eq!(static_analysis(&app, "Billing"), Some((Some(3), Some(3))));
    assert_eq!(static_analysis(&app, "Catalog"), Some((Some(1), Some(0))));
    assert_eq!(static_analysis(&app, "Users"), Some((Some(0), Some(4))));
    // A read that does not ask for it, as the window's, opens neither file.
    let plain = read_app(&fixture).unwrap();
    assert_eq!(static_analysis(&plain, "Billing"), None);
    assert!(test_durations(&plain).iter().all(|(_, ms)| ms.is_none()));
    // With the app folder of the machine that made the reports, a file counts from there
    // only, for the coverage, the errors and the test durations.
    let from_root = |root: &str| {
        let options = ReadOptions {
            static_analysis: StaticAnalysisRead::All {
                report: Some(PathBuf::from("build/phpstan.json")),
            },
            test_durations: TestDurationRead::Report {
                report: Some(PathBuf::from("build/junit.xml")),
            },
            report_root: ReportRoot::parse(root),
            ..ReadOptions::default()
        };
        let app = read_app_cached(
            &fixture,
            &Default::default(),
            &options,
            &mut ReadCache::default(),
        );
        let app = app.unwrap();
        let billing = app.modules.iter().find(|module| module.name == "Billing");
        let billing = billing.unwrap();
        (
            billing.coverage,
            static_analysis(&app, "Billing"),
            billing.test_duration_ms,
        )
    };
    let billing = app.modules.iter().find(|module| module.name == "Billing");
    assert_eq!(
        from_root("//var/www/html/"),
        (
            billing.unwrap().coverage,
            Some((Some(3), Some(3))),
            Some(243)
        )
    );
    assert_eq!(
        from_root("/var/www"),
        (None, Some((Some(0), Some(3))), Some(0))
    );
    let mut document = push_document(app.clone(), context());
    // When the checkout wrote the report: the time the cloud's example was made.
    document.snapshot.coverage_report.as_mut().unwrap().written = Some(1_795_369_951);
    let mut written = serde_json::to_string_pretty(&document).unwrap();
    written.push('\n');

    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        std::fs::write(here("shop-api.json"), &written).unwrap();
    }
    let committed = std::fs::read_to_string(here("shop-api.json")).unwrap();
    assert_eq!(
        written,
        committed.replace("\r\n", "\n"),
        "the push document changed"
    );

    let value: Value = serde_json::from_str(&written).unwrap();
    assert_valid(&value);

    // Billing has no accepted surface, so its folders `Contracts` and `Events` count.
    // No other module names `InvoiceNumbering`. Users has an accepted surface.
    let modules = &document.snapshot.modules;
    let public = |name: &str| {
        let module = modules.iter().find(|module| module.name == name).unwrap();
        module.public_classes.clone().unwrap()
    };
    assert_eq!(
        public("Billing"),
        [
            r"Modules\Billing\Contracts\InvoiceNumbering",
            r"Modules\Billing\Contracts\PaymentGateway",
            r"Modules\Billing\Events\InvoiceIssued",
            r"Modules\Billing\Events\InvoicePaid",
            r"Modules\Billing\Events\PaymentFailed",
        ]
    );
    assert_eq!(public("Users"), [r"Modules\Users\Contracts\UserLookup"]);
    // A class is in a list exactly when a reference to it is not internal.
    let mut internal = 0;
    for link in &document.snapshot.links {
        for reference in &link.refs {
            let listed = public(&link.to).contains(&reference.class);
            assert_eq!(listed, !reference.internal, "{}", reference.class);
            internal += usize::from(reference.internal);
        }
    }
    assert!(internal > 0);

    // A list over a limit of the cloud is null, not cut, and the other lists stay.
    let mut large = app;
    let module = |name: &str| {
        modules
            .iter()
            .position(|module| module.name == name)
            .unwrap()
    };
    let (billing, users) = (module("Billing"), module("Users"));
    large.modules[billing].public_classes =
        Some(vec![r"Modules\Billing\Contracts\A".into(); 1_001]);
    large.modules[users].public_classes = Some(vec!["a".repeat(1_025)]);
    let large = push_document(large, context()).snapshot.modules;
    assert_eq!(large[billing].public_classes, None);
    assert_eq!(large[users].public_classes, None);
    let catalog = module("Catalog");
    assert_eq!(
        large[catalog].public_classes,
        modules[catalog].public_classes
    );

    // A document of Mortise 1.0.0 has none of these members and stays valid.
    let mut older = value.clone();
    older["git"].as_object_mut().unwrap().remove("committed_at");
    older.as_object_mut().unwrap().remove("backfill");
    for module in older["snapshot"]["modules"].as_array_mut().unwrap() {
        module.as_object_mut().unwrap().remove("public_classes");
        module.as_object_mut().unwrap().remove("static_analysis");
        module.as_object_mut().unwrap().remove("patch_coverage");
        module.as_object_mut().unwrap().remove("test_duration_ms");
    }
    let snapshot = older["snapshot"].as_object_mut().unwrap();
    // The envelope names a shallow clone.
    assert_eq!(snapshot.remove("co_changes"), Some(Value::Null));
    assert_valid(&older);

    // A document of a run that sends past commits names a branch, a commit time and no deploy.
    let mut past = document.clone();
    past.backfill = Some(PushBackfill {
        position: 3,
        of: 13,
    });
    let past = |change: &dyn Fn(&mut mortise_core::PushDocument)| {
        let mut past = past.clone();
        change(&mut past);
        validate(&serde_json::to_value(&past).unwrap())
    };
    assert!(past(&|_| {}).is_err(), "a pull request");
    assert_eq!(past(&|past| past.git.pull_request = None), Ok(()));
    let without_time = past(&|past| {
        past.git.pull_request = None;
        past.git.committed_at = None;
    });
    assert!(without_time.is_err(), "no commit time");
    let deploy = past(&|past| {
        past.git.pull_request = None;
        past.environment = Some("production".to_owned());
    });
    assert!(deploy.is_err(), "a deploy");

    // The example was read from a full clone, so its churn is there and ours is not.
    // It is older than the check of module names, which the cloud stores as a check it does not know.
    let mut value = value;
    value["snapshot"]["findings"]["checks"]
        .as_array_mut()
        .unwrap()
        .retain(|result| result["check"] != "UniqueModuleName");
    holds(
        &value,
        &json("example-shop-api.json"),
        &["churn", "shallow"],
        "",
    );
}

#[test]
fn the_rule_allowed_use_needs_no_new_schema_version() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/layered");
    let document = push_document(read_app(&fixture).unwrap(), context());
    assert_eq!(document.schema_version, 1);
    let value = serde_json::to_value(&document).unwrap();
    assert_valid(&value);
    let snapshot = &value["snapshot"];
    assert_eq!(
        snapshot["rules"]["allowed_use"],
        json!({
            "enabled": true,
            "modules": {
                "Audit": [],
                "History": ["Audit", "Billing", "Reports"],
                "Legacy": []
            }
        })
    );
    assert_eq!(
        snapshot["findings"]["list"][0],
        json!({
            "severity": "Problem",
            "check": "AllowedUse",
            "module": "Audit",
            "detail": { "OutsideAllowedUse": { "of": "Billing", "files": 2 } }
        })
    );

    // The schema describes the member: a wrong type or a value over a limit is refused,
    // and the core reports each limit before a push. A name that is no module stays valid.
    let with = |allowed_use: Value| {
        let mut value = value.clone();
        value["snapshot"]["rules"]["allowed_use"] = allowed_use.clone();
        let mut document = document.clone();
        // A wrong type has no place in the core's type.
        document.snapshot.rules.allowed_use = serde_json::from_value(allowed_use).ok();
        (validate(&value), document.over_limit())
    };
    let lists = |modules: Value| with(json!({ "enabled": true, "modules": modules }));
    let numbered = |count: usize| (0..count).map(|n| format!("Module{n}"));
    let (long, longest) = ("a".repeat(256), "é".repeat(255));

    assert_eq!(
        lists(json!({ "": [""], "Nowhere": [longest] })),
        (Ok(()), None)
    );
    for wrong in [
        json!({ "enabled": "yes", "modules": {} }),
        json!({ "enabled": true, "modules": [] }),
        json!({ "enabled": true, "modules": { "Audit": [1] } }),
        json!({ "enabled": true }),
        Value::Null,
    ] {
        assert!(with(wrong.clone()).0.is_err(), "{wrong} is valid");
    }
    let too_many = |what| {
        Some(PushLimit::TooMany {
            what,
            count: 2_001,
            limit: 2_000,
        })
    };
    let too_long = Some(PushLimit::AllowedNameTooLong { name: long.clone() });
    let entries: Vec<String> = numbered(2_001).collect();
    let many: serde_json::Map<String, Value> =
        numbered(2_001).map(|name| (name, json!([]))).collect();
    for (modules, limit) in [
        (
            json!({ "Audit": entries }),
            too_many(Counted::AllowedEntries),
        ),
        (Value::Object(many), too_many(Counted::AllowedLists)),
        (json!({ long.as_str(): [] }), too_long.clone()),
        (json!({ "Audit": [long.as_str()] }), too_long),
    ] {
        let (valid, over) = lists(modules);
        assert!(valid.is_err(), "{limit:?} is valid");
        assert_eq!(over, limit);
    }
}

#[test]
fn a_report_that_cannot_be_read_gives_a_fault_and_no_count() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/shop-api");
    let folder = tempfile::tempdir().unwrap();
    let app = folder.path();
    copy_dir(&fixture, app);
    let write = |file: &str, text: &str| std::fs::write(app.join(file), text).unwrap();

    // Without a report given, the one that `mortise.json` names is read.
    write(
        "mortise.json",
        r#"{"phpstan": {"report": "build/phpstan.json"}}"#,
    );
    let read = read_as_push(app, None, None);
    assert_eq!(read.static_analysis_faults, []);
    assert_eq!(static_analysis(&read, "Billing"), Some((Some(3), Some(3))));

    // The report given wins. It is the text of PHPStan, not its JSON: no module has
    // errors, and the baseline stays.
    write("build/text.json", "Note: Using configuration file.");
    let read = read_as_push(app, Some("build/text.json"), None);
    assert_eq!(
        read.static_analysis_faults,
        [StaticAnalysisFault::Report {
            file: "build/text.json".into(),
            message: "expected value at line 1 column 1".into(),
        }]
    );
    assert_eq!(static_analysis(&read, "Billing"), Some((None, Some(3))));
    // A report that is no file, such as a folder or a pipe, is not opened.
    let read = read_as_push(app, Some("build"), None);
    let [StaticAnalysisFault::Report { message, .. }] = &read.static_analysis_faults[..] else {
        panic!("{:?}", read.static_analysis_faults);
    };
    assert_eq!(message, "it is not a file");

    // A path that a file of the app holds is opened only inside the app folder.
    write(
        "mortise.json",
        r#"{"phpstan": {"report": "../phpstan.json"}}"#,
    );
    write("phpstan.neon", "includes:\n    - ../team-baseline.neon\n");
    let read = read_as_push(app, None, None);
    let inside = "it is not a relative path inside the app folder";
    assert_eq!(
        read.static_analysis_faults,
        [
            StaticAnalysisFault::Report {
                file: "../phpstan.json".into(),
                message: inside.into(),
            },
            StaticAnalysisFault::Baseline {
                file: "../team-baseline.neon".into(),
                message: inside.into(),
            },
        ]
    );
    assert_eq!(static_analysis(&read, "Billing"), None);

    // The JUnit report follows the same rules. Without a report, no module has a duration.
    let no_duration = |read: &AppSnapshot| {
        let durations = test_durations(read);
        assert!(
            durations.iter().all(|(_, ms)| ms.is_none()),
            "{durations:?}"
        );
    };
    write("mortise.json", r#"{"tests": {"junit": "build/junit.xml"}}"#);
    let read = read_as_push(app, None, None);
    assert_eq!(read.test_duration_faults, []);
    assert_eq!(test_durations(&read)[0], ("Billing", Some(243)));
    let read = read_as_push(app, None, Some("build/phpstan.json"));
    assert_eq!(
        read.test_duration_faults,
        [TestDurationFault::Report {
            file: "build/phpstan.json".into(),
            message: "its root element is not testsuites or testsuite".into(),
        }]
    );
    no_duration(&read);
    write("mortise.json", r#"{"tests": {"junit": "../junit.xml"}}"#);
    let read = read_as_push(app, None, None);
    assert_eq!(
        read.test_duration_faults,
        [TestDurationFault::Report {
            file: "../junit.xml".into(),
            message: inside.into(),
        }]
    );
    no_duration(&read);
    write("mortise.json", r#"{"tests": "build/junit.xml"}"#);
    let read = read_as_push(app, None, None);
    assert_eq!(
        read.test_duration_faults,
        [TestDurationFault::Settings {
            message: "tests is not a JSON object".into(),
        }]
    );
    no_duration(&read);

    // A `phpstan` that is no object names no report. A baseline that the config
    // includes and that is not there leaves no count at all: the member is null.
    write("mortise.json", r#"{"phpstan": ["build/phpstan.json"]}"#);
    write("phpstan.neon", "includes:\n    - gone-baseline.neon\n");
    let read = read_as_push(app, None, None);
    let [
        StaticAnalysisFault::Settings { message },
        StaticAnalysisFault::Baseline { file, .. },
    ] = &read.static_analysis_faults[..]
    else {
        panic!("{:?}", read.static_analysis_faults);
    };
    assert_eq!(message, "phpstan is not a JSON object");
    assert_eq!(file, "gone-baseline.neon");
    assert_eq!(static_analysis(&read, "Billing"), None);
    let document = serde_json::to_value(push_document(read, context())).unwrap();
    assert_eq!(
        document["snapshot"]["modules"][0]["static_analysis"],
        Value::Null
    );
    assert_valid(&document);
    // The schema refuses an object without a count: the member is null then.
    let mut document = document;
    document["snapshot"]["modules"][0]["static_analysis"] =
        json!({ "errors": null, "baseline": null });
    assert!(validate(&document).is_err());

    // A config or a baseline in its usual place that is a link is not followed.
    #[cfg(unix)]
    {
        let outside = tempfile::tempdir().unwrap();
        let link = |file: &str| {
            let target = outside.path().join(file);
            std::fs::copy(fixture.join(file), &target).unwrap();
            std::fs::remove_file(app.join(file)).unwrap();
            std::os::unix::fs::symlink(&target, app.join(file)).unwrap();
        };
        let through = || "it goes through a link".to_owned();
        write("mortise.json", "{}");
        link("phpstan.neon");
        assert_eq!(
            read_as_push(app, None, None).static_analysis_faults,
            [StaticAnalysisFault::Config {
                file: "phpstan.neon".into(),
                message: through(),
            }]
        );
        std::fs::remove_file(app.join("phpstan.neon")).unwrap();
        link("phpstan-baseline.neon");
        let read = read_as_push(app, None, None);
        assert_eq!(
            read.static_analysis_faults,
            [StaticAnalysisFault::Baseline {
                file: "phpstan-baseline.neon".into(),
                message: through(),
            }]
        );
        assert_eq!(static_analysis(&read, "Billing"), None);
    }
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn no_absolute_path_leaves_when_the_modules_live_outside_the_app() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/shop-api");
    let folder = tempfile::tempdir().unwrap();
    let (app, outside) = (folder.path().join("app"), folder.path().join("outside"));
    copy_dir(&fixture, &app);
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::rename(app.join("Modules"), outside.join("Modules")).unwrap();
    // A broken module and a stale status, so findings name files outside the app.
    std::fs::create_dir_all(outside.join("Modules/Broken")).unwrap();
    std::fs::write(outside.join("Modules/Broken/module.json"), "{").unwrap();
    std::fs::write(
        outside.join("modules_statuses.json"),
        r#"{"Billing": true, "Legacy": true}"#,
    )
    .unwrap();
    let absolute = |path: &Path| path.to_string_lossy().replace('\\', "/");
    let config = app.join("config/modules.php");
    let php = std::fs::read_to_string(&config)
        .unwrap()
        .replace(
            "base_path('Modules')",
            &format!("'{}'", absolute(&outside.join("Modules"))),
        )
        .replace(
            "base_path('modules_statuses.json')",
            &format!("'{}'", absolute(&outside.join("modules_statuses.json"))),
        );
    std::fs::write(&config, php).unwrap();

    let document = push_document(read_app(&app).unwrap(), context());
    let json = serde_json::to_string(&document).unwrap();
    // The temporary folder has a name of its own; no member may hold it.
    let name = folder.path().file_name().unwrap().to_string_lossy();
    assert!(!json.contains(name.as_ref()), "{json}");

    let snapshot = &document.snapshot;
    assert_eq!(snapshot.layout.modules_dir, Path::new("../outside/Modules"));
    let reference = &snapshot.links[0].refs[0];
    assert!(
        reference.file.starts_with("../outside/Modules/"),
        "{}",
        reference.file
    );
    let files: Vec<&str> = snapshot
        .findings
        .list
        .iter()
        .filter_map(|finding| match &finding.detail {
            Detail::InvalidManifest { file, .. } | Detail::StaleStatus { file, .. } => {
                Some(file.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        files,
        [
            "../outside/Modules/Broken/module.json",
            "../outside/modules_statuses.json"
        ]
    );
}

/// Runs git in `folder`, with `time` as the committer date in seconds and without the
/// settings of this computer. Gives what git prints.
fn git(folder: &Path, time: i64, args: &[&str]) -> String {
    let date = format!("{time} +0100");
    let output = std::process::Command::new("git")
        .current_dir(folder)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@mortise.invalid",
        ])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_AUTHOR_DATE", "1700000000 +0000")
        .env("GIT_COMMITTER_DATE", &date)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[test]
fn the_pairs_of_modules_that_change_in_the_same_commits_are_sent() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/shop-api");
    let folder = tempfile::tempdir().unwrap();
    let app = folder.path().join("shop-api");
    copy_dir(&fixture, &app);
    // Git prints a path with a quote or a line break in its own way. Here the modules
    // folder starts with a line break and each changed file has a quote in its name.
    // Windows allows no such name.
    let (modules, name) = if cfg!(windows) {
        ("Modules", "changed.txt")
    } else {
        ("\nModules", "changed \"again\".txt")
    };
    std::fs::rename(app.join("Modules"), app.join(modules)).unwrap();
    let config = app.join("config/modules.php");
    let php = std::fs::read_to_string(&config).unwrap();
    let named = format!("base_path('{modules}')");
    std::fs::write(&config, php.replace("base_path('Modules')", &named)).unwrap();

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let day = 86_400;
    // The first commit changes every module. It counts for each pair, also when a
    // setting of git hides the files of a first commit.
    git(&app, now - 25 * day, &["init", "-q"]);
    git(&app, now - 25 * day, &["config", "log.showRoot", "false"]);
    git(&app, now - 25 * day, &["add", "-A"]);
    git(&app, now - 25 * day, &["commit", "-q", "-m", "first"]);
    // Each commit changes one file in each of two modules.
    let mut time = now - 20 * day;
    let mut together = |first: &str, second: &str, commits: u32| {
        for _ in 0..commits {
            time += 60;
            for module in [first, second] {
                let file = app.join(modules).join(module).join(name);
                std::fs::write(file, time.to_string()).unwrap();
            }
            git(&app, time, &["add", "-A"]);
            git(&app, time, &["commit", "-q", "-m", "change"]);
        }
    };
    // No link joins Billing and Catalog. Notifications uses Billing, and Checkout and
    // Shipping use each other.
    together("Catalog", "Billing", 2);
    together("Notifications", "Billing", 2);
    together("Checkout", "Shipping", 3);
    together("Catalog", "Users", 1);

    let full = || PushContext {
        git: PushGit {
            shallow: false,
            ..context().git
        },
        ..context()
    };
    let read = read_app(&app).unwrap();
    let document = push_document(read.clone(), full());
    let value = serde_json::to_value(&document).unwrap();
    assert_valid(&value);
    // The most commits first, then by the names. Two commits are too few for a pair.
    assert_eq!(
        value["snapshot"]["co_changes"],
        json!([
            { "modules": ["Checkout", "Shipping"], "commits": 4, "linked": true },
            { "modules": ["Billing", "Catalog"], "commits": 3, "linked": false },
            { "modules": ["Billing", "Notifications"], "commits": 3, "linked": true }
        ])
    );
    // A shallow clone holds a part of the commits only.
    assert_eq!(
        push_document(read.clone(), context()).snapshot.co_changes,
        None
    );

    // Of more than 100 pairs, the 100 with the most commits stay.
    let mut many = read;
    let pair = |n: u32| CoChange {
        modules: [format!("Module{n:03}"), "Other".to_owned()],
        commits: 3 + n,
    };
    many.co_changes = Some((0..150).map(pair).collect());
    let many = push_document(many, full()).snapshot.co_changes.unwrap();
    let commits: Vec<u32> = many.iter().map(|pair| pair.commits).collect();
    assert_eq!(commits, (53..=152).rev().collect::<Vec<u32>>());

    // The schema bounds the member.
    let with = |co_changes: Value| {
        let mut value = value.clone();
        value["snapshot"]["co_changes"] = co_changes;
        validate(&value)
    };
    let pair = |modules: Value, commits: u32| json!({ "modules": modules, "commits": commits, "linked": false });
    assert_eq!(with(json!([])), Ok(()));
    for wrong in [
        json!([pair(json!(["Billing"]), 3)]),
        json!([pair(json!(["Billing", "Billing"]), 3)]),
        json!([pair(json!(["Billing", "Catalog", "Users"]), 3)]),
        json!([pair(json!(["Billing", "Catalog"]), 0)]),
        json!([{ "modules": ["Billing", "Catalog"], "commits": 3 }]),
        Value::Array(vec![pair(json!(["Billing", "Catalog"]), 3); 101]),
    ] {
        assert!(with(wrong.clone()).is_err(), "{wrong} is valid");
    }
}

#[test]
fn the_commit_time_is_the_committer_date_of_the_named_commit_in_the_checkout() {
    let folder = tempfile::tempdir().unwrap();
    let origin = folder.path().join("origin");
    std::fs::create_dir(&origin).unwrap();
    let commit = |time: i64| {
        std::fs::write(origin.join("file"), time.to_string()).unwrap();
        git(&origin, time, &["add", "file"]);
        git(&origin, time, &["commit", "-q", "-m", "change"]);
        git(&origin, time, &["rev-parse", "HEAD"])
    };
    let (january, february, march) = (1_800_000_000, 1_802_000_000, 1_804_000_000);
    git(&origin, january, &["init", "-q"]);
    // A clone with a filter may ask this repository for any commit by its SHA.
    git(
        &origin,
        january,
        &["config", "uploadpack.allowFilter", "true"],
    );
    git(
        &origin,
        january,
        &["config", "uploadpack.allowAnySHA1InWant", "true"],
    );
    let first = commit(january);
    let second = commit(february);

    // Not the author date, and the date of the commit that is named, not of `HEAD`.
    assert_eq!(commit_time(&origin, &first), Some(january));
    assert_eq!(commit_time(&origin, &second), Some(february));

    // A partial clone can download a commit it does not hold. The read does not.
    let filter = ["clone", "-q", "--no-local", "--filter=blob:none"];
    git(
        folder.path(),
        january,
        &[&filter[..], &["origin", "clone"]].concat(),
    );
    let third = commit(march);
    assert_eq!(commit_time(&folder.path().join("clone"), &third), None);

    // Another commit stands in for the second one: the date stays the second one's.
    git(&origin, january, &["replace", &second, &first]);
    assert_eq!(commit_time(&origin, &second), Some(february));

    // The SHA of a tag names no commit, though git can find the commit behind it.
    git(
        &origin,
        march,
        &["tag", "-a", "-m", "release", "v1", &second],
    );
    let tag = git(&origin, march, &["rev-parse", "v1"]);
    assert_eq!(commit_time(&origin, &tag), None);

    // A file with the name of the revision does not hide the commit.
    std::fs::write(origin.join(format!("{second}^{{commit}}")), "").unwrap();
    assert_eq!(commit_time(&origin, &second), Some(february));
}

#[test]
fn patch_coverage_counts_the_statements_on_the_lines_a_pull_request_changes() {
    // The app is in a folder of the repository, so the changed files are named from it.
    let folder = tempfile::tempdir().unwrap();
    let app = folder.path().join("origin/shop-api");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/shop-api"),
        &app,
    );
    let origin = app.parent().unwrap();
    let time = 1_800_000_000;
    let write = |file: &str, content: &str| {
        let path = app.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    };
    let commit = |message: &str| {
        git(origin, time, &["add", "-A"]);
        git(origin, time, &["commit", "-q", "-m", message]);
        git(origin, time, &["rev-parse", "HEAD"])
    };
    let totals = "Modules/Billing/app/Services/Totals.php";
    let class = |body: &str| {
        format!("<?php\n\nnamespace Modules\\Billing\\Services;\n\nclass Totals\n{{\n{body}}}\n")
    };
    git(origin, time, &["init", "-q", "-b", "main"]);
    git(origin, time, &["config", "uploadpack.allowFilter", "true"]);
    write(
        totals,
        &class(
            "    // The sum of the lines.\n    public function sum(array $lines): int\n    {\n        \
             $old = 0;\n        return array_sum($lines);\n    }\n",
        ),
    );
    // A file that `.gitattributes` keeps out of text diffs.
    write(".gitattributes", "Hidden.php -diff\n");
    let statement = "<?php\n\nreturn 1;\n";
    let link = "Modules/Billing/app/Link.php";
    #[cfg(unix)]
    std::os::unix::fs::symlink("Services/Totals.php", app.join(link)).unwrap();
    commit("base");

    // The pull request: a comment changes, a line goes, and a tested and an untested
    // method come. A file moves to another module, a file comes that no test loads, and
    // a file comes outside the modules.
    git(origin, time, &["checkout", "-q", "-b", "split-invoices"]);
    write(
        totals,
        &class(
            "    // The sum of all the lines.\n    public function sum(array $lines): int\n    {\n        \
             return array_sum($lines);\n    }\n\n    public function tested(int $a): int\n    {\n        \
             $b = $a + 1;\n        return $b;\n    }\n\n    public function untested(int $a): int\n    {\n        \
             return $a - 1;\n    }\n",
        ),
    );
    let product = "Modules/Catalog/app/Models/Product.php";
    let moved = "Modules/Inventory/app/Models/Product.php";
    write(moved, &std::fs::read_to_string(app.join(product)).unwrap());
    std::fs::remove_file(app.join(product)).unwrap();
    write("Modules/Catalog/app/Services/Fresh.php", statement);
    write("app/Outside.php", statement);
    let hidden = "Modules/Billing/app/Hidden.php";
    write(hidden, statement);
    // A link that becomes a file, and a name that git quotes. Neither can be made on
    // every system.
    let quoted = "Modules/Billing/app/Quo\"te.php";
    if cfg!(unix) {
        std::fs::remove_file(app.join(link)).unwrap();
        write(link, statement);
        write(quoted, statement);
    }
    let head = commit("head");
    // The base branch goes on: it removes a line that the pull request still has.
    git(origin, time, &["checkout", "-q", "main"]);
    let user = "Modules/Users/app/Models/User.php";
    let lines = std::fs::read_to_string(app.join(user)).unwrap();
    write(user, lines.split_once('\n').unwrap().1);
    let base = commit("base goes on");
    git(origin, time, &["checkout", "-q", "split-invoices"]);

    // A report made in a container. Line 10 of the class is a statement that did not
    // change: the line above it went. Lines 15, 16 and 21 are the two new methods.
    let report = |files: &[(&str, &str)]| {
        let files: String = files
            .iter()
            .map(|(file, lines)| {
                let lines: String = lines
                    .split_whitespace()
                    .filter_map(|line| line.split_once(':'))
                    .map(|(number, count)| {
                        format!(r#"<line num="{number}" type="stmt" count="{count}"/>"#)
                    })
                    .collect();
                let file = file.replace('"', "&quot;");
                format!(
                    r#"<file name="/var/www/html/{file}"><line num="8" type="method" count="1"/>{lines}<metrics statements="4" coveredstatements="3"/></file>"#
                )
            })
            .collect();
        write(
            "build/coverage/clover.xml",
            &format!("<coverage><project>{files}</project></coverage>"),
        );
    };
    let with_lines = [
        (totals, "10:5 15:1 16:1 21:0"),
        (moved, "5:2 6:0"),
        (user, "1:1 2:1"),
        ("app/Outside.php", "3:1"),
        (hidden, "3:1"),
        (link, "3:1"),
        (quoted, "3:0"),
    ];
    report(&with_lines);

    let envelope = |change: &dyn Fn(&mut PushGit)| {
        let mut git = context().git;
        git.shallow = false;
        git.base_commit = Some(base.clone());
        git.commit = head.clone();
        change(&mut git);
        git
    };
    let patch = |app: &AppSnapshot| -> Vec<(String, Option<(u64, u64)>)> {
        app.modules
            .iter()
            .filter(|module| module.patch_coverage != Some(Default::default()))
            .map(|module| {
                let patch = module.patch_coverage;
                (
                    module.name.clone(),
                    patch.map(|patch| (patch.covered, patch.statements)),
                )
            })
            .collect()
    };
    // As `mortise push` reads: with the statement lines of the report.
    let read_lines = |app: &Path| {
        let options = ReadOptions {
            statement_lines: true,
            ..ReadOptions::default()
        };
        read_app_cached(
            app,
            &Default::default(),
            &options,
            &mut ReadCache::default(),
        )
        .unwrap()
    };
    let mut read = read_lines(&app);
    assert_eq!(read_patch_coverage(&mut read, &envelope(&|_| {})), Ok(()));
    // Every other module has no changed statement, which is not "not computed". A moved
    // file counts as added.
    let billing = if cfg!(unix) { (4, 6) } else { (3, 4) };
    assert_eq!(
        patch(&read),
        [
            ("Billing".to_owned(), Some(billing)),
            ("Inventory".to_owned(), Some((1, 2))),
        ]
    );
    let document = serde_json::to_value(push_document(read, context())).unwrap();
    assert_valid(&document);
    let billing_counts = billing;
    let billing = &document["snapshot"]["modules"][0];
    assert_eq!(billing["name"], "Billing");
    assert_eq!(
        billing["patch_coverage"],
        json!({ "covered": billing_counts.0, "statements": billing_counts.1 })
    );
    // A read that does not keep the lines, as the window's, has none to count.
    let mut plain = read_app(&app).unwrap();
    assert_eq!(
        read_patch_coverage(&mut plain, &envelope(&|_| {})),
        Err(NoPatchCoverage::NoLines)
    );

    // Each reason for no figure leaves every module without one.
    let none = |app: &Path, change: &dyn Fn(&mut PushGit)| {
        let mut read = read_lines(app);
        let fault = read_patch_coverage(&mut read, &envelope(change)).unwrap_err();
        assert!(read.modules.iter().all(|m| m.patch_coverage.is_none()));
        fault
    };
    assert_eq!(
        none(&app, &|git| git.pull_request = None),
        NoPatchCoverage::NotAPullRequest
    );
    assert_eq!(
        none(&app, &|git| git.shallow = true),
        NoPatchCoverage::Shallow
    );
    let missing = "e07a3d5c19b84f2a6d0c7e1b9f3a5d8c2e4b6a10".to_owned();
    assert_eq!(
        none(&app, &|git| git.base_commit = Some(missing.clone())),
        NoPatchCoverage::NoDiff
    );
    // A clone without file contents lacks the files of the base. Git downloads none.
    let filter = ["clone", "-q", "--no-local", "--filter=blob:none"];
    let branch = ["--branch", "split-invoices", "origin", "clone"];
    git(folder.path(), time, &[&filter[..], &branch].concat());
    let clone = folder.path().join("clone/shop-api");
    std::fs::create_dir_all(clone.join("build/coverage")).unwrap();
    std::fs::copy(
        app.join("build/coverage/clover.xml"),
        clone.join("build/coverage/clover.xml"),
    )
    .unwrap();
    assert_eq!(none(&clone, &|_| {}), NoPatchCoverage::NoDiff);
    // A report with the counts of each file and no lines.
    report(&[(totals, "")]);
    assert_eq!(none(&app, &|_| {}), NoPatchCoverage::NoLines);
    std::fs::remove_file(app.join("build/coverage/clover.xml")).unwrap();
    assert_eq!(none(&app, &|_| {}), NoPatchCoverage::NoReport);
}

#[test]
fn the_rule_own_tables_only_needs_no_new_schema_version() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/tables");
    let document = push_document(read_app(&fixture).unwrap(), context());
    assert_eq!(document.schema_version, 1);
    let value = serde_json::to_value(&document).unwrap();
    assert_valid(&value);
    let snapshot = &value["snapshot"];
    assert_eq!(snapshot["rules"]["own_tables_only"], json!(true));
    assert_eq!(
        snapshot["findings"]["list"][0],
        json!({
            "severity": "Problem",
            "check": "OwnTablesOnly",
            "module": "Checkout",
            "detail": {
                "ReadsTables": { "of": "Billing", "files": 2, "tables": ["invoices", "payments"] }
            }
        })
    );

    // The schema refuses a table name that the core never reads as one.
    let with = |tables: Value| {
        let mut value = value.clone();
        value["snapshot"]["findings"]["list"][0]["detail"]["ReadsTables"]["tables"] = tables;
        validate(&value)
    };
    for wrong in [
        json!([]),
        json!([""]),
        json!(["orders\n"]),
        json!(["a".repeat(256)]),
        json!(["orders", "orders"]),
    ] {
        assert!(with(wrong.clone()).is_err(), "{wrong} is valid");
    }
}
