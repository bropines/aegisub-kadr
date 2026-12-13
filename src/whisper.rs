//! Local whisper.cpp CLI. Reads a WAV, returns SRT, never mutates a draft.
use serde_json::{json, Value};
use std::{
    env,
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const MAX_SRT: u64 = 4 * 1024 * 1024;
const MAX_LOG: u64 = 1024 * 1024;
const MAX_SECONDS: u64 = 7200;
const CLI: &str = if cfg!(windows) {
    "whisper-cli.exe"
} else {
    "whisper-cli"
};
type Res<T> = Result<T, String>;

pub fn tool() -> Value {
    json!({
        "name":"whisper_transcribe",
        "description":"Transcribe a local WAV with whisper.cpp (offline). Supply an absolute path to a PCM16 WAV (16 kHz, mono/stereo, max two hours). Optional model_path overrides ggml-tiny-q5_1.bin next to the server. Use trusted models only. Returns SRT text without changing the open document. Optional output_path creates a new .srt, never overwrites. translate produces English only. Import separately with subtitle_import if requested.",
        "inputSchema":{"type":"object","additionalProperties":false,
          "properties":{
            "wav_path":{"type":"string","minLength":1},
            "model_path":{"type":"string","minLength":1,"description":"Absolute path to a trusted GGML .bin model. Omit to use bundled ggml-tiny-q5_1.bin."},
            "language":{"type":"string","pattern":"^(auto|[a-zA-Z]{2,3})$","default":"auto"},
            "translate":{"type":"boolean","default":false},
            "threads":{"type":"integer","minimum":1,"maximum":32},
            "timeout_sec":{"type":"integer","minimum":1,"maximum":7200,"default":600},
            "output_path":{"type":"string","minLength":1}
          },"required":["wav_path"]}
    })
}

fn number(a: &Value, key: &str, default: u64, max: u64) -> Res<u64> {
    a.get(key)
        .map_or(Some(default), Value::as_u64)
        .filter(|n| (1..=max).contains(n))
        .ok_or_else(|| format!("{key} must be an integer in 1..={max}"))
}
fn file_path(a: &Value, key: &str, ext: &str) -> Res<PathBuf> {
    let s = a[key]
        .as_str()
        .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
        .ok_or_else(|| format!("Invalid {key}"))?;
    let path = crate::native(s);
    if !path.is_absolute()
        || !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(ext))
    {
        return Err(format!("{key} must be an absolute .{ext} path"));
    }
    Ok(path)
}
fn input(path: &Path, max: u64) -> Res<File> {
    let meta = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > max {
        return Err(format!(
            "Expected a nonempty regular file up to {max} bytes: {}",
            path.display()
        ));
    }
    File::open(path).map_err(|e| e.to_string())
}
fn check_model(path: &Path) -> Res<()> {
    let mut file = input(path, 4 * 1024 * 1024 * 1024)?;
    let mut header = [0; 4];
    file.read_exact(&mut header)
        .map_err(|e| format!("Invalid model: {e}"))?;
    if &header != b"lmgg" {
        return Err("Expected a whisper.cpp GGML .bin model".into());
    }
    Ok(())
}

// Read only chunk headers. WAV files produced by FFmpeg may contain LIST/JUNK chunks.
fn check_wav(path: &Path) -> Res<u64> {
    let mut file = input(path, MAX_SECONDS * 64000 + 1024 * 1024)?;
    let mut head = [0; 12];
    let invalid = "Expected PCM16 WAV at 16000 Hz, mono or stereo";
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    file.read_exact(&mut head).map_err(|_| invalid)?;
    if &head[..4] != b"RIFF" || &head[8..] != b"WAVE" {
        return Err(invalid.into());
    }
    let mut offset = 12u64;
    let mut frame_size = None;
    let mut samples = None;
    for _ in 0..1024 {
        if offset == len {
            break;
        }
        file.seek(SeekFrom::Start(offset))
            .map_err(|e| e.to_string())?;
        let mut chunk = [0; 8];
        file.read_exact(&mut chunk).map_err(|_| invalid)?;
        let size = u32::from_le_bytes(chunk[4..8].try_into().unwrap()) as u64;
        offset += 8 + size + size % 2;
        if offset > len {
            return Err("Truncated WAV chunk".into());
        }
        match &chunk[..4] {
            b"fmt " => {
                if size < 16 || frame_size.is_some() {
                    return Err(invalid.into());
                }
                let mut fmt = [0; 16];
                file.read_exact(&mut fmt).map_err(|_| invalid)?;
                let word = |i: usize| u16::from_le_bytes([fmt[i], fmt[i + 1]]);
                if word(0) != 1
                    || !(1..=2).contains(&word(2))
                    || u32::from_le_bytes(fmt[4..8].try_into().unwrap()) != 16000
                    || word(12) != 2 * word(2)
                    || word(14) != 16
                {
                    return Err(invalid.into());
                }
                frame_size = Some(word(12) as u64);
            }
            b"data" => {
                let step = frame_size.ok_or(invalid)?;
                if samples.is_some()
                    || size == 0
                    || size % step != 0
                    || size / step > MAX_SECONDS * 16000
                {
                    return Err("Invalid audio data or WAV exceeds two hours".into());
                }
                samples = Some(size / step);
            }
            _ => {}
        }
    }
    if offset != len {
        return Err("Too many WAV chunks".into());
    }
    Ok(samples.ok_or(invalid)? / 16)
}

fn executable() -> Res<PathBuf> {
    if let Some(value) = env::var_os("KADR_WHISPER_CLI") {
        let path = PathBuf::from(value);
        if path.is_absolute()
            && path.is_file()
            && (!cfg!(windows)
                || path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("exe")))
        {
            return Ok(path);
        }
        return Err("KADR_WHISPER_CLI must point to an absolute executable path".into());
    }
    if let Ok(exe) = env::current_exe() {
        let sibling = exe.with_file_name(CLI);
        if sibling.is_file() {
            return Ok(sibling);
        }
    }
    if let Some(path) = env::var_os("PATH") {
        for dir in env::split_paths(&path).filter(|p| p.is_absolute()) {
            let candidate = dir.join(CLI);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(format!(
        "Install {CLI} next to the server or set KADR_WHISPER_CLI"
    ))
}

fn bounded_read(path: &Path, max: u64) -> Res<String> {
    let mut text = String::new();
    File::open(path)
        .and_then(|f| f.take(max + 1).read_to_string(&mut text))
        .map_err(|e| format!("Cannot read whisper output: {e}"))?;
    if text.len() as u64 > max {
        return Err("Whisper output too large".into());
    }
    Ok(text)
}
fn save(path: &Path, text: &str) -> Res<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().ok_or("Missing output parent")?)
        .map_err(|e| e.to_string())?;
    tmp.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    tmp.persist_noclobber(path)
        .map_err(|e| format!("Cannot create new SRT: {e}"))?;
    Ok(())
}
fn execute(cmd: &mut Command, timeout: Duration) -> Res<String> {
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let log = tmp.path().join("log");
    let out = tmp.path().join("result.srt");
    let stderr = File::create(&log).map_err(|e| e.to_string())?;
    cmd.current_dir(tmp.path())
        .args(["-np", "-osrt", "-of", "result"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let start = Instant::now();
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Cannot start whisper-cli: {e}"))?;
    let status = loop {
        let error = match child.try_wait() {
            Ok(Some(status)) => break status,
            Err(e) => format!("Cannot wait for whisper-cli: {e}"),
            Ok(None) if start.elapsed() >= timeout => "whisper-cli timed out".into(),
            Ok(None)
                if fs::metadata(&out).is_ok_and(|m| m.len() > MAX_SRT)
                    || fs::metadata(&log).is_ok_and(|m| m.len() > MAX_LOG) =>
            {
                "whisper-cli exceeded output limits".into()
            }
            Ok(None) => {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
        };
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    };
    if !status.success() || !out.is_file() {
        let detail = bounded_read(&log, MAX_LOG).unwrap_or_default();
        let start = detail.char_indices().rev().nth(1199).map_or(0, |(i, _)| i);
        return Err(format!(
            "No successful whisper-cli result ({status}): {}",
            detail[start..].trim()
        ));
    }
    let srt = bounded_read(&out, MAX_SRT)?;
    if !srt.trim().is_empty() && !srt.contains(" --> ") {
        return Err("Invalid SRT output".into());
    }
    Ok(srt)
}
pub fn run(a: &Value) -> Res<Value> {
    transcribe(a, executable)
}
fn transcribe(a: &Value, cli: impl FnOnce() -> Res<PathBuf>) -> Res<Value> {
    let wav = file_path(a, "wav_path", "wav")?;
    let model = if a.get("model_path").is_some() {
        file_path(a, "model_path", "bin")?
    } else {
        let bundled = env::current_exe()
            .map_err(|e| e.to_string())?
            .with_file_name("ggml-tiny-q5_1.bin");
        if !bundled.is_file() {
            return Err("No bundled ggml-tiny-q5_1.bin. Supply an absolute model_path or install the model next to the MCP server.".into());
        }
        bundled
    };
    let language = a
        .get("language")
        .map_or(Some("auto"), Value::as_str)
        .filter(|s| {
            *s == "auto"
                || ((2..=3).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_alphabetic()))
        })
        .ok_or("Expected auto or two/three-letter language code")?
        .to_ascii_lowercase();
    let translate = a
        .get("translate")
        .map_or(Some(false), Value::as_bool)
        .ok_or("Expected boolean translate")?;
    let threads = number(
        a,
        "threads",
        std::thread::available_parallelism().map_or(1, |v| v.get().min(4)) as u64,
        32,
    )?;
    let timeout = number(a, "timeout_sec", 600, 7200)?;
    let output = a
        .get("output_path")
        .map(|_| file_path(a, "output_path", "srt"))
        .transpose()?;
    if let Some(path) = &output {
        if path.try_exists().map_err(|e| e.to_string())? {
            return Err("SRT already exists; choose a new output_path".into());
        }
        if !path.parent().is_some_and(|d| d.is_dir()) {
            return Err("Missing output directory".into());
        }
    }
    let duration_ms = check_wav(&wav)?;
    check_model(&model)?;
    let mut cmd = Command::new(cli()?);
    cmd.arg("-m")
        .arg(&model)
        .arg("-f")
        .arg(wav)
        .arg("-l")
        .arg(&language)
        .arg("-t")
        .arg(threads.to_string());
    if translate {
        cmd.arg("-tr");
    }
    let srt = execute(&mut cmd, Duration::from_secs(timeout))?;
    if let Some(path) = &output {
        save(path, &srt)?
    }
    Ok(
        json!({"srt":srt,"model_path":model,"output_path":output,"language":language,"translate":translate,"duration_ms":duration_ms}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wav() -> Vec<u8> {
        let mut v = b"RIFF".to_vec();
        v.extend(68u32.to_le_bytes());
        v.extend(b"WAVEfmt ");
        v.extend(16u32.to_le_bytes());
        v.extend([1, 0, 1, 0]);
        v.extend(16000u32.to_le_bytes());
        v.extend(32000u32.to_le_bytes());
        v.extend([2, 0, 16, 0]);
        v.extend(b"data");
        v.extend(32u32.to_le_bytes());
        v.extend([0; 32]);
        v
    }

    #[test]
    fn rejects_bad_input_before_launch() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("input test.wav");
        let model = dir.path().join("trusted.bin");
        fs::write(&file, wav()).unwrap();
        assert_eq!(check_wav(&file).unwrap(), 1);
        fs::write(&model, b"bad!").unwrap();
        assert!(check_model(&model).is_err());
        let base = json!({"wav_path":file,"model_path":model});
        let never = || panic!("invalid invocation reached process launch");
        assert!(transcribe(&base, never).unwrap_err().contains("GGML"));
        fs::write(&model, b"lmgg").unwrap();
        for (k, v) in [
            ("language", json!("ja -m a")),
            ("timeout_sec", json!(0)),
            ("threads", json!(33)),
            ("translate", json!("false")),
            ("output_path", json!("relative.srt")),
        ] {
            let mut args = base.clone();
            args[k] = v;
            assert!(transcribe(&args, never).is_err());
        }
        let mut data = wav();
        data[24] = 1;
        fs::write(&file, data).unwrap();
        assert!(transcribe(&base, never).is_err());
        fs::write(&file, &wav()[..60]).unwrap();
        assert!(check_wav(&file).is_err());
    }

    #[test]
    fn bounded_srt_no_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("output.srt");
        save(&file, "Привет").unwrap();
        assert!(save(&file, "overwrite").is_err());
        assert_eq!(bounded_read(&file, 12).unwrap(), "Привет");
        assert!(bounded_read(&file, 11).is_err());
    }

    #[test]
    fn malformed_tool_arguments() {
        assert_eq!(tool()["name"], "whisper_transcribe");
        assert_eq!(tool()["inputSchema"]["required"], json!(["wav_path"]));
        assert!(run(&json!({})).unwrap_err().contains("wav_path"));
    }

    #[test]
    #[ignore = "requires local whisper-cli, KADR_TEST_WAV=jfk.wav and KADR_TEST_MODEL"]
    fn real_transcription() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test output.srt");
        let a = json!({"wav_path":env::var("KADR_TEST_WAV").unwrap(),"model_path":env::var("KADR_TEST_MODEL").unwrap(),"output_path":path,"language":"en","threads":2});
        let result = run(&a).unwrap();
        let saved = fs::read_to_string(path).unwrap();
        assert_eq!(result["srt"], saved);
        assert!(saved.contains(" --> ") && saved.to_lowercase().contains("americans"));
        assert!(run(&a).unwrap_err().contains("already exists"));
    }
}
