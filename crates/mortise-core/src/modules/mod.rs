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
/// `folder`, a module's folder relative to the app. A report has the paths of the machine
/// that made it, which can be a container, so the folder is looked for inside the path:
/// at its start, or after any `/`. One rule for every report that names files.
pub(crate) fn in_folder(path: &str, folder: &str) -> bool {
    let ends_at = |end: usize| path[end..].starts_with('/');
    (path.starts_with(folder) && ends_at(folder.len()))
        || path
            .match_indices(folder)
            .any(|(at, _)| path[..at].ends_with('/') && ends_at(at + folder.len()))
}

#[cfg(test)]
mod tests {
    use super::in_folder;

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
            assert!(in_folder(inside, folder), "{inside}");
        }
        for outside in [
            "/var/www/html/Modules/BillingMore/app/Invoice.php",
            "/var/www/html/MyModules/Billing/app/Invoice.php",
            "/var/www/html/Modules/Billing",
            "/var/www/html/app/Invoice.php",
        ] {
            assert!(!in_folder(outside, folder), "{outside}");
        }
    }
}
