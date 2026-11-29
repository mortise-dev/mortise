//! Reading the modules of an app: each module, its layout, its kinds of file,
//! its Composer version, its coverage, its test durations, its Git churn and its code.

pub(crate) mod clover;
pub(crate) mod code;
pub(crate) mod composer;
pub(crate) mod git;
pub(crate) mod junit;
pub(crate) mod kind;
pub(crate) mod layout;
pub(crate) mod module;
pub(crate) mod phpstan;
pub(crate) mod target;

use std::borrow::Cow;

/// True when `path`, a file as a report names it with `/` between the parts, is in
/// `folder`, a module's folder relative to the app. One rule for every report that names
/// files.
///
/// `root` is the app folder of the machine that made the report, as [`report_root`] gives
/// it, when the user names it. The path then counts only when it starts with `folder` from
/// `root`, after `.` and `..` are resolved by name. A relative path starts at the app folder.
///
/// Without `root`, the folder of the machine is not known: it can be a container. The
/// folder is then looked for inside the path: at its start, or after any `/`.
pub(crate) fn in_folder(path: &str, folder: &str, root: Option<&str>) -> bool {
    let starts = |path: &str, at: usize| {
        path[at..].starts_with(folder) && path[at + folder.len()..].starts_with('/')
    };
    match root {
        Some(root) => from_root(path, root).is_some_and(|path| starts(&path, 0)),
        None => {
            starts(path, 0)
                || path
                    .match_indices(folder)
                    .any(|(at, _)| path[..at].ends_with('/') && starts(path, at))
        }
    }
}

/// The app folder of the machine that made a report, as the user names it, in the form
/// [`in_folder`] compares: `/` between the parts, `.` and `..` resolved by name.
pub(crate) fn report_root(given: &str) -> String {
    resolved(&given.replace('\\', "/")).into_owned()
}

/// `path`, a file as a report names it, from `root`, which [`report_root`] gave, after `.`
/// and `..` are resolved by name. A relative path is from the app folder already. `None`
/// when the path is absolute and not under `root`.
pub(crate) fn from_root<'a>(path: &'a str, root: &str) -> Option<Cow<'a, str>> {
    fn rest<'p>(path: &'p str, root: &str) -> Option<&'p str> {
        // `/var/www/x` or `C:/code/x`.
        let absolute = path.starts_with('/')
            || path
                .split('/')
                .next()
                .is_some_and(|first| first.len() == 2 && first.ends_with(':'));
        if !absolute {
            return Some(path);
        }
        let rest = path.strip_prefix(root)?;
        if root.ends_with('/') {
            Some(rest)
        } else {
            rest.strip_prefix('/')
        }
    }
    match resolved(path) {
        Cow::Borrowed(path) => rest(path, root).map(Cow::Borrowed),
        Cow::Owned(path) => rest(&path, root).map(|rest| Cow::Owned(rest.to_owned())),
    }
}

/// `path` with `.`, `..` and empty parts resolved by name. A path that starts with `/`
/// keeps it. A `..` at the start stays, so it matches no folder below the start.
fn resolved(path: &str) -> Cow<'_, str> {
    let parts = || path.split('/').enumerate();
    if !parts().any(|(at, part)| matches!(part, "." | "..") || (part.is_empty() && at > 0)) {
        return Cow::Borrowed(path);
    }
    let mut kept: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if kept.last().is_some_and(|last| *last != "..") => {
                kept.pop();
            }
            part => kept.push(part),
        }
    }
    let start = if path.starts_with('/') { "/" } else { "" };
    Cow::Owned(format!("{start}{}", kept.join("/")))
}

#[cfg(test)]
mod tests {
    use super::{in_folder, report_root};

    #[test]
    fn a_folder_is_found_at_the_start_of_a_path_or_after_a_slash() {
        let folder = "Modules/Billing";
        for inside in [
            "Modules/Billing/app/Invoice.php",
            "/var/www/html/Modules/Billing/app/Invoice.php",
            "C:/code/shop/Modules/Billing/app/Invoice.php",
            // The second place counts when the first is only the start of a name.
            "/ci/MyModules/Billing/Modules/Billing/Invoice.php",
        ] {
            assert!(in_folder(inside, folder, None), "{inside}");
        }
        for outside in [
            "/var/www/html/Modules/BillingMore/app/Invoice.php",
            "/var/www/html/MyModules/Billing/app/Invoice.php",
            "/var/www/html/Modules/Billing",
            "/var/www/html/app/Invoice.php",
        ] {
            assert!(!in_folder(outside, folder, None), "{outside}");
        }
    }

    #[test]
    fn with_the_root_of_the_report_a_path_counts_only_from_that_root() {
        let root = report_root("/repo/shop/");
        let billing = |path: &str| in_folder(path, "Modules/Billing", Some(&root));
        for inside in [
            "/repo/shop/Modules/Billing/app/Invoice.php",
            "/repo/shop/./Modules/Billing//app/Invoice.php",
            "/repo/shop/Modules/Other/../Billing/app/Invoice.php",
            // A relative path is from the app folder.
            "Modules/Billing/app/Invoice.php",
        ] {
            assert!(billing(inside), "{inside}");
        }
        for outside in [
            // A folder of the same name deeper in another path.
            "/repo/shop/vendor/acme/Modules/Billing/X.php",
            "vendor/acme/Modules/Billing/X.php",
            // A file under two module folders counts for the first only.
            "/repo/shop/Modules/Users/tests/Modules/Billing/Fake.php",
            // Another app in the same report.
            "/repo/other-app/Modules/Billing/app/Invoice.php",
            "/repo/shopping/Modules/Billing/app/Invoice.php",
            // `..` is resolved before the folder is compared.
            "/repo/shop/Modules/Billing/../Other/X.php",
            "../shop/Modules/Billing/app/Invoice.php",
        ] {
            assert!(!billing(outside), "{outside}");
        }
        assert!(in_folder(
            "/repo/shop/Modules/Billing/../Other/X.php",
            "Modules/Other",
            Some(&root)
        ));
        // A report made on Windows, and the root given with `\`.
        let windows = report_root(r"C:\code\shop");
        assert!(in_folder(
            "C:/code/shop/Modules/Billing/app/Invoice.php",
            "Modules/Billing",
            Some(&windows)
        ));
        // The root `/`.
        assert!(in_folder(
            "/Modules/Billing/app/Invoice.php",
            "Modules/Billing",
            Some(&report_root("/"))
        ));
    }
}
