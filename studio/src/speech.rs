use super::*;
mod models;
use models::{Download, Model, MODELS, VAD};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, TryRecvError};

const LANGUAGES: &[(&str, &str)] = &[
    ("auto", "Автоопределение"),
    ("ru", "Русский"),
    ("en", "Английский"),
    ("ja", "Японский"),
    ("zh", "Китайский"),
    ("ko", "Корейский"),
    ("be", "Белорусский"),
    ("uk", "Украинский"),
    ("de", "Немецкий"),
    ("fr", "Французский"),
    ("es", "Испанский"),
    ("it", "Итальянский"),
    ("pt", "Португальский"),
    ("tr", "Турецкий"),
    ("pl", "Польский"),
    ("ar", "Арабский"),
    ("hi", "Хинди"),
    ("nl", "Нидерландский"),
    ("fi", "Финский"),
    ("cs", "Чешский"),
    ("sv", "Шведский"),
    ("th", "Тайский"),
    ("vi", "Вьетнамский"),
];
const OK: Color32 = Color32::from_rgb(135, 209, 171);
const WARN: Color32 = Color32::from_rgb(246, 180, 132);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Engine {
    #[default]
    Auto,
    Cpu,
    Vulkan,
}
impl Engine {
    fn id(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Cpu => "cpu",
            Self::Vulkan => "vulkan",
        }
    }
    fn from_settings(opts: &Value) -> Self {
        match opts["backend"].as_str() {
            Some("cpu") => Self::Cpu,
            Some("vulkan") => Self::Vulkan,
            _ => Self::Auto,
        }
    }
}

type Devices = Result<Vec<String>, String>;

fn parse_devices(bytes: &[u8]) -> Devices {
    let output = String::from_utf8_lossy(bytes);
    let mut devices = vec![];
    for name in output
        .lines()
        .filter_map(|s| s.strip_prefix("KADR_DEVICE="))
        .take(256)
    {
        // Keep duplicate and unnamed devices: their positions are Vulkan indices.
        let name = name.trim();
        devices.push(if name.is_empty() {
            format!("GPU {}", devices.len())
        } else {
            name.to_owned()
        });
    }
    if devices.is_empty() {
        Err("Видеокарты Vulkan не найдены".into())
    } else {
        Ok(devices)
    }
}

fn detect_devices(home: &Path) -> Devices {
    let cli = home.join("whisper-vulkan.exe");
    if !cli.is_file() {
        return Err("Нет whisper-vulkan.exe в папке Studio".into());
    }
    let loader = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .is_some_and(|p| p.join("System32/vulkan-1.dll").is_file());
    if !loader {
        return Err("Нет Vulkan Runtime. Проверьте драйвер видеокарты".into());
    }
    let mut cmd = Command::new(cli);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.arg("--kadr-devices").current_dir(home);
    probe(&mut cmd, Duration::from_secs(5))
}

fn probe(cmd: &mut Command, timeout: Duration) -> Devices {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Ошибка запуска Vulkan • {e}"))?;
    let start = Instant::now();
    let mut pipe = child.stdout.take().unwrap().take(128 * 1024 + 1);
    // Drain concurrently so a full stdout pipe cannot block the timeout.
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = vec![];
        let result = pipe.read_to_end(&mut bytes).map(|_| bytes);
        let _ = tx.send(result);
    });
    let failed = "Не удалось опросить Vulkan";
    let timed_out = "Истекло время проверки Vulkan";
    loop {
        match child.try_wait() {
            Ok(Some(exit)) if !exit.success() => return Err(failed.into()),
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(25)),
            status => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(if status.is_err() { failed } else { timed_out }.into());
            }
        }
    }
    let bytes = rx
        .recv_timeout(timeout.saturating_sub(start.elapsed()))
        .map_err(|_| timed_out)?
        .map_err(|_| failed)?;
    if bytes.len() > 128 * 1024 {
        return Err(failed.into());
    }
    parse_devices(&bytes)
}

pub(crate) struct Speech {
    root: PathBuf,
    loaded: bool,
    visible: bool,
    paths: [Option<PathBuf>; 6],
    vad_path: PathBuf,
    vad: bool,
    threshold: f32,
    silence: u32,
    speech: u32,
    translate: bool,
    engine: Engine,
    gpu_device: u8,
    devices: Option<Devices>,
    scan: Option<mpsc::Receiver<Devices>>,
    download: Option<Download>,
    notice: Option<(String, Color32)>,
}
impl Default for Speech {
    fn default() -> Self {
        let root = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .map(|p| p.join("Kadr"))
            .unwrap_or_else(backend::home);
        #[cfg(feature = "smoke")]
        let root = if std::env::args().len() == 4 {
            backend::home()
        } else {
            root
        };
        Self {
            root,
            loaded: false,
            visible: false,
            paths: Default::default(),
            vad_path: PathBuf::new(),
            vad: false,
            threshold: 0.5,
            silence: 100,
            speech: 250,
            translate: false,
            engine: Default::default(),
            gpu_device: 0,
            devices: None,
            scan: None,
            download: None,
            notice: None,
        }
    }
}
fn section(ui: &mut Ui, title: &str) {
    ui.label(RichText::new(title).strong().color(WHITE).size(14.));
}
fn card(ui: &mut Ui, draw: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(BG)
        .corner_radius(8)
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            draw(ui);
        });
}
fn right(ui: &mut Ui, draw: impl FnOnce(&mut Ui)) {
    ui.with_layout(Layout::right_to_left(Align::Center), draw);
}

impl Speech {
    fn directory(&self) -> PathBuf {
        self.root.join("models")
    }
    fn open(&mut self, model: &mut String, language: &mut String) {
        let dir = self.directory();
        let home = backend::home();
        self.paths = MODELS.map(|m| m.path(&dir, &home));
        if !self.loaded {
            self.loaded = true;
            if let Some(opts) = fs::read(self.root.join("speech.json"))
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            {
                if let Some(path) = opts["model"]
                    .as_str()
                    .filter(|s| Path::new(s).is_absolute())
                {
                    *model = path.to_owned();
                }
                if let Some(lang) = opts["language"]
                    .as_str()
                    .filter(|s| LANGUAGES.iter().any(|(id, _)| id == s))
                {
                    *language = lang.to_owned();
                }
                if let Some(path) = opts["vad_model_path"]
                    .as_str()
                    .filter(|s| Path::new(s).is_absolute())
                {
                    self.vad_path = path.into();
                }
                self.translate = opts["translate"] == true;
                self.engine = Engine::from_settings(&opts);
                self.gpu_device = opts["gpu_device"]
                    .as_u64()
                    .and_then(|n| u8::try_from(n).ok())
                    .unwrap_or_default();
                self.vad = opts["vad"] == true;
                self.threshold = opts["vad_threshold"]
                    .as_f64()
                    .unwrap_or(0.5)
                    .clamp(0.01, 0.99) as f32;
                self.silence = opts["vad_min_silence_duration_ms"]
                    .as_u64()
                    .unwrap_or(100)
                    .min(60000) as u32;
                self.speech = opts["vad_min_speech_duration_ms"]
                    .as_u64()
                    .unwrap_or(250)
                    .min(60000) as u32;
            }
        }
        if self.vad_path.as_os_str().is_empty() {
            self.vad_path = VAD.path(&dir, &home).unwrap_or_default();
        }
        if !Path::new(model).is_file() && leaf(model) == MODELS[0].file {
            if let Some(p) = self.paths.iter().flatten().next() {
                *model = p.to_string_lossy().into();
            }
        }
    }

    fn settings(&self, model: &str, language: &str) -> Value {
        json!({"backend":self.engine.id(),"gpu_device":self.gpu_device,"model":model,"language":language,"vad":self.vad,"vad_model_path":self.vad_path,
            "vad_threshold":self.threshold,"vad_min_speech_duration_ms":self.speech,
            "vad_min_silence_duration_ms":self.silence,"translate":self.translate})
    }
    fn persist(&self, model: &str, language: &str) -> std::io::Result<()> {
        fs::create_dir_all(&self.root)?;
        let tmp = self.root.join(format!("speech-{}.tmp", std::process::id()));
        fs::write(&tmp, self.settings(model, language).to_string())?;
        fs::rename(tmp, self.root.join("speech.json"))
    }
    fn poll(&mut self, ctx: &Context, model: &mut String) {
        if let Some(scan) = &self.scan {
            let result = match scan.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Disconnected) => Some(Err("Проверка Vulkan прервана".into())),
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                    None
                }
            };
            if let Some(result) = result {
                if result
                    .as_ref()
                    .is_ok_and(|list| self.gpu_device as usize >= list.len())
                {
                    self.gpu_device = 0;
                }
                self.devices = Some(result);
                self.scan = None;
            }
        }
        let Some(job) = self.download.as_mut() else {
            return;
        };
        let Some(result) = job.result() else {
            ctx.request_repaint_after(Duration::from_millis(125));
            return;
        };
        let m = job.model;
        self.download = None;
        self.notice = Some(match result {
            Err(e) => (e, WARN),
            Ok(path) => {
                if m.file == VAD.file {
                    self.vad_path = path;
                    self.vad = true;
                } else if let Some(idx) = MODELS.iter().position(|v| v.file == m.file) {
                    self.paths[idx] = Some(path.clone());
                    // Avoid changing a chosen model behind a closed dialog.
                    if self.visible {
                        *model = path.to_string_lossy().into();
                    }
                }
                (format!("{} загружена. SHA-256 совпадает.", m.name), OK)
            }
        });
    }
    fn scan_devices(&mut self, ctx: &Context) {
        if self.scan.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.scan = Some(rx);
        self.devices = None;
        std::thread::spawn(move || {
            let _ = tx.send(detect_devices(&backend::home()));
        });
        ctx.request_repaint();
    }
    fn engine_panel(&mut self, ui: &mut Ui) {
        card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                section(ui, "Обработка");
                ui.selectable_value(&mut self.engine, Engine::Auto, "Авто")
                    .on_hover_text("Сначала Vulkan, при недоступности — процессор");
                ui.selectable_value(&mut self.engine, Engine::Cpu, "CPU")
                    .on_hover_text("Только процессор");
                ui.selectable_value(&mut self.engine, Engine::Vulkan, "GPU · Vulkan")
                    .on_hover_text("Только выбранная видеокарта, без перехода на CPU");
                if self.engine != Engine::Cpu
                    && ui
                        .add_enabled(self.scan.is_none(), Button::new("Обновить"))
                        .on_hover_text("Проверить видеокарты ещё раз")
                        .clicked()
                {
                    self.scan_devices(ui.ctx());
                }
            });
            if self.engine == Engine::Cpu {
                return;
            }
            if self.devices.is_none() && self.scan.is_none() {
                self.scan_devices(ui.ctx())
            }
            match self.devices.as_ref() {
                None => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(label("Проверяю доступность Vulkan…"));
                    });
                }
                Some(Ok(list)) => {
                    ui.horizontal(|ui| {
                        ui.label(label("Видеокарта")).on_hover_text("Выберите адаптер для Whisper. Для крупных моделей потребуется больше видеопамяти.");
                        let selected = self.gpu_device as usize;
                        ComboBox::from_id_salt("whisper-gpu")
                            .width((ui.available_width() - 4.).max(125.))
                            .truncate()
                            .selected_text(format!("{} · {}", selected, list[selected]))
                            .show_ui(ui, |ui| {
                                for (i, name) in list.iter().enumerate() {
                                    ui.selectable_value(
                                        &mut self.gpu_device,
                                        i as u8,
                                        format!("{i} · {name}"),
                                    );
                                }
                            })
                            .response
                            .on_hover_text(&list[selected]);
                    });
                }
                Some(Err(message)) => {
                    let suffix = if self.engine == Engine::Auto {
                        ". Будет использован CPU."
                    } else {
                        ". Выберите «Авто» или CPU."
                    };
                    ui.label(
                        RichText::new(format!("{message}{suffix}"))
                            .size(12.)
                            .color(WARN),
                    );
                }
            }
        });
    }
    fn fetch(&mut self, ui: &mut Ui, m: Model) {
        if self
            .download
            .as_ref()
            .is_some_and(|job| job.model.file == m.file)
        {
            ui.spinner();
        } else if ui
            .add_enabled(self.download.is_none(), Button::new("Скачать"))
            .on_hover_text(format!(
                "Загрузить {} с Hugging Face и проверить SHA-256",
                m.file
            ))
            .clicked()
        {
            self.notice = None;
            self.download = Some(Download::start(m, self.directory()));
            ui.ctx().request_repaint();
        }
    }
    fn library(&mut self, ui: &mut Ui, model: &mut String) {
        ui.horizontal(|ui| {
            section(ui, "Модель Whisper");
            right(ui, |ui| {
                if ui
                    .button("Свой файл…")
                    .on_hover_text("Выбрать локальную модель whisper.cpp в формате GGML")
                    .clicked()
                {
                    if let Some(p) = picker::pick("model") {
                        *model = p;
                    }
                }
            });
        });
        let hints = [
            "Быстрая проверка",
            "Лёгкая",
            "Баланс скорости и качества",
            "Для сложной речи",
            "Максимальное качество",
            "Быстрый вариант Large",
        ];
        let mut known = false;
        card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            for (i, m) in MODELS.iter().enumerate() {
                ui.horizontal(|ui| {
                    let selected = self.paths[i].as_deref() == Some(Path::new(model));
                    known |= selected;
                    let installed = self.paths[i].is_some();
                    let width = ui.available_width();
                    let response = ui
                        .allocate_ui(vec2(118., 24.), |ui| {
                            ui.add_enabled(
                                installed,
                                RadioButton::new(
                                    selected,
                                    RichText::new(m.name).color(if selected {
                                        ACCENT
                                    } else {
                                        WHITE
                                    }),
                                ),
                            )
                        })
                        .inner;
                    if let Some(p) = &self.paths[i] {
                        if response.on_hover_text(p.display().to_string()).clicked() {
                            *model = p.to_string_lossy().into();
                        }
                    }
                    if width > 423. {
                        ui.add_space((ui.available_width() - width + 115.).max(0.));
                        ui.label(label(hints[i]));
                    }
                    ui.add_space((ui.available_width() - 136.).max(0.));
                    ui.label(label(m.size()));
                    ui.add_space((ui.available_width() - 72.).max(0.));
                    if installed {
                        ui.label(
                            RichText::new(if selected {
                                "Выбрана"
                            } else {
                                "Готова"
                            })
                            .color(if selected { ACCENT } else { OK })
                            .size(12.),
                        );
                    } else {
                        self.fetch(ui, *m);
                    }
                });
            }
        });
        if !known {
            ui.label(RichText::new(format!("Файл: {}", short(leaf(model), 55))).color(ACCENT))
                .on_hover_text(model.as_str());
        }
    }
    fn vad_panel(&mut self, ui: &mut Ui) {
        let available = self.vad_path.is_file();
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.vad, "Детектор речи · Silero VAD")
                    .on_hover_text("Пропускает участки без речи перед распознаванием");
                right(ui, |ui| {
                    if !available {
                        let size = ui.available_width() > 188.;
                        self.fetch(ui, VAD);
                        if size {
                            let (bounds, _) =
                                ui.allocate_exact_size(vec2(51., 20.), Sense::hover());
                            ui.painter().text(
                                bounds.left_center(),
                                Align2::LEFT_CENTER,
                                VAD.size(),
                                FontId::proportional(12.),
                                MUTED,
                            );
                        }
                    }
                    if ui
                        .button("Файл…")
                        .on_hover_text("Выбрать локальный ggml-silero-*.bin")
                        .clicked()
                    {
                        if let Some(p) = picker::pick("model") {
                            self.vad_path = p.into();
                            self.vad = true;
                        }
                    }
                });
            });
            if available {
                ui.label(label(leaf(self.vad_path.to_str().unwrap_or(""))))
                    .on_hover_text(self.vad_path.display().to_string());
            }
            if self.vad && available {
                ui.horizontal_wrapped(|ui| {
                    ui.label(label("Порог"));
                    ui.add(
                        DragValue::new(&mut self.threshold)
                            .range(0.01..=0.99)
                            .speed(0.01)
                            .fixed_decimals(2),
                    )
                    .on_hover_text("Повышайте порог, чтобы отсечь больше шума");
                    ui.label(label("Мин. речь")).on_hover_text("Более короткие фрагменты будут пропущены. Уменьшите значение для коротких реплик.");
                    ui.add(
                        DragValue::new(&mut self.speech)
                            .range(0..=60000)
                            .suffix(" мс"),
                    );
                    ui.label(label("Мин. пауза")).on_hover_text("Пауза такой длины разделяет фрагменты речи. Увеличьте значение, если фразы дробятся.");
                    ui.add(
                        DragValue::new(&mut self.silence)
                            .range(0..=60000)
                            .suffix(" мс"),
                    );
                    if ui.small_button("Сброс").clicked() {
                        self.threshold = 0.5;
                        self.silence = 100;
                        self.speech = 250;
                    }
                });
            }
        });
    }
    fn progress(&self, ui: &mut Ui) {
        if let Some(d) = &self.download {
            ui.horizontal(|ui| {
                ui.label(d.model.name);
                if ui.button("Отменить").clicked() {
                    d.cancel();
                }
                ui.add(
                    ProgressBar::new(d.fraction())
                        .show_percentage()
                        .fill(ACCENT),
                );
            });
        } else if let Some((notice, c)) = &self.notice {
            ui.label(RichText::new(notice).size(12.).color(*c));
        } else {
            ui.label(label("Загрузки с Hugging Face проверяются по SHA-256."))
                .on_hover_text(self.directory().display().to_string());
        }
    }
}
impl Studio {
    pub(crate) fn draw_speech(&mut self, ctx: &Context) {
        self.speech.poll(ctx, &mut self.model);
        if !self.whisper {
            self.speech.visible = false;
            return;
        }
        let audio = self.file("audio").to_owned();
        let model = &mut self.model;
        let language = &mut self.language;
        let speech = &mut self.speech;
        if !speech.visible {
            speech.open(model, language);
            speech.visible = true;
            if speech.engine != Engine::Cpu {
                speech.scan_devices(ctx);
            }
        }
        let mut open = true;
        let mut done = None;
        let mut close = false;
        let screen = ctx.screen_rect();
        Window::new("Распознавание речи · Whisper")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_width((screen.width() - 48.).clamp(345., 545.));
                ScrollArea::vertical()
                    .max_height((screen.height() - 183.).max(120.))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(label("Аудио"));
                            ui.add(
                                Label::new(if audio.is_empty() {
                                    "Нет дорожки"
                                } else {
                                    leaf(&audio)
                                })
                                .truncate(),
                            )
                            .on_hover_text(&audio);
                        });
                        CollapsingHeader::new("Как получить субтитры").show(ui,|ui|{
                            ui.label("1. Подключите аудио и выберите модель. Для пробы подойдёт Tiny, для более точного текста — Small или крупнее.");
                            ui.label("2. Укажите язык речи. В режиме «Авто» Whisper попробует видеокарту и при необходимости перейдёт на процессор.");
                            ui.label("3. Для записей с длинными паузами включите Silero VAD. Если пропадают короткие слова, уменьшите минимальную длительность речи.");
                            ui.label("4. Сохраните результат в новый SRT и проверьте его перед импортом. Открытые субтитры сохранятся без изменений.");
                        });
                        speech.library(ui, model);
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Язык").on_hover_text("Если язык речи известен, укажите его для всей записи. Это особенно полезно на коротких фрагментах.");
                            ComboBox::from_id_salt("whisper-language")
                                .width(165.)
                                .selected_text(
                                    LANGUAGES
                                        .iter()
                                        .find(|(id, _)| id == language)
                                        .map_or("Автоопределение", |(_, s)| *s),
                                )
                                .show_ui(ui, |ui| {
                                    for &(id, name) in LANGUAGES {
                                        ui.selectable_value(language, id.into(), name);
                                    }
                                });
                            let turbo = leaf(model).contains("turbo");
                            if turbo {
                                speech.translate = false;
                            }
                            ui.add_enabled(
                                !turbo,
                                Checkbox::new(&mut speech.translate, "Перевести на английский"),
                            )
                            .on_hover_text("В SRT попадёт английский перевод вместо расшифровки на языке записи")
                            .on_disabled_hover_text("Для перевода выберите другую модель");
                        });
                        speech.engine_panel(ui);
                        speech.vad_panel(ui);
                        speech.progress(ui);
                    });
                        ui.separator();
                        let warning = if audio.is_empty() {
                            Some("Подключите аудио. Модели можно скачать заранее.")
                        } else if !Path::new(model).is_file() {
                            Some("Скачайте модель или выберите существующий файл GGML.")
                        } else if speech.engine == Engine::Vulkan
                            && !matches!(speech.devices, Some(Ok(_)))
                        {
                            Some("Для запуска в режиме Vulkan нужна доступная видеокарта.")
                        } else if speech.vad && !speech.vad_path.is_file() {
                            Some("Скачайте Silero или отключите детектор речи.")
                        } else {
                            None
                        };
                        if let Some(text) = warning {
                            ui.label(RichText::new(text).size(12.).color(WARN));
                        } else {
                            ui.label(label(
                                "Обработка на компьютере. Результат сохранится в новом файле SRT.",
                            ));
                        }
                        ui.horizontal(|ui| {
                            right(ui, |ui| {
                                if ui
                                    .add_enabled_ui(warning.is_none(), |ui| {
                                        primary(ui, "Распознать и сохранить SRT…")
                                    })
                                    .inner
                                {
                                    if let Some(path) = picker::pick("save_srt") {
                                        let mut args = speech.settings(model, language);
                                        args["path"] = Value::String(path);
                                        done = Some(args);
                                    }
                                }
                                close = button(ui, "Закрыть");
                            })
                        });
            });
        if !open
            || close
            || done.is_some()
            || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            speech.visible = false;
            self.whisper = false;
            if let Err(e) = speech.persist(model, language) {
                self.fail(&format!("Не удалось сохранить настройки Whisper: {e}"));
            }
        }
        if let Some(args) = done {
            self.send("transcribe", args);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restores_language_model_and_vad() {
        let root = std::env::temp_dir().join(format!("kadr-speech-test-{}", std::process::id()));
        let model = root.join("custom.bin").to_string_lossy().to_string();
        let state = Speech {
            root: root.clone(),
            vad: true,
            speech: 300,
            engine: Engine::Vulkan,
            gpu_device: 255,
            translate: true,
            ..Default::default()
        };
        state.persist(&model, "ja").unwrap();
        let mut restored = Speech {
            root: root.clone(),
            ..Default::default()
        };
        let mut path = String::new();
        let mut lang = String::new();
        restored.open(&mut path, &mut lang);
        assert_eq!(path, model);
        assert_eq!(lang, "ja");
        assert!(restored.vad);
        assert_eq!(restored.speech, 300);
        assert!(restored.translate);
        assert_eq!(restored.engine, Engine::Vulkan);
        assert_eq!(restored.gpu_device, 255);
        fs::remove_file(root.join("speech.json")).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn device_indices_do_not_shift() {
        let records =
            b"info\nKADR_DEVICE=GPU A\r\nKADR_DEVICE=GPU A\nKADR_DEVICE=\nKADR_DEVICE=GPU B\n";
        assert_eq!(
            parse_devices(records).unwrap(),
            ["GPU A", "GPU A", "GPU 2", "GPU B"]
        );
        assert!(parse_devices(b"GPU=not a device\n").is_err());
        assert_eq!(
            parse_devices("KADR_DEVICE=A\n".repeat(300).as_bytes())
                .unwrap()
                .len(),
            256
        );
        assert_eq!(
            Engine::from_settings(&json!({"backend":"old"})),
            Engine::Auto
        );
        assert_eq!(
            Engine::from_settings(&json!({"backend":"cpu"})),
            Engine::Cpu
        );
    }
    #[cfg(unix)]
    #[test]
    fn probe_enforces_timeout_and_exit_code() {
        assert!(probe(&mut Command::new("false"), Duration::from_secs(2)).is_err());
        assert!(
            probe(Command::new("sleep").arg("3"), Duration::from_millis(30))
                .unwrap_err()
                .contains("время")
        );
        assert_eq!(
            probe(
                Command::new("printf").arg("KADR_DEVICE=Test\n"),
                Duration::from_secs(2)
            )
            .unwrap(),
            ["Test"]
        );
    }
}
