//! Points and rectangles on the screens (points, from the main screen's top left), as the systems'
//! accessibility gives Teams's places. Some are only used by one system's part (Windows, Linux).
#![allow(dead_code)]

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Pos2 {
    pub(crate) x: f32,
    pub(crate) y: f32,
}

impl Pos2 {
    pub(crate) const ZERO: Pos2 = Pos2 { x: 0.0, y: 0.0 };

    pub(crate) const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub(crate) fn to_vec2(self) -> Vec2 {
        Vec2::new(self.x, self.y)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Vec2 {
    pub(crate) x: f32,
    pub(crate) y: f32,
}

impl Vec2 {
    pub(crate) const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub(crate) const fn splat(v: f32) -> Self {
        Self { x: v, y: v }
    }

    pub(crate) fn to_pos2(self) -> Pos2 {
        Pos2::new(self.x, self.y)
    }
}

impl std::ops::Div<f32> for Vec2 {
    type Output = Vec2;
    fn div(self, d: f32) -> Vec2 {
        Vec2::new(self.x / d, self.y / d)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rect {
    pub(crate) min: Pos2,
    pub(crate) max: Pos2,
}

impl Rect {
    /// Holds nothing (a place not known).
    pub(crate) const NOTHING: Rect = Rect { min: Pos2::new(f32::INFINITY, f32::INFINITY), max: Pos2::new(f32::NEG_INFINITY, f32::NEG_INFINITY) };
    pub(crate) const EVERYTHING: Rect = Rect { min: Pos2::new(f32::NEG_INFINITY, f32::NEG_INFINITY), max: Pos2::new(f32::INFINITY, f32::INFINITY) };

    pub(crate) fn from_min_size(min: Pos2, size: Vec2) -> Self {
        Self { min, max: Pos2::new(min.x + size.x, min.y + size.y) }
    }

    pub(crate) fn from_min_max(min: Pos2, max: Pos2) -> Self {
        Self { min, max }
    }

    pub(crate) fn width(&self) -> f32 {
        self.max.x - self.min.x
    }

    pub(crate) fn height(&self) -> f32 {
        self.max.y - self.min.y
    }

    pub(crate) fn size(&self) -> Vec2 {
        Vec2::new(self.width(), self.height())
    }

    pub(crate) fn center(&self) -> Pos2 {
        Pos2::new((self.min.x + self.max.x) / 2.0, (self.min.y + self.max.y) / 2.0)
    }

    pub(crate) fn contains(&self, p: Pos2) -> bool {
        p.x >= self.min.x && p.x <= self.max.x && p.y >= self.min.y && p.y <= self.max.y
    }
}
