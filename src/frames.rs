//! Decode only the requested frames. Keep paths out of the filter expression:
//! commas, apostrophes, drive letters and backslashes in a project path are common.
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

pub fn tools() -> Vec<Value> {
    vec![json!({
        "name": "video_frames",
        "description": "Inspect video frames as JPEGs at requested milliseconds. raw = source, ass = current in-memory ASS rendered by libass, both = raw then ass for each time. With no video, shows a synthetic 1280x720 background. Inspect images for speaker, signs, positioning, clipping and contrast. Uses locally installed fonts.",
        "inputSchema": {
            "type":"object",
            "properties":{
                "times_ms":{"type":"array","minItems":1,"maxItems":6,
                    "description":"Omit to use the exported playhead when available.",
                    "items":{"type":"integer","minimum":0,"maximum":604800000}},
                "mode":{"type":"string","enum":["raw","ass","both"],"default":"both"},
                "width":{"type":"integer","minimum":160,"maximum":1920,"default":960,
                    "description":"Maximum width in pixels, aspect preserved, height capped at 1080."}
            },
            "additionalProperties":false
        },
        "annotations":{"readOnlyHint":true}
    })]
}

struct Request {
    times: Vec<u64>,
    width: u64,
    variants: &'static [bool],
}

fn parse(args: &Value) -> Result<Request, String> {
    let raw = args["times_ms"].as_array().filter(|a| (1..=6).contains(&a.len()))
        .ok_or("times_ms must contain 1–6 timestamps")?;
    let mut times = Vec::new();
    for t in raw {
        times.push(t.as_u64().filter(|&n| n <= 604_800_000)
            .ok_or("timestamps must be integer milliseconds between 0 and 604800000")?);
    }
    let width = match args.get("width") {
        Some(w) => w.as_u64().filter(|n| (160..=1920).contains(n))
            .ok_or("width must be an integer between 160 and 1920")?,
        None => 960,
    };
    let variants: &'static [bool] = match args.get("mode").map(Value::as_str) {
        None | Some(Some("both")) => &[false, true],
        Some(Some("raw")) => &[false],
        Some(Some("ass")) => &[true],
        _ => return Err("mode must be raw, ass or both".into()),
    };
    Ok(Request { times, width, variants })
}

fn absolute(path: &Path) -> Result<PathBuf, String> {
    if path.is_absolute() {
        Ok(path.to_owned())
    } else {
        env::current_dir().map(|p| p.join(path)).map_err(|e| e.to_string())
    }
}

fn executable() -> Result<PathBuf, String> {
    if let Some(name) = env::var_os("FFMPEG").map(PathBuf::from) {
        return if name.components().count() > 1 { absolute(&name) } else { Ok(name) };
    }
    let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    if let Ok(exe) = env::current_exe() {
        let bundled = exe.with_file_name(name);
        if bundled.is_file() {
            return Ok(bundled);
        }
    }
    #[cfg(windows)]
    if let Some(program_files) = env::var_os("ProgramFiles") {
        let sharex = PathBuf::from(program_files).join("ShareX").join(name);
        if sharex.is_file() {
            return Ok(sharex);
        }
    }
    Ok(name.into())
}

fn filters(ms: u64, ass: bool, width: u64) -> String {
    // Input-side seeking rebases timestamps. Restore the requested subtitle
    // clock at microsecond precision, even on a 24 fps synthetic background.
    let overlay = if ass {
        format!("settb=AVTB,setpts=PTS-STARTPTS+{},ass=filename=preview.ass,setpts=PTS-STARTPTS,", ms * 1000)
    } else {
        String::new()
    };
    format!("{overlay}scale=w='max(2,trunc(min({width},1080*dar)/2)*2)':h='max(2,trunc(min(1080,{width}/dar)/2)*2)':flags=lanczos,setsar=1")
}

fn io_error(e: std::io::Error) -> String {
    format!("Frame preview I/O error: {e}")
}

fn render(mut cmd: Command, dir: &Path, deadline: Instant) -> Result<Vec<u8>, String> {
    let log = dir.join("ffmpeg.log");
    let out = dir.join("frame.jpg");
    // Redirect both streams to private files so neither pipe can stall decoding.
    let mut child = cmd.current_dir(dir)
        .stdin(Stdio::null())
        .stderr(fs::File::create(&log).map_err(io_error)?)
        .stdout(fs::File::create(&out).map_err(io_error)?)
        .spawn().map_err(|e| format!("Cannot start FFmpeg ({e}). Set FFMPEG to its executable path or install FFmpeg with libass on PATH."))?;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(15)),
            result => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(match result {
                    Err(e) => io_error(e),
                    _ => "FFmpeg deadline exceeded. Request fewer timestamps.".into(),
                });
            }
        }
    };
    if !status.success() {
        let err = fs::read(&log).map_err(io_error)?;
        return Err(format!("FFmpeg {status}. ASS mode requires libass. {}",
            String::from_utf8_lossy(&err).chars().take(1200).collect::<String>().trim()));
    }
    let bytes = fs::read(out).map_err(io_error)?;
    if !bytes.starts_with(&[0xff, 0xd8]) || !bytes.ends_with(&[0xff, 0xd9]) {
        return Err("No complete video frame. Check timestamp against video duration.".into());
    }
    Ok(bytes)
}

pub fn run(name: &str, args: &Value, doc: &str, video: Option<&Path>) -> Result<Vec<Value>, String> {
    if name != "video_frames" {
        return Err(format!("Unknown frame tool: {name}"));
    }
    let req = parse(args)?;
    let exe = executable()?;
    let input = video.map(absolute).transpose()?;
    let dir = tempfile::tempdir().map_err(io_error)?;
    if req.variants.contains(&true) {
        fs::write(dir.path().join("preview.ass"), doc).map_err(io_error)?;
    }
    let mut content = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut total = 0;
    for ms in req.times {
        for &ass in req.variants {
            let mut cmd = Command::new(&exe);
            cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-filter_threads", "1"]);
            let source = if let Some(path) = &input {
                cmd.args(["-protocol_whitelist", "file", "-threads", "2", "-ss"])
                    .arg(format!("{}.{:03}", ms / 1000, ms % 1000))
                    .arg("-i").arg(path);
                "video"
            } else {
                cmd.args(["-f", "lavfi", "-i", "color=c=0x343b49:s=1280x720:r=24:d=1"]);
                "synthetic background (no video)"
            };
            cmd.args(["-map", "0:V:0", "-an", "-sn", "-dn", "-vf"])
                .arg(filters(ms, ass, req.width))
                .args(["-frames:v", "1", "-threads", "1", "-c:v", "mjpeg",
                       "-q:v", "3", "-pix_fmt", "yuvj444p", "-f", "image2pipe", "pipe:1"]);
            let label = if ass { "ASS preview" } else { "raw" };
            let caption = format!("{ms} ms · {source} · {label}");
            let bytes = render(cmd, dir.path(), deadline.min(Instant::now() + Duration::from_secs(20)))
                .map_err(|e| format!("{caption}: {e}"))?;
            total += bytes.len();
            if total > 9_000_000 {
                return Err("Preview exceeds 9 MB. Reduce width or number of timestamps.".into());
            }
            content.push(json!({"type":"text","text":caption}));
            content.push(json!({"type":"image","mimeType":"image/jpeg","data":STANDARD.encode(bytes)}));
        }
    }
    Ok(content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_and_defaults() {
        let req = parse(&json!({"times_ms":[0,1302]})).unwrap();
        assert_eq!(req.width, 960);
        assert_eq!(req.variants, &[false, true]);
        for bad in [
            json!({"times_ms":[]}), json!({"times_ms":[-1]}),
            json!({"times_ms":[1,2,3,4,5,6,7]}), json!({"times_ms":[0],"mode":"other"}),
            json!({"times_ms":[1],"width":2000}), json!({"times_ms":[1.25]})
        ] {
            assert!(parse(&bad).is_err());
        }
    }

    #[test]
    fn seek_preserves_subtitle_clock_only_in_ass_mode() {
        assert!(filters(1234, true, 960).contains("STARTPTS+1234000,ass="));
        assert!(!filters(1234, false, 960).contains("ass="));
    }

    #[test]
    #[ignore = "requires FFmpeg with libass and a system font"]
    fn real_render() {
        let doc = "[Script Info]\nScriptType: v4.00+\nPlayResX: 1280\nPlayResY: 720\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\nStyle: Default,Arial,64,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,3,0,2,20,20,20,1\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:02.00,0:00:03.00,Default,,0,0,0,,TEST\n";
        let items = run("video_frames", &json!({"times_ms":[0,2500]}), doc, None).unwrap();
        assert_eq!(items.len(), 8);
        assert_eq!(items[1], items[3]);
        assert_ne!(items[5], items[7]);
    }
}
