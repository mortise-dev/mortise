//! Reading fixture apps into snapshots.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use mortise_core::{AcceptedSurface, Manifest, ModuleState, ReadError, read_app};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name)
}

/// A copy of a fixture that a test may change.
fn copy_of(name: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    copy_dir(&fixture(name), dir.path());
    dir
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

/// Every file under a folder with its content, to prove a read changes nothing.
fn contents(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut pending = vec![dir.to_owned()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.insert(path.clone(), std::fs::read(path).unwrap());
            }
        }
    }
    files
}

#[test]
fn reads_shop_api() {
    let app = read_app(&fixture("shop-api")).unwrap();

    assert_eq!(app.name, "shop-api");
    assert!(app.root.is_absolute());
    assert_eq!(app.laravel.as_ref().unwrap().short(), "13.2");
    assert_eq!(app.package.full(), "13.3.0");
    assert_eq!(app.actuator.as_ref().unwrap().full(), "1.0.0");

    assert!(app.layout.has_config);
    assert!(app.layout.assumed.is_empty(), "{:?}", app.layout.assumed);
    assert_eq!(app.layout.namespace, "Modules");
    assert_eq!(app.layout.app_folder, "app/");
    assert_eq!(app.modules_dir_shown(), "Modules");

    let seen: Vec<_> = app
        .modules
        .iter()
        .map(|module| {
            let coverage = module.coverage.and_then(|coverage| coverage.percent());
            (
                module.name.as_str(),
                module.code.as_str(),
                module.files,
                module.lines,
                module.tests,
                coverage,
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("Billing", "BLN", 19, 203, 5, Some(81)),
            ("Catalog", "CTL", 10, 90, 4, Some(77)),
            ("Checkout", "CHK", 20, 212, 2, Some(54)),
            ("Inventory", "INV", 9, 75, 2, Some(72)),
            ("Notifications", "NTF", 9, 68, 0, Some(39)),
            ("Shipping", "SHP", 14, 128, 2, Some(66)),
            ("Users", "USR", 10, 85, 3, Some(88)),
        ]
    );
    assert!(
        app.modules
            .iter()
            .all(|module| module.state == ModuleState::On)
    );
    assert_eq!(app.modules_on(), 7);
    // Only Billing declares console commands: one by its signature, one by an attribute.
    let commands: Vec<(&str, &[String])> = app
        .modules
        .iter()
        .filter(|module| !module.commands.is_empty())
        .map(|module| (module.name.as_str(), module.commands.as_slice()))
        .collect();
    assert_eq!(
        commands,
        [(
            "Billing",
            &[
                "billing:retry-failed-payments".to_owned(),
                "billing:send-invoices".to_owned()
            ][..]
        )]
    );
    assert_eq!(app.files(), 91);
    assert_eq!(app.lines(), 861);
    assert_eq!(app.tests(), 18);
    // 160 of 234 statements. The file outside the modules folder does not count.
    assert_eq!(app.coverage().unwrap().percent(), Some(68));
    assert_eq!(
        app.path_shown(&app.coverage_report.as_ref().unwrap().path),
        "build/coverage/clover.xml"
    );
    assert!(app.coverage_report.as_ref().unwrap().written.is_some());

    let kinds = |name: &str| -> Vec<(String, u32)> {
        let module = app
            .modules
            .iter()
            .find(|module| module.name == name)
            .unwrap();
        module
            .kinds
            .iter()
            .map(|kind| (kind.kind.clone(), kind.files))
            .collect()
    };
    let checkout = kinds("Checkout");
    assert_eq!(checkout[0], ("Listeners".to_owned(), 4));
    assert_eq!(checkout[1], ("Services".to_owned(), 3));
    assert_eq!(checkout.iter().map(|(_, files)| files).sum::<u32>(), 20);
    assert!(kinds("Billing").contains(&("Commands".to_owned(), 2)));
    assert!(kinds("Billing").contains(&("Migrations".to_owned(), 1)));

    assert!(
        app.modules
            .iter()
            .all(|module| module.manifest == Manifest::Valid)
    );
    assert_eq!(app.path_shown(&app.modules[2].dir), "Modules/Checkout");

    // Users has an accepted public surface; the other modules have none.
    let surfaces: Vec<(&str, Option<&AcceptedSurface>)> = app
        .modules
        .iter()
        .filter(|module| module.surface.is_some() || module.name == "Billing")
        .map(|module| (module.name.as_str(), module.surface.as_ref()))
        .collect();
    let users = AcceptedSurface {
        classes: vec![r"Modules\Users\Contracts\UserLookup".to_owned()],
        ..AcceptedSurface::default()
    };
    assert_eq!(surfaces, [("Billing", None), ("Users", Some(&users))]);
}

#[test]
fn reading_changes_no_file() {
    let app = copy_of("shop-api");
    let before = contents(app.path());
    read_app(app.path()).unwrap();
    assert_eq!(before, contents(app.path()));
}

#[test]
fn only_the_json_value_true_turns_a_module_on() {
    let app = copy_of("shop-api");
    std::fs::write(
        app.path().join("modules_statuses.json"),
        r#"{"Billing": true, "Catalog": false, "Checkout": 1, "Inventory": "true", "Notifications": null, "shipping": true}"#,
    )
    .unwrap();

    let state: BTreeMap<_, _> = read_app(app.path())
        .unwrap()
        .modules
        .into_iter()
        .map(|module| (module.name, module.state))
        .collect();

    assert_eq!(state["Billing"], ModuleState::On);
    for off in ["Catalog", "Checkout", "Inventory", "Notifications"] {
        assert_eq!(state[off], ModuleState::Off, "{off}");
    }
    // The key is the exact name: "shipping" is not "Shipping".
    assert_eq!(state["Shipping"], ModuleState::Off);
    // No entry at all.
    assert_eq!(state["Users"], ModuleState::Off);
}

#[test]
fn another_activator_makes_the_state_unknown() {
    let app = copy_of("shop-api");
    std::fs::write(
        app.path().join("config/modules.php"),
        "<?php return ['activator' => 'database'];",
    )
    .unwrap();
    let app = read_app(app.path()).unwrap();
    assert!(
        app.modules
            .iter()
            .all(|module| module.state == ModuleState::Unknown)
    );
    assert_eq!(app.modules_on(), 0);
}

#[test]
fn the_name_comes_from_module_json_not_from_the_folder() {
    let app = copy_of("shop-api");
    let modules = app.path().join("Modules");
    std::fs::rename(modules.join("Billing"), modules.join("billing-v2")).unwrap();

    let app = read_app(app.path()).unwrap();
    let billing = app
        .modules
        .iter()
        .find(|module| module.name == "Billing")
        .unwrap();
    assert_eq!(billing.state, ModuleState::On);
    assert_eq!(app.path_shown(&billing.dir), "Modules/billing-v2");
}

#[test]
fn folders_without_module_json_and_files_are_not_modules() {
    let app = copy_of("shop-api");
    let modules = app.path().join("Modules");
    std::fs::create_dir(modules.join("Drafts")).unwrap();
    std::fs::write(modules.join("README.md"), "notes").unwrap();
    std::fs::create_dir_all(modules.join("Nested/Deep")).unwrap();
    std::fs::write(
        modules.join("Nested/Deep/module.json"),
        r#"{"name": "Deep"}"#,
    )
    .unwrap();

    assert_eq!(read_app(app.path()).unwrap().modules.len(), 7);
}

#[test]
fn a_module_that_is_not_in_the_report_has_no_coverage() {
    let app = copy_of("shop-api");
    let report = app.path().join("build/coverage/clover.xml");
    let xml = std::fs::read_to_string(&report).unwrap();
    std::fs::write(&report, xml.replace("Modules/Users/", "Modules/Members/")).unwrap();

    let app = read_app(app.path()).unwrap();
    let users = app
        .modules
        .iter()
        .find(|module| module.name == "Users")
        .unwrap();
    assert_eq!(users.coverage, None);
    // 138 of 209 statements without the 22 of 25 of Users.
    assert_eq!(app.coverage().unwrap().percent(), Some(66));
}

#[test]
fn the_coverage_of_mortise_json_wins_over_the_window_and_a_given_value_over_both() {
    use mortise_core::{CoverageSettings, ReadCache, ReadOptions, read_app_cached};

    let app = copy_of("shop-api");
    std::fs::rename(
        app.path().join("build/coverage/clover.xml"),
        app.path().join("cov.xml"),
    )
    .unwrap();
    std::fs::write(
        app.path().join("mortise.json"),
        r#"{"coverage": {"limit": 70, "report": "cov.xml"}}"#,
    )
    .unwrap();
    let read = |options: &ReadOptions| {
        read_app_cached(
            app.path(),
            &BTreeMap::new(),
            options,
            &mut ReadCache::default(),
        )
        .unwrap()
    };
    let window = ReadOptions {
        coverage_limit: 10,
        coverage_report: Some("elsewhere.xml".into()),
        ..ReadOptions::default()
    };

    let snapshot = read(&window);
    assert_eq!(snapshot.coverage_limit, 70);
    assert_eq!(
        snapshot.path_shown(&snapshot.coverage_report.as_ref().unwrap().path),
        "cov.xml"
    );

    let snapshot = read(&ReadOptions {
        coverage_given: CoverageSettings {
            limit: Some(30),
            report: None,
        },
        ..window
    });
    assert_eq!(snapshot.coverage_limit, 30);
    assert!(snapshot.coverage_report.is_some());

    // A report given for the read that is no clover report is an error, not a fallback.
    std::fs::write(app.path().join("broken.xml"), "<phpunit/>").unwrap();
    let given = ReadOptions {
        coverage_given: CoverageSettings {
            limit: None,
            report: Some("broken.xml".into()),
        },
        ..ReadOptions::default()
    };
    let error = read_app_cached(
        app.path(),
        &BTreeMap::new(),
        &given,
        &mut ReadCache::default(),
    )
    .unwrap_err();
    assert!(matches!(error, ReadError::CoverageReport { .. }), "{error}");

    // Without coverage in `mortise.json`, the window's settings count for the window
    // only. `mortise check` does not find cov.xml, so it checks no coverage.
    std::fs::write(app.path().join("mortise.json"), "{}").unwrap();
    let window = ReadOptions {
        coverage_limit: 99,
        coverage_report: Some("cov.xml".into()),
        ..ReadOptions::default()
    };
    let snapshot = read(&window);
    assert!(snapshot.findings.warnings() > 0);
    assert_eq!(
        snapshot.check_findings,
        read(&ReadOptions::default()).findings
    );
    assert_eq!(snapshot.check_findings.warnings(), 0);
    assert_eq!(snapshot.check_coverage_report, None);

    // When the window names the report `mortise check` finds, it is read once.
    std::fs::create_dir_all(app.path().join("build/coverage")).unwrap();
    std::fs::rename(
        app.path().join("cov.xml"),
        app.path().join("build/coverage/clover.xml"),
    )
    .unwrap();
    let snapshot = read(&ReadOptions {
        coverage_report: Some("build/coverage/clover.xml".into()),
        ..window
    });
    assert_eq!(snapshot.check_coverage_report, None);
    assert_eq!(
        snapshot.check_findings,
        read(&ReadOptions::default()).findings
    );

    // `phpunit.xml` names the report, when it is inside the app folder.
    let phpunit = |output: &str| {
        let xml = format!(
            r#"<phpunit><coverage><report><clover outputFile="{output}"/></report></coverage></phpunit>"#
        );
        std::fs::write(app.path().join("phpunit.xml"), xml).unwrap();
    };
    let found = |snapshot: &mortise_core::AppSnapshot| {
        let report = snapshot.coverage_report.as_ref()?;
        Some(snapshot.path_shown(&report.path))
    };
    std::fs::create_dir(app.path().join("reports")).unwrap();
    std::fs::rename(
        app.path().join("build/coverage/clover.xml"),
        app.path().join("reports/clover.xml"),
    )
    .unwrap();
    phpunit("reports/clover.xml");
    let default = ReadOptions::default();
    assert_eq!(
        found(&read(&default)).as_deref(),
        Some("reports/clover.xml")
    );

    // A path that a file of the app gives and that is not inside the app folder is not
    // opened: the report there is a clover report, and no read takes it.
    let outside = tempfile::tempdir().unwrap();
    let report = outside.path().join("clover.xml");
    std::fs::rename(app.path().join("reports/clover.xml"), &report).unwrap();
    phpunit(&report.to_string_lossy());
    assert_eq!(found(&read(&default)), None);
    std::fs::remove_file(app.path().join("phpunit.xml")).unwrap();

    let in_file = serde_json::json!({"coverage": {"limit": 70, "report": report}});
    std::fs::write(app.path().join("mortise.json"), in_file.to_string()).unwrap();
    let snapshot = read(&default);
    assert_eq!(found(&snapshot), None);
    assert_eq!(
        snapshot.coverage_ignored.as_deref(),
        Some("the coverage report cannot be used: it is not a relative path inside the app folder")
    );
    // The window names any file: the user chose it.
    let snapshot = read(&ReadOptions {
        coverage_report: Some(report.clone()),
        ..ReadOptions::default()
    });
    assert!(snapshot.coverage_report.is_some());

    // A link in the app is not followed, in a usual place or named.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&report, app.path().join("clover.xml")).unwrap();
        std::fs::write(app.path().join("mortise.json"), "{}").unwrap();
        assert_eq!(found(&read(&default)), None);
        std::fs::write(
            app.path().join("mortise.json"),
            r#"{"coverage": {"report": "clover.xml"}}"#,
        )
        .unwrap();
        assert_eq!(
            read(&default).coverage_ignored.as_deref(),
            Some("the coverage report cannot be used: it goes through a link")
        );
        // `link/..` is the parent of the target, where the report is.
        std::fs::create_dir(outside.path().join("deep")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("deep"), app.path().join("link")).unwrap();
        std::fs::write(
            app.path().join("mortise.json"),
            r#"{"coverage": {"report": "link/../clover.xml"}}"#,
        )
        .unwrap();
        std::fs::remove_file(app.path().join("clover.xml")).unwrap();
        let snapshot = read(&default);
        assert_eq!(found(&snapshot), None);
        assert_eq!(
            snapshot.coverage_ignored.as_deref(),
            Some("the coverage report cannot be used: it goes through a link")
        );
    }
}

#[test]
fn a_folder_that_is_not_a_repository_has_no_git_data() {
    let app = copy_of("shop-api");
    let app = read_app(app.path()).unwrap();
    assert_eq!(app.git, mortise_core::Git::NotARepository);
    assert!(app.modules.iter().all(|module| module.churn.is_none()));
    assert!(
        app.modules
            .iter()
            .all(|module| module.uncommitted.is_none())
    );
}

#[test]
fn the_modules_folder_of_the_config_is_used() {
    let app = copy_of("shop-api");
    std::fs::rename(app.path().join("Modules"), app.path().join("Domains")).unwrap();
    std::fs::write(
        app.path().join("config/modules.php"),
        "<?php return ['paths' => ['modules' => base_path('Domains')]];",
    )
    .unwrap();

    let app = read_app(app.path()).unwrap();
    assert_eq!(app.modules.len(), 7);
    assert_eq!(app.modules_dir_shown(), "Domains");
}

/// A file or folder of the app with a fixed name is not opened through a link: its target
/// can be anywhere, on Windows a server too.
#[cfg(unix)]
#[test]
fn a_file_or_a_folder_of_the_app_is_not_opened_through_a_link() {
    use mortise_core::{AddedKeys, Rules, RulesError, RulesSource, read_app_env};
    use std::os::unix::fs::symlink;
    let app = copy_of("shop-api");
    let root = app.path();
    let outside = tempfile::tempdir().unwrap();
    let elsewhere = |name: &str, content: &str| {
        let path = outside.path().join(name);
        std::fs::write(&path, content).unwrap();
        path
    };

    // A module folder that is a link is not a module.
    std::fs::rename(root.join("Modules/Users"), outside.path().join("Users")).unwrap();
    symlink(outside.path().join("Users"), root.join("Modules/Users")).unwrap();
    symlink(elsewhere(".env", "APP_ENV=local\n"), root.join(".env")).unwrap();
    symlink(
        elsewhere("mortise.json", r#"{"rules": {"fail_ci": true}}"#),
        root.join("mortise.json"),
    )
    .unwrap();
    let snapshot = read_app(root).unwrap();
    assert_eq!(snapshot.modules.len(), 6);
    assert_eq!(snapshot.rules_source, RulesSource::Defaults);
    // A `.env` that is not read counts as production, so a command asks first.
    assert_eq!(read_app_env(root).as_deref(), Some("production"));
    // The save does not write over a link.
    assert!(matches!(
        Rules::default().save(root, &Rules::default(), &mut AddedKeys::default()),
        Err(RulesError::Io { .. })
    ));

    // A modules folder reached through a link has no modules.
    std::fs::rename(root.join("Modules"), outside.path().join("Modules")).unwrap();
    symlink(outside.path().join("Modules"), root.join("Modules")).unwrap();
    assert!(read_app(root).unwrap().modules.is_empty());

    // The app folder as the reads reach it: `link/..` is the parent of the target.
    let reached = outside.path().join("app");
    std::fs::rename(root, &reached).unwrap();
    let base = tempfile::tempdir().unwrap();
    symlink(outside.path().join("Users"), base.path().join("link")).unwrap();
    let snapshot = read_app(&base.path().join("link/../app")).unwrap();
    assert_eq!(snapshot.root, std::fs::canonicalize(&reached).unwrap());

    // An app opened through a link finds a modules folder beside it where the system does.
    let config = reached.join("config/modules.php");
    let php = std::fs::read_to_string(&config).unwrap();
    let php = php.replace("base_path('Modules')", "base_path('../Modules')");
    std::fs::write(&config, php).unwrap();
    symlink(&reached, base.path().join("shop")).unwrap();
    let snapshot = read_app(&base.path().join("shop")).unwrap();
    assert_eq!(snapshot.modules.len(), 6);
    // The layout names the folder that the modules were read from.
    assert!(
        snapshot.modules[0]
            .dir
            .starts_with(&snapshot.layout.modules_dir)
    );

    // Outside the app folder, a link below the folder it shares with the app is not
    // followed either.
    symlink(outside.path(), outside.path().join("again")).unwrap();
    let php = std::fs::read_to_string(&config)
        .unwrap()
        .replace("base_path('../Modules')", "base_path('../again/Modules')");
    std::fs::write(&config, php).unwrap();
    assert!(read_app(&reached).unwrap().modules.is_empty());

    std::fs::remove_file(reached.join("composer.lock")).unwrap();
    symlink(
        elsewhere("composer.lock", "{}"),
        reached.join("composer.lock"),
    )
    .unwrap();
    assert!(matches!(read_app(&reached), Err(ReadError::Io { .. })));
}

#[test]
fn an_app_without_a_modules_folder_has_no_modules() {
    let app = copy_of("shop-api");
    std::fs::remove_dir_all(app.path().join("Modules")).unwrap();
    assert!(read_app(app.path()).unwrap().modules.is_empty());
}

#[test]
fn a_folder_that_is_not_a_laravel_app() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("composer.json"),
        r#"{"require": {"php": "^8.3"}}"#,
    )
    .unwrap();
    assert!(matches!(
        read_app(dir.path()),
        Err(ReadError::NotLaravel { .. })
    ));
}

#[test]
fn a_laravel_app_without_artisan_is_known_by_its_composer_json() {
    let app = copy_of("shop-api");
    std::fs::remove_file(app.path().join("artisan")).unwrap();
    assert_eq!(read_app(app.path()).unwrap().modules.len(), 7);
}

#[test]
fn an_app_without_a_lock_file() {
    let app = copy_of("shop-api");
    std::fs::remove_file(app.path().join("composer.lock")).unwrap();
    assert!(matches!(
        read_app(app.path()),
        Err(ReadError::NoLock { .. })
    ));
}

#[test]
fn an_app_with_a_broken_lock_file() {
    let app = copy_of("shop-api");
    std::fs::write(app.path().join("composer.lock"), "{").unwrap();
    assert!(matches!(
        read_app(app.path()),
        Err(ReadError::InvalidLock { .. })
    ));
}

#[test]
fn an_app_without_the_package() {
    let app = copy_of("shop-api");
    std::fs::write(
        app.path().join("composer.lock"),
        r#"{"packages": [{"name": "laravel/framework", "version": "v13.2.0"}]}"#,
    )
    .unwrap();
    assert!(matches!(
        read_app(app.path()),
        Err(ReadError::NoPackage { .. })
    ));
}

/// Reads the owner's two real apps. Only reads. Run with:
/// `MORTISE_REAL_APPS=/path/to/apps cargo test -p mortise-core -- --ignored real_apps`
#[test]
#[ignore = "needs MORTISE_REAL_APPS, the folder that holds laravel-12 and laravel-13"]
fn real_apps_read_without_failing() {
    let apps = PathBuf::from(std::env::var("MORTISE_REAL_APPS").expect("MORTISE_REAL_APPS"));
    for (folder, laravel, module) in [("laravel-13", "13.", "Blog"), ("laravel-12", "12.", "Shop")]
    {
        let app = read_app(&apps.join(folder)).unwrap();
        assert!(
            app.laravel.as_ref().unwrap().short().starts_with(laravel),
            "{folder}"
        );
        assert!(
            app.layout.assumed.is_empty(),
            "{folder}: {:?}",
            app.layout.assumed
        );
        let names: Vec<_> = app
            .modules
            .iter()
            .map(|module| module.name.as_str())
            .collect();
        assert_eq!(names, [module], "{folder}");
        assert_eq!(app.modules[0].state, ModuleState::On, "{folder}");
        assert!(app.modules[0].files > 0, "{folder}");
        println!(
            "{folder}: {} {} files, package {}",
            module, app.modules[0].files, app.package.raw
        );
    }
}

/// Prints what Mortise reads from the shop-api fixture. Run with `-- --ignored print`.
#[test]
#[ignore = "prints the snapshot for a person to read"]
fn print_shop_api() {
    let app = read_app(&fixture("shop-api")).unwrap();
    println!(
        "lines {} tests {} coverage {:?} git {:?}",
        app.lines(),
        app.tests(),
        app.coverage().and_then(|c| c.percent()),
        app.git
    );
    for module in &app.modules {
        println!(
            "{:14} {} files {:3} lines {:4} tests {:2} cov {:?} kinds {:?}",
            module.name,
            module.code,
            module.files,
            module.lines,
            module.tests,
            module.coverage.and_then(|c| c.percent()),
            module
                .kinds
                .iter()
                .map(|k| format!("{} {}", k.kind, k.files))
                .collect::<Vec<_>>()
        );
    }
}

/// Prints the links of the shop-api fixture. Run with `-- --ignored print_links`.
#[test]
#[ignore = "prints the links for a person to read"]
fn print_links_of_shop_api() {
    let app = read_app(&fixture("shop-api")).unwrap();
    for link in &app.links {
        println!(
            "{} uses {}: {} refs, {} files, {} internal, circular {}",
            link.from,
            link.to,
            link.refs.len(),
            link.files(),
            link.internal_files(),
            link.circular
        );
    }
    println!("cycles {:?}", app.cycles);
}

#[test]
fn finds_which_module_uses_which() {
    let app = read_app(&fixture("shop-api")).unwrap();
    // A test of Billing uses Order of Checkout. Test files make no links, so
    // Billing uses no module.
    let links: Vec<_> = app
        .links
        .iter()
        .map(|link| {
            (
                link.from.as_str(),
                link.to.as_str(),
                link.files(),
                link.internal_files(),
                link.circular,
            )
        })
        .collect();
    assert_eq!(
        links,
        [
            ("Checkout", "Billing", 6, 3, false),
            ("Checkout", "Catalog", 1, 0, false),
            ("Checkout", "Shipping", 2, 0, true),
            ("Checkout", "Users", 1, 0, false),
            ("Inventory", "Catalog", 1, 0, false),
            ("Notifications", "Billing", 1, 0, false),
            ("Notifications", "Checkout", 1, 0, false),
            ("Shipping", "Checkout", 4, 0, true),
        ]
    );

    // The files of a link: those that read internals first, each with its line.
    let billing = app.link("Checkout", "Billing").unwrap();
    let refs: Vec<_> = billing
        .refs
        .iter()
        .map(|reference| {
            (
                reference.file.as_str(),
                reference.line,
                reference.class.as_str(),
                reference.internal,
            )
        })
        .collect();
    assert_eq!(
        refs,
        [
            (
                "Modules/Checkout/app/Http/Controllers/OrderController.php",
                5,
                r"Modules\Billing\Models\Invoice",
                true
            ),
            (
                "Modules/Checkout/app/Listeners/CreateInvoiceOnPaid.php",
                5,
                r"Modules\Billing\Models\Invoice",
                true
            ),
            (
                "Modules/Checkout/app/Services/InvoiceSync.php",
                5,
                r"Modules\Billing\Models\Invoice",
                true
            ),
            (
                "Modules/Checkout/app/Listeners/MarkOrderPaid.php",
                5,
                r"Modules\Billing\Events\InvoicePaid",
                false
            ),
            (
                "Modules/Checkout/app/Listeners/SendReceipt.php",
                5,
                r"Modules\Billing\Events\InvoicePaid",
                false
            ),
            (
                "Modules/Checkout/app/Services/PaymentService.php",
                5,
                r"Modules\Billing\Contracts\PaymentGateway",
                false
            ),
        ]
    );

    // Checkout and Shipping use each other. Counted on Checkout, the side with fewer files.
    assert_eq!(app.cycles.len(), 1);
    assert_eq!(app.cycles[0].modules, ["Checkout", "Shipping"]);
    assert_eq!(app.cycles[0].carrier, "Checkout");
    assert_eq!(
        app.cycles[0].files,
        [("Checkout".to_owned(), 2), ("Shipping".to_owned(), 4)]
    );

    let problems: Vec<_> = app
        .problem_links()
        .map(|link| (link.from.as_str(), link.to.as_str()))
        .collect();
    assert_eq!(
        problems,
        [
            ("Checkout", "Billing"),
            ("Checkout", "Shipping"),
            ("Shipping", "Checkout")
        ]
    );
    assert_eq!(app.uses("Checkout").count(), 4);
    assert_eq!(app.used_by("Checkout").count(), 2);
    assert_eq!(app.rules_source, mortise_core::RulesSource::Defaults);
    assert_eq!(app.module("Billing").unwrap().namespace, r"Modules\Billing");
}

#[test]
fn an_accepted_surface_decides_what_other_modules_may_read() {
    let app = copy_of("shop-api");
    let manifest = app.path().join("Modules/Billing/module.json");
    let original = std::fs::read_to_string(&manifest).unwrap();
    let with_surface = |surface: &str| {
        let json = original.replacen('{', &format!("{{\n    \"surface\": {surface},"), 1);
        std::fs::write(&manifest, json).unwrap();
        read_app(app.path()).unwrap()
    };

    // Only the model Checkout reads is in the surface: the reads of the contract and
    // the event, which the folder list allowed, are not allowed now.
    let read = with_surface(r#"{"classes": ["Modules\\Billing\\Models\\Invoice"]}"#);
    let classes: BTreeSet<&str> = read
        .link("Checkout", "Billing")
        .unwrap()
        .refs
        .iter()
        .filter(|reference| reference.internal)
        .map(|reference| reference.class.as_str())
        .collect();
    assert_eq!(
        classes,
        BTreeSet::from([
            r"Modules\Billing\Contracts\PaymentGateway",
            r"Modules\Billing\Events\InvoicePaid"
        ])
    );
    // Empty lists offer nothing: every read is of internals.
    let read = with_surface(r#"{"classes": [], "routes": [], "commands": []}"#);
    let link = read.link("Checkout", "Billing").unwrap();
    assert_eq!(link.internal_files(), link.files());
    // A surface the package would refuse is none: the folder list counts again.
    let read = with_surface(r#"{"classes": "Modules\\Billing\\Models\\Invoice"}"#);
    let billing = read.module("Billing").unwrap();
    assert_eq!(billing.surface, None);
    // So is a surface as an array, and an entry that is not in its stored form.
    for refused in [
        r#"[["Modules\\Billing\\Models\\Invoice"], [], []]"#,
        r#"{"classes": ["\\Modules\\Billing\\Models\\Invoice"]}"#,
        r#"{"routes": ["/billing/*"]}"#,
        r#"{"commands": ["billing: send"]}"#,
    ] {
        let read = with_surface(refused);
        assert_eq!(read.module("Billing").unwrap().surface, None, "{refused}");
    }
    assert_eq!(
        read.link("Checkout", "Billing").unwrap().internal_files(),
        3
    );
}

#[test]
fn a_module_without_composer_json_takes_its_namespace_from_the_config() {
    let app = copy_of("shop-api");
    std::fs::remove_file(app.path().join("Modules/Billing/composer.json")).unwrap();
    let app = read_app(app.path()).unwrap();
    assert_eq!(app.module("Billing").unwrap().namespace, r"Modules\Billing");
    assert_eq!(app.link("Checkout", "Billing").unwrap().files(), 6);
}

/// The lines of the standard output of a recording in `fixtures/output`.
fn recorded(name: &str) -> Vec<String> {
    let path = fixture("output").join(format!("{name}.json"));
    let json: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    json["stdout"]
        .as_str()
        .unwrap()
        .lines()
        .map(String::from)
        .collect()
}

#[test]
fn finds_what_breaks_a_rule_or_a_check() {
    use mortise_core::{
        Check, CheckExit, Detail, FindingState, Findings, PackageData, ReadCache, ReadOptions,
        Severity, Target, Todo, document, read_app_cached,
    };

    // The user read the migration state of every module and checked the translations
    // of Checkout: 2 keys of en are missing in fr.
    let mut package = PackageData::default();
    let state = document(&recorded("module-migrate-status-all")).unwrap();
    package.merge_migrations(state, &Target::All, "", &[], 0);
    package.merge_translations(document(&recorded("module-lang-json")).unwrap());
    let mut options = ReadOptions {
        package,
        ..ReadOptions::default()
    };
    let root = fixture("shop-api");
    let mut cache = ReadCache::default();
    let app = read_app_cached(&root, &BTreeMap::new(), &options, &mut cache).unwrap();
    let findings = &app.findings;
    assert_eq!((findings.problems(), findings.warnings()), (2, 2));

    // `mortise check` in this folder reads no package data, so it finds no
    // translation warning: its findings are those of a read without it.
    let check = &app.check_findings;
    let plain = read_app_cached(&root, &BTreeMap::new(), &ReadOptions::default(), &mut cache);
    assert_eq!(check, &plain.unwrap().findings);
    assert_eq!((check.problems(), check.warnings()), (2, 1));
    // A problem fails the check, unless `ci.fail` is off. A warning fails it only with
    // `--fail-on warnings`.
    assert_eq!(check.check_exit(true, false), CheckExit::Failed);
    assert_eq!(check.check_exit(false, true), CheckExit::FailCiOff);
    assert_eq!(
        (CheckExit::Failed.code(), CheckExit::FailCiOff.code()),
        (1, 0)
    );
    let warnings = Findings {
        list: check.list[2..].to_vec(),
        ..Findings::default()
    };
    assert_eq!(warnings.check_exit(true, false), CheckExit::Passed);
    assert_eq!(warnings.check_exit(true, true), CheckExit::Failed);
    assert_eq!(CheckExit::Passed.code(), 0);

    // A circle is counted once, on Checkout: the side with fewer files to change.
    let circle = &findings.list[0];
    assert_eq!(
        (circle.severity, circle.check),
        (Severity::Problem, Check::NoCircularUse)
    );
    assert_eq!(circle.module.as_deref(), Some("Checkout"));
    assert_eq!(
        circle.detail,
        Detail::CircularUse {
            files: vec![("Checkout".into(), 2), ("Shipping".into(), 4)]
        }
    );

    let internals = &findings.list[1];
    assert_eq!(internals.check, Check::PublicSurfaceOnly);
    assert_eq!(internals.module.as_deref(), Some("Checkout"));
    assert_eq!(
        internals.detail,
        Detail::ReadsInternals {
            of: "Billing".into(),
            files: 3,
            classes: vec![r"Modules\Billing\Models\Invoice".into()],
        }
    );

    // A translation warning counts like any warning.
    let translations = &findings.list[2];
    assert_eq!(
        (translations.severity, translations.check),
        (Severity::Warning, Check::TranslationsComplete)
    );
    assert_eq!(translations.module.as_deref(), Some("Checkout"));
    assert_eq!(
        translations.detail,
        Detail::MissingTranslations {
            locale: "fr".into(),
            keys: 2,
            files: 0,
            from: Some("en".into())
        }
    );

    let coverage = &findings.list[3];
    assert_eq!(
        (coverage.severity, coverage.check),
        (Severity::Warning, Check::CoverageLimit)
    );
    assert_eq!(coverage.module.as_deref(), Some("Notifications"));
    assert_eq!(
        coverage.detail,
        Detail::LowCoverage {
            percent: 39,
            limit: 50
        }
    );

    assert_eq!(findings.state_of("Checkout"), FindingState::Problems(2));
    assert_eq!(findings.state_of("Notifications"), FindingState::Warning);
    assert_eq!(findings.state_of("Billing"), FindingState::Good);
    // Shipping is in the circle, but the circle is counted on Checkout.
    assert_eq!(findings.state_of("Shipping"), FindingState::Good);
    assert_eq!(app.circles_counted_elsewhere("Shipping"), ["Checkout"]);
    assert!(app.circles_counted_elsewhere("Checkout").is_empty());
    assert!(app.circles_counted_elsewhere("Billing").is_empty());

    // The text of one module, as `mortise check` writes it: a line per file that reads
    // internals, and the warning the window adds from `module:lang`.
    assert_eq!(
        mortise_core::module_report_text(&app, "Checkout"),
        "\
Modules/Checkout/app/Listeners/RequestShipment.php:6: problem: Checkout and Shipping use each other. 2 files in Checkout, 4 files in Shipping.
Modules/Checkout/app/Http/Controllers/OrderController.php:5: problem: Checkout reads Modules\\Billing\\Models\\Invoice directly. Billing offers Contracts and Events.
Modules/Checkout/app/Listeners/CreateInvoiceOnPaid.php:5: problem: Checkout reads Modules\\Billing\\Models\\Invoice directly. Billing offers Contracts and Events.
Modules/Checkout/app/Services/InvoiceSync.php:5: problem: Checkout reads Modules\\Billing\\Models\\Invoice directly. Billing offers Contracts and Events.
Modules/Checkout: warning: Checkout lacks 2 keys in fr.
"
    );
    assert_eq!(mortise_core::module_report_text(&app, "Billing"), "");

    // Waiting migrations are to do, not findings: Billing above is still good.
    assert_eq!(
        findings.todo,
        [
            Todo {
                module: "Billing".into(),
                waiting: 2
            },
            Todo {
                module: "Checkout".into(),
                waiting: 1
            }
        ]
    );

    // Two rules and six checks ran. Four of the eight found nothing.
    // Translations looked at the one module with two locales.
    assert_eq!(findings.rules_and_checks(), (2, 6));
    let translations = findings.checks.last().unwrap();
    assert_eq!(
        (
            translations.check,
            translations.checked,
            translations.findings
        ),
        (Check::TranslationsComplete, 1, 1)
    );
    let quiet: Vec<_> = findings
        .checks
        .iter()
        .filter(|result| result.findings == 0)
        .map(|result| (result.check, result.checked))
        .collect();
    assert_eq!(
        quiet,
        [
            (Check::ValidManifest, 7),
            (Check::UniqueModuleName, 7),
            (Check::NamespaceMatchesFolder, 7),
            (Check::NoStaleStatus, 7)
        ]
    );

    // A report that checked no module, each with one locale, gives no result.
    for module in &mut options.package.translations.as_mut().unwrap().modules {
        (module.checked, module.locales) = (false, BTreeMap::new());
    }
    let app = read_app_cached(&root, &BTreeMap::new(), &options, &mut cache).unwrap();
    assert_eq!(app.findings.rules_and_checks(), (2, 5));
}

#[test]
fn a_module_with_a_list_uses_only_the_modules_of_its_list() {
    use mortise_core::{Check, Detail, Finding, Severity};

    // Audit has an empty list and uses Billing: the one break. History uses Audit and
    // Billing, which its list names, and Legacy, which is off. Ingest has no list.
    // Legacy is off: its empty list breaks nothing. History's list names Reports.
    let app = read_app(&fixture("layered")).unwrap();
    let findings = &app.findings;
    assert_eq!(
        findings.list,
        [
            Finding {
                severity: Severity::Problem,
                check: Check::AllowedUse,
                module: Some("Audit".into()),
                detail: Detail::OutsideAllowedUse {
                    of: "Billing".into(),
                    files: 2,
                },
            },
            Finding {
                severity: Severity::Warning,
                check: Check::AllowedUse,
                module: None,
                detail: Detail::UnknownAllowedModule {
                    entry: "Reports".into(),
                },
            },
        ]
    );
    // Each file of the break, with its line.
    let refs: Vec<(&str, u32)> = app
        .link("Audit", "Billing")
        .unwrap()
        .refs
        .iter()
        .map(|reference| (reference.file.as_str(), reference.line))
        .collect();
    assert_eq!(
        refs,
        [
            ("Modules/Audit/app/Listeners/RecordCharge.php", 5),
            ("Modules/Audit/app/Services/ChargeTrail.php", 6),
        ]
    );
    // The link of the break is the only one that breaks a rule. A link to Legacy, which
    // is off, breaks none.
    let broken: Vec<(&str, &str)> = app
        .problem_links()
        .map(|link| (link.from.as_str(), link.to.as_str()))
        .collect();
    assert_eq!(broken, [("Audit", "Billing")]);
    // Three rules ran. The modules with a list are the ones checked.
    assert_eq!(findings.rules_and_checks(), (3, 4));
    let result = &findings.checks[2];
    assert_eq!(
        (result.check, result.checked, result.findings),
        (Check::AllowedUse, 3, 2)
    );

    // Off, the rule checks nothing and keeps its lists.
    let copy = copy_of("layered");
    let path = copy.path().join("mortise.json");
    let json = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, json.replace("true", "false")).unwrap();
    let app = read_app(copy.path()).unwrap();
    assert!(app.findings.list.is_empty());
    assert_eq!(app.problem_links().count(), 0);
    assert_eq!(app.findings.rules_and_checks(), (2, 4));
    assert_eq!(app.rules.allowed_use.unwrap().modules.len(), 3);
}

#[test]
fn finds_broken_files_of_the_package() {
    use mortise_core::{Check, Detail, Severity};

    let app = copy_of("shop-api");
    let modules = app.path().join("Modules");
    // module.json that is not valid JSON.
    std::fs::write(
        modules.join("Users/module.json"),
        "{\n    \"name\": \"Users\",\n",
    )
    .unwrap();
    // A namespace that does not match the folder.
    let composer = modules.join("Catalog/composer.json");
    let json = std::fs::read_to_string(&composer).unwrap();
    std::fs::write(
        &composer,
        json.replace(r"Modules\\Catalog\\", r"Modules\\Catalogue\\"),
    )
    .unwrap();
    // An entry in the statuses file without a module.
    let statuses = app.path().join("modules_statuses.json");
    let json = std::fs::read_to_string(&statuses).unwrap();
    std::fs::write(&statuses, json.replace("{", "{\n    \"Legacy\": true,")).unwrap();
    // A copy of a module that carries its name, in other case, as the package compares names.
    let copy = modules.join("ShippingCopy");
    copy_dir(&modules.join("Shipping"), &copy);
    let manifest = copy.join("module.json");
    let json = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, json.replace(r#""Shipping""#, r#""shipping""#)).unwrap();
    let composer = copy.join("composer.json");
    let json = std::fs::read_to_string(&composer).unwrap();
    std::fs::write(
        &composer,
        json.replace(r"Modules\\Shipping\\", r"Modules\\ShippingCopy\\"),
    )
    .unwrap();

    let app = read_app(app.path()).unwrap();
    // A module with a broken module.json is still listed by its folder,
    // and the folder name matches its entry in the statuses file.
    assert_eq!(app.modules.len(), 8);
    let users = app.modules.iter().find(|module| module.name == "Users");
    assert_eq!(users.unwrap().state, ModuleState::On);
    let by_check = |check: Check| -> Vec<_> {
        app.findings
            .list
            .iter()
            .filter(|finding| finding.check == check)
            .collect()
    };

    let manifest = by_check(Check::ValidManifest);
    assert_eq!(manifest.len(), 1);
    assert_eq!(manifest[0].severity, Severity::Problem);
    assert_eq!(manifest[0].module.as_deref(), Some("Users"));
    assert_eq!(
        manifest[0].detail,
        Detail::InvalidManifest {
            file: "Modules/Users/module.json".into(),
            message: "EOF while parsing a value".into(),
            line: 3,
        }
    );

    let shared = by_check(Check::UniqueModuleName);
    assert_eq!(shared.len(), 1);
    assert_eq!(shared[0].severity, Severity::Problem);
    assert_eq!(shared[0].module.as_deref(), Some("Shipping"));
    assert_eq!(
        shared[0].detail,
        Detail::SharedModuleName {
            folders: vec!["Modules/Shipping".into(), "Modules/ShippingCopy".into()]
        }
    );
    // Users has no valid module.json, so it gives no name to compare.
    let result = app
        .findings
        .checks
        .iter()
        .find(|result| result.check == Check::UniqueModuleName)
        .unwrap();
    assert_eq!((result.checked, result.findings), (7, 1));
    // One line on the module.json of each folder.
    let sentence = "problem: Modules/Shipping and Modules/ShippingCopy carry the module name \
                    Shipping. The package loads only one of them. Give each a name of its own \
                    in its module.json.";
    let text = mortise_core::report_text(&app);
    for folder in ["Modules/Shipping", "Modules/ShippingCopy"] {
        assert!(
            text.contains(&format!("{folder}/module.json: {sentence}\n")),
            "{text}"
        );
    }

    let namespace = by_check(Check::NamespaceMatchesFolder);
    assert_eq!(namespace.len(), 1);
    assert_eq!(namespace[0].module.as_deref(), Some("Catalog"));
    assert_eq!(
        namespace[0].detail,
        Detail::NamespaceMismatch {
            namespace: r"Modules\Catalogue".into(),
            folder: "Modules/Catalog".into()
        }
    );

    let stale = by_check(Check::NoStaleStatus);
    assert_eq!(stale.len(), 1);
    assert_eq!(stale[0].module, None);
    assert_eq!(
        stale[0].detail,
        Detail::StaleStatus {
            entry: "Legacy".into(),
            file: "modules_statuses.json".into()
        }
    );
    let result = app
        .findings
        .checks
        .iter()
        .find(|result| result.check == Check::NoStaleStatus)
        .unwrap();
    assert_eq!((result.checked, result.findings), (8, 1));
}

#[test]
fn a_rule_that_is_off_is_not_checked_and_no_report_means_no_coverage_check() {
    use mortise_core::Check;

    let app = copy_of("shop-api");
    std::fs::write(
        app.path().join("mortise.json"),
        r#"{"rules": {"no-circular-use": false, "public-surface-only": {"enabled": false}}}"#,
    )
    .unwrap();
    std::fs::remove_dir_all(app.path().join("build")).unwrap();

    let app = read_app(app.path()).unwrap();
    assert_eq!(app.rules_source, mortise_core::RulesSource::File);
    assert!(app.findings.list.is_empty(), "{:?}", app.findings.list);
    assert_eq!(app.findings.rules_and_checks(), (0, 4));
    assert!(
        !app.findings
            .checks
            .iter()
            .any(|result| result.check == Check::CoverageLimit)
    );
    assert_eq!(app.coverage_report, None);
    assert_eq!(app.coverage(), None);
    assert!(app.modules.iter().all(|module| module.coverage.is_none()));
    // The circle is still known, but no module is told it is counted elsewhere.
    assert_eq!(app.cycles.len(), 1);
    for member in ["Checkout", "Shipping"] {
        assert!(app.circles_counted_elsewhere(member).is_empty());
    }
}

#[test]
fn a_module_that_is_off_gets_no_coverage_warning_and_breaks_no_rule() {
    let app = copy_of("shop-api");
    let statuses = app.path().join("modules_statuses.json");
    let json = std::fs::read_to_string(&statuses).unwrap();
    let json = ["Notifications", "Billing", "Shipping"]
        .iter()
        .fold(json, |json, name| {
            json.replace(&format!("\"{name}\": true"), &format!("\"{name}\": false"))
        });
    std::fs::write(&statuses, json).unwrap();
    let app = read_app(app.path()).unwrap();
    assert_eq!(app.findings.warnings(), 0);

    // Checkout reads internals of Billing, which is off: no finding, but the link stays.
    // The circle of Checkout and Shipping does not run with Shipping off.
    assert_eq!(app.findings.problems(), 0);
    assert_eq!(app.problem_links().count(), 0);
    let billing = app.link("Checkout", "Billing").unwrap();
    assert_eq!((billing.files(), billing.internal_files()), (6, 0));
    for member in ["Checkout", "Shipping"] {
        assert!(app.circles_counted_elsewhere(member).is_empty());
    }
}

#[test]
fn a_module_that_reads_tables_of_another_module_gives_one_finding_per_pair() {
    use mortise_core::{Check, Detail, Finding, Severity};

    // Checkout reads tables that Billing and Orders create, in each form. Its test,
    // a name built at run time, raw SQL, a table of the app and its own table give
    // nothing. Legacy reads a table of Billing, but it is off.
    let app = read_app(&fixture("tables")).unwrap();
    let finding = |of: &str, tables: &[&str]| Finding {
        severity: Severity::Problem,
        check: Check::OwnTablesOnly,
        module: Some("Checkout".into()),
        detail: Detail::ReadsTables {
            of: of.into(),
            files: 2,
            tables: tables.iter().map(|table| table.to_string()).collect(),
        },
    };
    assert_eq!(
        app.findings.list,
        [
            finding("Billing", &["invoices", "payments"]),
            finding("Orders", &["orders"]),
        ]
    );
    let reads: Vec<(&str, &str, &str, u32)> = app
        .table_reads
        .iter()
        .flat_map(|reads| {
            reads.reads.iter().map(|read| {
                (
                    reads.to.as_str(),
                    read.file.as_str(),
                    read.table.as_str(),
                    read.line,
                )
            })
        })
        .collect();
    assert_eq!(
        reads,
        [
            (
                "Billing",
                "Modules/Checkout/app/Models/LegacyInvoice.php",
                "invoices",
                9
            ),
            (
                "Billing",
                "Modules/Checkout/app/Services/Totals.php",
                "invoices",
                11
            ),
            (
                "Billing",
                "Modules/Checkout/app/Services/Totals.php",
                "payments",
                12
            ),
            (
                "Orders",
                "Modules/Checkout/app/Services/Totals.php",
                "orders",
                13
            ),
            (
                "Orders",
                "Modules/Checkout/database/migrations/2026_01_03_000000_create_carts_table.php",
                "orders",
                11
            ),
        ]
    );
    // The rule ran with the other three.
    assert_eq!(app.findings.rules_and_checks(), (3, 4));

    // Without the key the rule is off and reads nothing.
    let copy = copy_of("tables");
    std::fs::remove_file(copy.path().join("mortise.json")).unwrap();
    let app = read_app(copy.path()).unwrap();
    assert!(app.findings.list.is_empty() && app.table_reads.is_empty());
    assert_eq!(app.findings.rules_and_checks(), (2, 4));
}
