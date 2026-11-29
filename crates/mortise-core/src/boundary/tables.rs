//! Which module reads the tables of which. A module owns a table when one of its
//! migrations creates it. A table that no module creates belongs to the app.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::php::TableRef;

/// One file of a module that reads one table of another module.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableRead {
    /// The file, as the user writes it: `Modules/Checkout/app/Services/Totals.php`.
    pub file: String,
    /// The first line of the file that names the table.
    pub line: u32,
    pub table: String,
}

/// A module reads tables that another module creates. Both modules are on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableReads {
    /// The module that reads.
    pub from: String,
    /// The module that creates the tables.
    pub to: String,
    /// By file, then by line.
    pub reads: Vec<TableRead>,
}

impl TableReads {
    /// How many files of `from` read a table of `to`.
    pub fn files(&self) -> usize {
        self.reads
            .iter()
            .map(|read| read.file.as_str())
            .collect::<BTreeSet<_>>()
            .len()
    }

    /// The tables of `to` that `from` reads, by name, each once.
    pub fn tables(&self) -> Vec<String> {
        let tables: BTreeSet<&str> = self.reads.iter().map(|read| read.table.as_str()).collect();
        tables.into_iter().map(str::to_owned).collect()
    }
}

/// The PHP files of one module, as the tables need them.
pub(crate) struct ModuleTables<'a> {
    pub(crate) name: &'a str,
    /// False when the module is off. It then reads and owns nothing that counts.
    pub(crate) on: bool,
    /// Each file outside the tests, as the user writes it, with the tables it reads.
    pub(crate) files: Vec<(String, &'a [TableRef])>,
    /// The tables that the migrations of the module create.
    pub(crate) creates: BTreeSet<&'a str>,
}

/// The tables each module reads of each other module that is on. A module never reads
/// its own table, also when another module creates it too. By `from`, then by `to`.
pub(crate) fn build(modules: &[ModuleTables<'_>]) -> Vec<TableReads> {
    let mut owners: BTreeMap<&str, Vec<&ModuleTables<'_>>> = BTreeMap::new();
    for module in modules {
        for table in &module.creates {
            owners.entry(table).or_default().push(module);
        }
    }
    let mut found: BTreeMap<(&str, &str), Vec<TableRead>> = BTreeMap::new();
    for module in modules.iter().filter(|module| module.on) {
        for (file, tables) in &module.files {
            for read in tables.iter() {
                if module.creates.contains(read.table.as_str()) {
                    continue;
                }
                let owners = owners.get(read.table.as_str()).into_iter().flatten();
                // A folder that shares the name is the same module, as the package compares names.
                let others = owners
                    .filter(|owner| owner.on && !owner.name.eq_ignore_ascii_case(module.name));
                for owner in others {
                    found
                        .entry((module.name, owner.name))
                        .or_default()
                        .push(TableRead {
                            file: file.clone(),
                            line: read.line,
                            table: read.table.clone(),
                        });
                }
            }
        }
    }
    found
        .into_iter()
        .map(|((from, to), mut reads)| {
            reads.sort_by(|a, b| a.file.cmp(&b.file).then_with(|| a.line.cmp(&b.line)));
            TableReads {
                from: from.to_owned(),
                to: to.to_owned(),
                reads,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_shares_the_name_of_the_module_is_no_other_module() {
        let reads = [TableRef {
            table: "invoices".into(),
            line: 3,
        }];
        let module = |name, creates: &[&'static str], files| ModuleTables {
            name,
            on: true,
            files,
            creates: creates.iter().copied().collect(),
        };
        let modules = [
            module("Billing", &["invoices"], Vec::new()),
            module("billing", &[], vec![("a.php".into(), &reads[..])]),
            module("Checkout", &[], vec![("b.php".into(), &reads[..])]),
        ];
        let found = build(&modules);
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].from.as_str(), found[0].to.as_str()),
            ("Checkout", "Billing")
        );
    }
}
