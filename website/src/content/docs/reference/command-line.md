---
title: Command line tool
description: The flags, output and exit codes of mortise check, which checks the boundary rules of an app in CI, of mortise push, which sends a read to Mortise Cloud, and of mortise backfill, which sends past commits.
sidebar:
  order: 16
---

The command line tool is the binary `mortise`. It reads an app through the same code as the window,
so the two report the same findings. It runs no PHP and writes nothing in the app. `mortise check`
writes only to standard output and standard error. With `MORTISE_TOKEN` set, it also asks Mortise
Cloud which findings are accepted. `mortise push` also sends one document to Mortise
Cloud, and `mortise backfill` one document for each past week. The window is a separate binary,
`mortise-desktop`.
[Install the command line tool](/mortise/start-here/installation/#install-the-command-line-tool) says
how to get it.

## mortise check

```
mortise check [PATH] [--coverage <clover.xml>] [--coverage-limit <0-100>]
              [--report-root <folder>] [--format text|json|github] [--fail-on warnings]
```

| Argument | Meaning |
|---|---|
| `PATH` | The app folder: the one that holds `artisan`. Default: the current folder |
| `--coverage <clover.xml>` | The clover report, relative to the current folder. Wins over `coverage.report` in `mortise.json`. A report that cannot be read, or is no clover report, is an error (exit 2): no other report is used instead |
| `--coverage-limit <0-100>` | A module covered less than this per cent is a warning. Wins over `coverage.limit` in `mortise.json` |
| `--report-root <folder>` | The app folder on the machine that wrote the coverage report, such as `/var/www/html` in a container. See [Which module a file of a report counts for](#which-module-a-file-of-a-report-counts-for) |
| `--format text\|json\|github` | How the findings are printed. Default: `text` |
| `--fail-on warnings` | Warnings fail the check too |
| `-h`, `--help` | Prints the help |
| `-V`, `--version` | Prints the version |

A flag takes its value as the next argument or after `=`: `--format github` or `--format=github`.
A value that starts with `-` goes after `=`: `--output=-x.json`. As the next argument it is an error.

`mortise check` judges one commit. It fails on every problem it finds, with no baseline and no
comparison with another branch. The one exception is a finding that your team accepted in Mortise
Cloud: see [Findings accepted in Mortise Cloud](#findings-accepted-in-mortise-cloud).

### Findings accepted in Mortise Cloud

An owner or an admin of the app in [Mortise Cloud](https://mortisecloud.com) can accept a finding,
with a reason, until an end date. When `MORTISE_TOKEN` is set, `mortise check` asks the cloud which
findings of the app are accepted today, before it decides its exit code:

```
GET /api/v1/accepted-findings?repository=<owner/name>&app_path=<folder>
```

The request carries the token in the `Authorization` header, the repository and the app folder as
`mortise push` sends them, and no body. It carries nothing of the source code. `repository` comes from
`GITHUB_REPOSITORY` and is left out outside GitHub Actions. The token and the host are read as for
`mortise push` (see [Environment](#environment)). The check asks only when it found something.

- An accepted finding is still printed, with its end date: `... Accepted in Mortise Cloud until 31 Jan 2027.`
  The `github` format prints it as `::notice`, and `json` gives it `"accepted_until": "2027-01-31"`.
- An accepted finding does not count for the exit code, with or without `--fail-on warnings`. The
  summary line still counts it. The check ends with one line on standard error, such as "2 findings
  are accepted in Mortise Cloud and did not fail the check."
- A finding is the same finding when its check, its module and its subject stay the same, such as the
  module whose internals are read. Counts are not part of it, so a finding that got worse stays accepted.
  The cloud still flags it in its comparison.
- A finding whose key could stand for another finding too always counts: a read of another module's
  tables, whose key does not name the module that owns them, a name that holds `|`, a module of a
  circle whose name holds `,`, and a module named `-` or `*`.
- The cloud lists only the acceptances of today. An acceptance whose end date has passed counts as
  ended, whatever the answer says.
- When the cloud does not answer, refuses the token or the app folder, or answers in a shape the tool
  does not know, the check warns on standard error and counts every finding, as without the cloud.
  A fault of the cloud never makes a check pass that would fail without it, and never fails one by itself.
- Without `MORTISE_TOKEN`, the check makes no network request. On a pull request from a fork, GitHub
  gives the run no secrets, so no finding is accepted there.

## Output

Problems come first, then warnings, in the order of the Findings tab. Paths are relative to the app
folder, with `/` between the parts on every platform. A path outside the app folder, such as a modules
folder that `config/modules.php` sets to an absolute path, is printed whole, also with `/`:
`D:/shared/Modules` or `//server/share/shared/Modules` on Windows. A `..` in the folder is resolved first. A control character in a value from the app,
such as a line end in a file name, is printed as its escape (`\n`), so content of the app never starts
a line of its own. The `github` format escapes `%`, carriage returns and line ends as the GitHub runner
reads them.

### text

One line per problem, with its file and line, then a summary:

```
Modules/Checkout/app/Listeners/RequestShipment.php:6: problem: Checkout and Shipping use each other. 2 files in Checkout, 4 files in Shipping.
Modules/Checkout/app/Http/Controllers/OrderController.php:5: problem: Checkout reads Modules\Billing\Models\Invoice directly. Billing offers Contracts and Events.
Modules/Checkout/app/Listeners/CreateInvoiceOnPaid.php:5: problem: Checkout reads Modules\Billing\Models\Invoice directly. Billing offers Contracts and Events.
Modules/Checkout/app/Services/InvoiceSync.php:5: problem: Checkout reads Modules\Billing\Models\Invoice directly. Billing offers Contracts and Events.
Modules/Notifications: warning: Notifications is 39% covered. The limit is 50%.
2 problems, 1 warning. 7 modules checked against 2 rules and 5 checks.
```

- A circle is placed on the first reference of the link from its module to the next module of the
  circle, the same reference the Boundary tab lists first.
- A module that reads internals of another gives one line for each file that does, at the first line
  that names an internal class. The sentence ends with what the other module offers: its folders, such
  as "Billing offers Contracts and Events.", or "Billing offers its accepted public surface." when its
  `module.json` has a `surface` key.
- A module that uses a module outside its list in `allowed-use` gives one line for each file that
  does, at the first line that names a class of the other module: "Audit uses Billing. mortise.json
  lets Audit use no module." A name in `allowed-use` that is no module is a warning placed on
  `mortise.json`.
- A finding of a whole module, such as a coverage warning, is placed on the module folder.

### github

The same lines as GitHub Actions workflow commands: `::error` for a problem, `::warning` for a warning,
`::notice` for a finding accepted in Mortise Cloud, with the file, the line and the name of the check as the title. The summary follows as a plain line.

```
::error file=Modules/Checkout/app/Services/InvoiceSync.php,line=5,title=Public surface only::Checkout reads Modules\Billing\Models\Invoice directly. Billing offers Contracts and Events.
```

### json

The findings as one JSON object, as `mortise-core` writes them: `list` (the findings), `checks` (each
check that ran, with how many things it looked at and how many findings it gave) and `todo`. A finding
accepted in Mortise Cloud has `accepted_until`, the last day it is accepted. Nothing else is printed on
standard output.

### Exit codes of check

| Code | Meaning |
|---|---|
| 0 | No finding fails the check. Also when a problem is found and `ci.fail` in `mortise.json` is `false`, or when every problem is accepted in Mortise Cloud |
| 1 | A problem is found, or a warning with `--fail-on warnings` |
| 2 | The command line is wrong: an unknown command or flag, a missing or wrong value, or a report given with `--coverage` that cannot be read |
| 3 | The folder cannot be read as an app: it is not a Laravel app, or it has no `composer.lock`, or it does not use `nwidart/laravel-modules` |
| 5 | The report could not be written to standard output, such as on a full disk. A closed pipe, as with `\| head`, is not an error |

## mortise push

```
mortise push [PATH] [--coverage <clover.xml>]... [--phpstan <report.json>]
             [--junit <report.xml>] [--report-root <folder>] [--environment <name>]
             [--dry-run] [--output <file>]
             [--commit <sha>] [--branch <name>] [--pull-request <n>]
             [--base-branch <name>] [--base-commit <sha>] [--repository <owner/name>]
```

`mortise push` reads the app as `check` does and sends one push document to Mortise Cloud: the
modules, links, cycles, rules and findings of one commit, with the commit and the CI run it belongs to.
It sends no source code, nothing from `.env` and no absolute path. Paths are relative to the app folder.

| Argument | Meaning |
|---|---|
| `PATH` | The app folder. Default: the current folder |
| `--coverage <clover.xml>` | The clover report, relative to the current folder. Wins over `coverage.report` in `mortise.json`. Give it more than once to merge the reports of parallel test jobs by line. A report that cannot be read, or cannot be merged, is an error (exit 2) |
| `--phpstan <report.json>` | The report that `phpstan analyse --error-format=json` wrote, relative to the current folder. Wins over `phpstan.report` in `mortise.json`. A report that cannot be read gives a warning and no errors; the push goes on |
| `--junit <report.xml>` | The JUnit report that `phpunit --log-junit` or `pest --log-junit` wrote, relative to the current folder. Wins over `tests.junit` in `mortise.json`. A report that cannot be read gives a warning and no test durations; the push goes on |
| `--report-root <folder>` | The app folder on the machine that wrote the reports, such as `/var/www/html` in a container. See [Which module a file of a report counts for](#which-module-a-file-of-a-report-counts-for) |
| `--environment <name>` | This run deploys the commit to this environment, such as `production`. The cloud records a deploy. Lower-case letters, digits and `-`, at most 32 |
| `--dry-run` | Prints the document on standard output and sends nothing. Needs no token |
| `--output <file>` | Writes the document to this file. With `--dry-run`, instead of standard output |
| `--commit <sha>` | The full SHA of the commit that was read. Default: `HEAD` of the checkout, else `GITHUB_SHA`. When the two differ, the tool warns and names both |
| `--branch <name>` | Default: the head branch of the pull request, the branch of `GITHUB_REF`, or the branch of `HEAD` |
| `--pull-request <n>` | The pull request number. Default: the event of a GitHub Actions run. Needs `--base-branch` and `--base-commit` when no event file gives them |
| `--base-branch <name>` | The base branch of the pull request |
| `--base-commit <sha>` | The tip of the base branch |
| `--repository <owner/name>` | Default: `GITHUB_REPOSITORY` |

A flag wins over the environment. `app_path`, the app folder relative to the top of the git
repository, and `shallow` always come from git. On a shallow clone the commits per module, the
pairs of modules that change together and the coverage of the changed lines are left out, and the
tool prints one notice: "shallow clone: commits per module and the coverage of the changed lines are
not sent. Set `fetch-depth: 0` on `actions/checkout`." It still sends the document and exits 0.

With `--coverage` more than once, the reports are of one checkout, such as those of parallel test jobs,
and Mortise merges them by line. A file in one report keeps its counts. A file in more than one has
each `<line>` of type `stmt` of its copies once, and a line counts as run when a test of any report
ran it. `modules[].coverage` and `modules[].patch_coverage` come from the merged report, and
`coverage_report` names the first report given. A file is the same file in two reports when they
name it by the same path.

To merge, each report must give the lines of each file exactly. The tool names the report and the
file and exits 2 when a report is cut short, when a `<line>` of type `stmt` has no valid `num` or
`count`, when a file lists a line number twice, or when the `stmt` lines of a file do not match its
`<metrics>`. PHPUnit writes no `stmt` line for a statement on the line where a method starts, such as
`function total() { return 1; }` on one line, so such a file cannot be merged. One report alone is
read as before, without these checks.

`git.committed_at` is the committer date of the commit that the document names, in UTC, such as
`2026-11-24T14:01:52Z`. It is `null` when the repository does not hold that commit. The author date
is not sent. `backfill` is `null`: only [`mortise backfill`](#mortise-backfill) sets it.

`modules[].public_classes` lists the classes, interfaces, traits and enums that a module declares
outside its tests and that another module may name under the rule public surface only: by the
`surface` key of its `module.json`, or else by the public folders. Each entry is a full class name
in the spelling of its declaration, also when no other module names the class yet. A class declared
in two cases is listed once. The list holds no path and no line. An internal class
that no module names is not sent. The member is `null` when the rule is off, when the module is off,
and when the module has more than 1,000 public classes or one name is longer than 1,024 characters.
An empty list means that the module offers no class.

`modules[].static_analysis` holds what PHPStan says of a module, as two counts: `{ "errors": 12,
"baseline": 40 }`. Mortise runs no PHPStan. It reads two files and sends no message, no path and no
rule identifier.

- `errors` is the number of messages of the JSON report in files under the folder of the module. The
  report is the one given with `--phpstan`, else the one that `phpstan.report` of `mortise.json`
  names. Write it in the job before the push: `vendor/bin/phpstan analyse --error-format=json >
  phpstan-report.json`. PHPStan exits 1 when it finds errors, so let that step continue. `errors` is
  `null` without a report.
- `baseline` is the sum of `count` of the `ignoreErrors` entries of the baseline whose `path` is under
  the folder of the module. The baseline is each file that `phpstan.neon` includes and whose name ends
  in `baseline.neon`, or the ones of `phpstan.neon.dist` when there is no `phpstan.neon`. When the
  config includes none, it is `phpstan-baseline.neon` in the app folder. `baseline` is `null` without
  a baseline.

Mortise has no NEON parser. It reads the two files in one form each, and reads nothing in part:

- A baseline in the form that `phpstan analyse --generate-baseline` writes: `parameters`,
  `ignoreErrors`, and entries with `message` or `rawMessage`, `identifier`, `count` and `path`. An
  empty file is an empty baseline. Any other line gives a warning with its number and a `null`
  `baseline`: an entry written by hand without a `count`, a key after the list, a baseline in PHP.
- The `includes` of the config as a list with one file on each line, each after `-`. A list between
  `[` and `]` gives a warning and a `null` `baseline`. The rest of the config is not read.

A path that a file of the app holds, `phpstan.report` of `mortise.json` or an include of the config,
must be relative and stay inside the app folder. Mortise does not open another path: it gives a
warning and a `null` count. Only `--phpstan` may name a file anywhere.

A file of the report counts for a module by the rule of
[Which module a file of a report counts for](#which-module-a-file-of-a-report-counts-for). A file
outside every module counts nowhere. The member is `null` when both counts are.
Mortise opens a regular file only, of at most 64 MiB. A report or a
baseline that cannot be read gives one warning on standard error and a `null` count, and the push
goes on.

`snapshot.co_changes` lists the pairs of modules that change in the same commits, also when no link
joins them. It counts the commits of the last 30 days that change a file in the folders of both
modules, in the same read of the git history as `churn`. A modules folder outside the app folder
counts when it is in the same repository. A module outside the repository has a `null` `churn` and
counts for no pair. Each entry is
`{ "modules": ["Billing", "Catalog"], "commits": 7, "linked": false }`. `linked` is `true` when one
of the two modules uses the other. A pair with fewer than 3 commits is left out. A commit that changes
more than 10 modules counts for no pair: it is a change across the app, such as a rename. The pairs
with the most commits come first, and at most 100 are sent. The member is `null` on a shallow clone
and when git cannot read the history, and an empty list when no pair is left.

`modules[].patch_coverage` is the coverage of the lines that a pull request changes in a module:
`{ "covered": 12, "statements": 15 }`. Of the statements on lines that the pull request adds or
changes in files under the folder of the module, 15 are in the coverage report and tests ran 12 of
them. It holds no path and no line number.

- The changed lines come from git: the lines that the commit that is checked out adds or changes
  against `git.base_commit`. On GitHub Actions the checkout is the merge commit of the pull request.
  When the base branch went on after the pull request left it, its changes are not counted: the lines
  are compared with the commit where the two histories part.
- The statements come from the lines of the Clover report: each `<line>` of type `stmt`. A changed
  line that is no statement, such as a comment or a brace, counts nowhere. A deleted line counts
  nowhere, so a pull request that deletes tested code does not lower the figure.
- A file belongs to a module as for the coverage of the module. A changed file outside every module
  counts nowhere.
- A changed file that the report does not list counts nowhere. Mortise does not guess its
  statements. A new file that no test loads is in the report only when PHPUnit knows the source
  folders: name the module folders under `<source><include>` in `phpunit.xml`, or under
  `<coverage><include>` for PHPUnit 9. Without that, new code without tests does not lower the figure.
- A moved file counts as added, as for the commits per module. So does a link that became a file.
  A file that `.gitattributes` marks `-diff` still has its lines compared.

`{ "covered": 0, "statements": 0 }` means that the pull request changes no statement of the module
that the report lists. The member is `null` when it is not computed:

- the run is for no pull request, so `git.pull_request` is `null`
- there is no coverage report, or the report lists no lines
- the clone is shallow: set `fetch-depth: 0`
- git cannot compare the checkout with the base commit. The clone lacks the commit, the history
  between the two, or the contents of a changed file, as a clone with `--filter=blob:none` does.
  Mortise downloads nothing for this. The tool prints one notice
- the folder of the module is outside the app folder

Git reads the diff and Mortise keeps the line numbers only, in memory. Nothing of the base commit is
read as an app, and nothing is compared but the line numbers.

`modules[].test_duration_ms` is how long the tests of a module took: the sum of the `time` of the
`<testcase>` elements of the JUnit report whose `file` is under the folder of the module, in whole
milliseconds. Mortise runs no tests. The report is the one given with `--junit`, else the one that
`tests.junit` of `mortise.json` names. Write it in the job before the push:
`vendor/bin/phpunit --log-junit junit.xml`, or `vendor/bin/pest --log-junit junit.xml`.

- A test case belongs to a module by the rule of
  [Which module a file of a report counts for](#which-module-a-file-of-a-report-counts-for), also
  when the tests ran in a container. A test case outside every module counts nowhere.
- Only a test case inside a `<testsuite>` counts, and only when its `file` ends in `.php`. Pest adds
  `::` and the name of the test after the file. That part is cut. Pest names a PHPUnit test class
  that it runs by the class, not by the file, so such a test counts nowhere. A test case without a
  `time` counts 0.
- The times are added, then rounded once to whole milliseconds.
- A parallel run, with ParaTest or `pest --parallel`, gives the time of each process. The sum is the
  time of all processes together, not the time that the run took.
- The member is `0` for a module without a test case in the report, and `null` for every module
  without a report. A report that cannot be read gives one warning on standard error and `null`,
  and the push goes on. So does a report that ends before its elements close, as when the tests
  stopped while it was written: a sum without some of its tests would read as the whole. A path in
  `mortise.json` must be relative and stay inside the app folder, as for `phpstan.report`.

The reader trusts a report that PHPUnit or Pest wrote. It is no XML validator. These known limits
can give a wrong duration without a warning:

- A test case with an attribute repeated, or an unquoted attribute after `file` and `time`, is read
  by the first `file` and `time` it holds.
- Text outside the root element, such as output of the test run written into the same file, is
  ignored.
- A PHPUnit path with `.php::` in a folder name, such as
  `/tmp/cache.php::linux/Modules/Billing/tests/InvoiceTest.php`, is cut there as a Pest test name
  would be, so that test counts nowhere.

### Schema of the push document

The JSON Schema of the push document is public. Schema version 1 is at
`https://mortise-dev.github.io/mortise/schema/push-document-1.json`, and the same URL is its `$id`.
A new schema version gets a new file, such as `push-document-2.json`. The file of an older version
stays where it is.

### Environment

| Variable | Meaning |
|---|---|
| `MORTISE_TOKEN` | The token of the app in Mortise Cloud. Read from here only, sent only in the `Authorization` header, never printed. `mortise check` reads it too, to ask which findings are accepted |
| `MORTISE_CLOUD_URL` | The cloud host. Default: `https://mortisecloud.com`. Must be `https` and name no user. `http` works only with the host `localhost`, `127.0.0.1` or `[::1]`, and then uses no proxy |
| `GITHUB_ACTIONS`, `GITHUB_SHA`, `GITHUB_REF`, `GITHUB_REPOSITORY`, `GITHUB_RUN_ID`, `GITHUB_RUN_ATTEMPT`, `GITHUB_SERVER_URL` | Read on GitHub Actions for the commit, the branch and the run |
| `GITHUB_EVENT_NAME`, `GITHUB_EVENT_PATH` | On `pull_request` and `pull_request_target`, the event file gives the number, the head and the base |

### Sending

The document goes gzipped to `POST /api/v1/snapshots` on the cloud host. A redirect is not followed.
Text from the cloud is printed with the token replaced by `[MORTISE_TOKEN]`.
The tool checks the limits of the cloud before it sends: 2,000 modules, 50,000 links, 100,000
references, 50,000 findings, 1,024 characters for any path or the class name of a reference, 16 MiB of JSON
and 4 MiB as sent. For `allowed-use` of `mortise.json`: 2,000 lists, 2,000 modules in one list, and 255
characters for a name. Over a limit, the tool names the limit, sends nothing and exits 4.

| Answer | What the tool does |
|---|---|
| `200`, `202` | Prints `Sent to Mortise Cloud:` and the snapshot URL, and any warning of the cloud |
| `402`, `403` | A plan limit or an inactive app. Warns and exits 0 |
| `429`, `5xx`, no answer | Tries again after 2, 4 and 8 seconds, or after `Retry-After` up to 60 seconds. Then warns and exits 0 |
| Any other | Prints the problem and each member the cloud names, and exits 4 |

An outage of the cloud never fails the build. A wrong token or document fails it, because only you can
fix it.

### Exit codes of push

| Code | Meaning |
|---|---|
| 0 | Sent. Also: not sent because the cloud could not be reached or refused for a plan reason, with a warning; or a pull request from a fork without a token, with a notice |
| 2 | The command line is wrong, `MORTISE_TOKEN` is not set, the commit is unknown, `MORTISE_CLOUD_URL` is not `https`, or a report of `--coverage` cannot be read or merged |
| 3 | The folder cannot be read as an app |
| 4 | The cloud refused the document: token, schema, size or repository. Or the document is over a limit before sending |
| 5 | The document could not be written to `--output` or standard output |

`mortise push` does not compare with a base branch, keep a history, call the GitHub API or post a
comment. Mortise Cloud does that with what it receives.

## mortise backfill

```
mortise backfill [PATH] [--weeks <n>] [--dry-run]
                 [--branch <name>] [--repository <owner/name>]
```

`mortise backfill` sends one push document for the last commit of each past week of the default
branch, so that Mortise Cloud has a history on the first day. Mortise Cloud says how far back to go
and which commits it has. The tool reads each commit on its own: it compares nothing and keeps nothing.

| Argument | Meaning |
|---|---|
| `PATH` | The app folder. Default: the current folder |
| `--weeks <n>` | For a test run. Reads no commit older than `n` weeks. It can lower what the cloud asks for and never raises it. After a run that sent documents, the cloud takes the history as filled and answers that nothing is needed, although the older weeks were not sent. A run with `--weeks` that has nothing to send tells the cloud nothing |
| `--dry-run` | Prints the commits it would read, one line each with the SHA and the committer date, and sends nothing. With `--weeks` it needs no token and asks nothing |
| `--branch <name>` | The default branch. Default: the branch that is checked out. With a detached `HEAD` on GitHub Actions, the branch of `GITHUB_REF` when `GITHUB_SHA` is the commit checked out |
| `--repository <owner/name>` | Default: `GITHUB_REPOSITORY` |

It reads `MORTISE_TOKEN` and `MORTISE_CLOUD_URL` as `mortise push` does.

### Which commits

1. The tool asks `GET /api/v1/backfill` on the cloud host. The answer gives the start of the period
   and the commits the cloud has. When nothing is needed, the tool prints "History is already filled."
   and exits 0.
2. It walks the first-parent history of `HEAD` and keeps the commits whose committer date is in the
   period.
3. It picks the last commit of each week by committer date. A week runs from Monday to Sunday in UTC.
4. It leaves out the commit at `HEAD`, which `mortise push` sends, and the commits the cloud has.

The answer can name the default branch that is set on the app in the cloud. When the run reads another
branch, the tool sends nothing, prints a warning that names both branches, and exits 0. Run it on that
branch, or change the default branch in the settings of the app in Mortise Cloud.

When the cloud asks for a period and the run has no document to send, the tool tells the cloud that
the run is done, with `POST /api/v1/backfill` and no body. The cloud then stops asking. When that call
fails, the tool warns and exits 0, and the next run tells it again. Only a wrong token exits 4. A run with `--weeks` never sends it.

Run it on the default branch: the history it walks is that of the commit that is checked out.

A shallow clone has no past commits. There the tool sends nothing, with or without a token, prints "backfill needs the full
history. Set `fetch-depth: 0` on `actions/checkout`, then run the workflow again." and exits 0.

### How a past commit is read

The tool asks git to write the files of the app folder at that commit to a temporary folder outside
the app, reads them as it reads any app, and removes the folder. The working tree, the index and
`HEAD` of the checkout stay as they are. The files are those of a checkout of that commit, without
what could run a program: no git hook and no filter program runs, such as the one of Git LFS, and a
link is written as a plain file. An app below the top of the repository is read under the
`.gitignore` and `.ignore` files of the folders above it, as in the checkout. A commit whose `config/modules.php` keeps the modules outside the app folder is left out,
because those files are not in the commit.

Listing the commits downloads nothing. In a clone made with `--filter=blob:none`, git downloads the
files of the app folder that the commit needs, in one request per commit, and keeps them in `.git` as
it does for any command. The clone needs its credentials for that: on `actions/checkout`, leave
`persist-credentials` on.

It reads every commit before it sends the first document. A commit that cannot be read as an app, such
as one from before the app used `nwidart/laravel-modules`, is left out with one line, and the run goes on.
So is a commit whose document is over a limit of the cloud.

### The documents

Each document is a push document as `mortise push` writes it, with these values:

| Member | Value |
|---|---|
| `git.commit`, `git.committed_at` | The past commit and its committer date |
| `git.branch` | The default branch |
| `git.pull_request` and the head and base members | `null` |
| `git.shallow` | `false` |
| `environment` | `null` |
| `backfill` | `{ "position": n, "of": m }`: document `n` of the `m` that the run sends, counted from the newest |
| Coverage | None. The tests of a past commit did not run, so a report in the commit is not read |
| `static_analysis` of a module | `errors` is `null`: PHPStan did not run on a past commit. `baseline` comes from the baseline of that commit |
| `test_duration_ms` of a module | `null`. The tests of a past commit did not run |
| `churn` of a module | The commits of the 30 days before that commit |
| `snapshot.co_changes` | The pairs of the 30 days before that commit |

The newest commit goes first, so a run that stops early keeps the most useful part.

### Answers of the cloud

| Answer | What the tool does |
|---|---|
| `200`, `202` | Goes on with the next commit |
| `429`, `5xx`, no answer | Waits for `Retry-After`, up to 60 seconds, or 2, 4 and 8 seconds, and sends the same document again. After 3 waits in a row it warns, stops and exits 0 |
| `402`, `403` | A plan limit or an inactive app. Warns, stops and exits 0 |
| Any other | Prints the problem, stops and exits 4 |

The last line counts what was sent: "Sent 12 past commits, back to 31 Aug 2026."

### Exit codes of backfill

| Code | Meaning |
|---|---|
| 0 | Sent, or nothing to send. Also: stopped because the cloud could not be reached, limited the rate or refused for a plan reason, with a warning; a shallow clone; or a pull request from a fork without a token |
| 2 | The command line is wrong, `MORTISE_TOKEN` is not set, the folder is in no git repository with a commit, no branch is known, or `MORTISE_CLOUD_URL` is not `https` |
| 4 | The cloud refused the token or a document |

## Which module a file of a report counts for

The coverage report, the report of PHPStan and the JUnit report name each file by its path on the
machine that wrote them. That machine can be a container, so its app folder can differ from the app
folder on this computer. One rule matches a file to a module, for `modules[].coverage`,
`modules[].patch_coverage`, `modules[].static_analysis.errors`, `modules[].test_duration_ms` and the
coverage warnings of `mortise check`.

- Without `--report-root`, a file counts for a module when the folder of the module, such as
  `Modules/Billing`, is in its path: at its start or after a `/`.
  `/var/www/html/Modules/Billing/app/Models/Invoice.php` counts for Billing. So does a folder of the
  same name deeper in the path, such as `vendor/acme/Modules/Billing/X.php`, and a file under two
  module folders counts for both.
- With `--report-root <folder>`, each file is named by its path from that folder, and counts only
  for the module whose folder starts that path. `.` and `..` are resolved by name first, and a `..`
  never leaves `/`. Several `/` at the start count as one. A file outside the folder counts
  nowhere, and so does a path that does not start with `/`, such as a relative path or `C:/...`.
  With `--report-root /var/www/html`, `/var/www/html/Modules/Billing/app/Models/Invoice.php` counts
  for Billing, and `/var/www/html/vendor/acme/Modules/Billing/X.php` and
  `/repo/other-app/Modules/Billing/X.php` count for no module. Reports given with `--coverage` more
  than once merge by that path, so `/var/www/html/./Modules/Billing/X.php` and
  `/var/www/html/Modules/Billing/X.php` are one file.

The folder is the app folder of the other machine as an absolute Unix folder, one that starts with
`/`, as in a Linux container. Any other value is a usage error (exit 2) before anything is read.
Mortise does not look for the folder on this computer. A module whose folder is outside the app
folder gets no file of a report. Pest names its test files relative to the app, so with the flag
its test cases count nowhere. The baseline of PHPStan names its paths from its own folder and needs
no flag.

## Related pages

- [How to check the rules in CI](/mortise/how-to/check-rules-in-ci/)
- [How to send a read to Mortise Cloud](/mortise/how-to/send-to-mortise-cloud/)
- [mortise.json](/mortise/reference/mortise-json/)
- [Findings tab](/mortise/reference/findings/)
