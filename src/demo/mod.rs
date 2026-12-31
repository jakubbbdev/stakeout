use crate::app::App;
use crate::diff::{Diff, Highlighter, Version};
use crate::repo::Worktree;
use crate::sessions::Action;

const LOOP: f64 = 48.0;
const SCRIPT: &str = include_str!("script.txt");
const CHANGES: &str = include_str!("changes.diff");

struct Step {
    at: f64,
    worktree: Worktree,
    action: Action,
    path: String,
    /// Share of the final diff that is visible after this step.
    progress: f32,
}

/// Replays a scripted session with several agents in an invented project.
pub struct Demo {
    steps: Vec<Step>,
    next: usize,
    round: usize,
    highlighter: Highlighter,
}

impl Default for Demo {
    fn default() -> Self {
        let mut steps: Vec<Step> = SCRIPT.lines().filter_map(parse_step).collect();
        steps.sort_by(|a, b| a.at.total_cmp(&b.at));
        Self {
            steps,
            next: 0,
            round: 0,
            highlighter: Highlighter::default(),
        }
    }
}

impl Demo {
    pub fn app() -> App {
        App::new("tidepool".into(), 900.0, 60.0)
    }

    pub fn step(&mut self, app: &mut App, now: f64) {
        if now >= (self.round + 1) as f64 * LOOP {
            self.round += 1;
            self.next = 0;
            app.state.clear_files();
            app.diffs.clear();
        }
        app.tick(now);
        let start = self.round as f64 * LOOP;
        while let Some(step) = self
            .steps
            .get(self.next)
            .filter(|step| start + step.at <= now)
        {
            app.touch(
                &step.worktree.name,
                &step.worktree,
                step.action,
                &step.path,
                now,
            );
            let version = Version {
                worktree: step.worktree.clone(),
                path: step.path.clone(),
            };
            self.next += 1;
            if step.action == Action::Read && app.diffs.contains_key(&version) {
                continue;
            }
            let text = change(&step.worktree.name, &step.path);
            let diff = Diff::parse(&reveal(&text, step.progress), &step.path, &self.highlighter);
            app.set_diff(version, diff);
        }
    }
}

fn parse_step(line: &str) -> Option<Step> {
    let mut words = line.split_whitespace();
    let at = words.next()?.parse().ok()?;
    let name = words.next()?;
    let action = if words.next()? == "write" {
        Action::Write
    } else {
        Action::Read
    };
    let path = words.next()?.to_owned();
    let progress = words
        .next()
        .and_then(|word| word.parse().ok())
        .unwrap_or(0.0);
    let worktree = Worktree {
        path: name.into(),
        name: name.into(),
    };
    Some(Step {
        at,
        worktree,
        action,
        path,
        progress,
    })
}

/// Finds the change of a file, preferring one that belongs to the given worktree.
fn change(worktree: &str, path: &str) -> String {
    let blocks = || {
        CHANGES
            .split("=== ")
            .filter_map(|block| block.split_once('\n'))
    };
    let find = |header: String| {
        blocks()
            .find(|(name, _)| *name == header)
            .map(|(_, text)| text.to_owned())
    };
    find(format!("{path} {worktree}"))
        .or_else(|| find(path.to_owned()))
        .unwrap_or_default()
}

/// Hides changes that have not been made yet at the given progress.
fn reveal(text: &str, progress: f32) -> String {
    let is_change = |line: &&str| line.starts_with(['+', '-']);
    let visible = (text.lines().filter(is_change).count() as f32 * progress).round() as usize;
    let mut seen = 0;
    text.lines()
        .filter_map(|line| {
            if !is_change(&line) {
                return Some(format!("{line}\n"));
            }
            seen += 1;
            match (seen <= visible, line.strip_prefix('-')) {
                (true, _) => Some(format!("{line}\n")),
                (false, Some(code)) => Some(format!(" {code}\n")),
                (false, None) => None,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_step_has_content() {
        for step in Demo::default().steps {
            assert!(
                !change(&step.worktree.name, &step.path).is_empty(),
                "{} is missing",
                step.path
            );
        }
    }
}
