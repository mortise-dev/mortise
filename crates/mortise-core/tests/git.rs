//! Git data, read from repositories that are made for the test in a temporary folder.

use std::path::{Path, PathBuf};
use std::process::Command;

use mortise_core::{
    Git, PastCommit, PastError, ReadCache, ReadOptions, StaticAnalysisRead, read_app,
    read_app_cached, read_past_app,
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

/// Runs git in `dir` with a fixed author and without the settings of this computer.
fn git(dir: &Path, days_ago: i64, args: &[&str]) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let date = format!("{} +0000", now - days_ago * 86_400);
    let status = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=Mortise Test",
            "-c",
            "user.email=test@mortise.invalid",
        ])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_AUTHOR_DATE", &date)
        .env("GIT_COMMITTER_DATE", &date)
        .output()
        .expect("git is installed");
    assert!(
        status.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&status.stderr)
    );
}

fn commit_all(dir: &Path, days_ago: i64, message: &str) {
    git(dir, days_ago, &["add", "-A"]);
    git(dir, days_ago, &["commit", "-q", "-m", message]);
}

fn touch(root: &Path, file: &str) {
    let path = root.join(file);
    let mut content = std::fs::read_to_string(&path).unwrap_or_default();
    content.push_str("\n// changed\n");
    std::fs::write(path, content).unwrap();
}

#[test]
fn counts_the_commits_of_30_days_for_each_module() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("shop-api");
    copy_dir(&fixture("shop-api"), &root);
    git(&root, 90, &["init", "-q", "-b", "main"]);
    // A file named as the commit that git is asked about.
    std::fs::write(root.join("HEAD"), "").unwrap();
    commit_all(&root, 90, "first");

    touch(&root, "Modules/Checkout/app/Models/Order.php");
    commit_all(&root, 40, "too old to count");
    touch(&root, "Modules/Checkout/app/Models/Order.php");
    touch(&root, "Modules/Shipping/app/Jobs/SyncTracking.php");
    commit_all(&root, 10, "two modules in one commit");
    touch(&root, "Modules/Checkout/routes/web.php");
    touch(&root, "Modules/Checkout/routes/api.php");
    commit_all(&root, 2, "two files of one module");
    touch(&root, "composer.json");
    commit_all(&root, 1, "outside the modules");
    std::fs::rename(
        root.join("Modules/Users/tests/Unit/UserTest.php"),
        root.join("Modules/Catalog/tests/Unit/UserTest.php"),
    )
    .unwrap();
    commit_all(&root, 3, "a file moves to another module");
    // A branch whose change the merge does not keep, before the 30 days.
    git(&root, 35, &["checkout", "-q", "-b", "side"]);
    touch(&root, "Modules/Billing/routes/web.php");
    commit_all(&root, 35, "a change that the merge drops");
    git(&root, 35, &["checkout", "-q", "main"]);
    git(
        &root,
        35,
        &["merge", "-q", "-s", "ours", "-m", "merge", "side"],
    );
    // A commit with an old date, in front of the newer ones, does not hide them.
    touch(&root, "Modules/Shipping/app/Jobs/SyncTracking.php");
    commit_all(&root, 50, "an old date after newer commits");

    let app = read_app(&root).unwrap();
    let Git::Repository { branch, commit } = &app.git else {
        panic!("expected a repository, got {:?}", app.git);
    };
    assert_eq!(branch.as_deref(), Some("main"));
    assert!(commit.as_ref().is_some_and(|id| id.len() >= 7));

    let churn = |name: &str| {
        app.modules
            .iter()
            .find(|module| module.name == name)
            .unwrap()
            .churn
            .unwrap()
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let days_since = |time: Option<i64>| (now - time.unwrap()) / 86_400;

    assert_eq!(churn("Checkout").commits, 2);
    assert_eq!(days_since(churn("Checkout").last_commit), 2);
    assert_eq!(churn("Shipping").commits, 1);
    assert_eq!(days_since(churn("Shipping").last_commit), 10);
    // A move touches the module the file left and the one it joined.
    assert_eq!(churn("Users").commits, 1);
    assert_eq!(churn("Catalog").commits, 1);
    // Quiet for 30 days: the last commit is still known, also on the merged branch.
    assert_eq!(churn("Billing").commits, 0);
    assert_eq!(days_since(churn("Billing").last_commit), 35);
    // The commits of the 30 days that touched two modules, by the names of the pair.
    let pairs = |app: &mortise_core::AppSnapshot| -> Vec<(String, u32)> {
        let pairs = app.co_changes.as_ref().unwrap().iter();
        pairs
            .map(|pair| (pair.modules.join(" "), pair.commits))
            .collect()
    };
    assert_eq!(
        pairs(&app),
        [("Catalog Users".into(), 1), ("Checkout Shipping".into(), 1)]
    );

    // A clone without the trees of older commits downloads them for the count: a module
    // with commits does not read as quiet.
    git(&root, 0, &["config", "uploadpack.allowFilter", "true"]);
    git(
        &root,
        0,
        &["config", "uploadpack.allowAnySHA1InWant", "true"],
    );
    let clone = dir.path().join("treeless");
    let from = root.to_str().unwrap();
    let filter = ["clone", "-q", "--no-local", "--filter=tree:0", from];
    git(
        dir.path(),
        0,
        &[&filter[..], &[clone.to_str().unwrap()]].concat(),
    );
    let treeless = read_app(&clone).unwrap();
    let checkout = treeless
        .modules
        .iter()
        .find(|module| module.name == "Checkout")
        .unwrap();
    assert_eq!(checkout.churn.unwrap().commits, 2);
    assert_eq!(pairs(&treeless), pairs(&app));
    // A clone that cannot download them does not know the pairs. It does not say none.
    let cut_off = dir.path().join("cut-off");
    git(
        dir.path(),
        0,
        &[&filter[..], &[cut_off.to_str().unwrap()]].concat(),
    );
    let nowhere = dir.path().join("nowhere");
    git(
        &cut_off,
        0,
        &["remote", "set-url", "origin", nowhere.to_str().unwrap()],
    );
    assert_eq!(read_app(&cut_off).unwrap().co_changes, None);

    // The app as it was at the commit of 40 days ago, read from that clone into a
    // temporary folder. The checkout stays as it is.
    let said = |args: &[&str]| {
        let mut git = Command::new("git");
        let output = git.arg("-C").arg(&clone).args(args).output().unwrap();
        String::from_utf8(output.stdout).unwrap()
    };
    let found = said(&["log", "-1", "--format=%H %ct", "HEAD~6"]);
    let (sha, time) = found.trim().split_once(' ').unwrap();
    let commit = PastCommit {
        commit: sha.to_owned(),
        committed_at: time.parse().unwrap(),
    };
    let past = read_past_app(&clone, ".", &commit).unwrap();
    assert_eq!(said(&["status", "--porcelain"]), "");
    assert_eq!(past.name, "treeless");
    let module = |name: &str| past.modules.iter().find(|module| module.name == name);
    // The 30 days before that commit hold only the commit itself.
    let checkout = module("Checkout").unwrap().churn.unwrap();
    assert_eq!(
        (checkout.commits, checkout.last_commit),
        (1, Some(commit.committed_at))
    );
    let billing = module("Billing").unwrap().churn.unwrap();
    assert_eq!((billing.commits, days_since(billing.last_commit)), (0, 90));
    assert_eq!(pairs(&past), []);
    // The tests of a past commit did not run: the report in the fixture is not read.
    assert!(past.coverage_report.is_none());
    assert!(past.modules.iter().all(|module| module.coverage.is_none()));
    // A filter program of the computer does not run on the files of a past commit. This
    // one fails, and git would stop at it.
    for (key, value) in [("smudge", "exit 1"), ("required", "true")] {
        git(
            &clone,
            0,
            &["config", &format!("filter.broken.{key}"), value],
        );
    }
    std::fs::write(clone.join(".git/info/attributes"), "* filter=broken\n").unwrap();
    // Nor does a hook, which would get the environment of the run.
    let hook = clone.join(".git/hooks/post-index-change");
    std::fs::write(
        &hook,
        "#!/bin/sh\ntouch \"$(git rev-parse --git-dir)/hook-ran\"\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    assert!(read_past_app(&clone, ".", &commit).is_ok());
    assert!(!clone.join(".git/hook-ran").exists());
    // A commit that keeps its modules outside the app folder is not read from there.
    let elsewhere = dir.path().join("elsewhere");
    copy_dir(&root.join("Modules"), &elsewhere);
    let config = root.join("config/modules.php");
    let php = std::fs::read_to_string(&config).unwrap();
    let path = format!("'{}'", elsewhere.to_str().unwrap().replace('\\', "/"));
    std::fs::write(&config, php.replace("base_path('Modules')", &path)).unwrap();
    commit_all(&root, 0, "modules elsewhere");
    assert_eq!(
        read_app(&root).unwrap().modules[0].dir.parent(),
        Some(&*elsewhere)
    );
    let mut head = Command::new("git");
    let head = head.arg("-C").arg(&root).args(["rev-parse", "HEAD"]);
    let head = String::from_utf8(head.output().unwrap().stdout).unwrap();
    let outside = PastCommit {
        commit: head.trim().to_owned(),
        ..commit.clone()
    };
    assert!(matches!(
        read_past_app(&root, ".", &outside),
        Err(PastError::Outside)
    ));
    // A commit that the repository does not hold gives no app.
    let unknown = PastCommit {
        commit: "0".repeat(40),
        ..commit
    };
    assert!(matches!(
        read_past_app(&clone, ".", &unknown),
        Err(PastError::NoFolder)
    ));
}

#[test]
fn an_app_in_a_subfolder_of_a_repository_is_counted_by_its_own_paths() {
    let dir = tempfile::tempdir().unwrap();
    let repository = dir.path().join("monorepo");
    let root = repository.join("apps").join("shop-api");
    copy_dir(&fixture("shop-api"), &root);
    git(&repository, 5, &["init", "-q", "-b", "trunk"]);
    commit_all(&repository, 5, "first");
    touch(&root, "Modules/Users/app/Models/User.php");
    commit_all(&repository, 1, "users");
    // A setting that would print the paths from the app folder.
    git(&repository, 0, &["config", "diff.relative", "true"]);

    let app = read_app(&root).unwrap();
    assert!(matches!(&app.git, Git::Repository { branch: Some(branch), .. } if branch == "trunk"));
    let users = app
        .modules
        .iter()
        .find(|module| module.name == "Users")
        .unwrap();
    assert_eq!(users.churn.unwrap().commits, 2);
    let billing = app
        .modules
        .iter()
        .find(|module| module.name == "Billing")
        .unwrap();
    assert_eq!(billing.churn.unwrap().commits, 1);
    // Nothing is uncommitted yet.
    assert_eq!(users.uncommitted, Some(0));

    // A link of a past commit is a link, as in the checkout. A PHPStan config that is a
    // link gives no baseline. An `artisan` that names a file of the commit leads to it,
    // so the app is still an app without `laravel/framework`.
    let composer = std::fs::read_to_string(root.join("composer.json")).unwrap();
    let composer = composer.replace("laravel/framework", "laravel/other");
    std::fs::write(root.join("composer.json"), composer).unwrap();
    std::fs::rename(root.join("phpstan.neon"), root.join("phpstan.neon.dist")).unwrap();
    std::fs::rename(root.join("artisan"), root.join("artisan.php")).unwrap();
    git(&repository, 0, &["add", "-A"]);
    let said = |args: &[&str], input: &str| {
        let mut git = Command::new("git");
        let git = git.arg("-C").arg(&repository).args(args);
        let git = git.stdin(std::process::Stdio::piped());
        let mut git = git.stdout(std::process::Stdio::piped()).spawn().unwrap();
        std::io::Write::write_all(&mut git.stdin.take().unwrap(), input.as_bytes()).unwrap();
        let output = git.wait_with_output().unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    for (link, target) in [
        ("phpstan.neon", "phpstan.neon.dist"),
        ("artisan", "artisan.php"),
    ] {
        let blob = said(&["hash-object", "-w", "--stdin"], target);
        let entry = format!("120000,{blob},apps/shop-api/{link}");
        git(
            &repository,
            0,
            &["update-index", "--add", "--cacheinfo", &entry],
        );
    }
    git(&repository, 0, &["commit", "-q", "-m", "links"]);
    // With the settings of this computer, which Mortise reads too.
    said(
        &[
            "checkout",
            "--",
            "apps/shop-api/phpstan.neon",
            "apps/shop-api/artisan",
        ],
        "",
    );
    let options = ReadOptions {
        static_analysis: StaticAnalysisRead::Baseline,
        ..ReadOptions::default()
    };
    let cache = &mut ReadCache::default();
    let pushed = read_app_cached(&root, &Default::default(), &options, cache).unwrap();
    let found = said(&["log", "-1", "--format=%H %ct"], "");
    let (sha, time) = found.split_once(' ').unwrap();
    let linked = PastCommit {
        commit: sha.to_owned(),
        committed_at: time.parse().unwrap(),
    };
    let past = read_past_app(&root, "apps/shop-api", &linked).unwrap();
    let baselines = |app: &mortise_core::AppSnapshot| -> Vec<Option<u32>> {
        let modules = app.modules.iter();
        modules
            .map(|module| module.static_analysis.and_then(|counts| counts.baseline))
            .collect()
    };
    assert_eq!(baselines(&past), baselines(&pushed));
    if root.join("phpstan.neon").is_symlink() {
        assert!(baselines(&pushed).iter().all(Option::is_none));
    }

    // The app is below the top of the repository, so the prefix matters.
    touch(&root, "Modules/Users/app/Models/User.php");
    std::fs::write(root.join("Modules/Users/app/Staged.php"), "<?php\n").unwrap();
    git(
        &repository,
        0,
        &["add", "apps/shop-api/Modules/Users/app/Staged.php"],
    );
    std::fs::write(root.join("Modules/Users/app/Loose.php"), "<?php\n").unwrap();
    std::fs::write(root.join("Modules/Users/app/Cache.log"), "x").unwrap();
    std::fs::write(repository.join(".git/info/exclude"), "*.log\n").unwrap();
    let app = read_app(&root).unwrap();
    let uncommitted = |name: &str| {
        app.modules
            .iter()
            .find(|module| module.name == name)
            .unwrap()
            .uncommitted
    };
    assert_eq!(uncommitted("Users"), Some(3));
    assert_eq!(uncommitted("Billing"), Some(0));

    // The modules folder beside the app folder, in the same repository.
    let outside = repository.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::rename(root.join("Modules"), outside.join("Modules")).unwrap();
    let config = root.join("config/modules.php");
    std::fs::write(
        &config,
        "<?php return ['paths' => ['modules' => base_path('../../outside/Modules')]];",
    )
    .unwrap();
    commit_all(&repository, 1, "modules beside the app");
    for _ in 0..3 {
        touch(&outside, "Modules/Billing/app/Models/Invoice.php");
        touch(&outside, "Modules/Catalog/app/Models/Product.php");
        commit_all(&repository, 1, "billing and catalog");
    }
    let app = read_app(&root).unwrap();
    let churn = |app: &mortise_core::AppSnapshot, name: &str| {
        app.modules
            .iter()
            .find(|module| module.name == name)
            .unwrap()
            .churn
    };
    // The move and the three commits.
    assert_eq!(churn(&app, "Billing").unwrap().commits, 4);
    assert_eq!(churn(&app, "Users").unwrap().commits, 1);
    let mut pairs = app.co_changes.as_ref().unwrap().iter();
    let pair = pairs
        .find(|pair| pair.modules == ["Billing", "Catalog"])
        .unwrap();
    assert_eq!(pair.commits, 4);

    // A modules folder in the app under a name that git would read as a pattern.
    #[cfg(unix)]
    {
        std::fs::rename(outside.join("Modules"), root.join(":Modules")).unwrap();
        std::fs::write(
            &config,
            "<?php return ['paths' => ['modules' => base_path(':Modules')]];",
        )
        .unwrap();
        commit_all(&repository, 1, "modules in the app");
        let moved = read_app(&root).unwrap();
        assert_eq!(churn(&moved, "Billing").unwrap().commits, 1);
        std::fs::rename(root.join(":Modules"), outside.join("Modules")).unwrap();
    }

    // The modules folder outside the repository: git knows nothing of it.
    let elsewhere = dir.path().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::rename(outside.join("Modules"), elsewhere.join("Modules")).unwrap();
    std::fs::write(
        &config,
        "<?php return ['paths' => ['modules' => base_path('../../../elsewhere/Modules')]];",
    )
    .unwrap();
    let app = read_app(&root).unwrap();
    assert_eq!(app.modules.len(), 7);
    assert_eq!(churn(&app, "Billing"), None);
    assert_eq!(app.co_changes, Some(Vec::new()));
}

#[test]
fn a_repository_without_a_commit_and_a_detached_head() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("shop-api");
    copy_dir(&fixture("shop-api"), &root);
    git(&root, 3, &["init", "-q", "-b", "main"]);

    let app = read_app(&root).unwrap();
    assert_eq!(
        app.git,
        Git::Repository {
            branch: Some("main".into()),
            commit: None
        }
    );
    let billing = &app.modules[0];
    assert_eq!(billing.churn.unwrap().commits, 0);
    assert_eq!(billing.churn.unwrap().last_commit, None);

    commit_all(&root, 3, "first");
    git(&root, 3, &["checkout", "-q", "--detach"]);
    let app = read_app(&root).unwrap();
    assert!(matches!(
        &app.git,
        Git::Repository {
            branch: None,
            commit: Some(_)
        }
    ));
}

#[test]
fn reading_git_data_changes_nothing_in_the_repository() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("shop-api");
    copy_dir(&fixture("shop-api"), &root);
    git(&root, 3, &["init", "-q", "-b", "main"]);
    commit_all(&root, 3, "first");
    touch(&root, "Modules/Users/app/Models/User.php");

    let index = root.join(".git/index");
    let before = (
        std::fs::read(&index).unwrap(),
        std::fs::metadata(&index).unwrap().modified().unwrap(),
    );
    read_app(&root).unwrap();
    let after = (
        std::fs::read(&index).unwrap(),
        std::fs::metadata(&index).unwrap().modified().unwrap(),
    );
    assert!(before == after, "the git index was written");
}
