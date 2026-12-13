use base64::{engine::general_purpose::STANDARD, Engine};
use eframe::egui;
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, ChildStdout, Command, Stdio},
    sync::mpsc::{self, Receiver, SyncSender},
};

pub type Job = (String, Value);
pub struct Update {
    pub op: String,
    pub result: Result<Value, String>,
    pub image: Option<egui::ColorImage>,
}
pub fn home() -> PathBuf {
    std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .to_owned()
}
pub fn bridge() -> PathBuf {
    std::env::var_os("KADR_BRIDGE")
        .map(PathBuf::from)
        .map(|p| std::path::absolute(&p).unwrap_or(p))
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Kadr/bridge")
        })
}
#[cfg(windows)]
fn running(exe: &std::path::Path) -> bool {
    use windows_sys::Win32::{
        Foundation::*,
        System::{Diagnostics::ToolHelp::*, Threading::*},
    };
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut ent = PROCESSENTRY32W::default();
        ent.dwSize = std::mem::size_of_val(&ent) as u32;
        let mut more = Process32FirstW(snap, &mut ent);
        let mut found = false;
        while more != 0 {
            if String::from_utf16_lossy(&ent.szExeFile)
                .trim_end_matches('\0')
                .eq_ignore_ascii_case("aegisub.exe")
            {
                let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, ent.th32ProcessID);
                if !h.is_null() {
                    let mut buf = vec![0u16; 32768];
                    let mut len = buf.len() as u32;
                    if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0 {
                        let path = PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]));
                        found = path.canonicalize().ok() == exe.canonicalize().ok();
                    }
                    CloseHandle(h);
                    if found {
                        break;
                    }
                }
            }
            more = Process32NextW(snap, &mut ent);
        }
        CloseHandle(snap);
        found
    }
}
#[cfg(not(windows))]
fn running(_: &std::path::Path) -> bool {
    true
}

fn launch(host: usize) -> Result<(), String> {
    let exe = home().join("Aegisub").join("aegisub.exe");
    if !running(&exe) && std::env::var_os("KADR_ATTACH").is_none() {
        let mut editor = Command::new(&exe)
            .env("KADR_STUDIO_HWND", host.to_string())
            .env("KADR_BRIDGE", bridge())
            .current_dir(exe.parent().unwrap())
            .spawn()
            .map_err(|e| format!("Aegisub: {e}"))?;
        std::thread::spawn(move || {
            let _ = editor.wait();
        });
    }
    Ok(())
}

struct Client {
    host: usize,
    child: Child,
    out: BufReader<ChildStdout>,
}
impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Client {
    fn connect(host: usize) -> Result<Self, String> {
        std::fs::create_dir_all(bridge()).map_err(|e| e.to_string())?;
        let mut cmd = Command::new(home().join("aegisub-kadr.exe"));
        cmd.env("KADR_STUDIO_HWND", host.to_string());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut child = cmd
            .args(["--live", "--bridge"])
            .arg(bridge())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let out = BufReader::new(child.stdout.take().unwrap());
        Ok(Self { child, out, host })
    }
    fn call(
        &mut self,
        name: &str,
        a: Value,
        img: &mut Option<egui::ColorImage>,
    ) -> Result<Value, String> {
        let req = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":a}});
        let stdin = self.child.stdin.as_mut().unwrap();
        writeln!(stdin, "{req}")
            .and_then(|_| stdin.flush())
            .map_err(|e| e.to_string())?;
        let mut line = String::new();
        self.out.read_line(&mut line).map_err(|e| e.to_string())?;
        let v: Value = serde_json::from_str(&line).map_err(|_| "Нет ответа от MCP")?;
        let result = &v["result"];
        let content = &result["content"];
        let text = content[0]["text"]
            .as_str()
            .ok_or("Некорректный ответ MCP")?;
        if result["isError"] == true {
            return Err(text.into());
        }
        if let Some(data) = content[1]["data"].as_str() {
            let bytes = STANDARD.decode(data).map_err(|e| e.to_string())?;
            let image = image::load_from_memory(&bytes)
                .map_err(|e| e.to_string())?
                .to_rgb8();
            *img = Some(egui::ColorImage::from_rgb(
                [image.width() as usize, image.height() as usize],
                image.as_raw(),
            ));
        }
        let value: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        #[cfg(windows)]
        if let Some(name) = value["mapping"].as_str() {
            *img = Some(crate::host::read(
                name,
                value["width"].as_u64().unwrap_or(0) as usize,
                value["height"].as_u64().unwrap_or(0) as usize,
            )?);
        }
        Ok(value)
    }
    fn execute(
        &mut self,
        op: &str,
        a: Value,
        img: &mut Option<egui::ColorImage>,
    ) -> Result<Value, String> {
        let host = self.host;
        let mut call = |name: &str, args: Value| self.call(name, args, img);
        match op {
            "cue_page" => return call("video_timeline", a),
            "save_timing" => return crate::extra::save_timing(&a, &mut call),
            "media_read" => {
                return call(a["name"].as_str().ok_or("Нет команды")?, a["args"].clone())
            }
            "export" => {
                let v = call("subtitle_export", json!({"format":a["format"]}))?;
                write_new(&a, v["text"].as_str().ok_or("Нет данных")?.as_bytes())?;
                return Ok(a);
            }
            "extract" => {
                let v = call("studio_attachment", a.clone())?;
                let data = STANDARD
                    .decode(v["data"].as_str().ok_or("Нет данных")?)
                    .map_err(|e| e.to_string())?;
                write_new(&a, &data)?;
                return Ok(a);
            }
            "player" => return call("video_player", a),
            "select" => {
                call("project_select", json!({"ids":[a["id"]]}))?;
                if a["video"] == true {
                    return call(
                        "video_player",
                        json!({"action":"seek","time_ms":a["time_ms"],"image":true}),
                    );
                }
                return Ok(Value::Null);
            }
            "wave" => return call("audio_waveform", json!({"bins":4096})),
            "audio_export" => return call("audio_export", a),
            "transcribe" => {
                let wav = std::env::temp_dir().join(format!(
                    "kadr-{}-{}.wav",
                    std::process::id(),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos()
                ));
                call("audio_export", json!({"path":wav}))?;
                let mut args = json!({"wav_path":wav,"model_path":a["model"],"output_path":a["path"],"language":a["language"]});
                for key in [
                    "backend",
                    "gpu_device",
                    "vad",
                    "vad_model_path",
                    "vad_threshold",
                    "vad_min_silence_duration_ms",
                    "vad_min_speech_duration_ms",
                    "translate",
                ] {
                    if !a[key].is_null() {
                        args[key] = a[key].clone();
                    }
                }
                if args["backend"] == "cpu" {
                    args.as_object_mut().unwrap().remove("gpu_device");
                }
                let res = call("whisper_transcribe", args);
                let _ = std::fs::remove_file(wav);
                return res.map(|v| {
                    let result=json!({"output_path":v["output_path"],"backend":v["backend"],"device":v["device"],"fallback_reason":v["fallback_reason"]});
                    #[cfg(feature="smoke")]
                    eprintln!("KADR_WHISPER_RESULT={result}");
                    result
                });
            }
            _ => {}
        }
        let mut snapshot = match op {
            "studio_script" => {
                call("studio_script", a)?;
                call("project_pull", json!({}))?
            }
            "studio_media" => {
                call("studio_media", a)?;
                call("project_pull", json!({}))?
            }
            "resample" => {
                call("studio_resample", a)?;
                call("project_pull", json!({}))?
            }
            "attachment" => {
                call("studio_attachment", a)?;
                call("project_pull", json!({}))?
            }
            "tool" if a["name"] == "project_select" => {
                call("project_select", a["args"].clone())?;
                call("project_pull", json!({}))?
            }
            "edit" | "add" | "delete" | "style" | "tool" | "batch" => {
                let (tool, args) = match op {
                    "edit" => ("ass_edit", json!({"edits":[a]})),
                    "batch" => ("ass_edit", a),
                    "tool" => (a["name"].as_str().ok_or("Нет команды")?, a["args"].clone()),
                    "add" => ("ass_add", a),
                    "style" => ("ass_style", a),
                    _ => ("ass_delete", a),
                };
                call(tool, args)?;
                if let Err(e) = call("project_publish", json!({})) {
                    let _ = call("project_discard", json!({}));
                    return Err(e);
                }
                call("project_pull", json!({}))?
            }
            "connect" => {
                launch(host)?;
                call("project_pull", json!({}))?
            }
            _ => call(op, a)?,
        };
        let mut doc = call("ass_read", json!({"limit":500}))?;
        let mut rows = doc["lines"]
            .take()
            .as_array_mut()
            .map(std::mem::take)
            .unwrap_or_default();
        let total = doc["total"].as_u64().unwrap_or_default() as usize;
        while rows.len() < total {
            let mut page = call("ass_read", json!({"offset":rows.len(),"limit":500}))?;
            let extra = page["lines"]
                .as_array_mut()
                .filter(|v| !v.is_empty())
                .ok_or("Не удалось получить все строки")?;
            rows.append(extra);
        }
        doc["lines"] = Value::Array(rows);
        doc["snapshot"] = snapshot["snapshot"].take();
        if op == "connect" {
            if let Ok(v) = call("font_list", json!({})) {
                doc["fonts"] = v["fonts"].clone();
            }
        }
        if let Some(list) = doc["snapshot"]["actions"].as_array_mut() {
            for (id, key, title) in [
                (64001, "kadr/text", "Обработка текста…"),
                (64002, "kadr/line", "Параметры реплики…"),
                (64003, "kadr/qc", "Проверка качества…"),
                (64004, "kadr/prefs", "Настройки Studio…"),
            ] {
                list.push(json!({"id":id,"key":key,"title":title,"help":title}));
            }
        }
        Ok(doc)
    }
}
pub fn start(ctx: egui::Context, host: usize) -> (SyncSender<Job>, Receiver<Update>) {
    let (tx, rx) = mpsc::sync_channel::<Job>(3);
    let (send, recv) = mpsc::sync_channel(2);
    std::thread::spawn(move || {
        let mut client = None;
        while let Ok((op, a)) = rx.recv() {
            let mut image = None;
            let result = (|| {
                if client.is_none() {
                    client = Some(Client::connect(host)?);
                }
                client.as_mut().unwrap().execute(&op, a, &mut image)
            })();
            if result.is_err()
                && client
                    .as_mut()
                    .is_some_and(|c| !matches!(c.child.try_wait(), Ok(None)))
            {
                client = None;
            }
            if send.send(Update { op, result, image }).is_err() {
                break;
            }
            ctx.request_repaint();
        }
    });
    (tx, recv)
}

fn write_new(args: &Value, data: &[u8]) -> Result<(), String> {
    let path = args["path"].as_str().ok_or("Нет пути")?;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    f.write_all(data)
        .and_then(|_| f.sync_all())
        .map_err(|e| e.to_string())
}
