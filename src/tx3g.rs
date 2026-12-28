//! The timed text of MP4 files (3GPP TS 26.245).

use crate::bytes::Bytes;
use crate::cue::{Align, Cue, Edge, Look, Place, Writing, push, trim};
use crate::encoding::decode_packet;
use crate::{Color, Error, Result};

const ALL_FORCED: u32 = 0x8000_0000;
const VERTICAL: u32 = 0x0002_0000;
const FILL_REGION: u32 = 0x0004_0000;

#[derive(Debug, Default)]
pub(crate) struct Decoder {
    flags: u32,
    align: Align,
    edge: Edge,
    background: Option<Color>,
    area: Area,
    style: Style,
    fonts: Vec<(u16, String)>,
    /// Size of the track.
    size: Option<(f64, f64)>,
}

/// A rectangle in pixels of the track.
#[derive(Clone, Copy, Debug, Default)]
struct Area {
    top: i16,
    left: i16,
    bottom: i16,
    right: i16,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Style {
    font: u16,
    face: u8,
    size: u8,
    color: Option<Color>,
}

impl Area {
    fn read(data: &mut Bytes) -> Result<Area> {
        Ok(Area {
            top: data.i16()?,
            left: data.i16()?,
            bottom: data.i16()?,
            right: data.i16()?,
        })
    }
}

impl Style {
    /// Reads a style with the characters that it is for.
    fn read(data: &mut Bytes) -> Result<(usize, usize, Style)> {
        let (start, end) = (data.u16()?.into(), data.u16()?.into());
        let style = Style {
            font: data.u16()?,
            face: data.u8()?,
            size: data.u8()?,
            color: Some(Color::from_rgba(data.array()?)),
        };
        Ok((start, end, style))
    }
}

impl Decoder {
    pub fn new(config: &[u8]) -> Decoder {
        let mut decoder = Decoder::default();
        // What was read before the damage stays.
        let _ = decoder.configure(Bytes(config));
        decoder
    }

    pub fn set_size(&mut self, width: u32, height: u32) {
        let is_known = width > 0 && height > 0;
        self.size = is_known.then(|| (width.into(), height.into()));
    }

    fn configure(&mut self, mut data: Bytes) -> Result<()> {
        self.flags = data.u32()?;
        let [horizontal, vertical] = data.array()?;
        self.align = match horizontal {
            0 => Align::Left,
            255 => Align::Right,
            _ => Align::Center,
        };
        self.edge = match vertical {
            0 => Edge::Top,
            1 => Edge::Middle,
            _ => Edge::Bottom,
        };
        let background = Color::from_rgba(data.array()?);
        // FFmpeg and others write opaque black in every file without meaning it,
        // and players do not show it.
        let is_usual = background == Color::rgb(0, 0, 0) && self.flags & FILL_REGION == 0;
        self.background = Some(background).filter(|color| color.a > 0 && !is_usual);
        self.area = Area::read(&mut data)?;
        self.style = Style::read(&mut data)?.2;
        while let Some((kind, mut contents)) = data.mp4_box() {
            if &kind == b"ftab" {
                for _ in 0..contents.u16()? {
                    let id = contents.u16()?;
                    let length = contents.u8()?;
                    let name = decode_packet(contents.take(length.into())?);
                    self.fonts.push((id, name));
                }
            }
        }
        Ok(())
    }

    pub fn decode(&self, data: &[u8], cues: &mut Vec<Cue>) -> Result<()> {
        let mut data = Bytes(data);
        if data.is_empty() {
            return Ok(());
        }
        let length = data.u16()?.into();
        let text = decode_packet(data.take(length)?);
        let mut styles = Vec::new();
        let mut area = self.area;
        let mut is_forced = self.flags & ALL_FORCED != 0;
        let mut result = Ok(());
        while let Some((kind, mut contents)) = data.mp4_box() {
            let read = match &kind {
                b"styl" => contents.u16().and_then(|count| {
                    for _ in 0..count {
                        styles.push(Style::read(&mut contents)?);
                    }
                    Ok(())
                }),
                b"tbox" => Area::read(&mut contents).map(|read| area = read),
                b"frcd" => {
                    is_forced = true;
                    Ok(())
                }
                _ => Ok(()),
            };
            result = result.and(read);
        }
        if !data.is_empty() {
            result = result.and(Err(Error::Damaged("a box in a text sample")));
        }

        let mut spans = Vec::new();
        let mut styles = styles.into_iter().peekable();
        let default = self.look(self.style);
        let mut look = default.clone();
        let mut end = 0;
        let mut buffer = [0; 4];
        for (i, character) in text.chars().enumerate() {
            if i >= end {
                look.clone_from(&default);
                end = usize::MAX;
                while let Some(&(start, style_end, style)) = styles.peek() {
                    if start > i {
                        end = start;
                        break;
                    }
                    styles.next();
                    if style_end > i {
                        look = self.look(style);
                        end = style_end;
                        break;
                    }
                }
            }
            let character = match character {
                '\r' | '\u{2028}' | '\u{2029}' => '\n',
                other => other,
            };
            push(&mut spans, character.encode_utf8(&mut buffer), &look);
        }
        if text.contains("\r\n") {
            for span in &mut spans {
                span.text = span.text.replace("\n\n", "\n");
            }
        }
        trim(&mut spans);
        cues.push(Cue {
            place: self.place(area),
            text: spans,
            is_forced,
            ..Cue::default()
        });
        result
    }

    fn look(&self, style: Style) -> Look {
        let font = self.fonts.iter().find(|(id, _)| *id == style.font);
        // These names only mean that any font will do.
        let font = font
            .map(|(_, name)| name)
            .filter(|name| !matches!(name.as_str(), "" | "Serif" | "Sans-Serif" | "Monospace"));
        let size = match self.size {
            Some((_, height)) if style.size > 0 => Some(f64::from(style.size) / height),
            // Without the size of the track, only differences mean something.
            None if style.size > 0 && self.style.size > 0 && style.size != self.style.size => {
                let ratio = f64::from(style.size) / f64::from(self.style.size);
                Some(crate::ass::FONT_SIZE * ratio)
            }
            _ => None,
        };
        Look {
            bold: style.face & 1 != 0,
            italic: style.face & 2 != 0,
            underline: style.face & 4 != 0,
            strike_out: false,
            color: style.color,
            background: self.background,
            font: font.cloned(),
            size: size.map(|size| size.min(1.0)),
        }
    }

    fn place(&self, area: Area) -> Place {
        let mut place = Place {
            align: self.align,
            edge: self.edge,
            ..Place::default()
        };
        if self.flags & VERTICAL != 0 {
            place.writing = Writing::VerticalFromRight;
        }
        // Many files have an area without a size, which means nothing.
        if let Some((width, height)) = self.size
            && area.right > area.left
            && area.bottom > area.top
        {
            let part = |value: i16, whole: f64| (f64::from(value) / whole).clamp(0.0, 1.0);
            let (top, bottom) = (part(area.top, height), part(area.bottom, height));
            place.area = Some((part(area.left, width), part(area.right, width)));
            place.y = Some(match self.edge {
                Edge::Top => top,
                Edge::Middle => (top + bottom) / 2.0,
                Edge::Bottom => bottom,
            });
        }
        place
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Vec<u8> {
        let mut config = vec![0; 4];
        config.extend([1, 255, 0, 0, 0, 0]);
        config.extend([0, 180, 0, 32, 0, 230, 1, 32]); // 180, 32, 230, 288
        config.extend([0, 0, 0, 0, 0, 1, 0, 24, 255, 255, 255, 255]);
        config.extend(b"\0\0\0\x14ftab\0\x01\0\x01\x07Calypso");
        config
    }

    fn decode(decoder: &Decoder, sample: &[u8]) -> (Cue, Result<()>) {
        let mut cues = Vec::new();
        let result = decoder.decode(sample, &mut cues);
        (cues.remove(0), result)
    }

    #[test]
    fn styles_count_characters() {
        let mut decoder = Decoder::new(&config());
        decoder.set_size(320, 240);
        let mut sample = b"\0\x05\xc5\x91ab\n".to_vec();
        sample.extend(b"\0\0\0\x16styl\0\x01\0\x01\0\x02\0\x01\x02\x30\xff\0\0\xff");
        let (cue, result) = decode(&decoder, &sample);
        assert_eq!(result, Ok(()));
        let texts: Vec<&str> = cue.text.iter().map(|span| span.text.as_str()).collect();
        assert_eq!(texts, ["ő", "a", "b"]);
        assert!(cue.text[1].look.italic);
        assert_eq!(cue.text[1].look.color, Some(Color::rgb(255, 0, 0)));
        assert_eq!(cue.text[1].look.size, Some(0.2));
        assert_eq!(cue.text[2].look.font.as_deref(), Some("Calypso"));
        assert_eq!(cue.text[2].look.size, Some(0.1));
        assert_eq!(cue.place.area, Some((0.1, 0.9)));
        assert_eq!(cue.place.y, Some(230.0 / 240.0));
    }

    #[test]
    fn damaged() {
        let decoder = Decoder::new(&config()[..20]);
        assert_eq!(decoder.edge, Edge::Bottom);
        let (cue, result) = decode(&decoder, b"\0\x01a\0\0\0\x0astyl\0\x01");
        assert_eq!(cue.plain_text(), "a");
        assert!(result.is_err());
        assert!(decoder.decode(b"\0\x05a", &mut Vec::new()).is_err());
    }
}
