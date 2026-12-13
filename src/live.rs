use crate::{content, Project};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub fn tools() -> Vec<Value> {
    let time = json!({"type":"integer","minimum":0,"maximum":2147483647});
    let path =
        json!({"type":"string","description":"Absolute local file path on the editor machine"});
    let file = json!({"type":"object","properties":{"path":path},"required":["path"],"additionalProperties":false});
    let empty = json!({"type":"object","properties":{},"additionalProperties":false});
    vec![
        json!({"name":"editor_undo","description":"Undo the last change in Aegisub itself and refresh the snapshot. Ask before changing user edits.","inputSchema":empty}),
        json!({"name":"editor_redo","description":"Redo the last undone editor change and refresh the snapshot.","inputSchema":empty}),
        json!({"name":"video_player","description":"Control playback with audio, preview the selected line, step by frames, or get the current rendered image and time.","inputSchema":{"type":"object","properties":{"action":{"enum":["status","play","pause","line","seek","step"]},"time_ms":time,"frames":{"type":"integer","minimum":-100,"maximum":100},"image":{"type":"boolean"}},"additionalProperties":false}}),
        json!({"name":"audio_waveform","description":"Sample approximate absolute PCM peaks (0..32768) across the soundtrack. Returns duration_ms and decoding status.","inputSchema":{"type":"object","properties":{"bins":{"type":"integer","minimum":32,"maximum":8192}},"additionalProperties":false}}),
        json!({"name":"project_open","description":"Open UTF-8 ASS/SSA/SRT/TTXT in Aegisub and pull. Keeps current media. Refuses unsaved edits.","inputSchema":file}),
        json!({"name":"project_new","description":"Start blank subtitles keeping current media. Refuses unsaved edits.","inputSchema":empty}),
        json!({"name":"project_close","description":"Close subtitles and media, leave editor open. Refuses unsaved edits.","inputSchema":empty}),
        json!({"name":"project_save","description":"Overwrite the current subtitle file with editor contents in UTF-8. Ask before overwriting. Publish drafts first.","inputSchema":empty}),
        json!({"name":"project_save_as","description":"Save editor contents to a new .ass file and switch to it. Publish drafts first. Never replaces existing files.","inputSchema":file}),
        json!({"name":"video_open","description":"Load video in Aegisub and refresh snapshot. May also open its audio.","inputSchema":file}),
        json!({"name":"audio_open","description":"Load a soundtrack from audio or video for audio_export or silence detection.","inputSchema":file}),
        json!({"name":"audio_export","description":"Extract open audio for Whisper transcription to a new local mono PCM16 16000 Hz WAV. Optional millisecond range, default entire track. Does not run Whisper.","inputSchema":{"type":"object","properties":{"path":path,"start_ms":time,"end_ms":time},"required":["path"],"additionalProperties":false}}),
        json!({"name":"video_timeline","description":"Read frame times and absolute keyframe indices from the open video. Use offset 0 for timing tools.","inputSchema":{"type":"object","properties":{"offset":time,"limit":{"type":"integer","minimum":1,"maximum":10000}},"additionalProperties":false}}),
        json!({"name":"audio_silence","description":"Find quiet spans in up to 60 seconds of open audio. Peak threshold 0..32767, default 250. Returns intervals for timing_align_to_silence.","inputSchema":{"type":"object","properties":{"start_ms":time,"end_ms":time,"threshold":time,"min_ms":time},"required":["end_ms"],"additionalProperties":false}}),
        json!({"name":"font_list","description":"List installed editor fonts by optional substring.","inputSchema":{"type":"object","properties":{"contains":{"type":"string"}},"additionalProperties":false}}),
        json!({"name":"project_select","description":"Select original rows in the editor. IDs refer to the pulled source, before any structural edits.","inputSchema":{"type":"object","properties":{"ids":{"type":"array","minItems":1,"items":{"type":"integer","minimum":1}}},"required":["ids"],"additionalProperties":false}}),
        json!({"name":"subtitle_formats","description":"Report installed editor file filters. Direct MCP conversion supports a subset.","inputSchema":{"type":"object","properties":{},"additionalProperties":false}}),
        json!({"name":"subtitle_export","description":"Return the draft as UTF-8 subtitle text. Non-ASS exports may lose styling, timing and metadata.","inputSchema":{"type":"object","properties":{"format":{"type":"string","enum":["ass","ssa","srt","ttxt","txt"]}},"required":["format"],"additionalProperties":false}}),
        json!({"name":"subtitle_import","description":"Replace the draft with UTF-8 subtitle text. Undoable. No attachments or extra data.","inputSchema":{"type":"object","properties":{"format":{"type":"string","enum":["ass","ssa","srt","ttxt"]},"text":{"type":"string"}},"required":["format","text"],"additionalProperties":false}}),
        json!({"name":"video_seek","description":"Move the Aegisub playhead to time_ms.","inputSchema":{"type":"object","properties":{"time_ms":time},"required":["time_ms"],"additionalProperties":false}}),
        json!({"name":"video_frames","description":"Fetch raw frames or render the current unpublished draft on Aegisub frames. Default: playhead.","inputSchema":{"type":"object","properties":{"times_ms":{"type":"array","items":time,"minItems":1,"maxItems":6},"mode":{"enum":["raw","ass","both"],"type":"string"}},"additionalProperties":false}}),
        json!({"name":"project_preview","description":"Show draft in the Studio monitor, or in a preview window in standalone Aegisub. Follows the playhead and draft edits until disabled.","inputSchema":{"type":"object","properties":{"enabled":{"type":"boolean"}},"additionalProperties":false}}),
    ]
}
impl Project {
    pub fn request(&self, op: &str, args: &Value) -> Result<Value, String> {
        let io = |e: std::io::Error| e.to_string();
        let mut file = tempfile::Builder::new()
            .prefix("kadr-")
            .tempfile_in(&self.dir)
            .map_err(io)?;
        let id = file
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string();
        let reply = self.dir.join(format!("{id}.reply"));
        let request = self.dir.join("kadr.request");
        let now = || {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_millis() as u64
        };
        let deadline = now()
            + if matches!(op, "video_open" | "audio_open" | "project_open" | "studio_script") {
                300000
            } else {
                15000
            };
        let mut msg = json!({"id":id,"op":op,"args":args,"deadline":deadline,"revision":self.context["revision"]});
        {
            if let Some(id) = std::env::var("KADR_STUDIO_HWND")
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
            {
                msg["studio"] = json!(id);
            }
        }
        if op == "subtitle_export"
            || op == "project_publish"
            || op == "project_preview"
            || op == "video_frames"
        {
            msg["doc"] = json!(self.doc);
            msg["origin"] = json!(self.origin);
        }
        file.write_all(msg.to_string().as_bytes()).map_err(io)?;
        file.persist_noclobber(&request)
            .map_err(|e| format!("Live bridge busy or unavailable: {e}"))?;
        loop {
            if reply.exists() {
                let data = fs::read(&reply).map_err(io)?;
                let _ = fs::remove_file(&reply);
                let v: Value = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
                if let Some(err) = v["error"].as_str() {
                    return Err(err.into());
                }
                return Ok(v);
            }
            if now() > deadline + 1000 {
                if fs::read_to_string(&request)
                    .ok()
                    .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                    .is_some_and(|v| v["id"] == id)
                {
                    let _ = fs::remove_file(&request);
                }
                return Err("Aegisub timeout. Check editor state before retrying.".into());
            }
            std::thread::sleep(Duration::from_millis(if op == "video_player" {
                5
            } else {
                25
            }));
        }
    }
    pub fn export_wav(&self, a: &Value) -> Result<Vec<Value>, String> {
        use base64::{engine::general_purpose::STANDARD, Engine};
        use std::io::{Seek, SeekFrom};
        let path = std::path::Path::new(a["path"].as_str().ok_or("Missing path")?);
        if !path.is_absolute()
            || !path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("wav"))
            || path.exists()
        {
            return Err("Choose a new absolute .wav path".into());
        }
        let sample = |key: &str| {
            a[key]
                .as_u64()
                .filter(|n| *n <= i32::MAX as u64)
                .map(|ms| ms * 16)
                .ok_or("Invalid time")
        };
        let mut offset = if a.get("start_ms").is_some() {
            sample("start_ms")?
        } else {
            0
        };
        let start = offset;
        let mut stop = if a.get("end_ms").is_some() {
            sample("end_ms")?
        } else {
            u64::MAX
        };
        if stop <= start {
            return Err("Invalid audio range".into());
        }
        let io = |e: std::io::Error| e.to_string();
        let mut out =
            tempfile::NamedTempFile::new_in(path.parent().ok_or("Missing folder")?).map_err(io)?;
        out.seek(SeekFrom::Start(44)).map_err(io)?;
        while offset < stop {
            let v = self.request(
                "audio_export",
                &json!({"offset":offset,"stop":stop.min(i64::MAX as u64)}),
            )?;
            let end = v["end"].as_u64().ok_or("Missing audio length")?;
            if end <= offset
                || end > stop
                || end - start > 2147483629
                || (offset != start && end != stop)
            {
                return Err("Audio length changed or invalid".into());
            }
            stop = end;
            let data = STANDARD
                .decode(v["pcm"].as_str().ok_or("Missing audio")?)
                .map_err(|e| e.to_string())?;
            if data.is_empty() || data.len() % 2 != 0 || data.len() as u64 > 2 * (stop - offset) {
                return Err("Invalid PCM block".into());
            }
            out.write_all(&data).map_err(io)?;
            offset += data.len() as u64 / 2;
        }
        let bytes = ((offset - start) * 2) as u32;
        out.rewind().map_err(io)?;
        out.write_all(b"RIFF").map_err(io)?;
        out.write_all(&(36 + bytes).to_le_bytes()).map_err(io)?;
        out.write_all(b"WAVEfmt ").map_err(io)?;
        for field in [16u32, 0x00010001, 16000, 32000, 0x00100002] {
            out.write_all(&field.to_le_bytes()).map_err(io)?;
        }
        out.write_all(b"data").map_err(io)?;
        out.write_all(&bytes.to_le_bytes()).map_err(io)?;
        out.persist_noclobber(path).map_err(|e| e.to_string())?;
        Ok(content(
            json!({"path":path,"sample_rate":16000,"channels":1,"samples":offset-start,"start_ms":start/16}),
        ))
    }
    pub fn live_call(&mut self, name: &str, a: &Value) -> Result<Vec<Value>, String> {
        let mut v = self.request(name, a)?;
        if name == "video_frames" || name == "video_player" {
            return match v["content"].take() {
                Value::Array(items) => Ok(items),
                _ => Err("Missing frames".into()),
            };
        }
        if name == "project_preview" {
            self.preview = v["enabled"] == true;
        }
        if name == "video_seek" {
            self.context["time_ms"] = v["time_ms"].clone();
        }
        Ok(content(v))
    }
}
