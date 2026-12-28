//! Pictures in TTML documents. IMSC and SMPTE-TT have them instead of text.

use std::collections::HashMap;

use super::style::{self, Area, Video};
use super::{Document, Kind, NEVER, clip, sweep};
use crate::bytes::Bytes;
use crate::file::{Packet, Track};
use crate::picture::{Part, Picture};
use crate::xml::{self, Element, Node};
use crate::{Error, Format, Result, encoding, png};

/// How many bytes the packets of a file can have in excess of the file.
const MAX_REPEATED: usize = 1 << 28;

/// The largest number of pixels at the same time.
const MAX_PIXELS: usize = 1 << 26;

/// Finds the address of the data of an `image` element.
pub(super) fn source<'a>(element: &'a Element<'a>) -> &'a str {
    let nested = || {
        let source = element.elements().find(|child| child.name == "source");
        source.and_then(|source| source.get("src"))
    };
    element.get("src").or_else(nested).unwrap_or_default()
}

/// The pictures of a document, by their address.
struct Files<'a> {
    embedded: HashMap<&'a str, &'a Element<'a>>,
    /// Those that follow the document in a packet.
    attached: Vec<&'a [u8]>,
    done: HashMap<&'a str, Option<Vec<u8>>>,
}

impl<'a> Files<'a> {
    fn new(file: &'a Element<'a>, mut attached: &'a [u8]) -> Files<'a> {
        let mut embedded = HashMap::new();
        file.each(&mut |element| {
            if matches!(element.name, "image" | "data")
                && let Some(id) = element.get("id")
            {
                embedded.entry(id).or_insert(element);
            }
        });
        let next = || png::take_file(&mut attached);
        Files {
            embedded,
            attached: std::iter::from_fn(next).collect(),
            done: HashMap::new(),
        }
    }

    fn get(&mut self, address: &'a str) -> Option<&[u8]> {
        if !self.done.contains_key(address) {
            let data = self.find(address).filter(|data| png::size(data).is_ok());
            self.done.insert(address, data);
        }
        self.done.get(address)?.as_deref()
    }

    fn find(&self, address: &str) -> Option<Vec<u8>> {
        if let Some(id) = address.strip_prefix('#') {
            let mut text = String::new();
            // The data can be cut into pieces.
            self.embedded.get(id)?.each(&mut |element| {
                for child in &element.children {
                    if let Node::Text(part) = child {
                        text.push_str(part);
                    }
                }
            });
            return base64(&text);
        }
        if let Some(number) = address.strip_prefix("urn:mpeg:14496-30:subs:") {
            let index = number.trim().parse::<usize>().ok()?.checked_sub(1)?;
            return self.attached.get(index).map(|data| data.to_vec());
        }
        let (kind, data) = address.strip_prefix("data:")?.split_once(',')?;
        kind.ends_with("base64").then(|| base64(data))?
    }
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut count) = (0u32, 0);
    for byte in text.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ if byte.is_ascii_whitespace() => continue,
            _ => return None,
        };
        bits = bits << 6 | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    Some(out)
}

/// Makes a packet for each time at which the pictures change. Such a packet
/// has the size of the screen and then the position, flags and data of each
/// picture. Without any, it clears the screen.
fn pictures(text: &str, attached: &[u8], video: Video, limit: usize) -> Result<Vec<Packet>> {
    let file = xml::parse(text);
    let document = Document::new(&file, video).ok_or(Error::UnknownFormat)?;
    let mut files = Files::new(&file, attached);
    let mut moments = Vec::new();
    let mut items = Vec::new();
    for (index, block) in document.blocks.iter().enumerate() {
        if let Kind::Image(address) = block.kind
            && block.begin < block.end
        {
            moments.extend([block.begin, block.end]);
            items.push((block.begin, block.end, (index, address)));
        }
    }
    let screen = document.screen;
    let mut packets: Vec<Packet> = Vec::new();
    let mut size = 0;
    sweep(moments, items, |start, end, images| {
        let mut data = Vec::new();
        for side in [screen.width, screen.height] {
            data.extend((side.round() as u32).to_be_bytes());
        }
        let before = data.len();
        for &(index, address) in images {
            let (style, pairs) = document.surroundings(index, start);
            let Some(image) = files
                .get(address)
                .filter(|_| style.visible_look().is_some())
            else {
                continue;
            };
            let area = style::area(&pairs, &screen, style.size(&screen));
            let area = area.unwrap_or(Area {
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
            });
            // What is left of the area, which is in equal parts on both sides
            // unless the element says something else.
            let holder = document.blocks[index].parent;
            let holder = holder.map(|holder| &document.blocks[holder].pairs);
            let side = |name| match holder.and_then(|pairs| style::get(pairs, name)) {
                Some("left" | "top") => 0.0,
                Some("right" | "bottom") => 1.0,
                Some(value) => {
                    let percent = value.strip_suffix('%').and_then(|n| n.parse::<f64>().ok());
                    percent.map_or(0.5, |percent| (percent / 100.0).clamp(0.0, 1.0))
                }
                None => 0.5,
            };
            let (width, height) = png::size(image).unwrap_or_default();
            let place = |start: f64, room: f64, whole: f64, size: u32, part: f64| {
                let free = room * whole - f64::from(size);
                (start * whole + free * part).round().max(0.0) as u32
            };
            let across = side("backgroundImageHorizontal");
            let down = side("backgroundImageVertical");
            data.extend(place(area.x, area.width, screen.width, width, across).to_be_bytes());
            data.extend(place(area.y, area.height, screen.height, height, down).to_be_bytes());
            data.push(style.is_forced.into());
            data.extend((image.len() as u32).to_be_bytes());
            data.extend(image);
        }
        if data.len() == before {
            return true;
        }
        if let Some(last) = packets.last_mut()
            && last.data == data
            && last.duration.map(|duration| last.start + duration) == Some(start)
        {
            last.duration = (end != NEVER).then_some(end - last.start);
            return true;
        }
        size += data.len();
        packets.push(Packet {
            start,
            duration: (end != NEVER).then_some(end - start),
            data,
        });
        size < limit
    });
    Ok(packets)
}

/// Reads the pictures of a TTML document, which SMPTE-TT and IMSC can have
/// instead of text. The result has no packets if there are none.
///
/// Only pictures inside of the document are read, not those in other files.
pub fn read_ttml_pictures(data: &[u8]) -> Result<Track> {
    if Format::detect(data) != Some(Format::Ttml) {
        return Err(Error::UnknownFormat);
    }
    let (text, _) = encoding::decode(data, None);
    let limit = data.len() + MAX_REPEATED;
    let packets = pictures(&text, &[], Video::default(), limit)?;
    let file = xml::parse(&text);
    let language = file.find(&["tt"]).and_then(|root| root.get("lang"));
    Ok(Track {
        format: Format::TtmlPictures,
        config: Vec::new(),
        language: language.filter(|l| !l.is_empty()).map(str::to_owned),
        name: None,
        packets,
    })
}

/// Reads a packet from `pictures`.
pub(crate) fn decode_picture(data: &[u8], start: i64, end: Option<i64>) -> Result<Picture> {
    let mut data = Bytes(data);
    let mut picture = Picture {
        start,
        end,
        width: data.u32()?,
        height: data.u32()?,
        parts: Vec::new(),
    };
    let mut pixels = 0;
    while !data.is_empty() {
        let (x, y) = (data.u32()?, data.u32()?);
        let is_forced = data.u8()? != 0;
        let length = data.u32()? as usize;
        let image = data.take(length)?;
        let (width, height) = png::size(image)?;
        pixels += width as usize * height as usize;
        if pixels > MAX_PIXELS {
            break;
        }
        // Others can still be fine.
        if let Ok(image) = png::decode(image) {
            picture.parts.push(Part {
                x,
                y,
                width: image.width,
                height: image.height,
                pixels: image.pixels,
                is_forced,
            });
        }
    }
    Ok(picture)
}

/// Reads the pictures of a document in a packet of an MP4 file.
pub(crate) fn decode_pictures(
    text: &str,
    attached: &[u8],
    format: Format,
    video: Video,
    start: i64,
    end: Option<i64>,
) -> Result<Vec<Picture>> {
    let limit = text.len() + attached.len() + MAX_REPEATED;
    let packets = pictures(text, attached, video, limit)?;
    let mut pictures = Vec::new();
    let mut pixels = 0;
    for packet in packets {
        let mut from = packet.start;
        let mut to = packet
            .duration
            .map(|duration| from.saturating_add(duration));
        if pixels < MAX_PIXELS && clip(&mut from, &mut to, format, start, end) {
            let picture = decode_picture(&packet.data, from, to)?;
            pixels += picture
                .parts
                .iter()
                .map(|p| p.pixels.len() / 4)
                .sum::<usize>();
            pictures.push(picture);
        }
    }
    Ok(pictures)
}
