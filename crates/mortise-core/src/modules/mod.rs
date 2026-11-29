//! Reading the modules of an app: each module, its layout, its kinds of file,
//! its Composer version, its coverage, its Git churn and its code.

pub(crate) mod clover;
pub(crate) mod code;
pub(crate) mod composer;
pub(crate) mod git;
pub(crate) mod kind;
pub(crate) mod layout;
pub(crate) mod module;
pub(crate) mod phpstan;
pub(crate) mod target;

/// True when `path`, a file as a report of another machine names it with `/` between
/// the parts, is in `folder`, a module's folder relative to the app. The report has the
/// paths of the machine that made it, which can be a container, so only the part from
/// the folder on is compared.
pub(crate) fn in_folder(path: &str, folder: &str) -> bool {
    path.contains(&format!("/{folder}/")) || path.starts_with(&format!("{folder}/"))
}
