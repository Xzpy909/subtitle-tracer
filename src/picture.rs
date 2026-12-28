//! Subtitles that are pictures.

/// What is on the screen from some moment on. It replaces the picture before
/// it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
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
#[non_exhaustive]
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

/// Width and height of the video, for formats that do not tell it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Size(pub u32, pub u32);

impl Default for Size {
    fn default() -> Size {
        Size(720, 576)
    }
}

/// Multiplies a color with its alpha.
pub(crate) fn premultiply([r, g, b, a]: [u8; 4]) -> [u8; 4] {
    let scale = |value: u8| ((u32::from(value) * u32::from(a) + 127) / 255) as u8;
    [scale(r), scale(g), scale(b), a]
}

/// How the colors of a video are made from brightness and color differences.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Matrix {
    /// ITU-R BT.601, for standard television.
    Television,
    /// ITU-R BT.709, for HDTV.
    Hd,
}

impl Matrix {
    /// Turns Y, Cb, Cr and alpha into RGBA.
    pub fn rgba(self, [y, cb, cr, alpha]: [u8; 4]) -> [u8; 4] {
        let (kr, kb) = match self {
            Matrix::Television => (0.299, 0.114),
            Matrix::Hd => (0.2126, 0.0722),
        };
        let kg = 1.0 - kr - kb;
        let y = (f64::from(y) - 16.0) / 219.0;
        let cb = (f64::from(cb) - 128.0) / 112.0 * (1.0 - kb);
        let cr = (f64::from(cr) - 128.0) / 112.0 * (1.0 - kr);
        let byte = |value: f64| (value * 255.0).round().clamp(0.0, 255.0) as u8;
        let g = y - (cb * kb + cr * kr) / kg;
        [byte(y + cr), byte(g), byte(y + cb), alpha]
    }
}
