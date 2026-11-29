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

/// The app folder of the machine that made the reports, which the user names, such as
/// `/var/www/html` in a container. It names a folder of another machine, so it is kept as
/// text and never looked for on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportRoot {
    /// `/`, a drive such as `c:`, or a share such as `//server/share`.
    anchor: String,
    parts: Vec<String>,
}

impl ReportRoot {
    /// The folder in `text`, with `/` or `\` between the parts. `None` when it is relative:
    /// the paths of a report are absolute.
    pub fn parse(text: &str) -> Option<Self> {
        let (anchor, parts) = split(text);
        (!anchor.is_empty()).then_some(Self { anchor, parts })
    }

    /// The path of `path`, a file as a report names it, from the app folder, with `/`
    /// between the parts. `.` and `..` are resolved by name, and a `..` never leaves the
    /// drive, the share or `/`. A relative path is from this folder. `None` when the file
    /// is not under this folder.
    pub(crate) fn path_in_app(&self, path: &str) -> Option<String> {
        let (anchor, parts) = split(path);
        let parts = if anchor.is_empty() {
            let mut full = self.parts.clone();
            for part in &parts {
                step(&mut full, part, true);
            }
            full
        } else if anchor == self.anchor {
            parts
        } else {
            return None;
        };
        Some(parts.strip_prefix(&self.parts[..])?.join("/"))
    }
}

/// The anchor and the parts of `path`, with `/` or `\` between the parts, and `.` and `..`
/// resolved by name. The anchor is `/`, a drive such as `c:`, a share such as
/// `//server/share`, or empty for a relative path. A drive and a share are in lower case,
/// as Windows compares them.
fn split(path: &str) -> (String, Vec<String>) {
    let path = path.replace('\\', "/");
    let (anchor, rest) = if let Some(unc) = path.strip_prefix("//") {
        let mut names = unc.splitn(3, '/');
        let (server, share) = (names.next().unwrap_or(""), names.next().unwrap_or(""));
        (
            format!("//{server}/{share}").to_lowercase(),
            names.next().unwrap_or(""),
        )
    } else if let Some(rest) = path.strip_prefix('/') {
        ("/".to_owned(), rest)
    } else if path.as_bytes().get(1) == Some(&b':') && path.as_bytes()[0].is_ascii_alphabetic() {
        (path[..2].to_ascii_lowercase(), &path[2..])
    } else {
        (String::new(), path.as_str())
    };
    let mut parts = Vec::new();
    for part in rest.split('/') {
        step(&mut parts, part, !anchor.is_empty());
    }
    (anchor, parts)
}

/// Adds `part` to `parts`. A `..` removes the last part. With nothing to remove, it is
/// dropped after an anchor and kept in a relative path.
fn step(parts: &mut Vec<String>, part: &str, anchored: bool) {
    match part {
        "" | "." => {}
        ".." if parts.last().is_some_and(|last| last != "..") => {
            parts.pop();
        }
        ".." if anchored => {}
        part => parts.push(part.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::{ReportRoot, in_folder};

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
            // `..` stops at `/`.
            "/../repo/shop/Modules/Billing/app/Invoice.php",
            // A relative path is from the root.
            "Modules/Billing/app/Invoice.php",
            "../shop/Modules/Billing/app/Invoice.php",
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
            "../../Modules/Billing/app/Invoice.php",
            // `..` is resolved before the folder is compared.
            "/repo/shop/Modules/Billing/../Other/X.php",
            // A share or a drive is not `/`.
            "//repo/shop/Modules/Billing/X.php",
            "C:/repo/shop/Modules/Billing/X.php",
        ] {
            assert!(!billing(outside), "{outside}");
        }
        assert_eq!(
            root.path_in_app("/repo/shop/Modules/Billing/../Other/X.php")
                .as_deref(),
            Some("Modules/Other/X.php")
        );

        // A report made on Windows, and the root given with `\`. The drive and the share
        // keep their place, and their case does not count.
        let drive = ReportRoot::parse(r"C:\code\shop").unwrap();
        let file = "Modules/Billing/app/Invoice.php";
        assert_eq!(
            drive
                .path_in_app(&format!("c:/code/shop/{file}"))
                .as_deref(),
            Some(file)
        );
        assert_eq!(drive.path_in_app(&format!("D:/../code/shop/{file}")), None);
        assert_eq!(
            drive
                .path_in_app(&format!("C:/../code/shop/{file}"))
                .as_deref(),
            Some(file)
        );
        let share = ReportRoot::parse(r"\\Server\share\shop").unwrap();
        assert_eq!(
            share
                .path_in_app(&format!("//server/share/shop/{file}"))
                .as_deref(),
            Some(file)
        );
        assert_eq!(
            share.path_in_app(&format!("/server/share/shop/{file}")),
            None
        );
        assert_eq!(
            share.path_in_app(&format!("//server/share/../other/shop/{file}")),
            None
        );
        // The root `/`.
        let top = ReportRoot::parse("/").unwrap();
        assert_eq!(top.path_in_app(&format!("/{file}")).as_deref(), Some(file));
        // A relative root names no folder of the machine.
        assert_eq!(ReportRoot::parse("."), None);
        assert_eq!(ReportRoot::parse("shop"), None);
    }
}
