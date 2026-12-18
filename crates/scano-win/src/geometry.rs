//! Physical pixel rectangle and selection helpers adapted from `just4pepsi/RustPin` (MIT).

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PhysicalRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl PhysicalRect {
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn from_ltrb(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        let width = (right - left).max(0) as u32;
        let height = (bottom - top).max(0) as u32;
        Self::new(left, top, width, height)
    }

    pub const fn right(&self) -> i32 {
        self.x + self.width as i32
    }

    pub const fn bottom(&self) -> i32 {
        self.y + self.height as i32
    }

    pub const fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    pub fn intersect(&self, other: &Self) -> Option<Self> {
        let left = self.x.max(other.x);
        let top = self.y.max(other.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        if right <= left || bottom <= top {
            return None;
        }
        Some(Self::from_ltrb(left, top, right, bottom))
    }

    pub fn union(&self, other: &Self) -> Self {
        if self.is_empty() {
            return *other;
        }
        if other.is_empty() {
            return *self;
        }
        Self::from_ltrb(
            self.x.min(other.x),
            self.y.min(other.y),
            self.right().max(other.right()),
            self.bottom().max(other.bottom()),
        )
    }

    pub fn expand_clamped(&self, pad: i32, max_w: u32, max_h: u32) -> Self {
        let left = (self.x - pad).clamp(0, max_w as i32);
        let top = (self.y - pad).clamp(0, max_h as i32);
        let right = (self.right() + pad).clamp(0, max_w as i32);
        let bottom = (self.bottom() + pad).clamp(0, max_h as i32);
        Self::from_ltrb(left, top, right, bottom)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorInfo {
    pub bounds: PhysicalRect,
    pub dpi: u32,
    pub is_primary: bool,
}

impl MonitorInfo {
    pub fn scale_factor(&self) -> f32 {
        (self.dpi.max(96) as f32) / 96.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_intersect_and_expand() {
        let a = PhysicalRect::new(10, 20, 100, 50);
        let b = PhysicalRect::new(50, 0, 100, 40);
        assert_eq!(a.intersect(&b), Some(PhysicalRect::new(50, 20, 60, 20)));
        assert_eq!(
            PhysicalRect::new(1, 2, 10, 10).expand_clamped(5, 12, 12),
            PhysicalRect::new(0, 0, 12, 12)
        );
    }
}
