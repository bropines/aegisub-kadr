//! Published LFS object IDs from huggingface.co/api/models/{repo}/tree/main.
//! A redirect or a changed upstream file cannot replace the pinned digest.
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    Arc, Mutex,
};
use std::thread::JoinHandle;

#[derive(Clone, Copy)]
pub struct Model {
    pub name: &'static str,
    pub file: &'static str,
    pub bytes: u64,
    sha: &'static str,
}
pub const MODELS: [Model; 6] = [
    Model {
        name: "Tiny · Q5",
        file: "ggml-tiny-q5_1.bin",
        bytes: 32152673,
        sha: "818710568da3ca15689e31a743197b520007872ff9576237bda97bd1b469c3d7",
    },
    Model {
        name: "Base",
        file: "ggml-base.bin",
        bytes: 147951465,
        sha: "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
    },
    Model {
        name: "Small",
        file: "ggml-small.bin",
        bytes: 487601967,
        sha: "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b",
    },
    Model {
        name: "Medium",
        file: "ggml-medium.bin",
        bytes: 1533763059,
        sha: "6c14d5adee5f86394037b4e4e8b59f1673b6cee10e3cf0b11bbdbee79c156208",
    },
    Model {
        name: "Large v3",
        file: "ggml-large-v3.bin",
        bytes: 3095033483,
        sha: "64d182b440b98d5203c4f9bd541544d84c605196c4f7b845dfa11fb23594d1e2",
    },
    Model {
        name: "Turbo · v3",
        file: "ggml-large-v3-turbo.bin",
        bytes: 1624555275,
        sha: "1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69",
    },
];
pub const VAD: Model = Model {
    name: "Silero VAD",
    file: "ggml-silero-v6.2.0.bin",
    bytes: 885098,
    sha: "2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987",
};

impl Model {
    pub fn path(self, dir: &Path, home: &Path) -> Option<PathBuf> {
        [
            dir.join(self.file),
            home.join(self.file),
            home.join("models").join(self.file),
        ]
        .into_iter()
        .find(|p| {
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.len() == self.bytes)
        })
    }
    pub fn size(self) -> String {
        match self.bytes {
            0..1_000_000 => format!("{} КБ", self.bytes / 1000),
            1_000_000..1_000_000_000 => format!("{:.0} МБ", self.bytes as f64 / 1e6),
            _ => format!("{:.2} ГБ", self.bytes as f64 / 1e9),
        }
    }
}

#[derive(Default)]
struct State {
    bytes: AtomicU64,
    cancel: AtomicBool,
    child: Mutex<Option<Child>>,
}
impl State {
    fn stop(&self) {
        self.cancel.store(true, Relaxed);
        if let Some(child) = self.child.lock().unwrap().as_mut() {
            let _ = child.kill();
        }
    }
}
pub struct Download {
    pub model: Model,
    state: Arc<State>,
    worker: Option<JoinHandle<Result<PathBuf, String>>>,
}
impl Download {
    pub fn start(model: Model, dir: PathBuf) -> Self {
        let state = Arc::new(State::default());
        let progress = state.clone();
        let worker = std::thread::spawn(move || download(model, &dir, &progress));
        Self {
            model,
            state,
            worker: Some(worker),
        }
    }
    pub fn cancel(&self) {
        self.state.stop();
    }
    pub fn fraction(&self) -> f32 {
        self.state.bytes.load(Relaxed) as f32 / self.model.bytes as f32
    }
    pub fn result(&mut self) -> Option<Result<PathBuf, String>> {
        if !self.worker.as_ref()?.is_finished() {
            return None;
        }
        Some(
            self.worker
                .take()?
                .join()
                .unwrap_or_else(|_| Err("Загрузка прервана".into())),
        )
    }
}
impl Drop for Download {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn save(
    model: Model,
    state: &State,
    mut input: impl Read,
    mut file: impl Write,
) -> Result<(), String> {
    let mut sha = Sha256::new();
    let mut buf = vec![0; 128 * 1024];
    let mut total = 0;
    while !state.cancel.load(Relaxed) {
        let n = input.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > model.bytes {
            return Err("Размер файла превышает ожидаемый".into());
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("Ошибка записи модели: {e}"))?;
        sha.update(&buf[..n]);
        state.bytes.store(total, Relaxed);
    }
    if state.cancel.load(Relaxed) {
        return Err("Загрузка отменена".into());
    }
    if total != model.bytes {
        return Err("Файл загружен не полностью. Повторите загрузку.".into());
    }
    if format!("{:x}", sha.finalize()) != model.sha {
        return Err("Контрольная сумма SHA-256 не совпадает. Файл отклонён.".into());
    }
    Ok(())
}

#[cfg(windows)]
fn curl() -> Command {
    use std::os::windows::process::CommandExt;
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let mut cmd = Command::new(PathBuf::from(root).join("System32").join("curl.exe"));
    cmd.creation_flags(0x08000000);
    cmd
}
#[cfg(not(windows))]
fn curl() -> Command {
    Command::new("curl")
}

struct Partial(PathBuf);
impl Drop for Partial {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn download(model: Model, dir: &Path, state: &State) -> Result<PathBuf, String> {
    fs::create_dir_all(dir).map_err(|e| format!("Ошибка папки моделей: {e}"))?;
    let target = dir.join(model.file);
    let path = target.with_extension(format!("{}.part", std::process::id()));
    let file = File::create_new(&path).map_err(|e| format!("Ошибка создания файла: {e}"))?;
    let part = Partial(path);
    let repository = if model.file == VAD.file {
        "ggml-org/whisper-vad"
    } else {
        "ggerganov/whisper.cpp"
    };
    let url = format!(
        "https://huggingface.co/{repository}/resolve/main/{}",
        model.file
    );
    let mut cmd = curl();
    cmd.args([
        "--disable",
        "--silent",
        "--fail",
        "--location",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--connect-timeout",
        "25",
        "--speed-limit",
        "1024",
        "--speed-time",
        "45",
        &url,
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    let input = {
        let mut slot = state.child.lock().unwrap();
        if state.cancel.load(Relaxed) {
            return Err("Загрузка отменена".into());
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Не удалось запустить curl: {e}"))?;
        let input = child.stdout.take().unwrap();
        *slot = Some(child);
        input
    };
    let result = save(model, state, input, file);
    let mut child = state.child.lock().unwrap().take().unwrap();
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if state.cancel.load(Relaxed) {
        return Err("Загрузка отменена".into());
    }
    if !status.success() && state.bytes.load(Relaxed) == 0 {
        return Err(format!(
            "Hugging Face недоступен (curl {}). Проверьте соединение.",
            status.code().unwrap_or(-1)
        ));
    }
    result?;
    if !status.success() {
        return Err("Не удалось завершить загрузку".into());
    }
    // Never overwrite an existing local model. The link only exposes verified bytes.
    fs::hard_link(&part.0, &target)
        .map_err(|e| format!("Не удалось сохранить {}: {e}", target.display()))?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checks_digest_length_and_cancellation() {
        let model = Model {
            name: "test",
            file: "abc",
            bytes: 3,
            sha: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        };
        let state = State::default();
        for bytes in ["", "ab", "xyz", "abcd"] {
            assert!(save(model, &state, bytes.as_bytes(), Vec::new()).is_err());
        }
        let mut out = Vec::new();
        save(model, &state, "abc".as_bytes(), &mut out).unwrap();
        assert_eq!(out, b"abc");
        state.stop();
        assert!(save(model, &state, "abc".as_bytes(), Vec::new()).is_err());
    }
    #[test]
    #[ignore = "downloads Silero and Whisper Tiny from Hugging Face"]
    fn real_models() {
        let dir = std::env::temp_dir().join(format!("kadr-download-test-{}", std::process::id()));
        for model in [VAD, MODELS[0]] {
            let state = State::default();
            let path = download(model, &dir, &state).unwrap();
            assert_eq!(path.metadata().unwrap().len(), model.bytes);
            eprintln!("Verified {}: {} bytes", model.file, model.bytes);
            fs::remove_file(path).unwrap();
        }
        fs::remove_dir(dir).unwrap();
    }
}
