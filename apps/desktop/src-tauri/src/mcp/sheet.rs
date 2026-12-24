//! A preview's contact sheet: its frames drawn side by side in one PNG, each
//! with its time under it (`docs/design/mcp-server.md` §5).
//!
//! Drawn from the layout's own geometry, which the simulator draws too: the
//! rectangles are never copied, only the few lines filling a rectangle, a disc
//! and an arch (`components/KeyboardSimulator.vue`, `keyboard/shapes.ts`). No
//! key name, no artwork.

use candeo_device::{Layout, Shape};

/// The widest a sheet gets, in pixels.
pub(crate) const MAX_WIDTH: u32 = 1200;
/// A sheet gets more columns rather than taller than this, up to
/// [`MAX_COLUMNS`]: an assistant scales a larger picture down.
const MAX_HEIGHT: u32 = 1200;
/// Past this many frames across, a key is a few pixels.
const MAX_COLUMNS: u32 = 8;
/// Frames across while they fit in the height: a key stays wide enough to see.
const COLUMNS: u32 = 3;
/// The largest a key gets: a device of a few lights needs no wider picture.
const MAX_PITCH: f32 = 40.0;
/// Around each frame.
const MARGIN: u32 = 10;

/// Between two keys, in pitch units, and a key's corner: the simulator's.
const GAP: f32 = 0.04;
const RADIUS: f32 = 0.1;
/// An arch's stroke, at most, in pitch units: the simulator's.
const ARCH_STROKE: f32 = 0.35;

type Rgb = [u8; 3];

/// Behind the frames, lighter than an unlit key so that one shows.
const GROUND: Rgb = [0x3a, 0x39, 0x46];
/// The parts of a device that light nothing.
const OUTLINE: Rgb = [0x4b, 0x4a, 0x59];
const TEXT: Rgb = [0xe8, 0xe7, 0xee];

/// The captions' characters, five rows of up to five pixels, the leftmost in
/// the highest bit. A font for twelve characters would be a dependency.
fn glyph(c: char) -> (u32, [u8; 5]) {
    match c {
        '0' => (3, [0b111, 0b101, 0b101, 0b101, 0b111]),
        '1' => (3, [0b010, 0b110, 0b010, 0b010, 0b111]),
        '2' => (3, [0b111, 0b001, 0b111, 0b100, 0b111]),
        '3' => (3, [0b111, 0b001, 0b111, 0b001, 0b111]),
        '4' => (3, [0b101, 0b101, 0b111, 0b001, 0b001]),
        '5' => (3, [0b111, 0b100, 0b111, 0b001, 0b111]),
        '6' => (3, [0b111, 0b100, 0b111, 0b101, 0b111]),
        '7' => (3, [0b111, 0b001, 0b010, 0b010, 0b010]),
        '8' => (3, [0b111, 0b101, 0b111, 0b101, 0b111]),
        '9' => (3, [0b111, 0b101, 0b111, 0b001, 0b111]),
        'm' => (5, [0b00000, 0b11110, 0b10101, 0b10101, 0b10101]),
        's' => (3, [0b000, 0b111, 0b100, 0b011, 0b111]),
        _ => (2, [0; 5]),
    }
}
/// A caption's pixel, in the picture's.
const DOT: u32 = 2;
const CAPTION: u32 = 5 * DOT + 6;

/// The colour a screen shows for what a light is sent: `onScreen` in
/// `keyboard/ledColor.ts`, which says why.
fn on_screen([r, g, b]: Rgb) -> Rgb {
    let strongest = f32::from(r.max(g).max(b));
    if strongest == 0.0 {
        return [0, 0, 0];
    }
    let scale = 255.0 * (strongest / 255.0).powf(1.0 / 2.2) / strongest;
    [r, g, b].map(|c| (f32::from(c) * scale).round() as u8)
}

/// A picture being drawn. Shapes are filled by their signed distance, in
/// pixels: an edge is one pixel of blending.
struct Canvas {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Canvas {
    fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: GROUND.repeat((width * height) as usize),
        }
    }

    fn blend(&mut self, x: u32, y: u32, colour: Rgb, share: f32) {
        let at = ((y * self.width + x) * 3) as usize;
        for (under, over) in self.pixels[at..at + 3].iter_mut().zip(colour) {
            let (from, to) = (f32::from(*under), f32::from(over));
            *under = (from + (to - from) * share).round() as u8;
        }
    }

    /// Fills where `distance` is negative, looked at in `area` only.
    fn fill(&mut self, area: Area, colour: Rgb, distance: impl Fn(f32, f32) -> f32) {
        let within = |v: f32, most: u32| (v.max(0.0) as u32).min(most);
        for y in within(area.y - 1.0, self.height)..within(area.y + area.h + 2.0, self.height) {
            for x in within(area.x - 1.0, self.width)..within(area.x + area.w + 2.0, self.width) {
                let share = 0.5 - distance(x as f32 + 0.5, y as f32 + 0.5);
                if share > 0.0 {
                    self.blend(x, y, colour, share.min(1.0));
                }
            }
        }
    }

    /// Centred on `middle`.
    fn caption(&mut self, middle: u32, top: u32, text: &str) {
        let width: u32 = text.chars().map(|c| glyph(c).0 + 1).sum::<u32>() * DOT;
        let mut x = middle.saturating_sub(width / 2);
        for c in text.chars() {
            let (wide, rows) = glyph(c);
            for (row, bits) in (0u32..).zip(rows) {
                for col in (0..wide).filter(|col| bits >> (wide - 1 - col) & 1 == 1) {
                    for (dx, dy) in (0..DOT).flat_map(|dx| (0..DOT).map(move |dy| (dx, dy))) {
                        let (px, py) = (x + col * DOT + dx, top + row * DOT + dy);
                        if px < self.width && py < self.height {
                            self.blend(px, py, TEXT, 1.0);
                        }
                    }
                }
            }
            x += (wide + 1) * DOT;
        }
    }

    fn png(&self) -> Result<Vec<u8>, png::EncodingError> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&self.pixels)?;
        writer.finish()?;
        Ok(out)
    }
}

/// A rectangle, in pixels.
#[derive(Clone, Copy)]
struct Area {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

/// How far a point is outside a rounded rectangle, negative inside.
fn rounded(area: Area, r: f32, x: f32, y: f32) -> f32 {
    let r = r.min(area.w / 2.0).min(area.h / 2.0);
    let qx = (x - area.x - area.w / 2.0).abs() - area.w / 2.0 + r;
    let qy = (y - area.y - area.h / 2.0).abs() - area.h / 2.0 + r;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

/// How far, near enough, a point is outside the ellipse inscribed in `area`.
fn ellipse(area: Area, x: f32, y: f32) -> f32 {
    let (rx, ry) = (area.w / 2.0, area.h / 2.0);
    let (dx, dy) = ((x - area.x - rx) / rx, (y - area.y - ry) / ry);
    (dx.hypot(dy) - 1.0) * rx.min(ry)
}

/// How far a point is outside half a rounded ring in `area`, `t` thick: the
/// upper half, open at the bottom, or the lower one.
fn arch(area: Area, t: f32, up: bool, x: f32, y: f32) -> f32 {
    // The lower half is the upper one upside down.
    let y = if up { y } else { 2.0 * area.y + area.h - y };
    let w = area.w - t;
    let r = (area.h - t / 2.0).min(w / 2.0).max(0.0);
    // Its middle line goes down past the opening, which cuts it.
    let line = Area {
        x: area.x + t / 2.0,
        y: area.y + t / 2.0,
        w,
        h: area.h + 2.0 * r + t,
    };
    (rounded(line, r, x, y).abs() - t / 2.0).max(y - area.y - area.h)
}

/// The size a layout takes, in pitch units.
fn extent(layout: &Layout) -> (f32, f32) {
    let keys = layout.keys.iter().map(|k| (k.x + k.w, k.y + k.h));
    let parts = layout.outline.iter().map(|o| (o.x + o.w, o.y + o.h));
    keys.chain(parts)
        .fold((1.0, 1.0), |(w, h), (x, y)| (w.max(x), h.max(y)))
}

/// One frame's place and scale on the sheet.
fn cell(layout: &Layout, columns: u32) -> (f32, u32, u32) {
    let (w, h) = extent(layout);
    let pitch = ((MAX_WIDTH / columns - 2 * MARGIN) as f32 / w).min(MAX_PITCH);
    let wide = (w * pitch).ceil() as u32 + 2 * MARGIN;
    let high = (h * pitch).ceil() as u32 + 2 * MARGIN + CAPTION;
    (pitch, wide.min(MAX_WIDTH / columns), high)
}

/// Draws `frames`, each its time in ms and its raw bytes, left to right then
/// down. `None` without a frame.
pub(crate) fn draw(
    layout: &Layout,
    frames: &[(u32, Vec<u8>)],
) -> Result<Option<Vec<u8>>, png::EncodingError> {
    let count = frames.len() as u32;
    if count == 0 {
        return Ok(None);
    }
    let mut columns = count.min(COLUMNS);
    while columns < count.min(MAX_COLUMNS)
        && cell(layout, columns).2 * count.div_ceil(columns) > MAX_HEIGHT
    {
        columns += 1;
    }
    let (pitch, wide, high) = cell(layout, columns);
    let mut canvas = Canvas::new(wide * columns, high * count.div_ceil(columns));
    for (i, (time, bytes)) in (0u32..).zip(frames) {
        let (left, top) = (i % columns * wide, i / columns * high);
        let area = |x: f32, y: f32, w: f32, h: f32| Area {
            x: (left + MARGIN) as f32 + x * pitch,
            y: (top + MARGIN) as f32 + y * pitch,
            w: w * pitch,
            h: h * pitch,
        };
        for part in layout.outline {
            let area = area(part.x, part.y, part.w, part.h);
            canvas.fill(area, OUTLINE, |x, y| rounded(area, part.r * pitch, x, y));
        }
        for key in layout.keys {
            let from = usize::from(key.index) * 3;
            let sent = bytes
                .get(from..from + 3)
                .map_or([0; 3], |c| [c[0], c[1], c[2]]);
            let colour = on_screen(sent);
            let whole = area(key.x, key.y, key.w, key.h);
            match key.shape {
                Shape::Rect => {
                    let cap = area(
                        key.x + GAP / 2.0,
                        key.y + GAP / 2.0,
                        key.w - GAP,
                        key.h - GAP,
                    );
                    canvas.fill(cap, colour, |x, y| rounded(cap, RADIUS * pitch, x, y));
                }
                Shape::Disc => canvas.fill(whole, colour, |x, y| ellipse(whole, x, y)),
                Shape::ArchUp | Shape::ArchDown => {
                    let stroke = ARCH_STROKE.min(key.h * 0.6) * pitch;
                    let up = key.shape == Shape::ArchUp;
                    canvas.fill(whole, colour, |x, y| arch(whole, stroke, up, x, y));
                }
            }
        }
        canvas.caption(left + wide / 2, top + high - CAPTION, &format!("{time} ms"));
    }
    canvas.png().map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Picture {
        width: u32,
        height: u32,
        pixels: Vec<u8>,
    }

    impl Picture {
        fn at(&self, x: f32, y: f32) -> Rgb {
            let at = ((y as u32 * self.width + x as u32) * 3) as usize;
            self.pixels[at..at + 3].try_into().unwrap()
        }
    }

    fn drawn(layout: &Layout, frames: &[(u32, Vec<u8>)]) -> Picture {
        let png = draw(layout, frames).unwrap().expect("a picture");
        let mut reader = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        Picture {
            width: info.width,
            height: info.height,
            pixels,
        }
    }

    fn one_lit(layout: &Layout, index: u16) -> Vec<u8> {
        let mut bytes = vec![0; layout.led_count() * 3];
        bytes[usize::from(index) * 3] = 255;
        bytes
    }

    /// Each key is drawn where the layout puts it, in the frame it was lit in:
    /// a picture mixing two frames or two keys would mislead whoever looks.
    #[test]
    fn a_lit_key_shows_in_its_place_and_its_frame() {
        let layout = crate::default_layout();
        let last = layout.keys.last().unwrap();
        let picture = drawn(
            layout,
            &[
                (0, vec![0; layout.led_count() * 3]),
                (250, one_lit(layout, last.index)),
            ],
        );
        let (pitch, wide, _) = cell(layout, 2);
        let middle = |k: &candeo_device::Key, frame: u32| {
            (
                (frame * wide + MARGIN) as f32 + (k.x + k.w / 2.0) * pitch,
                MARGIN as f32 + (k.y + k.h / 2.0) * pitch,
            )
        };
        let (x, y) = middle(last, 1);
        assert_eq!(picture.at(x, y), [255, 0, 0]);
        let (x, y) = middle(last, 0);
        assert_eq!(picture.at(x, y), [0, 0, 0], "unlit in the first frame");
        let (x, y) = middle(&layout.keys[0], 1);
        assert_eq!(picture.at(x, y), [0, 0, 0], "another key");
        assert_eq!(picture.at(1.0, 1.0), GROUND);
    }

    /// Every known layout, at one frame and at the most there may be.
    #[test]
    fn no_sheet_is_wider_than_the_limit() {
        for layout in crate::layouts() {
            for count in [1u32, 2, 5, 120] {
                let frame = vec![9; layout.led_count() * 3];
                let frames: Vec<_> = (0..count).map(|i| (i * 500, frame.clone())).collect();
                let picture = drawn(layout, &frames);
                assert!(
                    picture.width <= MAX_WIDTH,
                    "{}: {}",
                    layout.name,
                    picture.width
                );
                assert!(picture.height > 0);
            }
        }
        assert!(draw(crate::default_layout(), &[]).unwrap().is_none());
    }

    /// An arch is open on one side and empty in the middle; a disc leaves its
    /// corners.
    #[test]
    fn shapes_are_filled_as_the_simulator_draws_them() {
        let area = Area {
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 50.0,
        };
        let inside = |d: f32| d < 0.0;
        assert!(inside(arch(area, 10.0, true, 50.0, 5.0)), "the crown");
        assert!(inside(arch(area, 10.0, true, 5.0, 48.0)), "a leg");
        assert!(!inside(arch(area, 10.0, true, 50.0, 45.0)), "the middle");
        assert!(!inside(arch(area, 10.0, true, 5.0, 52.0)), "past the edge");
        assert!(!inside(arch(area, 10.0, true, 2.0, 2.0)), "the corner");
        assert!(inside(arch(area, 10.0, false, 50.0, 45.0)), "upside down");
        assert!(!inside(arch(area, 10.0, false, 50.0, 5.0)));
        assert!(inside(ellipse(area, 50.0, 25.0)));
        assert!(!inside(ellipse(area, 5.0, 5.0)));
    }

    /// The values `ledColor.test.ts` checks.
    #[test]
    fn a_light_is_shown_as_the_simulator_shows_it() {
        assert_eq!(on_screen([6, 12, 28]), [20, 40, 93]);
        assert_eq!(on_screen([255, 96, 0]), [255, 96, 0]);
        assert_eq!(on_screen([0, 0, 0]), [0, 0, 0]);
    }
}
