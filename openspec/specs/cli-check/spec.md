# cli-check Specification

## Purpose
Defines `mortise check`, the command line tool that checks the boundary rules of one app at one commit.

## Requirements

### Requirement: The tool reads without the optional features of the core
The binary `mortise` of the crate `mortise-cli` SHALL depend on `mortise-core` with `default-features = false`. It SHALL run no PHP, need no window system and write nothing in the app.

#### Scenario: Build the tool alone
- **WHEN** `cargo build -p mortise-cli` runs on a Linux machine without window libraries
- **THEN** the build succeeds and `mortise-core` is built with no feature

#### Scenario: Check an app
- **WHEN** `mortise check` reads an app
- **THEN** no file of the app is created or changed, and no PHP runs

### Requirement: Check reports problems first, each with its place
`mortise check [PATH]` SHALL read the app in `PATH`, or in the current folder, and print its findings in the order of `Findings`: problems first. In the text format each line SHALL give the place (a path relative to the app with `/` separators, and the line when there is one), the severity and the sentence. A finding of files that read internal classes SHALL give one line per file. A summary line SHALL follow.

#### Scenario: The fixture shop-api
- **WHEN** `mortise check fixtures/shop-api` runs
- **THEN** it prints one line for the circle between Checkout and Shipping, one line for each of the three files of Checkout that read `Modules\Billing\Models\Invoice`, the coverage warning of Notifications, and the summary, and exits 1

### Requirement: Three formats
`--format` SHALL accept `text` (the default), `json` and `github`. `json` SHALL print `Findings` as serde writes it and nothing else on standard output. `github` SHALL print each line of the text format as a GitHub Actions workflow command, `::error` for a problem and `::warning` for a warning, with `file` and `line` when the place is a file, the check as `title`, and the escapes of the runner.

#### Scenario: JSON
- **WHEN** `mortise check --format json` runs on shop-api
- **THEN** standard output parses as the `Findings` that `read_app` gives for shop-api

#### Scenario: GitHub
- **WHEN** `mortise check --format github` runs on shop-api
- **THEN** each of the three files that read `Invoice` gets its own `::error file=...,line=...` line, and the coverage warning has no `file`

### Requirement: The app folder of the coverage report is given with a flag
`mortise check` SHALL take `--report-root <folder>`, the app folder on the machine that wrote the coverage report as an absolute Unix folder. A file of the report SHALL then count for a module by the rule of `mortise push --report-root`. A value that does not start with `/` SHALL be a usage error before any read.

#### Scenario: A report of another folder
- **WHEN** `mortise check --fail-on warnings --report-root /srv/shop` runs on a copy of shop-api without problems, whose report names files under `/var/www/html`
- **THEN** no file of the report counts, no module is under the coverage limit, and the exit code is 0

#### Scenario: A relative folder
- **WHEN** `mortise check --report-root .` runs
- **THEN** standard error says that the flag takes an absolute Unix folder, and the exit code is 2

### Requirement: Exit codes
`mortise check` SHALL exit 0 when no finding fails the check, 1 when one does, 2 on a usage error or a report given with `--coverage` that cannot be read as clover, 3 when the folder cannot be read as an app, and 5 when the report cannot be written to standard output for a reason other than a closed pipe. A problem fails the check; a warning fails it only with `--fail-on warnings`. Code 4 SHALL stay unused by `check`.

#### Scenario: No problem
- **WHEN** both rules are off in `mortise.json` and the only finding is a warning
- **THEN** the exit code is 0, and 1 with `--fail-on warnings`

#### Scenario: A usage error
- **WHEN** `--format sarif` is given
- **THEN** the tool prints the error on standard error and exits 2

#### Scenario: A given report that is no clover report
- **WHEN** `--coverage` names a file without a `coverage` element
- **THEN** the tool exits 2 and uses no other report

#### Scenario: Not an app
- **WHEN** `PATH` is an empty folder
- **THEN** the tool prints the read error on standard error and exits 3

### Requirement: Content of the app cannot start a line
Every value from the app or the command line that the tool prints, on standard output or standard error, SHALL have its control characters and line separators escaped. The github format SHALL also escape `%`, carriage returns and line ends as the GitHub runner reads them.

#### Scenario: A line end in a statuses entry
- **WHEN** `modules_statuses.json` lists an entry whose name holds a line end followed by `::error::`
- **THEN** no line of the output starts with `::error::` from that entry

### Requirement: Fail CI can be turned off
When `ci.fail` in `mortise.json` is `false`, `mortise check` SHALL print the same report, say on standard error that the check passes, and exit 0 where it would exit 1.

#### Scenario: A problem with ci.fail off
- **WHEN** `mortise.json` sets `"ci": { "fail": false }` and the app has problems
- **THEN** the problems are printed and the exit code is 0

### Requirement: The check judges one commit
`mortise check` SHALL NOT read or write a baseline, compare with another branch or commit, call the GitHub API, write SARIF, or store any history of reads. The list of findings accepted in Mortise Cloud SHALL be asked on each run and kept nowhere.

#### Scenario: A problem that was there before
- **WHEN** a problem exists on the base branch too
- **THEN** `mortise check` reports it and fails as for a new one

### Requirement: Paths are written the same on every platform
Every path in the output of `mortise check`, in each format, SHALL be relative to the app folder with `/` between its parts on Linux, macOS and Windows. `.` and `..` SHALL be resolved by name before the test for inside the app. A path outside the app folder SHALL be written whole, with `/` between its parts and a Windows prefix kept: `D:`, or `//server/share` for a UNC path. A verbatim drive or share SHALL be written as the ordinary path it names; any other verbatim path SHALL keep its `\`.

#### Scenario: A file inside the app on Windows
- **WHEN** `mortise check fixtures/shop-api` runs on Windows
- **THEN** the circle is placed on `Modules/Checkout/app/Listeners/RequestShipment.php:6`, and no line holds a backslash in its path

#### Scenario: A modules folder outside the app
- **WHEN** the modules folder is `D:\shared\Modules` and the app is in `C:\ci\app`
- **THEN** the folder is written `D:/shared/Modules`, and on Unix `/shared/Modules` is written `/shared/Modules`

#### Scenario: A modules folder above the app
- **WHEN** `config/modules.php` sets `base_path('../shared/Modules')` and the app is in `/ci/app`
- **THEN** the folder is written `/ci/shared/Modules`, not `../shared/Modules`

#### Scenario: A modules folder on a share or a verbatim path
- **WHEN** the app is in `\\server\share\repo` and the modules folder is `\\server\share\shared\Modules` or `\\?\D:\shared\Modules`
- **THEN** the folder is written `//server/share/shared/Modules` or `D:/shared/Modules`, and the push document writes the first as `../shared/Modules`

#### Scenario: A broken module.json in json
- **WHEN** the job checks a copy of shop-api whose `Modules/Catalog/module.json` is not JSON, in the json format
- **THEN** the `file` of the one `InvalidManifest` finding is `Modules/Catalog/module.json`

### Requirement: CI runs the built tool on three platforms
A CI job SHALL build `mortise` alone on Linux, macOS and Windows and run it on the fixture shop-api: `check` in the text, github and json formats, `check` in json on a copy with a broken `module.json`, `check` on a folder that is not an app, and `push --dry-run` without `MORTISE_TOKEN`. It SHALL fail when an exit code or the key output differs.

#### Scenario: The fixture shop-api
- **WHEN** the job runs on any of the three platforms
- **THEN** each format exits 1 and names the circle and the three reads of Billing internals, the folder that is not an app exits 3, and the dry run exits 0 with the accepted surface of Users and only relative paths with `/`

### Requirement: A use outside the list marks each file
For a finding of the rule allowed use, `mortise check` SHALL give one line per file of the module that uses the other module, at the first line of the file that names a class of it, in the text and github formats. The sentence SHALL name both modules and the list of the module. A name in `allowed-use` that is no module of the app SHALL give a warning line placed on `mortise.json`, without a line number. The github title SHALL be "Allowed use".

#### Scenario: The fixture layered
- **WHEN** `mortise check fixtures/layered` runs
- **THEN** it prints one problem line for each of the two files of Audit that use Billing, one warning line on `mortise.json` for Reports, and the summary "1 problem, 1 warning. 5 modules checked against 3 rules and 4 checks.", and exits 1

#### Scenario: GitHub
- **WHEN** `mortise check --format github fixtures/layered` runs
- **THEN** each file of Audit that uses Billing gets its own `::error file=...,line=...,title=Allowed use::` line, and the warning gets `file=mortise.json` and no `line`

#### Scenario: ci.fail off
- **WHEN** a copy of `fixtures/layered` sets `"ci": { "fail": false }`
- **THEN** the same lines are printed and the exit code is 0

### Requirement: A read of the tables of another module marks each file
For a finding of the rule own tables only, `mortise check` SHALL give one line per file of the module that reads, at the first line of the file that names a table of the other module, in the text and github formats. The sentence SHALL name the tables of that file and the module that creates them. The github title SHALL be "Own tables only". The finding SHALL be a problem, so it fails the check when `ci.fail` is on.

#### Scenario: The fixture tables
- **WHEN** `mortise check fixtures/tables` runs
- **THEN** it prints one problem line for each of the four pairs of a file of Checkout and a module whose tables it reads, and the summary "2 problems, 0 warnings. 4 modules checked against 3 rules and 4 checks.", and exits 1

### Requirement: The check asks Mortise Cloud only with a token
When `MORTISE_TOKEN` is set and the check found at least one finding, `mortise check` SHALL ask `GET /api/v1/accepted-findings` on the host of `MORTISE_CLOUD_URL`, read as `mortise push` reads them. The request SHALL carry the token in the `Authorization` header, the query `repository` (from `GITHUB_REPOSITORY`, left out when it is not set) and `app_path` (the app folder that `mortise push` sends), and no body. Without `MORTISE_TOKEN` the tool SHALL make no network request.

#### Scenario: The request
- **WHEN** `mortise check` runs with a token on GitHub Actions for `acme/shop-api`, outside a git repository
- **THEN** the cloud gets `GET /api/v1/accepted-findings?repository=acme%2Fshop-api&app_path=.` with the token and no body

#### Scenario: No token
- **WHEN** `MORTISE_CLOUD_URL` names a host and `MORTISE_TOKEN` is not set
- **THEN** the host gets no request, and the output is the same as without the host

### Requirement: A finding accepted in Mortise Cloud does not fail the check
A finding whose key, computed from the push document as Mortise Cloud computes it, is in the answer SHALL still be printed with the end date of its acceptance: at the end of each of its lines in the text format, as `::notice` in the github format, and as `accepted_until` in the json format. It SHALL NOT count for the exit code, with or without `--fail-on warnings`. When a finding was skipped, the tool SHALL say how many on standard error after the report.

#### Scenario: Accepted findings
- **WHEN** `mortise check` runs on shop-api with a token, and the cloud answers the keys of the circle and of the reads of Billing internals
- **THEN** every line of the two problems ends with "Accepted in Mortise Cloud until" and the date, standard error says that 2 findings are accepted, and the exit code is 0

#### Scenario: An acceptance that ended
- **WHEN** the cloud no longer lists the reads of Billing internals, or lists them with an end date before today in UTC
- **THEN** they count, and the exit code is 1

### Requirement: A finding with an ambiguous key always counts
A finding whose key could stand for another finding too SHALL count, whatever the cloud answers: a read of the tables of another module, a key part that holds `|`, a module of a circle whose name holds `,`, and a module named `-` or `*`.

#### Scenario: A read of tables
- **WHEN** the cloud lists `OwnTablesOnly|Checkout|ReadsTables` and Checkout reads the tables of Billing
- **THEN** the finding counts and fails the check

#### Scenario: A comma in a module of a circle
- **WHEN** a circle joins `A,B` and `C`, and the cloud lists `NoCircularUse|*|A,B,C`
- **THEN** the finding counts and fails the check

### Requirement: A fault of Mortise Cloud changes no verdict
When the cloud cannot be reached, answers a rate limit or a fault after the retries of `mortise push`, refuses the request, or answers in a shape other than `{ "findings": [{ "key", "until" }] }`, or when `MORTISE_CLOUD_URL` or `MORTISE_TOKEN` is wrong, `mortise check` SHALL warn on standard error and judge every finding as without the cloud. Text from the cloud SHALL be printed with the token hidden.

#### Scenario: An outage, a refusal and an answer not understood
- **WHEN** the cloud answers 503 four times, or 422, or a finding without `until`
- **THEN** standard error says that every finding counts, the report is the one without the cloud, and the exit code is 1
