use std::collections::{HashMap, HashSet};
use std::env;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::repo::{Repo, Worktree, changed_files, shell_path};

/// Session logs can grow to hundreds of megabytes, so only the tail is read on startup.
const BACKLOG: u64 = 2 * 1024 * 1024;
const POLL: Duration = Duration::from_millis(200);
const DISCOVER: Duration = Duration::from_secs(3);
const SCAN: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Read,
    Write,
}

#[derive(Clone, Debug)]
pub struct Event {
    pub agent: String,
    pub worktree: Worktree,
    pub action: Action,
    pub path: String,
    pub at: DateTime<Utc>,
}

struct Tail {
    path: PathBuf,
    offset: u64,
    partial: Vec<u8>,
    skip_first: bool,
}

pub fn default_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .into_iter()
        .collect();
    if let Some(home) = env::home_dir() {
        let entries = fs::read_dir(home).into_iter().flatten().flatten();
        dirs.extend(
            entries
                .filter(|entry| entry.file_name().to_string_lossy().starts_with(".claude"))
                .map(|entry| entry.path()),
        );
    }
    let mut dirs: Vec<PathBuf> = dirs
        .into_iter()
        .filter_map(|dir| dunce::canonicalize(dir.join("projects")).ok())
        .collect();
    dirs.sort();
    dirs.dedup();
    dirs
}

pub fn watch(repo: Repo, dirs: Vec<PathBuf>, window: Duration, tx: Sender<Event>) {
    thread::spawn(move || {
        let started = Utc::now() - chrono::Duration::from_std(window).unwrap_or_default();
        let mut tracker = Tracker::new(repo);
        let mut tails: HashMap<PathBuf, Tail> = HashMap::new();
        let mut ignored: HashMap<String, bool> = HashMap::new();
        let mut last_discovery: Option<Instant> = None;
        let mut last_scan: Option<Instant> = None;

        loop {
            if last_discovery.is_none_or(|at| at.elapsed() >= DISCOVER) {
                tracker.repo.refresh_worktrees();
                for dir in &dirs {
                    discover(dir, window, 0, &mut tails);
                }
                last_discovery = Some(Instant::now());
            }

            let mut events = Vec::new();
            for tail in tails.values_mut() {
                let agent = tail
                    .path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                for line in tail.read_lines().unwrap_or_default() {
                    events.extend(tracker.read_line(&line, &agent));
                }
            }
            if last_scan.is_none_or(|at| at.elapsed() >= SCAN) {
                events.extend(tracker.scan_worktrees(Utc::now()));
                last_scan = Some(Instant::now());
            }

            events.sort_by_key(|event| event.at);
            for event in events.into_iter().filter(|event| event.at >= started) {
                let hidden = *ignored
                    .entry(event.path.clone())
                    .or_insert_with(|| tracker.repo.is_ignored(&event.path));
                if !hidden && tx.send(event).is_err() {
                    return;
                }
            }
            thread::sleep(POLL);
        }
    });
}

/// A tool call that has started but not reported a result yet.
struct Call {
    touched: Vec<(PathBuf, Action)>,
    is_shell: bool,
}

struct Shell {
    call: String,
    agent: String,
    worktrees: Vec<Worktree>,
    start: DateTime<Utc>,
    end: Option<DateTime<Utc>>,
}

/// Turns session logs into file events. Calls only count once they succeeded, and files changed
/// by shell commands are found by comparing modification times with the time a command ran.
struct Tracker {
    repo: Repo,
    calls: HashMap<String, Call>,
    shells: Vec<Shell>,
    scanned: HashSet<Worktree>,
    writes: HashMap<(Worktree, String), DateTime<Utc>>,
}

impl Tracker {
    fn new(repo: Repo) -> Self {
        Self {
            repo,
            calls: HashMap::new(),
            shells: Vec::new(),
            scanned: HashSet::new(),
            writes: HashMap::new(),
        }
    }

    fn read_line(&mut self, line: &str, agent: &str) -> Vec<Event> {
        if !line.contains("\"tool_use") {
            return Vec::new();
        }
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            return Vec::new();
        };
        let Some(at) = entry["timestamp"]
            .as_str()
            .and_then(|text| text.parse::<DateTime<Utc>>().ok())
        else {
            return Vec::new();
        };
        let cwd = Path::new(entry["cwd"].as_str().unwrap_or("/"));
        let mut events = Vec::new();
        for block in entry["message"]["content"].as_array().into_iter().flatten() {
            match block["type"].as_str() {
                Some("tool_use") => self.start_call(block, cwd, agent, at),
                Some("tool_result") => events.extend(self.finish_call(block, agent, at)),
                _ => {}
            }
        }
        events
    }

    fn start_call(&mut self, block: &Value, cwd: &Path, agent: &str, at: DateTime<Utc>) {
        let Some(id) = block["id"].as_str() else {
            return;
        };
        let is_shell = block["name"] == "Bash" || block["name"] == "PowerShell";
        if is_shell {
            let command = block["input"]["command"].as_str().unwrap_or_default();
            let mut worktrees = self.repo.visited(command, cwd);
            for dir in entered_dirs(command, cwd) {
                worktrees.extend(self.repo.visited("", &dir));
            }
            if !worktrees.is_empty() {
                self.shells.push(Shell {
                    call: id.into(),
                    agent: agent.into(),
                    worktrees,
                    start: at,
                    end: None,
                });
            }
        }
        let touched = touched_paths(block, cwd);
        if is_shell || !touched.is_empty() {
            self.calls.insert(id.to_owned(), Call { touched, is_shell });
        }
    }

    fn finish_call(&mut self, block: &Value, agent: &str, at: DateTime<Utc>) -> Vec<Event> {
        let id = block["tool_use_id"].as_str().unwrap_or_default();
        let Some(call) = self.calls.remove(id) else {
            return Vec::new();
        };
        if call.is_shell
            && let Some(shell) = self.shells.iter_mut().rev().find(|shell| shell.call == id)
        {
            shell.end = Some(at);
        }
        if block["is_error"] == true {
            return Vec::new();
        }
        let mut events = Vec::new();
        for (path, action) in call.touched {
            let Some((path, worktree)) = self.repo.resolve(&path) else {
                continue;
            };
            let worktree = worktree.clone();
            if action == Action::Write {
                self.writes.insert((worktree.clone(), path.clone()), at);
            }
            events.push(Event {
                agent: agent.to_owned(),
                worktree,
                action,
                path,
                at,
            });
        }
        events
    }

    fn scan_worktrees(&mut self, now: DateTime<Utc>) -> Vec<Event> {
        let slack = chrono::Duration::seconds(2);
        let limit = chrono::Duration::minutes(10);
        self.shells
            .retain(|shell| now - shell.start < chrono::Duration::days(1));
        let active: HashSet<Worktree> = self
            .shells
            .iter()
            .filter(|shell| now < shell.end.unwrap_or(shell.start + limit) + slack * 3)
            .flat_map(|shell| shell.worktrees.iter().cloned())
            .collect();
        let backlog = self
            .shells
            .iter()
            .flat_map(|shell| shell.worktrees.iter().cloned());
        let pending: HashSet<Worktree> = backlog
            .filter(|tree| active.contains(tree) || !self.scanned.contains(tree))
            .collect();

        let mut events = Vec::new();
        for worktree in pending {
            for (path, modified) in changed_files(&worktree.path) {
                let at = DateTime::<Utc>::from(modified);
                let key = (worktree.clone(), path.clone());
                // Edits made with a regular tool are already known.
                if self
                    .writes
                    .get(&key)
                    .is_some_and(|known| (*known - at).abs() < slack)
                {
                    continue;
                }
                let owner = self.shells.iter().rev().find(|shell| {
                    let end = shell.end.unwrap_or(shell.start + limit);
                    shell.worktrees.contains(&worktree) && shell.start <= at && at <= end
                });
                if let Some(shell) = owner {
                    let agent = shell.agent.clone();
                    self.writes.insert(key, at);
                    events.push(Event {
                        agent,
                        worktree: worktree.clone(),
                        action: Action::Write,
                        path,
                        at,
                    });
                }
            }
            self.scanned.insert(worktree);
        }
        events
    }
}

fn discover(dir: &Path, window: Duration, depth: usize, tails: &mut HashMap<PathBuf, Tail>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        // Windows keeps outdated metadata in directory entries of open files.
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            if depth < 5 {
                discover(&path, window, depth + 1, tails);
            }
            continue;
        }
        let recent = meta
            .modified()
            .is_ok_and(|at| SystemTime::now().duration_since(at).unwrap_or_default() < window);
        if recent
            && path.extension().is_some_and(|ext| ext == "jsonl")
            && !tails.contains_key(&path)
        {
            tails.insert(path.clone(), Tail::new(path, meta.len()));
        }
    }
}

impl Tail {
    fn new(path: PathBuf, length: u64) -> Self {
        let offset = length.saturating_sub(BACKLOG);
        Self {
            path,
            offset,
            partial: Vec::new(),
            skip_first: offset > 0,
        }
    }

    fn read_lines(&mut self) -> std::io::Result<Vec<String>> {
        let length = fs::metadata(&self.path)?.len();
        if length < self.offset {
            self.offset = 0;
            self.partial.clear();
        }
        if length == self.offset {
            return Ok(Vec::new());
        }
        let mut file = File::open(&self.path)?;
        file.seek(SeekFrom::Start(self.offset))?;
        self.offset += file
            .take(length - self.offset)
            .read_to_end(&mut self.partial)? as u64;

        let Some(end) = self.partial.iter().rposition(|&byte| byte == b'\n') else {
            return Ok(Vec::new());
        };
        let rest = self.partial.split_off(end + 1);
        let complete = std::mem::replace(&mut self.partial, rest);
        let skip = usize::from(std::mem::take(&mut self.skip_first));
        Ok(String::from_utf8_lossy(&complete)
            .lines()
            .skip(skip)
            .map(str::to_owned)
            .collect())
    }
}

fn touched_paths(block: &Value, cwd: &Path) -> Vec<(PathBuf, Action)> {
    let input = &block["input"];
    let path = |key: &str| input[key].as_str().map(|path| cwd.join(path));
    let single =
        |path: Option<PathBuf>, action| path.map(|path| (path, action)).into_iter().collect();
    match block["name"].as_str().unwrap_or_default() {
        "Read" => single(path("file_path"), Action::Read),
        "Grep" => single(path("path").filter(|path| path.is_file()), Action::Read),
        "Edit" | "MultiEdit" | "Write" => single(path("file_path"), Action::Write),
        "NotebookEdit" => single(path("notebook_path"), Action::Write),
        "Bash" => shell_paths(input["command"].as_str().unwrap_or_default(), cwd),
        _ => Vec::new(),
    }
}

/// Directories a shell command changes into, one after another.
fn entered_dirs(command: &str, cwd: &Path) -> Vec<PathBuf> {
    let mut cwd = cwd.to_path_buf();
    command
        .split([';', '|', '&', '\n'])
        .filter_map(|segment| segment.trim().strip_prefix("cd "))
        .map(|target| {
            cwd = cwd.join(shell_path(target.trim().trim_matches(['"', '\''])));
            cwd.clone()
        })
        .collect()
}

/// Best-effort guess at the files a shell command touches. Heredoc bodies are ignored.
fn shell_paths(command: &str, cwd: &Path) -> Vec<(PathBuf, Action)> {
    let head = match command.find("<<") {
        Some(start) => {
            let end = command[start..]
                .find('\n')
                .map_or(command.len(), |line| start + line);
            &command[..end]
        }
        None => command,
    };
    let mut cwd = cwd.to_path_buf();
    let mut found = Vec::new();

    for segment in head.split([';', '|', '&', '\n']) {
        let spaced = segment.replace('>', " > ");
        let words: Vec<&str> = spaced
            .split_whitespace()
            .map(|word| word.trim_matches(['"', '\'', '(', ')', '`']))
            .collect();
        let program = words.first().copied().unwrap_or_default();
        if program == "cd" {
            if let Some(target) = words.get(1) {
                cwd = cwd.join(shell_path(target));
            }
            continue;
        }
        let in_place = matches!(program, "rm" | "mv" | "touch" | "tee")
            || (program == "sed" && words.iter().any(|word| word.starts_with("-i")));
        for (position, word) in words.iter().enumerate().skip(1) {
            let redirected = words[position - 1] == ">";
            let path = cwd.join(shell_path(word));
            if word.is_empty() || word.starts_with('-') || word.contains(['>', '$', '*', '{']) {
                continue;
            }
            let creatable = path.parent().is_some_and(Path::is_dir) && !path.is_dir();
            if (redirected && creatable)
                || (in_place && (path.is_file() || (program != "sed" && creatable)))
            {
                found.push((path, Action::Write));
            } else if path.is_file() {
                found.push((path, Action::Read));
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    fn repo(root: &Path) -> Repo {
        Repo {
            root: root.to_path_buf(),
            worktrees: vec![Worktree {
                path: root.to_path_buf(),
                name: "main".into(),
            }],
        }
    }

    fn call(id: &str, name: &str, input: Value, at: DateTime<Utc>, cwd: &Path) -> String {
        let block = json!({ "type": "tool_use", "id": id, "name": name, "input": input });
        json!({ "timestamp": at.to_rfc3339(), "cwd": cwd, "message": { "content": [block] } })
            .to_string()
    }

    fn result(id: &str, is_error: bool, at: DateTime<Utc>) -> String {
        let block = json!({ "type": "tool_result", "tool_use_id": id, "is_error": is_error });
        json!({ "timestamp": at.to_rfc3339(), "message": { "content": [block] } }).to_string()
    }

    #[test]
    fn counts_edits_only_after_they_succeeded() {
        let root = Path::new("/code/app");
        let mut tracker = Tracker::new(repo(root));
        let now = Utc::now();
        for (id, path) in [
            ("1", "/code/app/src/a.rs"),
            ("2", "/code/app/src/b.rs"),
            ("3", "/etc/hosts"),
        ] {
            assert!(
                tracker
                    .read_line(
                        &call(id, "Edit", json!({ "file_path": path }), now, root),
                        "x"
                    )
                    .is_empty()
            );
        }
        let done = tracker.read_line(&result("1", false, now), "x");
        assert_eq!(
            (done[0].path.as_str(), done[0].action),
            ("src/a.rs", Action::Write)
        );
        assert!(tracker.read_line(&result("2", true, now), "x").is_empty());
        assert!(tracker.read_line(&result("3", false, now), "x").is_empty());
    }

    #[test]
    fn finds_files_changed_by_shell_commands() {
        let root = env::temp_dir().join(format!("stakeout-shell-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        crate::repo::git(&root, &["init", "-q"]).unwrap();
        let mut tracker = Tracker::new(repo(&root));
        let second = chrono::Duration::seconds(1);

        fs::write(root.join("script.txt"), "changed").unwrap();
        let now = Utc::now();
        tracker.read_line(
            &call(
                "1",
                "Bash",
                json!({ "command": "./generate" }),
                now - second * 5,
                &root,
            ),
            "x",
        );
        tracker.read_line(&result("1", true, now + second), "x");
        let found = tracker.scan_worktrees(now);
        assert_eq!(
            found
                .iter()
                .map(|event| event.path.as_str())
                .collect::<Vec<_>>(),
            ["script.txt"]
        );
        assert!(tracker.scan_worktrees(now).is_empty());

        let mut late = Tracker::new(repo(&root));
        late.read_line(
            &call(
                "2",
                "Bash",
                json!({ "command": "ls" }),
                now + second * 5,
                &root,
            ),
            "x",
        );
        assert!(late.scan_worktrees(now + second * 6).is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn follows_relative_directory_changes() {
        let dirs = entered_dirs("cd dev; ls && cd 'app'\nmake", Path::new("/code"));
        assert_eq!(dirs, [Path::new("/code/dev"), Path::new("/code/dev/app")]);
    }

    #[test]
    fn reads_shell_commands() {
        let cwd = Path::new(env!("CARGO_MANIFEST_DIR"));
        let found = shell_paths("cd src && cat lib.rs | head > ../out.txt", cwd);
        assert_eq!(found[0], (cwd.join("src/lib.rs"), Action::Read));
        assert_eq!(found[1], (cwd.join("src/../out.txt"), Action::Write));
        assert_eq!(
            shell_paths("sed -i s/a/b/ Cargo.toml", cwd),
            [(cwd.join("Cargo.toml"), Action::Write)]
        );
        assert!(shell_paths("echo hi > $OUT/log.txt", cwd).is_empty());
        assert!(shell_paths("python - <<'E'\nopen('x') > Cargo.toml\nE", cwd).is_empty());
    }

    #[test]
    fn keeps_partial_lines_until_they_are_complete() {
        let path = env::temp_dir().join(format!("stakeout-tail-{}.jsonl", std::process::id()));
        let mut file = File::create(&path).unwrap();
        file.write_all(b"one\ntw").unwrap();
        let mut tail = Tail::new(path.clone(), 6);
        assert_eq!(tail.read_lines().unwrap(), ["one"]);
        file.write_all(b"o\n").unwrap();
        assert_eq!(tail.read_lines().unwrap(), ["two"]);
        fs::remove_file(path).unwrap();
    }
}
