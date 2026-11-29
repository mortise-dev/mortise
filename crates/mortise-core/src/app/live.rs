//! An app that is kept fresh: read on a worker thread, and read again when its files change.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_full::{DebounceEventResult, Debouncer, RecommendedCache, new_debouncer};

use crate::app::{AppSnapshot, ReadError, ReadOptions, reach, read_app_cached, real_root};
use crate::modules::module::{Progress, ReadCache};

/// How long file changes are collected before the app is read again.
const QUIET: Duration = Duration::from_millis(300);

/// What a [`LiveApp`] holds at this moment.
#[derive(Debug, Clone)]
pub enum LiveState {
    /// The first read has not ended.
    Reading,
    /// The last read. It stays until a later read ends.
    Ready(Arc<AppSnapshot>),
    /// The last read failed.
    Failed(Arc<ReadError>),
}

enum Command {
    /// Read everything again now, also the files that did not change.
    Refresh,
    /// Files changed: read again, but only the files that changed. True when the
    /// watcher must be set up again too, also when it would watch the same folders.
    Changed(bool),
    /// Watch the files of the app, or stop watching.
    Watch(bool),
    /// Read with other options from now on, and read again. In a box: the options are
    /// far larger than the other commands, most of all on Windows.
    Options(Box<ReadOptions>),
    Stop,
}

/// An app folder with a worker thread that reads it.
///
/// The interface never changes a snapshot: it asks for the current one with
/// [`LiveApp::state`] and is told through `on_change` that a newer one is there.
pub struct LiveApp {
    state: Arc<Mutex<LiveState>>,
    watching: Arc<AtomicBool>,
    commands: Sender<Command>,
    progress: Arc<Progress>,
}

impl LiveApp {
    /// Starts reading the app in `root`. `codes` are the codes its modules already
    /// have. `on_change` is called from the worker thread after every read.
    pub fn open(
        root: PathBuf,
        codes: BTreeMap<String, String>,
        options: ReadOptions,
        on_change: impl Fn() + Send + 'static,
    ) -> Self {
        let state = Arc::new(Mutex::new(LiveState::Reading));
        let watching = Arc::new(AtomicBool::new(false));
        let (commands, inbox) = channel();
        let cache = ReadCache::default();
        let progress = cache.progress();
        let worker = Worker {
            // The app folder as the read reaches it, so that each check of a watched
            // folder judges the folder the read opens.
            root: real_root(&root).unwrap_or(root),
            codes,
            options,
            cache,
            state: Arc::clone(&state),
            inbox,
            // The watcher reports into the same inbox.
            outbox: commands.clone(),
            on_change: Box::new(on_change),
            watcher: None,
            watched: Plan::default(),
            watching: Arc::clone(&watching),
        };
        std::thread::Builder::new()
            .name("mortise-app-reader".to_owned())
            .spawn(move || worker.run())
            .expect("a thread can be started");
        Self {
            state,
            watching,
            commands,
            progress,
        }
    }

    /// How far the read that is going on is: the PHP files read, and how many there are.
    pub fn progress(&self) -> (usize, usize) {
        self.progress.get()
    }

    /// True once the watcher that [`LiveApp::watch`] asked for is in place.
    pub fn is_watching(&self) -> bool {
        self.watching.load(Ordering::Relaxed)
    }

    /// The current state. Cheap: a snapshot is shared, not copied.
    pub fn state(&self) -> LiveState {
        self.state
            .lock()
            .expect("the state is never poisoned")
            .clone()
    }

    /// Reads the app again, now, also the files that did not change.
    pub fn refresh(&self) {
        let _ = self.commands.send(Command::Refresh);
    }

    /// Changes what the user set for the app, and reads it again.
    pub fn set_options(&self, options: ReadOptions) {
        let _ = self.commands.send(Command::Options(Box::new(options)));
    }

    /// Starts or stops reading the app again when its files change.
    pub fn watch(&self, on: bool) {
        let _ = self.commands.send(Command::Watch(on));
    }
}

impl Drop for LiveApp {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
    }
}

/// A folder to watch, and whether the folders inside it are watched too.
type Watched = (PathBuf, RecursiveMode);

/// What the watcher is set to watch.
#[derive(Debug, Default, PartialEq)]
struct Plan {
    /// The folders that are watched. Each one is there.
    folders: Vec<Watched>,
    /// The wanted folders that are not there yet, each with the folder above it that
    /// is watched in its place.
    missing: Vec<(PathBuf, PathBuf)>,
    /// The statuses file the config names, where a read opens it.
    statuses: Option<PathBuf>,
    /// The PHPStan report the last read took, and the app folder it is in.
    phpstan: Option<(PathBuf, PathBuf)>,
}

struct Worker {
    root: PathBuf,
    codes: BTreeMap<String, String>,
    options: ReadOptions,
    cache: ReadCache,
    state: Arc<Mutex<LiveState>>,
    inbox: Receiver<Command>,
    outbox: Sender<Command>,
    on_change: Box<dyn Fn() + Send>,
    watcher: Option<Debouncer<RecommendedWatcher, RecommendedCache>>,
    /// What the watcher watches. Empty while it is off.
    watched: Plan,
    watching: Arc<AtomicBool>,
}

impl Worker {
    fn run(mut self) {
        self.read(false);
        while let Ok(command) = self.inbox.recv() {
            match command {
                Command::Refresh => {
                    self.cache.clear();
                    self.read(false);
                }
                Command::Changed(rewatch) => self.read(rewatch),
                Command::Options(options) => {
                    self.options = *options;
                    self.read(false);
                }
                Command::Watch(true) => self.start_watching(),
                Command::Watch(false) => {
                    self.watcher = None;
                    self.watched = Plan::default();
                    self.watching.store(false, Ordering::Relaxed);
                }
                Command::Stop => break,
            }
        }
    }

    /// Reads the app. `rewatch` sets the watcher up again, as a folder it watched can
    /// be gone and back at the same path.
    fn read(&mut self, rewatch: bool) {
        let state = match read_app_cached(&self.root, &self.codes, &self.options, &mut self.cache) {
            Ok(app) => {
                // A code is kept once given, also for a module that is gone for a while.
                self.codes.extend(app.codes());
                LiveState::Ready(Arc::new(app))
            }
            Err(error) => LiveState::Failed(Arc::new(error)),
        };
        *self.state.lock().expect("the state is never poisoned") = state;
        // The modules folder, the statuses file or a report can move when a config
        // changes, and a wanted folder can appear.
        if self.watcher.is_some() && (rewatch || self.plan() != self.watched) {
            self.start_watching();
        }
        (self.on_change)();
    }

    /// The statuses file the config names, or the default one before the first read.
    fn statuses_file(&self) -> PathBuf {
        match &*self.state.lock().expect("the state is never poisoned") {
            LiveState::Ready(app) => app.layout.statuses_file.clone(),
            _ => self.root.join("modules_statuses.json"),
        }
    }

    /// The PHPStan report the last read took, when there was one, and the app folder
    /// as the read has it.
    fn phpstan_report(&self) -> Option<(PathBuf, PathBuf)> {
        match &*self.state.lock().expect("the state is never poisoned") {
            LiveState::Ready(app) => app
                .static_analysis_report
                .clone()
                .map(|report| (report, app.root.clone())),
            _ => None,
        }
    }

    /// What should be watched: the app folder and its config folder for the few files
    /// Mortise reads there, the whole modules folder, the folders of the statuses file
    /// and of the coverage report, and git's folder for a new commit or another branch.
    fn wanted(&self) -> Vec<Watched> {
        let (modules_dir, reports): (PathBuf, Vec<PathBuf>) =
            match &*self.state.lock().expect("the state is never poisoned") {
                // The report of the window, and the one `mortise check` reads when it differs.
                LiveState::Ready(app) => (
                    app.layout.modules_dir.clone(),
                    app.coverage_report
                        .as_ref()
                        .map(|report| report.path.clone())
                        .into_iter()
                        .chain(app.check_coverage_report.clone())
                        .collect(),
                ),
                _ => (self.root.join("Modules"), Vec::new()),
            };
        let mut wanted = vec![
            (self.root.clone(), RecursiveMode::NonRecursive),
            (self.root.join("config"), RecursiveMode::NonRecursive),
            (self.root.join(".git"), RecursiveMode::NonRecursive),
            // A tool that uses libgit2 changes only the refs and this log on a commit.
            // When `.git` is a file, as in a worktree, this folder is not there and
            // is not watched.
            (
                self.root.join(".git").join("logs"),
                RecursiveMode::NonRecursive,
            ),
            (modules_dir, RecursiveMode::Recursive),
        ];
        let statuses = self.statuses_file();
        if let Some(folder) = statuses.parent() {
            let covered = wanted.iter().any(|(watched, mode)| {
                watched == folder
                    || (*mode == RecursiveMode::Recursive && folder.starts_with(watched))
            });
            if !covered {
                wanted.push((folder.to_owned(), RecursiveMode::NonRecursive));
            }
        }
        for folder in reports.iter().filter_map(|report| report.parent()) {
            wanted.push((folder.to_owned(), RecursiveMode::NonRecursive));
        }
        wanted
    }

    /// What to watch now. A wanted folder that is not there is watched through the
    /// nearest folder above it, so that its creation is seen.
    fn plan(&self) -> Plan {
        let mut plan = Plan {
            statuses: reach(&self.root, &self.statuses_file()),
            phpstan: self.phpstan_report(),
            ..Plan::default()
        };
        // A watch opens the folder, so only a folder that a read opens is watched, at the
        // path the read opens.
        let wanted = self.wanted();
        // The folder of the PHPStan report, or the nearest folder above it in the app
        // when it is not there yet or a file is in its place.
        let phpstan = plan
            .phpstan
            .as_ref()
            .and_then(|(report, root)| {
                report
                    .parent()?
                    .ancestors()
                    .take_while(|path| path.starts_with(root))
                    .find(|path| path.is_dir())
            })
            .map(|folder| (folder.to_owned(), RecursiveMode::NonRecursive));
        for (folder, mode) in wanted
            .into_iter()
            .filter_map(|(folder, mode)| Some((reach(&self.root, &folder)?, mode)))
        {
            let watched = if folder.is_dir() {
                (folder, mode)
            } else if folder.exists() {
                // Not a folder, such as `.git` in a worktree.
                continue;
            } else {
                // When the nearest path above is a file, the folder cannot appear.
                let Some(above) = folder
                    .ancestors()
                    .find(|path| path.exists())
                    .filter(|path| path.is_dir())
                else {
                    continue;
                };
                plan.missing.push((folder.clone(), above.to_owned()));
                (above.to_owned(), RecursiveMode::NonRecursive)
            };
            add(&mut plan.folders, watched);
        }
        if let Some(watched) = phpstan {
            add(&mut plan.folders, watched);
        }
        plan
    }

    fn start_watching(&mut self) {
        self.watcher = None;
        let mut plan = self.plan();

        let outbox = self.outbox.clone();
        let root = self.root.clone();
        // The statuses file and the PHPStan report count wherever they are, also in
        // `storage`. On macOS the watcher reports paths without symbolic links, so that
        // form counts too.
        let statuses: Vec<PathBuf> = plan
            .statuses
            .iter()
            .chain(plan.phpstan.as_ref().map(|(report, _)| report))
            .flat_map(|path| {
                let real = path
                    .parent()
                    .and_then(real)
                    .zip(path.file_name())
                    .map(|(folder, name)| folder.join(name));
                std::iter::once(path.clone()).chain(real)
            })
            .map(|path| folded(&path))
            .collect();
        // A missing folder counts when it, or a folder on the way to it, appears.
        let missing = with_real(&plan.missing);
        let appears = move |path: &Path| {
            missing.iter().any(|(folder, above)| {
                folded(folder).starts_with(folded(path)) && folded(path) != folded(above)
            })
        };
        // The folder of the PHPStan report, and each folder above it in the app, can be
        // made, removed or replaced by a file. Any of these sets the watcher up again:
        // a folder that is gone and back is not watched any more.
        let on_the_way = with_real(
            &plan
                .phpstan
                .iter()
                .filter_map(|(report, root)| Some((report.parent()?.to_owned(), root.clone())))
                .collect::<Vec<_>>(),
        );
        let moves = move |path: &Path| {
            on_the_way.iter().any(|(folder, root)| {
                folded(folder).starts_with(folded(path))
                    && folded(path).starts_with(folded(root))
                    && folded(path) != folded(root)
            })
        };
        let handler = move |result: DebounceEventResult| {
            let Ok(events) = result else {
                return;
            };
            let paths = || events.iter().flat_map(|event| &event.paths);
            let rewatch = paths().any(|path| moves(path));
            let relevant = rewatch
                || paths().any(|path| {
                    statuses.contains(&folded(path)) || is_relevant(&root, path) || appears(path)
                });
            if relevant {
                let _ = outbox.send(Command::Changed(rewatch));
            }
        };
        let Ok(mut watcher) = new_debouncer(QUIET, None, handler) else {
            return;
        };
        // Only the folders that are watched are kept, so that a read after a failure
        // tries again.
        plan.folders
            .retain(|(folder, mode)| watcher.watch(folder, *mode).is_ok());
        // A report written after the read and before its folder is watched gives no
        // event. It is read with the next change in the app: a miss, once, that a read
        // here would avoid at the cost of a read each time the watcher is set up.
        self.watched = plan;
        self.watcher = Some(watcher);
        self.watching.store(true, Ordering::Relaxed);
    }
}

/// A folder wanted twice, such as a modules folder set to `config`, is watched once,
/// with its subfolders when either wants them.
fn add(folders: &mut Vec<Watched>, watched: Watched) {
    match folders.iter_mut().find(|(folder, _)| *folder == watched.0) {
        Some((_, mode)) if watched.1 == RecursiveMode::Recursive => *mode = watched.1,
        Some(_) => {}
        None => folders.push(watched),
    }
}

/// Pairs of paths, and the same pairs as the watcher reports them on macOS.
fn with_real(pairs: &[(PathBuf, PathBuf)]) -> Vec<(PathBuf, PathBuf)> {
    pairs
        .iter()
        .cloned()
        .chain(
            pairs
                .iter()
                .filter_map(|(first, second)| Some((real(first)?, real(second)?))),
        )
        .collect()
}

/// A path in lower case. On a volume that ignores case, the watcher reports the name
/// that is on the disk, which can differ in case from the name in the config.
fn folded(path: &Path) -> PathBuf {
    PathBuf::from(path.to_string_lossy().to_lowercase())
}

/// A path as the watcher reports it: without symbolic links, which macOS resolves.
/// The part that is not there yet is kept as it is.
fn real(path: &Path) -> Option<PathBuf> {
    let there = path.ancestors().find(|path| path.exists())?;
    let rest = path.strip_prefix(there).ok()?;
    Some(std::fs::canonicalize(there).ok()?.join(rest))
}

/// False for what Mortise never reads and what changes in bulk: installed packages,
/// logs and caches, and git's own files except the few that change with a commit or
/// a checkout. Only the part of the path inside the app counts.
fn is_relevant(root: &Path, path: &Path) -> bool {
    let inside = path.strip_prefix(root).unwrap_or(path);
    let mut parts = inside.components().filter_map(|part| match part {
        Component::Normal(name) => name.to_str(),
        _ => None,
    });
    if inside.starts_with(".git") {
        // The index is rewritten by every `git status` of every editor: not that.
        let git: Vec<&str> = parts.skip(1).collect();
        return matches!(
            git.as_slice(),
            ["HEAD" | "COMMIT_EDITMSG" | "ORIG_HEAD" | "packed-refs"] | ["logs", "HEAD"]
        );
    }
    // A coverage report is a file Mortise reads, wherever it is written.
    if inside
        .extension()
        .is_some_and(|extension| extension == "xml")
    {
        return true;
    }
    !parts.any(|name| matches!(name, "vendor" | "node_modules" | ".git" | "storage"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_packages_logs_and_most_git_files_are_not_relevant() {
        let root = Path::new("/home/storage/shop-api");
        let relevant = |path: &str| is_relevant(root, &root.join(path));
        assert!(relevant("modules_statuses.json"));
        assert!(relevant("Modules/Blog/app/Models/Post.php"));
        assert!(relevant("build/coverage/clover.xml"));
        assert!(relevant("storage/coverage/clover.xml"));
        assert!(!relevant("vendor/composer/installed.json"));
        assert!(!relevant("Modules/Blog/node_modules/x/index.js"));
        assert!(!relevant("storage/logs/laravel.log"));

        assert!(relevant(".git/HEAD"));
        assert!(relevant(".git/COMMIT_EDITMSG"));
        assert!(relevant(".git/logs/HEAD"));
        assert!(!relevant(".git/logs/refs/heads/main"));
        assert!(!relevant(".git/index"));
        assert!(!relevant(".git/index.lock"));
        assert!(!relevant(".git/objects/ab/cdef"));
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_or_a_statuses_file_that_a_read_does_not_open_is_not_watched() {
        use std::os::unix::fs::symlink;
        let (app, outside) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        symlink(outside.path(), app.path().join("Modules")).unwrap();
        symlink(outside.path(), app.path().join("config")).unwrap();
        let statuses = outside.path().join("modules_statuses.json");
        std::fs::write(&statuses, "{}").unwrap();
        symlink(&statuses, app.path().join("modules_statuses.json")).unwrap();
        let (outbox, inbox) = channel();
        let worker = Worker {
            root: std::fs::canonicalize(app.path()).unwrap(),
            codes: BTreeMap::new(),
            options: ReadOptions::default(),
            cache: ReadCache::default(),
            state: Arc::new(Mutex::new(LiveState::Reading)),
            inbox,
            outbox,
            on_change: Box::new(|| {}),
            watcher: None,
            watched: Plan::default(),
            watching: Arc::new(AtomicBool::new(false)),
        };
        let plan = worker.plan();
        assert_eq!(plan.statuses, None);
        assert_eq!(
            plan.folders,
            [(worker.root.clone(), RecursiveMode::NonRecursive)]
        );
    }
}
