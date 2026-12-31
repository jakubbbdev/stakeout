use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use anyhow::{Context, Result};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Worktree {
    pub path: PathBuf,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct Repo {
    pub root: PathBuf,
    pub worktrees: Vec<Worktree>,
}

impl Repo {
    pub fn open(path: &Path) -> Result<Self> {
        let path =
            dunce::canonicalize(path).with_context(|| format!("cannot open {}", path.display()))?;
        let root = git(&path, &["rev-parse", "--show-toplevel"])
            .map(|out| PathBuf::from(out.trim()))
            .unwrap_or(path);
        let mut repo = Self {
            root,
            worktrees: Vec::new(),
        };
        repo.refresh_worktrees();
        Ok(repo)
    }

    pub fn name(&self) -> String {
        file_name(&self.root)
    }

    pub fn refresh_worktrees(&mut self) {
        let listing = git(&self.root, &["worktree", "list", "--porcelain"]).unwrap_or_default();
        self.worktrees = parse_worktrees(&listing);
        if self.worktrees.is_empty() {
            self.worktrees.push(Worktree {
                path: self.root.clone(),
                name: self.name(),
            });
        }
    }

    /// Maps an absolute path in any worktree to its repo-relative path.
    pub fn resolve(&self, path: &Path) -> Option<(String, &Worktree)> {
        let path = normalize(path);
        let worktree = self
            .worktrees
            .iter()
            .filter(|tree| path.starts_with(&tree.path))
            .max_by_key(|tree| tree.path.components().count())?;
        let relative = path.strip_prefix(&worktree.path).ok()?.to_str()?;
        (!relative.is_empty()).then(|| (forward_slashes(relative), worktree))
    }

    /// Worktrees a shell command runs in or mentions by path.
    pub fn visited(&self, command: &str, cwd: &Path) -> Vec<Worktree> {
        let command = comparable(command);
        let current = self.resolve(&cwd.join("x")).map(|(_, tree)| tree);
        let mentioned = |tree: &&Worktree| {
            let path = comparable(&tree.path.to_string_lossy());
            command.match_indices(&path).any(|(start, _)| {
                let next = command[start + path.len()..].chars().next();
                next.is_none_or(|next| !next.is_alphanumeric() && !matches!(next, '-' | '_' | '.'))
            })
        };
        self.worktrees
            .iter()
            .filter(|tree| current == Some(*tree) || mentioned(tree))
            .cloned()
            .collect()
    }

    pub fn is_ignored(&self, path: &str) -> bool {
        git(&self.root, &["check-ignore", "-q", "--", path]).is_some()
    }
}

/// Uncommitted files of a worktree with their modification time.
pub fn changed_files(worktree: &Path) -> Vec<(String, SystemTime)> {
    let args = [
        "--no-optional-locks",
        "status",
        "--porcelain",
        "--no-renames",
        "-uall",
        "-z",
    ];
    git(worktree, &args)
        .unwrap_or_default()
        .split('\0')
        .filter_map(|entry| {
            let path = entry.get(3..)?;
            let modified = worktree.join(path).metadata().ok()?.modified().ok()?;
            Some((path.to_owned(), modified))
        })
        .collect()
}

fn parse_worktrees(listing: &str) -> Vec<Worktree> {
    listing
        .split("\n\n")
        .filter_map(|block| {
            let field = |key: &str| block.lines().find_map(|line| line.strip_prefix(key));
            let path = PathBuf::from(field("worktree ")?);
            let name = field("branch refs/heads/")
                .map(str::to_owned)
                .unwrap_or_else(|| file_name(&path));
            Some(Worktree { path, name })
        })
        .collect()
}

/// Converts a path from a shell command. Git Bash on Windows writes `C:\\code` as `/c/code`.
pub fn shell_path(path: &str) -> PathBuf {
    if cfg!(windows)
        && let Some(rest) = path.strip_prefix('/')
        && let Some(drive) = rest.chars().next().filter(char::is_ascii_alphabetic)
        && matches!(rest[1..].chars().next(), None | Some('/'))
    {
        return PathBuf::from(format!("{drive}:/{}", rest[1..].trim_start_matches('/')));
    }
    PathBuf::from(path)
}

fn forward_slashes(path: &str) -> String {
    if cfg!(windows) {
        path.replace('\\', "/")
    } else {
        path.to_owned()
    }
}

/// Brings paths inside a text into one spelling, since Windows has several for the same file.
fn comparable(text: &str) -> String {
    if !cfg!(windows) {
        return text.to_owned();
    }
    let text = text.replace('\\', "/").to_lowercase();
    let mut result = String::with_capacity(text.len());
    let mut previous = ' ';
    let mut rest = text.as_str();
    while let Some(next) = rest.chars().next() {
        let mut ahead = rest.chars().skip(1);
        let (drive, slash) = (ahead.next(), ahead.next());
        if next == '/'
            && !previous.is_alphanumeric()
            && previous != '.'
            && slash == Some('/')
            && let Some(drive) = drive.filter(char::is_ascii_alphabetic)
        {
            result.push(drive);
            result.push(':');
            rest = &rest[2..];
            previous = ':';
            continue;
        }
        result.push(next);
        previous = next;
        rest = &rest[next.len_utf8()..];
    }
    result
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

pub fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn normalize(path: &Path) -> PathBuf {
    let mut clean = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                clean.pop();
            }
            other => clean.push(other),
        }
    }
    clean
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn understands_windows_paths() {
        let tree = Worktree {
            path: "C:/Code/app".into(),
            name: "main".into(),
        };
        let repo = Repo {
            root: tree.path.clone(),
            worktrees: vec![tree],
        };
        let (path, _) = repo.resolve(Path::new(r"c:\Code\app\src\a.rs")).unwrap();
        assert_eq!(path, "src/a.rs");
        assert_eq!(shell_path("/c/Code/app"), Path::new("C:/Code/app"));
        assert_eq!(shell_path("/code"), Path::new("/code"));
        for command in [
            r"cat C:\Code\app\a.rs",
            "cat /c/Code/app/a.rs",
            "cat 'c:/code/app'",
        ] {
            assert_eq!(
                repo.visited(command, Path::new("C:/")).len(),
                1,
                "{command}"
            );
        }
        assert!(
            repo.visited("cat /c/Code/app-two/a.rs", Path::new("C:/"))
                .is_empty()
        );
    }

    #[test]
    fn resolves_to_the_innermost_worktree() {
        let repo = Repo {
            root: "/code/app".into(),
            worktrees: parse_worktrees(
                "worktree /code/app\nHEAD 1\nbranch refs/heads/main\n\n\
                 worktree /code/app/.trees/login\nHEAD 2\nbranch refs/heads/feat/login\n",
            ),
        };
        let resolve = |path: &str| {
            repo.resolve(Path::new(path))
                .map(|(p, w)| (p, w.name.clone()))
        };
        assert_eq!(
            resolve("/code/app/src/a.rs"),
            Some(("src/a.rs".into(), "main".into()))
        );
        assert_eq!(
            resolve("/code/app/.trees/login/src/../src/a.rs"),
            Some(("src/a.rs".into(), "feat/login".into()))
        );
        assert_eq!(resolve("/code/application/a.rs"), None);
    }
}
