# cli-push Specification

## Purpose
Defines `mortise push`, the open source client that sends one read of an app to Mortise Cloud.

## Requirements

### Requirement: The token comes from the environment only
`mortise push` SHALL read the token from `MORTISE_TOKEN` only, send it only in the `Authorization` header to the cloud host, and never print or log it. Text from the cloud SHALL be printed with the token replaced by a mark.

#### Scenario: No token on a branch
- **WHEN** `MORTISE_TOKEN` is not set and the run is not a pull request from a fork
- **THEN** the tool says so on standard error and exits 2, without reading the app

#### Scenario: The cloud echoes the token
- **WHEN** a warning or an error of the cloud holds the token
- **THEN** the printed text holds `[MORTISE_TOKEN]` in its place

#### Scenario: No token on a fork
- **WHEN** `MORTISE_TOKEN` is not set on a `pull_request` run whose head repository is not the base repository
- **THEN** the tool prints a notice and exits 0

### Requirement: The token reaches the cloud host only
The tool SHALL read the host from `MORTISE_CLOUD_URL`, with `https://mortisecloud.com` as default. It SHALL parse the URL, refuse one that names a user, and refuse `http` unless the parsed host is exactly `localhost`, `127.0.0.1` or `[::1]`. A plain `http` request SHALL use no proxy.

#### Scenario: A user name before another host
- **WHEN** `MORTISE_CLOUD_URL` is an http URL whose user info reads `localhost:x` and whose host is `evil.example`
- **THEN** the tool exits 2 and sends nothing

#### Scenario: A proxy in the environment
- **WHEN** `HTTP_PROXY` is set and the host is `http://127.0.0.1:8000`
- **THEN** the request goes to `127.0.0.1:8000`, not to the proxy

### Requirement: A dry run sends nothing
With `--dry-run`, `mortise push` SHALL build the document, print it on standard output, or write it to the file of `--output`, and send nothing. It SHALL need no token.

#### Scenario: Dry run of shop-api
- **WHEN** `mortise push --dry-run fixtures/shop-api` runs with `--commit` given
- **THEN** standard output is the push document, and no request is made

### Requirement: The CI environment fills the envelope
On GitHub Actions the tool SHALL take the commit, the repository and the run from the environment, and on `pull_request` and `pull_request_target` events the number, the head commit and branch, and the base commit and branch from the event file. A flag SHALL win over the environment. Elsewhere the branch SHALL come from git. `git.shallow` and `app_path` SHALL always come from git.

#### Scenario: A pull request event
- **WHEN** `GITHUB_ACTIONS` is `true`, `GITHUB_EVENT_NAME` is `pull_request` and `GITHUB_EVENT_PATH` names an event file
- **THEN** the document's `git.pull_request`, `head_commit`, `branch`, `base_branch` and `base_commit` come from the file, and `ci.provider` is `github-actions`

### Requirement: Flags stand in for a missing event file
When the event file of a pull request run cannot be read, `--pull-request`, `--base-branch` and `--base-commit` SHALL give the pull request. Only without them SHALL the tool exit 2.

#### Scenario: No event file
- **WHEN** `GITHUB_EVENT_PATH` is not set on a `pull_request` run and the three flags are given
- **THEN** the document holds the pull request of the flags

### Requirement: The commit is the one that was read
Without `--commit`, the commit SHALL be `HEAD` of the checkout that was read when git gives it, else `GITHUB_SHA`. When the two differ the tool SHALL warn and name both.

#### Scenario: A job that checks out the head of a pull request
- **WHEN** `HEAD` is not `GITHUB_SHA`
- **THEN** the document names `HEAD`, and standard error names both

### Requirement: A shallow clone gets one notice
On a shallow clone `mortise push` SHALL print one notice on standard error that says the commits per module and the coverage of the changed lines are not sent and names `fetch-depth: 0` of `actions/checkout`. It SHALL still send the document and exit 0.

#### Scenario: A clone of depth 1
- **WHEN** `mortise push` runs in a clone made with `--depth 1` and the cloud accepts the document
- **THEN** standard error holds the notice once, the document has `git.shallow` true and a null `churn` for each module, and the exit code is 0
### Requirement: The document carries the commit time
`git.committed_at` SHALL be the committer date of `git.commit`, as RFC 3339 in UTC to the second, on every push. It SHALL be null when the repository does not hold the commit or the folder is in no repository. The author date SHALL NOT be sent. `mortise push` SHALL send `backfill` as null.

#### Scenario: A checkout in a repository
- **WHEN** `mortise push --dry-run` runs in a checkout
- **THEN** `git.committed_at` equals `git show -s --format=%cI HEAD` moved to UTC, and `backfill` is null

#### Scenario: A commit the repository does not hold
- **WHEN** `--commit` names a commit that the repository does not hold
- **THEN** `git.committed_at` is null, and the document is sent

### Requirement: The PHPStan report is given with a flag
`mortise push` SHALL take `--phpstan <path>`, the JSON report of PHPStan relative to the current folder, which SHALL win over `phpstan.report` of `mortise.json`. It SHALL read the baseline of the app with or without the flag. For a report, a baseline or a `phpstan` object that cannot be read, it SHALL print one warning on standard error, and the push SHALL go on with that count null.

#### Scenario: A report that cannot be read
- **WHEN** `mortise push --dry-run --phpstan artisan` runs on shop-api
- **THEN** standard error names the report, Billing has null `errors` and 3 baseline entries, and the exit code is 0

### Requirement: The app folder of the reports is given with a flag
`mortise push` SHALL take `--report-root <folder>`, the app folder on the machine that wrote the reports as an absolute Unix folder. With it, each file of a report SHALL be named by its path from that folder, with `.` and `..` resolved by name and never past `/`, before reports merge. A file SHALL count only for the module inside the app folder whose folder starts that path, and a path without `/` at its start nowhere. Without the flag, the rule SHALL stay as before.

#### Scenario: The folder of the machine that ran the tests
- **WHEN** `mortise push --dry-run --pull-request 7 --base-branch main --base-commit <first> --report-root /ci` runs in a full clone whose report names `/ci/Modules/Billing/app/Added.php`
- **THEN** Billing has `patch_coverage` `{ "covered": 1, "statements": 2 }`

#### Scenario: Two spellings of one file
- **WHEN** the same push runs with `--report-root /ci` and two reports, one naming `/ci/Modules/Billing/app/Added.php` and one `/ci/./Modules/Billing/app/Added.php`, each running a different one of its two statements
- **THEN** Billing has `coverage` and `patch_coverage` `{ "covered": 2, "statements": 2 }`

#### Scenario: Another folder
- **WHEN** the same push runs with `--report-root=/elsewhere`
- **THEN** Billing has null `coverage` and `patch_coverage` `{ "covered": 0, "statements": 0 }`

### Requirement: The coverage reports of parallel jobs merge by line
`mortise push` SHALL take `--coverage` more than once and merge the reports by line. A file that one report alone lists SHALL keep its entries. A file that more than one report lists SHALL have each `stmt` line of its copies once, run when any copy ran it, with its counts from those lines. `modules[].coverage` and `modules[].patch_coverage` SHALL come from the merged report, and `coverage_report` SHALL name the first report given.

#### Scenario: Two jobs that each run one of two statements
- **WHEN** `mortise push --dry-run --pull-request 7 --base-branch main --base-commit <first> --coverage <job 1> --coverage <job 2>` runs in a full clone whose second commit adds two statements to Billing, and each report lists both lines and runs a different one
- **THEN** Billing has `coverage` and `patch_coverage` `{ "covered": 2, "statements": 2 }`

### Requirement: A report that cannot be merged is a usage error
A report of `--coverage` that cannot be read or ends before its elements close SHALL make `mortise push` exit 2 before any request. When more than one report merges, so SHALL a report with a `stmt` line without a valid `num` or `count`, a line number that one file lists twice, or a file whose `stmt` lines do not match its metrics. One report alone SHALL be read without these checks.

#### Scenario: A report without lines
- **WHEN** the second `--coverage` names a report that lists the statements of a file without their lines
- **THEN** standard error names the report and the file, and the exit code is 2

#### Scenario: A report cut short
- **WHEN** a report of `--coverage` ends before its elements close
- **THEN** standard error names the report, and the exit code is 2

### Requirement: The JUnit report is given with a flag
`mortise push` SHALL take `--junit <path>`, the JUnit report relative to the current folder, which SHALL win over `tests.junit` of `mortise.json`. For a report or a `tests` object that cannot be read, it SHALL print one warning on standard error, and the push SHALL go on with null `test_duration_ms` for each module.

#### Scenario: No report
- **WHEN** `mortise push --dry-run` runs on shop-api
- **THEN** every module has null `test_duration_ms`

#### Scenario: A report that cannot be read
- **WHEN** `mortise push --dry-run --junit build/phpstan.json` runs on shop-api
- **THEN** standard error names the report once, every module has null `test_duration_ms`, and the exit code is 0

### Requirement: A pull request run sends the patch coverage
On a pull request run with a coverage report, `mortise push` SHALL set `patch_coverage` of each module from the lines that the commit that is checked out adds or changes against `git.base_commit`. When git cannot give those lines, or the report lists no lines, it SHALL print one notice on standard error and go on with null `patch_coverage`. Without a pull request or a coverage report it SHALL send null and print no notice. `mortise push --dry-run` SHALL show the member.

#### Scenario: A pull request that adds a tested statement
- **WHEN** `mortise push --dry-run --pull-request 7 --base-branch main --base-commit <first>` runs in a full clone whose second commit adds two statements to Billing, and the report lists both and runs one
- **THEN** Billing has `patch_coverage` `{ "covered": 1, "statements": 2 }`, and standard error is empty

#### Scenario: A base commit that the clone does not hold
- **WHEN** `--base-commit` names a commit that the clone does not hold
- **THEN** standard error names the base commit once, `patch_coverage` is null for each module, and the exit code is 0

#### Scenario: A run for no pull request
- **WHEN** `mortise push` runs on a branch
- **THEN** `patch_coverage` is null for each module

### Requirement: A flag does not take a flag as its value
A value given as a separate argument SHALL NOT start with `-`; such a value is a usage error. A value after `=` may start with `-`.

#### Scenario: A flag left without its value
- **WHEN** `mortise push --output --dry-run fixtures/shop-api` runs
- **THEN** the tool exits 2 and sends nothing

### Requirement: Answers of the cloud and exit codes
The tool SHALL send the document gzipped to `POST {host}/api/v1/snapshots` and follow no redirect. It SHALL exit 0 on `200` or `202` and print the snapshot URL and any warning. It SHALL retry `429`, any `5xx` and a failed connection 3 times, after 2, 4 and 8 seconds or after `Retry-After` up to 60 seconds, then warn and exit 0. It SHALL warn and exit 0 on `402` and `403`. It SHALL exit 4 on any other answer, and print the problem's title, detail and errors.

#### Scenario: Accepted
- **WHEN** the cloud answers `202` with a URL
- **THEN** the tool prints the URL and exits 0

#### Scenario: A refused token
- **WHEN** the cloud answers `401`
- **THEN** the tool prints the problem and exits 4

#### Scenario: An outage
- **WHEN** the cloud answers `503` four times
- **THEN** the tool asks four times, warns and exits 0

### Requirement: Limits are checked before sending
The tool SHALL check the limits of the contract before it sends, and exit 4 with the limit named when the document is over one: the counts and lengths of the core, 16 MiB for the document and 4 MiB for the gzipped body.

#### Scenario: A class name over the limit
- **WHEN** a module names a class of another module with a name of 1,100 characters
- **THEN** the tool sends nothing and exits 4

#### Scenario: A rules file over a limit
- **WHEN** `allowed-use` of `mortise.json` has an entry of 256 characters
- **THEN** the tool names the limit, sends nothing and exits 4

### Requirement: The client sends one read
`mortise push` SHALL send only the push document. It SHALL NOT read the base of a pull request as an app, compare two reads, keep a history, call the GitHub API, or post a comment or a check run. From the base it SHALL take only which lines the pull request adds or changes, which git gives.

#### Scenario: A pull request run
- **WHEN** `mortise push` runs on a pull request
- **THEN** it makes one request to the cloud host and none to another host
