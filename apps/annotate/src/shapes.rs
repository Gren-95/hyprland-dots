//! What is drawn on a screenshot, in the picture's own pixels, and the undo history.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// A rectangle with its corner at top left and a size that is never negative.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Area {
    /// The rectangle with corners `a` and `b`, whichever way it was dragged.
    pub fn between(a: Point, b: Point) -> Self {
        Self {
            x: a.x.min(b.x),
            y: a.y.min(b.y),
            width: (a.x - b.x).abs(),
            height: (a.y - b.y).abs(),
        }
    }

    /// The part inside a `width` x `height` picture.
    pub fn clamped(self, width: u32, height: u32) -> Self {
        let left = self.x.clamp(0.0, width as f32);
        let top = self.y.clamp(0.0, height as f32);
        let right = (self.x + self.width).clamp(0.0, width as f32);
        let bottom = (self.y + self.height).clamp(0.0, height as f32);
        Self {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

const fn hex(rgb: u32) -> Color {
    Color {
        r: (rgb >> 16) as u8,
        g: (rgb >> 8) as u8,
        b: rgb as u8,
    }
}

// The shell's colours (Theme.qml), plus white and black for text on any background.
pub const RED: Color = hex(0xff4d5e);
pub const ORANGE: Color = hex(0xff7a1a);
pub const YELLOW: Color = hex(0xffc531);
pub const GREEN: Color = hex(0x2ee59d);
pub const BLUE: Color = hex(0x4c9aff);
pub const PURPLE: Color = hex(0xb57bff);
pub const WHITE: Color = hex(0xffffff);
pub const BLACK: Color = hex(0x000000);
pub const PALETTE: [Color; 8] = [RED, ORANGE, YELLOW, GREEN, BLUE, PURPLE, WHITE, BLACK];

/// Smallest drag, in picture pixels, that makes a box, blur or crop.
const MIN_SIZE: f32 = 3.0;

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Arrow {
        from: Point,
        to: Point,
        color: Color,
        width: f32,
    },
    Box {
        area: Area,
        color: Color,
        width: f32,
    },
    Pen {
        points: Vec<Point>,
        color: Color,
        width: f32,
    },
    Text {
        at: Point,
        text: String,
        color: Color,
        size: f32,
    },
    Blur {
        area: Area,
    },
}

impl Shape {
    /// False for a click without a drag and for empty text, which are not kept.
    pub fn is_visible(&self) -> bool {
        match self {
            Shape::Arrow { from, to, .. } => (to.x - from.x).hypot(to.y - from.y) >= MIN_SIZE,
            Shape::Box { area, .. } | Shape::Blur { area } => area.width >= MIN_SIZE && area.height >= MIN_SIZE,
            Shape::Pen { points, .. } => points.len() >= 2,
            Shape::Text { text, .. } => !text.trim().is_empty(),
        }
    }
}

/// The two back corners of an arrow head of length `size` at `to`.
pub fn arrow_head(from: Point, to: Point, size: f32) -> (Point, Point) {
    const SPREAD: f32 = 0.45;
    let angle = (to.y - from.y).atan2(to.x - from.x);
    let corner = |turn: f32| Point {
        x: to.x - size * (angle + turn).cos(),
        y: to.y - size * (angle + turn).sin(),
    };
    (corner(SPREAD), corner(-SPREAD))
}

#[derive(Debug, Clone, PartialEq)]
enum Edit {
    Add(Shape),
    Crop(Option<Area>),
}

/// The edits in order; those past `done` were undone and come back with redo.
#[derive(Debug, Default)]
pub struct Drawing {
    edits: Vec<Edit>,
    done: usize,
}

impl Drawing {
    fn record(&mut self, edit: Edit) {
        self.edits.truncate(self.done);
        self.edits.push(edit);
        self.done = self.edits.len();
    }

    pub fn push(&mut self, shape: Shape) {
        self.record(Edit::Add(shape));
    }

    pub fn set_crop(&mut self, crop: Option<Area>) {
        self.record(Edit::Crop(crop));
    }

    pub fn undo(&mut self) -> bool {
        let can = self.done > 0;
        self.done -= usize::from(can);
        can
    }

    pub fn redo(&mut self) -> bool {
        let can = self.done < self.edits.len();
        self.done += usize::from(can);
        can
    }

    pub fn shapes(&self) -> Vec<&Shape> {
        (self.edits[..self.done].iter())
            .filter_map(|edit| match edit {
                Edit::Add(shape) => Some(shape),
                Edit::Crop(_) => None,
            })
            .collect()
    }

    pub fn crop(&self) -> Option<Area> {
        self.edits[..self.done].iter().rev().find_map(|edit| match edit {
            Edit::Crop(crop) => Some(*crop),
            Edit::Add(_) => None,
        })?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f32, y: f32) -> Point {
        Point { x, y }
    }

    fn area(x: f32, y: f32, width: f32, height: f32) -> Area {
        Area { x, y, width, height }
    }

    #[test]
    fn a_box_from_any_corner_is_the_same_box() {
        assert_eq!(
            Area::between(point(10.0, 40.0), point(30.0, 20.0)),
            area(10.0, 20.0, 20.0, 20.0)
        );
    }

    #[test]
    fn an_area_is_clamped_to_the_picture() {
        let a = Area::between(point(-5.0, 90.0), point(50.0, 120.0)).clamped(100, 100);
        assert_eq!(a, area(0.0, 90.0, 50.0, 10.0));
    }

    #[test]
    fn the_arrow_head_points_back_from_the_tip() {
        let (left, right) = arrow_head(point(0.0, 0.0), point(100.0, 0.0), 20.0);
        assert!(left.x < 100.0 && right.x < 100.0);
        assert!((left.y + right.y).abs() < 0.001);
        assert!(left.y != 0.0);
    }

    #[test]
    fn undo_and_redo_walk_the_history() {
        let mut doc = Drawing::default();
        doc.push(Shape::Box {
            area: area(0.0, 0.0, 5.0, 5.0),
            color: RED,
            width: 4.0,
        });
        doc.push(Shape::Blur {
            area: area(0.0, 0.0, 5.0, 5.0),
        });
        assert_eq!(doc.shapes().len(), 2);
        assert!(doc.undo());
        assert_eq!(doc.shapes().len(), 1);
        assert!(doc.redo());
        assert_eq!(doc.shapes().len(), 2);
        assert!(!doc.redo());
    }

    #[test]
    fn a_new_shape_drops_what_could_be_redone() {
        let mut doc = Drawing::default();
        doc.push(Shape::Blur {
            area: area(0.0, 0.0, 5.0, 5.0),
        });
        doc.undo();
        doc.push(Shape::Blur {
            area: area(1.0, 1.0, 5.0, 5.0),
        });
        assert!(!doc.redo());
    }

    #[test]
    fn crop_is_undone_like_a_shape() {
        let mut doc = Drawing::default();
        doc.set_crop(Some(area(0.0, 0.0, 5.0, 5.0)));
        assert!(doc.crop().is_some());
        doc.undo();
        assert!(doc.crop().is_none());
    }

    #[test]
    fn tiny_drags_are_not_shapes() {
        assert!(
            !Shape::Box {
                area: area(0.0, 0.0, 1.0, 1.0),
                color: RED,
                width: 4.0
            }
            .is_visible()
        );
        assert!(
            Shape::Arrow {
                from: point(0.0, 0.0),
                to: point(10.0, 0.0),
                color: RED,
                width: 4.0
            }
            .is_visible()
        );
        assert!(
            !Shape::Text {
                at: point(0.0, 0.0),
                text: "  ".into(),
                color: RED,
                size: 20.0
            }
            .is_visible()
        );
    }
}
