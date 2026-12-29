//! Applies a preview to disk, records what was done and can take it back.

use crate::engine::{Item, Status};
use crate::Error;
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    #[default]
    Move,
    Copy,
    Hardlink,
    Symlink,
    /// Changes nothing; reports what would happen.
    Test,
    /// The tracks of MKV files were changed (see [`crate::tracks`]); only
    /// found in the history, never chosen for a rename.
    Tracks,
    /// Audio files were written anew with another volume (see
    /// [`crate::loudness`]); only found in the history.
    Loudness,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OnConflict {
    #[default]
    Skip,
    Overwrite,
    /// Append " (2)", " (3)", ... until the name is free.
    Index,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub from: PathBuf,
    pub to: PathBuf,
    /// A file that had this name before went to the recycle bin.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replaced: bool,
    /// The file that had this name before was deleted for good: its drive has
    /// no recycle bin and the user allowed replacing there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lost: bool,
    /// Track changes only: the tracks the file had before, to set its flags,
    /// languages and names back. With `from` equal to `to` and `replaced`, the
    /// file was written anew and the original went to the recycle bin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracks: Option<Vec<crate::tracks::Track>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Failure {
    pub path: PathBuf,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplyReport {
    pub action: Action,
    pub done: Vec<Change>,
    pub skipped: Vec<Failure>,
    pub failed: Vec<Failure>,
    pub history_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub time: String,
    pub action: Action,
    pub changes: Vec<Change>,
    #[serde(default)]
    pub undone: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UndoReport {
    pub id: String,
    pub restored: usize,
    pub failed: Vec<Failure>,
    /// Names whose earlier file was replaced; that file is in the recycle bin.
    #[serde(default)]
    pub in_trash: Vec<PathBuf>,
    /// Names whose earlier file was replaced for good; it cannot be brought back.
    #[serde(default)]
    pub lost: Vec<PathBuf>,
}

const MAX_ENTRIES: usize = 200;

/// Marks a portable copy: with this file next to the program, settings and
/// history stay in the folder `data` beside it and nothing is written elsewhere.
pub const PORTABLE_MARKER: &str = "portable.txt";

fn portable_dir(exe: &Path) -> Option<PathBuf> {
    let folder = exe.parent()?;
    folder
        .join(PORTABLE_MARKER)
        .is_file()
        .then(|| folder.join("data"))
}

/// The data folder of a portable copy; `None` for an installed one.
pub fn portable_home() -> Option<PathBuf> {
    portable_dir(&std::env::current_exe().ok()?)
}

/// Folder for settings and history. `FILE_RENAMER_HOME` overrides everything;
/// a portable copy uses its own folder, an installed one the user's settings folder.
pub fn home() -> PathBuf {
    if let Some(dir) = std::env::var_os("FILE_RENAMER_HOME") {
        return PathBuf::from(dir);
    }
    if let Some(dir) = portable_home() {
        return dir;
    }
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("File Renamer")
}

fn history_file(home: &Path) -> PathBuf {
    home.join("history.json")
}

/// The history, including renames of a run that did not get to its end.
pub fn load() -> Vec<Entry> {
    let home = home();
    recover(&home);
    let mut entries = read(&home);
    for entry in &mut entries {
        if entry.changes.iter().any(|c| is_parked(&c.to)) {
            entry.changes = without_parking(&entry.changes);
        }
    }
    entries
}

fn read(home: &Path) -> Vec<Entry> {
    fs::read(history_file(home))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save(home: &Path, entries: &[Entry]) -> Result<(), Error> {
    fs::create_dir_all(home)?;
    let tmp = history_file(home).with_extension("json.tmp");
    fs::write(
        &tmp,
        serde_json::to_vec_pretty(entries).map_err(|e| Error::Other(e.to_string()))?,
    )?;
    fs::rename(tmp, history_file(home))?;
    Ok(())
}

const JOURNAL_PREFIX: &str = "running-";

/// Notes every change of a run the moment it is made. The history itself is
/// written when the run ends; if the program is closed or the computer fails
/// before that, the journal stays behind and [`recover`] turns it into a
/// history entry, so the renames made until then can still be taken back.
struct Journal {
    file: File,
    path: PathBuf,
}

/// First line of a journal; the changes follow, one per line.
#[derive(Serialize, Deserialize)]
struct JournalHead {
    time: String,
    action: Action,
}

impl Journal {
    fn start(home: &Path, action: Action) -> std::io::Result<Journal> {
        fs::create_dir_all(home)?;
        let now = Local::now();
        let stamp = now.format("%Y%m%d-%H%M%S-%3f");
        let path = home.join(format!(
            "{JOURNAL_PREFIX}{stamp}-{}.jsonl",
            std::process::id()
        ));
        // Opened for writing in full: syncing to disk needs more than the right to append.
        let mut file = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)?;
        // The lock tells a run that is still going from one that broke off.
        file.lock()?;
        let head = JournalHead {
            time: now.format("%Y-%m-%d %H:%M:%S").to_string(),
            action,
        };
        writeln!(file, "{}", serde_json::to_string(&head)?)?;
        Ok(Journal { file, path })
    }

    fn add(&mut self, change: &Change) -> std::io::Result<()> {
        writeln!(self.file, "{}", serde_json::to_string(change)?)?;
        self.file.sync_data()
    }

    /// The run ended and the history has its entry.
    fn finish(self) {
        let Journal { file, path } = self;
        drop(file);
        let _ = fs::remove_file(path);
    }
}

/// Moves what broken-off runs left behind into the history.
fn recover(home: &Path) {
    let Ok(folder) = fs::read_dir(home) else {
        return;
    };
    for path in folder.flatten().map(|e| e.path()) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if !name.starts_with(JOURNAL_PREFIX) || !name.ends_with(".jsonl") {
            continue;
        }
        let Ok(file) = File::options().read(true).write(true).open(&path) else {
            continue;
        };
        // Locked: that run is still at work, here or in another window.
        if file.try_lock().is_err() {
            continue;
        }
        let text = std::io::read_to_string(&file).unwrap_or_default();
        let mut lines = text.lines();
        let head: Option<JournalHead> = lines.next().and_then(|l| serde_json::from_str(l).ok());
        // A line cut short by the failure is left out.
        let changes: Vec<Change> = lines.filter_map(|l| serde_json::from_str(l).ok()).collect();
        if let (Some(head), false) = (head, changes.is_empty()) {
            if push_entry(home, head.time, head.action, &changes).is_err() {
                continue;
            }
        }
        drop(file);
        let _ = fs::remove_file(&path);
    }
}

fn key_of(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

fn same_ignoring_case(a: &Path, b: &Path) -> bool {
    key_of(a) == key_of(b)
}

fn free_name(target: &Path) -> PathBuf {
    let stem = target
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let ext = target.extension().and_then(|e| e.to_str());
    for n in 2..10_000 {
        let name = match ext {
            Some(ext) => format!("{stem} ({n}).{ext}"),
            None => format!("{stem} ({n})"),
        };
        let candidate = target.with_file_name(name);
        if !candidate.exists() {
            return candidate;
        }
    }
    target.to_path_buf()
}

/// True when the folder lists the file with exactly this spelling.
fn spelled_on_disk(path: &Path) -> bool {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return false;
    };
    fs::read_dir(parent)
        .map(|entries| entries.flatten().any(|e| e.file_name() == name))
        .unwrap_or(false)
}

/// Renames by way of a temporary name and puts the file back if the second step fails.
fn rename_via_temporary(from: &Path, to: &Path) -> std::io::Result<()> {
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    let mut temporary = to.with_file_name(format!("{name}.renaming"));
    let mut n = 1;
    while temporary.exists() {
        n += 1;
        temporary = to.with_file_name(format!("{name}.renaming{n}"));
    }
    fs::rename(from, &temporary)?;
    if let Err(e) = fs::rename(&temporary, to) {
        let _ = fs::rename(&temporary, from);
        return Err(e);
    }
    Ok(())
}

/// Changes only upper and lower case of a name. Some network shares and drives
/// accept such a rename and keep the old spelling, so the result is checked on
/// disk and, if needed, reached through a temporary name.
fn change_case(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::rename(from, to)?;
    if spelled_on_disk(to) {
        return Ok(());
    }
    rename_via_temporary(from, to)?;
    if spelled_on_disk(to) {
        Ok(())
    } else {
        Err(std::io::Error::other("case_not_changed"))
    }
}

fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if from != to && from.parent() == to.parent() && same_ignoring_case(from, to) {
        return change_case(from, to);
    }
    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        // Different drive: copy, then remove the original.
        Err(_) if from.exists() && !same_ignoring_case(from, to) => {
            fs::copy(from, to)?;
            fs::remove_file(from)
        }
        Err(e) => Err(e),
    }
}

fn symlink(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(from, to)
    }
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_file(from, to)
    }
}

/// Carries out the preview. Only items with a target that are `Ok` or `Conflict` are touched.
///
/// `without_trash` allows replacing a file on a drive that has no recycle bin;
/// that file is then deleted for good. Elsewhere it makes no difference.
pub fn apply(
    items: &[Item],
    action: Action,
    on_conflict: OnConflict,
    without_trash: bool,
) -> ApplyReport {
    apply_in(&home(), items, action, on_conflict, without_trash)
}

/// [`apply`] with the history kept in `home`.
pub(crate) fn apply_in(
    home: &Path,
    items: &[Item],
    action: Action,
    on_conflict: OnConflict,
    without_trash: bool,
) -> ApplyReport {
    let mut report = ApplyReport {
        action,
        done: Vec::new(),
        skipped: Vec::new(),
        failed: Vec::new(),
        history_id: None,
    };
    // Without a journal the run still works; it then relies on its end alone.
    let mut journal = (action != Action::Test)
        .then(|| Journal::start(home, action).ok())
        .flatten();
    // Videos first: a subtitle goes where its video went, or stays with it.
    let (leaders, followers): (Vec<&Item>, Vec<&Item>) =
        items.iter().partition(|item| item.follows.is_none());
    let due = |item: &&Item| {
        item.target.is_some() && matches!(item.status, Status::Ok | Status::Conflict)
    };
    // Files of the list are not replaced by others of it, unless they have
    // their right name already and the user chose to replace.
    let listed: HashSet<String> = items
        .iter()
        .filter(|item| item.status != Status::Unchanged)
        .map(|item| key_of(&item.source))
        .collect();
    // Names their files have given up.
    let mut given_up: HashSet<String> = HashSet::new();
    // Per video that was due: the planned name and the one it got, if any.
    let mut outcomes: HashMap<&Path, Option<(&Path, PathBuf)>> = HashMap::new();
    for group in [leaders, followers] {
        let group: Vec<&Item> = group.into_iter().filter(due).collect();
        let mut parked: HashMap<&Path, PathBuf> = HashMap::new();
        for step in sequence(&group, action) {
            let item = match step {
                Step::Rename(i) => group[i],
                Step::Park(i) => {
                    let source = group[i].source.as_path();
                    if action != Action::Test {
                        let aside = parking_name(source);
                        // Without it, the files that wait for the name keep theirs.
                        if fs::rename(source, &aside).is_err() {
                            continue;
                        }
                        let change = Change {
                            from: source.to_path_buf(),
                            to: aside.clone(),
                            replaced: false,
                            lost: false,
                            tracks: None,
                        };
                        if let Some(journal) = &mut journal {
                            let _ = journal.add(&change);
                        }
                        report.done.push(change);
                        parked.insert(source, aside);
                    }
                    given_up.insert(key_of(source));
                    continue;
                }
            };
            let Some(planned) = &item.target else {
                continue;
            };
            let aside = parked.get(item.source.as_path());
            let mut to = planned.clone();
            if let Some(outcome) = item.follows.as_deref().and_then(|v| outcomes.get(v)) {
                match outcome {
                    None => {
                        report.skipped.push(Failure {
                            path: item.source.clone(),
                            reason: "video_not_renamed".into(),
                        });
                        if let Some(aside) = aside {
                            unpark(aside, &item.source, &mut report);
                        }
                        continue;
                    }
                    Some((planned, actual)) => to = beside(&to, planned, actual),
                }
            }
            let name = key_of(&to);
            let left = given_up.contains(&name);
            let on_conflict = match on_conflict {
                OnConflict::Overwrite
                    if listed.contains(&name) && !left && name != key_of(&item.source) =>
                {
                    OnConflict::Skip
                }
                other => other,
            };
            let got = apply_one(
                aside.unwrap_or(&item.source),
                to,
                action,
                on_conflict,
                without_trash,
                left,
                &mut report,
            );
            if let (Some(change), Some(journal)) =
                (report.done.last().filter(|_| got), &mut journal)
            {
                let _ = journal.add(change);
            }
            if got && matches!(action, Action::Move | Action::Test) {
                given_up.insert(key_of(&item.source));
            }
            let actual = report.done.last().filter(|_| got).map(|c| c.to.clone());
            outcomes.insert(&item.source, actual.map(|to| (planned.as_path(), to)));
            if let (Some(aside), false) = (aside, got) {
                for failure in report.skipped.iter_mut().chain(&mut report.failed) {
                    if failure.path == *aside {
                        failure.path = item.source.clone();
                    }
                }
                unpark(aside, &item.source, &mut report);
            }
        }
    }
    if action != Action::Test && !report.done.is_empty() {
        report.history_id = record(home, action, &report.done).ok();
    }
    // Kept if the history could not be written: the next start reads it.
    if let Some(journal) = journal {
        if report.done.is_empty() || report.history_id.is_some() {
            journal.finish();
        }
    }
    report.done = without_parking(&report.done);
    report
}

/// A step of a run; the number is that of the item.
enum Step {
    /// Puts the file aside, so that another one can take its name.
    Park(usize),
    Rename(usize),
}

/// The order in which files can take over each other's names: first the file
/// that holds a name, then the one that gets it. Where they go round in a
/// circle, one is put aside.
fn sequence(items: &[&Item], action: Action) -> Vec<Step> {
    if !matches!(action, Action::Move | Action::Test) {
        // The originals stay, so no name becomes free.
        return (0..items.len()).map(Step::Rename).collect();
    }
    let holders: HashMap<String, usize> = items
        .iter()
        .enumerate()
        .map(|(i, item)| (key_of(&item.source), i))
        .collect();
    let holder = |i: usize| {
        let target = items[i].target.as_deref()?;
        holders.get(&key_of(target)).copied().filter(|h| *h != i)
    };
    let mut steps = Vec::new();
    let mut placed = vec![false; items.len()];
    for first in 0..items.len() {
        let mut chain: Vec<usize> = Vec::new();
        let mut next = Some(first);
        while let Some(i) = next.filter(|i| !placed[*i]) {
            if chain.contains(&i) {
                steps.push(Step::Park(i));
                break;
            }
            chain.push(i);
            next = holder(i);
        }
        for i in chain.into_iter().rev() {
            placed[i] = true;
            steps.push(Step::Rename(i));
        }
    }
    steps
}

/// The ending of a file that was put aside for a moment.
const PARKED: &str = "renovo-tmp";

fn is_parked(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == PARKED)
}

fn parking_name(source: &Path) -> PathBuf {
    let name = source.file_name().unwrap_or_default().to_string_lossy();
    let aside = source.with_file_name(format!("{name}.{PARKED}"));
    if aside.exists() {
        free_name(&aside)
    } else {
        aside
    }
}

/// Gives a file that was put aside its name back, because it got no new one.
/// If another file has that name by now, it gets a number.
fn unpark(aside: &Path, source: &Path, report: &mut ApplyReport) {
    let back = if source.exists() {
        free_name(source)
    } else {
        source.to_path_buf()
    };
    if fs::rename(aside, &back).is_err() {
        return;
    }
    if back == source {
        report.done.retain(|c| c.to != aside);
    } else {
        report.done.push(Change {
            from: aside.to_path_buf(),
            to: back,
            replaced: false,
            lost: false,
            tracks: None,
        });
    }
}

/// The changes as a person sees them: from the old name to the new one, without
/// the stop on the way. The history keeps every step, so that all of them can
/// be taken back in turn.
fn without_parking(changes: &[Change]) -> Vec<Change> {
    let stops: HashMap<&Path, &Path> = changes
        .iter()
        .filter(|c| is_parked(&c.to))
        .map(|c| (c.to.as_path(), c.from.as_path()))
        .collect();
    changes
        .iter()
        .filter(|c| !is_parked(&c.to))
        .map(|c| Change {
            from: stops
                .get(c.from.as_path())
                .map_or_else(|| c.from.clone(), |from| from.to_path_buf()),
            ..c.clone()
        })
        .collect()
}

/// The name of a subtitle after its video got another name than planned:
/// "Dune (2021).de.srt" beside "Dune (2021) (2).mkv" is "Dune (2021) (2).de.srt".
fn beside(subtitle: &Path, planned: &Path, actual: &Path) -> PathBuf {
    let stem = |p: &Path| p.file_stem().map(|s| s.to_string_lossy().into_owned());
    let name = subtitle.file_name().map(|n| n.to_string_lossy());
    match (name, stem(planned), stem(actual)) {
        (Some(name), Some(planned), Some(actual)) if planned != actual => name
            .strip_prefix(planned.as_str())
            .map(|rest| subtitle.with_file_name(format!("{actual}{rest}")))
            .unwrap_or_else(|| subtitle.to_path_buf()),
        _ => subtitle.to_path_buf(),
    }
}

/// Carries out one change and files it in the report. True when it was made.
/// Puts a file that is about to be replaced into the recycle bin. Where there
/// is none the file stays, since replacing it could not be taken back, unless
/// the user allowed it with `without_trash`. True when the file is gone for good.
pub(crate) fn discard(path: &Path, without_trash: bool) -> Result<bool, String> {
    discard_on(path, has_recycle_bin(path), without_trash)
}

fn discard_on(path: &Path, recycle_bin: bool, without_trash: bool) -> Result<bool, String> {
    if recycle_bin {
        return trash::delete(path)
            .map(|()| false)
            .map_err(|_| "no_trash".to_string());
    }
    if !without_trash {
        return Err("no_trash".into());
    }
    fs::remove_file(path)
        .map(|()| true)
        .map_err(|e| e.to_string())
}

/// Windows deletes for good, without saying so, on drives that have no recycle
/// bin: network shares, memory sticks and the like. Only fixed drives have one.
#[cfg(windows)]
fn has_recycle_bin(path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Component, Prefix};

    extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
    }
    const DRIVE_FIXED: u32 = 3;

    let Ok(full) = fs::canonicalize(path) else {
        return false;
    };
    let Some(Component::Prefix(prefix)) = full.components().next() else {
        return false;
    };
    let letter = match prefix.kind() {
        Prefix::Disk(l) | Prefix::VerbatimDisk(l) => l as char,
        _ => return false,
    };
    let root: Vec<u16> = std::ffi::OsStr::new(&format!("{letter}:\\"))
        .encode_wide()
        .chain(Some(0))
        .collect();
    // SAFETY: `root` is a NUL-terminated UTF-16 string that outlives the call.
    unsafe { GetDriveTypeW(root.as_ptr()) == DRIVE_FIXED }
}

#[cfg(not(windows))]
fn has_recycle_bin(_path: &Path) -> bool {
    true
}

fn apply_one(
    from: &Path,
    mut to: PathBuf,
    action: Action,
    on_conflict: OnConflict,
    without_trash: bool,
    // The file that had this name has gone, in a test run only on paper.
    left: bool,
    report: &mut ApplyReport,
) -> bool {
    if !from.exists() {
        report.failed.push(Failure {
            path: from.to_path_buf(),
            reason: "source_missing".into(),
        });
        return false;
    }
    // Where upper and lower case are different files, "a.txt" may already
    // exist beside "A.txt"; then the target is taken like any other.
    let case_only = same_ignoring_case(from, &to) && !(from != to && spelled_on_disk(&to));
    let taken = !case_only
        && ((to.exists() && !(left && action == Action::Test))
            || (action == Action::Test
                && report.done.iter().any(|c| same_ignoring_case(&c.to, &to))));
    let mut replaced = false;
    let mut lost = false;
    if taken {
        match on_conflict {
            OnConflict::Skip => {
                report.skipped.push(Failure {
                    path: from.to_path_buf(),
                    reason: "target_exists".into(),
                });
                return false;
            }
            OnConflict::Index => to = free_name(&to),
            OnConflict::Overwrite => {
                if action != Action::Test {
                    match discard(&to, without_trash) {
                        Ok(for_good) => lost = for_good,
                        Err(reason) => {
                            report.failed.push(Failure {
                                path: from.to_path_buf(),
                                reason,
                            });
                            return false;
                        }
                    }
                }
                replaced = !lost;
            }
        }
    }
    let result = (|| -> std::io::Result<()> {
        if action == Action::Test {
            return Ok(());
        }
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)?;
        }
        match action {
            Action::Move => move_file(from, &to),
            Action::Copy => fs::copy(from, &to).map(|_| ()),
            Action::Hardlink => fs::hard_link(from, &to),
            Action::Symlink => symlink(from, &to),
            Action::Test => Ok(()),
            Action::Tracks | Action::Loudness => Err(std::io::Error::other("not_a_rename")),
        }
    })();
    match result {
        Ok(()) => {
            report.done.push(Change {
                from: from.to_path_buf(),
                to,
                replaced,
                lost,
                tracks: None,
            });
            true
        }
        Err(e) => {
            report.failed.push(Failure {
                path: from.to_path_buf(),
                reason: e.to_string(),
            });
            false
        }
    }
}

fn record(home: &Path, action: Action, changes: &[Change]) -> Result<String, Error> {
    let time = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    push_entry(home, time, action, changes)
}

fn push_entry(
    home: &Path,
    time: String,
    action: Action,
    changes: &[Change],
) -> Result<String, Error> {
    let mut entries = read(home);
    let mut id = Local::now().format("%Y%m%d-%H%M%S-%3f").to_string();
    while entries.iter().any(|e| e.id == id) {
        id.push('x');
    }
    entries.push(Entry {
        id: id.clone(),
        time,
        action,
        changes: changes.to_vec(),
        undone: false,
    });
    if entries.len() > MAX_ENTRIES {
        let extra = entries.len() - MAX_ENTRIES;
        entries.drain(..extra);
    }
    save(home, &entries)?;
    Ok(id)
}

/// Takes back one history entry; without an id, the most recent one that is still in effect.
pub fn undo(id: Option<&str>) -> Result<UndoReport, Error> {
    undo_in(&home(), id)
}

/// [`undo`] with the history kept in `home`.
fn undo_in(home: &Path, id: Option<&str>) -> Result<UndoReport, Error> {
    recover(home);
    let mut entries = read(home);
    let index = match id {
        Some(id) => entries.iter().position(|e| e.id == id),
        None => entries.iter().rposition(|e| !e.undone),
    }
    .ok_or_else(|| Error::Other("nothing_to_undo".into()))?;
    if entries[index].undone {
        return Err(Error::Other("already_undone".into()));
    }
    let entry = entries[index].clone();
    let mut report = UndoReport {
        id: entry.id.clone(),
        restored: 0,
        failed: Vec::new(),
        in_trash: Vec::new(),
        lost: Vec::new(),
    };
    for change in entry.changes.iter().rev() {
        let mut back_from_trash = false;
        let result = (|| -> std::io::Result<()> {
            match entry.action {
                Action::Move => {
                    if change.from.exists() && !same_ignoring_case(&change.from, &change.to) {
                        return Err(std::io::Error::other("original_name_taken"));
                    }
                    if let Some(parent) = change.from.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    move_file(&change.to, &change.from)?;
                    remove_empty_parents(&change.to);
                    Ok(())
                }
                // The original was never touched; remove what was created.
                Action::Copy | Action::Hardlink | Action::Symlink => {
                    fs::remove_file(&change.to)?;
                    remove_empty_parents(&change.to);
                    Ok(())
                }
                Action::Tracks => undo_tracks(change),
                // Without a recycle bin the original was deleted for good.
                Action::Loudness => undo_written(change).unwrap_or_else(|| {
                    Err(std::io::Error::other(if change.lost {
                        "original_deleted"
                    } else {
                        "nothing_recorded"
                    }))
                }),
                Action::Test => Ok(()),
            }
        })();
        // The file the rename replaced comes back from the recycle bin.
        if result.is_ok()
            && change.replaced
            && matches!(
                entry.action,
                Action::Move | Action::Copy | Action::Hardlink | Action::Symlink
            )
            && !change.to.exists()
        {
            back_from_trash = restore_from_trash(&change.to).is_ok();
        }
        match result {
            Ok(()) => {
                if !is_parked(&change.to) {
                    report.restored += 1;
                }
                if change.replaced
                    && !back_from_trash
                    && !matches!(
                        entry.action,
                        Action::Test | Action::Tracks | Action::Loudness
                    )
                {
                    report.in_trash.push(change.to.clone());
                }
                if change.lost {
                    report.lost.push(change.to.clone());
                }
            }
            Err(e) => report.failed.push(Failure {
                path: change.to.clone(),
                reason: e.to_string(),
            }),
        }
    }
    entries[index].undone = report.failed.is_empty();
    save(home, &entries)?;
    Ok(report)
}

/// Takes back a file that was written anew: its copy in another folder is
/// removed, or the original comes back from the recycle bin. `None` when the
/// file was changed in place instead.
fn undo_written(change: &Change) -> Option<std::io::Result<()>> {
    use std::io::Error as IoError;
    // Written to another folder: the original was never touched.
    if !same_ignoring_case(&change.from, &change.to) {
        return Some(fs::remove_file(&change.to));
    }
    // Written anew in place: the original is in the recycle bin.
    if change.replaced {
        if change.lost {
            return Some(Err(IoError::other("original_deleted")));
        }
        let restore = || {
            let original = find_in_trash(&change.from).map_err(IoError::other)?;
            if change.from.exists() {
                trash::delete(&change.from).map_err(|_| IoError::other("no_trash"))?;
            }
            restore_item(original).map_err(IoError::other)
        };
        return Some(restore());
    }
    None
}

/// Takes back what was done to the tracks of one file.
fn undo_tracks(change: &Change) -> std::io::Result<()> {
    use std::io::Error as IoError;
    if let Some(result) = undo_written(change) {
        return result;
    }
    // Changed in place: set flags, languages and names back.
    let before = change
        .tracks
        .as_deref()
        .ok_or_else(|| IoError::other("nothing_recorded"))?;
    let tools = crate::tracks::Tools::find(&crate::settings::load().mkvtoolnix_path)
        .ok_or_else(|| IoError::other("no_mkvtoolnix"))?;
    crate::tracks::set_back(&tools, &change.from, before).map_err(IoError::other)
}

#[cfg(any(windows, all(unix, not(target_os = "macos"))))]
fn same_trash_path(a: &Path, b: &Path) -> bool {
    let clean = |p: &Path| {
        let full = fs::canonicalize(p.parent().unwrap_or(p))
            .map(|d| d.join(p.file_name().unwrap_or_default()))
            .unwrap_or_else(|_| p.to_path_buf());
        let text = full.to_string_lossy().into_owned();
        let text = text
            .strip_prefix(r"\\?\")
            .map(str::to_string)
            .unwrap_or(text);
        if cfg!(windows) {
            text.to_lowercase()
        } else {
            text
        }
    };
    clean(a) == clean(b)
}

/// The newest item in the recycle bin that was at `path`.
#[cfg(any(windows, all(unix, not(target_os = "macos"))))]
fn find_in_trash(path: &Path) -> Result<trash::TrashItem, String> {
    trash::os_limited::list()
        .map_err(|_| "trash_unreadable".to_string())?
        .into_iter()
        .filter(|item| same_trash_path(&item.original_path(), path))
        .max_by_key(|item| item.time_deleted)
        .ok_or_else(|| "not_in_trash".to_string())
}

#[cfg(any(windows, all(unix, not(target_os = "macos"))))]
fn restore_item(item: trash::TrashItem) -> Result<(), String> {
    trash::os_limited::restore_all([item]).map_err(|_| "restore_failed".to_string())
}

#[cfg(not(any(windows, all(unix, not(target_os = "macos")))))]
fn find_in_trash(_path: &Path) -> Result<trash::TrashItem, String> {
    Err("restore_by_hand".into())
}

#[cfg(not(any(windows, all(unix, not(target_os = "macos")))))]
fn restore_item(_item: trash::TrashItem) -> Result<(), String> {
    Err("restore_by_hand".into())
}

/// Puts the newest file that was at `path` back from the recycle bin.
fn restore_from_trash(path: &Path) -> Result<(), String> {
    restore_item(find_in_trash(path)?)
}

/// Starts or continues the history entry of a batch of track changes and
/// notes one file in it. Each file is written to the history at once, so a
/// batch that breaks off can still be taken back as far as it got.
///
/// `run` is the id this returned for the batch's first file; `None` starts a
/// new entry.
pub fn note_tracks(run: Option<&str>, change: Change) -> Result<String, Error> {
    note_in(&home(), Action::Tracks, run, change)
}

/// Like [`note_tracks`], for a batch of volume changes.
pub fn note_loudness(run: Option<&str>, change: Change) -> Result<String, Error> {
    note_in(&home(), Action::Loudness, run, change)
}

fn note_in(
    home: &Path,
    action: Action,
    run: Option<&str>,
    change: Change,
) -> Result<String, Error> {
    let mut entries = read(home);
    if let Some(entry) = run.and_then(|id| {
        entries
            .iter_mut()
            .find(|e| e.id == id && e.action == action && !e.undone)
    }) {
        entry.changes.push(change);
        let id = entry.id.clone();
        save(home, &entries)?;
        return Ok(id);
    }
    record(home, action, &[change])
}

/// Removes folders that the rename created and the undo left empty.
fn remove_empty_parents(path: &Path) {
    let mut dir = path.parent();
    for _ in 0..4 {
        match dir {
            Some(d) if fs::remove_dir(d).is_ok() => dir = d.parent(),
            _ => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rename_that_only_changes_case_shows_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir
            .path()
            .join("INVINCIBLE s03e01 YOU'RE NOT LAUGHING NOW.mkv");
        let to = dir
            .path()
            .join("Invincible s03e01 You're Not Laughing Now.mkv");
        fs::write(&from, b"x").unwrap();
        move_file(&from, &to).unwrap();
        assert!(spelled_on_disk(&to));
        assert!(!spelled_on_disk(&from));

        // The way round a drive that ignores such a rename.
        rename_via_temporary(&to, &from).unwrap();
        assert!(spelled_on_disk(&from));
        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(names.len(), 1, "no temporary file is left behind");
    }

    #[test]
    fn a_run_that_broke_off_still_reaches_the_history() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let change = |n: u32| Change {
            from: home.join(format!("old{n}.mkv")),
            to: home.join(format!("new{n}.mkv")),
            replaced: false,
            lost: false,
            tracks: None,
        };
        let mut journal = Journal::start(home, Action::Move).unwrap();
        journal.add(&change(1)).unwrap();
        journal.add(&change(2)).unwrap();

        // While the run is going, its journal is left alone.
        recover(home);
        assert!(read(home).is_empty());
        assert!(journal.path.exists());

        // The program ends without finishing the run; a half-written line stays behind.
        let path = journal.path.clone();
        drop(journal);
        let mut text = fs::read_to_string(&path).unwrap();
        text.push_str("{\"from\":\"C:/cut");
        fs::write(&path, text).unwrap();

        recover(home);
        let entries = read(home);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].action, Action::Move);
        assert_eq!(entries[0].changes, [change(1), change(2)]);
        assert!(!entries[0].undone);
        assert!(!path.exists());

        // A second look adds nothing.
        recover(home);
        assert_eq!(read(home).len(), 1);
    }

    fn swap(dir: &Path, moves: &[(&str, &str)]) -> Vec<Item> {
        moves
            .iter()
            .map(|(from, to)| Item {
                source: dir.join(from),
                target: Some(dir.join(to)),
                status: Status::Ok,
                detail: String::new(),
                matched: String::new(),
                group: String::new(),
                follows: None,
                episode: None,
            })
            .collect()
    }

    /// Name and content of every file in the folder.
    fn listing(dir: &Path) -> Vec<(String, String)> {
        let mut list: Vec<(String, String)> = fs::read_dir(dir)
            .unwrap()
            .flatten()
            .filter(|e| e.path().is_file())
            .map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                (name, fs::read_to_string(e.path()).unwrap())
            })
            .collect();
        list.sort();
        list
    }

    #[test]
    fn files_swap_their_names_and_get_them_back() {
        let dir = tempfile::tempdir().unwrap();
        let (home, dir) = (dir.path().join("home"), dir.path());
        for name in ["1", "2", "3", "4", "5"] {
            fs::write(dir.join(name), name).unwrap();
        }
        let before = listing(dir);
        // 1, 2 and 3 go round in a circle, 5 waits for 4.
        let items = swap(
            dir,
            &[("5", "4"), ("1", "2"), ("2", "3"), ("3", "1"), ("4", "6")],
        );
        for on_conflict in [OnConflict::Skip, OnConflict::Overwrite] {
            let test = apply_in(&home, &items, Action::Test, on_conflict, false);
            assert_eq!(test.done.len(), 5);
            assert_eq!(listing(dir), before);

            let report = apply_in(&home, &items, Action::Move, on_conflict, false);
            assert!(report.failed.is_empty() && report.skipped.is_empty());
            let mut done: Vec<(PathBuf, PathBuf)> = report
                .done
                .iter()
                .map(|c| (c.from.clone(), c.to.clone()))
                .collect();
            let mut wanted: Vec<(PathBuf, PathBuf)> = items
                .iter()
                .map(|i| (i.source.clone(), i.target.clone().unwrap()))
                .collect();
            done.sort();
            wanted.sort();
            assert_eq!(done, wanted);
            let now: Vec<String> = listing(dir)
                .iter()
                .map(|(n, c)| format!("{n}<{c}"))
                .collect();
            assert_eq!(now, ["1<3", "2<1", "3<2", "4<5", "6<4"]);

            let undone = undo_in(&home, None).unwrap();
            assert_eq!((undone.restored, undone.failed.len()), (5, 0));
            assert_eq!(listing(dir), before);
        }
    }

    #[test]
    fn a_listed_file_that_stays_is_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let (home, dir) = (dir.path().join("home"), dir.path());
        for name in ["1", "2", "3"] {
            fs::write(dir.join(name), name).unwrap();
        }
        let before = listing(dir);
        // 2 is uncertain and stays; 1 wants its name and 3 that of 1.
        let mut items = swap(dir, &[("3", "1"), ("1", "2"), ("2", "9")]);
        items[1].status = Status::Conflict;
        items[2].status = Status::Unsure;
        let report = apply_in(&home, &items, Action::Move, OnConflict::Overwrite, false);
        assert!(report.done.is_empty());
        assert_eq!(report.skipped.len(), 2);
        assert_eq!(listing(dir), before);

        // Copies leave every original where it is.
        let items = swap(dir, &[("1", "2"), ("2", "1")]);
        let report = apply_in(&home, &items, Action::Copy, OnConflict::Overwrite, false);
        assert_eq!(report.skipped.len(), 2);
        assert_eq!(listing(dir), before);
    }

    #[test]
    fn a_subtitle_stays_or_goes_with_its_video() {
        let item = |from: &Path, to: &Path, status: Status, follows: Option<&Path>| Item {
            source: from.to_path_buf(),
            target: Some(to.to_path_buf()),
            status,
            detail: String::new(),
            matched: String::new(),
            group: String::new(),
            follows: follows.map(Path::to_path_buf),
            episode: None,
        };
        let setup = || {
            let dir = tempfile::tempdir().unwrap();
            let video = dir.path().join("dune.mkv");
            let subtitle = dir.path().join("dune.de.srt");
            let taken = dir.path().join("Dune (2021).mkv");
            for file in [&video, &subtitle, &taken] {
                fs::write(file, b"x").unwrap();
            }
            // The subtitle comes first, as in a list sorted by name.
            let items = vec![
                item(
                    &subtitle,
                    &dir.path().join("Dune (2021).de.srt"),
                    Status::Conflict,
                    Some(&video),
                ),
                item(&video, &taken, Status::Conflict, None),
            ];
            (dir, items)
        };
        let names = |report: &ApplyReport| -> Vec<String> {
            let name = |c: &Change| c.to.file_name().unwrap().to_string_lossy().into_owned();
            report.done.iter().map(name).collect()
        };

        // The video keeps its name, so the subtitle keeps its own.
        let (_dir, items) = setup();
        let report = apply(&items, Action::Test, OnConflict::Skip, false);
        assert!(report.done.is_empty());
        let reasons: Vec<&str> = report.skipped.iter().map(|f| f.reason.as_str()).collect();
        assert_eq!(reasons, ["target_exists", "video_not_renamed"]);

        // The video gets a number, and the subtitle the same one.
        let (_dir, items) = setup();
        let report = apply(&items, Action::Test, OnConflict::Index, false);
        assert_eq!(
            names(&report),
            ["Dune (2021) (2).mkv", "Dune (2021) (2).de.srt"]
        );

        // The video replaces the file that was there; the subtitle keeps the planned name.
        let (_dir, items) = setup();
        let report = apply(&items, Action::Test, OnConflict::Overwrite, false);
        assert_eq!(names(&report), ["Dune (2021).mkv", "Dune (2021).de.srt"]);
    }

    #[test]
    fn an_uncertain_match_is_not_applied() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("Dune.mkv");
        let to = dir.path().join("Dune (2021).mkv");
        fs::write(&from, b"x").unwrap();
        let item = Item {
            source: from.clone(),
            target: Some(to.clone()),
            status: Status::Unsure,
            detail: "unsure".into(),
            matched: String::new(),
            group: "dune".into(),
            follows: None,
            episode: None,
        };
        let report = apply(&[item], Action::Test, OnConflict::Overwrite, false);
        assert!(report.done.is_empty() && report.failed.is_empty());
        assert!(from.exists() && !to.exists());
    }

    #[test]
    fn a_file_that_differs_only_in_case_is_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("NAME.txt");
        let to = dir.path().join("Name.txt");
        fs::write(&from, b"new").unwrap();
        fs::write(&to, b"old").unwrap();
        if fs::read_dir(dir.path()).unwrap().count() < 2 {
            // This drive ignores case: both names are one file.
            return;
        }
        let item = Item {
            source: from.clone(),
            target: Some(to.clone()),
            status: Status::Ok,
            detail: String::new(),
            matched: String::new(),
            group: String::new(),
            follows: None,
            episode: None,
        };
        let report = apply(&[item], Action::Test, OnConflict::Skip, false);
        assert_eq!(report.skipped.len(), 1);
        assert_eq!(fs::read(&to).unwrap(), b"old");
    }

    #[test]
    fn a_replaced_file_goes_to_the_recycle_bin() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("new.txt");
        let to = dir.path().join("Kept Name 7f3a.txt");
        fs::write(&from, b"new").unwrap();
        fs::write(&to, b"old").unwrap();
        let item = Item {
            source: from.clone(),
            target: Some(to.clone()),
            status: Status::Conflict,
            detail: String::new(),
            matched: String::new(),
            group: String::new(),
            follows: None,
            episode: None,
        };
        let mut report = ApplyReport {
            action: Action::Move,
            done: Vec::new(),
            skipped: Vec::new(),
            failed: Vec::new(),
            history_id: None,
        };
        let done = apply_one(
            &item.source,
            to.clone(),
            Action::Move,
            OnConflict::Overwrite,
            false,
            false,
            &mut report,
        );
        if !done {
            // No recycle bin here: then the old file must still be there.
            assert_eq!(report.failed[0].reason, "no_trash");
            assert_eq!(fs::read(&to).unwrap(), b"old");
            return;
        }
        assert_eq!(fs::read(&to).unwrap(), b"new");
        assert!(report.done[0].replaced);

        #[cfg(any(windows, target_os = "linux"))]
        {
            let binned: Vec<_> = trash::os_limited::list()
                .unwrap()
                .into_iter()
                .filter(|i| i.name == "Kept Name 7f3a.txt")
                .collect();
            assert!(!binned.is_empty());
            let _ = trash::os_limited::purge_all(binned);
        }
    }

    #[test]
    fn without_a_recycle_bin_a_file_is_replaced_only_when_allowed() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old.txt");
        fs::write(&old, b"old").unwrap();
        assert_eq!(discard_on(&old, false, false), Err("no_trash".to_string()));
        assert!(old.exists());
        assert_eq!(discard_on(&old, false, true), Ok(true));
        assert!(!old.exists());
    }

    #[test]
    fn undo_names_the_files_that_were_replaced_for_good() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let (from, to) = (dir.path().join("a.txt"), dir.path().join("b.txt"));
        fs::write(&to, b"new").unwrap();
        let change = Change {
            from: from.clone(),
            to: to.clone(),
            replaced: false,
            lost: true,
            tracks: None,
        };
        let id = record(&home, Action::Move, &[change]).unwrap();
        let report = undo_in(&home, Some(&id)).unwrap();
        assert_eq!(report.restored, 1);
        assert_eq!(report.lost, vec![to]);
        assert!(report.in_trash.is_empty());
        assert!(from.exists());
    }

    #[cfg(windows)]
    #[test]
    fn a_network_share_has_no_recycle_bin() {
        assert!(has_recycle_bin(&std::env::temp_dir()) || !std::env::temp_dir().exists());
        assert!(!has_recycle_bin(Path::new(r"\localhost\C$\Windows")));
    }

    #[test]
    fn portable_copy_keeps_its_data_next_to_the_program() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("file-renamer.exe");
        assert_eq!(portable_dir(&exe), None);
        fs::write(dir.path().join(PORTABLE_MARKER), "").unwrap();
        assert_eq!(portable_dir(&exe), Some(dir.path().join("data")));
    }
}
