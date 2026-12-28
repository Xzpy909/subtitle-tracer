# subtitle-tracer

A library in Rust that reads subtitle formats, with no dependencies and no
unsafe code. Text becomes ASS events, for
[ass-tracer](https://github.com/Xzpy909/ass-tracer) to draw. Formats that consist
of pictures become pictures to lay over the video.

## Formats

| | File | MKV, WebM | MP4 |
|---|---|---|---|
| SRT | `.srt` | Yes | |
| WebVTT | `.vtt` | Yes | `wvtt` |
| Timed text (tx3g) | | | Yes |
| PGS (Blu-ray) | `.sup` | Yes | |
| VobSub (DVD) | `.idx` with `.sub` | Yes | |
| DVB (television) | | Yes | |
| TTML: DFXP, IMSC, EBU-TT, SMPTE-TT | `.ttml`, `.dfxp`, `.xml` | | `stpp`, `dfxp` |
| DCSubtitle (cinema), Interop and SMPTE | `.xml` | | |
| USF | `.usf` | Yes | |

And these, which only exist as text files: MicroDVD, SubViewer 1 and 2, MPL2,
TMPlayer, VPlayer, SAMI, RealText, JACOsub, PJS, MPSub, AQTitle, Spruce STL and
LRC. The format is recognized by what is in the file, not by its name.

The packets of XSUB (DivX), SVCD and CVD can be read as well, but they are in AVI
files and MPEG program streams, which need a reader of their own.

What is left out:

- **SRT:** coordinates after the times
- **WebVTT:** vertical text is marked as such, but written to ASS as horizontal.
  Readings of ruby text are put in parentheses. Scrolling, changes in the middle
  of a cue (`:past` and `:future`), and selectors for nested tags do nothing.
- **tx3g:** karaoke, highlights, scrolling, blinking and links
- **VobSub:** custom colors of the `.idx` file, color changes within a picture,
  and the larger pictures of HD DVD
- **DVB:** objects that consist of characters, depth for 3D screens, and the
  separate colors for HDR
- **SVCD:** moving pictures. Which size of the screen the positions are meant for
  is written down nowhere. They are taken for pixels of the video, which is a
  guess. The same goes for CVD.
- **CVD:** the colors for menus
- **MicroDVD:** positions in pixels, and the character set of the file
- **SubViewer:** the font size
- **SAMI:** the looks of the style sheet. `Cue::language` tells the languages
  apart.
- **RealText:** scrolling, and the size and color of the window
- **JACOsub:** colors and fonts of the settings, pictures, effects and the date
- **Spruce STL:** colors, the font size and fades
- **LRC:** the times of single words
- **TTML:** outlines and shadows of the text, line heights, emphasis marks, the
  shape of the picture if it is not that of the video, and pictures in other
  files. Readings of ruby text are put in parentheses. The alignment of lines
  among each other (`ebutts:multiRowAlign`) does nothing.
- **DCSubtitle:** fades, effects, distances between letters, depth, the fonts it
  brings along and pictures
- **USF:** karaoke, rotation, pictures, and outlines and shadows. Sizes in pixels
  are taken for those on a screen of 640 × 480. The way in which Matroska stores
  it is written down nowhere, so that part is a guess.

## Use

A file:

```rust
use subtitle_tracer::{AssWriter, Options, TextFile};

let options = Options {
    // The character set, for files that are not Unicode.
    encoding: None,
    // For files that count in pictures of the video.
    frame_rate: Some(25.0),
};
let file = TextFile::parse(&std::fs::read("Moonforge.srt")?, &options)?;
let script = AssWriter::new(1920, 1080).script(&file.cues);
```

A track of a video, with a packet from mkv-tracer or mp4-tracer:

```rust
use subtitle_tracer::{AssWriter, Decoder, Format, Item};

let format = Format::from_matroska(&track.codec_id).ok_or("unknown subtitles")?;
let mut decoder = Decoder::new(format, config)?;
let writer = AssWriter::new(1920, 1080);
let mut script = ass_tracer::Script::parse(writer.header().as_bytes());

decoder.push(data, addition, start, duration)?;
while let Some(item) = decoder.next_item() {
    match item {
        Item::Text(cue) => {
            let packet = writer.packet(&cue, order);
            // The time is in milliseconds here.
            let event = ass_tracer::Event::from_matroska(packet.as_bytes(), start_ms, duration_ms);
            script.events.extend(event);
        }
        Item::Picture(picture) => {
            // Draw `picture.parts`. They replace the picture before.
        }
    }
}
```

After a seek, call `Decoder::reset` and go on from a packet for which
`Format::is_key` is true.

`read_sup`, `read_vobsub` and `read_ttml_pictures` turn files with pictures into
the same kind of packets. For tx3g, TTML, XSUB, SVCD and CVD, `Decoder::set_size`
tells the size of the track or video.

To turn a text file into ASS:

```sh
cargo run --example convert -- Moonforge.srt > Moonforge.ass
```

## Plan

1. **The most common formats** (done): SRT, WebVTT, tx3g, PGS, VobSub
2. **Other text files** (done): MicroDVD, SubViewer, MPL2, TMPlayer, VPlayer, SAMI,
   RealText, JACOsub, PJS, MPSub, AQTitle, Spruce STL, LRC
3. **XML** (done): TTML, IMSC, EBU-TT, SMPTE-TT, TTML in MP4, DCSubtitle, USF
4. **Other pictures** (done): DVB, XSUB, SVCD, CVD
5. **American captions:** CEA-608, CEA-708, SCC, MCC
6. **European and Japanese broadcast:** EBU STL, Teletext, ARIB
7. **Blu-ray text:** HDMV TextST

## Tests

`cargo test` needs nothing but Rust. This compares text, times and pictures with
an installed FFmpeg:

```sh
cargo test --test ffmpeg -- --ignored
```

And this reads damaged subtitles with overflow checks on:

```sh
cargo test --profile fuzz --test fuzz -- --ignored --nocapture
```

## License

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), as you prefer.
