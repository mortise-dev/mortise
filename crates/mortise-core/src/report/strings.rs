//! Text of the findings as `mortise check` prints them and the window copies them
//! (section 10 of the specification). The specification draws no command line, so none
//! of this text is in the spec. The sentences follow those of the Findings list.

use crate::Severity;

pub(super) fn severity(severity: Severity) -> &'static str {
    match severity {
        Severity::Problem => "problem",
        Severity::Warning => "warning",
    }
}

/// `2 problems, 1 warning. 7 modules checked against 2 rules and 4 checks.`
pub(super) fn summary(
    problems: usize,
    warnings: usize,
    modules: usize,
    rules: usize,
    checks: usize,
) -> String {
    let checked = format!(
        "{} checked against {} and {}.",
        count(modules, "module", "modules"),
        count(rules, "rule", "rules"),
        count(checks, "check", "checks")
    );
    if problems + warnings == 0 {
        format!("No findings. {checked}")
    } else {
        format!(
            "{}, {}. {checked}",
            count(problems, "problem", "problems"),
            count(warnings, "warning", "warnings")
        )
    }
}

/// `Checkout and Shipping use each other. 2 files in Checkout, 4 files in Shipping.`
pub(super) fn circle(files: &[(String, usize)]) -> String {
    let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
    let head = match names.as_slice() {
        [a, b] => format!("{a} and {b} use each other"),
        names => format!("{} use each other in a circle", list_of(names)),
    };
    let counts: Vec<String> = files
        .iter()
        .map(|(name, n)| format!("{} in {name}", count(*n, "file", "files")))
        .collect();
    format!("{head}. {}.", counts.join(", "))
}

/// `Checkout reads Modules\Billing\Models\Invoice directly. Billing offers Contracts and Events.`
/// For a module with an accepted public surface: `... Billing offers its accepted public surface.`
pub(super) fn reads_internals(
    module: &str,
    of: &str,
    classes: &[&str],
    public: &[String],
    accepted: bool,
) -> String {
    let offers = if accepted {
        "its accepted public surface".to_owned()
    } else {
        let public: Vec<&str> = public.iter().map(String::as_str).collect();
        list_of(&public)
    };
    format!(
        "{module} reads {} directly. {of} offers {offers}.",
        list_of(classes)
    )
}

/// Not in the spec. `Audit uses Billing. mortise.json lets Audit use no module.`
/// With a list: `... lets History use Audit and Billing only.`
pub(super) fn outside_allowed_use(module: &str, of: &str, list: &[String]) -> String {
    let may = if list.is_empty() {
        "no module".to_owned()
    } else {
        let list: Vec<&str> = list.iter().map(String::as_str).collect();
        format!("{} only", list_of(&list))
    };
    format!("{module} uses {of}. mortise.json lets {module} use {may}.")
}

/// Not in the spec. `Checkout reads orders, a table that Billing creates.`
/// With more: `Checkout reads invoices and orders, tables that Billing creates.`
pub(super) fn reads_tables(module: &str, of: &str, tables: &[&str]) -> String {
    let what = if tables.len() == 1 {
        "a table"
    } else {
        "tables"
    };
    format!(
        "{module} reads {}, {what} that {of} creates.",
        list_of(tables)
    )
}

/// `mortise.json names Reports in allowed-use, and the app has no module of that name.
/// Correct the name in mortise.json.`
pub(super) fn unknown_allowed_module(entry: &str) -> String {
    format!(
        "mortise.json names {entry} in allowed-use, and the app has no module of that name. \
         Correct the name in mortise.json."
    )
}

pub(super) fn invalid_manifest(module: &str, message: &str) -> String {
    format!("The module.json of {module} is not valid JSON: {message}.")
}

pub(super) fn no_manifest_name(module: &str) -> String {
    format!("The module.json of {module} has no name. The package needs one.")
}

/// `Modules/Blog and Modules/BlogCopy carry the module name Blog. The package loads only one
/// of them. Give each a name of its own in its module.json.`
pub(super) fn shared_module_name(module: &str, folders: &[String]) -> String {
    let folders: Vec<&str> = folders.iter().map(String::as_str).collect();
    format!(
        "{} carry the module name {module}. The package loads only one of them. \
         Give each a name of its own in its module.json.",
        list_of(&folders)
    )
}

/// `Blog declares the namespace Modules\Blogs. Its folder is Modules/Blog.`
pub(super) fn namespace_mismatch(module: &str, namespace: &str, folder: &str) -> String {
    format!("{module} declares the namespace {namespace}. Its folder is {folder}.")
}

/// `modules_statuses.json lists Legacy, which has no folder.`
pub(super) fn stale_status(entry: &str, file: &str) -> String {
    format!("{file} lists {entry}, which has no folder.")
}

/// `Notifications is 39% covered. The limit is 50%.`
pub(super) fn low_coverage(module: &str, percent: u8, limit: u8) -> String {
    format!("{module} is {percent}% covered. The limit is {limit}%.")
}

/// `Checkout lacks 2 keys and 1 file in fr.`
pub(super) fn missing_translations(
    module: &str,
    locale: &str,
    keys: usize,
    files: usize,
) -> String {
    let what: Vec<String> = [(keys, "key", "keys"), (files, "file", "files")]
        .into_iter()
        .filter(|(n, _, _)| *n > 0)
        .map(|(n, one, many)| count(n, one, many))
        .collect();
    let what: Vec<&str> = what.iter().map(String::as_str).collect();
    format!("{module} lacks {} in {locale}.", list_of(&what))
}

fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

fn list_of(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}
