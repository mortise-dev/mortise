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

use std::path::Path;

use crate::app::{lexical, shown};

/// True when `path`, a file as a report names it with `/` between the parts, is in
/// `folder`, a module's folder relative to the app. One rule for every report that names
/// files.
///
/// `from_app` says that `path` is the path from the app folder that [`ReportRoot::path_in_app`]
/// gave. It then counts only when it starts with `folder`.
///
/// Otherwise the app folder of the machine that made the report is not known: it can be a
/// container. The folder is then looked for inside the path: at its start, or after any `/`.
pub(crate) fn in_folder(path: &str, folder: &str, from_app: bool) -> bool {
    let starts =
        |at: usize| path[at..].starts_with(folder) && path[at + folder.len()..].starts_with('/');
    starts(0)
        || !from_app
            && path
                .match_indices(folder)
                .any(|(at, _)| path[..at].ends_with('/') && starts(at))
}

/// The folder of the module in `dir` as [`in_folder`] takes it: relative to the app in
/// `root`, else whole. With `from_app`, a module outside the app folder has none, since a
/// path from the app folder never reaches it.
pub(crate) fn report_folder(root: &Path, dir: &Path, from_app: bool) -> Option<String> {
    (!from_app || lexical(dir).starts_with(lexical(root))).then(|| shown(root, dir))
}

/// The app folder of the machine that made the reports, which the user names: an absolute
/// Unix folder, such as `/var/www/html` in a Linux container. It names a folder of another
/// machine, so it is kept as text and never looked for on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportRoot {
    parts: Vec<String>,
}

impl ReportRoot {
    /// The folder in `text`. `None` when it does not start with `/`.
    pub fn parse(text: &str) -> Option<Self> {
        let parts = absolute(text)?;
        Some(Self { parts })
    }

    /// The path of `path`, a file as a report names it, from the app folder, with `/`
    /// between the parts. `None` when `path` is no absolute Unix path or is not under this
    /// folder.
    pub(crate) fn path_in_app(&self, path: &str) -> Option<String> {
        Some(absolute(path)?.strip_prefix(&self.parts[..])?.join("/"))
    }
}

/// The parts of `path` when it starts with `/`, with `.`, `..` and empty parts resolved by
/// name, so several `/` at the start count as one. A `..` at `/` stays at `/`.
fn absolute(path: &str) -> Option<Vec<String>> {
    let mut parts: Vec<String> = Vec::new();
    for part in path.strip_prefix('/')?.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part.to_owned()),
        }
    }
    Some(parts)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{ReportRoot, in_folder, report_folder};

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
            assert!(in_folder(inside, folder, false), "{inside}");
        }
        for outside in [
            "/var/www/html/Modules/BillingMore/app/Invoice.php",
            "/var/www/html/MyModules/Billing/app/Invoice.php",
            "/var/www/html/Modules/Billing",
            "/var/www/html/app/Invoice.php",
        ] {
            assert!(!in_folder(outside, folder, false), "{outside}");
        }
    }

    #[test]
    fn from_the_root_of_the_report_a_path_counts_only_under_it() {
        let root = ReportRoot::parse("/repo/shop/").unwrap();
        let billing = |path: &str| {
            root.path_in_app(path)
                .is_some_and(|path| in_folder(&path, "Modules/Billing", true))
        };
        for inside in [
            "/repo/shop/Modules/Billing/app/Invoice.php",
            "/repo/shop/./Modules/Billing//app/Invoice.php",
            "/repo/shop/Modules/Other/../Billing/app/Invoice.php",
            // Several `/` at the start count as one, and `..` stops at `/`.
            "///repo/shop/Modules/Billing/app/Invoice.php",
            "/../repo/shop/Modules/Billing/app/Invoice.php",
        ] {
            assert!(billing(inside), "{inside}");
        }
        for outside in [
            // A folder of the same name deeper in another path.
            "/repo/shop/vendor/acme/Modules/Billing/X.php",
            // A file under two module folders counts for the first only.
            "/repo/shop/Modules/Users/tests/Modules/Billing/Fake.php",
            // Another app in the same report.
            "/repo/other-app/Modules/Billing/app/Invoice.php",
            "/repo/shopping/Modules/Billing/app/Invoice.php",
            // `..` is resolved before the folder is compared.
            "/repo/shop/Modules/Billing/../Other/X.php",
            // A path that is no absolute Unix path counts nowhere.
            "Modules/Billing/app/Invoice.php",
            "C:/repo/shop/Modules/Billing/X.php",
        ] {
            assert!(!billing(outside), "{outside}");
        }
        assert_eq!(
            root.path_in_app("/repo/shop/Modules/Billing/../Other/X.php")
                .as_deref(),
            Some("Modules/Other/X.php")
        );
        // The root `/`, and roots that are no absolute Unix folder.
        let top = ReportRoot::parse("//").unwrap();
        assert_eq!(top.path_in_app("/a/b.php").as_deref(), Some("a/b.php"));
        for wrong in [".", "shop", r"C:\code\shop", "C:/code/shop", ""] {
            assert_eq!(ReportRoot::parse(wrong), None, "{wrong}");
        }
        // With the root, a module outside the app folder gets no file: a path from the app
        // folder such as `D:/shared/Billing/A.php` must not reach `D:/shared/Billing`.
        let (app, outside) = (Path::new("/app"), Path::new("/shared/Billing"));
        assert_eq!(report_folder(app, outside, true), None);
        assert_eq!(
            report_folder(app, outside, false).as_deref(),
            Some("/shared/Billing")
        );
        assert_eq!(
            report_folder(app, &app.join("Modules/Billing"), true).as_deref(),
            Some("Modules/Billing")
        );
    }
}
