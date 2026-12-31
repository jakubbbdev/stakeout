use std::collections::{HashMap, HashSet};

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tachyonfx::EffectManager;

use crate::diff::{Diff, Version};
use crate::repo::Worktree;
use crate::sessions::Action;
use crate::state::State;
use crate::ui;

/// Follow mode stays on a file at least this long before it jumps to the next one.
const DWELL: f64 = 3.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Region {
    #[default]
    Screen,
    Conflict,
    Diff,
}

pub struct App {
    pub title: String,
    pub state: State,
    pub diffs: HashMap<Version, Diff>,
    pub selected: Option<String>,
    pub version: usize,
    pub follow: bool,
    pub scroll: usize,
    pub scroll_target: usize,
    pub file_offset: usize,
    /// Seconds covered by the activity lanes.
    pub span: f64,
    pub(crate) effects: EffectManager<Region>,
    pub(crate) pending_effects: Vec<Region>,
    pub(crate) last_draw: f64,
    pub(crate) diff_height: usize,
    selected_at: f64,
    due: HashMap<Version, f64>,
    loading: HashSet<Version>,
}

impl App {
    pub fn new(title: String, window: f64, span: f64) -> Self {
        Self {
            title,
            state: State::new(window),
            diffs: HashMap::new(),
            selected: None,
            version: 0,
            follow: true,
            scroll: 0,
            scroll_target: 0,
            file_offset: 0,
            span,
            effects: EffectManager::default(),
            pending_effects: vec![Region::Screen],
            last_draw: 0.0,
            diff_height: 0,
            selected_at: f64::MIN,
            due: HashMap::new(),
            loading: HashSet::new(),
        }
    }

    pub fn touch(&mut self, agent: &str, worktree: &Worktree, action: Action, path: &str, at: f64) {
        let conflicts = self.state.conflicts().count();
        let version = self.state.touch(agent, worktree, action, path, at);
        if self.state.conflicts().count() > conflicts {
            self.pending_effects.push(Region::Conflict);
        }
        self.due.insert(version, self.state.now);
    }

    pub fn set_diff(&mut self, version: Version, mut diff: Diff) {
        self.loading.remove(&version);
        let settled = self
            .state
            .files
            .get(&version.path)
            .and_then(|file| file.last_write());
        if settled.is_some_and(|at| self.state.now - at < 10.0) {
            self.due
                .entry(version.clone())
                .or_insert(self.state.now + 1.5);
        }
        if let Some(previous) = self.diffs.get(&version) {
            let fresh = diff.mark_fresh(previous, self.state.now);
            if self.follow
                && self.current_version() == Some(&version)
                && let Some(line) = fresh
            {
                self.scroll_target = line.saturating_sub(self.diff_height / 3);
            }
        }
        self.diffs.insert(version, diff);
    }

    /// Versions whose diff should be loaded now.
    pub fn take_requests(&mut self) -> Vec<Version> {
        let now = self.state.now;
        if let Some(version) = self.current_version().cloned() {
            let due = self.due.entry(version).or_insert(now + 1.0);
            *due = due.min(now + 1.0);
        }
        let ready: Vec<Version> = self
            .due
            .iter()
            .filter(|(version, at)| **at <= now && !self.loading.contains(*version))
            .map(|(version, _)| version.clone())
            .collect();
        for version in &ready {
            self.due.remove(version);
            self.loading.insert(version.clone());
        }
        ready
    }

    pub fn tick(&mut self, now: f64) {
        self.state.now = now;
        if self.follow && now - self.selected_at >= DWELL {
            let latest = self
                .state
                .files
                .iter()
                .max_by(|a, b| {
                    let rank = |file: &crate::state::File| {
                        (file.last_write().unwrap_or(f64::MIN), file.last_seen)
                    };
                    rank(a.1).partial_cmp(&rank(b.1)).unwrap()
                })
                .map(|(path, file)| (path.clone(), file.last_agent));
            if let Some((path, agent)) = latest {
                let worktree = &self.state.agents[agent].worktree;
                let versions = &self.state.files[&path].versions;
                let version = versions
                    .iter()
                    .position(|version| version.worktree == *worktree)
                    .unwrap_or(0);
                self.select(path, version);
            }
        }
        let distance = self.scroll_target as f64 - self.scroll as f64;
        if distance != 0.0 {
            let step = (distance * 0.25).abs().ceil().copysign(distance);
            self.scroll = (self.scroll as f64 + step) as usize;
        }
    }

    pub fn current_version(&self) -> Option<&Version> {
        let versions = &self.state.files.get(self.selected.as_ref()?)?.versions;
        versions.get(self.version).or(versions.first())
    }

    pub fn draw(&mut self, frame: &mut Frame) {
        ui::draw(self, frame);
    }

    /// Handles a key press and returns false when the app should quit.
    pub fn on_key(&mut self, key: KeyEvent) -> bool {
        let page = (self.diff_height / 2).max(1) as isize;
        match key.code {
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => return false,
            KeyCode::Char('q') | KeyCode::Esc => return false,
            KeyCode::Down | KeyCode::Char('j') => self.move_selection(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_selection(-1),
            KeyCode::Right | KeyCode::Char('l') | KeyCode::Tab => self.switch_version(),
            KeyCode::PageDown | KeyCode::Char('d' | ' ') => self.scroll_by(page),
            KeyCode::PageUp | KeyCode::Char('u') => self.scroll_by(-page),
            KeyCode::Char('J') => self.scroll_by(1),
            KeyCode::Char('K') => self.scroll_by(-1),
            KeyCode::Char('f') => {
                self.follow = !self.follow;
                self.selected_at = f64::MIN;
            }
            KeyCode::Char('c') => {
                self.state.clear_files();
                self.diffs.clear();
                self.due.clear();
                self.selected = None;
            }
            _ => {}
        }
        true
    }

    fn move_selection(&mut self, step: isize) {
        self.follow = false;
        let paths = ui::file_order(&self.state);
        let current = self
            .selected
            .as_ref()
            .and_then(|selected| paths.iter().position(|path| path == selected));
        let next = current.map_or(0, |index| index.saturating_add_signed(step));
        if let Some(path) = paths.get(next.min(paths.len().saturating_sub(1))) {
            self.select(path.clone(), 0);
        }
    }

    fn switch_version(&mut self) {
        let count = self
            .selected
            .as_ref()
            .and_then(|path| self.state.files.get(path))
            .map_or(0, |file| file.versions.len());
        if let Some(path) = self.selected.clone().filter(|_| count > 1) {
            self.follow = false;
            self.select(path, (self.version + 1) % count);
        }
    }

    fn scroll_by(&mut self, step: isize) {
        self.follow = false;
        let length = self
            .current_version()
            .and_then(|version| self.diffs.get(version))
            .map_or(0, |diff| diff.lines.len());
        let limit = length.saturating_sub(self.diff_height);
        self.scroll_target = self.scroll_target.saturating_add_signed(step).min(limit);
    }

    fn select(&mut self, path: String, version: usize) {
        if self.selected.as_ref() == Some(&path) && self.version == version {
            return;
        }
        self.selected = Some(path);
        self.version = version;
        self.selected_at = self.state.now;
        self.scroll = 0;
        self.scroll_target = 0;
        self.pending_effects.push(Region::Diff);
        if let Some(version) = self.current_version().cloned() {
            self.due.insert(version, self.state.now);
        }
    }
}
