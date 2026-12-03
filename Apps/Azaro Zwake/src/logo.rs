// The Zwake logo in the terminal, 2 pixels per character like the sky
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;

// read from the grids zwake-icon.py writes, so the logo has one source and is never redrawn by hand
pub const BIG: &str = include_str!("../docs/icon/zwake30.txt");
pub const SMALL: &str = include_str!("../docs/icon/zwake16.txt");

/// The palette of zwake-icon.py, '.' is see through
fn colour(pixel: u8) -> Option<Color> {
    let (r, g, b) = match pixel {
        b'R' => (255, 77, 94),
        b'W' => (255, 251, 160),
        b'Y' => (255, 246, 1),
        b'y' => (217, 164, 0),
        b'd' => (156, 116, 0),
        b'A' => (160, 255, 249),
        b'C' => (0, 241, 231),
        b'c' => (0, 168, 162),
        b'e' => (0, 112, 108),
        _ => return None,
    };
    Some(Color::Rgb(r, g, b))
}

/// (columns, rows) the grid takes on screen
pub fn size(grid: &str) -> (u16, u16) {
    let columns = grid.lines().next().map_or(0, str::len);
    (columns as u16, grid.lines().count().div_ceil(2) as u16)
}

/// Draws in the middle of the top of `area`, cut off when it does not fit
pub fn draw(grid: &str, area: Rect, buffer: &mut Buffer) {
    let rows: Vec<&[u8]> = grid.lines().map(str::as_bytes).collect();
    let (columns, height) = size(grid);
    let left = area.x + area.width.saturating_sub(columns) / 2;
    for row in 0..height.min(area.height) {
        for column in 0..columns.min(area.width) {
            let pixel = |y: usize| rows.get(y).and_then(|r| r.get(column as usize)).and_then(|p| colour(*p));
            let cell = &mut buffer[(left + column, area.y + row)];
            match (pixel(row as usize * 2), pixel(row as usize * 2 + 1)) {
                (Some(top), Some(bottom)) => cell.set_char('▀').set_fg(top).set_bg(bottom),
                (Some(top), None) => cell.set_char('▀').set_fg(top),
                (None, Some(bottom)) => cell.set_char('▄').set_fg(bottom),
                (None, None) => continue,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grids_are_square_and_every_letter_has_a_colour() {
        for (grid, side) in [(BIG, 30), (SMALL, 16)] {
            assert_eq!(size(grid), (side, side / 2));
            assert!(grid.lines().all(|l| l.len() == side as usize));
            assert!(grid.bytes().all(|p| p == b'.' || p.is_ascii_whitespace() || colour(p).is_some()));
        }
    }
}
