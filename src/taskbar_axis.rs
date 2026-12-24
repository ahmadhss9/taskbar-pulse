use windows_sys::Win32::Foundation::{POINT, RECT};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
}

impl Axis {
    pub fn of(rect: RECT) -> Self {
        if rect.right - rect.left >= rect.bottom - rect.top {
            Self::Horizontal
        } else {
            Self::Vertical
        }
    }

    pub fn along(self, point: POINT) -> i32 {
        match self {
            Self::Horizontal => point.x,
            Self::Vertical => point.y,
        }
    }

    pub fn span(self, rect: RECT) -> (i32, i32) {
        match self {
            Self::Horizontal => (rect.left, rect.right),
            Self::Vertical => (rect.top, rect.bottom),
        }
    }

    pub fn across(self, rect: RECT) -> (i32, i32) {
        match self {
            Self::Horizontal => (rect.top, rect.bottom),
            Self::Vertical => (rect.left, rect.right),
        }
    }

    pub fn point(self, along: i32, across: i32) -> POINT {
        match self {
            Self::Horizontal => POINT {
                x: along,
                y: across,
            },
            Self::Vertical => POINT {
                x: across,
                y: along,
            },
        }
    }

    pub fn rect(self, along: i32, across: i32, length: i32, thickness: i32) -> RECT {
        let start = self.point(along, across);
        let end = self.point(along + length, across + thickness);
        RECT {
            left: start.x,
            top: start.y,
            right: end.x,
            bottom: end.y,
        }
    }
}
