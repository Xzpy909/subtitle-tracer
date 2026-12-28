//! Subtitles that are pictures.

/// What is on the screen from some moment on. It replaces the picture before
/// it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picture {
    /// When it appears, in nanoseconds.
    pub start: i64,
    /// When it disappears, in nanoseconds. Without this, it stays until the next
    /// one, which can be empty.
    pub end: Option<i64>,
    /// Width of the video that the positions are meant for.
    pub width: u32,
    /// Height of the video that the positions are meant for.
    pub height: u32,
    /// What to draw. Empty if everything disappears.
    pub parts: Vec<Part>,
}

/// A rectangle of a [`Picture`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Part {
    /// Distance from the left.
    pub x: u32,
    /// Distance from the top.
    pub y: u32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Red, green, blue and alpha of each pixel, row by row from the top. The
    /// colors are premultiplied with alpha, and alpha 255 is opaque.
    pub pixels: Vec<u8>,
    /// Whether it is to be shown even if subtitles are off.
    pub is_forced: bool,
}

/// Multiplies a color with its alpha.
pub(crate) fn premultiply([r, g, b, a]: [u8; 4]) -> [u8; 4] {
    let scale = |value: u8| ((u32::from(value) * u32::from(a) + 127) / 255) as u8;
    [scale(r), scale(g), scale(b), a]
}
