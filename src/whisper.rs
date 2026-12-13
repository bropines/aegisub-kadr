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
        "description":"Transcribe a local WAV with whisper.cpp (offline). Supply an absolute path to a PCM16 WAV (16 kHz, mono/stereo, max two hours). Choose an installed model by name or absolute model_path. Set vad=true to filter silence with a local Silero model. Use trusted models only. Returns SRT text without changing the open document. Optional output_path creates a new .srt, never overwrites. translate produces English only. Import separately with subtitle_import if requested.",
        "inputSchema":{"type":"object","additionalProperties":false,
          "properties":{
            "wav_path":{"type":"string","minLength":1},
            "model":{"type":"string","pattern":"^[A-Za-z0-9][A-Za-z0-9._-]{0,95}$","description":"Local model ID, e.g. tiny-q5_1 (default), base, small, large-v3-turbo-q5_0. Searches ggml-{id}.bin next to the server, in models/ and in the Kadr user models directory. Omit when using model_path."},
            "model_path":{"type":"string","minLength":1,"description":"Absolute path to a trusted Whisper GGML .bin model. Mutually exclusive with model."},
            "vad":{"type":"boolean","default":false,"description":"Enable local Silero voice activity detection. Requires ggml-silero-v6.2.0.bin or vad_model_path."},
            "vad_model_path":{"type":"string","minLength":1,"description":"Absolute path to a trusted Silero GGML .bin for whisper.cpp. Only used when vad=true."},
            "vad_threshold":{"type":"number","minimum":0,"maximum":1,"default":0.5},
            "vad_min_speech_duration_ms":{"type":"integer","minimum":0,"maximum":60000,"default":250},
            "vad_min_silence_duration_ms":{"type":"integer","minimum":0,"maximum":60000,"default":100},
            "vad_max_speech_duration_s":{"type":"number","minimum":1,"maximum":7200,"description":"Auto-split longer speech. Unlimited by default."},
            "vad_speech_pad_ms":{"type":"integer","minimum":0,"maximum":5000,"default":30},
            "vad_samples_overlap":{"type":"number","minimum":0,"maximum":5,"default":0.1,"description":"Overlap between detected segments in seconds."},
            "language":{"type":"string","pattern":"^(auto|[a-zA-Z]{2,3})$","default":"auto"},
            "translate":{"type":"boolean","default":false},
            "backend":{"type":"string","enum":["auto","cpu","vulkan"],"default":"auto","description":"Bundled Windows auto tries Vulkan then CPU within one timeout. Explicit vulkan requires a confirmed GPU. Custom CLI keeps its defaults in auto."},
            "gpu_device":{"type":"integer","minimum":0,"maximum":255,"default":0,"description":"Zero-based Vulkan device index, ignored on CPU."},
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
const SILERO_HEADER: &[u8] = b"lmgg\x0a\0\0\0silero-16k";

fn check_model(path: &Path, vad: bool) -> Res<()> {
    let mut header = [0; 18];
    input(path, 4 * 1024 * 1024 * 1024)?
        .read_exact(&mut header)
        .map_err(|e| format!("Invalid GGML model {}: {e}", path.display()))?;
    if vad && header != SILERO_HEADER {
        return Err("Expected a whisper.cpp Silero GGML model for vad_model_path".into());
    }
    if !vad && (!header.starts_with(b"lmgg") || header == SILERO_HEADER) {
        return Err("Expected a Whisper GGML .bin model for speech recognition".into());
    }
    Ok(())
}

fn model_dirs() -> Res<Vec<PathBuf>> {
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("Missing executable directory")?;
    let mut dirs = vec![dir.to_owned(), dir.join("models")];
    #[cfg(windows)]
    let data = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(not(windows))]
    let data = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|v| PathBuf::from(v).join(".local/share")));
    if let Some(data) = data.filter(|p| p.is_absolute()) {
        dirs.push(data.join("Kadr/models"));
    }
    Ok(dirs)
}

fn model_path(a: &Value, dirs: &[PathBuf], vad: bool) -> Res<PathBuf> {
    let key = if vad { "vad_model_path" } else { "model_path" };
    if a.get(key).is_some() {
        if !vad && a.get("model").is_some() {
            return Err("Specify either model or model_path".into());
        }
        return file_path(a, key, "bin");
    }
    let id = if vad {
        "silero-v6.2.0"
    } else {
        a.get("model")
            .map_or(Some("tiny-q5_1"), Value::as_str)
            .filter(|s| {
                s.len() <= 96
                    && s.starts_with(|c: char| c.is_ascii_alphanumeric())
                    && s.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
            })
            .ok_or("Invalid model ID, e.g. tiny-q5_1 or base")?
    };
    let file = format!("ggml-{id}.bin");
    dirs.iter().map(|dir| dir.join(&file)).find(|p| p.is_file())
        .ok_or_else(|| format!("Missing {file}. Supply an absolute {key} or install the model in models/ next to the MCP server."))
}

fn configure_vad(cmd: &mut Command, a: &Value, dirs: &[PathBuf]) -> Res<Option<PathBuf>> {
    if !a
        .get("vad")
        .map_or(Some(false), Value::as_bool)
        .ok_or("Expected boolean vad")?
    {
        return Ok(None);
    }
    let model = model_path(a, dirs, true)?;
    check_model(&model, true)?;
    cmd.arg("--vad").arg("--vad-model").arg(&model);
    for (key, max) in [
        ("vad_min_speech_duration_ms", 60000),
        ("vad_min_silence_duration_ms", 60000),
        ("vad_speech_pad_ms", 5000),
    ] {
        if let Some(value) = a.get(key) {
            let n = value
                .as_u64()
                .filter(|n| *n <= max)
                .ok_or_else(|| format!("{key} must be an integer in 0..={max}"))?;
            cmd.arg(format!("--{}", key.replace('_', "-")))
                .arg(n.to_string());
        }
    }
    for (key, min, max) in [
        ("vad_threshold", 0., 1.),
        ("vad_max_speech_duration_s", 1., 7200.),
        ("vad_samples_overlap", 0., 5.),
    ] {
        if let Some(value) = a.get(key) {
            let n = value
                .as_f64()
                .filter(|n| (min..=max).contains(n))
                .ok_or_else(|| format!("{key} must be a number in {min}..={max}"))?;
            cmd.arg(format!("--{}", key.replace('_', "-")))
                .arg(n.to_string());
        }
    }
    Ok(Some(model))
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backend {
    Auto,
    Cpu,
    Vulkan,
}
fn backend_options(a: &Value) -> Res<(Backend, u8)> {
    let backend = match a.get("backend") {
        None => Backend::Auto,
        Some(v) => match v.as_str() {
            Some("auto") => Backend::Auto,
            Some("cpu") => Backend::Cpu,
            Some("vulkan") => Backend::Vulkan,
            _ => return Err("Expected backend auto, cpu or vulkan".into()),
        },
    };
    let index = a
        .get("gpu_device")
        .map_or(Some(0), Value::as_u64)
        .and_then(|n| u8::try_from(n).ok())
        .ok_or("gpu_device must be an integer in 0..=255")?;
    Ok((backend, index))
}

fn vulkan_executable() -> Res<PathBuf> {
    if !cfg!(windows) {
        return Err("Bundled Vulkan requires Windows".into());
    }
    let path = env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("whisper-vulkan.exe");
    if !path.is_file() {
        return Err("Missing whisper-vulkan.exe next to the server".into());
    }
    if !env::var_os("SystemRoot")
        .map(PathBuf::from)
        .is_some_and(|p| p.is_absolute() && p.join("System32").join("vulkan-1.dll").is_file())
    {
        return Err(
            "Missing System32/vulkan-1.dll. Install a Vulkan-capable graphics driver.".into(),
        );
    }
    Ok(path)
}

fn confirmed_device(log: &str) -> Res<String> {
    // A successful CLI exit is not enough: ggml may silently switch to CPU.
    log.lines()
        .find_map(|line| {
            line.strip_prefix("KADR_VULKAN=")
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 512 && !s.chars().any(char::is_control))
        })
        .map(str::to_owned)
        .ok_or_else(|| {
            "Vulkan GPU initialization not confirmed (missing KADR_VULKAN marker)".into()
        })
}

struct Transcript {
    srt: String,
    backend: &'static str,
    device: Option<String>,
    fallback_reason: Option<String>,
}

// Reuse validated audio/model/VAD arguments, never the temporary files from a
// failed GPU run. An external CLI keeps control of acceleration in auto mode.
fn infer(
    mut cpu: Command,
    options: (Backend, u8),
    bundled: bool,
    gpu: impl FnOnce() -> Res<PathBuf>,
    deadline: Instant,
) -> Res<Transcript> {
    let (backend, index) = options;
    let mut fallback_reason = None;
    if backend == Backend::Vulkan || (backend == Backend::Auto && bundled) {
        let attempt = gpu().and_then(|path| {
            let mut cmd = Command::new(path);
            cmd.args(cpu.get_args()).arg("-dev").arg(index.to_string());
            execute(&mut cmd, deadline, true)
        });
        match attempt {
            Ok((srt, device)) => {
                return Ok(Transcript {
                    srt,
                    backend: "vulkan",
                    device,
                    fallback_reason: None,
                })
            }
            Err(reason) if backend == Backend::Vulkan => {
                return Err(format!("Vulkan device {index}: {reason}"))
            }
            Err(reason) => fallback_reason = Some(reason),
        }
    }
    let custom = backend == Backend::Auto && !bundled;
    if !custom {
        cpu.arg("-ng");
    }
    let (srt, _) = execute(&mut cpu, deadline, false).map_err(|e| match &fallback_reason {
        Some(reason) => format!("Vulkan: {reason}. CPU: {e}"),
        None => e,
    })?;
    Ok(Transcript {
        srt,
        backend: if custom { "custom" } else { "cpu" },
        device: None,
        fallback_reason,
    })
}

fn bounded_read(path: &Path, max: u64) -> Res<String> {
    String::from_utf8(bounded_bytes(path, max)?).map_err(|e| format!("Invalid SRT encoding: {e}"))
}
// Windows drivers and the CLI can mix local code pages and UTF-8 in stderr.
fn diagnostics(path: &Path) -> Res<String> {
    Ok(String::from_utf8_lossy(&bounded_bytes(path, MAX_LOG)?).into_owned())
}
fn bounded_bytes(path: &Path, max: u64) -> Res<Vec<u8>> {
    let mut text = Vec::new();
    File::open(path)
        .and_then(|f| f.take(max + 1).read_to_end(&mut text))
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
fn execute(
    cmd: &mut Command,
    deadline: Instant,
    require_gpu: bool,
) -> Res<(String, Option<String>)> {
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
    if Instant::now() >= deadline {
        return Err("whisper-cli timed out".into());
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Cannot start whisper-cli: {e}"))?;
    let status = loop {
        let error = match child.try_wait() {
            Ok(Some(status)) => break status,
            Err(e) => format!("Cannot wait for whisper-cli: {e}"),
            Ok(None) if Instant::now() >= deadline => "whisper-cli timed out".into(),
            Ok(None)
                if fs::metadata(&out).is_ok_and(|m| m.len() > MAX_SRT)
                    || fs::metadata(&log).is_ok_and(|m| m.len() > MAX_LOG) =>
            {
                "whisper-cli exceeded output limits".into()
            }
            Ok(None) => {
                std::thread::sleep(
                    Duration::from_millis(50)
                        .min(deadline.saturating_duration_since(Instant::now())),
                );
                continue;
            }
        };
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    };
    if !status.success() || !out.is_file() {
        let detail = diagnostics(&log).unwrap_or_default();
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
    let device = if require_gpu {
        Some(confirmed_device(&diagnostics(&log)?)?)
    } else {
        None
    };
    Ok((srt, device))
}
pub fn run(a: &Value) -> Res<Value> {
    transcribe(a, executable)
}
fn transcribe(a: &Value, cli: impl FnOnce() -> Res<PathBuf>) -> Res<Value> {
    let wav = file_path(a, "wav_path", "wav")?;
    let dirs = model_dirs()?;
    let model = model_path(a, &dirs, false)?;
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
    let options = backend_options(a)?;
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
    check_model(&model, false)?;
    let exe = cli()?;
    let bundled = cfg!(windows)
        && env::var_os("KADR_WHISPER_CLI").is_none()
        && env::current_exe().is_ok_and(|p| p.with_file_name(CLI) == exe);
    let mut cmd = Command::new(exe);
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
    let vad_model = configure_vad(&mut cmd, a, &dirs)?;
    let Transcript {
        srt,
        backend,
        device,
        fallback_reason,
    } = infer(
        cmd,
        options,
        bundled,
        vulkan_executable,
        Instant::now() + Duration::from_secs(timeout),
    )?;
    if let Some(path) = &output {
        save(path, &srt)?
    }
    Ok(
        json!({"srt":srt,"backend":backend,"device":device,"fallback_reason":fallback_reason,"model_path":model,"vad":vad_model.is_some(),"vad_model_path":vad_model,"output_path":output,"language":language,"translate":translate,"duration_ms":duration_ms}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn device_indexes_and_exact_confirmation() {
        assert_eq!(backend_options(&json!({})).unwrap(), (Backend::Auto, 0));
        assert_eq!(
            backend_options(&json!({"backend":"vulkan","gpu_device":255})).unwrap(),
            (Backend::Vulkan, 255)
        );
        assert_eq!(
            backend_options(&json!({"backend":"cpu","gpu_device":0})).unwrap(),
            (Backend::Cpu, 0)
        );
        for s in [
            "KADR_VULKAN=   \n",
            "error: KADR_VULKAN=bogus",
            "KADR_DEVICE=AMD",
            "",
        ] {
            assert!(confirmed_device(s).is_err());
        }
        assert_eq!(
            confirmed_device("debug\nKADR_VULKAN=Графика 1\r\n").unwrap(),
            "Графика 1"
        );
    }

    #[cfg(unix)]
    #[test]
    fn strict_vulkan_fallback_and_custom_cli() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let script = |name: &str, body: &str| {
            let p = dir.path().join(name);
            fs::write(&p, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
            fs::set_permissions(&p, fs::Permissions::from_mode(0o700)).unwrap();
            p
        };
        let cpu = script(
            "cpu",
            r#"[ "$1" = "-ng" ]
printf "00:00:00,000 --> 00:00:01,000\nCPU" >result.srt"#,
        );
        let gpu = script(
            "gpu",
            r#"[ "$1" = "-dev" ] && [ "$2" = "0" ] || exit 4
echo 'KADR_VULKAN=Test adapter' >&2
printf "00:00:00,000 --> 00:00:01,000\nGPU" >result.srt"#,
        );
        let silent = script(
            "silent",
            r#"printf "00:00:00,000 --> 00:00:01,000\nSilent" >result.srt"#,
        );
        let custom = script(
            "custom",
            r#"[ "$1" = "-np" ]
: >result.srt"#,
        );
        let deadline = Instant::now() + Duration::from_secs(8);
        let run = |mode, index, path: &Path| {
            infer(
                Command::new(&cpu),
                (mode, index),
                true,
                || Ok(path.to_owned()),
                deadline,
            )
        };
        for mode in [Backend::Auto, Backend::Vulkan] {
            let result = run(mode, 0, &gpu).unwrap();
            assert_eq!(result.backend, "vulkan");
            assert_eq!(result.device.as_deref(), Some("Test adapter"));
            assert!(result.fallback_reason.is_none());
            assert!(result.srt.ends_with("GPU"));
        }
        for (index, path) in [(0, &silent), (1, &gpu)] {
            assert!(run(Backend::Vulkan, index, path).is_err());
            let result = run(Backend::Auto, index, path).unwrap();
            assert_eq!(result.backend, "cpu");
            assert!(result.srt.ends_with("CPU"));
            assert!(result.device.is_none() && result.fallback_reason.is_some());
        }
        let never = || panic!("unexpected GPU attempt");
        let result = infer(
            Command::new(&custom),
            (Backend::Auto, 0),
            false,
            never,
            deadline,
        )
        .unwrap();
        assert_eq!(result.backend, "custom");
        let result = infer(Command::new(&cpu), (Backend::Cpu, 0), true, never, deadline).unwrap();
        assert_eq!(result.backend, "cpu");
        assert!(result.fallback_reason.is_none());
        let slow = script("sleep", "exec sleep 3");
        let result = infer(
            Command::new(&cpu),
            (Backend::Auto, 0),
            true,
            || Ok(slow),
            Instant::now() + Duration::from_millis(100),
        );
        assert!(result.err().unwrap().contains("timed out"));
    }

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
        assert!(check_model(&model, false).is_err());
        let base = json!({"wav_path":file,"model_path":model});
        let never = || panic!("invalid invocation reached process launch");
        assert!(transcribe(&base, never).unwrap_err().contains("GGML"));
        fs::write(&model, b"lmggwhisper-header").unwrap();
        for (k, v) in [
            ("backend", json!("cuda")),
            ("backend", Value::Null),
            ("gpu_device", json!(-1)),
            ("gpu_device", json!(256)),
            ("gpu_device", json!(1.5)),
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

    #[test]
    fn local_whisper_and_silero_models() {
        let temp = tempfile::tempdir().unwrap();
        let dirs = [temp.path().join("missing"), temp.path().to_owned()];
        let speech = temp.path().join("ggml-small.en-q5_1.bin");
        let vad = temp.path().join("ggml-silero-v6.2.0.bin");
        fs::write(&speech, b"lmggwhisper-header").unwrap();
        fs::write(&vad, SILERO_HEADER).unwrap();
        assert_eq!(
            model_path(&json!({"model":"small.en-q5_1"}), &dirs, false).unwrap(),
            speech
        );
        assert!(check_model(&speech, true).is_err());
        assert!(check_model(&vad, false).is_err());
        assert!(model_path(&json!({"model_path":speech,"model":"base"}), &dirs, false).is_err());
        for v in ["../secret", r"c:\secret", "./test", "-foo", ""] {
            assert!(model_path(&json!({"model":v}), &dirs, false)
                .unwrap_err()
                .contains("Invalid model ID"));
        }
        let mut cmd = Command::new(CLI);
        assert_eq!(configure_vad(&mut cmd, &json!({}), &dirs).unwrap(), None);
        assert_eq!(cmd.get_args().count(), 0);
        let args = json!({"vad":true,"vad_threshold":0.65,"vad_min_speech_duration_ms":240,"vad_min_silence_duration_ms":150,"vad_max_speech_duration_s":12.5,"vad_speech_pad_ms":0,"vad_samples_overlap":0.2});
        assert_eq!(
            configure_vad(&mut cmd, &args, &dirs).unwrap(),
            Some(vad.clone())
        );
        let flags: Vec<_> = cmd.get_args().map(|arg| arg.to_str().unwrap()).collect();
        assert_eq!(
            flags,
            [
                "--vad",
                "--vad-model",
                vad.to_str().unwrap(),
                "--vad-min-speech-duration-ms",
                "240",
                "--vad-min-silence-duration-ms",
                "150",
                "--vad-speech-pad-ms",
                "0",
                "--vad-threshold",
                "0.65",
                "--vad-max-speech-duration-s",
                "12.5",
                "--vad-samples-overlap",
                "0.2"
            ]
        );
        for (k, v) in [
            ("vad", json!("false")),
            ("vad_threshold", json!(-1)),
            ("vad_min_speech_duration_ms", json!(0.1)),
            ("vad_min_silence_duration_ms", json!(60001)),
            ("vad_max_speech_duration_s", json!(0)),
            ("vad_samples_overlap", json!(6)),
            ("vad_speech_pad_ms", json!(5001)),
            ("vad_model_path", json!("relative.bin")),
        ] {
            let mut bad = args.clone();
            bad[k] = v;
            assert!(configure_vad(&mut Command::new(CLI), &bad, &dirs)
                .unwrap_err()
                .contains(k));
        }
    }

    #[test]
    #[ignore = "requires local whisper-cli, KADR_TEST_WAV=jfk.wav, KADR_TEST_MODEL and KADR_TEST_VAD"]
    fn real_transcription_vad() {
        let vad = env::var("KADR_TEST_VAD").unwrap();
        let a = json!({"wav_path":env::var("KADR_TEST_WAV").unwrap(),"model_path":env::var("KADR_TEST_MODEL").unwrap(),"language":"en","threads":2,"vad":true,"vad_model_path":vad,"vad_threshold":0.45,"vad_min_silence_duration_ms":150});
        let result = run(&a).unwrap();
        assert_eq!(result["vad"], true);
        assert_eq!(result["vad_model_path"], vad);
        let srt = result["srt"].as_str().unwrap();
        assert!(
            srt.contains(" --> ") && srt.to_lowercase().contains("americans"),
            "{srt}"
        );
    }
}
