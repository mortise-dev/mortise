//! Interface text of the Boundary tab (section 10 of the specification).

pub const SELECTED: &str = "Selected";
pub const ALL_LINKS: &str = "All links";
pub const PROBLEMS_ONLY: &str = "Problems only";
pub const LINKS_THAT_BREAK: &str = "Links that break a rule";
pub const RULE_FAIL_CI: &str = "Fail CI when a rule breaks";
pub const RULES_KEPT: &str = "kept in mortise.json in the app folder";
pub const GRAPH_CAPTION: &str = "Arrow points at the module that is used. A square with a cross marks a link that breaks a rule.";
pub const COPY_PATH: &str = "Copy path";
/// What a screen reader says for "Open in editor" under the files of a link.
pub const OPEN_FILE_IN_EDITOR: &str = "Open the selected file in the editor";

pub const COL_FILE: &str = "File";
pub const COL_LINE: &str = "Line";
pub const COL_READS: &str = "Reads";
pub const COL_FROM: &str = "From";
pub const COL_REFS: &str = "Refs";
pub const COL_STATE: &str = "State";
pub const CIRCULAR: &str = "Circular";
pub const FILTER_LINKS: &str = "Filter links";
/// The name of the folders field of the second rule, for a screen reader. Not in the spec.
pub const PUBLIC_FOLDERS: &str = "Folders that count as public";

/// The command that the button under the rules copies. Not in the spec.
pub const CHECK_COMMAND: &str = "mortise check";

/// The exit code of `mortise check` without flags, under the rules. Not in the spec.
/// `mortise check exits 1 in this folder: 4 problems, 1 warning.`
pub fn check_exits(exit: mortise_core::CheckExit, problems: usize, warnings: usize) -> String {
    let found = if problems + warnings == 0 {
        "no findings".to_owned()
    } else {
        format!(
            "{}, {}",
            crate::strings::problems(problems),
            crate::strings::warnings(warnings)
        )
    };
    let line = format!(
        "{CHECK_COMMAND} exits {} in this folder: {found}.",
        exit.code()
    );
    match exit {
        mortise_core::CheckExit::FailCiOff => format!("{line} Fail CI is off."),
        _ => line,
    }
}

/// `Used by, 2`
pub fn used_by_count(n: usize) -> String {
    format!("Used by, {n}")
}

/// `Uses, 4`
pub fn uses_count(n: usize) -> String {
    format!("Uses, {n}")
}

/// `Checkout reads Billing internals`
pub fn reads_internals(a: &str, b: &str) -> String {
    format!("{a} reads {b} internals")
}

/// Not in the spec. `Checkout reads Billing tables`
pub fn reads_tables(a: &str, b: &str) -> String {
    format!("{a} reads {b} tables")
}

/// Not in the spec: a note on the Boundary of either module.
/// `Checkout reads invoices and payments, tables that Billing creates.`
pub fn reads_tables_note(a: &str, b: &str, tables: &[String]) -> String {
    let what = if tables.len() == 1 {
        "a table"
    } else {
        "tables"
    };
    format!(
        "{a} reads {}, {what} that {b} creates.",
        crate::strings::list_of(tables)
    )
}

/// `3 of 6 files read internals`
pub fn files_read_internals(internal: usize, files_count: usize) -> String {
    format!(
        "{internal} of {} read internals",
        crate::strings::files(files_count as u64)
    )
}

/// `3 files read internals`
pub fn n_files_read_internals(internal: usize) -> String {
    if internal == 1 {
        "1 file reads internals".to_owned()
    } else {
        format!("{internal} files read internals")
    }
}

/// `Audit uses Billing outside its list`
pub fn outside_list(a: &str, b: &str) -> String {
    format!("{a} uses {b} outside its list")
}

/// `Outside its list, 2 files`
pub fn outside_list_files(files_count: usize) -> String {
    format!(
        "Outside its list, {}",
        crate::strings::files(files_count as u64)
    )
}

/// Not in the spec: the head of a link that breaks both rules.
/// `Outside its list, 6 files. 3 read internals.`
pub fn outside_list_and_internals(files_count: usize, internal: usize) -> String {
    let read = if internal == 1 { "reads" } else { "read" };
    format!(
        "{}. {internal} {read} internals.",
        outside_list_files(files_count)
    )
}

/// Not in the spec: the head of two modules that use each other, when one direction is
/// outside its list and files of the other read internals.
/// `Outside its list, 2 files. 2 files read internals.`
pub fn outside_list_and_files_read_internals(files_count: usize, internal: usize) -> String {
    format!(
        "{}. {}.",
        outside_list_files(files_count),
        n_files_read_internals(internal)
    )
}

/// Not in the spec: the tooltip of a neighbour in the graph of one module, the head of
/// the files of its link in one line. `Checkout uses Billing. Outside its list, 6 files. 3 read internals.`
pub fn neighbour_tip(title: &str, note: &str) -> String {
    let end = if note.ends_with('.') { "" } else { "." };
    format!("{title}. {note}{end}")
}

/// Not in the spec: a file outside the list of its module, in the description and tooltip of its row.
pub const ROW_OUTSIDE_LIST: &str = "Outside its list.";

/// Not in the spec: a file that reads internals, in the description and tooltip of its row.
pub const ROW_READS_INTERNALS: &str = "Reads internals.";

/// Not in the spec: the State of a link outside its list in the table of links.
pub const OUTSIDE_LIST: &str = "Outside its list";

/// `Rule: a module uses only the modules of its list. mortise.json lets Audit use no module.`
pub fn rule_of_allowed_use(module: &str, rules: &mortise_core::Rules) -> String {
    format!(
        "Rule: a module uses only the modules of its list. {}",
        crate::strings::lets_use(module, rules)
    )
}

/// `No module has a list yet. Write the lists in mortise.json, under allowed-use.`
pub const NO_LIST_YET: &str =
    "No module has a list yet. Write the lists in mortise.json, under allowed-use.";

/// `3 of 5 modules have a list in mortise.json. A module without one is not checked.`
pub fn lists_for(with_list: usize, total: usize) -> String {
    let have = if with_list == 1 { "has" } else { "have" };
    format!(
        "{with_list} of {} {have} a list in mortise.json. A module without one is not checked.",
        crate::strings::modules(total)
    )
}

/// `Circular, 6 files`
pub fn circular_files(files_count: usize) -> String {
    format!("Circular, {}", crate::strings::files(files_count as u64))
}

/// `9 links between 7 modules`
pub fn links_between(links: usize, modules_count: usize) -> String {
    let links = if links == 1 {
        "1 link".to_owned()
    } else {
        format!("{links} links")
    };
    format!("{links} between {}", crate::strings::modules(modules_count))
}

/// `214 links, 5 problems, 14 shown`
pub fn links_shown(links: usize, problem_count: usize, shown: usize) -> String {
    let links = if links == 1 {
        "1 link".to_owned()
    } else {
        format!("{links} links")
    };
    format!(
        "{links}, {}, {shown} shown",
        crate::strings::problems(problem_count)
    )
}

/// `12 more`
pub fn more(n: usize) -> String {
    format!("{n} more")
}

/// `Rules for shop-api`
pub fn rules_for(app: &str) -> String {
    format!("Rules for {app}")
}

/// `Accepted for 0 of 7 modules. For a module without one, these folders count:`
pub fn accepted_for(accepted: usize, total: usize) -> String {
    format!(
        "Accepted for {accepted} of {}. For a module without one, these folders count:",
        crate::strings::modules(total)
    )
}

/// `Rule: other modules use only a module's public surface. Billing has none yet, so the
/// folders Contracts and Events count.`
pub fn rule_of_link(module: &str, accepted: bool, rules: &mortise_core::Rules) -> String {
    public_surface_rule(module, "has", accepted, rules)
}

/// Not in the spec: the rule under the files of two modules that use each other while
/// the rule "No circular use" is off.
/// `Rule: other modules use only a module's public surface. Checkout and Shipping have
/// none yet, so the folders Contracts and Events count.`
pub fn rule_of_links(a: &str, b: &str, accepted: bool, rules: &mortise_core::Rules) -> String {
    public_surface_rule(&format!("{a} and {b}"), "have", accepted, rules)
}

fn public_surface_rule(
    modules: &str,
    has: &str,
    accepted: bool,
    rules: &mortise_core::Rules,
) -> String {
    if !rules.public_surface_only {
        // Not in the spec: the rule is turned off.
        return "The rule about a module's public surface is turned off for this app.".to_owned();
    }
    if accepted {
        // Not in the spec: a module with an accepted surface.
        return format!(
            "Rule: other modules use only a module's public surface. Where {modules} {has} an \
             accepted one, only what it lists counts."
        );
    }
    let folders = match rules.public_folders.as_slice() {
        [] => "no folders count".to_owned(),
        [one] => format!("the folder {one} counts"),
        [rest @ .., last] => format!("the folders {} and {last} count", rest.join(", ")),
    };
    format!(
        "Rule: other modules use only a module's public surface. {modules} {has} none yet, so {folders}."
    )
}

/// `Reported on Checkout, the side with fewer files to change.`
pub fn reported_on(module: &str) -> String {
    format!(
        "Reported on {module}, the side with fewer files to change. Every file in a circle is \
         marked: removing either direction ends it."
    )
}

/// Not in the spec: the footer of a link in a circle of three or more modules,
/// where removing one direction need not end the circle.
pub fn reported_on_in_circle(module: &str) -> String {
    format!(
        "Reported on {module}, the module of the circle with the fewest files to change. Every \
         file of a link in a circle is marked."
    )
}

/// `platform has 60 modules. Above 12 modules the graph of the whole app gives way to this table.`
pub fn many_modules(app: &str, modules_count: usize) -> String {
    format!(
        "{app} has {modules_count} modules. Above 12 modules the graph of the whole app gives way \
         to this table. Select one module for its own graph."
    )
}

/// Not in the spec: an app whose modules do not use each other.
pub fn no_links(app: &str) -> String {
    format!("No module of {app} uses another.")
}

/// Not in the spec: a module that uses no other module and is used by none.
pub fn no_links_of(module: &str) -> String {
    format!("{module} uses no other module, and no other module uses it.")
}

/// Not in the spec: mortise.json is there but cannot be read as rules.
pub fn rules_invalid(message: &str) -> String {
    format!("mortise.json is not valid: {message}. The default rules apply until it is corrected.")
}

/// Not in the spec: the `coverage` object of mortise.json cannot be read. The rules still apply.
pub fn coverage_ignored(message: &str) -> String {
    format!(
        "The coverage block of mortise.json is ignored: {message}. Coverage comes from Settings \
         until it is corrected."
    )
}

/// Not in the spec: mortise.json has rules under `rules` that this version does not know.
pub fn unknown_rules(version: &str, names: &[String]) -> String {
    let (noun, these) = if names.len() == 1 {
        ("the rule", "it")
    } else {
        ("the rules", "them")
    };
    format!(
        "Mortise {version} does not know {noun} {} in mortise.json and ignores {these}. \
         `mortise check` of a newer version may report more.",
        names
            .iter()
            .map(|name| format!("{name:?}"))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

pub const LINKS: &str = "Links";
pub const SWITCH_WITH: &str = "Switch with";
pub const SCAN_AGAIN: &str = "Scan again";
pub const STOP_THE_SCAN: &str = "Stop the scan";
pub const NOTHING_IS_WRITTEN: &str = "nothing is written";
pub const CLASSES_OTHERS_USE: &str = "Classes that other modules use";
pub const CONTRACTS: &str = "Contracts";
pub const EVENTS: &str = "Events";
pub const OTHER_CLASSES: &str = "Other classes that other modules use";
pub const CONSOLE_COMMANDS: &str = "Console commands";
pub const COL_ENTRY: &str = "Entry";
pub const COL_WHY: &str = "Why it is here";
pub const COL_USED_TODAY: &str = "Used today by";
pub const AN_EVENT: &str = "an event";
pub const ROUTES_WITH_PREFIX: &str = "routes with this prefix";
pub const A_CONSOLE_COMMAND: &str = "a console command";
pub const NOT_USED_OUTSIDE: &str = "not used outside yet";
pub const ADD_BY_HAND: &str = "Add a class, a route or a command";
/// The first sentence is the spec's. Not in the spec: what to do next.
pub fn cannot_store_surface(version: &str) -> String {
    format!(
        "The package cannot store a public surface yet. nwidart/laravel-modules {version} has \
         no module:surface; update it to 13.5 or later."
    )
}
/// Not in the spec: `module:surface` is not a command of the app's package.
pub const NO_SURFACE_COMMAND: &str = "The package of this app has no module:surface command. \
     Update nwidart/laravel-modules to 13.5 or later, then accept again.";
pub const CHANGE: &str = "Change";
pub const KEEP_ACCEPTED: &str = "Keep the accepted surface";
pub const SCAN_MATCHES: &str = "The scan matches the accepted surface.";
pub const NEW_IN_CODE: &str = "new in the code";
pub const GONE_FROM_CODE: &str = "no longer in the code";
pub const ADD_IT: &str = "add it";
pub const REMOVE_IT: &str = "remove it";
pub const COL_DIFFERENCE: &str = "Difference";
pub const NOTHING: &str = "nothing";
/// Not in the spec: the accepted surface holds classes without their kind.
pub const CLASSES: &str = "Classes";
pub const NOTHING_CHANGES_YET: &str = " Nothing changes until you accept.";
pub const ROUTES_NOT_READ: &str =
    "Routes were not read. Connect an environment or set how PHP runs, then scan again.";
/// Not in the spec: what the toast says after "Copy as text".
pub const COPIED_PROPOSAL: &str = "Copied the proposal.";
/// Not in the spec: an entry the developer added.
pub const ADDED_BY_HAND: &str = "added by hand";
/// Not in the spec: the routes line of the scanning view when no environment is connected.
pub const NOT_READ: &str = "not read";

/// `Billing has no public surface yet`
pub fn no_surface_yet(module: &str) -> String {
    format!("{module} has no public surface yet")
}

pub fn scan_explained(module: &str, folders: &[String]) -> String {
    let names: Vec<&str> = folders.iter().map(String::as_str).collect();
    let rule = match names.len() {
        0 => "Until then the rule has no folders that count as public.".to_owned(),
        1 => format!("Until then the rule uses the folder {}.", names[0]),
        _ => format!(
            "Until then the rule uses the folders {}.",
            crate::strings::and_list(&names)
        ),
    };
    format!(
        "A scan reads the files of {module} and proposes what other modules, HTTP clients and \
         the command line may use. Nothing is written until you accept the proposal. {rule}"
    )
}

/// `Scan Billing`
pub fn scan_module(module: &str) -> String {
    format!("Scan {module}")
}

/// `Scanning Billing`
pub fn scanning(module: &str) -> String {
    format!("Scanning {module}")
}

/// `3 classes in 6 files`
pub fn classes_in_files(classes: usize, in_files: usize) -> String {
    let classes = match classes {
        1 => "1 class".to_owned(),
        n => format!("{n} classes"),
    };
    format!("{classes} in {}", crate::strings::files(in_files as u64))
}

/// `2 interfaces`
pub fn interfaces(n: usize) -> String {
    match n {
        1 => "1 interface".to_owned(),
        n => format!("{n} interfaces"),
    }
}

/// `3 events`
pub fn events(n: usize) -> String {
    match n {
        1 => "1 event".to_owned(),
        n => format!("{n} events"),
    }
}

/// `2 commands`
pub fn commands(n: usize) -> String {
    match n {
        1 => "1 command".to_owned(),
        n => format!("{n} commands"),
    }
}

/// `Proposed public surface of Billing`
pub fn proposed_surface_of(module: &str) -> String {
    format!("Proposed public surface of {module}")
}

/// `22 found, 21 proposed`
pub fn found_proposed(found: usize, proposed: usize) -> String {
    format!("{found} found, {proposed} proposed")
}

/// `scanned just now`
pub fn scanned_ago(seconds: u64) -> String {
    match seconds {
        0..60 => "scanned just now".to_owned(),
        _ => format!("scanned {}", crate::strings::ago(seconds as i64, 0)),
    }
}

/// `an interface in Contracts`
pub fn an_interface_in(folder: &str) -> String {
    format!("an interface in {folder}")
}

/// `Checkout, 3 files`
pub fn used_by_modules(used_by: &[(String, usize)]) -> String {
    let names: Vec<&str> = used_by.iter().map(|(module, _)| module.as_str()).collect();
    let total: usize = used_by.iter().map(|(_, n)| n).sum();
    format!(
        "{}, {}",
        names.join(", "),
        crate::strings::files(total as u64)
    )
}

/// `in Models, used by Checkout, 3 files`
pub fn in_folder_used_by(folder: &str, used_by: &[(String, usize)]) -> String {
    match (folder.is_empty(), used_by.is_empty()) {
        (false, false) => format!("in {folder}, used by {}", used_by_modules(used_by)),
        (true, false) => format!("used by {}", used_by_modules(used_by)),
        (false, true) => format!("in {folder}, {ADDED_BY_HAND}"),
        (true, true) => ADDED_BY_HAND.to_owned(),
    }
}

pub fn not_proposed(modules: &[(String, usize)]) -> String {
    let names: Vec<&str> = modules.iter().map(|(module, _)| module.as_str()).collect();
    format!(
        "Used from outside, not proposed. Include it to allow these reads, or leave it out and \
         keep the finding on {}.",
        crate::strings::and_list(&names)
    )
}

/// Not in the spec: a scan that found nothing.
pub fn nothing_to_propose(module: &str) -> String {
    format!(
        "The scan found no interface, no event and no console command in {module}, and no \
         class that another module uses."
    )
}

/// `Routes, read from local`
pub fn routes_group(environment: &str) -> String {
    format!("Routes, read from {environment}")
}

/// `9 routes, HTTP clients`
pub fn routes_for_clients(n: usize) -> String {
    match n {
        1 => "1 route, HTTP clients".to_owned(),
        n => format!("{n} routes, HTTP clients"),
    }
}

/// `the scheduler, 0 6 * * *`. The schedule is as the app wrote it.
pub fn the_scheduler(schedule: &str) -> String {
    format!("the scheduler, {schedule}")
}

/// `Accept 21 entries`
pub fn accept_entries(n: usize) -> String {
    match n {
        1 => "Accept 1 entry".to_owned(),
        n => format!("Accept {n} entries"),
    }
}

/// Not in the spec: what a name typed by hand turned out to be.
pub fn typed_verdict(typed: &mortise_core::Typed, module: &str) -> String {
    use mortise_core::Typed;
    match typed {
        Typed::Class { folder } if folder.is_empty() => "A class. Enter adds it.".to_owned(),
        Typed::Class { folder } => format!("A class in {folder}. Enter adds it."),
        Typed::Command => "A console command. Enter adds it.".to_owned(),
        Typed::Route { routes: 1 } => "1 route. Enter adds it.".to_owned(),
        Typed::Route { routes } => format!("{routes} routes. Enter adds it."),
        Typed::Listed => "It is in the list.".to_owned(),
        Typed::Unknown => format!("Nothing in {module} has this name."),
    }
}

/// The accessible name of the control that switches between the links and the public surface.
pub const VIEW: &str = "View";
/// Not in the spec: an app whose links break no rule.
pub const NO_LINK_BREAKS_A_RULE: &str = "No link breaks a rule.";

/// `Public surface of Billing`
pub fn surface_of(module: &str) -> String {
    format!("Public surface of {module}")
}

/// Not in the spec, which has the date it was accepted: Mortise keeps no history,
/// and `module.json` holds no date. `Accepted, 21 entries`
pub fn accepted_state(entries: usize) -> String {
    match entries {
        1 => "Accepted, 1 entry".to_owned(),
        n => format!("Accepted, {n} entries"),
    }
}

/// Not in the spec: an accepted surface with empty lists.
pub fn offers_nothing(module: &str) -> String {
    format!("{module} offers nothing to other modules, HTTP clients or the command line.")
}

/// `Left out: Modules\Billing\Models\Invoice. The 3 files of Checkout that read it stay a finding.`
pub fn left_out(classes: &[&str], files: usize, modules: &[&str]) -> String {
    let files = match files {
        1 => "The 1 file".to_owned(),
        n => format!("The {n} files"),
    };
    let it = if classes.len() == 1 { "it" } else { "them" };
    format!(
        "Left out: {}. {files} of {} that read {it} stay a finding.",
        crate::strings::and_list(classes),
        crate::strings::and_list(modules)
    )
}

/// `The scan differs from the accepted surface in 2 places.`
pub fn scan_differs(places: usize) -> String {
    match places {
        1 => "The scan differs from the accepted surface in 1 place.".to_owned(),
        n => format!("The scan differs from the accepted surface in {n} places."),
    }
}

/// `Differences from the accepted surface of Billing`
pub fn differences_of(module: &str) -> String {
    format!("Differences from the accepted surface of {module}")
}

/// `20 entries are the same as accepted and are not listed.`
pub fn same_as_accepted(entries: usize) -> String {
    match entries {
        1 => "1 entry is the same as accepted and is not listed.".to_owned(),
        n => format!("{n} entries are the same as accepted and are not listed."),
    }
}

/// `Accept 2 changes`
pub fn accept_changes(n: usize) -> String {
    match n {
        1 => "Accept 1 change".to_owned(),
        n => format!("Accept {n} changes"),
    }
}

/// `Accepted the public surface of Billing: 21 entries.`
pub fn accepted_surface(module: &str, entries: usize) -> String {
    match entries {
        1 => format!("Accepted the public surface of {module}: 1 entry."),
        n => format!("Accepted the public surface of {module}: {n} entries."),
    }
}

/// Not in the spec: the title of the dialog that shows the command before it runs.
pub fn accept_title(module: &str) -> String {
    format!("Accept the public surface of {module}?")
}

/// Not in the spec: the body of that dialog.
pub fn accept_body(manifest: &str) -> String {
    format!(
        "Mortise runs this command of the package. It stores the surface in {manifest}, and \
         Mortise reads the app again."
    )
}

/// Not in the spec: the standard input of the command, under it in the dialog.
pub fn accept_input(entries: usize) -> String {
    match entries {
        1 => "Its standard input is the 1 entry, as one JSON object.".to_owned(),
        n => format!("Its standard input is the {n} entries, as one JSON object."),
    }
}

/// Not in the spec: `module:surface` stored nothing.
pub fn surface_not_stored(module: &str, reason: &str) -> String {
    format!("The public surface of {module} was not stored: {reason}")
}

/// `Modules\Billing\Models\Invoice is still left out.`
pub fn still_left_out(classes: &[&str]) -> String {
    let is = if classes.len() == 1 { "is" } else { "are" };
    format!("{} {is} still left out.", crate::strings::and_list(classes))
}
