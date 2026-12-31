//! Prints demo frames as JSON lines, used to render recordings without a terminal.
use std::env;

use ratatui::style::{Color, Modifier};
use ratatui::{Terminal, backend::TestBackend};
use serde_json::json;
use stakeout::demo::Demo;

const FPS: usize = 20;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let [seconds, width, height] = args.as_slice() else {
        anyhow::bail!("usage: frames <seconds> <width> <height>");
    };
    let mut demo = Demo::default();
    let mut app = Demo::app();
    let mut terminal = Terminal::new(TestBackend::new(width.parse()?, height.parse()?))?;

    for frame in 0..seconds.parse::<usize>()? * FPS {
        demo.step(&mut app, frame as f64 / FPS as f64);
        terminal.draw(|frame| app.draw(frame))?;
        let cells: Vec<_> = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| {
                json!([
                    cell.symbol(),
                    rgb(cell.fg),
                    rgb(cell.bg),
                    cell.modifier.contains(Modifier::BOLD)
                ])
            })
            .collect();
        println!(
            "{}",
            json!({ "width": terminal.size()?.width, "cells": cells })
        );
    }
    Ok(())
}

fn rgb(color: Color) -> [u8; 3] {
    match color {
        Color::Rgb(r, g, b) => [r, g, b],
        _ => [0, 0, 0],
    }
}
