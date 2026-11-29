---
title: mortise.json
description: The schema of mortise.json, the file in the app folder that holds the boundary rules, the CI switch, the coverage settings and the PHPStan report, and how Mortise writes it.
sidebar:
  order: 12
---

`mortise.json` holds the boundary rules of an app, whether a broken rule fails CI, and the coverage
settings the team shares. It sits in the app folder, so a team shares it through git. The window and
the command line tool `mortise check` read the same file. It is the only file Mortise writes in an app
without a command.

## Schema

```json
{
    "rules": {
        "no-circular-use": true,
        "public-surface-only": {
            "enabled": true,
            "folders": ["Contracts", "Events"]
        },
        "allowed-use": {
            "enabled": true,
            "modules": {
                "Audit": [],
                "History": ["Audit", "Billing"]
            }
        },
        "own-tables-only": true
    },
    "ci": {
        "fail": true
    },
    "coverage": {
        "limit": 70,
        "report": "build/coverage/clover.xml"
    },
    "phpstan": {
        "report": "build/phpstan.json"
    },
    "tests": {
        "junit": "build/junit.xml"
    }
}
```

| Key | Type | Default | Meaning |
|---|---|---|---|
| `rules` | object | All rules at their defaults | The boundary rules |
| `rules.no-circular-use` | boolean | `true` | The rule **No circular use**: two modules must not use each other, directly or through others |
| `rules.public-surface-only` | object | `{ "enabled": true, "folders": ["Contracts", "Events"] }` | The rule **Other modules use only a module's public surface** |
| `rules.public-surface-only.enabled` | boolean | `true` | The rule is on |
| `rules.public-surface-only.folders` | array of strings | `["Contracts", "Events"]` | For a module without an accepted public surface, the folders that count as public. A class in one of them may be used by other modules |
| `rules.allowed-use` | object | None: the rule checks nothing | The rule **Allowed use**: the modules each module may use. [nwidart/larch](https://github.com/nWidart/larch) 0.2.0 or later reads the same key |
| `rules.allowed-use.enabled` | boolean | `true` | The rule is on |
| `rules.allowed-use.modules` | object of arrays of strings | `{}` | For each module with a list, the modules it may use. An empty list means no module. A module without a list is not checked |
| `rules.own-tables-only` | boolean | `false` | The rule **Own tables only**: a module reads only the tables that its own migrations create |
| `ci` | object | `{ "fail": true }` | What `mortise check` does in CI |
| `ci.fail` | boolean | `true` | **Fail CI when a rule breaks**. On, `mortise check` exits 1 when it finds a problem. Off, it prints the same report and exits 0 |
| `coverage` | object | None | The coverage settings of the app. Each key that is set wins over the setting of the window |
| `coverage.limit` | number, 0 to 100 | None: the **Coverage limit** of Settings, 50% until it is changed | A module covered less than this per cent is a warning |
| `coverage.report` | string | None: the **Coverage report** of Settings, else `phpunit.xml` and the usual places | The clover report, as a relative path inside the app folder. Another path is not opened |
| `phpstan` | object | None | What the window and `mortise push` read of PHPStan. `mortise check` does not read it |
| `phpstan.report` | string | None: no errors are read | The report that `phpstan analyse --error-format=json` wrote, as a relative path inside the app folder. Another path is not opened. The flag `--phpstan` of [`mortise push`](/mortise/reference/command-line/#mortise-push) wins over it |
| `tests` | object | None | What `mortise push` reads of the tests. The window and `mortise check` do not read it |
| `tests.junit` | string | None: no test durations are read | The JUnit report that `phpunit --log-junit` or `pest --log-junit` wrote, as a relative path inside the app folder. Another path is not opened. The flag `--junit` of [`mortise push`](/mortise/reference/command-line/#mortise-push) wins over it |

A folder name matches the first part of the class name after the namespace of the module, ignoring
case. `Contracts\PaymentGateway` is in the folder `Contracts`. A class directly in the namespace of
the module is in no folder.

### The rule allowed use

- A module with a list may use the modules of its list only. Each other module it uses is a problem,
  counted on the module that uses, with each file that does.
- A module that is off breaks no rule, and no link to it does.
- A name in `allowed-use` that is no module of the app, as a module with a list or in a list, is a
  warning. So a typing mistake does not pass in silence.
- The rule says which module. **Public surface only** still says which classes of it.
- Mortise checks the imports it reads without PHP. To check links that only the booted app shows,
  such as facades and container keys, see [Check runtime links with Larch](/mortise/how-to/check-runtime-links-with-larch/).

The Boundary tab has the switch of this rule and says how many modules have a list. The switch
writes `enabled` and keeps the lists. Edit the lists in the file. Its findings appear in the Boundary
tab, the Findings tab and `mortise check`.

### The rule own tables only

- A module owns a table when a migration directly in its migrations folder creates it with
  `Schema::create`. A migration in a folder under it, such as `database/migrations/archive`, owns
  nothing, as the migrator does not load it. A table that no module creates, such as one of the app's
  own migrations, belongs to the app.
- A file of another module reads the table when it names it as a string literal in `DB::table('orders')`,
  `Schema::table('orders', ...)`, `->from('orders')`, `->join('orders', ...)` and the other joins, or
  the `$table` property of a model, protected or public. `'orders as o'` names `orders`.
- Each pair of a module and a module whose tables it reads is one problem, counted on the module that
  reads, with its files and tables. A module never reads its own table.
- Tests, names built at run time and raw SQL give no finding. A module that is off breaks no rule.
- The rule is off without the key, so an upgrade of Mortise does not fail a build that passed.
  An older Mortise warns that it does not know the key.

#### Known gaps

Mortise reads the source without running PHP, so it cannot see types or the database. The rule can
be wrong in these cases:

- **The `join` of a collection.** A join other than `crossJoin` with one argument reads nothing, so
  `collect($labels)->join(', ')` is no read. With two arguments, `collect($labels)->join('orders', ' and ')`
  reads `orders` as a query would.
- **A `$table` property of a class that is not an Eloquent model.** Any class that extends another
  class and has a protected or public `$table` with a string counts as a model, such as
  `class InvoiceLayout extends BaseLayout { protected $table = 'invoices'; }`.
- **The database connection.** Mortise compares the names of tables, not the connections they are on.
  Two modules that create a table of one name on two databases share it as far as the rule sees
  ([issue 195](https://github.com/mortise-dev/mortise/issues/195)).

The Boundary tab has the switch of this rule. Its findings appear in the Boundary tab, the Findings
tab and `mortise check`.

### Where the coverage settings come from

For the coverage limit and for the coverage report, the first of these that is set applies:

1. A flag of `mortise check`: `--coverage-limit` or `--coverage`.
2. The `coverage` object of `mortise.json`.
3. The setting of the window, in **Settings** > **Apps**. `mortise check` has none.
4. The default: 50%, and the report found in `phpunit.xml` or the usual places.

A path that a file of the app gives must be relative to the app folder and stay inside it. It must
not pass through a symbolic link:

- A `coverage.report` that is absolute, that leaves the app folder with `..`, or that passes through
  a link, makes Mortise ignore the whole `coverage` object, the limit too. The Boundary tab and
  `mortise check` say so.
- An `outputFile` of `phpunit.xml` that is absolute, leaves the app folder or passes through a link
  is skipped. Mortise then looks in the usual places. A usual place that is a link is skipped too.

Mortise reads a report of at most 64 MiB.

A report outside the app folder is named with `--coverage`, or with **Coverage report** in Settings.

## Reading

| The file | The rules |
|---|---|
| Does not exist | The defaults |
| Has no `rules` key | The defaults |
| Leaves out a key | The default of that key |
| Is not a JSON object, or its `rules` or `ci` cannot be read | The defaults, for the rules, `ci` and `coverage`. The Boundary tab says "mortise.json is not valid: `<message>`. The default rules apply until it is corrected." `mortise check` says the same on standard error |
| Has a `coverage` that cannot be read, or a limit over 100 | The rules and `ci` as read. `coverage` is ignored: the window's settings apply. The Boundary tab says "The coverage block of mortise.json is ignored: `<message>`. Coverage comes from Settings until it is corrected." `mortise check` says so on standard error |
| Has a `phpstan` that cannot be read | The rules, `ci` and `coverage` as read. `phpstan` is ignored. `mortise push` says so on standard error and sends no errors of PHPStan, unless `--phpstan` gives the report |
| Has a `tests` that cannot be read | The rules, `ci`, `coverage` and `phpstan` as read. `tests` is ignored. `mortise push` says so on standard error and sends no test durations, unless `--junit` gives the report |

`rules`, `rules.public-surface-only`, `rules.allowed-use`, `rules.allowed-use.modules`, `ci` and
`coverage` must each be a JSON object. A list in their place makes the file invalid. So does a list of
`rules.allowed-use.modules` that is not a list of strings. Larch stops on such a file, where Mortise
uses the defaults.

A key under `rules` that this version does not know, such as a rule of a newer version, is ignored.
The Boundary tab says "Mortise `<version>` does not know the rule "`<name>`" in mortise.json and
ignores it. `mortise check` of a newer version may report more." `mortise check` says the same on
standard error, and its exit code does not change. Mortise ignores the other keys of the file,
inside a rule too.

## Writing

Mortise writes `mortise.json` only when you change a rule, or **Fail CI when a rule breaks**, in the
Boundary tab. `mortise check` never writes it.

- When the file does not exist, Mortise asks first. The dialog "Create mortise.json in `<app>`?"
  says: "Mortise keeps the boundary rules of `<app>` in mortise.json in the app folder, so a team
  shares them. It is the only file Mortise writes into the app without a command." Nothing is
  written until **Create mortise.json**.
- When the file exists, the change is written at once.
- A change writes only the key it sets: `rules.no-circular-use`, `enabled` or `folders` of
  `rules.public-surface-only`, `enabled` or `modules` of `rules.allowed-use`, `rules.own-tables-only`,
  or `ci.fail`.
  Every other key stays as it was, in its place: `coverage`, `phpstan`, the other keys of `ci`, and keys under
  `rules` that this version of Mortise does not know. A key the file did not have is added at the end
  of its object.
- A change is written into the file as it is at that moment. A key that changed in the file since
  Mortise last read it, and that the change does not set, stays as the file has it.
- A default is written only when you change it. A key that the window added is removed again when
  the file reads the same without it, so off then on gives the file back. A key the file had before
  keeps its place and gets the default value.
- A new `allowed-use` object whose rule is off gets `"enabled": false`, because an object without
  `enabled` turns the rule on. When the file changed outside the window since its last
  save, Mortise treats every key in it as one the file had.
- When the file cannot be read as rules, a change writes every rule key, so that the file can be read again.
- When the file holds something that is not a JSON object, Mortise does not replace it. The save fails.
- The file is indented again with four spaces and ends with a line end, like the other JSON files of
  a Laravel app. The whitespace of the file is not kept: a list on one line comes out with one item per line.
- No secret is ever written to it. Credentials go to the credential store of the operating system.

After a save, Mortise reads the app again. A save that fails shows the toast
"The rules were not saved: `<error>`."

### The save through a temporary file

Mortise never writes `mortise.json` in place.

1. It writes the whole file to a temporary file beside it, in the app folder. The name of the
   temporary file starts with `.mortise.json.`, then random letters, and ends with `.tmp`.
2. It moves the temporary file over `mortise.json` in one step. This replaces the file on Windows too.

So the file is never half written, and no other file of the app is touched. Only a crash during the
save can leave the temporary file behind. This is deviation S28 in `docs/deviations.md`.

On macOS and Linux the temporary file gets the permissions a plain write gives, not those of a
private temporary file.

## Related pages

- [Boundary tab](/mortise/reference/boundary/)
- [How to add boundary rules](/mortise/how-to/add-boundary-rules/)
- [How to check the rules in CI](/mortise/how-to/check-rules-in-ci/)
- [Command line tool](/mortise/reference/command-line/)
- [About boundaries](/mortise/explanation/boundaries/)
