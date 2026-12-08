//! The picture fitted into the window, centred, and points moved between window and picture pixels.

use iced::Size;

use crate::shapes::{Area, Point};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    pub scale: f32,
    pub left: f32,
    pub top: f32,
}

impl Fit {
    /// The largest scale that shows all of `picture` in `bounds`.
    pub fn new(picture: Size, bounds: Size) -> Self {
        let scale = if picture.width > 0.0 && picture.height > 0.0 {
            (bounds.width / picture.width).min(bounds.height / picture.height)
        } else {
            1.0
        };
        Self {
            scale,
            left: (bounds.width - picture.width * scale) / 2.0,
            top: (bounds.height - picture.height * scale) / 2.0,
        }
    }

    pub fn to_picture(self, point: iced::Point) -> Point {
        Point {
            x: (point.x - self.left) / self.scale,
            y: (point.y - self.top) / self.scale,
        }
    }

    pub fn to_screen(self, point: Point) -> iced::Point {
        iced::Point::new(self.left + point.x * self.scale, self.top + point.y * self.scale)
    }

    pub fn area(self, area: Area) -> iced::Rectangle {
        iced::Rectangle {
            x: self.left + area.x * self.scale,
            y: self.top + area.y * self.scale,
            width: area.width * self.scale,
            height: area.height * self.scale,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_picture_fills_the_width_and_is_centred() {
        let fit = Fit::new(Size::new(200.0, 100.0), Size::new(100.0, 100.0));
        assert_eq!(
            fit,
            Fit {
                scale: 0.5,
                left: 0.0,
                top: 25.0
            }
        );
    }

    #[test]
    fn points_go_there_and_back() {
        let fit = Fit::new(Size::new(400.0, 300.0), Size::new(1000.0, 500.0));
        let picture = fit.to_picture(iced::Point::new(600.0, 200.0));
        let back = fit.to_screen(picture);
        assert!((back.x - 600.0).abs() < 0.001 && (back.y - 200.0).abs() < 0.001);
    }
}
