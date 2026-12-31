use std::collections::{BTreeMap, HashMap, VecDeque};

use crate::diff::Version;
use crate::repo::Worktree;
use crate::sessions::Action;
use crate::theme::{AGENTS, Rgb};

pub const BUSY: f64 = 5.0;
const HISTORY: usize = 4000;

pub struct Agent {
    id: String,
    pub worktree: Worktree,
    pub color: Rgb,
    pub action: Action,
    pub path: String,
    pub last_seen: f64,
    pub edits: usize,
    pub history: VecDeque<(f64, Action)>,
}

#[derive(Default)]
pub struct File {
    /// Last read and write per agent.
    reads: HashMap<usize, f64>,
    writes: HashMap<usize, f64>,
    /// Worktrees in which the file was changed, or read if nobody changed it.
    pub versions: Vec<Version>,
    pub last_agent: usize,
    pub last_seen: f64,
}

pub struct State {
    pub agents: Vec<Agent>,
    pub files: BTreeMap<String, File>,
    pub now: f64,
    pub window: f64,
}

impl State {
    pub fn new(window: f64) -> Self {
        Self {
            agents: Vec::new(),
            files: BTreeMap::new(),
            now: 0.0,
            window,
        }
    }

    pub fn touch(
        &mut self,
        id: &str,
        worktree: &Worktree,
        action: Action,
        path: &str,
        at: f64,
    ) -> Version {
        let index = self
            .agents
            .iter()
            .position(|agent| agent.id == id)
            .unwrap_or_else(|| {
                self.agents.push(Agent {
                    id: id.to_owned(),
                    worktree: worktree.clone(),
                    color: AGENTS[self.agents.len() % AGENTS.len()],
                    action,
                    path: String::new(),
                    last_seen: at,
                    edits: 0,
                    history: VecDeque::new(),
                });
                self.agents.len() - 1
            });
        let agent = &mut self.agents[index];
        agent.worktree = worktree.clone();
        agent.action = action;
        agent.path = path.to_owned();
        agent.last_seen = agent.last_seen.max(at);
        agent.edits += usize::from(action == Action::Write);
        agent.history.push_back((at, action));
        if agent.history.len() > HISTORY {
            agent.history.pop_front();
        }

        let version = Version {
            worktree: worktree.clone(),
            path: path.to_owned(),
        };
        let file = self.files.entry(path.to_owned()).or_default();
        if action == Action::Write && file.writes.is_empty() {
            file.versions.clear();
        }
        if (action == Action::Write || file.writes.is_empty()) && !file.versions.contains(&version)
        {
            file.versions.push(version.clone());
        }
        match action {
            Action::Read => file.reads.insert(index, at),
            Action::Write => file.writes.insert(index, at),
        };
        file.last_agent = index;
        file.last_seen = at;
        version
    }

    /// Name of an agent, numbered if several agents share a worktree.
    pub fn agent_name(&self, index: usize) -> String {
        let name = &self.agents[index].worktree.name;
        let same = |agent: &&Agent| agent.worktree.name == *name;
        let position = self.agents[..index].iter().filter(same).count();
        if position == 0 {
            name.clone()
        } else {
            format!("{name} #{}", position + 1)
        }
    }

    pub fn clear_files(&mut self) {
        self.files.clear();
    }

    pub fn conflicts(&self) -> impl Iterator<Item = &String> {
        self.files
            .iter()
            .filter(|(_, file)| file.is_conflict(self))
            .map(|(path, _)| path)
    }
}

impl File {
    pub fn is_changed(&self) -> bool {
        !self.writes.is_empty()
    }

    /// True if several agents changed the file within the conflict window.
    pub fn is_conflict(&self, state: &State) -> bool {
        self.writes
            .values()
            .filter(|&&at| state.now - at < state.window)
            .count()
            > 1
    }

    pub fn last_write(&self) -> Option<f64> {
        self.writes.values().copied().reduce(f64::max)
    }

    /// Agents that changed the file, or read it if nobody changed it.
    pub fn agents(&self) -> Vec<usize> {
        let source = if self.is_changed() {
            &self.writes
        } else {
            &self.reads
        };
        let mut agents: Vec<usize> = source.keys().copied().collect();
        agents.sort_unstable();
        agents
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(name: &str) -> Worktree {
        Worktree {
            path: format!("/{name}").into(),
            name: name.into(),
        }
    }

    #[test]
    fn only_recent_writes_by_different_agents_conflict() {
        let mut state = State::new(60.0);
        state.touch("one", &tree("a"), Action::Write, "x.rs", 0.0);
        state.touch("two", &tree("b"), Action::Read, "x.rs", 1.0);
        assert_eq!(state.conflicts().count(), 0);
        state.touch("two", &tree("b"), Action::Write, "x.rs", 2.0);
        assert_eq!(state.conflicts().count(), 1);
        assert_eq!(state.files["x.rs"].versions.len(), 2);
        state.now = 61.0;
        assert_eq!(state.conflicts().count(), 0);
    }

    #[test]
    fn numbers_agents_that_share_a_worktree() {
        let mut state = State::new(60.0);
        for id in ["one", "two"] {
            state.touch(id, &tree("main"), Action::Read, "x.rs", 0.0);
        }
        assert_eq!(
            [state.agent_name(0), state.agent_name(1)],
            ["main", "main #2"]
        );
    }
}
