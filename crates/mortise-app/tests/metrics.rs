//! The Metrics tab: what the environment answered, and the table of requests and jobs per
//! minute for each module. The figures themselves are the work of `mortise-core`.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use common::{Desk, connected, environment, shop_api, wait_for_answer};
use eframe::egui::{Key, Modifiers, Role};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use mortise_app::app::MortiseApp;
use mortise_core::Pace;
use mortise_core::testing::{Reply, StubActuator};

const ONE_READ: &str = "A rate needs two reads. The second read comes 15 s after the first.";

fn open_metrics(harness: &mut Harness<'static, MortiseApp>) {
    harness.key_press(Key::Num5);
    harness.run_steps(3);
}

/// Waits until a label is on screen, for at most 10 s. A read of metrics happens on the
/// worker thread, so real time has to pass between frames.
fn wait_for(harness: &mut Harness<'static, MortiseApp>, label: &str) {
    wait_while(harness, label, |harness| {
        harness.query_by_label(label).is_none()
    });
}

fn wait_while(
    harness: &mut Harness<'static, MortiseApp>,
    what: &str,
    waiting: impl Fn(&Harness<'static, MortiseApp>) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        harness.step();
        if !waiting(harness) {
            break;
        }
        assert!(Instant::now() < deadline, "waited 10 s for: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
    harness.run_steps(2);
}

#[test]
fn without_an_environment_the_tab_offers_to_connect_one() {
    let (_desk, mut harness) = shop_api();
    open_metrics(&mut harness);

    harness.get_by_role_and_label(Role::Heading, "Metrics are not connected");
    harness.get_by_label(
        "Metrics come from the actuator of the running app. Connect an environment for shop-api \
         to read requests, response time and errors per module.",
    );
    harness
        .get_by_role_and_label(Role::Button, "Connect an environment")
        .click();
    harness.run_steps(4);
    harness.get_by_role_and_label(Role::Heading, "Environments of shop-api");
}

#[test]
fn without_prometheus_in_the_links_the_tab_says_how_to_expose_it() {
    let stub = StubActuator::recorded();
    let links = stub.reply("/actuator").unwrap();
    stub.expose(&["health", "info", "mappings", "scheduledtasks"]);
    let mut desk = Desk::new();
    // Metrics are read every 100 ms, so a read after the tab closed would show at once.
    desk.pace = Pace {
        metrics: Duration::from_millis(100),
        ..Pace::default()
    };
    let root = desk.app("shop-api");
    desk.knows(&[(&root, "SA")]);
    desk.connect(&[environment("local", &stub)]);
    let mut harness = desk.start();
    wait_for_answer(&mut harness);
    open_metrics(&mut harness);

    harness.get_by_role_and_label(Role::Heading, "Metrics are not exposed on local");
    harness
        .get_by_label("Add prometheus to exposure.include in config/actuator.php, next to health.");
    harness
        .get_by_role_and_label(Role::Button, "Open settings")
        .click();
    harness.run_steps(4);
    harness.get_by_role_and_label(Role::Heading, "Environments of shop-api");
    harness.key_press(Key::Escape);
    harness.run_steps(4);

    // The app's team adds the endpoint; "Try again" asks for the links again.
    stub.set("/actuator", links);
    harness
        .get_by_role_and_label(Role::Button, "Try again")
        .click();
    wait_for(&mut harness, "Requests/min");
    harness.get_by_role_and_label(Role::ColumnHeader, "Jobs/min");

    // Settings take the place of the tab: no read of `prometheus` starts after that.
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Comma);
    let prometheus = || {
        stub.asked()
            .iter()
            .filter(|path| *path == "/actuator/prometheus")
            .count()
    };
    let draw_for = |harness: &mut Harness<'static, MortiseApp>, time: Duration| {
        let until = Instant::now() + time;
        while Instant::now() < until {
            harness.step();
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    // A read on its way ends.
    draw_for(&mut harness, Duration::from_millis(300));
    let asked = prometheus();
    draw_for(&mut harness, Duration::from_millis(600));
    assert_eq!(prometheus(), asked);
}

#[test]
fn a_503_quotes_the_app_and_an_empty_answer_says_metrics_are_off() {
    let stub = StubActuator::recorded();
    let line = include_str!("../../mortise-core/fixtures/actuator/prometheus-503.txt");
    stub.set("/actuator/prometheus", Reply::status(503, line));
    let (_desk, mut harness) = connected(&stub);
    open_metrics(&mut harness);

    wait_for(&mut harness, "Metrics cannot be read on local");
    harness.get_by_label(
        "local answered 503 for /actuator/prometheus: \"The metrics store cannot be read.\" \
         Check the metrics store of the app, then try again.",
    );

    stub.set("/actuator/prometheus", Reply::ok(""));
    harness
        .get_by_role_and_label(Role::Button, "Try again")
        .click();
    wait_for(&mut harness, "Metrics are off on local");
    harness.get_by_label(
        "The app answers with no metrics. Set METRICS_ENABLED=true in its .env to turn them on.",
    );

    // A sign-in page served with 200 is not metrics.
    stub.set(
        "/actuator/prometheus",
        Reply::ok("<!doctype html>\n<title>Sign in</title>\n"),
    );
    harness
        .get_by_role_and_label(Role::Button, "Try again")
        .click();
    wait_for(&mut harness, "The answer of local is not metrics");
    harness.get_by_label(
        "local answered prometheus with text that holds no metrics. Check that the address \
         points to the actuator of the app.",
    );
    harness.get_by_role_and_label(Role::Button, "Open settings");

    // 11,000 jobs of 3 numbers each are over the 32,768 a read keeps.
    let mut jobs = String::from("# TYPE messaging_process_duration_seconds histogram\n");
    for job in 0..11_000 {
        jobs.push_str(&format!(
            "messaging_process_duration_seconds_count{{laravel_job_name=\"J{job}\"}} 1\n"
        ));
    }
    stub.set("/actuator/prometheus", Reply::ok(&jobs));
    harness
        .get_by_role_and_label(Role::Button, "Try again")
        .click();
    wait_for(&mut harness, "The metrics of local have too many series");
    harness.get_by_label(
        "Mortise keeps at most 32,768 figures per read. Export fewer series from the app.",
    );
}

/// Every file under `dir` with its content.
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return found;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            found.insert(path.clone(), std::fs::read(&path).unwrap());
        }
    }
    found
}

#[test]
fn two_reads_give_a_figure_for_every_module_and_write_nothing() {
    let stub = StubActuator::recorded();
    let mut desk = Desk::new();
    // The clock of the reads moves when the test moves it.
    let now = Arc::new(AtomicU64::new(0));
    let clock = Arc::clone(&now);
    desk.metrics_clock = Some(Arc::new(move || {
        Duration::from_secs(clock.load(Ordering::SeqCst))
    }));
    let root = desk.app("shop-api");
    desk.knows(&[(&root, "SA")]);
    desk.connect(&[environment("local", &stub), environment("staging", &stub)]);
    let mut harness = desk.start();
    wait_for_answer(&mut harness);
    let config = desk.settings_path().parent().unwrap().to_path_buf();
    let before = (files(&config), files(&desk.data_dir()));
    open_metrics(&mut harness);

    // One read: every module is listed, with no figure yet.
    wait_for(&mut harness, ONE_READ);
    let modules = harness.state().app().unwrap().modules.len();
    let rows = modules + 1;
    for module in ["Billing", "Catalog", "Notifications", "Not in a module"] {
        harness.get_by_role_and_label(Role::Cell, module);
    }
    for header in [
        "Module",
        "Requests/min",
        "95% under",
        "Errors",
        "Jobs/min",
        "Database time",
        "Last hour",
    ] {
        harness.get_by_role_and_label(Role::ColumnHeader, header);
    }
    let count = |harness: &Harness<'static, MortiseApp>, text: &str| {
        harness.get_all_by_role_and_label(Role::Cell, text).count()
    };
    assert_eq!(count(&harness, "\u{2013}"), 5 * rows);

    // The second read, 15 s later, asked for at once.
    now.store(15, Ordering::SeqCst);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::R);
    wait_while(&mut harness, "the second read", |harness| {
        harness.query_by_label(ONE_READ).is_some()
    });
    // Nothing was asked for: requests and jobs are 0, the 95% figure and errors have no request.
    assert_eq!(count(&harness, "0"), 2 * rows);
    assert_eq!(count(&harness, "\u{2013}"), 2 * rows);
    // No series has the module label.
    assert_eq!(count(&harness, "unknown"), rows);
    harness
        .get_all_by_role_and_label(Role::Cell, "unknown")
        .next()
        .unwrap()
        .hover();
    harness.run_steps(12);
    harness.get_by_label("Needs a newer nwidart/laravel-modules");

    // "last read N s ago" counts up by the clock of the reads, with no read.
    harness.get_by_label("read every 15 s, last read 0 s ago");
    now.store(20, Ordering::SeqCst);
    harness.run_steps(2);
    harness.get_by_label("read every 15 s, last read 5 s ago");

    // The tab opens on 15 min. The reads cover 15 s of it, so a line under the chart says why it
    // is short.
    harness.get_by_role_and_label(Role::Image, "Requests per minute, all modules, last 15 min");
    harness.get_by_label("The chart fills while this tab is open.");

    // Another range keeps the reads.
    for range in ["24 hours", "1 hour"] {
        harness
            .get_by_role_and_label(Role::RadioButton, range)
            .click();
        harness.run_steps(3);
        assert_eq!(count(&harness, "0"), 2 * rows);
    }
    harness.get_by_role_and_label(Role::Image, "Requests per minute, all modules, last hour");

    // A row clicked shows in the chart, and J moves to the next row.
    harness.get_by_role_and_label(Role::Row, "Catalog").click();
    harness.run_steps(3);
    harness.get_by_role_and_label(Role::Heading, "Requests per minute, Catalog");
    harness.key_press(Key::J);
    harness.run_steps(3);
    harness.get_by_role_and_label(Role::Heading, "Requests per minute, Checkout");
    // The line of the row is worked out once it is selected.
    let chart =
        harness.get_by_role_and_label(Role::Image, "Requests per minute, Checkout, last hour");
    assert_eq!(
        chart.accesskit_node().description().as_deref(),
        Some("Now 0, highest 0, lowest 0 requests per minute.")
    );

    // A module selected in the index lists its routes.
    harness
        .get_by_role_and_label(Role::ListBoxOption, "Billing")
        .click();
    harness.run_steps(3);
    harness.get_by_role_and_label(Role::Heading, "Requests per minute, Billing");
    harness.get_by_role_and_label(Role::ColumnHeader, "Route");
    harness.get_by_role_and_label(Role::Cell, "GET /billing/invoices/{invoice}");
    harness.get_by_role_and_label(Role::ColumnHeader, "Jobs/min");
    // The en dash of a route says why it is one, on hover and to a screen reader.
    let dash = harness
        .get_all_by_role_and_label(Role::Cell, "\u{2013}")
        .last()
        .unwrap();
    assert_eq!(
        dash.accesskit_node().description().as_deref(),
        Some("Jobs and database time belong to a module, not to a route.")
    );
    dash.hover();
    harness.run_steps(12);
    harness.get_by_label("Jobs and database time belong to a module, not to a route.");

    // The narrowest window with the index opened by hand: Jobs/min, en dashes for a route, gives
    // way, and the route keeps its room.
    harness.set_size(eframe::egui::vec2(960.0, 800.0));
    harness.key_press_modifiers(Modifiers::COMMAND, Key::B);
    harness.run_steps(3);
    assert!(harness.query_by_label("Jobs/min").is_none());
    harness.get_by_role_and_label(Role::ColumnHeader, "Database time");
    let route = harness.get_by_role_and_label(Role::Cell, "GET /billing/invoices/{invoice}");
    let width = route.rect().width();
    assert!(width >= 150.0, "the route is {width} px wide");
    harness.set_size(eframe::egui::vec2(1280.0, 800.0));
    harness.key_press_modifiers(Modifiers::COMMAND, Key::B);
    harness.run_steps(3);

    // Reading metrics writes nothing: not the settings, not the history.
    assert_eq!((files(&config), files(&desk.data_dir())), before);

    // Another environment starts with no read.
    harness
        .get_by_role_and_label(Role::RadioButton, "staging")
        .click();
    wait_for(&mut harness, ONE_READ);
}

#[test]
fn eight_long_environment_names_wrap_inside_the_tab_and_each_can_be_clicked() {
    let stub = StubActuator::recorded();
    let mut desk = Desk::new();
    // The rail and the index take 319 px: the tab is 900 px wide.
    desk.size.x = 319.0 + 900.0;
    let root = desk.app("shop-api");
    desk.knows(&[(&root, "SA")]);
    let names: Vec<String> = (1..=8)
        .map(|n| format!("tenant-{n:02}-production-eu-west-2"))
        .collect();
    let environments: Vec<_> = names.iter().map(|name| environment(name, &stub)).collect();
    desk.connect(&environments);
    let mut harness = desk.start();
    wait_for_answer(&mut harness);
    open_metrics(&mut harness);
    wait_for(&mut harness, ONE_READ);

    // Every segment of both switches is inside the tab. The environments take two lines,
    // the range a third.
    let mut tops = Vec::new();
    for node in harness.get_all_by_role(Role::RadioButton) {
        let rect = node.accesskit_node().bounding_box().unwrap();
        assert!(
            rect.x0 >= 319.0 && rect.x1 <= f64::from(desk.size.x),
            "{rect:?}"
        );
        tops.push(rect.y0);
    }
    tops.dedup();
    assert!(tops.len() > 2, "{tops:?}");

    // Each environment can be chosen by pointer, and the choice is kept.
    let chosen = || desk.saved().apps.remove(0).environment;
    for name in names.iter().rev() {
        harness
            .get_by_role_and_label(Role::RadioButton, name)
            .click();
        harness.run_steps(3);
        assert_eq!(chosen().as_ref(), Some(name));
    }

    // A chosen environment is read anew. The switch stays while it waits, so a choice
    // made with the keyboard keeps the focus, then and after the first read. The stub holds
    // its answer until the test lets it go, so the read is still under way when it looks.
    let body = stub.reply("/actuator/prometheus").unwrap();
    let held = Arc::new(AtomicBool::new(true));
    // The stub holds only a weak reference, so a panic that drops `held` opens the gate too.
    let gate = Arc::downgrade(&held);
    stub.serve("/actuator/prometheus", move |_| {
        while gate
            .upgrade()
            .is_some_and(|held| held.load(Ordering::SeqCst))
        {
            std::thread::sleep(Duration::from_millis(5));
        }
        body.clone()
    });
    harness
        .get_by_role_and_label(Role::RadioButton, &names[0])
        .focus();
    harness.run_steps(2);
    harness.key_press(Key::ArrowRight);
    harness.run_steps(3);
    harness.get_by_label(&format!("Reading metrics from {}", names[1]));
    held.store(false, Ordering::SeqCst);
    let focused = |harness: &Harness<'static, MortiseApp>| {
        harness
            .get_by_role_and_label(Role::RadioButton, &names[1])
            .is_focused()
    };
    assert!(focused(&harness));
    wait_for(&mut harness, ONE_READ);
    assert!(focused(&harness));
    assert_eq!(chosen().as_ref(), Some(&names[1]));
}

/// Two routes of Billing: `/api/billing/things/0` with `ok` answers of 200, and
/// `/api/billing/things/1` with `ok` answers of 200 and `failed` answers of 500.
fn billing_requests(ok: u32, failed: u32) -> String {
    let request = |route: &str, status: u16, count: u32| {
        let labels = format!(
            r#"http_request_method="GET",http_response_status_code="{status}",http_route="{route}""#
        );
        format!(
            "http_server_request_duration_seconds_bucket{{{labels},le=\"+Inf\"}} {count}\n\
             http_server_request_duration_seconds_sum{{{labels}}} {}\n\
             http_server_request_duration_seconds_count{{{labels}}} {count}\n",
            f64::from(count) * 0.1
        )
    };
    format!(
        "# TYPE http_server_request_duration_seconds histogram\n{}{}{}",
        request("/api/billing/things/0", 200, 10 * ok),
        request("/api/billing/things/1", 200, ok),
        request("/api/billing/things/1", 500, failed),
    )
}

#[test]
fn a_failing_route_sorts_first_and_says_why_its_errors_are_marked() {
    let stub = common::shop_api_actuator();
    stub.expose(&["health", "info", "mappings", "scheduledtasks", "prometheus"]);
    stub.set("/actuator/prometheus", Reply::ok(&billing_requests(0, 0)));
    let mut desk = Desk::new();
    let now = Arc::new(AtomicU64::new(0));
    let clock = Arc::clone(&now);
    desk.metrics_clock = Some(Arc::new(move || {
        Duration::from_secs(clock.load(Ordering::SeqCst))
    }));
    let root = desk.app("shop-api");
    desk.knows(&[(&root, "SA")]);
    desk.connect(&[environment("local", &stub)]);
    let mut harness = desk.start();
    wait_for_answer(&mut harness);
    open_metrics(&mut harness);
    wait_for(&mut harness, ONE_READ);

    // Over 15 s, things/0 answers 100 requests, things/1 answers 10, of which 1 failed: 10%.
    stub.set("/actuator/prometheus", Reply::ok(&billing_requests(9, 1)));
    now.store(15, Ordering::SeqCst);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::R);
    wait_while(&mut harness, "the second read", |harness| {
        harness.query_by_label(ONE_READ).is_some()
    });
    harness
        .get_by_role_and_label(Role::ListBoxOption, "Billing")
        .click();
    harness.run_steps(3);

    // The failing route has fewer requests, yet its row is the first.
    let top = |harness: &Harness<'static, MortiseApp>, route: &str| {
        let row = harness.get_by_role_and_label(Role::Row, route);
        row.accesskit_node().bounding_box().unwrap().y0
    };
    assert!(
        top(&harness, "GET /api/billing/things/1") < top(&harness, "GET /api/billing/things/0")
    );
    // Its share of errors says why it is marked, on hover and to a screen reader. The share of
    // the other route has no description.
    let why = "5% or more of the requests of this route failed with a 5xx status.";
    let failing = harness.get_by_role_and_label(Role::Cell, "10.0%");
    assert_eq!(failing.accesskit_node().description().as_deref(), Some(why));
    // The mark at the left of the share gives the tooltip too.
    let rect = failing.accesskit_node().bounding_box().unwrap();
    harness.hover_at(eframe::egui::pos2(
        rect.x0 as f32 + 4.0,
        ((rect.y0 + rect.y1) / 2.0) as f32,
    ));
    harness.run_steps(12);
    harness.get_by_label(why);
    let passing = harness.get_by_role_and_label(Role::Cell, "0.0%");
    assert_eq!(passing.accesskit_node().description(), None);
}
