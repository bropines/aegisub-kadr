//! Native Studio project commands. All changes go through the same revision
//! check and publish/undo mechanism as the line editor.
use super::{clock, controls::stamp, Studio};
use eframe::egui::*;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const BLUE: Color32 = Color32::from_rgb(158, 180, 255);
const SUB: Color32 = Color32::from_rgb(170, 174, 188);
const DARK: Color32 = Color32::from_rgb(25, 26, 30);
const ISSUE: Color32 = Color32::from_rgb(255, 154, 147);
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Mode {
    #[default]
    Closed,
    Find,
    Replace,
    Select,
    Shift,
    Timing,
    Jump,
    Translate,
    Style,
    Properties,
    Resample,
    Colour,
    Font,
    Split,
    Text,
    Duplicate,
}
impl Mode {
    fn title(self) -> &'static str {
        match self {
            Self::Find => "Поиск реплик",
            Self::Replace => "Найти и заменить",
            Self::Select => "Выбор строк",
            Self::Shift => "Сдвиг времени",
            Self::Timing => "Обработка тайминга",
            Self::Jump => "Переход",
            Self::Translate => "Помощник перевода",
            Self::Style => "Назначение стилей",
            Self::Properties => "Свойства субтитров",
            Self::Resample => "Пересчёт разрешения",
            Self::Colour => "Цвет текста",
            Self::Font => "Шрифт реплик",
            Self::Split => "Разделение реплики",
            Self::Text => "Обработка текста",
            Self::Duplicate => "Дублирование строк",
            Self::Closed => "",
        }
    }
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Scope {
    #[default]
    Current,
    Selection,
    Following,
    All,
}

#[derive(Default)]
pub struct Dialogs {
    mode: Mode,
    picker: crate::fonts::FontPicker,
    scope: Scope,
    query: String,
    replace: String,
    field: usize,
    case: bool,
    exact: bool,
    comments: bool,
    focus: bool,
    hits: Vec<usize>,
    position: usize,
    ids: Vec<usize>, // 0-based snapshot selection
    line: usize,
    alternate: bool,
    size: [i64; 2],
    time: String,
    amount: i64,
    which: usize,
    value: String,
    style: String,
    colour: [u8; 3],
    tag: String,
    info: Vec<(&'static str, String)>,
    translations: BTreeMap<usize, Vec<String>>,
}
enum Command {
    Select(usize),
    Seek(i64),
    Resample(Value),
    Batch(Vec<Value>),
    Tool(&'static str, Value),
}
fn label(ui: &mut Ui, s: impl Into<String>) {
    ui.label(RichText::new(s).size(12.).color(SUB));
}
fn note(ui: &mut Ui, s: impl Into<String>) {
    ui.label(RichText::new(s).size(12.).color(ISSUE));
}
fn ok(ui: &mut Ui, title: &str, enabled: bool) -> bool {
    ui.add_enabled(
        enabled,
        Button::new(RichText::new(title).color(DARK).strong())
            .fill(BLUE)
            .min_size(vec2(102., 28.)),
    )
    .clicked()
}
fn text<'a>(row: &'a Value, k: &str) -> &'a str {
    row[k].as_str().unwrap_or("")
}
fn ms(row: &Value, k: &str) -> i64 {
    row[k].as_i64().unwrap_or(0)
}
fn parts(row: &Value) -> impl Iterator<Item = &str> {
    row["segments"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}
fn ids(indices: &[usize]) -> Vec<usize> {
    indices.iter().map(|i| i + 1).collect()
}
fn style_name(style: &Value) -> &str {
    text(style, "Name")
}
fn style_list(doc: &Value) -> impl Iterator<Item = &str> {
    doc["styles"]
        .as_array()
        .into_iter()
        .flatten()
        .map(style_name)
}
fn selection(doc: &Value, count: usize) -> Vec<usize> {
    let mut list: Vec<_> = doc["snapshot"]["selection"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_u64)
        .filter(|i| *i > 0 && *i <= count as u64)
        .map(|id| id as usize - 1)
        .collect();
    list.sort_unstable();
    list.dedup();
    list
}
fn candidates(
    rows: &[Value],
    scope: Scope,
    current: usize,
    selection: &[usize],
    comments: bool,
) -> Vec<usize> {
    let range = match scope {
        Scope::Current => current..current.saturating_add(1).min(rows.len()),
        Scope::All | Scope::Selection => 0..rows.len(),
        Scope::Following => current..rows.len(),
    };
    range
        .filter(|&i| {
            (comments || rows[i]["comment"] != true)
                && (scope != Scope::Selection || selection.binary_search(&i).is_ok())
        })
        .collect()
}

// Byte ranges in the original UTF-8 string even when lowercasing expands a character.
fn matches(s: &str, query: &str, case: bool, exact: bool) -> Vec<std::ops::Range<usize>> {
    if query.is_empty() {
        return vec![];
    }
    if exact {
        return if if case {
            s == query
        } else {
            s.to_lowercase() == query.to_lowercase()
        } {
            std::iter::once(0..s.len()).collect()
        } else {
            vec![]
        };
    }
    if case {
        return s
            .match_indices(query)
            .map(|(i, _)| i..i + query.len())
            .collect();
    }
    let mut lower = String::new();
    let mut boundaries = vec![];
    for (i, c) in s.char_indices() {
        boundaries.push((lower.len(), i));
        lower.extend(c.to_lowercase());
    }
    boundaries.push((lower.len(), s.len()));
    let at = |n| {
        boundaries
            .binary_search_by_key(&n, |p| p.0)
            .ok()
            .map(|p| boundaries[p].1)
    };
    let q = query.to_lowercase();
    lower
        .match_indices(&q)
        .filter_map(|(i, _)| Some(at(i)?..at(i + q.len())?))
        .collect()
}
fn valid_segment(s: &str) -> bool {
    !s.contains(['{', '}', '\n', '\r', '\0'])
        && ![r"\N", r"\n", r"\h"].iter().any(|e| s.contains(e))
}
fn shifted(r: &Value, amount: i64, which: usize) -> Option<(i64, i64)> {
    let start = ms(r, "start_ms").checked_add(if which == 2 { 0 } else { amount })?;
    let end = ms(r, "end_ms").checked_add(if which == 1 { 0 } else { amount })?;
    (start >= 0 && end < 36_000_000 && end > start).then_some((start, end))
}

fn resolution(doc: &Value) -> [i64; 2] {
    let dim = |key: &str, info: &str, default: i64| {
        doc[key]
            .as_i64()
            .or_else(|| doc["script_info"][info].as_str()?.parse().ok())
            .filter(|v| (1..=65535).contains(v))
            .unwrap_or(default)
    };
    [
        dim("play_res_x", "PlayResX", 384),
        dim("play_res_y", "PlayResY", 288),
    ]
}
impl Studio {
    pub(crate) fn open_dialog(&mut self, key: &str) -> bool {
        use Mode::*;
        let mode = match key {
            "subtitle/find" | "subtitle/find/next" => Find,
            "edit/find_replace" => Replace,
            "tool/line/select" | "subtitle/select/all" | "subtitle/select/visible" => Select,
            "time/shift" => Shift,
            "tool/time/postprocess" => Timing,
            "video/jump" => Jump,
            "tool/translation_assistant" => Translate,
            "tool/style/assistant" => Style,
            "subtitle/properties" => Properties,
            "tool/resampleres" => Resample,
            "edit/color/primary"
            | "edit/color/secondary"
            | "edit/color/outline"
            | "edit/color/shadow" => Colour,
            "edit/font" => Font,
            "edit/line/split/estimate" | "edit/line/split/video" => Split,
            "edit/line/duplicate" => Duplicate,
            "kadr/text" => Text,
            _ => return false,
        };
        if self.dirty || self.locked || !self.connected {
            self.fail("Сначала примените правку и дождитесь подключения");
            return true;
        }
        if self.rows.is_empty() && !matches!(mode, Properties | Resample) {
            self.fail("Нет реплик в проекте");
            return true;
        }
        if self.playing {
            self.player("pause", 0);
        }
        let current = self.selected.min(self.rows.len().saturating_sub(1));
        let row = self.rows.get(current).unwrap_or(&Value::Null);
        let mut state = Dialogs {
            mode,
            focus: true,
            ids: selection(&self.doc, self.rows.len()),
            line: current + 1,
            scope: if matches!(mode, Find | Replace | Select | Shift | Timing) {
                Scope::All
            } else {
                Scope::Current
            },
            comments: row["comment"] == true
                && !matches!(mode, Find | Replace | Select | Shift | Timing),
            time: clock(self.time),
            style: self.style.clone(),
            amount: if mode == Shift { 500 } else { 0 },
            ..Default::default()
        };
        if matches!(mode, Find | Replace) {
            state.query = std::mem::take(&mut self.tools.query);
            state.replace = std::mem::take(&mut self.tools.replace);
            state.case = self.tools.case;
            state.field = self.tools.field;
        }
        match mode {
            Find | Select | Replace => {
                state.alternate = key == "subtitle/select/visible";
                if key == "subtitle/select/all" {
                    state.comments = true;
                }
                state.search(&self.rows, self.time);
                if key == "subtitle/find/next" && !state.hits.is_empty() && !state.query.is_empty()
                {
                    let i = state
                        .hits
                        .iter()
                        .copied()
                        .find(|&i| i > current)
                        .unwrap_or(state.hits[0]);
                    self.grid.refresh(&self.rows, Some(i));
                    self.select(i);
                    return true;
                }
            }
            Resample => state.size = resolution(&self.doc),
            Properties => {
                for k in [
                    "Title",
                    "Original Script",
                    "Original Translation",
                    "Original Editing",
                    "Original Timing",
                    "Script Updated By",
                    "PlayResX",
                    "PlayResY",
                    "WrapStyle",
                    "ScaledBorderAndShadow",
                    "YCbCr Matrix",
                ] {
                    state
                        .info
                        .push((k, text(&self.doc["script_info"], k).to_owned()));
                }
            }
            Colour | Font => {
                let style = self.doc["styles"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|v| style_name(v) == self.style)
                    .unwrap_or(&Value::Null);
                let (tag, field) = match key {
                    "edit/color/secondary" => ("2c", "SecondaryColour"),
                    "edit/color/outline" => ("3c", "OutlineColour"),
                    "edit/color/shadow" => ("4c", "BackColour"),
                    _ => ("1c", "PrimaryColour"),
                };
                state.tag = tag.into();
                let n = u32::from_str_radix(
                    text(style, field)
                        .trim_start_matches("&H")
                        .trim_end_matches('&'),
                    16,
                )
                .unwrap_or(0xffffff);
                state.colour = [n as u8, (n >> 8) as u8, (n >> 16) as u8];
                state.value = text(style, "Fontname").into();
            }
            Split => {
                let (start, end) = (ms(row, "start_ms"), ms(row, "end_ms"));
                state.time = if key.ends_with("/video") {
                    clock(self.time)
                } else {
                    clock(start + (end - start) / 2)
                };
                let s = text(row, "text");
                state.amount = s
                    .find(r"\N")
                    .map_or_else(|| s.chars().count() / 2, |p| s[..p].chars().count())
                    as i64;
            }
            _ => {}
        }
        self.tools = state;
        true
    }
    pub(crate) fn draw_dialogs(&mut self, ctx: &Context) {
        if !self.tools.is_open() || crate::eyedropper::active(ctx) {
            return;
        }
        if self.tools.picker.is_open() {
            if let Some(name) = self.tools.picker.show(ctx, &self.fonts) {
                self.tools.value = name
            }
            return;
        }
        let mut open = true;
        let mut command = None;
        let mut cancel = false;
        let mode = self.tools.mode;
        Window::new(mode.title())
            .id(Id::new("kadr-native-tool"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_width(550.);
                ui.spacing_mut().item_spacing = vec2(7., 7.);
                ui.visuals_mut().selection.bg_fill = Color32::from_rgb(47, 56, 81);
                ScrollArea::vertical()
                    .id_salt("fields")
                    .max_height((ctx.screen_rect().height() - 162.).max(180.))
                    .show(ui, |ui| {
                        ui.set_min_width(525.);
                        let video = self.video();
                        let state = &mut self.tools;
                        command = match mode {
                            Mode::Find | Mode::Replace | Mode::Select => {
                                state.find_dialog(ui, &self.rows, self.time)
                            }
                            Mode::Jump => state.jump(ui, &self.rows, self.duration, video),
                            Mode::Translate => state.translate(ui, &self.rows),
                            Mode::Properties => state.properties(ui, &self.doc),
                            Mode::Resample => state.resample(ui, &self.doc),
                            Mode::Split => state.split(ui, &self.rows),
                            _ => state.batch(ui, &self.rows, self.selected, &self.doc, &self.fonts),
                        };
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Отмена").clicked() {
                        cancel = true
                    }
                    label(ui, "Esc    Закрыть без изменений");
                });
            });
        if !open
            || cancel
            || (!ctx.wants_keyboard_input()
                && !ctx.memory(|m| m.any_popup_open())
                && ctx.input(|i| i.key_pressed(Key::Escape)))
        {
            self.tools.mode = Mode::Closed;
            return;
        }
        if let Some(command) = command {
            self.tools.mode = Mode::Closed;
            match command {
                Command::Select(i) => {
                    self.grid.refresh(&self.rows, Some(i));
                    self.select(i)
                }
                Command::Seek(t) => {
                    self.time = t;
                    self.player("seek", t)
                }
                Command::Resample(args) => self.send("resample", args),
                Command::Batch(edits) => self.send("batch", json!({"edits":edits})),
                Command::Tool(name, args) => self.send("tool", json!({"name":name,"args":args})),
            }
        }
    }
}

impl Dialogs {
    fn resample(&mut self, ui: &mut Ui, doc: &Value) -> Option<Command> {
        let source = resolution(doc);
        label(
            ui,
            format!(
                "Текущее разрешение субтитров   {} × {}",
                source[0], source[1]
            ),
        );
        ui.horizontal(|ui| {
            ui.label("Ширина");
            ui.add_sized(
                [92., 26.],
                DragValue::new(&mut self.size[0])
                    .range(1..=65535)
                    .suffix(" px"),
            );
            ui.label("×");
            ui.label("Высота");
            ui.add_sized(
                [92., 26.],
                DragValue::new(&mut self.size[1])
                    .range(1..=65535)
                    .suffix(" px"),
            );
            if ui.button("Поменять местами").clicked() {
                self.size.swap(0, 1)
            }
        });
        ui.horizontal_wrapped(|ui| {
            for [w, h] in [
                [640, 480],
                [1280, 720],
                [1920, 1080],
                [2560, 1440],
                [3840, 2160],
            ] {
                if ui
                    .selectable_label(self.size == [w, h], format!("{w} × {h}"))
                    .clicked()
                {
                    self.size = [w, h]
                }
            }
        });
        ui.separator();
        ui.radio_value(&mut self.alternate, false, "Сохранить пропорции");
        ui.radio_value(&mut self.alternate, true, "Растянуть по ширине и высоте");
        let [w, h] = self.size;
        if source[0] * h != source[1] * w && self.alternate {
            note(
                ui,
                "Соотношение сторон изменится. Текст и рисунки могут исказиться.",
            );
        } else {
            label(
                ui,
                "Координаты и размеры будут пересчитаны для всего проекта.",
            );
        }
        if ok(ui, "Пересчитать", self.size != source && w > 0 && h > 0) {
            Some(Command::Resample(
                json!({"width":w,"height":h,"stretch":self.alternate}),
            ))
        } else {
            None
        }
    }
    pub(crate) fn sample_colour(&mut self, rgb: [u8; 3]) {
        self.colour = rgb;
    }
    pub fn is_open(&self) -> bool {
        self.mode != Mode::Closed
    }
    fn search(&mut self, rows: &[Value], time: i64) {
        self.hits.clear();
        for (i, row) in rows.iter().enumerate() {
            if !self.comments && row["comment"] == true {
                continue;
            }
            if self.alternate && !(ms(row, "start_ms") <= time && time < ms(row, "end_ms")) {
                continue;
            }
            let hit = |s: &str| {
                self.query.is_empty() || !matches(s, &self.query, self.case, self.exact).is_empty()
            };
            if self.query.is_empty()
                || match self.field {
                    0 => parts(row).any(hit),
                    1 => hit(text(row, "actor")),
                    2 => hit(text(row, "style")),
                    _ => hit(text(row, "effect")),
                }
            {
                self.hits.push(i)
            }
        }
        self.position = 0;
    }
    fn replacement(&self, row: &Value, i: usize) -> Value {
        let change = |s: &str| {
            let mut out = String::new();
            let mut cursor = 0;
            for r in matches(s, &self.query, self.case, self.exact) {
                out.push_str(&s[cursor..r.start]);
                out.push_str(&self.replace);
                cursor = r.end;
            }
            out.push_str(&s[cursor..]);
            out
        };
        let mut edit = json!({"id":i+1});
        if self.field == 0 {
            edit["segments"] = parts(row).map(|s| json!(change(s))).collect()
        } else {
            let k = ["", "actor", "style", "effect"][self.field];
            edit[k] = json!(change(text(row, k)));
        }
        edit
    }
    fn find_dialog(&mut self, ui: &mut Ui, rows: &[Value], time: i64) -> Option<Command> {
        let mut changed = false;
        let mut cmd = None;
        ui.horizontal(|ui| {
            let reply = ui.add(
                TextEdit::singleline(&mut self.query)
                    .desired_width(325.)
                    .hint_text("Искомое выражение"),
            );
            if self.focus {
                reply.request_focus();
                self.focus = false;
            }
            changed |= reply.changed();
            let fields = ["Текст", "Актёр", "Стиль", "Эффект"];
            changed |= ComboBox::from_id_salt("field")
                .width(151.)
                .show_index(ui, &mut self.field, fields.len(), |i| fields[i])
                .changed();
        });
        if self.mode == Mode::Replace {
            ui.add(
                TextEdit::singleline(&mut self.replace)
                    .desired_width(490.)
                    .hint_text("Заменить на…"),
            );
        }
        ui.horizontal_wrapped(|ui| {
            changed |= ui.checkbox(&mut self.case, "Регистр").changed();
            changed |= ui
                .checkbox(
                    &mut self.exact,
                    if self.field == 0 {
                        "Весь фрагмент"
                    } else {
                        "Всё поле"
                    },
                )
                .changed();
            changed |= ui.checkbox(&mut self.comments, "Комментарии").changed();
            if self.mode == Mode::Select {
                changed |= ui.checkbox(&mut self.alternate, "На кадре").changed();
            }
        });
        if changed {
            self.search(rows, time)
        }
        ui.separator();
        label(ui, format!("Найдено строк   {}", self.hits.len()));
        ScrollArea::vertical()
            .id_salt("matches")
            .max_height(172.)
            .show_rows(ui, 23., self.hits.len(), |ui, range| {
                for n in range {
                    let i = self.hits[n];
                    let row = &rows[i];
                    let line = format!(
                        "{:>4}     {}     {}      {}",
                        i + 1,
                        clock(ms(row, "start_ms")),
                        super::short(text(row, "style"), 12),
                        super::short(text(row, "text"), 95)
                    );
                    let response = ui.add_sized(
                        [ui.available_width() - 3., 23.],
                        Button::new(line)
                            .truncate()
                            .selected(n == self.position)
                            .frame(false),
                    );
                    if response.clicked() {
                        self.position = n
                    }
                    if response.double_clicked() {
                        cmd = Some(Command::Select(i))
                    }
                }
            });
        if let Some(i) = self.hits.get(self.position).copied() {
            ui.horizontal(|ui| {
                if ok(ui, "Перейти", true) {
                    cmd = Some(Command::Select(i))
                }
                if self.mode == Mode::Select && ok(ui, "Выбрать найденные", true) {
                    cmd = Some(Command::Tool(
                        "project_select",
                        json!({"ids":ids(&self.hits)}),
                    ));
                }
                if self.mode == Mode::Replace {
                    let valid = !self.query.is_empty()
                        && if self.field == 0 {
                            valid_segment(&self.replace)
                        } else {
                            !self.replace.contains(',')
                        };
                    if ok(ui, "Заменить", valid) {
                        cmd = Some(Command::Batch(vec![self.replacement(&rows[i], i)]));
                    }
                    if ok(ui, "Заменить все", valid) {
                        cmd = Some(Command::Batch(
                            self.hits
                                .iter()
                                .map(|&j| self.replacement(&rows[j], j))
                                .collect(),
                        ));
                    }
                }
            });
        }
        if self.field == 0 {
            label(
                ui,
                "Поиск по фрагментам текста. Теги и рисунки сохраняются.",
            )
        }
        cmd
    }
    fn jump(&mut self, ui: &mut Ui, rows: &[Value], duration: i64, video: bool) -> Option<Command> {
        let mut cmd = None;
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.alternate, false, "По номеру строки");
            ui.add_enabled_ui(video, |ui| {
                ui.selectable_value(&mut self.alternate, true, "По времени видео");
            });
        });
        if self.alternate {
            ui.horizontal(|ui| {
                ui.add(TextEdit::singleline(&mut self.time).font(TextStyle::Monospace));
                let at = stamp(&self.time).filter(|&t| duration <= 0 || t < duration);
                if ok(ui, "Перейти", at.is_some()) {
                    cmd = at.map(Command::Seek)
                }
            });
            label(ui, "Часы:минуты:секунды.сотые");
        } else {
            ui.horizontal(|ui| {
                ui.label("Реплика");
                ui.add(DragValue::new(&mut self.line).range(1..=rows.len()));
                label(ui, format!("из {}", rows.len()));
                if ok(ui, "Перейти", self.line > 0 && self.line <= rows.len()) {
                    cmd = Some(Command::Select(self.line - 1))
                }
            });
            if let Some(row) = rows.get(self.line.saturating_sub(1)) {
                label(
                    ui,
                    format!(
                        "{}   {}",
                        clock(ms(row, "start_ms")),
                        super::short(text(row, "text"), 95)
                    ),
                )
            }
        }
        cmd
    }
    fn translate(&mut self, ui: &mut Ui, rows: &[Value]) -> Option<Command> {
        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.line > 1, Button::new("Назад"))
                .clicked()
            {
                self.line -= 1
            }
            ui.add(DragValue::new(&mut self.line).range(1..=rows.len()));
            label(ui, format!("из {}", rows.len()));
            if ui
                .add_enabled(self.line < rows.len(), Button::new("Далее"))
                .clicked()
            {
                self.line += 1
            }
        });
        let i = self.line.checked_sub(1)?;
        let row = rows.get(i)?;
        label(
            ui,
            format!(
                "{}   –   {}      {}      {}",
                clock(ms(row, "start_ms")),
                clock(ms(row, "end_ms")),
                text(row, "style"),
                text(row, "actor")
            ),
        );
        let original: Vec<_> = parts(row).collect();
        if original.is_empty() {
            label(ui, "В этой строке нет текста для перевода.")
        } else {
            ui.label(super::short(text(row, "text"), 300));
            let edited = self
                .translations
                .entry(i)
                .or_insert_with(|| original.iter().map(|s| s.to_string()).collect());
            for (p, (src, dst)) in original.iter().zip(edited.iter_mut()).enumerate() {
                ui.push_id((i, p), |ui| {
                    label(ui, *src);
                    ui.horizontal(|ui| {
                        ui.add(
                            TextEdit::singleline(dst)
                                .desired_width(402.)
                                .hint_text("Перевод"),
                        );
                        if ui.small_button("Оригинал").clicked() {
                            *dst = src.to_string();
                        }
                    });
                });
            }
        }
        self.translations.retain(|&id, values| {
            rows.get(id)
                .is_some_and(|r| parts(r).ne(values.iter().map(String::as_str)))
        });
        ui.separator();
        let valid = self
            .translations
            .values()
            .flatten()
            .all(|s| valid_segment(s));
        if !valid {
            note(ui, "Вводите обычный текст без блоков ASS и разрывов.")
        } else {
            label(
                ui,
                format!(
                    "Изменено строк   {}     Разметка и тайминг сохранятся.",
                    self.translations.len()
                ),
            );
        }
        if ok(
            ui,
            "Применить переводы",
            valid && !self.translations.is_empty(),
        ) {
            return Some(Command::Batch(
                self.translations
                    .iter()
                    .map(|(i, segs)| json!({"id":i+1,"segments":segs}))
                    .collect(),
            ));
        }
        None
    }
    fn properties(&mut self, ui: &mut Ui, doc: &Value) -> Option<Command> {
        let mut fields = json!({});
        let mut valid = true;
        Grid::new("script-info")
            .spacing(vec2(12., 6.))
            .show(ui, |ui| {
                for (key, value) in &mut self.info {
                    ui.label(match *key {
                        "Title" => "Название",
                        "Original Script" => "Автор",
                        "Original Translation" => "Перевод",
                        "Original Editing" => "Редактура",
                        "Original Timing" => "Тайминг",
                        "Script Updated By" => "Обновил",
                        "PlayResX" => "Ширина",
                        "PlayResY" => "Высота",
                        "WrapStyle" => "Переносы (0–3)",
                        "ScaledBorderAndShadow" => "Масштаб контура и тени",
                        "YCbCr Matrix" => "Матрица YCbCr",
                        _ => key,
                    });
                    if *key == "ScaledBorderAndShadow" {
                        ComboBox::from_id_salt("scaled")
                            .selected_text(if value.is_empty() {
                                "По умолчанию"
                            } else {
                                value.as_str()
                            })
                            .show_ui(ui, |ui| {
                                for (v, s) in [("", "По умолчанию"), ("yes", "Да"), ("no", "Нет")]
                                {
                                    ui.selectable_value(value, v.to_string(), s);
                                }
                            });
                    } else {
                        ui.add(TextEdit::singleline(value).desired_width(295.));
                    }
                    ui.end_row();
                    if text(&doc["script_info"], key) != value {
                        let val = value.trim();
                        if !val.is_empty() {
                            valid &= match *key {
                                "PlayResX" | "PlayResY" => matches!(val.parse::<u16>(), Ok(1..)),
                                "WrapStyle" => matches!(val, "0" | "1" | "2" | "3"),
                                _ => true,
                            };
                        }
                        fields[*key] = if val.is_empty() {
                            Value::Null
                        } else {
                            json!(val)
                        }
                    }
                }
            });
        if !valid {
            note(ui, "Размеры от 1 до 65535, режим переносов от 0 до 3.")
        } else {
            label(
                ui,
                "Изменение разрешения не пересчитывает координаты. Пустое поле удаляет свойство.",
            )
        }
        if ok(
            ui,
            "Применить",
            valid && fields.as_object().is_some_and(|f| !f.is_empty()),
        ) {
            Some(Command::Tool("ass_info", json!({"fields":fields})))
        } else {
            None
        }
    }
    fn split(&mut self, ui: &mut Ui, rows: &[Value]) -> Option<Command> {
        let row = rows.get(self.line.checked_sub(1)?)?;
        let source = text(row, "text");
        let length = source.chars().count();
        if length < 2 {
            note(ui, "Недостаточно текста для разделения.");
            return None;
        }
        ui.add(Slider::new(&mut self.amount, 1..=length as i64 - 1).text("Символ в ASS"));
        let at = self.amount.clamp(1, length as i64 - 1) as usize;
        let (left, right) = source.split_at(source.char_indices().nth(at)?.0);
        ui.label(super::short(left, 190));
        ui.label(super::short(right, 190));
        ui.horizontal(|ui| {
            ui.label("Время разделения");
            ui.add(TextEdit::singleline(&mut self.time).font(TextStyle::Monospace));
        });
        let t = stamp(&self.time).filter(|&t| t > ms(row, "start_ms") && t < ms(row, "end_ms"));
        let valid = t.is_some() && !left.rsplit_once('{').is_some_and(|(_, s)| !s.contains('}'));
        if !valid {
            note(ui, "Выберите время внутри реплики и позицию вне тегов.")
        }
        if ok(ui, "Разделить", valid) {
            Some(Command::Tool(
                "edit_split",
                json!({"id":self.line,"at":at,"time_ms":t}),
            ))
        } else {
            None
        }
    }
    fn batch(
        &mut self,
        ui: &mut Ui,
        rows: &[Value],
        selected: usize,
        doc: &Value,
        fonts: &[String],
    ) -> Option<Command> {
        ui.horizontal_wrapped(|ui| {
            for (scope, s) in [
                (Scope::Current, "Текущая"),
                (Scope::Selection, "Выделение"),
                (Scope::Following, "От текущей"),
                (Scope::All, "Все строки"),
            ] {
                ui.add_enabled_ui(scope != Scope::Selection || !self.ids.is_empty(), |ui| {
                    ui.selectable_value(&mut self.scope, scope, s);
                });
            }
            ui.checkbox(&mut self.comments, "Комментарии");
        });
        let chosen = candidates(rows, self.scope, selected, &self.ids, self.comments);
        let count = chosen.len();
        label(ui, format!("Строк в обработке   {count}"));
        ui.separator();
        let mut enabled = count > 0;
        match self.mode {
            Mode::Shift => {
                ui.horizontal(|ui| {
                    ui.label("Сдвиг");
                    ui.add(
                        DragValue::new(&mut self.amount)
                            .range(-35_999_990..=35_999_990)
                            .speed(10.)
                            .suffix(" мс"),
                    );
                    if ui.button("Сменить знак").clicked() {
                        self.amount = -self.amount;
                    }
                    if ui
                        .button("К кадру")
                        .on_hover_text("Совместить начало текущей реплики с курсором видео")
                        .clicked()
                    {
                        self.amount = stamp(&self.time).unwrap_or_default()
                            - rows.get(selected).map_or(0, |r| ms(r, "start_ms"));
                    }
                });
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.which, 0, "Начало и конец");
                    ui.selectable_value(&mut self.which, 1, "Только начало");
                    ui.selectable_value(&mut self.which, 2, "Только конец");
                });
                self.amount = self.amount / 10 * 10;
                if let Some(i) = chosen
                    .iter()
                    .find(|&&i| shifted(&rows[i], self.amount, self.which).is_none())
                {
                    note(
                        ui,
                        format!("Неверное время у строки №{} после сдвига.", i + 1),
                    );
                    enabled = false;
                } else if let Some(&i) = chosen.first() {
                    if let Some((s, e)) = shifted(&rows[i], self.amount, self.which) {
                        label(
                            ui,
                            format!(
                                "Строка №{} после сдвига    {} – {}",
                                i + 1,
                                clock(s),
                                clock(e)
                            ),
                        );
                    }
                }
                enabled &= self.amount != 0;
            }
            Mode::Timing => {
                ui.horizontal(|ui| {
                    ui.label("Минимальный зазор");
                    ui.add(
                        DragValue::new(&mut self.amount)
                            .range(0..=60000)
                            .speed(10.)
                            .suffix(" мс"),
                    );
                });
                label(ui,"Устранить наложения соседних реплик по времени. Сократить предыдущую или передвинуть следующую, сохраняя минимум 10 мс.");
                enabled &= count >= 2;
            }
            Mode::Style => {
                ComboBox::from_id_salt("pick-style")
                    .width(275.)
                    .selected_text(super::short(&self.style, 28))
                    .show_ui(ui, |ui| {
                        for style in style_list(doc) {
                            ui.selectable_value(&mut self.style, style.into(), style);
                        }
                    });
                enabled &= style_list(doc).any(|s| s == self.style)
                    && chosen
                        .iter()
                        .any(|&i| text(&rows[i], "style") != self.style);
            }
            Mode::Colour => {
                ui.horizontal(|ui| {
                    for (tag, s) in [
                        ("1c", "Основной"),
                        ("2c", "Караоке"),
                        ("3c", "Контур"),
                        ("4c", "Тень"),
                    ] {
                        ui.selectable_value(&mut self.tag, tag.into(), s);
                    }
                });
                ui.horizontal(|ui| {
                    let [r, g, b] = self.colour;
                    let mut rgba = [r, g, b, 255];
                    if crate::workspace::colour_button(
                        ui,
                        &mut rgba,
                        crate::eyedropper::Target::Dialog,
                    )
                    .changed()
                    {
                        self.colour = [rgba[0], rgba[1], rgba[2]];
                    }
                    let [r, g, b] = self.colour;
                    ui.monospace(format!("#{r:02X}{g:02X}{b:02X}"));
                    label(ui, "Вставить цвет в начальный блок ASS.");
                });
            }
            Mode::Font => {
                ui.horizontal(|ui| {
                    ui.label("Шрифт");
                    ui.add(TextEdit::singleline(&mut self.value).desired_width(268.));
                    if ui.button("Выбрать…").clicked() {
                        let sample = rows.get(selected).map_or("", |r| text(r, "text"));
                        self.picker.start(sample, fonts, &self.value);
                    }
                    if ui.button("Очистить").clicked() {
                        self.value.clear();
                    }
                });
                label(ui, "Шрифт будет задан тегом в начале каждой реплики.");
                enabled &= !self.value.trim().is_empty() && !self.value.contains(['{', '}', '\\']);
            }
            Mode::Text => {
                for (i, s) in [
                    "Верхний регистр",
                    "Нижний регистр",
                    "Убрать повторные пробелы",
                    "Убрать теги и рисунки",
                    "Сделать комментарием",
                    "Сделать репликой",
                ]
                .iter()
                .enumerate()
                {
                    ui.radio_value(&mut self.which, i, *s);
                }
                if self.which == 3 {
                    note(ui, "Рисунки и форматирование будут удалены.")
                }
            }
            Mode::Duplicate => label(ui, "Копии появятся сразу после исходных строк."),
            _ => return None,
        }
        ui.add_space(4.);
        if !ok(ui, "Применить", enabled) {
            return None;
        }
        let list = ids(&chosen);
        match self.mode {
            Mode::Shift => Some(Command::Batch(
                chosen
                    .iter()
                    .filter_map(|&i| {
                        shifted(&rows[i], self.amount, self.which)
                            .map(|(s, e)| json!({"id":i+1,"start_ms":s,"end_ms":e}))
                    })
                    .collect(),
            )),
            Mode::Timing => Some(Command::Tool(
                "timing_fix",
                json!({"ids":list,"gap_ms":self.amount,"min_ms":10}),
            )),
            Mode::Style => Some(Command::Batch(
                list.iter()
                    .map(|id| json!({"id":id,"style":self.style}))
                    .collect(),
            )),
            Mode::Font | Mode::Colour => {
                let [r, g, b] = self.colour;
                let (tag, v) = if self.mode == Mode::Colour {
                    (self.tag.as_str(), format!("&H{b:02X}{g:02X}{r:02X}&"))
                } else {
                    ("fn", self.value.trim().to_owned())
                };
                Some(Command::Tool(
                    "edit_set_tag",
                    json!({"ids":list,"tag":tag,"value":v}),
                ))
            }
            Mode::Text if self.which == 3 => {
                Some(Command::Tool("edit_strip_tags", json!({"ids":list})))
            }
            Mode::Text => Some(Command::Batch(
                chosen
                    .iter()
                    .map(|&i| {
                        if self.which >= 4 {
                            return json!({"id":i+1,"comment":self.which==4});
                        }
                        let segments: Vec<_> = parts(&rows[i])
                            .map(|s| match self.which {
                                0 => s.to_uppercase(),
                                1 => s.to_lowercase(),
                                _ => single_spaces(s),
                            })
                            .collect();
                        json!({"id":i+1,"segments":segments})
                    })
                    .collect(),
            )),
            Mode::Duplicate => Some(Command::Tool("edit_duplicate", json!({"ids":list}))),
            _ => None,
        }
    }
}

// Keep word boundaries on either side of ASS tags.
fn single_spaces(s: &str) -> String {
    let mut previous_space = false;
    s.chars()
        .filter(|c| {
            let repeated = previous_space && *c == ' ';
            previous_space = *c == ' ';
            !repeated
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dimensions() {
        assert_eq!(
            resolution(&json!({"play_res_x":1920,"script_info":{"PlayResY":"1080"}})),
            [1920, 1080]
        );
        assert_eq!(resolution(&json!({})), [384, 288]);
    }
    #[test]
    fn selection_bounds() {
        assert_eq!(
            selection(&json!({"snapshot":{"selection":[3,0,1,1,7]}}), 3),
            [0, 2]
        );
    }
    #[test]
    fn shift_bounds() {
        let r = json!({"start_ms":150,"end_ms":600});
        assert_eq!(shifted(&r, -150, 0), Some((0, 450)));
        assert_eq!(shifted(&r, -151, 0), None);
        assert_eq!(shifted(&r, 450, 1), None);
        assert_eq!(shifted(&r, -450, 2), None);
    }
    #[test]
    fn preserve_segments() {
        assert_eq!(single_spaces("  два   слова  "), " два слова ");
        assert!(!valid_segment(r"{\b1}"));
        assert!(!valid_segment(r"1\N2"));
    }
}
