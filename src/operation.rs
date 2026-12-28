use serde::Deserialize;
use serde_json::{Value, json};
use std::{error::Error, fs};
use subtitle_core::{align, parse, render_text};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    srt: String,
    duration: f64,
    #[serde(default)]
    offset_ms: i64,
}

pub fn process(input: Request) -> Result<Value, &'static str> {
    let cues = parse(input.srt.as_bytes())?;
    let srt = render_text(&cues, input.duration, input.offset_ms)?;
    Ok(json!({"count":cues.len(),"srt":srt}))
}

pub fn local(args: &[String]) -> Result<Value, Box<dyn Error>> {
    if let [action, path, audio] = args
        && action == "align"
    {
        let cues = parse(&fs::read(path)?)?;
        let pcm = fs::read(audio)?;
        if pcm.is_empty() || pcm.len() % 2 != 0 {
            return Err("expected signed 16-bit mono PCM at 8000 Hz".into());
        }
        let offset = align(&cues, &pcm);
        let srt = render_text(&cues, pcm.len() as f64 / 16000., offset)?;
        return Ok(json!({"count": cues.len(), "offset_ms": offset, "srt": srt}));
    }
    let [path, duration, offset] = args else {
        return Err("usage: mymedia-subtitles FILE DURATION_SECONDS OFFSET_MS".into());
    };
    Ok(process(Request {
        srt: fs::read_to_string(path)?,
        duration: duration.parse()?,
        offset_ms: offset.parse()?,
    })?)
}
