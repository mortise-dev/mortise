# push-document Specification

## Purpose
Defines the push document: the one read of an app that `mortise push` sends to Mortise Cloud, version 1.

## Requirements

### Requirement: The core builds the push document behind a feature
`mortise-core` SHALL build the push document in its folder `push/`, compiled only with the feature `push`. The feature SHALL add no dependency. `SCHEMA_VERSION` SHALL be a public constant, `1`.

#### Scenario: The window's build
- **WHEN** `mortise-app` is built
- **THEN** `mortise-core` is built without the feature `push`

### Requirement: The projection keeps no machine detail
The push document SHALL hold the snapshot of the app without `root`, `app_url`, `app_env`, `git` and `package_data`. Every path in it SHALL be relative to the app folder with `/` between parts, on every platform: the layout's folders, module folders, the coverage report, the file of each reference and the file or folder of each finding. `uncommitted` SHALL be null for every module. `churn` SHALL be null for every module when the clone is shallow, and so SHALL `co_changes`.

#### Scenario: A shallow clone
- **WHEN** the document of shop-api is built with `git.shallow` true
- **THEN** no member holds an absolute path, and `churn` and `uncommitted` are null for each module

#### Scenario: Modules outside the app folder
- **WHEN** the modules folder and the statuses file lie beside the app
- **THEN** the serialized document holds no part of their absolute path, and their paths, the reference files and the finding files start with `../`

#### Scenario: A report outside the app folder
- **WHEN** the coverage report lies in a folder beside the app
- **THEN** its path in the document starts with `../`

### Requirement: The shape is frozen by a test
A test SHALL serialize the document of `fixtures/shop-api` with a fixed envelope and compare it with a committed file. The same document SHALL be valid against the cloud's `push-document-1.schema.json`, and SHALL hold every member of the cloud's `example-shop-api.json` with the same value, except `churn`. A change that removes or renames a member or changes its type SHALL raise `SCHEMA_VERSION`.

#### Scenario: A renamed member
- **WHEN** a field of a type in the document is renamed
- **THEN** the committed file and the cloud's example no longer match, and the test fails

### Requirement: The schema has one public copy
The repository SHALL keep the JSON Schema of the push document once, as `website/public/schema/push-document-1.json`. The docs site SHALL publish it at its `$id`, `https://mortise-dev.github.io/mortise/schema/push-document-1.json`. The tests SHALL read that file. A new schema version SHALL get a new file, and the file of an older version SHALL stay.

#### Scenario: The shape test
- **WHEN** the shape test validates a document
- **THEN** it loads the schema from `website/public/schema/` and checks that the `$id` is the public URL

### Requirement: The size limits of the contract
The core SHALL report when a document has more than 2,000 modules, 50,000 links, 100,000 references or 50,000 findings, or a path or a class name of a reference longer than 1,024 characters. The paths are `app_path`, the layout's folders, module folders, the coverage report, reference files and finding files. The core SHALL also report when `rules.allowed_use.modules` has more than 2,000 lists, a list of more than 2,000 entries, or a module name or an entry longer than 255 characters.

#### Scenario: A long class name
- **WHEN** a module names a class of another module with a name of 1,100 characters
- **THEN** the document is over a limit, and the limit names the class

### Requirement: A module carries its accepted surface
Each module of the push document SHALL carry its accepted public surface as the member `surface`: an object with `classes`, `routes` and `commands`, or null when it has none. The member SHALL be added without raising `SCHEMA_VERSION`, because the contract raises it only for a member that is removed, renamed or changes type.

#### Scenario: The document of shop-api
- **WHEN** the document of shop-api is built
- **THEN** Users has a `surface` with one class, every other module has a null `surface`, and the document is valid against `push-document-1.schema.json`

### Requirement: A module carries its public classes
Each module of the push document SHALL carry the member `public_classes`: the full names of the classes that the module declares outside its tests and that another module may name under the rule public surface only, sorted by byte order. The test SHALL be the one that sets `internal` on a reference. The member SHALL be null when the rule is off or the module is off.

#### Scenario: The document of shop-api
- **WHEN** the document of shop-api is built
- **THEN** Users lists `Modules\Users\Contracts\UserLookup` from its accepted surface, Billing lists the two classes of `Contracts` and the three of `Events`, and a class is in a list exactly when a reference to it is not internal

#### Scenario: A class that a reference cannot reach
- **WHEN** a module declares a class in a test file, in the namespace of another module, or lists a class in `surface.classes` that no file declares
- **THEN** the class is not in its list

### Requirement: A public class is listed once, as declared
An entry of `public_classes` SHALL keep the spelling of its declaration. A class declared in two cases SHALL be listed once, in the first spelling by byte order.

#### Scenario: A declaration in another case
- **WHEN** Billing has the namespace `Modules\Billing` and declares `modules\billing\Events\Refunded`, and declares `Contracts\Gateway` and `Contracts\gateway`
- **THEN** its list has `modules\billing\Events\Refunded` and `Modules\Billing\Contracts\Gateway`, and not `Modules\Billing\Contracts\gateway`

### Requirement: The public classes need no new schema version
The schema SHALL describe `public_classes` and SHALL NOT require it, and `SCHEMA_VERSION` SHALL stay 1. The member SHALL be null for a module with more than 1,000 public classes or one name longer than 1,024 characters. The core SHALL NOT cut the list and SHALL NOT report a limit for it.

#### Scenario: A document without the member
- **WHEN** `public_classes` is removed from every module of the document of shop-api
- **THEN** the document is valid against `push-document-1.schema.json`

#### Scenario: A module over the limit
- **WHEN** a module has 1,001 public classes, or one with a name of 1,025 characters
- **THEN** its `public_classes` is null, and the list of every other module stays

#### Scenario: The rule allowed use over a limit
- **WHEN** `rules.allowed_use.modules` has 2,001 lists, a list of 2,001 entries, or a name of 256 characters
- **THEN** the document is over a limit, and the limit names the count or the name

### Requirement: A module carries its static analysis counts
Each module of the push document SHALL carry `static_analysis`: `errors`, the messages of the PHPStan JSON report in files under the module's folder, and `baseline`, the sum of `count` of the baseline entries whose `path` is under it. Each SHALL be null when its file was not read, and the member SHALL be null when both are. The document SHALL hold no message, path or rule identifier of PHPStan. The core SHALL NOT run PHPStan.

#### Scenario: The document of shop-api
- **WHEN** the document of shop-api is built with its report and its baseline
- **THEN** Billing has 3 errors and 3 baseline entries, Users has 0 errors and 4 baseline entries, and the file of the app itself that both files name counts for no module

#### Scenario: A report made in a container
- **WHEN** the report names `/var/www/html/Modules/Billing/app/Models/Invoice.php` and the app is in another folder on this computer
- **THEN** the file counts for Billing, by the rule that matches a file of the coverage report to a module

#### Scenario: The app folder of the report is given
- **WHEN** the read is given `/var/www/html` as the app folder of the machine that made the reports
- **THEN** the counts of Billing stay; given `/var/www`, no file of the coverage, PHPStan or JUnit report counts for Billing

#### Scenario: A read that takes no static analysis
- **WHEN** the window or `mortise check` reads an app with a report and a baseline
- **THEN** neither file is read and `static_analysis` is null for each module

### Requirement: Where the report and the baseline of PHPStan come from
The report SHALL be the one given for the read, else the one that `phpstan.report` of `mortise.json` names. The baseline SHALL be each include of `phpstan.neon`, or of `phpstan.neon.dist` when there is no `phpstan.neon`, whose name ends in `baseline.neon`; without one, `phpstan-baseline.neon` in the app folder. An entry path SHALL be relative to the folder of its baseline.

#### Scenario: The report named in mortise.json
- **WHEN** `mortise.json` sets `"phpstan": { "report": "build/phpstan.json" }` and no report is given
- **THEN** the errors come from that file

### Requirement: A path from a file of the app stays inside the app folder
A path that `phpstan.report` of `mortise.json` or an include of the config holds SHALL be relative, SHALL stay inside the app folder and SHALL pass through no link. A link SHALL NOT be followed to judge it. The core SHALL NOT open another path and SHALL give a fault for it. The check SHALL be made on the text of the path before any access to a disk or a network. A report given for the read MAY be anywhere.

#### Scenario: A path that leads out
- **WHEN** `mortise.json` names the report `../phpstan.json`, or the config includes `../team-baseline.neon`, an absolute path, or a path on a server
- **THEN** the file is not opened, the snapshot has a fault that names the path as written, and that count is null for each module

### Requirement: A baseline and a config are read in one form only
The core SHALL read a baseline only in the form that `phpstan analyse --generate-baseline` writes, and an empty file as an empty baseline. It SHALL read only the `includes` of a config, as a list with one file on each line. Any other line of a baseline or of that list SHALL give a fault that names the line, and null `baseline` for each module. The core SHALL NOT read either file in part.

#### Scenario: A baseline with another line
- **WHEN** a baseline has an entry without a `count`, an entry between `{` and `}`, a value whose quotes do not end, or a key after the list
- **THEN** the snapshot has a fault with the number of that line, and `baseline` is null for each module

#### Scenario: An includes list in another form
- **WHEN** the config sets `includes: [a.neon, b-baseline.neon]` or `includes: broken`
- **THEN** the snapshot has a fault that names the config, `baseline` is null, and `phpstan-baseline.neon` does not stand in

### Requirement: A file of PHPStan that cannot be read gives a fault
A report, a baseline, a config or a `phpstan` object of `mortise.json` that cannot be read SHALL give a fault in the snapshot and SHALL NOT fail the read. A report that cannot be read SHALL give null `errors` for each module. A baseline or a config that cannot be read SHALL give null `baseline` for each module, also when another baseline was read. Only a regular file of at most 64 MiB SHALL be opened.

#### Scenario: A report that is not JSON
- **WHEN** the report given holds the text output of PHPStan
- **THEN** the snapshot has a fault that names the file, each module has null `errors`, and `baseline` stays

#### Scenario: A config that cannot be read
- **WHEN** `phpstan.neon` is there and is not UTF-8
- **THEN** the snapshot has a fault that names the config, `baseline` is null for each module, and no other config stands in

#### Scenario: A file that is no regular file
- **WHEN** the report is a folder, a pipe or a device, or is larger than 64 MiB, or `phpstan-baseline.neon` is a folder
- **THEN** it is not read, and the snapshot has a fault that names it

#### Scenario: An included baseline that is not there
- **WHEN** `phpstan.neon` includes `gone-baseline.neon`, which does not exist, and no report is read
- **THEN** the snapshot has a fault that names the file, and `static_analysis` is null for each module

### Requirement: The static analysis needs no new schema version
The schema SHALL describe `static_analysis` and SHALL NOT require it, and `SCHEMA_VERSION` SHALL stay 1. Each count SHALL be an integer from 0 to 4,294,967,295 or null. The schema SHALL refuse an object whose two counts are null.

#### Scenario: A document without the member
- **WHEN** `static_analysis` is removed from every module of the document of shop-api
- **THEN** the document is valid against `push-document-1.schema.json`

### Requirement: The snapshot carries the pairs of modules that change together
The snapshot SHALL carry the member `co_changes`: for each pair of modules, the commits of the 30 days of `churn` that change a file in the folders of both, from the git walk of `churn`. Each entry SHALL be `{ "modules": [a, b], "commits": n, "linked": bool }`, with the two names in byte order. `linked` SHALL be true when a link joins the two modules in either direction.

#### Scenario: Two modules without a link
- **WHEN** 3 commits of the last 30 days change a file in Billing and a file in Catalog, and no link joins the two
- **THEN** `co_changes` holds `{ "modules": ["Billing", "Catalog"], "commits": 3, "linked": false }`

### Requirement: Pairs that are not known are null
`co_changes` SHALL be null when the clone is shallow, the folder is in no git repository, or git cannot give the commits or their files. A path that git would quote, or that starts with a line break, SHALL count as any other path. The first commit of a repository SHALL count whatever `log.showRoot` says.

#### Scenario: A shallow clone
- **WHEN** the document is built with `git.shallow` true
- **THEN** `co_changes` is null

#### Scenario: A clone that cannot download its history
- **WHEN** a clone without the folders of older commits cannot reach its remote
- **THEN** `co_changes` is null, not an empty list

#### Scenario: A file name that git quotes
- **WHEN** the commits change a file with a quote in its name
- **THEN** they count for the pair as any other commit

#### Scenario: A first commit with its files hidden
- **WHEN** `log.showRoot` is false and the first commit of the repository, in the 30 days, changes two modules
- **THEN** the commit counts for the pair and for the churn of both modules

### Requirement: Only the pairs that say something are sent
A commit that changes more than 10 modules SHALL count for no pair. Two folders that carry one module name SHALL count as one module. A pair with fewer than 3 commits SHALL be left out. The pairs SHALL be sorted by commits, most first, then by the names, and only the first 100 SHALL be sent. The member SHALL be an empty list when no pair is left.

#### Scenario: A pair below the minimum
- **WHEN** 2 commits change two modules together
- **THEN** `co_changes` does not hold the pair

#### Scenario: A commit across the app
- **WHEN** a commit changes a file in 11 modules
- **THEN** it counts for no pair

#### Scenario: More than 100 pairs
- **WHEN** 150 pairs have 3 commits or more
- **THEN** `co_changes` holds the 100 pairs with the most commits

### Requirement: The pairs of modules need no new schema version
The schema SHALL describe `snapshot.co_changes` as a list of at most 100 entries or null, and SHALL NOT require it. An entry SHALL require `modules`, two different names, `commits`, an integer of at least 1, and the boolean `linked`. `SCHEMA_VERSION` SHALL stay 1 and the `$id` SHALL NOT change.

#### Scenario: A document without the member
- **WHEN** `co_changes` is removed from the snapshot of the document of shop-api
- **THEN** the document is valid against `push-document-1.schema.json`

### Requirement: A module carries its patch coverage
The core SHALL give `patch_coverage` of each module as `{ covered, statements }` for a checkout on a pull request. Of the `stmt` lines that the Clover report lists for the files of the module, `statements` SHALL count those that the checkout adds or changes against the base commit, and `covered` those whose `count` is over 0. A file SHALL belong to a module by the rule of `coverage`. The member SHALL hold no path and no line number.

#### Scenario: A tested and an untested method
- **WHEN** a pull request changes a comment of a file of Billing, deletes a statement, and adds one method with two statements that a test runs and one method with one statement that no test runs
- **THEN** Billing has `patch_coverage` `{ "covered": 2, "statements": 3 }`

#### Scenario: An app in a folder of the repository
- **WHEN** the app folder is below the top of the repository and the report was made in a container
- **THEN** the changed files are matched to the files of the report by their path from the app folder

### Requirement: The patch coverage counts added and changed statements only
A deleted line, a changed line that is no statement, a file outside every module and a file that the report does not list SHALL count nowhere. A module without a changed statement that the report lists SHALL have `{ "covered": 0, "statements": 0 }`. The lines SHALL be compared with the commit where the history of the checkout left that of the base commit, with rename detection off.

#### Scenario: Files that count nowhere
- **WHEN** the pull request also adds a file outside the modules that the report lists, and a file in Catalog that the report does not list
- **THEN** no module counts the first file, and Catalog has `{ "covered": 0, "statements": 0 }`

#### Scenario: Files that git shows in another form
- **WHEN** the pull request adds a file that `.gitattributes` marks `-diff`, replaces a link with a file, and adds a file with a quote in its name
- **THEN** the statements of each file count

#### Scenario: A file moved to another module
- **WHEN** the pull request moves a file with two statements from Catalog to Inventory
- **THEN** Inventory counts both statements

#### Scenario: A base branch that went on
- **WHEN** the base commit removes a line that the checkout still has
- **THEN** that line does not count as added

### Requirement: The patch coverage is null when it cannot be computed
`patch_coverage` SHALL be null for each module when the envelope names no pull request, the snapshot has no coverage report, the clone is shallow, the report lists no `stmt` line, or git cannot compare the checkout with the base commit. Git SHALL download nothing for it. A module outside the app folder SHALL have null. The lines SHALL come from the read of the report that gives `coverage`, only when that read asks for them.

#### Scenario: A clone without file contents
- **WHEN** the clone was made with `--filter=blob:none` and lacks the files of the base commit
- **THEN** the read gives the reason, downloads nothing, and each module has null `patch_coverage`

#### Scenario: A report without lines
- **WHEN** the report has the `metrics` of each file and no `line`
- **THEN** each module has null `patch_coverage`

### Requirement: The patch coverage needs no new schema version
The schema SHALL describe `patch_coverage` with the shape of `coverage`, or null, and SHALL NOT require it. `SCHEMA_VERSION` SHALL stay 1 and the `$id` SHALL NOT change.

#### Scenario: A document without the member
- **WHEN** `patch_coverage` is removed from every module of the document of shop-api
- **THEN** the document is valid against `push-document-1.schema.json`

### Requirement: A module carries its test duration
Each module of the push document SHALL carry `test_duration_ms`: the sum of the `time` of the `<testcase>` elements of the JUnit report whose `file` is under the module's folder, by `in_folder`, the rule of the coverage report, rounded to whole milliseconds. The member SHALL be 0 for a module without a test case in the report, and null for every module when the read takes no test durations or no report is given or named.

#### Scenario: The PHPUnit report of shop-api
- **WHEN** shop-api is read with `build/junit.xml`, written in a container
- **THEN** Billing has 243, Catalog 2 from 1.45 and 0.05 ms, and every other module 0, and the test of the app itself counts nowhere

#### Scenario: The Pest report of shop-api
- **WHEN** shop-api is read with `build/pest-junit.xml`
- **THEN** Billing has 32 and Users 250, a test whose name holds the path of a file of Users counts for Billing, and a PHPUnit class that Pest names by its class counts nowhere

#### Scenario: A read that does not ask
- **WHEN** the window reads shop-api
- **THEN** no JUnit report is opened and every module has null `test_duration_ms`

### Requirement: Where the JUnit report comes from and how a test case is placed
The report SHALL be the one given for the read, else the one that `tests.junit` of `mortise.json` names, which SHALL pass `inside_app`. Only a test case inside a `testsuite` SHALL count. Its `file` SHALL name a file that ends in `.php`, after Pest's `::` and the name of the test that follow `.php` are cut; any other test case SHALL count nowhere. One without a `time` SHALL count 0. The times SHALL be added in nanoseconds and rounded to milliseconds once, half up.

#### Scenario: The report that mortise.json names
- **WHEN** `mortise.json` sets `"tests": { "junit": "build/junit.xml" }` and no report is given
- **THEN** Billing has 243

### Requirement: A JUnit report that cannot be read gives a fault
A report that is no regular file, is not XML, ends before its elements close, has a root element other than one `testsuites` or `testsuite`, has no `testsuite` element, has an attribute of a test case that cannot be read, or has a test case whose `time` is no finite number of seconds that is not negative, and a `tests` object of `mortise.json` that cannot be read, SHALL give a fault in the snapshot and SHALL NOT fail the read. Every module SHALL then have null `test_duration_ms`.

#### Scenario: The report of PHPStan given as the JUnit report
- **WHEN** shop-api is read with `build/phpstan.json` as the JUnit report
- **THEN** the snapshot has a fault with the message `its root element is not testsuites or testsuite`, and every module has null `test_duration_ms`

### Requirement: The test duration needs no new schema version
The schema SHALL describe `test_duration_ms` as an integer from 0 to 4,294,967,295, or null, and SHALL NOT require it. `SCHEMA_VERSION` SHALL stay 1 and the `$id` SHALL NOT change.

#### Scenario: A document without the member
- **WHEN** `test_duration_ms` is removed from every module of the document of shop-api
- **THEN** the document is valid against `push-document-1.schema.json`

### Requirement: The schema describes and bounds the rule allowed use
The schema SHALL describe `rules.allowed_use` as an object, never null, that requires the boolean `enabled` and the object `modules`. It SHALL NOT require the member. `modules` SHALL have at most 2,000 members, each an array of at most 2,000 strings. A member name and a string SHALL have at most 255 characters. `SCHEMA_VERSION` SHALL stay 1 and the `$id` SHALL NOT change.

#### Scenario: A name that is no module
- **WHEN** a member name or an entry is empty, or names no module of the app
- **THEN** the document is valid against `push-document-1.schema.json`

#### Scenario: A value of the wrong type
- **WHEN** `enabled` is `"yes"`, `modules` is an array, or an entry is a number
- **THEN** the document is not valid against `push-document-1.schema.json`

#### Scenario: A value over a limit
- **WHEN** `modules` has 2,001 lists, a list of 2,001 entries, or a name of 256 characters
- **THEN** the document is not valid against `push-document-1.schema.json`

### Requirement: The allowed use rule needs no new schema version
The push document SHALL carry the check `AllowedUse`, its details `OutsideAllowedUse` and `UnknownAllowedModule`, and the member `rules.allowed_use` when `mortise.json` has the key, without raising `SCHEMA_VERSION`. The contract allows a new `Check` variant and an optional member. `rules.allowed_use` SHALL be left out when the file has no key.

#### Scenario: The fixture layered
- **WHEN** the document of `fixtures/layered` is built
- **THEN** it is valid against `push-document-1.schema.json`, `schema_version` is 1, and the first finding has the check `AllowedUse` and the detail `OutsideAllowedUse` with `of` Billing

#### Scenario: The fixture shop-api
- **WHEN** the document of `fixtures/shop-api`, which has no `mortise.json`, is built
- **THEN** it equals the committed file, with no `allowed_use` member

### Requirement: The commit time and the backfill member need no new schema version
The push document SHALL carry `git.committed_at`, a string or null, and `backfill`, null or an object with the integers `position` and `of`, both from 1, without raising `SCHEMA_VERSION`. The schema SHALL require neither member, so a document of Mortise 1.0.0 stays valid. When `backfill` is an object, the schema SHALL require `git.committed_at` to be a string, and `git.pull_request` and `environment` to be null.

#### Scenario: The document of shop-api
- **WHEN** the document of shop-api is built with a commit time and no backfill
- **THEN** it equals the committed file, with `git.committed_at` and a null `backfill`, and it is valid with and without the two members

#### Scenario: A backfill document of a pull request
- **WHEN** `backfill` is an object and `git.pull_request` is a number, `git.committed_at` is null or `environment` is set
- **THEN** the document is not valid against `push-document-1.schema.json`

### Requirement: The rule own tables only needs no new schema version
The push document SHALL carry the check `OwnTablesOnly`, its detail `ReadsTables` and the member `rules.own_tables_only` without raising `SCHEMA_VERSION`. `rules.own_tables_only` SHALL be left out while the rule is off. The schema SHALL describe the member as an optional boolean, and `ReadsTables` as an object that requires `of`, `files` and `tables`: at least one table name, each once, of 1 to 255 ASCII letters, digits and `_ $ . -`.

#### Scenario: The fixture tables
- **WHEN** the document of `fixtures/tables` is built
- **THEN** it is valid against `push-document-1.schema.json`, `schema_version` is 1, `rules.own_tables_only` is true, and the first finding has the check `OwnTablesOnly` and the detail `ReadsTables` with `of` Billing

#### Scenario: A table name the core never reads as one
- **WHEN** `tables` is empty, or holds an empty name, a name with a line break, a name of 256 characters or one name twice
- **THEN** the document is not valid against `push-document-1.schema.json`
