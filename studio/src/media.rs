//! Native Studio dialogs for the current video, karaoke, quality checks and local fonts.
use super::*;
use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(crate) struct Media {
    key: &'static str,
    pub(crate) report: Value,
    mode: usize,
    kanji: Kanji,
    effect: usize,
    equal: bool,
    marker: String,
    selection: bool,
    layer: bool,
    limits: [u32; 4],
    families: BTreeSet<String>,
    directory: String,
    collecting: Option<Receiver<String>>,
    result: String,
}

impl Media {
    pub fn is_open(&self) -> bool {
        !self.key.is_empty()
    }
}

impl Studio {
    pub(crate) fn media_action(&mut self, key: &str) -> bool {
        let mode = match key {
            "video/details" => "Видео",
            "audio/karaoke" => "Караоке",
            "tool/time/kanji" => "Тайминг кандзи",
            "tool/font_collector" => "Сбор шрифтов",
            "kadr/qc" => "Проверка качества",
            _ => return false,
        };
        if key == "tool/time/kanji" {
            self.media.kanji = Kanji::new(&self.ids(), self.rows.len());
            if self.rows.len() > 1 {
                self.send(
                    "media_read",
                    json!({"name":"karaoke_get","args":{"ids":[self.media.kanji.src]}}),
                );
            }
        }
        let m = &mut self.media;
        m.key = mode;
        m.report = Value::Null;
        if m.limits == [0; 4] {
            m.limits = [500, 7000, 20, 42];
            m.mode = 1;
            m.marker = "|".into();
        }
        if key == "tool/font_collector" {
            m.families = families(&self.doc, &self.rows);
            if m.directory.is_empty() {
                let default = std::env::var_os("USERPROFILE")
                    .map(PathBuf::from)
                    .unwrap_or_default();
                let parent = Path::new(self.doc["snapshot"]["subtitle"].as_str().unwrap_or(""))
                    .parent()
                    .filter(|p| p.is_absolute())
                    .unwrap_or(&default);
                m.directory = parent.join("Kadr Fonts").to_string_lossy().into();
            }
        }
        true
    }

    pub(crate) fn draw_media(&mut self, ctx: &Context) {
        if !self.media.is_open() {
            return;
        }
        let mut m = std::mem::take(&mut self.media);
        let mut open = true;
        let mut close = false;
        Window::new(m.key)
            .open(&mut open)
            .collapsible(false)
            .default_width(510.)
            .resizable(true)
            .vscroll(true)
            .show(ctx, |ui| {
                ui.add_space(5.);
                ui.add_enabled_ui(!self.locked, |ui| match m.key {
                    "Видео" => self.video_details(ui),
                    "Караоке" => close = self.karaoke_editor(ui, &mut m),
                    "Тайминг кандзи" => close = self.kanji_editor(ui, &mut m),
                    "Проверка качества" => close = self.quality_report(ui, &mut m),
                    _ => m.collect_fonts(ui, &self.fonts),
                });
                if self.error {
                    ui.colored_label(Color32::LIGHT_RED, &self.status);
                }
            });
        if !open || close || ctx.input(|i| i.key_pressed(Key::Escape)) {
            m.key = "";
        }
        self.media = m;
    }

    fn video_details(&self, ui: &mut Ui) {
        if !self.video() {
            ui.label("Видео не открыто");
            return;
        }
        let v = &self.doc["snapshot"]["media"];
        ui.strong(leaf(self.file("video")));
        ui.label(label(self.file("video")));
        ui.separator();
        let val = |k: &str| match &v[k] {
            Value::Null => "—".into(),
            Value::String(s) => s.clone(),
            n => n.to_string(),
        };
        Grid::new("video-facts")
            .spacing(vec2(24., 8.))
            .show(ui, |ui| {
                for (key, value) in [
                    (
                        "Размер кадра",
                        format!("{} × {}", val("width"), val("height")),
                    ),
                    (
                        "Разрешение субтитров",
                        format!("{} × {}", self.doc["play_res_x"], self.doc["play_res_y"]),
                    ),
                    ("Длительность", clock(self.duration)),
                    ("Кадров", val("frames")),
                    ("Ключевых кадров", val("keys")),
                    ("Декодер", val("decoder")),
                    (
                        "Текущий кадр",
                        format!("{}   ·   {}", self.frame, clock(self.time)),
                    ),
                ] {
                    ui.label(label(key));
                    ui.label(value);
                    ui.end_row();
                }
            });
        if let Some(n) = v["frames"].as_f64().filter(|_| self.duration > 0) {
            ui.label(label(format!(
                "Средняя частота   {:.3} кадр/с",
                n * 1000. / self.duration as f64
            )));
        }
        if button(ui, "Копировать путь") {
            ui.ctx().copy_text(self.file("video").to_owned());
        }
    }

    fn karaoke_editor(&mut self, ui: &mut Ui, m: &mut Media) -> bool {
        let ids = self.ids();
        ui.label(label(format!("Выбрано реплик   {}", ids.len())));
        ui.strong("Деление строки");
        let before = (m.mode, m.effect, m.equal, m.marker.clone());
        ui.horizontal_wrapped(|ui| {
            for (i, s) in ["По разделителю", "По словам", "По символам"]
                .iter()
                .enumerate()
            {
                ui.selectable_value(&mut m.mode, i, *s);
            }
        });
        if m.mode == 0 {
            ui.horizontal(|ui| {
                ui.label("Разделитель");
                ui.add(
                    TextEdit::singleline(&mut m.marker)
                        .desired_width(70.)
                        .char_limit(16),
                );
                ui.label(label("Например, при|вет"));
            });
        }
        ui.strong("Подсветка");
        ui.horizontal_wrapped(|ui| {
            for (i, s) in ["Сразу  \\k", "Плавно  \\kf", "Контур  \\ko"]
                .iter()
                .enumerate()
            {
                ui.selectable_value(&mut m.effect, i, *s);
            }
        });
        ui.checkbox(&mut m.equal, "Равная длительность всех частей");
        if !m.equal {
            ui.label(label("Время распределяется по числу символов."));
        }
        if before != (m.mode, m.effect, m.equal, m.marker.clone()) {
            m.report = Value::Null;
        }
        let args = json!({"ids":ids,"mode":(["marker","word","char"][m.mode]),"kind":(["k","kf","ko"][m.effect]),"weights":if m.equal{"equal"}else{"char"},"marker":if m.mode==0{&m.marker}else{"|"}});
        let mut close = false;
        ui.add_enabled_ui(
            !ids.is_empty() && (m.mode != 0 || !m.marker.is_empty()),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    if button(ui, "Предпросмотр") {
                        self.send(
                            "media_read",
                            json!({"name":"karaoke_auto_timings","args":args}),
                        );
                    }
                    if primary(ui, "Разметить") {
                        self.send("tool", json!({"name":"karaoke_generate","args":args}));
                        close = true;
                    }
                });
                if let Some(lines) = m.report["lines"].as_array() {
                    ScrollArea::vertical().max_height(170.).show(ui, |ui| {
                        for l in lines.iter().take(100) {
                            ui.monospace(format!(
                                "{}    {}",
                                l["id"],
                                l["text"].as_str().unwrap_or("")
                            ));
                        }
                        if lines.len() > 100 {
                            ui.label("Показаны первые 100 строк");
                        }
                    });
                }
                ui.separator();
                ui.label(label("Для строк с готовыми тегами караоке"));
                ui.horizontal_wrapped(|ui| {
                    for (title, name) in [
                        ("Подогнать время", "karaoke_retime"),
                        ("Сменить подсветку", "karaoke_set_kind"),
                        ("Снять разметку", "karaoke_remove"),
                    ] {
                        if button(ui, title) {
                            self.send(
                                "tool",
                                json!({"name":name,"args":{"ids":ids,"kind":args["kind"]}}),
                            );
                            close = true;
                        }
                    }
                });
            },
        );
        close
    }

    fn quality_report(&mut self, ui: &mut Ui, m: &mut Media) -> bool {
        let before = (m.limits, m.selection, m.layer);
        Grid::new("quality-filters")
            .spacing(vec2(12., 7.))
            .show(ui, |ui| {
                for (i, name) in [
                    "Минимум, мс",
                    "Максимум, мс",
                    "Символов в секунду",
                    "Символов в строке",
                ]
                .iter()
                .enumerate()
                {
                    ui.label(*name);
                    ui.add(
                        DragValue::new(&mut m.limits[i])
                            .range(1..=999999)
                            .speed(if i < 2 { 10. } else { 1. }),
                    );
                    ui.end_row();
                }
            });
        ui.checkbox(&mut m.layer, "Искать пересечения только внутри одного слоя");
        ui.checkbox(&mut m.selection, "Проверить только выбранные реплики");
        if before != (m.limits, m.selection, m.layer) {
            m.report = Value::Null;
        }
        let [lo, hi, cps, width] = m.limits;
        if lo > hi {
            ui.label("Минимум превышает максимум");
            return false;
        }
        if primary(ui, "Проверить") {
            let mut args = json!({"min_ms":lo,"max_ms":hi,"max_cps":cps,"max_chars":width,"same_layer":m.layer});
            if m.selection {
                let ids = self.ids();
                if ids.is_empty() {
                    self.fail("Выберите реплики");
                    return false;
                }
                args["ids"] = json!(ids);
            }
            self.send("media_read", json!({"name":"qc_check","args":args}));
        }
        let (Some(issues), Some(overlaps)) = (
            m.report["issues"].as_array(),
            m.report["overlaps"].as_array(),
        ) else {
            return false;
        };
        let count = issues.len() + overlaps.len();
        ui.separator();
        ui.strong(format!(
            "Проверено   {}      Замечаний   {count}",
            m.report["checked"]
        ));
        if m.report["truncated"] == true {
            ui.label("Показаны первые 5000 пересечений");
        }
        let mut close = false;
        ScrollArea::vertical()
            .max_height(260.)
            .show_rows(ui, 20., count, |ui, range| {
                for i in range {
                    let row = issues.get(i).unwrap_or_else(|| &overlaps[i - issues.len()]);
                    let id = row["id"].as_u64().unwrap_or(0) as usize;
                    let title = quality_title(row);
                    if ui
                        .add(
                            Button::new(format!("#{id}     {title}"))
                                .frame(false)
                                .min_size(vec2(0., 20.)),
                        )
                        .on_hover_text("Перейти к строке")
                        .clicked()
                        && id > 0
                    {
                        self.select(id - 1);
                        self.focus = true;
                        close = true;
                    }
                }
            });
        close
    }
}

fn quality_title(row: &Value) -> String {
    match row["code"].as_str().unwrap_or_default() {
        "short" => format!("Слишком короткая реплика  ·  {} мс", row["duration_ms"]),
        "long" => format!("Слишком длинная реплика  ·  {} мс", row["duration_ms"]),
        "high_cps" => format!(
            "Скорость чтения  ·  {:.1} симв./с",
            row["cps"].as_f64().unwrap_or_default()
        ),
        "empty" => "Пустая реплика".into(),
        "long_line" => "Слишком много символов в строке".into(),
        "invalid_duration" => "Неверная длительность".into(),
        "unbalanced_braces" => "Непарные фигурные скобки".into(),
        "unknown_style" => "Стиль не найден".into(),
        _ => format!(
            "Пересечение с #{}  ·  {} мс",
            row["other"], row["overlap_ms"]
        ),
    }
}

fn families(doc: &Value, rows: &[Value]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut add = |s: &str| {
        let name = s.trim().trim_start_matches('@');
        if !name.is_empty() {
            names.insert(name.to_owned());
        }
    };
    for style in doc["styles"].as_array().into_iter().flatten() {
        if let Some(name) = style["Fontname"].as_str() {
            add(name);
        }
    }
    for line in rows {
        for block in line["text"].as_str().unwrap_or("").split('{').skip(1) {
            if let Some((tags, _)) = block.split_once('}') {
                for tag in tags.split('\\').skip(1) {
                    if let Some(font) = tag.strip_prefix("fn") {
                        add(font.trim_end_matches(')'));
                    }
                }
            }
        }
    }
    names
}

impl Media {
    fn collect_fonts(&mut self, ui: &mut Ui, fonts: &[String]) {
        ui.strong(format!(
            "Семейств в стилях и тексте   {}",
            self.families.len()
        ));
        ScrollArea::vertical().max_height(190.).show(ui, |ui| {
            let installed: BTreeSet<_> = fonts.iter().map(|f| f.to_lowercase()).collect();
            for name in &self.families {
                ui.horizontal(|ui| {
                    ui.label(name);
                    if !installed.is_empty() && !installed.contains(&name.to_lowercase()) {
                        ui.label(label("Нет в списке Aegisub"));
                    }
                });
            }
        });
        ui.separator();
        ui.label("Новая локальная папка");
        ui.add_enabled_ui(self.collecting.is_none(),|ui|{
            ui.add(TextEdit::singleline(&mut self.directory).desired_width(f32::INFINITY));
            ui.label(label("Скопировать доступные начертания TTF, OTF и TTC из папок шрифтов Windows и текущего пользователя. Существующие папки не изменяются."));
            if !self.families.is_empty() && primary(ui,"Скопировать шрифты"){
                let dest=PathBuf::from(self.directory.trim());
                let (tx,rx)=std::sync::mpsc::channel();
                let wanted=self.families.clone();
                let ctx=ui.ctx().clone();
                self.result.clear();
                self.collecting=Some(rx);
                std::thread::spawn(move||{
                    let result=font_export(&dest,&wanted).unwrap_or_else(|e|format!("Экспорт не завершён. {e}"));
                    let _=tx.send(result);
                    ctx.request_repaint();
                });
            }
        });
        if let Some(rx) = &self.collecting {
            match rx.try_recv() {
                Ok(msg) => {
                    self.result = msg;
                    self.collecting = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.result = "Ошибка сбора шрифтов".into();
                    self.collecting = None;
                }
                Err(_) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Проверяю файлы шрифтов…");
                    });
                }
            }
        }
        if !self.result.is_empty() {
            ui.label(&self.result);
        }
    }
}

fn font_export(dest: &Path, wanted: &BTreeSet<String>) -> std::io::Result<String> {
    use ttf_parser::{fonts_in_collection, name_id, Face};
    #[cfg(windows)]
    if !matches!(dest.components().next(),Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_)))
    {
        return Err(std::io::Error::other("Укажите путь на локальном диске"));
    }
    if !dest.is_absolute() {
        return Err(std::io::Error::other("Укажите полный путь к новой папке"));
    }
    fs::create_dir(dest)?;
    let names: BTreeSet<_> = wanted.iter().map(|n| n.to_lowercase()).collect();
    let mut found = BTreeSet::new();
    let mut copied = 0;
    for (root, sub) in [
        ("WINDIR", "Fonts"),
        ("LOCALAPPDATA", r"Microsoft\Windows\Fonts"),
    ] {
        let Some(base) = std::env::var_os(root) else {
            continue;
        };
        let Ok(entries) = fs::read_dir(PathBuf::from(base).join(sub)) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !entry.file_type().is_ok_and(|t| t.is_file())
                || !path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                    matches!(e.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc")
                })
            {
                continue;
            }
            let Ok(bytes) = fs::read(&path) else { continue };
            let mut matching = BTreeSet::new();
            for i in 0..fonts_in_collection(&bytes).unwrap_or(1).min(256) {
                let Ok(face) = Face::parse(&bytes, i) else {
                    continue;
                };
                for n in face.names() {
                    if matches!(
                        n.name_id,
                        name_id::FAMILY | name_id::TYPOGRAPHIC_FAMILY | name_id::FULL_NAME
                    ) {
                        if let Some(name) = n
                            .to_string()
                            .map(|s| s.to_lowercase())
                            .filter(|s| names.contains(s))
                        {
                            matching.insert(name);
                        }
                    }
                }
            }
            if !matching.is_empty() {
                let file = dest.join(entry.file_name());
                let target = if file.exists() {
                    dest.join(format!("user-{}", entry.file_name().to_string_lossy()))
                } else {
                    file
                };
                fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(target)?
                    .write_all(&bytes)?;
                found.extend(matching);
                copied += 1;
            }
        }
    }
    let missing = wanted
        .iter()
        .filter(|n| !found.contains(&n.to_lowercase()))
        .cloned()
        .collect::<Vec<_>>();
    let mut result = format!("Скопировано файлов   {copied}\n{}", dest.display());
    if !missing.is_empty() {
        result.push_str(&format!("\nНе найдены   {}", missing.join(", ")));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn font_list_includes_overrides_and_ignores_literal_text() {
        let doc = json!({"styles":[{"Fontname":"Arial"},{"Fontname":"@Arial"}]});
        let rows = [json!({"text":r"{\i1\fnPT Sans\b1}Текст{\fn} \fnFake"})];
        assert_eq!(
            families(&doc, &rows),
            BTreeSet::from(["Arial".into(), "PT Sans".into()])
        );
    }
    #[test]
    fn export_requires_a_new_folder() {
        assert!(font_export(Path::new("relative"), &BTreeSet::new()).is_err());
        assert!(font_export(&std::env::temp_dir(), &BTreeSet::new()).is_err());
    }
}

#[derive(Default)]
struct Kanji {
    src: usize,
    dst: usize,
    groups: Vec<(usize, usize)>,
    left: usize,
    right: usize,
    sync: bool,
}

impl Kanji {
    fn new(ids: &[usize], len: usize) -> Self {
        let src = ids.first().copied().unwrap_or(1).clamp(1, len.max(1));
        let dst = ids.get(1).copied().unwrap_or_else(|| {
            if src < len {
                src + 1
            } else {
                src.saturating_sub(1).max(1)
            }
        });
        Self {
            src,
            dst,
            left: 1,
            right: 1,
            ..Default::default()
        }
    }
    fn reset(&mut self) {
        self.groups.clear();
        self.left = 1;
        self.right = 1;
    }
}

// Byte offsets into the original ASS. Insertion never serializes the existing tags.
fn kanji_units(text: &str) -> Result<Vec<(usize, char)>, &'static str> {
    let mut result = Vec::new();
    let mut s = text;
    while !s.is_empty() {
        if let Some(after) = s.strip_prefix('{') {
            let (block, next) = after.split_once('}').ok_or("Незакрытые фигурные скобки")?;
            if block.contains('{') {
                return Err("Вложенные фигурные скобки");
            }
            for tag in block.split('\\').skip(1).map(str::trim_start) {
                if tag.starts_with(['k', 'K']) {
                    return Err("В целевой строке уже есть караоке");
                }
                if tag.strip_prefix('p').is_some_and(|p| {
                    p.trim_start().starts_with(|c: char| c.is_ascii_digit()) && p.trim() != "0"
                }) {
                    return Err("Строки с рисунками не поддерживаются");
                }
            }
            s = next;
            continue;
        }
        if s.starts_with('}') {
            return Err("Лишняя фигурная скобка");
        }
        if s.starts_with(r"\N") || s.starts_with(r"\n") || s.starts_with(r"\h") {
            s = &s[2..];
            continue;
        }
        let ch = s.chars().next().unwrap();
        // Combining dakuten, handakuten and variation selectors belong to the preceding character.
        if !ch.is_whitespace()
            && !matches!(ch,'\u{3099}'|'\u{309a}'|'\u{fe00}'..='\u{fe0f}'|'\u{e0100}'..='\u{e01ef}')
        {
            result.push((text.len() - s.len(), ch));
        }
        s = &s[ch.len_utf8()..];
    }
    if result.is_empty() {
        return Err("В целевой строке нет текста");
    }
    Ok(result)
}

fn kanji_preview(
    raw: &str,
    units: &[(usize, char)],
    syll: &[Value],
    groups: &[(usize, usize)],
) -> Result<String, &'static str> {
    let mut result = String::new();
    let (mut src, mut dst, mut cursor) = (0, 0, 0);
    for &(n, m) in groups {
        if n == 0 || m == 0 || n > syll.len() - src || m > units.len() - dst {
            return Err("Проверьте границы группы");
        }
        let parts = &syll[src..src + n];
        let kind = parts[0]["kind"].as_str().unwrap_or("");
        if !matches!(kind, "k" | "K" | "kf" | "ko") || parts.iter().any(|s| s["kind"] != kind) {
            return Err("Объединяйте слоги одного типа подсветки");
        }
        let cs = parts
            .iter()
            .try_fold(0_u64, |sum, s| sum.checked_add(s["duration_cs"].as_u64()?))
            .ok_or("Неверная длительность слога")?;
        let offset = units[dst].0;
        result.push_str(&raw[cursor..offset]);
        result.push_str(&format!(r"{{\{kind}{cs}}}"));
        cursor = offset;
        src += n;
        dst += m;
    }
    result.push_str(&raw[cursor..]);
    Ok(result)
}

impl Studio {
    fn kanji_editor(&mut self, ui: &mut Ui, m: &mut Media) -> bool {
        if self.rows.len() < 2 {
            ui.label("Нужны две реплики — исходное караоке и перевод.");
            return false;
        }
        let k = &mut m.kanji;
        let old = (k.src, k.dst);
        let mut load = false;
        ui.horizontal_wrapped(|ui| {
            ui.label("Исходная строка");
            ui.add(DragValue::new(&mut k.src).range(1..=self.rows.len()));
            if button(ui, "Поменять") {
                std::mem::swap(&mut k.src, &mut k.dst);
            }
            ui.label("Кандзи");
            ui.add(DragValue::new(&mut k.dst).range(1..=self.rows.len()));
            load = button(ui, "Прочитать слоги");
        });
        if old != (k.src, k.dst) || load {
            k.reset();
        }
        if old.0 != k.src || load {
            m.report = Value::Null;
        }
        if k.src == k.dst {
            ui.label("Выберите разные строки");
            return false;
        }
        let (Some(from), Some(to)) = (self.rows.get(k.src - 1), self.rows.get(k.dst - 1)) else {
            return false;
        };
        let raw = to["text"].as_str().unwrap_or("");
        ui.label(label(short(from["text"].as_str().unwrap_or(""), 140)));
        ui.label(short(raw, 140));
        if from["comment"] == true || to["comment"] == true {
            ui.label("Выберите строки диалога");
            return false;
        }
        let units = match kanji_units(raw) {
            Ok(v) => v,
            Err(e) => {
                ui.label(e);
                return false;
            }
        };
        if load {
            self.send(
                "media_read",
                json!({"name":"karaoke_get","args":{"ids":[k.src]}}),
            );
            return false;
        }
        let row = &m.report["lines"][0];
        let Some(syll) = row["syllables"].as_array().filter(|_| row["id"] == k.src) else {
            return false;
        };
        if syll.is_empty() {
            ui.label("Нет слогов караоке в исходной строке");
            return false;
        }
        if syll.iter().any(|s| s["kind"] == "kt")
            || from["text"].as_str().is_some_and(|s| s.contains(r"\kt"))
        {
            ui.label("Абсолютные метки \\kt не поддерживаются");
            return false;
        }
        ui.separator();
        let used = k
            .groups
            .iter()
            .fold((0, 0), |(a, b), &(n, m)| (a + n, b + m));
        if used.0 > syll.len() || used.1 > units.len() {
            k.reset();
            return false;
        }
        let (n, d) = (syll.len() - used.0, units.len() - used.1);
        ui.label(label(format!(
            "Связано слогов   {} / {}      знаков   {} / {}",
            used.0,
            syll.len(),
            used.1,
            units.len()
        )));
        if n > 0 && d > 0 {
            ui.label("Выберите последний слог и последний знак группы");
            k.left = k.left.clamp(1, n);
            k.right = k.right.clamp(1, d);
            ui.horizontal_wrapped(|ui| {
                ui.add(DragValue::new(&mut k.left).range(1..=n).suffix(" сл."));
                for (j, s) in syll[used.0..].iter().take(12).enumerate() {
                    let text = s["text"].as_str().unwrap_or("").trim();
                    if ui
                        .selectable_label(
                            j < k.left,
                            if text.is_empty() {
                                "Пауза".into()
                            } else {
                                short(text, 18)
                            },
                        )
                        .on_hover_text(format!("{} сотых секунды", s["duration_cs"]))
                        .clicked()
                    {
                        k.left = j + 1;
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.add(DragValue::new(&mut k.right).range(1..=d).suffix(" зн."));
                for (j, &(_, ch)) in units[used.1..].iter().take(16).enumerate() {
                    if ui
                        .selectable_label(j < k.right, RichText::new(ch.to_string()).size(17.))
                        .clicked()
                    {
                        k.right = j + 1;
                    }
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            if n > 0 && d > 0 {
                ui.add_enabled_ui((k.left == n) == (k.right == d), |ui| {
                    if primary(ui, "Связать") {
                        k.groups.push((k.left, k.right));
                        k.left = 1;
                        k.right = 1;
                    }
                });
                if n == d && button(ui, "Остальные 1 к 1") {
                    k.groups.extend((0..n).map(|_| (1, 1)));
                }
            }
            if !k.groups.is_empty() {
                if button(ui, "Назад") {
                    (k.left, k.right) = k.groups.pop().unwrap();
                }
                if button(ui, "Сбросить") {
                    k.reset();
                }
            }
        });
        let preview = match kanji_preview(raw, &units, syll, &k.groups) {
            Ok(s) => s,
            Err(e) => {
                ui.label(e);
                return false;
            }
        };
        ui.separator();
        ui.monospace(&preview);
        ui.checkbox(
            &mut k.sync,
            "Также перенести начало и конец исходной строки",
        );
        if k.groups.iter().map(|g| g.0).sum::<usize>() == syll.len()
            && k.groups.iter().map(|g| g.1).sum::<usize>() == units.len()
            && primary(ui, "Применить к целевой строке")
        {
            let mut edit = json!({"id":k.dst,"text":preview,"raw":true});
            if k.sync {
                edit["start_ms"] = from["start_ms"].clone();
                edit["end_ms"] = from["end_ms"].clone();
            }
            self.send("edit", edit);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod kanji_tests {
    use super::*;
    #[test]
    fn japanese_groups_keep_unicode_markup_and_centiseconds() {
        let text = r"{\an5}今{\i1}日{\i0}\Nは";
        let units = kanji_units(text).unwrap();
        let syll = vec![
            json!({"kind":"kf","duration_cs":23}),
            json!({"kind":"kf","duration_cs":10}),
            json!({"kind":"k","duration_cs":8}),
        ];
        assert_eq!(
            kanji_preview(text, &units, &syll, &[(2, 2), (1, 1)]).unwrap(),
            r"{\an5}{\kf33}今{\i1}日{\i0}\N{\k8}は"
        );
        assert!(kanji_preview(text, &units, &syll, &[(3, 3)]).is_err());
        assert_eq!(kanji_units("は\u{3099}な").unwrap().len(), 2);
    }
    #[test]
    fn refuse_unsafe_kanji_targets() {
        for raw in [
            r"{\kf12}今",
            r"{\p1}m 0 0",
            r"{\i1今",
            r"今}",
            r"{\kt100}日",
        ] {
            assert!(kanji_units(raw).is_err());
        }
    }
}
