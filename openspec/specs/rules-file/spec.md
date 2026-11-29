# rules-file Specification

## Purpose
Defines the keys of `mortise.json` beyond the rules: whether a broken rule fails CI, the coverage settings a team shares, the PHPStan report that the window and `mortise push` read, and the JUnit report that `mortise push` reads.

## Requirements

### Requirement: ci.fail says whether a broken rule fails CI
`mortise.json` SHALL accept `ci.fail`, a boolean. When it is absent it SHALL read as `true`. The switch "Fail CI when a rule breaks" on S5.3 SHALL show it and write it through the save of the rules: through a temporary file beside the file, asking before the file is created, and keeping the other keys of the file and of `ci`.

#### Scenario: Turn the switch off
- **WHEN** the user turns off "Fail CI when a rule breaks" in an app whose `mortise.json` exists
- **THEN** `mortise.json` holds `"ci": { "fail": false }` and its other keys are unchanged

#### Scenario: No ci key
- **WHEN** `mortise.json` has no `ci` key
- **THEN** CI fails on a problem

### Requirement: The coverage object of mortise.json
`mortise.json` SHALL accept an optional `coverage` object with an optional `limit` (0 to 100) and an optional `report`: a relative path inside the app folder that passes through no link, judged as text before any file is asked for. A `coverage` that cannot be read, a limit over 100, or another `report`, SHALL be ignored on its own: the rules and `ci` stay as read, and the window says the coverage block is ignored.

#### Scenario: A limit over 100
- **WHEN** `mortise.json` sets custom rules and `"coverage": { "limit": 101 }`
- **THEN** the custom rules apply, the coverage comes from the settings, and a save keeps the rules and the coverage block

#### Scenario: A report outside the app folder
- **WHEN** `mortise.json` holds `"coverage": { "limit": 70, "report": "../clover.xml" }`
- **THEN** the coverage block is ignored with the reason, the limit comes from the settings, and the report is the one Mortise finds

### Requirement: The report that phpunit.xml names
A read without a named report SHALL take the `outputFile` of `<coverage><report><clover>` in `phpunit.xml`, else in `phpunit.xml.dist`, only when it is a relative path inside the app folder that passes through no link. Another `outputFile` SHALL be skipped as if the file were not there, and the read SHALL look in the usual places.

#### Scenario: An outputFile outside the app folder
- **WHEN** `phpunit.xml` names `outputFile="/tmp/clover.xml"` and `build/coverage/clover.xml` exists
- **THEN** the report is `build/coverage/clover.xml`

### Requirement: A report of the app is a regular file
A report that a file of the app names, or that Mortise finds in a usual place, SHALL be read only when it is a regular file of at most 64 MiB that is reached through no link. A report given with `--coverage` SHALL be read as it is.

#### Scenario: A usual place that is a link
- **WHEN** `clover.xml` in the app folder is a link to a clover report outside the app folder
- **THEN** the snapshot has no coverage report

### Requirement: The phpstan object of mortise.json
`mortise.json` SHALL accept an optional `phpstan` object with an optional `report`: the JSON report of PHPStan, as a relative path inside the app folder. Only a read that takes the static analysis SHALL look at it. A `phpstan` that cannot be read SHALL be ignored on its own: the rules, `ci` and `coverage` stay as read. Saving the rules from the window SHALL keep the object as it is.

#### Scenario: A phpstan that is a list
- **WHEN** `mortise.json` sets `"phpstan": ["build/phpstan.json"]` and `mortise push` reads the app
- **THEN** the snapshot has a fault with the message `phpstan is not a JSON object`, and no report is read

### Requirement: The tests object of mortise.json
`mortise.json` SHALL accept an optional `tests` object with an optional `junit`: the JUnit report, as a relative path inside the app folder. Only a read that takes the test durations SHALL look at it. A `tests` that cannot be read SHALL be ignored on its own: the rules, `ci`, `coverage` and `phpstan` stay as read. Saving the rules from the window SHALL keep the object as it is.

#### Scenario: A tests that is a text
- **WHEN** `mortise.json` sets `"tests": "build/junit.xml"` and `mortise push` reads the app
- **THEN** the snapshot has a fault with the message `tests is not a JSON object`, and no report is read

#### Scenario: A report outside the app folder
- **WHEN** `mortise.json` sets `"tests": { "junit": "../junit.xml" }` and `mortise push` reads the app
- **THEN** the file is not opened, the snapshot has a fault that names it, and every module has null `test_duration_ms`

### Requirement: Each section of mortise.json is an object
`rules`, `rules.public-surface-only`, `rules.allowed-use`, `rules.allowed-use.modules`, `ci` and `coverage` SHALL be read only from JSON objects. A list in their place SHALL NOT be read field by field. Each list of `rules.allowed-use.modules` SHALL be a list of strings. A value of another type SHALL make the file read as invalid, with the defaults and the parser's message.

#### Scenario: A list for ci
- **WHEN** `mortise.json` holds `"ci": [false]`
- **THEN** the file reads as invalid and CI fails on a problem

#### Scenario: A list for allowed-use
- **WHEN** `mortise.json` holds `"rules": { "allowed-use": { "modules": ["Audit"] } }`
- **THEN** the file reads as invalid and the defaults apply

### Requirement: Which coverage setting wins
For the coverage limit and for the coverage report, a read SHALL use the first that is set of: the value given for the read (a flag of `mortise check`), the `coverage` object of `mortise.json`, the setting of the window, the default. The order SHALL live in the read of `mortise-core` only.

#### Scenario: The file wins over the window
- **WHEN** `mortise.json` sets a limit of 70 and the window's setting is 10
- **THEN** the snapshot's coverage limit is 70

#### Scenario: A flag wins over the file
- **WHEN** `mortise.json` sets a limit of 70 and `--coverage-limit 30` is given
- **THEN** the snapshot's coverage limit is 30

### Requirement: Saving the rules keeps the coverage
Saving the rules from the window SHALL keep the `coverage` object of `mortise.json` as it is.

#### Scenario: Change a rule
- **WHEN** the user changes a rule in an app whose `mortise.json` sets `coverage`
- **THEN** the `coverage` object is unchanged after the save

### Requirement: rules.allowed-use lists the modules each module may use
`mortise.json` SHALL accept an optional `rules.allowed-use` object with `enabled` (a boolean, `true` when absent) and `modules` (an object from a module name to a list of module names, empty when absent). nwidart/larch reads the same key. Without the key the rule SHALL check nothing, and a save SHALL NOT add it. A save SHALL keep `enabled` and every list.

#### Scenario: No key
- **WHEN** `mortise.json` has no `allowed-use` key
- **THEN** the app reads as before: no allowed use result and no finding of it

#### Scenario: A save keeps the lists
- **WHEN** the rules of an app whose key lists Audit and History are saved
- **THEN** `mortise.json` holds the same lists for Audit and History

### Requirement: What the allowed use rule checks
When `rules.allowed-use.enabled` is `true`, each link from a module with a list to a module that its list does not name SHALL be a problem of the check `AllowedUse`, counted on the module that uses. An empty list SHALL mean that the module may use no module. A module without a list SHALL NOT be checked. A link from or to a module that is off SHALL break nothing. The check SHALL count as a rule, and its result SHALL count the modules of the app that have a list.

#### Scenario: The fixture layered
- **WHEN** Mortise reads `fixtures/layered`, where Audit has an empty list and uses Billing, History uses only Audit, Billing and Legacy, which is off, Ingest has no list, and Legacy is off with an empty list
- **THEN** the one problem is on Audit for Billing, with 2 files

#### Scenario: The rule off
- **WHEN** `rules.allowed-use.enabled` is `false`
- **THEN** the rule gives no result and no finding, and the lists are kept

### Requirement: A name in allowed-use that is no module is a warning
When the rule allowed use runs, each name in the key that is no module of the app, as a module with a list or in a list, SHALL be one warning of the check `AllowedUse`, with no module. A module that is off SHALL count as a module of the app.

#### Scenario: A typing mistake
- **WHEN** the list of History in `fixtures/layered` names Reports, which is no module
- **THEN** one warning names Reports

### Requirement: The window has the switch of the rule allowed use
The rules box of S5.3 SHALL have the switch "A module uses only the modules of its list", with a line
under it that counts the modules of the app with a list. The switch SHALL write
`rules.allowed-use.enabled` and keep every list. Without the key the switch SHALL be off and the line
SHALL read "No module has a list yet. Write the lists in mortise.json, under allowed-use." The window
SHALL NOT edit the lists. The first change SHALL ask before `mortise.json` is created.

#### Scenario: No key
- **WHEN** the user opens the Boundary of all modules of an app without `rules.allowed-use`
- **THEN** the switch is off and the line says that no module has a list

#### Scenario: Turn the rule off
- **WHEN** the user turns the switch off in `fixtures/layered`
- **THEN** `mortise.json` holds `"enabled": false` and the 3 lists, and no link breaks a rule

### Requirement: rules.own-tables-only turns on the rule own tables only
`mortise.json` SHALL accept an optional boolean `rules.own-tables-only`. The rule SHALL be off when the key is absent, so that an upgrade does not fail a build that passed. A save SHALL NOT add the key while the rule stays off.

#### Scenario: No key
- **WHEN** `mortise.json` has no `own-tables-only` key
- **THEN** the rule gives no result and no finding

### Requirement: A module owns the tables its migrations create
A module SHALL own a table when a migration directly in its migrations folder creates it with `Schema::create` in its `up` method, by a string literal. A table that no module creates SHALL belong to the app and give no finding. A module SHALL never read its own table, also when another module creates it too.

#### Scenario: A table of the app
- **WHEN** a module of `fixtures/tables` reads `users`, which only the app's own migrations create
- **THEN** the read gives no finding

### Requirement: What reads a table
A file of a module outside its tests SHALL read a table when it names it by a string literal in `DB::table`, `Schema::table`, `->from`, a join that takes a table and a second argument, or the protected or public `$table` property of a model, named or anonymous. The name SHALL be the text before ` as `: ASCII letters, digits and `_ $ . -`, at most 255 characters. A name built at run time and raw SQL SHALL read nothing.

#### Scenario: A name built at run time
- **WHEN** a file calls `DB::table($name)`, `DB::table('invoice'.'s')` or `DB::select('select * from invoices')`
- **THEN** it reads no table

### Requirement: What the rule own tables only checks
When the rule is on, each pair of a module and another module whose tables it reads SHALL be one problem of the check `OwnTablesOnly`, counted on the module that reads, with the detail `ReadsTables`: the other module, how many files, and the tables, sorted. A module that is off SHALL read and own nothing that counts. The check SHALL count as a rule, and its result SHALL count the modules of the app.

#### Scenario: The fixture tables
- **WHEN** Mortise reads `fixtures/tables`, where Checkout reads tables of Billing and of Orders in each form, its test reads a table of Billing, and Legacy, which is off, reads a table of Billing
- **THEN** there are two problems on Checkout: Billing with 2 files and the tables invoices and payments, and Orders with 2 files and the table orders

### Requirement: The window has the switch of the rule own tables only
The rules box of S5.3 SHALL have the switch "A module reads only the tables its migrations create", which writes `rules.own-tables-only`. Each module that reads tables of another SHALL be a row of "Links that break a rule": "Checkout reads Billing tables", with its files. The Boundary of either module SHALL say which tables the one reads of the other. The finding SHALL show in the Findings list and the Summary as the other findings do.

#### Scenario: Turn the rule off
- **WHEN** the user turns the switch off in `fixtures/tables`
- **THEN** `mortise.json` holds `"own-tables-only": false`, and no link breaks a rule
