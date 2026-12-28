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
| TextST (Blu-ray text) | `.textst` | Yes | |
| VobSub (DVD) | `.idx` with `.sub` | Yes | |
| DVB (television) | | Yes | |
| TTML: DFXP, IMSC, EBU-TT, SMPTE-TT | `.ttml`, `.dfxp`, `.xml` | | `stpp`, `dfxp` |
| DCSubtitle (cinema), Interop and SMPTE | `.xml` | | |
| USF | `.usf` | Experimental | |
| CEA-608 and CEA-708 (American television) | `.scc`, `.mcc` | In the video | In the video, `c608`, `c708` |
| ARIB (television in Japan and Brazil) | | Yes | |
| EBU STL (European television) | `.stl` | | |

And these, which only exist as text files: MicroDVD, SubViewer 1 and 2, MPL2,
TMPlayer, VPlayer, SAMI, RealText, JACOsub, PJS, MPSub, AQTitle, Spruce STL and
LRC. The format is recognized by what is in the file, not by its name.

The packets of XSUB (DivX), SVCD, CVD and Teletext can be read as well, but they
are in AVI files, MPEG program streams and MPEG transport streams, which need a
reader of their own.

Captions in the video are found in H.264, HEVC and MPEG-2, also in the way of
DVDs.

SVCD, CVD and USF in MKV are **experimental**. Parts of them are written down
nowhere and are guesses, so what they give can change in any version.

What is left out:

- **SRT:** coordinates after the times
- **WebVTT:** vertical text is marked as such, but written to ASS as horizontal.
  Readings of ruby text are put in parentheses. Scrolling, changes in the middle
  of a cue (`:past` and `:future`), and selectors for nested tags do nothing.
  Names of characters that came after HTML 4, such as `&check;`, are left as they
  are.
- **tx3g:** karaoke, highlights, scrolling, blinking and links
- **TextST:** outlines, the distance between lines, fonts from the disc, the other
  styles that viewers can choose, and the part of a colored area that is not
  behind text. Vertical text is marked as such, but written to ASS as horizontal.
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
- **CEA-608:** blinking, the text that is meant for a page without the video, and
  data about the program
- **CEA-708:** fonts, edges of letters, borders of windows, effects, blinking, and
  letters above or below the line. A vertical window is marked as such, but
  written to ASS as horizontal.
- **Captions in the video:** other kinds of video, such as VC-1 and AV1, and the
  old ways of cable television (SCTE-20) and ReplayTV
- **EBU STL:** comments, data for other programs, and the language and groups of
  the subtitles. The size of letters that are not of double height is up to the
  player, and so is the box behind them.
- **Teletext:** Arabic letters, block graphics, blinking, and what newer
  televisions add (levels 2.5 and 3.5), such as other colors and letters that the
  program draws
- **ARIB:** letters that the program draws and 30 short signs for musicians, such as
  (vn) for a violin (all shown as 〓), pictures, blinking,
  frames, outlines, highlighted text, text in Unicode, and texts for a time of
  day. Vertical text is marked as such, but written to ASS as horizontal, without
  its place. Readings are small texts of their own above the words.

## Use

A file:

```rust
use subtitle_tracer::{AssWriter, Options, TextFile};

// There is also `encoding`, for files that are not Unicode, and `channel`, for SCC
// and MCC files, which can have several captions.
let mut options = Options::default();
// For files that count in pictures of the video.
options.frame_rate = Some(25.0);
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
        // Captions, see below, and what later versions add.
        _ => {}
    }
}
```

Captions are inside of the packets of the video.
`Format::captions_in_matroska` and `captions_in_mp4` give the format for a
decoder that takes all packets of the video. It gives an `Item::Screen` for each
change, with all that one `Channel` shows until its next one. White text on black
is not marked, so that the player can choose.

Teletext and ARIB give an `Item::Screen` too. For Teletext, `config` is what the
`teletext_descriptor` of the stream contains, and each page is a `Channel`. After
the last packet, `Decoder::finish` gives what is still waiting for more.

After a seek, call `Decoder::reset` and go on from a packet for which
`Format::is_key` is true. Captions, Teletext and ARIB have no such packets. Start
some seconds earlier for them.

`read_sup`, `read_vobsub` and `read_ttml_pictures` turn files with pictures into
the same kind of packets. For tx3g, TTML, XSUB, SVCD, CVD, TextST and captions,
`Decoder::set_size` tells the size of the track or video.

SCC and MCC files can have several captions. `TextFile::channels` lists them, and
`Options::channel` chooses one.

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
5. **American captions** (done): CEA-608, CEA-708, SCC, MCC
6. **European and Japanese broadcast** (done): EBU STL, Teletext, ARIB
7. **Blu-ray text** (done): HDMV TextST

## Tests

`cargo test` needs nothing but Rust. GitHub runs it for each pull request, with the
newest Rust and the oldest one that works, 1.88. It also runs the comparison with
FFmpeg, but not the long test with damaged subtitles.

This compares text, times and pictures with an installed FFmpeg:

```sh
cargo test --test ffmpeg -- --ignored
```

And this reads damaged subtitles with overflow checks on:

```sh
cargo test --profile fuzz --test fuzz -- --ignored --nocapture
```

## License

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), as you prefer.

If you pass on subtitle-tracer or a program that contains it, please give credit:
keep the copyright line and the text of the license that you chose. With the Apache
License, [NOTICE](NOTICE) belongs to it too. The license of the Unicode data in
NOTICE applies with both.
