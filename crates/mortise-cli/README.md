# mortise-cli

The command line tool of [Mortise](https://github.com/mortise-dev/mortise), binary `mortise`. It reads a
Laravel app that uses [`nwidart/laravel-modules`](https://github.com/nWidart/laravel-modules), without
PHP, and checks its boundary rules in CI.

- `mortise check` prints the problems of the app, each with its file and line, and exits 1 when a rule
  breaks. `--format github` marks each problem on its line in a pull request. With `MORTISE_TOKEN`
  set, a finding that the team accepted in Mortise Cloud does not fail the check.
- `mortise push` sends one read of the app to [Mortise Cloud](https://mortisecloud.com). The token comes
  from `MORTISE_TOKEN` only.
- `mortise backfill` sends one read for the last commit of each past week of the default branch, so
  the cloud has a history on the first day. It reads each commit on its own from a temporary folder.

The tool writes nothing in the app.

## Install

```
cargo install --locked mortise-cli
```

Each [GitHub release](https://github.com/mortise-dev/mortise/releases/latest) also has a binary for Linux
(x86_64 and arm64), macOS (Apple silicon) and Windows (x64), with SHA-256 sums. In GitHub Actions,
the action [`mortise-dev/setup-mortise`](https://github.com/mortise-dev/setup-mortise) installs it.

## Use

```
mortise check /path/to/laravel-app --format github
MORTISE_TOKEN=... mortise push /path/to/laravel-app
```

The flags and exit codes are in the
[command line reference](https://mortise-dev.github.io/mortise/reference/command-line/).

## Licence

MIT.
