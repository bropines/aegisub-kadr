#![cfg_attr(windows, windows_subsystem = "windows")]
mod backend;
mod canvas;
mod picker;
#[cfg(feature = "smoke")]
mod smoke;
mod timeline;

use backend::{Job, Update};
use eframe::egui::*;
use serde_json::{json, Value};
use std::{
    sync::mpsc::{Receiver, SyncSender},
    time::{Duration, Instant},
};

const BG: Color32 = Color32::from_rgb(14, 17, 23);
const PANEL: Color32 = Color32::from_rgb(22, 27, 36);
const RAISED: Color32 = Color32::from_rgb(34, 41, 54);
const MUTED: Color32 = Color32::from_rgb(151, 165, 185);
const MINT: Color32 = Color32::from_rgb(81, 223, 196);
const WHITE: Color32 = Color32::from_rgb(229, 234, 244);
const EDGE: Color32 = Color32::from_rgb(45, 53, 68);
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
            .fill(MINT)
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
fn panel() -> Frame {
    Frame::new()
        .fill(PANEL)
        .inner_margin(12)
        .stroke(Stroke::new(1.0_f32, EDGE))
        .corner_radius(9)
}
fn theme(ctx: &Context) {
    let mut style = (*ctx.style()).clone();
    style.visuals = Visuals::dark();
    let v = &mut style.visuals;
    v.override_text_color = Some(WHITE);
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.extreme_bg_color = BG;
    v.faint_bg_color = RAISED;
    v.selection.bg_fill = Color32::from_rgb(26, 96, 92);
    v.widgets.inactive.bg_fill = RAISED;
    v.widgets.inactive.weak_bg_fill = RAISED;
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(50, 65, 79);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, MINT);
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, MINT);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, EDGE);
    style.spacing.item_spacing = vec2(7., 7.);
    style.spacing.button_padding = vec2(10., 4.);
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(14.));
    ctx.set_style(style);
}
struct Studio {
    tx: SyncSender<Job>,
    rx: Receiver<Update>,
    pending: usize,
    locked: bool,
    fetching: bool,
    doc: Value,
    rows: Vec<Value>,
    visible: Vec<usize>,
    query: String,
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
    model: String,
    language: String,
}
impl Studio {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme(&cc.egui_ctx);
        let (tx, rx) = backend::start(cc.egui_ctx.clone());
        let mut app = Self {
            tx,
            rx,
            pending: 0,
            locked: false,
            fetching: false,
            doc: Value::Null,
            rows: vec![],
            visible: vec![],
            query: String::new(),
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
            model: backend::home()
                .join("ggml-tiny-q5_1.bin")
                .to_string_lossy()
                .into(),
            language: "auto".into(),
        };
        app.send("connect", json!({}));
        app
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
            self.selected = i;
            self.time = t;
            self.reload();
            self.send("select", json!({"id":i+1,"time_ms":t,"video":self.video()}));
        }
    }
    fn apply(&mut self) {
        if self.dirty {
            self.send("apply",json!({"id":self.selected+1,"raw":true,"text":self.text.replace('\n',"\\N"),"style":self.style}));
        }
    }
    fn filter(&mut self) {
        self.visible.clear();
        let needle = self.query.to_lowercase();
        self.visible.extend(
            self.rows
                .iter()
                .enumerate()
                .filter(|(_, r)| {
                    needle.is_empty()
                        || r["text"]
                            .as_str()
                            .unwrap_or("")
                            .to_lowercase()
                            .contains(&needle)
                })
                .map(|(i, _)| i),
        );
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
                if let Some(t) = &mut self.texture {
                    t.set(img, TextureOptions::LINEAR)
                } else {
                    self.texture = Some(ctx.load_texture("preview", img, TextureOptions::LINEAR))
                }
            }
            match op {
                "player" | "select" => {
                    if v.is_object() {
                        self.time = v["time_ms"].as_i64().unwrap_or(0);
                        self.frame = v["frame"].as_i64().unwrap_or(0);
                        if self.duration == 0 {
                            self.timeline = Default::default();
                        }
                        self.duration = v["duration_ms"].as_i64().unwrap_or(0);
                        self.playing = v["playing"] == true;
                        self.next_frame = Instant::now() + Duration::from_millis(6);
                    }
                }
                "wave" => {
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
                "transcribe" | "audio_export" => {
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
                    if reset {
                        self.selected = v["snapshot"]["active"]
                            .as_u64()
                            .unwrap_or(1)
                            .saturating_sub(1) as usize;
                        self.query.clear();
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
                        self.query.clear();
                    }
                    self.selected = self.selected.min(self.rows.len().saturating_sub(1));
                    self.time = v["snapshot"]["time_ms"].as_i64().unwrap_or(self.time);
                    self.doc = v;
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
                    self.filter();
                    if media {
                        self.timeline = Default::default();
                        self.texture = None;
                        self.playing = false;
                        self.time = 0;
                        self.duration = 0;
                        self.wave_duration = 0;
                        self.peaks.clear();
                        self.wave_retry = None;
                    }
                    self.player("status", 0);
                    if (media || reset) && !self.file("audio").is_empty() {
                        self.send("wave", json!({}));
                    }
                }
            }
        }
        if self.playing && self.pending == 0 && Instant::now() >= self.next_frame {
            self.player("status", 0);
        }
        if self.wave_retry.is_some_and(|t| t <= Instant::now()) && self.pending == 0 {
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

    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(32., 32.), Sense::hover());
            let p = ui.painter();
            p.rect_filled(r, 9, MINT);
            for (i, h) in [8., 17., 12., 20., 9.].iter().enumerate() {
                let x = r.left() + 8. + i as f32 * 4.;
                p.vline(
                    x,
                    r.center().y - h / 2. ..=r.center().y + h / 2.,
                    Stroke::new(2.0_f32, BG),
                );
            }

            ui.label(RichText::new("Kadr").strong().size(21.));
            ui.label(RichText::new("STUDIO").color(MINT).size(11.).strong());
            ui.add_space(10.);
            ui.menu_button("Проект", |ui| {
                for (name, cmd) in [
                    ("Новые субтитры", "project_new"),
                    ("Открыть субтитры…", "project_open"),
                    ("Сохранить копию ASS…", "project_save_as"),
                    ("Экспорт аудио WAV…", "wav"),
                    ("Закрыть проект", "project_close"),
                ] {
                    if button(ui, name) {
                        ui.close_menu();
                        if matches!(cmd, "project_close" | "project_new") {
                            self.send(cmd, json!({}))
                        } else {
                            self.open(cmd)
                        }
                    }
                }
                ui.separator();
                for (title,codex) in [("Скопировать MCP для Codex",true),("Скопировать MCP в JSON",false)]{
                    if button(ui,title){
                        let exe=backend::home().join("aegisub-kadr.exe");
                        let args=json!(["--live","--bridge",backend::bridge()]);
                        let cfg=if codex {
                            format!("[mcp_servers.aegisub-kadr]\ncommand = {}\nargs = {}\ntool_timeout_sec = 3600",json!(exe),args)
                        }else{
                            serde_json::to_string_pretty(&json!({"mcpServers":{"aegisub-kadr":{"command":exe,"args":args}}})).unwrap()
                        };
                        ui.ctx().copy_text(cfg);
                        self.status="Конфигурация MCP скопирована".into();
                        self.error=false;
                        ui.close_menu();
                    }
                }
            });
            for (name, cmd) in [
                ("Субтитры", "project_open"),
                ("Видео", "video_open"),
                ("Аудио", "audio_open"),
            ] {
                if button(ui, name) {
                    self.open(cmd)
                }
            }
            ui.separator();
            if button(ui, "Отмена") {
                self.send("editor_undo", json!({}));
            }
            if button(ui, "Повтор") {
                self.send("editor_redo", json!({}));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary(ui, "Сохранить") {
                    self.save()
                }
                if button(ui, "Whisper") {
                    self.whisper = true;
                }
                if ui
                    .add(Button::new(
                        RichText::new(if self.connected {
                            "↻  MCP"
                        } else {
                            "Подключить"
                        })
                        .color(if self.connected { MINT } else { MUTED }),
                    ))
                    .on_hover_text("Обновить проект из Aegisub после внешних правок")
                    .clicked()
                {
                    self.send(
                        if self.connected {
                            "project_pull"
                        } else {
                            "connect"
                        },
                        json!({}),
                    );
                }
                let name = leaf(self.file("subtitle"));
                if ui.available_width() > 80. {
                    ui.label(label(format!(
                        "{}{}",
                        short(
                            if name.is_empty() {
                                "Без имени"
                            } else {
                                name
                            },
                            ((ui.available_width() - 20.) / 8.) as usize
                        ),
                        if self.doc["snapshot"]["modified"] == true || self.dirty {
                            "  •"
                        } else {
                            ""
                        }
                    )))
                    .on_hover_text(self.file("subtitle"));
                }
            });
        });
    }
    fn transcript(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui|{
 ui.label(RichText::new("Реплики").size(17.).strong());
 ui.label(label(format!("{}",self.rows.len())));
 ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
 if button(ui,"+ Строка"){self.send("add",json!({"text":"Новая реплика","start_ms":self.time,"end_ms":self.time+2000}));}
 });
 });
        if ui
            .add_sized(
                [ui.available_width(), 29.],
                TextEdit::singleline(&mut self.query)
                    .hint_text("Поиск по тексту…")
                    .margin(Margin::symmetric(10, 6)),
            )
            .changed()
        {
            self.filter()
        }
        let mut choose = None;
        let h = (ui.available_height() - 203.).max(60.);
        let mut scroll = ScrollArea::vertical()
            .id_salt("transcript")
            .auto_shrink([false, false])
            .max_height(h);
        if self.focus {
            if let Some(i) = self.visible.iter().position(|&i| i == self.selected) {
                scroll = scroll.vertical_scroll_offset((i as f32 * 63. - h * 0.4).max(0.));
            }
            self.focus = false;
        }
        scroll.show_rows(ui, 56., self.visible.len(), |ui, range| {
            for j in range {
                let i = self.visible[j];
                let row = &self.rows[i];
                let (r, resp) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 56.), Sense::click());
                let p = ui.painter_at(r);
                let sel = i == self.selected;
                let start = row["start_ms"].as_i64().unwrap_or(0);
                let end = row["end_ms"].as_i64().unwrap_or(0);
                let live = start <= self.time && self.time < end;
                if sel || resp.hovered() {
                    p.rect_filled(
                        r,
                        6,
                        if sel {
                            Color32::from_rgb(25, 57, 60)
                        } else {
                            RAISED
                        },
                    );
                }
                if live || sel {
                    p.rect_filled(
                        Rect::from_min_size(r.min + vec2(0., 6.), vec2(3., 44.)),
                        2,
                        if sel { MINT } else { Color32::LIGHT_BLUE },
                    );
                }
                let origin = r.left_top() + vec2(11., 8.);
                p.text(
                    origin,
                    Align2::LEFT_TOP,
                    format!("{:03}   {}  –  {}", i + 1, clock(start), clock(end)),
                    FontId::monospace(11.5),
                    if sel { MINT } else { MUTED },
                );
                let plain = row["segments"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(" ")
                    })
                    .unwrap_or_default();
                let text = if plain.trim().is_empty() {
                    row["text"].as_str().unwrap_or("")
                } else {
                    &plain
                };
                p.text(
                    origin + vec2(0., 21.),
                    Align2::LEFT_TOP,
                    short(
                        if text.is_empty() {
                            "Пустая строка"
                        } else {
                            text
                        },
                        90,
                    ),
                    FontId::proportional(14.5),
                    if row["comment"] == true { MUTED } else { WHITE },
                );
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    choose = Some(i)
                }
            }
        });
        if let Some(i) = choose {
            self.select(i);
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(label("СТИЛЬ"));
            ComboBox::from_id_salt("styles")
                .selected_text(short(&self.style, 19))
                .width((ui.available_width() - 55.).min(190.))
                .show_ui(ui, |ui| {
                    for s in self.doc["styles"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|s| s["Name"].as_str())
                    {
                        self.dirty |= ui.selectable_value(&mut self.style, s.into(), s).changed();
                    }
                });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(self.rows.len() > 1 && !self.dirty, Button::new("Удалить"))
                    .clicked()
                {
                    self.confirm = true;
                }
            });
        });
        ui.horizontal(|ui| {
            ui.label(label("ЦВЕТ"));
            for [r, g, b] in [
                [255, 255, 255],
                [255, 216, 103],
                [255, 143, 147],
                [194, 164, 255],
                [108, 186, 255],
                [81, 223, 196],
            ] {
                let (rect, resp) = ui.allocate_exact_size(vec2(19., 23.), Sense::click());
                let color = Color32::from_rgb(r, g, b);
                ui.painter().circle_filled(
                    rect.center(),
                    if resp.hovered() { 9.0 } else { 7.5 },
                    color,
                );
                if resp
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text("Цвет текста реплики")
                    .clicked()
                {
                    let tag = format!("{{\\1c&H{b:02X}{g:02X}{r:02X}&}}");
                    if self.text.starts_with("{\\1c&H")
                        && self.text.as_bytes().get(12..14) == Some(b"&}")
                        && self.text.as_bytes()[6..12]
                            .iter()
                            .all(u8::is_ascii_hexdigit)
                    {
                        self.text.replace_range(..14, &tag);
                    } else {
                        self.text.insert_str(0, &tag);
                    }
                    self.dirty = true;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(label(format!("{} зн.", self.text.chars().count())));
            });
        });
        ScrollArea::vertical()
            .id_salt("edit-text")
            .max_height(76.)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let resp = ui.add_sized(
                    [ui.available_width(), 76.],
                    TextEdit::multiline(&mut self.text)
                        .margin(8)
                        .hint_text("Введите текст реплики…")
                        .desired_rows(3),
                );
                if resp.changed() {
                    self.dirty = true;
                }
            });
        ui.horizontal(|ui| {
            if button(ui, "Ж") {
                self.text = format!("{{\\b1}}{}{{\\b0}}", self.text);
                self.dirty = true;
            }
            if button(ui, "К") {
                self.text = format!("{{\\i1}}{}{{\\i0}}", self.text);
                self.dirty = true;
            }
            if button(ui, "↩") {
                self.reload();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(self.dirty, |ui| {
                    if primary(ui, "Применить") {
                        self.apply()
                    }
                });
            });
        });
    }
    fn preview(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(label("МОНИТОР"));
            let file = leaf(self.file("video"));
            ui.label(
                RichText::new(short(
                    if file.is_empty() {
                        "Видео не открыто"
                    } else {
                        file
                    },
                    42,
                ))
                .size(13.),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(label(format!("Кадр  {}", self.frame)));
            });
        });
        let mut row = self.rows.get(self.selected).cloned().unwrap_or(Value::Null);
        if let Some(style) = self.doc["styles"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|s| s["Name"] == row["style"])
        {
            row["style_data"] = style.clone();
        }
        let res = [
            self.doc["play_res_x"].as_f64().unwrap_or(1280.) as f32,
            self.doc["play_res_y"].as_f64().unwrap_or(720.) as f32,
        ];
        let active = !self.playing
            && !self.dirty
            && row["comment"] != true
            && row["start_ms"].as_i64().unwrap_or(0) <= self.time
            && self.time < row["end_ms"].as_i64().unwrap_or(0);
        let size = vec2(ui.available_width(), (ui.available_height() - 45.).max(40.));
        let before = ui.cursor().min;
        if let Some(edit) = canvas::show(
            ui,
            size,
            self.texture.as_ref(),
            &row,
            res,
            active,
            &mut self.canvas,
        ) {
            self.send("edit", edit);
        }
        if !self.video() && size.y > 170. {
            let r = Rect::from_center_size(before + size / 2. + vec2(0., 51.), vec2(154., 36.));
            if ui
                .put(
                    r,
                    Button::new(RichText::new("Открыть видео").color(BG).strong())
                        .fill(MINT)
                        .corner_radius(8),
                )
                .clicked()
            {
                self.open("video_open");
            }
        }
        ui.horizontal_centered(|ui| {
            ui.label(
                RichText::new(clock(self.time))
                    .monospace()
                    .size(15.)
                    .color(MINT),
            );
            if ui.available_width() > 480. {
                ui.label(label(format!("/ {}", clock(self.duration))).monospace());
            }
            ui.add_space(4.);
            ui.add_enabled_ui(self.video(), |ui| {
                if button(ui, "◀") {
                    self.player("step", -1);
                }
                if primary(
                    ui,
                    if self.playing {
                        "Пауза"
                    } else {
                        "▶ Пуск"
                    },
                ) {
                    self.toggle()
                }
                if button(ui, "▶") {
                    self.player("step", 1);
                }
                if button(ui, "Реплика") {
                    self.send("select", json!({"id":self.selected+1}));
                    self.player("line", 0);
                }
            });
        });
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
                    ui.label(short(&self.text, 48));
                    ui.horizontal(|ui| {
                        if button(ui, "Отмена") {
                            self.confirm = false;
                        }
                        if button(ui, "Удалить") {
                            self.confirm = false;
                            self.send("delete", json!({"ids":[self.selected+1]}));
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
                            ctx.send_viewport_cmd(ViewportCommand::Close);
                        }
                    });
                });
        }
        if self.whisper {
            let mut open = true;
            let mut done = false;
            Window::new("Whisper  /  Распознавание речи").open(&mut open).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER,Vec2::ZERO).show(ctx,|ui|{
 ui.set_width(410.);
 ui.label(label("АУДИОДОРОЖКА"));ui.label(short(leaf(self.file("audio")),50));
 ui.separator();
 ui.label(label("ЛОКАЛЬНАЯ МОДЕЛЬ"));
 ui.horizontal(|ui|{ui.label(short(leaf(&self.model),30));if button(ui,"Выбрать…"){if let Some(p)=picker::pick("model"){self.model=p;}}});
 ui.horizontal(|ui|{ui.label("Язык");for (id,name) in [("auto","Авто"),("ru","RU"),("en","EN"),("ja","JA"),("zh","ZH")]{ui.selectable_value(&mut self.language,id.to_string(),name);}});
 ui.label(label("Создаёт отдельный SRT из открытой дорожки. Можно продолжать работу в Aegisub. Для длинной записи потребуется время."));
 if self.file("audio").is_empty(){ui.label("Сначала подключите аудио.");}
 else if !std::path::Path::new(&self.model).is_file(){ui.label("Выберите модель ggml в формате .bin");}
 else if primary(ui,"Распознать и сохранить SRT…"){if let Some(path)=picker::pick("save_srt"){self.send("transcribe",json!({"model":self.model,"language":self.language,"path":path}));done=true;}}
 });
            self.whisper = open && !done;
        }
    }
}

impl eframe::App for Studio {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.receive(ctx);
        #[cfg(feature = "smoke")]
        self.smoke(ctx);
        if ctx.input(|i| i.viewport().close_requested()) && (self.dirty || self.locked) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            if self.dirty && !self.locked {
                self.closing = true;
            }
        }
        let enabled = !self.locked && !self.whisper && !self.confirm && !self.closing;
        if enabled {
            if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::Enter)) {
                self.apply();
            }
            if !ctx.wants_keyboard_input() {
                if ctx.input(|i| i.key_pressed(Key::Space)) {
                    self.toggle();
                }
                for (key, n) in [(Key::ArrowLeft, -1), (Key::ArrowRight, 1)] {
                    if ctx.input(|i| i.key_pressed(key)) {
                        self.player("step", n);
                    }
                }
                if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::S)) {
                    self.save();
                }
                if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::Z)) {
                    self.send("editor_undo", json!({}));
                }
            }
            if let Some(path) =
                ctx.input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()))
            {
                let op = match path
                    .extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase()
                    .as_str()
                {
                    "ass" | "ssa" | "srt" | "ttxt" => "project_open",
                    "wav" | "flac" | "aac" | "mp3" | "opus" | "ogg" => "audio_open",
                    _ => "video_open",
                };
                self.send(op, json!({"path":path}));
            }
        }
        TopBottomPanel::top("top")
            .exact_height(58.)
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .inner_margin(Margin::symmetric(16, 0)),
            )
            .show(ctx, |ui| {
                if !enabled {
                    ui.disable()
                }
                self.header(ui);
            });
        TopBottomPanel::bottom("status")
            .exact_height(29.)
            .frame(Frame::new().fill(BG).inner_margin(Margin::symmetric(14, 0)))
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if self.locked {
                        ui.spinner();
                    } else {
                        let(r,_)=ui.allocate_exact_size(vec2(10.,10.),Sense::hover());ui.painter().circle_filled(r.center(),3.5,if self.error{Color32::LIGHT_RED}else{MINT});
                    }
                    let max = ((ui.available_width() - 320.) / 7.).max(28.) as usize;
                    ui.label(label(short(&self.status, max)).color(if self.error {
                        Color32::LIGHT_RED
                    } else {
                        MUTED
                    }))
                    .on_hover_text(&self.status);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(label(
                            "Пробел   Пуск / пауза       Стрелки   Кадр       Ctrl + Enter   Применить",
                        ));
                    });
                });
            });
        let height = (ctx.screen_rect().height() * 0.22).clamp(135., 218.);
        TopBottomPanel::bottom("timeline")
            .resizable(true)
            .height_range(115.0..=280.0)
            .default_height(height)
            .frame(Frame::new().fill(BG).inner_margin(Margin::symmetric(12, 1)))
            .show(ctx, |ui| {
                if !enabled {
                    ui.disable()
                }
                let dur = self.duration.max(self.wave_duration).max(
                    self.rows
                        .iter()
                        .filter_map(|r| r["end_ms"].as_i64())
                        .max()
                        .unwrap_or(0),
                );
                let sz = ui.available_size();
                let peaks = if self.wave_duration > 0 && self.wave_duration < dur {
                    let n =
                        ((self.peaks.len() as i64 * dur / self.wave_duration) as usize).min(65536);
                    let mut p = self.peaks.clone();
                    p.resize(n, 0.);
                    Some(p)
                } else {
                    None
                };
                if let Some(action) = timeline::show(
                    ui,
                    sz,
                    &self.rows,
                    self.selected,
                    self.time,
                    dur,
                    peaks.as_deref().unwrap_or(&self.peaks),
                    &mut self.timeline,
                ) {
                    match action {
                        timeline::Action::Select(i) => {
                            self.focus = true;
                            self.select(i);
                        }
                        timeline::Action::Seek(t) => {
                            self.time = t;
                            self.player("seek", t);
                        }
                        timeline::Action::Edit(i, s, e) => {
                            self.send("edit", json!({"id":i+1,"start_ms":s,"end_ms":e}));
                        }
                    }
                }
            });
        SidePanel::right("lines")
            .resizable(true)
            .default_width(354.)
            .width_range(302.0..=530.0)
            .frame(Frame::new().fill(BG).inner_margin(Margin {
                left: 0,
                right: 12,
                top: 11,
                bottom: 9,
            }))
            .show(ctx, |ui| {
                if !enabled || !self.connected {
                    ui.disable()
                }
                panel().show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    self.transcript(ui);
                });
            });
        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(BG)
                    .inner_margin(Margin::symmetric(12, 10)),
            )
            .show(ctx, |ui| {
                if !enabled || !self.connected {
                    ui.disable()
                }
                panel().show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    self.preview(ui);
                });
            });
        self.dialogs(ctx);
    }
}
fn main() -> eframe::Result {
    let opts = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([1370., 860.])
            .with_min_inner_size([970., 660.])
            .with_title("Kadr Studio   ·   Aegisub Next"),
        ..Default::default()
    };
    eframe::run_native(
        "Kadr Studio",
        opts,
        Box::new(|cc| Ok(Box::new(Studio::new(cc)))),
    )
}
