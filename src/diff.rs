use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender};
use std::thread;

use syntect::easy::HighlightLines;
use syntect::highlighting::Theme;
use syntect::parsing::{SyntaxReference, SyntaxSet};
use two_face::theme::EmbeddedThemeName;

use crate::repo::{Worktree, git};
use crate::theme::Rgb;

const MAX_LINES: usize = 3000;
const MAX_PREVIEW: u64 = 512 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Gap,
    Context,
    Added,
    Removed,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub kind: Kind,
    pub number: usize,
    pub spans: Vec<(Rgb, String)>,
    /// When the line first showed up, used to highlight fresh changes.
    pub born: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Diff {
    pub lines: Vec<Line>,
    pub added: usize,
    pub removed: usize,
}

/// A file as seen from one worktree.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Version {
    pub worktree: Worktree,
    pub path: String,
}

pub struct Highlighter {
    syntaxes: SyntaxSet,
    theme: Theme,
}

impl Default for Highlighter {
    fn default() -> Self {
        Self {
            syntaxes: two_face::syntax::extra_newlines(),
            theme: two_face::theme::extra()
                .get(EmbeddedThemeName::CatppuccinMocha)
                .clone(),
        }
    }
}

impl Diff {
    pub fn parse(text: &str, path: &str, highlighter: &Highlighter) -> Self {
        let syntax = highlighter.syntax(path);
        let mut old_code = HighlightLines::new(syntax, &highlighter.theme);
        let mut new_code = HighlightLines::new(syntax, &highlighter.theme);
        let (mut old, mut new) = (0, 0);
        let mut in_hunk = false;
        let mut diff = Self::default();

        for line in text.lines() {
            if let Some((first_old, first_new)) = hunk_start(line) {
                (old, new) = (first_old, first_new);
                in_hunk = true;
                if !diff.lines.is_empty() {
                    diff.lines.push(Line {
                        kind: Kind::Gap,
                        number: 0,
                        spans: Vec::new(),
                        born: f64::MIN,
                    });
                }
                continue;
            }
            if !in_hunk || line.starts_with('\\') || diff.lines.len() >= MAX_LINES {
                continue;
            }
            let (kind, code) = match line.as_bytes().first() {
                Some(b'+') => (Kind::Added, &line[1..]),
                Some(b'-') => (Kind::Removed, &line[1..]),
                _ => (Kind::Context, line.get(1..).unwrap_or_default()),
            };
            let (number, spans) = match kind {
                Kind::Removed => (old, highlighter.spans(&mut old_code, code)),
                _ => (new, highlighter.spans(&mut new_code, code)),
            };
            if kind == Kind::Context {
                highlighter.spans(&mut old_code, code);
            }
            old += usize::from(kind != Kind::Added);
            new += usize::from(kind != Kind::Removed);
            diff.added += usize::from(kind == Kind::Added);
            diff.removed += usize::from(kind == Kind::Removed);
            diff.lines.push(Line {
                kind,
                number,
                spans,
                born: f64::MIN,
            });
        }
        diff
    }

    fn preview(text: &str, path: &str, highlighter: &Highlighter) -> Self {
        let mut code = HighlightLines::new(highlighter.syntax(path), &highlighter.theme);
        let lines = text
            .lines()
            .take(MAX_LINES)
            .enumerate()
            .map(|(index, line)| Line {
                kind: Kind::Context,
                number: index + 1,
                spans: highlighter.spans(&mut code, line),
                born: f64::MIN,
            })
            .collect();
        Self {
            lines,
            ..Self::default()
        }
    }

    fn load(version: &Version, highlighter: &Highlighter) -> Self {
        let Version { worktree, path } = version;
        let file = worktree.path.join(path);
        let base = ["diff", "--no-color", "--no-ext-diff"];
        let tracked = git(&worktree.path, &["ls-files", "--error-unmatch", "--", path]).is_some();
        if tracked {
            let text = git(&worktree.path, &[&base[..], &["HEAD", "--", path]].concat())
                .unwrap_or_default();
            if !text.trim().is_empty() {
                return Self::parse(&text, path, highlighter);
            }
        }
        let text = readable(&file).unwrap_or_default();
        if tracked {
            return Self::preview(&text, path, highlighter);
        }
        let added: String = text.lines().map(|line| format!("+{line}\n")).collect();
        Self::parse(&format!("@@ -0,0 +1 @@\n{added}"), path, highlighter)
    }

    /// Marks lines that were not part of the previous diff and returns the first of them.
    pub fn mark_fresh(&mut self, previous: &Self, now: f64) -> Option<usize> {
        let mut known: HashMap<(Kind, String), Vec<f64>> = HashMap::new();
        for line in &previous.lines {
            known.entry(line.identity()).or_default().push(line.born);
        }
        let mut first = None;
        for (index, line) in self.lines.iter_mut().enumerate() {
            match known.get_mut(&line.identity()).and_then(Vec::pop) {
                Some(born) => line.born = born,
                None if matches!(line.kind, Kind::Added | Kind::Removed) => {
                    line.born = now;
                    first.get_or_insert(index);
                }
                None => {}
            }
        }
        first
    }
}

impl Line {
    fn identity(&self) -> (Kind, String) {
        (
            self.kind,
            self.spans.iter().map(|(_, text)| text.as_str()).collect(),
        )
    }
}

impl Highlighter {
    fn syntax(&self, path: &str) -> &SyntaxReference {
        let name = path.rsplit('/').next().unwrap_or(path);
        let extension = name.rsplit('.').next().unwrap_or(name);
        self.syntaxes
            .find_syntax_by_extension(name)
            .or_else(|| self.syntaxes.find_syntax_by_extension(extension))
            .unwrap_or_else(|| self.syntaxes.find_syntax_plain_text())
    }

    fn spans(&self, state: &mut HighlightLines, code: &str) -> Vec<(Rgb, String)> {
        let line = format!("{}\n", code.replace('\t', "    "));
        let Ok(parts) = state.highlight_line(&line, &self.syntaxes) else {
            return vec![(crate::theme::TEXT, line.trim_end().to_owned())];
        };
        parts
            .into_iter()
            .map(|(style, text)| {
                let tint = style.foreground;
                (
                    [tint.r, tint.g, tint.b],
                    text.trim_end_matches('\n').to_owned(),
                )
            })
            .filter(|(_, text)| !text.is_empty())
            .collect()
    }
}

/// Loads requested diffs in the background so the interface never waits for git.
pub fn spawn_loader(requests: Receiver<Version>, results: Sender<(Version, Diff)>) {
    thread::spawn(move || {
        let highlighter = Highlighter::default();
        for version in requests {
            let diff = Diff::load(&version, &highlighter);
            if results.send((version, diff)).is_err() {
                return;
            }
        }
    });
}

fn readable(file: &Path) -> Option<String> {
    let meta = fs::metadata(file).ok()?;
    (meta.is_file() && meta.len() <= MAX_PREVIEW).then(|| fs::read_to_string(file).ok())?
}

fn hunk_start(line: &str) -> Option<(usize, usize)> {
    let mut parts = line.strip_prefix("@@ -")?.split_whitespace();
    let number = |part: &str| part.split(',').next()?.parse().ok();
    Some((
        number(parts.next()?)?,
        number(parts.next()?.strip_prefix('+')?)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEFORE: &str = "--- a/a.rs\n+++ b/a.rs\n@@ -4,3 +4,3 @@ fn x\n let a = 1;\n-let b = 2;\n+let b = 3;\n let c;\n";

    #[test]
    fn numbers_and_counts_lines() {
        let diff = Diff::parse(BEFORE, "a.rs", &Highlighter::default());
        let lines: Vec<_> = diff
            .lines
            .iter()
            .map(|line| (line.kind, line.number))
            .collect();
        assert_eq!(
            lines,
            [
                (Kind::Context, 4),
                (Kind::Removed, 5),
                (Kind::Added, 5),
                (Kind::Context, 6)
            ]
        );
        assert_eq!((diff.added, diff.removed), (1, 1));
    }

    #[test]
    fn marks_only_new_lines_as_fresh() {
        let highlighter = Highlighter::default();
        let old = Diff::parse(BEFORE, "a.rs", &highlighter);
        let mut new = Diff::parse(&format!("{BEFORE}+let d = 4;\n"), "a.rs", &highlighter);
        assert_eq!(new.mark_fresh(&old, 9.0), Some(4));
        assert_eq!(new.lines.iter().filter(|line| line.born == 9.0).count(), 1);
    }
}
