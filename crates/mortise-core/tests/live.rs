//! An app that is kept fresh while its files change.
#![cfg(feature = "watch")]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use mortise_core::{
    AppSnapshot, LiveApp, LiveState, ModuleMigrations, ModuleState, PackageData, RanMigration,
    ReadError, ReadOptions, StaticAnalysisRead,
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name)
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

struct Opened {
    live: LiveApp,
    changed: Receiver<()>,
    _dir: tempfile::TempDir,
    root: PathBuf,
}

fn open(codes: BTreeMap<String, String>) -> Opened {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("shop-api");
    copy_dir(&fixture("shop-api"), &root);
    let (tell, changed) = channel();
    let live = LiveApp::open(root.clone(), codes, ReadOptions::default(), move || {
        let _ = tell.send(());
    });
    Opened {
        live,
        changed,
        _dir: dir,
        root,
    }
}

impl Opened {
    /// Turns the watcher on and waits until it is in place.
    fn start_watching(&self) {
        self.live.watch(true);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !self.live.is_watching() {
            assert!(Instant::now() < deadline, "waited 10 s for the watcher");
            std::thread::sleep(Duration::from_millis(10));
        }
        // The operating system needs a moment before it reports changes.
        std::thread::sleep(Duration::from_millis(300));
    }

    /// Waits until the app is read and `wanted` holds for the snapshot.
    fn wait_for(
        &self,
        what: &str,
        wanted: impl Fn(&AppSnapshot) -> bool,
    ) -> std::sync::Arc<AppSnapshot> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let LiveState::Ready(app) = self.live.state()
                && wanted(&app)
            {
                return app;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "waited 10 s for: {what}");
            let _ = self.changed.recv_timeout(left);
        }
    }
}

#[test]
fn a_folder_that_is_not_an_app_fails_and_tells() {
    let dir = tempfile::tempdir().unwrap();
    let (tell, changed) = channel();
    let live = LiveApp::open(
        dir.path().to_owned(),
        BTreeMap::new(),
        ReadOptions::default(),
        move || {
            let _ = tell.send(());
        },
    );
    changed.recv_timeout(Duration::from_secs(10)).unwrap();
    let LiveState::Failed(error) = live.state() else {
        panic!("expected a failure");
    };
    assert!(matches!(*error, ReadError::NotLaravel { .. }));
}

#[test]
fn refresh_reads_again_without_a_watcher() {
    let opened = open(BTreeMap::new());
    opened.wait_for("the first read", |_| true);

    std::fs::remove_dir_all(opened.root.join("Modules/Users")).unwrap();
    opened.live.refresh();
    opened.wait_for("six modules", |app| app.modules.len() == 6);
}

#[test]
fn a_change_of_the_statuses_file_is_seen() {
    let opened = open(BTreeMap::new());
    opened.wait_for("the first read", |_| true);
    opened.start_watching();

    let statuses = opened.root.join("modules_statuses.json");
    let json = std::fs::read_to_string(&statuses).unwrap();
    std::fs::write(
        &statuses,
        json.replace("\"Checkout\": true", "\"Checkout\": false"),
    )
    .unwrap();

    let app = opened.wait_for("Checkout turned off", |app| app.modules_on() == 6);
    let checkout = app
        .modules
        .iter()
        .find(|module| module.name == "Checkout")
        .unwrap();
    assert_eq!(checkout.state, ModuleState::Off);

    // The config moves the statuses file to a folder that is not watched yet, and
    // one that holds logs and caches.
    let moved = opened.root.join("storage/runtime/statuses.json");
    std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
    let json = std::fs::read_to_string(&statuses).unwrap();
    std::fs::write(
        &moved,
        json.replace("\"Billing\": true", "\"Billing\": false"),
    )
    .unwrap();
    let config = opened.root.join("config/modules.php");
    let php = std::fs::read_to_string(&config).unwrap();
    std::fs::write(
        &config,
        php.replace(
            "base_path('modules_statuses.json')",
            "base_path('storage/runtime/statuses.json')",
        ),
    )
    .unwrap();
    opened.wait_for("the moved statuses file", |app| app.modules_on() == 5);
    // The watcher is put in place again after the read.
    std::thread::sleep(Duration::from_millis(500));

    std::fs::write(&moved, &json).unwrap();
    opened.wait_for("Billing turned on in the moved file", |app| {
        app.modules_on() == 6
    });

    // The config names another file in the same folder.
    let renamed = opened.root.join("storage/runtime/renamed.json");
    std::fs::write(
        &renamed,
        json.replace("\"Billing\": true", "\"Billing\": false"),
    )
    .unwrap();
    let php = std::fs::read_to_string(&config).unwrap();
    std::fs::write(
        &config,
        php.replace(
            "storage/runtime/statuses.json",
            "storage/runtime/renamed.json",
        ),
    )
    .unwrap();
    opened.wait_for("the renamed statuses file", |app| app.modules_on() == 5);
    std::thread::sleep(Duration::from_millis(500));
    std::fs::write(&renamed, &json).unwrap();
    opened.wait_for("Billing turned on in the renamed file", |app| {
        app.modules_on() == 6
    });

    // The config names a file in a folder that is not there yet: every module is off.
    let php = std::fs::read_to_string(&config).unwrap();
    std::fs::write(
        &config,
        php.replace(
            "storage/runtime/renamed.json",
            "storage/later/statuses.json",
        ),
    )
    .unwrap();
    opened.wait_for("no statuses file", |app| app.modules_on() == 0);
    std::thread::sleep(Duration::from_millis(500));
    let later = opened.root.join("storage/later/statuses.json");
    std::fs::create_dir_all(later.parent().unwrap()).unwrap();
    std::fs::write(&later, &json).unwrap();
    opened.wait_for("the statuses file in the new folder", |app| {
        app.modules_on() == 6
    });
    std::thread::sleep(Duration::from_millis(500));
    std::fs::write(
        &later,
        json.replace("\"Billing\": true", "\"Billing\": false"),
    )
    .unwrap();
    opened.wait_for("Billing turned off in the new folder", |app| {
        app.modules_on() == 5
    });
}

#[test]
fn a_new_file_and_a_new_module_are_seen() {
    let opened = open(BTreeMap::new());
    opened.wait_for("the first read", |_| true);
    opened.start_watching();

    let before = opened.wait_for("the first read", |_| true).modules[0].clone();
    let model = opened.root.join("Modules/Billing/app/Models/Receipt.php");
    std::fs::write(model, "<?php\n\nclass Receipt {}\n").unwrap();
    // The watcher can read the file before its lines are written, on Windows most of all.
    // A later event reads it again, so wait for both counts.
    opened.wait_for("one more file of three lines in Billing", |app| {
        app.modules[0].files == before.files + 1 && app.modules[0].lines == before.lines + 3
    });

    let loyalty = opened.root.join("Modules/Loyalty");
    std::fs::create_dir(&loyalty).unwrap();
    std::fs::write(loyalty.join("module.json"), r#"{"name": "Loyalty"}"#).unwrap();
    let app = opened.wait_for("the module Loyalty", |app| app.modules.len() == 8);
    // A module that is new and has no entry in the statuses file is off.
    let loyalty = app
        .modules
        .iter()
        .find(|module| module.name == "Loyalty")
        .unwrap();
    assert_eq!(loyalty.state, ModuleState::Off);
}

#[test]
fn a_code_is_kept_when_modules_come_and_go() {
    let codes = BTreeMap::from([("Checkout".to_owned(), "COT".to_owned())]);
    let opened = open(codes);
    let app = opened.wait_for("the first read", |_| true);
    let code = |app: &AppSnapshot, name: &str| {
        app.modules
            .iter()
            .find(|module| module.name == name)
            .map(|module| module.code.clone())
    };
    assert_eq!(code(&app, "Checkout").as_deref(), Some("COT"));
    assert_eq!(code(&app, "Catalog").as_deref(), Some("CTL"));

    // A module whose proposal would be CTL arrives before Catalog in the order of names.
    let cattle = opened.root.join("Modules/Cattle");
    std::fs::create_dir(&cattle).unwrap();
    std::fs::write(cattle.join("module.json"), r#"{"name": "Cattle"}"#).unwrap();
    opened.live.refresh();
    let app = opened.wait_for("the module Cattle", |app| app.modules.len() == 8);
    assert_eq!(code(&app, "Catalog").as_deref(), Some("CTL"));
    assert_ne!(code(&app, "Cattle").as_deref(), Some("CTL"));
}

#[test]
fn a_new_coverage_report_is_seen() {
    let opened = open(BTreeMap::new());
    let app = opened.wait_for("the first read", |_| true);
    assert_eq!(app.coverage().unwrap().percent(), Some(68));
    opened.start_watching();

    // The tests ran again and cover every statement of Users.
    let report = opened.root.join("build/coverage/clover.xml");
    let xml = std::fs::read_to_string(&report).unwrap();
    let xml = xml.replace(
        r#"statements="25" coveredstatements="22""#,
        r#"statements="25" coveredstatements="25""#,
    );
    std::fs::write(&report, xml).unwrap();

    // `fs::write` truncates first, so a read can see no coverage for a moment: keep waiting.
    let app = opened.wait_for("Users fully covered", |app| {
        app.modules.iter().any(|module| {
            module.name == "Users" && module.coverage.and_then(|c| c.percent()) == Some(100)
        })
    });
    assert_eq!(app.coverage().unwrap().percent(), Some(70));
}

#[test]
fn a_new_phpstan_report_is_seen_wherever_it_is_in_the_app() {
    let opened = open(BTreeMap::new());
    // The report is in a folder that is not there yet: a file is in its place.
    std::fs::create_dir_all(opened.root.join("storage")).unwrap();
    let folder = opened.root.join("storage/analysis");
    std::fs::write(&folder, "").unwrap();
    std::fs::write(
        opened.root.join("mortise.json"),
        r#"{"phpstan":{"report":"storage/analysis/phpstan.json"}}"#,
    )
    .unwrap();
    opened.live.set_options(ReadOptions {
        static_analysis: StaticAnalysisRead::All { report: None },
        ..ReadOptions::default()
    });
    let app = opened.wait_for("the report named", |app| {
        app.static_analysis_report
            .as_ref()
            .is_some_and(|report| report.ends_with("storage/analysis/phpstan.json"))
    });
    assert!(app.modules.iter().all(|module| {
        module
            .static_analysis
            .is_none_or(|figures| figures.errors.is_none())
    }));
    opened.start_watching();

    let report = |errors: usize| {
        let messages = vec![r#"{"message":"x","line":1}"#; errors].join(",");
        std::fs::write(
            folder.join("phpstan.json"),
            format!(
                r#"{{"files":{{"Modules/Users/app/A.php":{{"errors":{errors},"messages":[{messages}]}}}}}}"#
            ),
        )
        .unwrap();
    };
    // `fs::write` truncates first, so a read can see a broken report for a moment: keep waiting.
    let errors_of_users = |errors| {
        move |app: &AppSnapshot| {
            app.modules.iter().any(|module| {
                module.name == "Users"
                    && module.static_analysis.and_then(|figures| figures.errors) == Some(errors)
            })
        }
    };
    std::fs::remove_file(&folder).unwrap();
    std::fs::create_dir(&folder).unwrap();
    report(2);
    opened.wait_for("the errors of Users", errors_of_users(2));

    // The folder goes and comes back with a new report, and the report changes again.
    std::fs::remove_dir_all(&folder).unwrap();
    std::fs::create_dir(&folder).unwrap();
    report(3);
    opened.wait_for("the errors in the new folder", errors_of_users(3));
    report(1);
    opened.wait_for("a later change in the new folder", errors_of_users(1));
}

#[test]
fn other_options_are_read_with_at_once() {
    let opened = open(BTreeMap::new());
    let app = opened.wait_for("the first read", |_| true);
    assert_eq!(app.findings.warnings(), 1);

    // A lower limit: Notifications, at 39%, is no longer under it.
    opened.live.set_options(ReadOptions {
        coverage_limit: 30,
        coverage_report: None,
        ..ReadOptions::default()
    });
    let app = opened.wait_for("the lower limit", |app| app.coverage_limit == 30);
    assert_eq!(app.findings.warnings(), 0);

    // A report the user names is read instead of the one Mortise finds.
    std::fs::write(
        opened.root.join("other.xml"),
        r#"<coverage><project><file name="/x/Modules/Users/app/A.php"><metrics statements="10" coveredstatements="1"/></file></project></coverage>"#,
    )
    .unwrap();
    opened.live.set_options(ReadOptions {
        coverage_limit: 30,
        coverage_report: Some("other.xml".into()),
        ..ReadOptions::default()
    });
    let app = opened.wait_for("the named report", |app| {
        app.coverage_report
            .as_ref()
            .is_some_and(|report| report.path.ends_with("other.xml"))
    });
    assert_eq!(app.coverage().unwrap().percent(), Some(10));
    assert_eq!(app.findings.warnings(), 1);
    // `mortise check` still reads the report it finds, at the default limit, and a
    // new one there is seen too.
    let found = opened.root.join("build/coverage/clover.xml");
    assert_eq!(app.check_coverage_report.as_deref(), Some(found.as_path()));
    assert_eq!(app.check_findings.warnings(), 1);
    opened.start_watching();
    std::fs::write(
        &found,
        r#"<coverage><project><file name="/x/Modules/Users/app/A.php"><metrics statements="10" coveredstatements="10"/></file></project></coverage>"#,
    )
    .unwrap();
    opened.wait_for("the new report of mortise check", |app| {
        app.check_findings.warnings() == 0
    });

    // A migration state is kept in the snapshot, with the tables its ran migrations create.
    let billing = ModuleMigrations {
        ran: vec![RanMigration {
            name: "2026_01_10_000000_create_invoices_table".into(),
            batch: 1,
        }],
        ..ModuleMigrations::default()
    };
    opened.live.set_options(ReadOptions {
        package: PackageData {
            migrations: BTreeMap::from([("Billing".to_string(), billing)]),
            ..PackageData::default()
        },
        ..ReadOptions::default()
    });
    let app = opened.wait_for("the migration state", |app| {
        !app.package_data.migrations.is_empty()
    });
    assert_eq!(app.package_data.migrations["Billing"].tables, ["invoices"]);
}

#[test]
fn a_read_says_how_far_it_is() {
    let opened = open(BTreeMap::new());
    let app = opened.wait_for("the first read", |_| true);
    // When the read is over every PHP file of the modules is read.
    let (read, total) = opened.live.progress();
    assert_eq!(read, total);
    let php: u64 = app.modules.iter().map(|module| module.files).sum();
    assert!(total > 0 && total as u64 <= php, "{total} of {php}");

    // A second read counts again from the start, also for files it does not read again.
    opened.live.refresh();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(opened.live.progress(), (total, total));
}
