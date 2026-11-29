//! The workbench, run headless: what is on screen, and what the keys and the pointer do.

mod common;

use common::{Desk, shop_api, wait_until};
use eframe::egui::{Key, Role};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use mortise_app::app::chrome::Chrome;
use mortise_app::app::workspace::Tab;
use mortise_app::index::view::Selection;

#[test]
fn shows_the_app_and_its_modules() {
    let (_desk, harness) = shop_api();

    harness.get_by_role_and_label(Role::Heading, "shop-api");
    harness.get_by_label("7 of 7 on");
    harness.get_by_label("Laravel 13.2, package 13.3.0");
    harness.get_by_label("Sorted: by name");

    // The tile on the rail, then "All modules", then the modules by name.
    let rows: Vec<_> = harness
        .get_all_by_role(Role::ListBoxOption)
        .filter_map(|row| row.accesskit_node().label())
        .collect();
    assert_eq!(
        rows,
        [
            "shop-api",
            "All modules",
            "Billing",
            "Catalog",
            "Checkout",
            "Inventory",
            "Notifications",
            "Shipping",
            "Users"
        ]
    );

    // The home screen: "All modules", Summary.
    assert_eq!(harness.state().selection(), Selection::All);
    assert_eq!(harness.state().tab(), Tab::Summary);
    harness.get_by_role_and_label(Role::Heading, "All modules");
    harness.get_by_label("Modules on");
    harness.get_by_label("7 of 7");
}

#[test]
fn j_and_k_move_through_the_modules_and_the_workspace_follows() {
    let (_desk, mut harness) = shop_api();
    let module = |name: &str| Selection::Module(name.into());
    // At start no control holds focus, and the index takes the keys.
    assert!(
        harness
            .query_by(|node| node.is_focused())
            .is_none_or(|node| node.accesskit_node().role() == Role::Window)
    );

    harness.key_press(Key::J);
    harness.run();
    assert_eq!(harness.state().selection(), module("Billing"));
    harness.get_by_role_and_label(Role::Heading, "Billing");
    harness.get_by_label("Modules/Billing");
    harness.get_by_label("Module state");
    harness.get_by_label("On");

    harness.key_press(Key::ArrowDown);
    harness.key_press(Key::J);
    harness.run();
    assert_eq!(harness.state().selection(), module("Checkout"));

    harness.key_press(Key::K);
    harness.run();
    assert_eq!(harness.state().selection(), module("Catalog"));

    harness.key_press(Key::End);
    harness.run();
    assert_eq!(harness.state().selection(), module("Users"));
    // The last row stays the last row.
    harness.key_press(Key::J);
    harness.run();
    assert_eq!(harness.state().selection(), module("Users"));

    harness.key_press(Key::Home);
    harness.run();
    assert_eq!(harness.state().selection(), Selection::All);
    harness.key_press(Key::ArrowUp);
    harness.run();
    assert_eq!(harness.state().selection(), Selection::All);
}

#[test]
fn the_digits_open_the_tabs_and_the_tab_is_kept_while_moving() {
    let (_desk, mut harness) = shop_api();

    for (key, tab) in [
        (Key::Num2, Tab::Boundary),
        (Key::Num3, Tab::Generate),
        (Key::Num4, Tab::Actions),
        (Key::Num5, Tab::Metrics),
        (Key::Num1, Tab::Summary),
    ] {
        harness.key_press(key);
        harness.run();
        assert_eq!(harness.state().tab(), tab);
    }

    // Every tab is always there, none is disabled, and a click opens it.
    assert_eq!(harness.get_all_by_role(Role::Tab).count(), 5);
    harness.get_by_role_and_label(Role::Tab, "Metrics").click();
    harness.run();
    assert_eq!(harness.state().tab(), Tab::Metrics);

    harness.key_press(Key::Num3);
    harness.key_press(Key::J);
    harness.run();
    assert_eq!(harness.state().tab(), Tab::Generate);
    assert_eq!(
        harness.state().selection(),
        Selection::Module("Billing".into())
    );
}

#[test]
fn a_module_that_is_turned_off_says_so() {
    let desk = Desk::new();
    let root = desk.app("shop-api");
    common::turn_off(&root, "Notifications");
    desk.knows(&[(&root, "SA")]);
    let mut harness = desk.start();

    harness.get_by_label("6 of 7 on");
    harness
        .get_by_role_and_label(Role::ListBoxOption, "Notifications")
        .click();
    harness.run();
    assert_eq!(
        harness.state().selection(),
        Selection::Module("Notifications".into())
    );
    harness.get_by_role_and_label(Role::Heading, "Notifications");
    harness.get_by_label("Module state");
    harness.get_by_label("Off");
}

#[test]
fn two_folders_with_one_module_name_each_get_a_row() {
    let desk = Desk::new();
    let root = desk.app("shop-api");
    // A copy of a module that is not renamed yet carries the name, and so the code, of
    // the module it copies.
    common::copy_dir(&root.join("Modules/Catalog"), &root.join("Modules/Copy"));
    desk.knows(&[(&root, "SA")]);
    let mut settings = desk.saved();
    settings.apps[0]
        .codes
        .insert("Catalog".to_owned(), "CTL".to_owned());
    settings.save(&desk.settings_path()).unwrap();
    // The harness panics on a glyph it cannot draw, such as the one of egui's warning
    // that two rows share an id.
    let mut harness = desk.start();
    harness.run();
    assert_eq!(
        harness
            .query_all_by_role_and_label(Role::ListBoxOption, "Catalog")
            .count(),
        2
    );
}

#[test]
fn the_window_controls_are_drawn_only_where_mortise_draws_the_frame() {
    let (_desk, custom) = shop_api();
    for name in ["Minimise", "Maximise", "Close"] {
        custom.get_by_role_and_label(Role::Button, name);
    }

    let mut desk = Desk::new();
    desk.chrome = Chrome::Mac;
    let root = desk.app("shop-api");
    desk.knows(&[(&root, "SA")]);
    let mac = desk.start();
    for name in ["Minimise", "Maximise", "Close"] {
        assert!(
            mac.query_by_role_and_label(Role::Button, name).is_none(),
            "{name}"
        );
    }
}

#[test]
fn an_app_whose_folder_is_gone_says_why() {
    let desk = Desk::new();
    let root = desk.path().join("shop-api");
    desk.knows(&[(&root, "SA")]);
    let harness = desk.start();
    harness.get_by_role_and_label(Role::Heading, "shop-api cannot be read");
    harness.get_by_label_contains("The folder has no artisan file");
}

#[test]
fn the_summary_shows_the_stats_strip_and_the_coverage_by_module() {
    let (_desk, harness) = shop_api();
    // The second line of a row is part of the row, so it is read from the summary instead.
    harness.get_by_label("Lines of PHP");
    harness.get_by_label("861");
    harness.get_by_label("Test coverage");
    harness.get_by_label("68%");
    harness.get_by_role_and_label(Role::Heading, "Coverage by module");
    harness.get_by_label("18 tests");
    harness.get_by_label("88%");
    harness.get_by_label("39%");
}

#[test]
fn the_table_of_modules_sorts_and_a_row_selects_its_module() {
    let (_desk, mut harness) = shop_api();
    let order =
        |harness: &egui_kittest::Harness<'static, mortise_app::app::MortiseApp>| -> Vec<String> {
            harness
                .get_all_by_role(Role::Row)
                .filter_map(|row| row.accesskit_node().label())
                .collect()
        };
    harness.get_by_label("sorted by name");
    assert_eq!(order(&harness)[0], "Billing");

    // A number column starts with the highest.
    harness
        .get_by_role_and_label(Role::ColumnHeader, "Coverage")
        .click();
    harness.run();
    harness.get_by_label("sorted by coverage, highest first");
    assert_eq!(
        order(&harness),
        [
            "Users",
            "Billing",
            "Catalog",
            "Inventory",
            "Shipping",
            "Checkout",
            "Notifications"
        ]
    );
    // Again reverses.
    harness
        .get_by_role_and_label(Role::ColumnHeader, "Coverage")
        .click();
    harness.run();
    assert_eq!(order(&harness)[0], "Notifications");

    harness
        .get_by_role_and_label(Role::ColumnHeader, "Lines")
        .click();
    harness.run();
    assert_eq!(order(&harness)[0], "Checkout");

    // The baseline is read. No report is named, so there is no column of errors.
    assert!(
        harness
            .query_by_role_and_label(Role::ColumnHeader, "Errors")
            .is_none()
    );
    harness
        .get_by_role_and_label(Role::ColumnHeader, "Baseline")
        .click();
    harness.run();
    assert_eq!(order(&harness)[..2], ["Users", "Billing"]);
    // A column that gives way in a narrow workspace sorts no more.
    let size = harness.ctx.content_rect().size();
    harness.set_size(eframe::egui::vec2(700.0, size.y));
    harness.run();
    assert!(
        harness
            .query_by_role_and_label(Role::ColumnHeader, "Baseline")
            .is_none()
    );
    harness.get_by_label("sorted by name");
    harness.set_size(size);
    harness.run();

    harness.get_by_role_and_label(Role::Row, "Checkout").click();
    harness.run();
    assert_eq!(
        harness.state().selection(),
        Selection::Module("Checkout".into())
    );
    harness.get_by_role_and_label(Role::Heading, "Files by kind");
    harness.get_by_label("20 files, 212 lines");
    harness.get_by_label("Listeners");
    harness.get_by_label("Git churn");
    harness.get_by_label("not a repository");
    harness.get_by_label("54%");
    harness.get_by_label("Baseline entries");
    assert!(harness.query_by_label("PHPStan errors").is_none());
}

#[test]
fn the_report_that_mortise_json_names_gives_the_errors_and_a_broken_baseline_a_note() {
    let desk = Desk::new();
    let root = desk.app("shop-api");
    std::fs::write(
        root.join("mortise.json"),
        r#"{ "phpstan": { "report": "build/phpstan.json" } }"#,
    )
    .unwrap();
    std::fs::write(root.join("phpstan-baseline.neon"), "parameters: [").unwrap();
    desk.knows(&[(&root, "SA")]);
    let mut harness = desk.start();

    harness.get_by_label_contains("The PHPStan baseline phpstan-baseline.neon cannot be read");
    assert!(
        harness
            .query_by_role_and_label(Role::ColumnHeader, "Baseline")
            .is_none()
    );
    harness
        .get_by_role_and_label(Role::ColumnHeader, "Errors")
        .click();
    harness.run();
    let rows: Vec<String> = harness
        .get_all_by_role(Role::Row)
        .filter_map(|row| row.accesskit_node().label())
        .collect();
    assert_eq!(rows[..2], ["Billing", "Catalog"]);

    harness.get_by_role_and_label(Role::Row, "Billing").click();
    harness.run();
    harness.get_by_label("PHPStan errors");
    harness.get_by_label_contains("The PHPStan baseline phpstan-baseline.neon cannot be read");

    // Without the report, the column is gone and the table sorts by name again.
    harness
        .get_by_role_and_label(Role::ListBoxOption, "All modules")
        .click();
    harness.run();
    harness.get_by_label("sorted by errors, highest first");
    wait_until(&mut harness, "the watcher is in place", |app| {
        app.is_watching()
    });
    std::fs::write(root.join("mortise.json"), "{}").unwrap();
    wait_until(&mut harness, "the report is gone", |app| {
        app.app().is_some_and(|app| {
            app.modules
                .iter()
                .all(|module| module.static_analysis.is_none())
        })
    });
    harness.get_by_label("sorted by name");
}

#[test]
fn the_filter_narrows_the_index_and_esc_clears_it_then_leaves() {
    let (_desk, mut harness) = shop_api();
    let rows =
        |harness: &egui_kittest::Harness<'static, mortise_app::app::MortiseApp>| -> Vec<String> {
            harness
                .get_all_by_role(Role::ListBoxOption)
                .filter_map(|row| row.accesskit_node().label())
                .skip(1) // the tile on the rail
                .collect()
        };

    // The slash moves focus into the filter.
    harness.key_press(Key::Slash);
    harness.run();
    let field = harness.get_by_role_and_label(Role::TextInput, "Filter modules");
    assert!(field.is_focused());

    // Letters match the name or the code; "All modules" stays; the first match is selected.
    field.type_text("ch");
    harness.run();
    assert_eq!(rows(&harness), ["All modules", "Checkout"]);
    harness.get_by_label("1 of 7 modules");
    assert_eq!(
        harness.state().selection(),
        Selection::Module("Checkout".into())
    );

    // While typing, single keys are letters, not commands.
    assert_eq!(harness.state().tab(), Tab::Summary);
    harness
        .get_by_role_and_label(Role::TextInput, "Filter modules")
        .type_text("1");
    harness.run();
    assert_eq!(harness.state().tab(), Tab::Summary);
    harness.get_by_label("No module matches \"ch1\". Press Esc to clear the filter.");
    harness.get_by_label("0 of 7 modules");

    // Esc clears the text first and leaves the field second.
    harness.key_press(Key::Escape);
    harness.run();
    assert_eq!(rows(&harness).len(), 8);
    assert!(
        harness
            .get_by_role_and_label(Role::TextInput, "Filter modules")
            .is_focused()
    );
    harness.key_press(Key::Escape);
    harness.run();
    assert!(
        !harness
            .get_by_role_and_label(Role::TextInput, "Filter modules")
            .is_focused()
    );

    // The code matches too, and J and K move through what the filter leaves.
    harness.key_press_modifiers(eframe::egui::Modifiers::COMMAND, Key::F);
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, "Filter modules")
        .type_text("in");
    harness.run();
    assert_eq!(
        rows(&harness),
        ["All modules", "Billing", "Inventory", "Shipping"]
    );
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(
        harness.state().selection(),
        Selection::Module("Billing".into())
    );
    harness.key_press(Key::J);
    harness.key_press(Key::J);
    harness.key_press(Key::J);
    harness.run();
    assert_eq!(
        harness.state().selection(),
        Selection::Module("Shipping".into())
    );
}

#[test]
fn ctrl_b_collapses_the_index_to_its_strip_and_opens_it_again() {
    let (_desk, mut harness) = shop_api();
    harness.get_by_label("Sorted: by name");

    harness.key_press_modifiers(eframe::egui::Modifiers::COMMAND, Key::B);
    harness.run();
    assert!(harness.query_by_label("Sorted: by name").is_none());
    assert!(
        harness
            .query_by_role_and_label(Role::TextInput, "Filter modules")
            .is_none()
    );
    // The rows are still there, and J and K still work.
    harness.key_press(Key::J);
    harness.run();
    assert_eq!(
        harness.state().selection(),
        Selection::Module("Billing".into())
    );
    harness.get_by_role_and_label(Role::ListBoxOption, "Checkout");

    harness.key_press_modifiers(eframe::egui::Modifiers::COMMAND, Key::B);
    harness.run();
    harness.get_by_label("Sorted: by name");
}
