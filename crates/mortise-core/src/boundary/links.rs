//! Which module uses which: links between modules, worked out from the classes
//! their PHP files name, and the circles among them.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::boundary::rules::Rules;
use crate::php::ClassRef;
use crate::surface::AcceptedSurface;

/// One file of a module that names one class of another module.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reference {
    /// The file, as the user writes it: `Modules/Checkout/app/Services/InvoiceSync.php`.
    pub file: String,
    /// The first line of the file that names the class.
    pub line: u32,
    /// The class that is named: `Modules\Billing\Models\Invoice`.
    pub class: String,
    /// True when reading the class breaks the rule public surface only: the class is
    /// not part of the public surface of its module, and both modules are on.
    pub internal: bool,
}

/// One module uses another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    /// The module that uses.
    pub from: String,
    /// The module that is used.
    pub to: String,
    /// What makes the link. References to internals first, then by file and line.
    pub refs: Vec<Reference>,
    /// True when the two modules are in one circle and every module of it is on.
    pub circular: bool,
    /// True when the link breaks the rule allowed use: the rule is on, both modules are
    /// on, and `from` has a list that does not name `to`. Not in the push document,
    /// which carries the finding.
    #[serde(skip)]
    pub outside_allowed: bool,
}

impl Link {
    /// How many files of `from` make the link.
    pub fn files(&self) -> usize {
        self.refs
            .iter()
            .map(|reference| reference.file.as_str())
            .collect::<BTreeSet<_>>()
            .len()
    }

    /// How many files of `from` read internals of `to`.
    pub fn internal_files(&self) -> usize {
        self.refs
            .iter()
            .filter(|reference| reference.internal)
            .map(|reference| reference.file.as_str())
            .collect::<BTreeSet<_>>()
            .len()
    }

    /// True when the link breaks a rule.
    pub fn is_problem(&self, rules: &Rules) -> bool {
        (rules.no_circular_use && self.circular)
            || (rules.public_surface_only && self.internal_files() > 0)
            || self.outside_allowed
    }
}

/// Modules that are on and use each other, directly or through others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cycle {
    /// The modules of the circle, by name.
    pub modules: Vec<String>,
    /// The module the finding is counted on: the one with the fewest files in the
    /// circle, because that is the cheaper side to cut.
    pub carrier: String,
    /// For each module of the circle, how many of its files use another module of it.
    pub files: Vec<(String, usize)>,
}

/// The module of the circle of `module` that `module` uses directly. Every member of a
/// circle uses another member, so no module of a circle is left without one.
pub(crate) fn circle_neighbour<'a>(links: &'a [Link], module: &str) -> Option<&'a str> {
    links
        .iter()
        .find(|link| link.circular && link.from == module)
        .map(|link| link.to.as_str())
}

/// The PHP files of one module, as the links need them.
pub(crate) struct ModuleSource<'a> {
    pub(crate) name: &'a str,
    /// False when the module is off. Its links then break no rule.
    pub(crate) on: bool,
    /// The namespace all classes of the module share: `Modules\Billing`.
    pub(crate) namespace: &'a str,
    /// The accepted public surface. Without one, the folder list of the rules counts.
    pub(crate) surface: Option<&'a AcceptedSurface>,
    /// Each file as the user writes it, with the classes it names. Test files
    /// are left out: they make no links.
    pub(crate) files: Vec<(String, &'a [ClassRef])>,
    /// The classes, interfaces, traits and enums the module declares.
    pub(crate) declared: BTreeSet<&'a str>,
    /// Those of `declared` that a file outside the tests declares.
    pub(crate) declared_outside_tests: BTreeSet<&'a str>,
}

impl ModuleSource<'_> {
    /// True when another module may name `class` under the rule public surface only.
    /// `inside` is the class name after the namespace of the module.
    fn offers(&self, rules: &Rules, class: &str, inside: &str) -> bool {
        match self.surface {
            Some(surface) => surface.has_class(class),
            None => rules.is_public(inside),
        }
    }
}

/// The modules that have a namespace, to find the module a class belongs to.
/// Each with its place in the list of modules.
struct Owners<'m, 'a>(Vec<(usize, &'m ModuleSource<'a>)>);

impl<'m, 'a> Owners<'m, 'a> {
    fn new(modules: &'m [ModuleSource<'a>]) -> Self {
        // Longest namespace first, so that `Modules\Billing\Tax` wins over `Modules\Billing`.
        let mut owners: Vec<(usize, &ModuleSource<'_>)> = modules
            .iter()
            .enumerate()
            .filter(|(_, module)| !module.namespace.is_empty())
            .collect();
        owners.sort_by_key(|(_, module)| std::cmp::Reverse(module.namespace.len()));
        Self(owners)
    }

    /// The module whose namespace `class` is in, its place in the list of modules, and
    /// the class name after that namespace.
    ///
    /// PHP names are the same in any ASCII case, so the namespace matches in any case
    /// and the longest one wins. Among namespaces that differ only in case, the one
    /// that `class` spells exactly wins, then the first module.
    fn of<'c>(&self, class: &'c str) -> Option<(usize, &'m ModuleSource<'a>, &'c str)> {
        let mut found: Option<(usize, &'m ModuleSource<'a>)> = None;
        for &(index, module) in &self.0 {
            let namespace = module.namespace;
            if found.is_some_and(|(_, first)| namespace.len() < first.namespace.len()) {
                break;
            }
            let Some((start, rest)) = class.split_at_checked(namespace.len()) else {
                continue;
            };
            if !rest.starts_with('\\') {
                continue;
            }
            if start == namespace {
                found = Some((index, module));
                break;
            }
            if found.is_none() && start.eq_ignore_ascii_case(namespace) {
                found = Some((index, module));
            }
        }
        found.map(|(index, module)| (index, module, &class[module.namespace.len() + 1..]))
    }
}

/// For each module, the classes it declares outside its tests that another module may
/// name under the rule public surface only, sorted by byte order. A class declared in
/// two cases is listed once, in the first spelling by byte order. `None` when the rule
/// is off or the module is off: no reference into the module is then internal.
///
/// The test is the one that sets [`Reference::internal`], so the two never disagree.
pub(crate) fn public_classes(
    modules: &[ModuleSource<'_>],
    rules: &Rules,
) -> Vec<Option<Vec<String>>> {
    let owners = Owners::new(modules);
    modules
        .iter()
        .enumerate()
        .map(|(index, module)| {
            (rules.public_surface_only && module.on).then(|| {
                let mut listed = BTreeSet::new();
                module
                    .declared_outside_tests
                    .iter()
                    .filter(|class| {
                        // A class in the namespace of another module is judged as its class.
                        owners.of(class).is_some_and(|(owner, _, inside)| {
                            owner == index && module.offers(rules, class, inside)
                        }) && listed.insert(class.to_ascii_lowercase())
                    })
                    .map(|class| (*class).to_owned())
                    .collect()
            })
        })
        .collect()
}

/// Finds the links between modules and the circles among them.
pub(crate) fn build(modules: &[ModuleSource<'_>], rules: &Rules) -> (Vec<Link>, Vec<Cycle>) {
    let owners = Owners::new(modules);
    // The declared names of each module by the name in lower case: a PHP name is the
    // same in any case. Of two spellings, the first by byte order.
    let declared: Vec<BTreeMap<String, &str>> = modules
        .iter()
        .map(|module| {
            let mut names = BTreeMap::new();
            for class in &module.declared {
                names.entry(class.to_ascii_lowercase()).or_insert(*class);
            }
            names
        })
        .collect();
    // The names that modules declare outside their tests, in lower case, to tell a
    // namespace from a class. The links leave tests out, so their declarations count
    // neither.
    let declared_anywhere: BTreeSet<String> = modules
        .iter()
        .flat_map(|module| &module.declared_outside_tests)
        .map(|class| class.to_ascii_lowercase())
        .collect();

    /// One class that a file names, with the module the class belongs to.
    struct Named<'n> {
        from: &'n str,
        to: usize,
        file: &'n str,
        line: u32,
        class: &'n str,
        /// The class in lower case.
        folded: String,
        internal: bool,
    }
    let mut all: Vec<Named<'_>> = Vec::new();
    for module in modules {
        for (file, refs) in &module.files {
            // The classes of other modules that the file names, each in lower case.
            let named_here: Vec<_> = refs
                .iter()
                .filter_map(|named| {
                    let (index, owner, inside) = owners.of(&named.class)?;
                    // A module using itself is not a link.
                    (owner.name != module.name && !inside.is_empty()).then(|| {
                        (
                            index,
                            owner,
                            inside,
                            named.class.to_ascii_lowercase(),
                            named,
                        )
                    })
                })
                .collect();
            // A name the file uses as a class in any spelling is no import of a namespace.
            let used_as_class: BTreeSet<(usize, &str)> = named_here
                .iter()
                .filter(|(.., named)| !named.imported_only)
                .map(|(index, _, _, folded, _)| (*index, folded.as_str()))
                .collect();
            for (index, owner, inside, folded, named) in &named_here {
                // `use Modules\Billing\Contracts;` names a namespace, not a class: the
                // file names it only in a `use`, no module declares a class under that
                // name, and some module declares classes inside it. That module can be
                // another than the owner: the namespace of one module can hold another.
                if !used_as_class.contains(&(*index, folded.as_str()))
                    && !declared_anywhere.contains(folded)
                {
                    let as_namespace = format!("{folded}\\");
                    if declared_anywhere
                        .range::<String, _>(&as_namespace..)
                        .next()
                        .is_some_and(|class| class.starts_with(&as_namespace))
                    {
                        continue;
                    }
                }
                all.push(Named {
                    from: module.name,
                    to: *index,
                    file,
                    line: named.line,
                    class: &named.class,
                    folded: folded.clone(),
                    internal: rules.public_surface_only
                        && module.on
                        && owner.on
                        && !owner.offers(rules, &named.class, inside),
                });
            }
        }
    }
    // By file, as the user writes it from the folder of the app, then by line: the
    // same order on every machine.
    all.sort_by(|a, b| (a.file, a.line, a.class).cmp(&(b.file, b.line, b.class)));

    // Every reference to one class carries one spelling, so that whoever lists classes
    // by name counts a class once: the spelling of the declaration, or else of the
    // first reference. A file makes one reference for a class, at its first line.
    let mut found: BTreeMap<(String, String), Vec<Reference>> = BTreeMap::new();
    let mut spelling: BTreeMap<(usize, &str), &str> = BTreeMap::new();
    let mut seen: BTreeSet<(&str, usize, &str)> = BTreeSet::new();
    for named in &all {
        let class = *spelling
            .entry((named.to, &named.folded))
            .or_insert_with(|| {
                declared[named.to]
                    .get(&named.folded)
                    .unwrap_or(&named.class)
            });
        if !seen.insert((named.file, named.to, &named.folded)) {
            continue;
        }
        found
            .entry((named.from.to_owned(), modules[named.to].name.to_owned()))
            .or_default()
            .push(Reference {
                file: named.file.to_owned(),
                line: named.line,
                class: class.to_owned(),
                internal: named.internal,
            });
    }

    let edges: BTreeSet<(&str, &str)> = found
        .keys()
        .map(|(from, to)| (from.as_str(), to.as_str()))
        .collect();
    let names: Vec<&str> = modules.iter().map(|module| module.name).collect();
    let is_on = |name: &str| {
        modules
            .iter()
            .any(|module| module.name == name && module.on)
    };
    // A module that is off does not run, so the circles are found among the modules
    // that are on. Owned, so that the links can be taken out of `found` below.
    let running: BTreeSet<(&str, &str)> = edges
        .iter()
        .copied()
        .filter(|(from, to)| is_on(from) && is_on(to))
        .collect();
    let circles: Vec<Vec<String>> = circles(&names, &running)
        .into_iter()
        .map(|circle| circle.into_iter().map(str::to_owned).collect())
        .collect();
    let circle_of = |name: &str| {
        circles
            .iter()
            .position(|circle| circle.iter().any(|member| member == name))
    };

    let cycles = circles
        .iter()
        .map(|circle| {
            let mut files: Vec<(String, usize)> = circle
                .iter()
                .map(|member| {
                    let own: BTreeSet<&str> = found
                        .iter()
                        .filter(|((from, to), _)| from == member && circle.contains(to))
                        .flat_map(|(_, refs)| refs.iter().map(|reference| reference.file.as_str()))
                        .collect();
                    (member.clone(), own.len())
                })
                .collect();
            files.sort();
            let carrier = files
                .iter()
                .min_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)))
                .map(|(name, _)| name.clone())
                .unwrap_or_default();
            Cycle {
                modules: files.iter().map(|(name, _)| name.clone()).collect(),
                carrier,
                files,
            }
        })
        .collect();

    let links = found
        .into_iter()
        .map(|((from, to), mut refs)| {
            refs.sort_by(|a, b| {
                b.internal
                    .cmp(&a.internal)
                    .then_with(|| a.file.cmp(&b.file))
                    .then_with(|| a.line.cmp(&b.line))
            });
            let circular = circle_of(&from).is_some() && circle_of(&from) == circle_of(&to);
            // A module that is off breaks no rule, and no link to it does.
            let outside_allowed = rules
                .allowed_use
                .as_ref()
                .is_some_and(|allowed| allowed.enabled && !allowed.allows(&from, &to))
                && is_on(&from)
                && is_on(&to);
            Link {
                from,
                to,
                refs,
                circular,
                outside_allowed,
            }
        })
        .collect();
    (links, cycles)
}

/// The groups of modules that can reach each other along the links, with two or
/// more members each. Tarjan's algorithm, without recursion.
fn circles<'a>(names: &[&'a str], edges: &BTreeSet<(&'a str, &'a str)>) -> Vec<Vec<&'a str>> {
    let index_of: BTreeMap<&str, usize> = names
        .iter()
        .enumerate()
        .map(|(i, name)| (*name, i))
        .collect();
    let mut next: Vec<Vec<usize>> = vec![Vec::new(); names.len()];
    for (from, to) in edges {
        if let (Some(&from), Some(&to)) = (index_of.get(from), index_of.get(to)) {
            next[from].push(to);
        }
    }

    const UNSEEN: usize = usize::MAX;
    let mut order = vec![UNSEEN; names.len()];
    let mut low = vec![0; names.len()];
    let mut on_stack = vec![false; names.len()];
    let mut stack: Vec<usize> = Vec::new();
    let mut counter = 0;
    let mut groups: Vec<Vec<&str>> = Vec::new();

    for start in 0..names.len() {
        if order[start] != UNSEEN {
            continue;
        }
        // Each entry: a module and how many of its links were followed.
        let mut work = vec![(start, 0)];
        while let Some(&mut (node, ref mut followed)) = work.last_mut() {
            if *followed == 0 {
                order[node] = counter;
                low[node] = counter;
                counter += 1;
                stack.push(node);
                on_stack[node] = true;
            }
            if let Some(&target) = next[node].get(*followed) {
                *followed += 1;
                if order[target] == UNSEEN {
                    work.push((target, 0));
                } else if on_stack[target] {
                    low[node] = low[node].min(order[target]);
                }
                continue;
            }
            work.pop();
            if let Some(&(parent, _)) = work.last() {
                low[parent] = low[parent].min(low[node]);
            }
            if low[node] == order[node] {
                let mut group = Vec::new();
                while let Some(member) = stack.pop() {
                    on_stack[member] = false;
                    group.push(names[member]);
                    if member == node {
                        break;
                    }
                }
                if group.len() > 1 {
                    group.sort_unstable();
                    groups.push(group);
                }
            }
        }
    }
    groups.sort();
    groups
}

/// Places modules in columns from left to right: a module sits to the left of what
/// it uses, and the modules of a circle share a column. A circle through a module
/// that is off counts here too.
pub fn columns(names: &[&str], links: &[Link]) -> Vec<Vec<String>> {
    let edges: BTreeSet<(&str, &str)> = links
        .iter()
        .map(|link| (link.from.as_str(), link.to.as_str()))
        .collect();
    let circles = circles(names, &edges);
    // A circle counts as one node.
    let group = |name: &str| -> String {
        circles
            .iter()
            .find(|circle| circle.contains(&name))
            .map_or_else(|| name.to_owned(), |circle| circle[0].to_owned())
    };
    let mut users: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for link in links {
        let (from, to) = (group(&link.from), group(&link.to));
        if from != to {
            users.entry(to).or_default().insert(from);
        }
    }

    // The column of a node: one more than the furthest right of the nodes that use it.
    fn column(
        node: &str,
        users: &BTreeMap<String, BTreeSet<String>>,
        known: &mut BTreeMap<String, usize>,
    ) -> usize {
        if let Some(&column) = known.get(node) {
            return column;
        }
        // Circles are one node, so this cannot loop; the placeholder guards against bad input.
        known.insert(node.to_owned(), 0);
        let column = users.get(node).map_or(0, |users_of| {
            users_of
                .iter()
                .map(|user| column(user, users, known) + 1)
                .max()
                .unwrap_or(0)
        });
        known.insert(node.to_owned(), column);
        column
    }

    let mut known = BTreeMap::new();
    let mut columns: Vec<Vec<String>> = Vec::new();
    for name in names {
        let at = column(&group(name), &users, &mut known);
        if columns.len() <= at {
            columns.resize(at + 1, Vec::new());
        }
        columns[at].push((*name).to_owned());
    }
    columns
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(class: &str, line: u32) -> ClassRef {
        ClassRef {
            class: class.to_owned(),
            line,
            imported_only: false,
        }
    }

    /// A name that the file names only in a `use`.
    fn imported(class: &str, line: u32) -> ClassRef {
        ClassRef {
            imported_only: true,
            ..named(class, line)
        }
    }

    fn source<'a>(
        name: &'a str,
        namespace: &'a str,
        files: &'a [(&'a str, Vec<ClassRef>)],
    ) -> ModuleSource<'a> {
        ModuleSource {
            name,
            on: true,
            namespace,
            surface: None,
            files: files
                .iter()
                .map(|(file, refs)| ((*file).to_owned(), refs.as_slice()))
                .collect(),
            declared: BTreeSet::new(),
            declared_outside_tests: BTreeSet::new(),
        }
    }

    #[test]
    fn a_link_is_made_of_files_that_name_classes_of_another_module() {
        let checkout = [
            (
                "Modules/Checkout/app/A.php",
                vec![
                    // A class, even when the file only imports it.
                    imported(r"Modules\Billing\Models\Invoice", 5),
                    named(r"Modules\Checkout\Models\Order", 6),
                ],
            ),
            (
                "Modules/Checkout/app/B.php",
                vec![
                    named(r"Modules\Billing\Contracts\Gateway", 7),
                    named(r"Illuminate\Support\Str", 3),
                    // No file declares it: the first spelling by file and line is kept.
                    named(r"Modules\Billing\events\gone", 9),
                ],
            ),
            (
                "Modules/Checkout/app/C.php",
                vec![
                    imported(r"Modules\Billing\Contracts", 4),
                    named(r"Modules\BillingExtras\Thing", 4),
                ],
            ),
            // PHP names are the same in any case. A reference carries the spelling of
            // the declaration, and a file names a class once, at its first line.
            (
                "Modules/Checkout/app/D.php",
                vec![
                    imported(r"modules\billing\CONTRACTS", 3),
                    named(r"modules\billing\Events\Gone", 4),
                    named(r"modules\billing\Models\Invoice", 8),
                    named(r"MODULES\BILLING\contracts\gateway", 9),
                    named(r"Modules\Billing\MODELS\INVOICE", 12),
                ],
            ),
            (
                "Modules/Checkout/app/E.php",
                vec![
                    // The namespace of the module Tax, which only Tax declares classes in.
                    imported(r"Modules\Billing\Tax", 2),
                    // Used as a class, so a class, though classes are declared inside it.
                    named(r"Modules\Billing\Models", 6),
                ],
            ),
            (
                "Modules/Checkout/app/F.php",
                vec![
                    // Imported in one case and used as a class in another: one
                    // reference, at the line and in the spelling of the import.
                    imported(r"Modules\Billing\Models", 3),
                    named(r"modules\billing\models", 7),
                ],
            ),
        ];
        let mut billing = source("Billing", r"Modules\Billing", &[]);
        billing.declared = BTreeSet::from([
            r"Modules\Billing\Contracts\Gateway",
            r"Modules\Billing\Models\Invoice",
        ]);
        billing.declared_outside_tests = billing.declared.clone();
        let mut tax = source("Tax", r"Modules\Billing\Tax", &[]);
        tax.declared = BTreeSet::from([r"Modules\Billing\Tax\Rate"]);
        tax.declared_outside_tests = tax.declared.clone();
        let mut checkout_module = source("Checkout", r"Modules\Checkout", &checkout);
        // A test declares a class under the name of a namespace. Tests make no links,
        // so `use Modules\Billing\Contracts;` stays the import of a namespace.
        checkout_module.declared = BTreeSet::from([r"Modules\Billing\Contracts"]);
        let modules = [checkout_module, billing, tax];
        let (links, cycles) = build(&modules, &Rules::default());

        assert_eq!(links.len(), 1);
        let link = &links[0];
        assert_eq!(
            (link.from.as_str(), link.to.as_str()),
            ("Checkout", "Billing")
        );
        assert!(!link.circular);
        // The internal one first.
        let refs: Vec<_> = link
            .refs
            .iter()
            .map(|r| (r.file.as_str(), r.line, r.class.as_str(), r.internal))
            .collect();
        assert_eq!(
            refs,
            [
                (
                    "Modules/Checkout/app/A.php",
                    5,
                    r"Modules\Billing\Models\Invoice",
                    true
                ),
                (
                    "Modules/Checkout/app/D.php",
                    8,
                    r"Modules\Billing\Models\Invoice",
                    true
                ),
                (
                    "Modules/Checkout/app/E.php",
                    6,
                    r"Modules\Billing\Models",
                    true
                ),
                (
                    "Modules/Checkout/app/F.php",
                    3,
                    r"Modules\Billing\Models",
                    true
                ),
                (
                    "Modules/Checkout/app/B.php",
                    7,
                    r"Modules\Billing\Contracts\Gateway",
                    false
                ),
                (
                    "Modules/Checkout/app/B.php",
                    9,
                    r"Modules\Billing\events\gone",
                    false
                ),
                (
                    "Modules/Checkout/app/D.php",
                    4,
                    r"Modules\Billing\events\gone",
                    false
                ),
                (
                    "Modules/Checkout/app/D.php",
                    9,
                    r"Modules\Billing\Contracts\Gateway",
                    false
                ),
            ]
        );
        assert_eq!((link.files(), link.internal_files()), (5, 4));
        assert!(link.is_problem(&Rules::default()));
        assert!(cycles.is_empty());
    }

    #[test]
    fn an_accepted_surface_takes_the_place_of_the_folder_list() {
        let checkout = [(
            "a.php",
            vec![
                named(r"Modules\Billing\Models\Invoice", 5),
                named(r"Modules\Billing\Contracts\Gateway", 6),
            ],
        )];
        // Classes match in any case, as PHP names do.
        let surface = AcceptedSurface {
            classes: vec![r"Modules\Billing\models\invoice".to_owned()],
            ..AcceptedSurface::default()
        };
        let mut billing = source("Billing", r"Modules\Billing", &[]);
        billing.surface = Some(&surface);
        let modules = [source("Checkout", r"Modules\Checkout", &checkout), billing];
        let (links, _) = build(&modules, &Rules::default());
        let internal: Vec<(&str, bool)> = links[0]
            .refs
            .iter()
            .map(|r| (r.class.as_str(), r.internal))
            .collect();
        assert_eq!(
            internal,
            [
                (r"Modules\Billing\Contracts\Gateway", true),
                (r"Modules\Billing\Models\Invoice", false),
            ]
        );
    }

    #[test]
    fn the_public_classes_of_a_module_are_those_a_reference_may_name() {
        fn declares<'a>(module: &mut ModuleSource<'a>, classes: &[&'a str]) {
            module.declared = classes.iter().copied().collect();
            module.declared_outside_tests = module.declared.clone();
        }
        // An entry in another case, and one that no file declares.
        let surface = AcceptedSurface {
            classes: vec![
                r"Modules\Users\models\user".to_owned(),
                r"Modules\Users\Gone".to_owned(),
            ],
            ..AcceptedSurface::default()
        };
        let mut users = source("Users", r"Modules\Users", &[]);
        users.surface = Some(&surface);
        declares(
            &mut users,
            &[
                r"Modules\Users\Models\User",
                r"Modules\Users\Contracts\Lookup",
            ],
        );
        let mut billing = source("Billing", r"Modules\Billing", &[]);
        declares(
            &mut billing,
            &[
                r"Modules\Billing\Events\Paid",
                r"Modules\Billing\Contracts\Gateway",
                r"Modules\Billing\Models\Invoice",
                r"Modules\Billing\Invoice",
                // In the namespace of the module Tax, so a reference to it is judged there.
                r"Modules\Billing\Tax\Contracts\Rate",
                r"Modules\Billing\tax\Contracts\Lower",
                r"Other\Contracts\Thing",
                // The same class as `Gateway`: listed once.
                r"Modules\Billing\Contracts\gateway",
                // The namespace of the module in another case.
                r"modules\billing\Events\Refunded",
            ],
        );
        // Declared by a test file only.
        billing.declared.insert(r"Modules\Billing\Contracts\Fake");
        let mut tax = source("Tax", r"Modules\Billing\Tax", &[]);
        declares(&mut tax, &[r"Modules\Billing\Tax\Contracts\Vat"]);
        let mut off = source("Off", r"Modules\Off", &[]);
        declares(&mut off, &[r"Modules\Off\Contracts\Thing"]);
        off.on = false;
        let modules = [users, billing, tax, off];

        let list =
            |classes: &[&str]| Some(classes.iter().map(|class| (*class).to_owned()).collect());
        assert_eq!(
            public_classes(&modules, &Rules::default()),
            [
                list(&[r"Modules\Users\Models\User"]),
                list(&[
                    r"Modules\Billing\Contracts\Gateway",
                    r"Modules\Billing\Events\Paid",
                    r"modules\billing\Events\Refunded",
                ]),
                list(&[r"Modules\Billing\Tax\Contracts\Vat"]),
                None,
            ]
        );
        let rules = Rules {
            public_surface_only: false,
            ..Rules::default()
        };
        assert_eq!(public_classes(&modules, &rules), [None, None, None, None]);
    }

    #[test]
    fn a_class_belongs_to_the_namespace_it_spells_exactly_when_two_differ_only_in_case() {
        let checkout = [(
            "a.php",
            vec![
                named(r"Acme\SHARED\Contracts\B", 1),
                named(r"Acme\Shared\Contracts\A", 2),
                // Neither spelling: the first module, which this file already names.
                named(r"acme\shared\Contracts\A", 3),
                // The same name in the spelling of the other module is its class.
                named(r"Acme\SHARED\Contracts\A", 4),
            ],
        )];
        let mut one = source("One", r"Acme\Shared", &[]);
        one.declared_outside_tests = BTreeSet::from([r"Acme\Shared\Contracts\A"]);
        let mut two = source("Two", r"Acme\SHARED", &[]);
        two.declared_outside_tests =
            BTreeSet::from([r"Acme\SHARED\Contracts\B", r"acme\shared\Contracts\C"]);
        let modules = [source("Checkout", r"Modules\Checkout", &checkout), one, two];

        let (links, _) = build(&modules, &Rules::default());
        let lines: Vec<(&str, Vec<u32>)> = links
            .iter()
            .map(|link| (link.to.as_str(), link.refs.iter().map(|r| r.line).collect()))
            .collect();
        assert_eq!(lines, [("One", vec![2]), ("Two", vec![1, 4])]);
        assert_eq!(
            public_classes(&modules, &Rules::default()),
            [
                Some(vec![]),
                Some(vec![r"Acme\Shared\Contracts\A".to_owned()]),
                Some(vec![r"Acme\SHARED\Contracts\B".to_owned()]),
            ]
        );
    }

    #[test]
    fn without_the_rule_nothing_is_internal() {
        let checkout = [("a.php", vec![named(r"Modules\Billing\Models\Invoice", 5)])];
        let modules = [
            source("Checkout", r"Modules\Checkout", &checkout),
            source("Billing", r"Modules\Billing", &[]),
        ];
        let rules = Rules {
            public_surface_only: false,
            ..Rules::default()
        };
        let (links, _) = build(&modules, &rules);
        assert!(!links[0].refs[0].internal);
        assert!(!links[0].is_problem(&rules));
    }

    #[test]
    fn two_modules_that_use_each_other_are_a_circle_counted_on_the_smaller_side() {
        let checkout = [
            (
                "c1.php",
                vec![named(r"Modules\Shipping\Contracts\Rates", 7)],
            ),
            (
                "c2.php",
                vec![named(r"Modules\Shipping\Contracts\Requester", 6)],
            ),
        ];
        let shipping = [
            (
                "s1.php",
                vec![named(r"Modules\Checkout\Events\OrderPaid", 8)],
            ),
            (
                "s2.php",
                vec![named(r"Modules\Checkout\Contracts\Lookup", 10)],
            ),
            (
                "s3.php",
                vec![named(r"Modules\Checkout\Contracts\Lookup", 9)],
            ),
            (
                "s4.php",
                vec![named(r"Modules\Checkout\Events\OrderShipped", 11)],
            ),
        ];
        let modules = [
            source("Checkout", r"Modules\Checkout", &checkout),
            source("Shipping", r"Modules\Shipping", &shipping),
            source("Users", r"Modules\Users", &[]),
        ];
        let (links, cycles) = build(&modules, &Rules::default());
        assert!(
            links
                .iter()
                .all(|link| link.circular && link.is_problem(&Rules::default()))
        );
        assert_eq!(
            cycles,
            [Cycle {
                modules: vec!["Checkout".into(), "Shipping".into()],
                carrier: "Checkout".into(),
                files: vec![("Checkout".into(), 2), ("Shipping".into(), 4)],
            }]
        );
        // With the rule off, a circle is not a problem, but it is still known.
        let rules = Rules {
            no_circular_use: false,
            ..Rules::default()
        };
        assert!(
            links
                .iter()
                .all(|link| link.circular && !link.is_problem(&rules))
        );
    }

    #[test]
    fn a_circle_through_three_modules_is_found() {
        let a = [("a.php", vec![named(r"M\B\Contracts\X", 1)])];
        let b = [("b.php", vec![named(r"M\C\Contracts\X", 1)])];
        let c = [
            ("c.php", vec![named(r"M\A\Contracts\X", 1)]),
            ("c2.php", vec![named(r"M\D\Contracts\X", 1)]),
        ];
        let modules = [
            source("A", r"M\A", &a),
            source("B", r"M\B", &b),
            source("C", r"M\C", &c),
            source("D", r"M\D", &[]),
        ];
        let (links, cycles) = build(&modules, &Rules::default());
        assert_eq!(cycles.len(), 1);
        assert_eq!(cycles[0].modules, ["A", "B", "C"]);
        assert_eq!(cycles[0].carrier, "A");
        let to_d = links.iter().find(|link| link.to == "D").unwrap();
        assert!(!to_d.circular);
        // B is shown with the member it uses, not the first other member by name.
        assert_eq!(circle_neighbour(&links, "B"), Some("C"));
        assert_eq!(circle_neighbour(&links, "D"), None);

        // With C off the circle does not run: A and B are on, but their link is not circular.
        let mut modules = modules;
        modules[2].on = false;
        let (links, cycles) = build(&modules, &Rules::default());
        assert!(cycles.is_empty());
        assert!(links.iter().all(|link| !link.circular));

        // A and B use each other, B and C too, and C is off: A and B still make a circle.
        let a = [("a.php", vec![named(r"M\B\Contracts\X", 1)])];
        let b = [
            ("b.php", vec![named(r"M\A\Contracts\X", 1)]),
            ("b2.php", vec![named(r"M\C\Contracts\X", 1)]),
        ];
        let c = [("c.php", vec![named(r"M\B\Contracts\X", 1)])];
        let mut modules = [
            source("A", r"M\A", &a),
            source("B", r"M\B", &b),
            source("C", r"M\C", &c),
        ];
        modules[2].on = false;
        let (links, cycles) = build(&modules, &Rules::default());
        assert_eq!(cycles.len(), 1);
        assert_eq!(cycles[0].modules, ["A", "B"]);
        let circular: Vec<_> = links
            .iter()
            .map(|link| (link.from.as_str(), link.to.as_str(), link.circular))
            .collect();
        assert_eq!(
            circular,
            [
                ("A", "B", true),
                ("B", "A", true),
                ("B", "C", false),
                ("C", "B", false)
            ]
        );
    }

    #[test]
    fn a_module_sits_left_of_what_it_uses_and_a_circle_shares_a_column() {
        // The layout finds the circles itself: `circular` is not read.
        let link = |from: &str, to: &str| Link {
            from: from.into(),
            to: to.into(),
            refs: Vec::new(),
            circular: false,
            outside_allowed: false,
        };
        let links = [
            link("Notifications", "Checkout"),
            link("Checkout", "Shipping"),
            link("Shipping", "Checkout"),
            link("Checkout", "Billing"),
            link("Billing", "Users"),
            link("Inventory", "Catalog"),
            link("Checkout", "Catalog"),
        ];
        let names = [
            "Billing",
            "Catalog",
            "Checkout",
            "Inventory",
            "Notifications",
            "Shipping",
            "Users",
            "Alone",
        ];
        assert_eq!(
            columns(&names, &links),
            [
                vec!["Inventory", "Notifications", "Alone"],
                vec!["Checkout", "Shipping"],
                vec!["Billing", "Catalog"],
                vec!["Users"],
            ]
        );
    }
}
