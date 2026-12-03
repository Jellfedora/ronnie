//! Box drawing, block elements and Powerline separators, drawn as shapes so they
//! connect seamlessly across cells regardless of the font or line height. Shapes of our own, that
//! each interface paints (egui in `app/term`, GPUI in `ui/pane`).

/// A point, in pixels.
pub type Pos = [f32; 2];

/// A cell's rectangle: its top left and bottom right corners.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub min: Pos,
    pub max: Pos,
}

impl Rect {
    pub fn new(min: Pos, max: Pos) -> Self {
        Self { min, max }
    }
    fn width(&self) -> f32 {
        self.max[0] - self.min[0]
    }
    fn height(&self) -> f32 {
        self.max[1] - self.min[1]
    }
    fn center(&self) -> Pos {
        [(self.min[0] + self.max[0]) / 2.0, (self.min[1] + self.max[1]) / 2.0]
    }
}

/// What to paint, in the character's color.
#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    /// A filled rectangle, its color at `alpha` (the shades ░ ▒ ▓).
    Fill(Rect, f32),
    /// A filled triangle.
    Polygon(Vec<Pos>),
    /// A line one pixel wide through the points.
    Line(Vec<Pos>),
}

/// Weight of one arm of a box-drawing character.
#[derive(Clone, Copy, PartialEq)]
enum W {
    None,
    Light,
    Heavy,
    Double,
}

/// Arms (up, right, down, left) of the supported box-drawing characters.
fn arms(c: char) -> Option<[W; 4]> {
    use W::{Double as D, Heavy as H, Light as L, None as N};
    Some(match c {
        '─' => [N, L, N, L],
        '━' => [N, H, N, H],
        '│' => [L, N, L, N],
        '┃' => [H, N, H, N],
        '┌' | '╭' => [N, L, L, N],
        '┐' | '╮' => [N, N, L, L],
        '└' | '╰' => [L, L, N, N],
        '┘' | '╯' => [L, N, N, L],
        '┏' => [N, H, H, N],
        '┓' => [N, N, H, H],
        '┗' => [H, H, N, N],
        '┛' => [H, N, N, H],
        '├' => [L, L, L, N],
        '┤' => [L, N, L, L],
        '┬' => [N, L, L, L],
        '┴' => [L, L, N, L],
        '┼' => [L, L, L, L],
        '┣' => [H, H, H, N],
        '┫' => [H, N, H, H],
        '┳' => [N, H, H, H],
        '┻' => [H, H, N, H],
        '╋' => [H, H, H, H],
        '═' => [N, D, N, D],
        '║' => [D, N, D, N],
        '╔' => [N, D, D, N],
        '╗' => [N, N, D, D],
        '╚' => [D, D, N, N],
        '╝' => [D, N, N, D],
        '╠' => [D, D, D, N],
        '╣' => [D, N, D, D],
        '╦' => [N, D, D, D],
        '╩' => [D, D, N, D],
        '╬' => [D, D, D, D],
        '╴' => [N, N, N, L],
        '╵' => [L, N, N, N],
        '╶' => [N, L, N, N],
        '╷' => [N, N, L, N],
        _ => return None,
    })
}

/// Shapes for `c` drawn in `rect` (`ppp`: physical pixels per point), or `None` if the font should
/// render it.
pub fn marks(c: char, rect: Rect, ppp: f32) -> Option<Vec<Mark>> {
    if let Some(arms) = arms(c) {
        return Some(lines(arms, rect, ppp));
    }
    blocks(c, rect).or_else(|| powerline(c, rect))
}

fn snap(v: f32, ppp: f32) -> f32 {
    (v * ppp).round() / ppp
}

fn lines(arms: [W; 4], rect: Rect, ppp: f32) -> Vec<Mark> {
    let light = snap((rect.width() / 8.0).max(1.0 / ppp), ppp).max(1.0 / ppp);
    let heavy = light * 2.0;
    let gap = light * 2.0; // distance between the strokes of a double line
    let cx = snap(rect.center()[0], ppp);
    let cy = snap(rect.center()[1], ppp);
    let mut out = Vec::new();

    let mut bar = |min: Pos, max: Pos| out.push(Mark::Fill(Rect::new(min, max), 1.0));

    for (i, w) in arms.iter().enumerate() {
        let offsets: &[f32] = match w {
            W::None => continue,
            W::Light | W::Heavy => &[0.0],
            W::Double => &[-gap / 2.0 - light / 2.0, gap / 2.0 + light / 2.0],
        };
        let t = if *w == W::Heavy { heavy } else { light };
        // Arms overlap the center by half a stroke so corners are closed.
        let half = if arms.contains(&W::Double) { gap / 2.0 + light } else { heavy / 2.0 };
        for &o in offsets {
            match i {
                0 => bar([cx + o - t / 2.0, rect.min[1]], [cx + o + t / 2.0, cy + half]),
                2 => bar([cx + o - t / 2.0, cy - half], [cx + o + t / 2.0, rect.max[1]]),
                1 => bar([cx - half, cy + o - t / 2.0], [rect.max[0], cy + o + t / 2.0]),
                _ => bar([rect.min[0], cy + o - t / 2.0], [cx + half, cy + o + t / 2.0]),
            }
        }
    }
    out
}

fn blocks(c: char, r: Rect) -> Option<Vec<Mark>> {
    let (w, h) = (r.width(), r.height());
    let (x0, y0, x1, y1) = (r.min[0], r.min[1], r.max[0], r.max[1]);
    let fill = |min: Pos, max: Pos| Mark::Fill(Rect::new(min, max), 1.0);
    let shape = match c {
        '█' => fill(r.min, r.max),
        '▀' => fill(r.min, [x1, y0 + h / 2.0]),
        '▄' => fill([x0, y0 + h / 2.0], r.max),
        '▌' => fill(r.min, [x0 + w / 2.0, y1]),
        '▐' => fill([x0 + w / 2.0, y0], r.max),
        '▔' => fill(r.min, [x1, y0 + h / 8.0]),
        '▕' => fill([x1 - w / 8.0, y0], r.max),
        // Lower eighths ▁▂▃▄▅▆▇.
        '\u{2581}'..='\u{2587}' => {
            let n = (c as u32 - 0x2580) as f32;
            fill([x0, y1 - h * n / 8.0], r.max)
        }
        // Left eighths ▉▊▋▌▍▎▏.
        '\u{2589}'..='\u{258f}' => {
            let n = (0x2590 - c as u32) as f32;
            fill(r.min, [x0 + w * n / 8.0, y1])
        }
        '░' => Mark::Fill(r, 0.25),
        '▒' => Mark::Fill(r, 0.5),
        '▓' => Mark::Fill(r, 0.75),
        _ => return None,
    };
    Some(vec![shape])
}

fn powerline(c: char, r: Rect) -> Option<Vec<Mark>> {
    let cy = r.center()[1];
    let (tl, tr, bl, br, ml, mr) = (r.min, [r.max[0], r.min[1]], [r.min[0], r.max[1]], r.max, [r.min[0], cy], [r.max[0], cy]);
    let shape = match c {
        '\u{e0b0}' => Mark::Polygon(vec![tl, mr, bl]),
        '\u{e0b2}' => Mark::Polygon(vec![tr, br, ml]),
        '\u{e0b1}' => Mark::Line(vec![tl, mr, bl]),
        '\u{e0b3}' => Mark::Line(vec![tr, ml, br]),
        _ => return None,
    };
    Some(vec![shape])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_and_blocks() {
        let r = Rect::new([0.0, 0.0], [8.0, 16.0]);
        assert_eq!(marks('┼', r, 2.0).unwrap().len(), 4);
        assert_eq!(marks('═', r, 2.0).unwrap().len(), 4);
        assert_eq!(marks('▄', r, 1.0).unwrap(), vec![Mark::Fill(Rect::new([0.0, 8.0], [8.0, 16.0]), 1.0)]);
        assert!(matches!(marks('\u{e0b0}', r, 1.0).unwrap()[0], Mark::Polygon(_)));
        assert!(marks('a', r, 1.0).is_none());
    }
}
