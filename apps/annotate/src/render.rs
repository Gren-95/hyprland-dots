//! Draws the shapes into the picture: the saved and copied PNG, and the preview the window shows, which is the same
//! picture without the crop.

use std::path::Path;

use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, SwashCache, Weight};
use tiny_skia::{
    FillRule, IntRect, IntSize, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PremultipliedColorU8, Rect, Stroke,
    Transform,
};

use crate::shapes::{Area, Color, Drawing, Point, Shape, arrow_head};

/// The text tool's font: the shell's interface font, bold so that it reads on any screenshot.
pub const TEXT_FAMILY: &str = "Adwaita Sans";
/// How far a blur spreads each pixel, in picture pixels; three passes make it smooth.
const BLUR_RADIUS: usize = 12;
const BLUR_PASSES: usize = 3;
/// Text shadow: offset as a share of the text size, and its opacity.
const SHADOW_OFFSET: f32 = 0.06;
const SHADOW_ALPHA: u8 = 150;

/// An RGBA picture.
#[derive(Clone)]
pub struct Picture(Pixmap);

impl Picture {
    #[cfg(test)]
    pub fn filled(width: u32, height: u32, [r, g, b, a]: [u8; 4]) -> Self {
        let mut pixmap = Pixmap::new(width.max(1), height.max(1)).expect("a picture of at least 1x1");
        pixmap.fill(tiny_skia::Color::from_rgba8(r, g, b, a));
        Self(pixmap)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let rgba = image::load_from_memory(bytes)
            .map_err(|error| error.to_string())?
            .to_rgba8();
        let size = IntSize::from_wh(rgba.width(), rgba.height()).ok_or("the picture is empty")?;
        let mut data = rgba.into_raw();
        for pixel in data.as_chunks_mut::<4>().0 {
            let alpha = u16::from(pixel[3]);
            for channel in &mut pixel[..3] {
                *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
            }
        }
        Pixmap::from_vec(data, size)
            .map(Self)
            .ok_or_else(|| "the picture has no pixels".to_owned())
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|error| format!("Could not open {}: {error}", path.display()))?;
        Self::decode(&bytes).map_err(|error| format!("Could not read {}: {error}", path.display()))
    }

    pub fn width(&self) -> u32 {
        self.0.width()
    }

    pub fn height(&self) -> u32 {
        self.0.height()
    }

    /// The pixel at (x, y), not premultiplied.
    #[cfg(test)]
    pub fn get(&self, x: u32, y: u32) -> [u8; 4] {
        let color = self.0.pixel(x, y).expect("a pixel inside the picture").demultiply();
        [color.red(), color.green(), color.blue(), color.alpha()]
    }

    #[cfg(test)]
    pub fn set(&mut self, x: u32, y: u32, [r, g, b, a]: [u8; 4]) {
        let width = self.width();
        let pixel = tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
        self.0.pixels_mut()[(y * width + x) as usize] = pixel;
    }

    /// The pixels as RGBA bytes, not premultiplied, for the window.
    pub fn rgba(&self) -> Vec<u8> {
        self.0
            .pixels()
            .iter()
            .flat_map(|pixel| {
                let color = pixel.demultiply();
                [color.red(), color.green(), color.blue(), color.alpha()]
            })
            .collect()
    }

    pub fn png(&self) -> Result<Vec<u8>, String> {
        self.0.encode_png().map_err(|error| error.to_string())
    }
}

/// The fonts, loaded once: finding the system's fonts takes a moment.
pub struct Fonts {
    system: FontSystem,
    cache: SwashCache,
}

impl Fonts {
    pub fn new() -> Self {
        Self {
            system: FontSystem::new(),
            cache: SwashCache::new(),
        }
    }
}

fn paint(color: Color, alpha: u8) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(color.r, color.g, color.b, alpha);
    paint.anti_alias = true;
    paint
}

fn stroke(width: f32) -> Stroke {
    Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    }
}

fn line(pixmap: &mut Pixmap, points: &[Point], color: Color, width: f32) {
    let mut path = PathBuilder::new();
    let Some((first, rest)) = points.split_first() else {
        return;
    };
    path.move_to(first.x, first.y);
    for point in rest {
        path.line_to(point.x, point.y);
    }
    if let Some(path) = path.finish() {
        pixmap.stroke_path(&path, &paint(color, 255), &stroke(width), Transform::identity(), None);
    }
}

/// Arrow head length for a line `width` wide.
pub fn head_size(width: f32) -> f32 {
    (width * 4.0).max(14.0)
}

fn arrow(pixmap: &mut Pixmap, from: Point, to: Point, color: Color, width: f32) {
    let size = head_size(width);
    let (left, right) = arrow_head(from, to, size);
    // The shaft stops inside the head, so its round end does not show past the tip.
    let back = Point {
        x: (left.x + right.x) / 2.0,
        y: (left.y + right.y) / 2.0,
    };
    line(pixmap, &[from, back], color, width);
    let mut head = PathBuilder::new();
    head.move_to(to.x, to.y);
    head.line_to(left.x, left.y);
    head.line_to(right.x, right.y);
    head.close();
    if let Some(head) = head.finish() {
        pixmap.fill_path(
            &head,
            &paint(color, 255),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn rectangle(pixmap: &mut Pixmap, area: Area, color: Color, width: f32) {
    if let Some(rect) = Rect::from_xywh(area.x, area.y, area.width, area.height) {
        let path = PathBuilder::from_rect(rect);
        let mut outline = stroke(width);
        outline.line_cap = LineCap::Square;
        outline.line_join = LineJoin::Miter;
        pixmap.stroke_path(&path, &paint(color, 255), &outline, Transform::identity(), None);
    }
}

fn add(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]]
}

fn sub(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2], a[3] - b[3]]
}

/// A box blur of one row or column, with the edge pixels repeated past its ends.
fn blur_line(line: &mut [[f32; 4]], radius: usize, copy: &mut Vec<[f32; 4]>) {
    let n = line.len() as isize;
    copy.clear();
    copy.extend_from_slice(line);
    let at = |i: isize| copy[i.clamp(0, n - 1) as usize];
    let reach = radius as isize;
    let mut sum = (-reach..=reach).fold([0.0; 4], |sum, i| add(sum, at(i)));
    let count = (2 * radius + 1) as f32;
    for i in 0..n {
        line[i as usize] = sum.map(|channel| channel / count);
        sum = add(sub(sum, at(i - reach)), at(i + reach + 1));
    }
}

fn blur(pixmap: &mut Pixmap, area: Area) {
    let (width, height) = (pixmap.width(), pixmap.height());
    let area = area.clamped(width, height);
    let left = area.x.floor() as usize;
    let top = area.y.floor() as usize;
    let right = ((area.x + area.width).ceil() as usize).min(width as usize);
    let bottom = ((area.y + area.height).ceil() as usize).min(height as usize);
    let (w, h) = (right.saturating_sub(left), bottom.saturating_sub(top));
    if w < 2 || h < 2 {
        return;
    }
    let stride = width as usize;
    let pixels = pixmap.pixels_mut();
    let mut region: Vec<[f32; 4]> = (top..bottom)
        .flat_map(|y| (left..right).map(move |x| (x, y)))
        .map(|(x, y)| {
            let p = pixels[y * stride + x];
            [p.red(), p.green(), p.blue(), p.alpha()].map(f32::from)
        })
        .collect();
    let mut copy = Vec::new();
    let mut column = vec![[0.0; 4]; h];
    for _ in 0..BLUR_PASSES {
        for row in region.chunks_exact_mut(w) {
            blur_line(row, BLUR_RADIUS, &mut copy);
        }
        for x in 0..w {
            for (y, cell) in column.iter_mut().enumerate() {
                *cell = region[y * w + x];
            }
            blur_line(&mut column, BLUR_RADIUS, &mut copy);
            for (y, cell) in column.iter().enumerate() {
                region[y * w + x] = *cell;
            }
        }
    }
    for (i, [r, g, b, a]) in region.into_iter().enumerate() {
        let channel = |value: f32| value.round().clamp(0.0, 255.0) as u8;
        let alpha = channel(a);
        let premultiplied = |value: f32| channel(value).min(alpha);
        if let Some(pixel) =
            PremultipliedColorU8::from_rgba(premultiplied(r), premultiplied(g), premultiplied(b), alpha)
        {
            pixels[(top + i / w) * stride + left + i % w] = pixel;
        }
    }
}

fn text(pixmap: &mut Pixmap, fonts: &mut Fonts, at: Point, content: &str, color: Color, size: f32) {
    let mut buffer = Buffer::new(&mut fonts.system, Metrics::new(size, size * 1.2));
    buffer.set_size(&mut fonts.system, None, None);
    let attrs = Attrs::new().family(Family::Name(TEXT_FAMILY)).weight(Weight::BOLD);
    buffer.set_text(&mut fonts.system, content, &attrs, Shaping::Advanced, None);
    buffer.shape_until_scroll(&mut fonts.system, false);
    let shadow = (size * SHADOW_OFFSET).max(1.0);
    let layers = [(shadow, Color { r: 0, g: 0, b: 0 }, SHADOW_ALPHA), (0.0, color, 255)];
    for (offset, ink, opacity) in layers {
        let base = cosmic_text::Color::rgb(ink.r, ink.g, ink.b);
        buffer.draw(&mut fonts.system, &mut fonts.cache, base, |x, y, w, h, glyph| {
            let alpha = (u16::from(glyph.a()) * u16::from(opacity) / 255) as u8;
            let rect = Rect::from_xywh(at.x + offset + x as f32, at.y + offset + y as f32, w as f32, h as f32);
            if let (true, Some(rect)) = (alpha > 0, rect) {
                pixmap.fill_rect(rect, &paint(ink, alpha), Transform::identity(), None);
            }
        });
    }
}

/// The drawing on `base`, in drawing order (a blur also blurs what was drawn before it); cut to the crop when `crop`.
pub fn render(base: &Picture, drawing: &Drawing, fonts: &mut Fonts, crop: bool) -> Picture {
    let mut pixmap = base.0.clone();
    for shape in drawing.shapes() {
        match shape {
            Shape::Arrow { from, to, color, width } => arrow(&mut pixmap, *from, *to, *color, *width),
            Shape::Box { area, color, width } => rectangle(&mut pixmap, *area, *color, *width),
            Shape::Pen { points, color, width } => line(&mut pixmap, points, *color, *width),
            Shape::Text {
                at,
                text: content,
                color,
                size,
            } => text(&mut pixmap, fonts, *at, content, *color, *size),
            Shape::Blur { area } => blur(&mut pixmap, *area),
        }
    }
    let cut = drawing
        .crop()
        .filter(|_| crop)
        .map(|area| area.clamped(pixmap.width(), pixmap.height()))
        .and_then(|area| IntRect::from_xywh(area.x as i32, area.y as i32, area.width as u32, area.height as u32))
        .and_then(|rect| pixmap.clone_rect(rect));
    Picture(cut.unwrap_or(pixmap))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes::{Area, Drawing, Point, RED, Shape, WHITE};

    fn grey(width: u32, height: u32) -> Picture {
        Picture::filled(width, height, [128, 128, 128, 255])
    }

    fn checker(width: u32, height: u32) -> Picture {
        let mut picture = grey(width, height);
        for y in 0..height {
            for x in 0..width {
                let v = if (x / 2 + y / 2) % 2 == 0 { 0 } else { 255 };
                picture.set(x, y, [v, v, v, 255]);
            }
        }
        picture
    }

    #[test]
    fn an_arrow_is_drawn_in_its_colour() {
        let mut drawing = Drawing::default();
        drawing.push(Shape::Arrow {
            from: Point { x: 10.0, y: 50.0 },
            to: Point { x: 90.0, y: 50.0 },
            color: RED,
            width: 6.0,
        });
        let out = render(&grey(100, 100), &drawing, &mut Fonts::new(), true);
        assert_eq!(out.get(50, 50), [RED.r, RED.g, RED.b, 255]);
        assert_eq!(out.get(50, 10), [128, 128, 128, 255]);
    }

    #[test]
    fn blur_changes_only_its_area() {
        let mut drawing = Drawing::default();
        drawing.push(Shape::Blur {
            area: Area {
                x: 0.0,
                y: 0.0,
                width: 40.0,
                height: 40.0,
            },
        });
        let before = checker(80, 80);
        let out = render(&before, &drawing, &mut Fonts::new(), true);
        assert_ne!(out.get(20, 20), before.get(20, 20));
        assert_eq!(out.get(70, 70), before.get(70, 70));
        let [r, ..] = out.get(20, 20);
        assert!((60..=200).contains(&r), "blurred to grey, got {r}");
    }

    #[test]
    fn crop_cuts_the_picture() {
        let mut drawing = Drawing::default();
        drawing.set_crop(Some(Area {
            x: 10.0,
            y: 20.0,
            width: 30.0,
            height: 15.0,
        }));
        let out = render(&grey(100, 100), &drawing, &mut Fonts::new(), true);
        assert_eq!((out.width(), out.height()), (30, 15));
        let uncropped = render(&grey(100, 100), &drawing, &mut Fonts::new(), false);
        assert_eq!((uncropped.width(), uncropped.height()), (100, 100));
    }

    #[test]
    fn text_puts_its_colour_on_the_picture() {
        let mut drawing = Drawing::default();
        drawing.push(Shape::Text {
            at: Point { x: 5.0, y: 5.0 },
            text: "HELLO".into(),
            color: WHITE,
            size: 30.0,
        });
        let out = render(&grey(200, 60), &drawing, &mut Fonts::new(), true);
        let white = (0..200)
            .flat_map(|x| (0..60).map(move |y| (x, y)))
            .filter(|&(x, y)| out.get(x, y) == [255, 255, 255, 255])
            .count();
        assert!(white > 20, "white pixels: {white}");
    }

    #[test]
    fn png_round_trips() {
        let picture = checker(16, 8);
        let decoded = Picture::decode(&picture.png().unwrap()).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (16, 8));
        assert_eq!(decoded.get(3, 1), picture.get(3, 1));
    }
}
