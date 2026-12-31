use ratatui::style::{Color, Style};

pub type Rgb = [u8; 3];

pub const BACKGROUND: Rgb = [13, 15, 20];
pub const PANEL: Rgb = [19, 22, 29];
pub const RAISED: Rgb = [32, 37, 49];
pub const RULE: Rgb = [42, 48, 62];
pub const TEXT: Rgb = [216, 221, 233];
pub const DIM: Rgb = [134, 144, 166];
pub const FAINT: Rgb = [78, 87, 107];
pub const ADDED: Rgb = [138, 214, 158];
pub const ADDED_BACKGROUND: Rgb = [21, 42, 32];
pub const REMOVED: Rgb = [243, 134, 147];
pub const REMOVED_BACKGROUND: Rgb = [48, 25, 32];
pub const ALERT: Rgb = [255, 107, 122];

pub const AGENTS: [Rgb; 8] = [
    [116, 199, 255],
    [255, 184, 108],
    [195, 166, 255],
    [140, 226, 178],
    [255, 158, 203],
    [242, 221, 124],
    [125, 224, 216],
    [184, 194, 217],
];

pub fn color([r, g, b]: Rgb) -> Color {
    Color::Rgb(r, g, b)
}

pub fn fg(rgb: Rgb) -> Style {
    Style::new().fg(color(rgb))
}

pub fn mix(from: Rgb, to: Rgb, amount: f32) -> Rgb {
    let amount = amount.clamp(0.0, 1.0);
    std::array::from_fn(|i| {
        (f32::from(from[i]) + (f32::from(to[i]) - f32::from(from[i])) * amount).round() as u8
    })
}
