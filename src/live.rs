use crate::{content, Project};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub fn tools() -> Vec<Value> {
    let time = json!({"type":"integer","minimum":0,"maximum":2147483647});
    vec![
        json!({"name":"video_timeline","description":"Read frame times and absolute keyframe indices from the open video. Use offset 0 for timing tools.","inputSchema":{"type":"object","properties":{"offset":time,"limit":{"type":"integer","minimum":1,"maximum":10000}},"additionalProperties":false}}),
        json!({"name":"audio_silence","description":"Find quiet spans in up to 60 seconds of open audio. Peak threshold 0..32767, default 250. Returns intervals for timing_align_to_silence.","inputSchema":{"type":"object","properties":{"start_ms":time,"end_ms":time,"threshold":time,"min_ms":time},"required":["end_ms"],"additionalProperties":false}}),
        json!({"name":"font_list","description":"List installed editor fonts by optional substring.","inputSchema":{"type":"object","properties":{"contains":{"type":"string"}},"additionalProperties":false}}),
        json!({"name":"project_select","description":"Select original rows in the editor. IDs refer to the pulled source, before any structural edits.","inputSchema":{"type":"object","properties":{"ids":{"type":"array","minItems":1,"items":{"type":"integer","minimum":1}}},"required":["ids"],"additionalProperties":false}}),
        json!({"name":"subtitle_formats","description":"Report installed editor file filters. Direct MCP conversion supports a subset.","inputSchema":{"type":"object","properties":{},"additionalProperties":false}}),
        json!({"name":"subtitle_export","description":"Return the draft as UTF-8 subtitle text. Non-ASS exports may lose styling, timing and metadata.","inputSchema":{"type":"object","properties":{"format":{"type":"string","enum":["ass","ssa","srt","ttxt","txt"]}},"required":["format"],"additionalProperties":false}}),
        json!({"name":"subtitle_import","description":"Replace the draft with UTF-8 subtitle text. Undoable. No attachments or extra data.","inputSchema":{"type":"object","properties":{"format":{"type":"string","enum":["ass","ssa","srt","ttxt"]},"text":{"type":"string"}},"required":["format","text"],"additionalProperties":false}}),
        json!({"name":"video_seek","description":"Move the Aegisub playhead to time_ms.","inputSchema":{"type":"object","properties":{"time_ms":time},"required":["time_ms"],"additionalProperties":false}}),
        json!({"name":"video_frames","description":"Fetch raw frames or render the current unpublished draft on Aegisub frames. Default: playhead.","inputSchema":{"type":"object","properties":{"times_ms":{"type":"array","items":time,"minItems":1,"maxItems":6},"mode":{"enum":["raw","ass","both"],"type":"string"}},"additionalProperties":false}}),
        json!({"name":"project_preview","description":"Show draft in a separate Aegisub preview window. Follows the playhead and draft edits until disabled.","inputSchema":{"type":"object","properties":{"enabled":{"type":"boolean"}},"additionalProperties":false}}),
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
        let deadline = now() + 15000;
        let mut msg = json!({"id":id,"op":op,"args":args,"deadline":deadline,"revision":self.context["revision"]});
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
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    pub fn live_call(&mut self, name: &str, a: &Value) -> Result<Vec<Value>, String> {
        let v = self.request(name, a)?;
        if name == "video_frames" {
            return v["content"]
                .as_array()
                .cloned()
                .ok_or("Missing frames".into());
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
