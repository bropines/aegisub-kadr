#![cfg_attr(windows, windows_subsystem = "windows")]
mod actions;
mod backend;
mod canvas;
mod controls;
mod dialogs;
mod grid;
mod host;
mod media;
mod panels;
mod picker;
mod preferences;
#[cfg(feature = "smoke")]
mod smoke;
mod speech;
mod spelling;
mod styles;
mod timeline;
mod workspace;

use backend::{Job, Update};
use eframe::egui::*;
use serde_json::{json, Value};
use std::{
    sync::mpsc::{Receiver, SyncSender},
    time::{Duration, Instant},
};

const BG: Color32 = Color32::from_rgb(17, 18, 21);
const PANEL: Color32 = Color32::from_rgb(25, 26, 30);
const RAISED: Color32 = Color32::from_rgb(39, 40, 47);
const MUTED: Color32 = Color32::from_rgb(161, 166, 181);
const ACCENT: Color32 = Color32::from_rgb(158, 180, 255);
const WHITE: Color32 = Color32::from_rgb(229, 234, 244);
const EDGE: Color32 = Color32::from_rgb(53, 55, 64);
fn label(s: impl Into<String>) -> RichText {
    RichText::new(s).size(12.).color(MUTED)
}
fn button(ui: &mut Ui, s: &str) -> bool {
    ui.add(
        Button::new(RichText::new(s).size(14.))
            .min_size(vec2(24., 30.))
            .corner_radius(6),
    )
    .clicked()
}
fn primary(ui: &mut Ui, s: &str) -> bool {
    ui.add(
        Button::new(RichText::new(s).strong().color(BG))
            .min_size(vec2(68., 31.))
            .fill(ACCENT)
            .corner_radius(7),
    )
    .clicked()
}
fn clock(ms: i64) -> String {
    format!(
        "{:02}:{:02}:{:02}.{:02}",
        ms / 3600000,
        ms / 60000 % 60,
        ms / 1000 % 60,
        ms / 10 % 100
    )
}
fn short(s: &str, n: usize) -> String {
    if let Some((i, _)) = s.char_indices().nth(n) {
        format!("{}…", &s[..i])
    } else {
        s.into()
    }
}
fn leaf(s: &str) -> &str {
    s.rsplit(['\\', '/']).next().unwrap_or(s)
}
fn theme(ctx: &Context) {
    let mut style = (*ctx.style()).clone();
    style.visuals = Visuals::dark();
    style.animation_time = 0.0;
    let v = &mut style.visuals;
    v.override_text_color = Some(WHITE);
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.extreme_bg_color = BG;
    v.faint_bg_color = RAISED;
    v.selection.bg_fill = Color32::from_rgb(59, 75, 120);
    v.widgets.inactive.bg_fill = RAISED;
    v.widgets.inactive.weak_bg_fill = RAISED;
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(54, 57, 69);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, EDGE);
    style.spacing.item_spacing = vec2(6., 5.);
    style.spacing.button_padding = vec2(7., 3.);
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(14.));
    ctx.set_style(style);
}
fn cjk(value: &str) -> bool {
    value
        .chars()
        .any(|c| matches!(c as u32,0x3000..=0x30ff|0x3400..=0x9fff|0xac00..=0xd7af))
}
struct Studio {
    tx: SyncSender<Job>,
    rx: Receiver<Update>,
    pending: usize,
    locked: bool,
    fetching: bool,
    doc: Value,
    rows: Vec<Value>,
    host: host::Host,
    tools: dialogs::Dialogs,
    panel: panels::Panel,
    media: media::Media,
    fonts: Vec<String>,
    classic: bool,
    styles: styles::StyleEditor,
    prefs: preferences::Preferences,
    cjk_checked: bool,
    search: Option<String>,
    quitting: bool,
    owned: bool,
    grid: grid::GridState,
    max_end: i64,
    padded: Vec<f32>,
    loop_line: bool,
    looping: bool,
    actor: String,
    layer: i32,
    start: String,
    end: String,
    selection: (usize, usize),
    ink: [u8; 3],
    selected: usize,
    focus: bool,
    text: String,
    style: String,
    dirty: bool,
    confirm: bool,
    closing: bool,
    connected: bool,
    status: String,
    error: bool,
    texture: Option<TextureHandle>,
    time: i64,
    duration: i64,
    frame: i64,
    playing: bool,
    next_frame: Instant,
    peaks: Vec<f32>,
    wave_retry: Option<Instant>,
    wave_duration: i64,
    canvas: canvas::CanvasState,
    timeline: timeline::TimelineState,
    whisper: bool,
    speech: speech::Speech,
    spelling: spelling::Spelling,
    model: String,
    language: String,
}
impl Studio {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme(&cc.egui_ctx);
        let host = host::Host::new(cc);
        let (tx, rx) = backend::start(cc.egui_ctx.clone(), host.0);
        let mut app = Self {
            tx,
            rx,
            pending: 0,
            locked: false,
            fetching: false,
            doc: Value::Null,
            rows: vec![],
            host,
            tools: Default::default(),
            panel: Default::default(),
            media: Default::default(),
            fonts: vec![],
            classic: false,
            styles: Default::default(),
            prefs: Default::default(),
            cjk_checked: false,
            search: None,
            quitting: false,
            owned: false,
            grid: Default::default(),
            max_end: 0,
            padded: vec![],
            loop_line: false,
            looping: false,
            actor: String::new(),
            layer: 0,
            start: String::new(),
            end: String::new(),
            selection: (0, 0),
            ink: [255, 255, 255],
            selected: 0,
            focus: false,
            text: String::new(),
            style: String::new(),
            dirty: false,
            confirm: false,
            closing: false,
            connected: false,
            status: "Запускаю Aegisub…".into(),
            error: false,
            texture: None,
            time: 0,
            duration: 0,
            frame: 0,
            playing: false,
            next_frame: Instant::now(),
            peaks: vec![],
            wave_retry: None,
            wave_duration: 0,
            canvas: Default::default(),
            timeline: Default::default(),
            whisper: false,
            speech: Default::default(),
            spelling: Default::default(),
            model: backend::home()
                .join("ggml-tiny-q5_1.bin")
                .to_string_lossy()
                .into(),
            language: "auto".into(),
        };
        app.send("connect", json!({}));
        app
    }
    fn ensure_cjk(&mut self, ctx: &Context) {
        self.cjk_checked = true;
        let Some(win) = std::env::var_os("WINDIR") else {
            return;
        };
        let folder = std::path::PathBuf::from(win).join("Fonts");
        for name in ["YuGothM.ttc", "meiryo.ttc", "msgothic.ttc", "simsun.ttc"] {
            if let Ok(bytes) = std::fs::read(folder.join(name)) {
                let mut fonts = FontDefinitions::default();
                fonts.font_data.insert(
                    "cjk".into(),
                    std::sync::Arc::new(FontData::from_owned(bytes)),
                );
                for family in [FontFamily::Proportional, FontFamily::Monospace] {
                    fonts.families.entry(family).or_default().push("cjk".into());
                }
                ctx.set_fonts(fonts);
                break;
            }
        }
    }
    fn file(&self, k: &str) -> &str {
        self.doc["snapshot"][k].as_str().unwrap_or("")
    }
    fn video(&self) -> bool {
        !self.file("video").is_empty()
    }
    fn fail(&mut self, s: &str) {
        self.error = true;
        self.status = s.into();
    }
    fn send(&mut self, op: &str, a: Value) {
        if self.locked {
            return;
        }
        if self.dirty
            && !matches!(
                op,
                "player" | "wave" | "apply" | "audio_export" | "transcribe"
            )
        {
            self.fail("Сначала примените или отмените правку текста");
            return;
        }
        if op == "player" && a["action"] == "status" && self.fetching {
            return;
        }
        let op = if op == "apply" { "edit" } else { op };
        if self.tx.try_send((op.into(), a)).is_err() {
            self.fail("Дождитесь окончания операции");
            return;
        }
        if op == "player" {
            self.fetching = true
        }
        self.pending += 1;
        if !matches!(op, "player" | "wave" | "select") {
            self.locked = true;
        }
        if !matches!(op, "player" | "wave" | "select") {
            self.status = match op {
                "transcribe" => "Распознаю речь локально…",
                "audio_export" => "Записываю WAV…",
                "connect" => "Подключаюсь к Aegisub…",
                _ => "Синхронизация…",
            }
            .into();
            self.error = false;
        }
    }
    fn player(&mut self, action: &str, n: i64) {
        if action != "status" {
            self.looping = action == "line";
        }
        if self.video() {
            self.send(
                "player",
                json!({"action":action,"frames":n,"time_ms":n.max(0),"image":true}),
            );
        }
    }
    fn reload(&mut self) {
        let row = self.rows.get(self.selected).unwrap_or(&Value::Null);
        self.text = row["text"].as_str().unwrap_or("").replace("\\N", "\n");
        self.style = row["style"].as_str().unwrap_or("Default").into();
        self.actor = row["actor"].as_str().unwrap_or("").into();
        self.layer = row["layer"].as_i64().unwrap_or(0) as i32;
        self.start = clock(row["start_ms"].as_i64().unwrap_or(0));
        self.end = clock(row["end_ms"].as_i64().unwrap_or(0));
        self.selection = (0, 0);
        self.dirty = false;
    }
    fn select(&mut self, i: usize) {
        if self.dirty {
            self.fail("Сначала примените или отмените правку текста");
            return;
        }
        if let Some(line) = self.rows.get(i) {
            let start = line["start_ms"].as_i64().unwrap_or(0);
            let t = start + ((line["end_ms"].as_i64().unwrap_or(start) - start) / 2).clamp(0, 80);
            self.grid.marked.clear();
            self.doc["snapshot"]["selection"] = json!([i + 1]);
            self.selected = i;
            self.time = t;
            self.reload();
            self.send("select", json!({"id":i+1,"time_ms":t,"video":self.video()}));
        }
    }
    fn apply(&mut self) {
        if self.dirty {
            let (Some(a), Some(b)) = (controls::stamp(&self.start), controls::stamp(&self.end))
            else {
                self.fail("Время должно быть в формате ЧЧ:ММ:СС.сс");
                return;
            };
            if b <= a {
                self.fail("Конец должен быть позже начала");
                return;
            }
            self.send("apply",json!({"id":self.selected+1,"raw":true,"text":self.text.replace("\n","\\N"),"style":self.style,"actor":self.actor,"layer":self.layer,"start_ms":a,"end_ms":b}));
        }
    }
    fn receive(&mut self, ctx: &Context) {
        while let Ok(update) = self.rx.try_recv() {
            self.pending = self.pending.saturating_sub(1);
            let op = update.op.as_str();
            if !matches!(op, "player" | "wave" | "select") {
                self.locked = false;
            }
            if op == "player" {
                self.fetching = false
            }
            if self.classic && matches!(op, "player" | "select") {
                continue;
            }
            let mut v = match update.result {
                Ok(v) => v,
                Err(e) => {
                    self.playing = false;
                    if e.contains("timeout") || e.contains("Нет ответа") {
                        self.connected = false;
                    }
                    self.fail(&e);
                    continue;
                }
            };
            if let Some(img) = update.image {
                self.canvas
                    .set_source_size(img.width() as u32, img.height() as u32);
                if let Some(t) = &mut self.texture {
                    t.set(img, TextureOptions::LINEAR)
                } else {
                    self.texture = Some(ctx.load_texture("preview", img, TextureOptions::LINEAR))
                }
            }
            match op {
                "media_read" => self.media.report = v,
                "player" | "select" => {
                    if v.is_object() {
                        self.time = v["time_ms"].as_i64().unwrap_or(0);
                        self.frame = v["frame"].as_i64().unwrap_or(0);
                        if self.duration == 0 {
                            self.timeline = Default::default();
                        }
                        self.duration = v["duration_ms"].as_i64().unwrap_or(0);
                        self.playing = v["playing"] == true;
                        if !self.playing
                            && self.looping
                            && self.loop_line
                            && !self.classic
                            && op == "player"
                            && self.pending == 0
                        {
                            self.player("line", 0);
                        }
                        self.next_frame = Instant::now() + Duration::from_millis(6);
                    }
                }
                "wave" => {
                    self.padded.clear();
                    self.peaks = v["peaks"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|n| n.as_f64().unwrap_or(0.) as f32 / 32768.)
                        .collect();
                    if self.wave_duration == 0 {
                        self.timeline = Default::default();
                    }
                    self.wave_duration = v["duration_ms"].as_i64().unwrap_or(0);
                    self.wave_retry =
                        (v["complete"] == false).then(|| Instant::now() + Duration::from_secs(3));
                }
                "transcribe" | "audio_export" | "export" | "extract" => {
                    self.status = format!(
                        "Сохранено   {}",
                        v.as_str().or(v["path"].as_str()).unwrap_or("")
                    );
                    self.error = false;
                }
                _ => {
                    let media = self.file("video") != v["snapshot"]["video"].as_str().unwrap_or("")
                        || self.file("audio") != v["snapshot"]["audio"].as_str().unwrap_or("");
                    let reset = self.file("subtitle")
                        != v["snapshot"]["subtitle"].as_str().unwrap_or("")
                        || matches!(
                            op,
                            "connect"
                                | "project_new"
                                | "project_open"
                                | "project_pull"
                                | "project_close"
                        );
                    if let Some(fonts) = v["fonts"].take().as_array() {
                        self.fonts = fonts
                            .iter()
                            .filter_map(|s| s.as_str().map(str::to_owned))
                            .collect();
                        self.fonts.sort_unstable();
                    }
                    if reset
                        || op == "tool"
                        || op == "delete"
                        || op == "editor_undo"
                        || op == "editor_redo"
                    {
                        self.selected = v["snapshot"]["active"]
                            .as_u64()
                            .unwrap_or(1)
                            .saturating_sub(1) as usize;
                        self.focus = true;
                    }
                    self.rows = v["lines"]
                        .take()
                        .as_array_mut()
                        .map(std::mem::take)
                        .unwrap_or_default();
                    if op == "add" {
                        self.selected = self.rows.len().saturating_sub(1);
                        self.focus = true;
                    }
                    self.selected = self.selected.min(self.rows.len().saturating_sub(1));
                    self.time = v["snapshot"]["time_ms"].as_i64().unwrap_or(self.time);
                    if !self.cjk_checked
                        && self
                            .rows
                            .iter()
                            .any(|r| cjk(r["text"].as_str().unwrap_or("")))
                    {
                        self.ensure_cjk(ctx);
                    }
                    self.doc = v;
                    self.grid.marked = self.doc["snapshot"]["selection"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|i| i.as_u64()?.checked_sub(1).map(|n| n as usize))
                        .filter(|&i| i < self.rows.len())
                        .collect();
                    if !self.grid.marked.contains(&self.selected) {
                        self.grid.marked.clear();
                    }
                    if op == "add" {
                        self.doc["snapshot"]["selection"] = json!([self.selected + 1]);
                        self.send("select", json!({"id":self.selected+1}));
                    }
                    self.connected = true;
                    if op == "connect" {
                        ctx.send_viewport_cmd(ViewportCommand::Focus);
                    }
                    self.error = false;
                    self.status = match op {
                        "edit" | "delete" | "add" => "Изменения применены в Aegisub",
                        "project_save" | "project_save_as" => "Файл сохранён",
                        _ => "Проект синхронизирован",
                    }
                    .into();
                    self.reload();
                    self.grid
                        .refresh(&self.rows, self.focus.then_some(self.selected));
                    self.focus = false;
                    self.max_end = self
                        .rows
                        .iter()
                        .filter_map(|r| r["end_ms"].as_i64())
                        .max()
                        .unwrap_or(0);
                    if media {
                        self.timeline = Default::default();
                        self.texture = None;
                        self.playing = false;
                        self.time = 0;
                        self.duration = 0;
                        self.wave_duration = 0;
                        self.peaks.clear();
                        self.padded.clear();
                        self.canvas = Default::default();
                        self.wave_retry = None;
                    }
                    self.player("status", 0);
                    if (media || reset) && !self.file("audio").is_empty() {
                        self.send("wave", json!({}));
                    }
                }
            }
        }
        if !self.classic && self.playing && self.pending == 0 && Instant::now() >= self.next_frame {
            self.player("status", 0);
        }
        if !self.classic
            && self.wave_retry.is_some_and(|t| t <= Instant::now())
            && self.pending == 0
        {
            self.wave_retry = None;
            self.send("wave", json!({}));
        }
        if self.playing || self.wave_retry.is_some() {
            ctx.request_repaint_after(Duration::from_millis(if self.playing { 10 } else { 800 }));
        }
    }
    fn open(&mut self, kind: &str) {
        if let Some(path) = picker::pick(kind) {
            self.send(
                if kind == "wav" { "audio_export" } else { kind },
                json!({"path":path}),
            );
        }
    }
    fn save(&mut self) {
        if self.dirty {
            self.fail("Примените правку текста перед сохранением");
            return;
        }
        if self.file("subtitle").is_empty() {
            self.open("project_save_as")
        } else {
            self.send("project_save", json!({}))
        }
    }

    fn toggle(&mut self) {
        self.player(if self.playing { "pause" } else { "play" }, 0);
    }
    fn dialogs(&mut self, ctx: &Context) {
        if self.confirm {
            Window::new("Удалить реплику?")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label(format!("Выбрано строк: {}", self.ids().len()));
                    ui.label(short(&self.text, 48));
                    ui.horizontal(|ui| {
                        if button(ui, "Отмена") {
                            self.confirm = false;
                        }
                        if button(ui, "Удалить") {
                            self.confirm = false;
                            self.send("delete", json!({"ids":self.ids()}));
                        }
                    });
                });
        }
        if self.closing {
            Window::new("Осталась неприменённая правка")
                .collapsible(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if primary(ui, "Вернуться") {
                            self.closing = false;
                        }
                        if button(ui, "Закрыть без этой правки") {
                            self.dirty = false;
                            self.closing = false;
                            self.quit(ctx);
                        }
                    });
                });
        }
        self.draw_speech(ctx);
    }
}
fn main() -> eframe::Result {
    let opts = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([1370., 860.])
            .with_min_inner_size([990., 660.])
            .with_title("Kadr Studio   ·   Aegisub Next"),
        ..Default::default()
    };
    eframe::run_native(
        "Kadr Studio",
        opts,
        Box::new(|cc| Ok(Box::new(Studio::new(cc)))),
    )
}
