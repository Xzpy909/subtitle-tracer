//! Writes text subtitles as an ASS file to the standard output:
//!
//! ```sh
//! cargo run --example convert -- Moonforge.srt > Moonforge.ass
//! ```

use std::{env, error::Error, fs};

use subtitle_tracer::{AssWriter, Options, TextFile};

fn main() -> Result<(), Box<dyn Error>> {
    let path = env::args_os().nth(1).ok_or("no file given")?;
    let file = TextFile::parse(&fs::read(path)?, &Options::default())?;
    if let [first, others @ ..] = file.channels.as_slice() {
        eprintln!("captions of {first:?}, without {others:?}");
    }
    for warning in &file.warnings {
        eprintln!("line {}: {:?}", warning.line, warning.kind);
    }
    print!("{}", AssWriter::new(1920, 1080).script(&file.cues));
    Ok(())
}
