use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Modifier, Style};
use tachyonfx::{Duration, Interpolation, Motion, fx};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Region};
use crate::diff::Kind;
use crate::sessions::Action;
use crate::state::{BUSY, File, State};
use crate::theme::*;

const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub fn draw(app: &mut App, frame: &mut Frame) {
    let screen = frame.area();
    let buffer = frame.buffer_mut();
    buffer.set_style(screen, Style::new().bg(color(BACKGROUND)).fg(color(TEXT)));
    if screen.width < 50 || screen.height < 14 {
        text(buffer, screen, 0, 0, "Please enlarge the terminal", fg(DIM));
        return;
    }

    let area = screen.inner(Margin::new(1, 0));
    let shown = app
        .state
        .agents
        .len()
        .clamp(1, (usize::from(area.height) / 9).max(1));
    let [header, agents, _, body, footer] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Length(shown as u16 * 3 + 1),
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(2),
    ])
    .areas(area);
    draw_header(app, buffer, header);
    draw_footer(app, buffer, footer);

    let mut diff = body;
    if app.state.agents.is_empty() {
        let whole = Rect {
            height: area.height - 4,
            ..agents
        };
        panel(buffer, whole);
        let middle = whole.height / 2;
        centered(
            buffer,
            whole,
            middle - 1,
            "Waiting for agents",
            fg(TEXT).add_modifier(Modifier::BOLD),
        );
        centered(
            buffer,
            whole,
            middle + 1,
            "Start a coding session in this repository and it shows up here.",
            fg(DIM),
        );
        centered(
            buffer,
            whole,
            middle + 2,
            "Run with --demo for a preview.",
            fg(FAINT),
        );
    } else {
        let width = (body.width / 3).clamp(26, 42);
        let [files, _, right] = Layout::horizontal([
            Constraint::Length(width),
            Constraint::Length(1),
            Constraint::Min(0),
        ])
        .areas(body);
        diff = right;
        draw_agents(app, buffer, agents, shown);
        draw_files(app, buffer, files);
        draw_diff(app, buffer, diff);
    }
    animate(app, buffer, screen, header, diff);
}

fn animate(app: &mut App, buffer: &mut Buffer, screen: Rect, header: Rect, diff: Rect) {
    for region in std::mem::take(&mut app.pending_effects) {
        let sweep = |tint, time: u32| {
            fx::sweep_in(
                Motion::LeftToRight,
                30,
                0,
                color(tint),
                (time, Interpolation::QuadOut),
            )
        };
        let effect = match region {
            Region::Screen => sweep(BACKGROUND, 700).with_area(screen),
            Region::Conflict => sweep(ALERT, 900).with_area(Rect {
                height: 1,
                ..header
            }),
            Region::Diff => sweep(PANEL, 320).with_area(diff),
        };
        app.effects.add_unique_effect(region, effect);
    }
    let elapsed = ((app.state.now - app.last_draw).max(0.0) * 1000.0) as u32;
    app.last_draw = app.state.now;
    app.effects
        .process_effects(Duration::from_millis(elapsed), buffer, screen);
}

fn draw_header(app: &App, buffer: &mut Buffer, area: Rect) {
    let title = text(
        buffer,
        area,
        1,
        0,
        env!("CARGO_PKG_NAME"),
        fg(TEXT).add_modifier(Modifier::BOLD),
    );
    text(buffer, area, title + 2, 0, &app.title, fg(DIM));

    if app.state.agents.is_empty() {
        return;
    }
    let (mut added, mut removed) = (0, 0);
    for diff in app.diffs.values() {
        added += diff.added;
        removed += diff.removed;
    }
    let changed = app
        .state
        .files
        .values()
        .filter(|file| file.is_changed())
        .count();
    let mut parts = vec![
        (format!("−{removed}"), fg(REMOVED)),
        (format!("+{added}"), fg(ADDED)),
        (count(changed, "file"), fg(DIM)),
        (count(app.state.agents.len(), "agent"), fg(DIM)),
    ];
    let conflicts = app.state.conflicts().count();
    if conflicts > 0 {
        let style = Style::new()
            .fg(color(BACKGROUND))
            .bg(color(ALERT))
            .add_modifier(Modifier::BOLD);
        parts.push((format!(" {} ", count(conflicts, "conflict")), style));
    }
    let mut end = area.width.saturating_sub(1);
    for (part, style) in parts {
        let width = part.width() as u16;
        if end < width + title + app.title.width() as u16 + 4 {
            break;
        }
        end -= width;
        text(buffer, area, end, 0, &part, style);
        end = end.saturating_sub(2);
    }
}

fn draw_agents(app: &App, buffer: &mut Buffer, area: Rect, shown: usize) {
    panel(buffer, area);
    let state = &app.state;
    let mut order: Vec<usize> = (0..state.agents.len()).collect();
    if order.len() > shown {
        order.sort_by(|&a, &b| {
            state.agents[b]
                .last_seen
                .total_cmp(&state.agents[a].last_seen)
        });
        order.truncate(shown);
        order.sort_unstable();
    }

    let left = (area.width * 2 / 5).clamp(28, 50);
    for (row, index) in order.into_iter().enumerate() {
        let agent = &state.agents[index];
        let quiet = state.now - agent.last_seen;
        let tint = if quiet < 60.0 {
            agent.color
        } else {
            mix(PANEL, agent.color, 0.45)
        };
        let line = Rect {
            y: area.y + 1 + row as u16 * 3,
            height: 2,
            ..area
        };
        let status = if quiet < BUSY {
            let spinner = SPINNER[(state.now * 12.0) as usize % SPINNER.len()];
            let verb = if agent.action == Action::Write {
                "editing"
            } else {
                "reading"
            };
            format!("{spinner} {verb}")
        } else {
            format!("idle {}", duration(quiet))
        };

        text(buffer, line, 2, 0, "●", fg(tint));
        let name = shorten(
            &state.agent_name(index),
            usize::from(left) - status.width() - 6,
        );
        text(
            buffer,
            line,
            4,
            0,
            &name,
            fg(if quiet < 60.0 { TEXT } else { DIM }).add_modifier(Modifier::BOLD),
        );
        let style = if quiet < BUSY { fg(tint) } else { fg(FAINT) };
        text(
            buffer,
            line,
            left - status.width() as u16,
            0,
            &status,
            style,
        );
        text(
            buffer,
            line,
            4,
            1,
            &shorten(&agent.path, usize::from(left) - 4),
            fg(DIM),
        );

        let edits = count(agent.edits, "edit");
        text(
            buffer,
            line,
            area.width - 2 - edits.width() as u16,
            0,
            &edits,
            fg(DIM),
        );
        let lane = Rect {
            x: area.x + left + 3,
            width: area.width.saturating_sub(left + 16),
            ..line
        };
        draw_lane(app, buffer, lane, index, tint);
    }
}

/// Draws recent activity as a smooth braille curve, with the newest on the right.
fn draw_lane(app: &App, buffer: &mut Buffer, area: Rect, agent: usize, tint: Rgb) {
    const DOTS: [[u32; 4]; 2] = [[0x40, 0x04, 0x02, 0x01], [0x80, 0x20, 0x10, 0x08]];
    const SPREAD: f64 = 1.7;
    if area.width < 8 {
        return;
    }
    let samples = usize::from(area.width) * 2;
    let step = app.span / samples as f64;
    let mut load = vec![0.0f32; samples];
    let mut edits = vec![0.0f32; samples];
    for &(at, action) in app.state.agents[agent].history.iter().rev() {
        let center = samples as f64 - 1.0 - (app.state.now - at) / step;
        if center < -8.0 {
            break;
        }
        let first = (center - 6.0).max(0.0) as usize;
        for sample in first..samples.min((center + 7.0).max(0.0) as usize) {
            let distance = (sample as f64 - center) / SPREAD;
            let weight = (-distance * distance / 2.0).exp() as f32;
            load[sample] += weight * if action == Action::Write { 1.0 } else { 0.4 };
            edits[sample] += if action == Action::Write { weight } else { 0.0 };
        }
    }

    for column in 0..area.width {
        let left = usize::from(column) * 2;
        let heights = [left, left + 1]
            .map(|sample| ((1.0 - (-1.3 * load[sample]).exp()) * 9.0).round() as usize);
        let recency = 0.5 + 0.5 * f32::from(column) / f32::from(area.width);
        let share = edits[left] / load[left].max(0.01);
        let shade = mix(PANEL, tint, recency * (0.55 + 0.45 * share));
        for row in 0..2 {
            let mut bits = 0;
            for (side, height) in heights.into_iter().enumerate() {
                for (level, dot) in DOTS[side].iter().enumerate() {
                    if level + row * 4 < height.max(1 - row) {
                        bits |= dot;
                    }
                }
            }
            let Some(symbol) = char::from_u32(0x2800 + bits).filter(|_| bits > 0) else {
                continue;
            };
            let flat = heights.iter().all(|&height| height <= 1);
            let cell = &mut buffer[(area.x + column, area.y + 1 - row as u16)];
            cell.set_char(symbol)
                .set_fg(color(if flat { RULE } else { shade }));
        }
    }
}

enum Row<'a> {
    Space,
    Section(&'static str, Rgb),
    Directory(&'a str),
    File(&'a String, &'a File),
}

type Section<'a> = (&'static str, Rgb, Vec<(&'a String, &'a File)>);

fn sections(state: &State) -> [Section<'_>; 3] {
    let pick = |test: &dyn Fn(&File) -> bool| {
        state
            .files
            .iter()
            .filter(|(_, file)| test(file))
            .collect::<Vec<_>>()
    };
    let mut groups = [
        ("Conflicts", ALERT, pick(&|file| file.is_conflict(state))),
        (
            "Changed",
            TEXT,
            pick(&|file| file.is_changed() && !file.is_conflict(state)),
        ),
        ("Viewed", TEXT, pick(&|file| !file.is_changed())),
    ];
    for (_, _, files) in &mut groups {
        files.sort_by_key(|(path, _)| split(path));
    }
    groups
}

/// Paths in the order they appear in the file list.
pub fn file_order(state: &State) -> Vec<String> {
    sections(state)
        .into_iter()
        .flat_map(|(_, _, files)| files)
        .map(|(path, _)| path.clone())
        .collect()
}

fn draw_files(app: &mut App, buffer: &mut Buffer, area: Rect) {
    panel(buffer, area);
    let mut rows = Vec::new();
    let mut selected_row = 0;
    for (title, tint, files) in sections(&app.state) {
        if files.is_empty() {
            continue;
        }
        if !rows.is_empty() {
            rows.push(Row::Space);
        }
        rows.push(Row::Section(title, tint));
        let mut directory = None;
        for (path, file) in files {
            let parent = split(path).0;
            if directory != Some(parent) {
                rows.push(Row::Directory(parent));
                directory = Some(parent);
            }
            if app.selected.as_ref() == Some(path) {
                selected_row = rows.len();
            }
            rows.push(Row::File(path, file));
        }
    }

    let inner = Rect {
        y: area.y + 1,
        height: area.height.saturating_sub(2),
        ..area
    };
    let height = usize::from(inner.height);
    let lowest = (selected_row + 2).saturating_sub(height);
    let highest = selected_row.saturating_sub(3);
    app.file_offset = app
        .file_offset
        .clamp(lowest.min(highest), highest.max(lowest))
        .min(rows.len().saturating_sub(height));

    for (y, row) in rows.iter().skip(app.file_offset).take(height).enumerate() {
        let line = Rect {
            y: inner.y + y as u16,
            height: 1,
            ..inner
        };
        let width = usize::from(line.width);
        match row {
            Row::Space => {}
            Row::Section(title, tint) => {
                text(
                    buffer,
                    line,
                    2,
                    0,
                    title,
                    fg(*tint).add_modifier(Modifier::BOLD),
                );
            }
            Row::Directory(name) => {
                let name = if name.is_empty() { "./" } else { name };
                text(
                    buffer,
                    line,
                    2,
                    0,
                    &shorten(name, width.saturating_sub(4)),
                    fg(FAINT),
                );
            }
            Row::File(path, file) => draw_file(app, buffer, line, path, file),
        }
    }
}

fn draw_file(app: &App, buffer: &mut Buffer, line: Rect, path: &String, file: &File) {
    let state = &app.state;
    let selected = app.selected.as_ref() == Some(path);
    let tint = state.agents[file.last_agent].color;
    let base = if selected { RAISED } else { PANEL };
    let flash = 0.28 * (-(state.now - file.last_seen).max(0.0) / 0.9).exp() as f32;
    buffer.set_style(line, Style::new().bg(color(mix(base, tint, flash))));
    if selected {
        text(buffer, line, 0, 0, "▌", fg(tint));
    }

    let mut end = line.width - 2;
    if file.is_changed() {
        let diffs = file
            .versions
            .iter()
            .filter_map(|version| app.diffs.get(version));
        let (added, removed) = diffs.fold((0, 0), |sum, diff| {
            (sum.0 + diff.added, sum.1 + diff.removed)
        });
        for (value, sign, style) in [(removed, '−', fg(REMOVED)), (added, '+', fg(ADDED))] {
            if value > 0 {
                let label = format!("{sign}{value}");
                end -= label.width() as u16;
                text(buffer, line, end, 0, &label, style);
                end -= 1;
            }
        }
    }
    for agent in file.agents().into_iter().rev().take(4) {
        end -= 1;
        text(buffer, line, end, 0, "●", fg(state.agents[agent].color));
    }
    let style = match (file.is_changed(), selected) {
        (_, true) => fg(TEXT).add_modifier(Modifier::BOLD),
        (true, _) => fg(TEXT),
        _ => fg(DIM),
    };
    text(
        buffer,
        line,
        4,
        0,
        &shorten(split(path).1, usize::from(end.saturating_sub(5))),
        style,
    );
}

fn draw_diff(app: &mut App, buffer: &mut Buffer, area: Rect) {
    panel(buffer, area);
    let Some(version) = app.current_version().cloned() else {
        return;
    };
    let file = &app.state.files[&version.path];
    let head = Rect {
        y: area.y + 1,
        height: 1,
        ..area
    };
    let width = usize::from(area.width);

    let mut end = area.width - 2;
    if file.versions.len() > 1 {
        for other in file.versions.iter().rev() {
            let label = format!(" {} ", shorten(&other.worktree.name, 18));
            let size = label.width() as u16;
            if usize::from(end) < usize::from(size) + split(&version.path).1.width() + 4 {
                break;
            }
            end -= size;
            let owner = app
                .state
                .agents
                .iter()
                .find(|agent| agent.worktree == other.worktree);
            let tint = owner.map_or(TEXT, |agent| agent.color);
            let style = if *other == version {
                Style::new()
                    .fg(color(PANEL))
                    .bg(color(tint))
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::new().fg(color(tint)).bg(color(RAISED))
            };
            text(buffer, head, end, 0, &label, style);
            end = end.saturating_sub(1);
        }
    }
    let (directory, name) = split(&version.path);
    let room = usize::from(end).saturating_sub(4);
    let directory = shorten(directory, room.saturating_sub(name.width()));
    let start = 2 + text(buffer, head, 2, 0, &directory, fg(DIM));
    text(
        buffer,
        head,
        start,
        0,
        &shorten(name, room),
        fg(TEXT).add_modifier(Modifier::BOLD),
    );
    let rule = Rect {
        y: head.y + 1,
        height: 1,
        ..area
    };
    text(buffer, rule, 0, 0, &"─".repeat(width), fg(RULE));

    let code = Rect {
        y: area.y + 3,
        height: area.height.saturating_sub(4),
        ..area
    };
    app.diff_height = code.height.into();
    let Some(diff) = app.diffs.get(&version) else {
        return;
    };
    if diff.lines.is_empty() {
        centered(
            buffer,
            code,
            code.height / 2,
            "Nothing to show for this file",
            fg(FAINT),
        );
        return;
    }
    let limit = diff.lines.len().saturating_sub(app.diff_height);
    app.scroll = app.scroll.min(limit);
    app.scroll_target = app.scroll_target.min(limit);

    for (y, line) in diff
        .lines
        .iter()
        .skip(app.scroll)
        .take(app.diff_height)
        .enumerate()
    {
        let row = Rect {
            y: code.y + y as u16,
            height: 1,
            ..code
        };
        if line.kind == Kind::Gap {
            text(buffer, row, 0, 0, &"┄".repeat(width), fg(RULE));
            continue;
        }
        let (sign, tint, background) = match line.kind {
            Kind::Added => ("+", ADDED, ADDED_BACKGROUND),
            Kind::Removed => ("−", REMOVED, REMOVED_BACKGROUND),
            _ => (" ", FAINT, PANEL),
        };
        let fresh = 0.35 * (-(app.state.now - line.born).max(0.0) / 1.2).exp() as f32;
        buffer.set_style(row, Style::new().bg(color(mix(background, tint, fresh))));
        text(
            buffer,
            row,
            1,
            0,
            &format!("{:>4}", line.number),
            fg(mix(PANEL, tint, 0.75)),
        );
        text(buffer, row, 6, 0, sign, fg(tint));
        let mut x = 8;
        for (shade, part) in &line.spans {
            let shade = if line.kind == Kind::Removed {
                mix(*shade, REMOVED_BACKGROUND, 0.35)
            } else {
                *shade
            };
            x += text(buffer, row, x, 0, part, fg(shade));
        }
    }
}

fn draw_footer(app: &App, buffer: &mut Buffer, area: Rect) {
    let follow = if app.follow { "following" } else { "follow" };
    let keys = [
        ("↑↓", "select"),
        ("tab", "switch agent"),
        ("space", "scroll"),
        ("f", follow),
        ("c", "clear"),
        ("q", "quit"),
    ];
    let mut x = 1;
    for (key, action) in keys {
        let active = action == "following";
        x += text(
            buffer,
            area,
            x,
            1,
            key,
            fg(if active { ADDED } else { TEXT }),
        ) + 1;
        x += text(
            buffer,
            area,
            x,
            1,
            action,
            fg(if active { ADDED } else { FAINT }),
        ) + 3;
    }
}

fn panel(buffer: &mut Buffer, area: Rect) {
    buffer.set_style(area, Style::new().bg(color(PANEL)));
}

/// Writes text at an offset inside an area, clipped to it, and returns its width.
fn text(buffer: &mut Buffer, area: Rect, x: u16, y: u16, content: &str, style: Style) -> u16 {
    if x >= area.width || y >= area.height {
        return 0;
    }
    let start = area.x + x;
    let (end, _) = buffer.set_stringn(
        start,
        area.y + y,
        content,
        usize::from(area.width - x),
        style,
    );
    end - start
}

fn centered(buffer: &mut Buffer, area: Rect, y: u16, content: &str, style: Style) {
    let x = area.width.saturating_sub(content.width() as u16) / 2;
    text(buffer, area, x, y, content, style);
}

fn split(path: &str) -> (&str, &str) {
    path.split_at(path.rfind('/').map_or(0, |slash| slash + 1))
}

/// Shortens text from the left, since the end of a path matters most.
fn shorten(content: &str, width: usize) -> String {
    if content.width() <= width {
        return content.to_owned();
    }
    let mut tail = content;
    while tail.width() >= width && !tail.is_empty() {
        tail = &tail[tail.chars().next().map_or(0, char::len_utf8)..];
    }
    if width == 0 {
        String::new()
    } else {
        format!("…{tail}")
    }
}

fn count(amount: usize, noun: &str) -> String {
    format!("{amount} {noun}{}", if amount == 1 { "" } else { "s" })
}

fn duration(seconds: f64) -> String {
    match seconds as u64 {
        seconds @ 0..60 => format!("{seconds}s"),
        seconds @ 60..3600 => format!("{}m", seconds / 60),
        seconds => format!("{}h", seconds / 3600),
    }
}
