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
        let path = path
            .canonicalize()
            .with_context(|| format!("cannot open {}", path.display()))?;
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
        (!relative.is_empty()).then(|| (relative.to_owned(), worktree))
    }

    /// Worktrees a shell command runs in or mentions by path.
    pub fn visited(&self, command: &str, cwd: &Path) -> Vec<Worktree> {
        let current = self.resolve(&cwd.join("x")).map(|(_, tree)| tree);
        let mentioned = |tree: &&Worktree| {
            let path = tree.path.to_string_lossy();
            command.match_indices(path.as_ref()).any(|(start, _)| {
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
