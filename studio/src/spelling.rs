//! Windows dictionaries run on a worker with its own COM apartment.
use crate::Studio;
use eframe::egui::{self, Context};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    ops::Range,
    sync::mpsc::{self, Receiver},
};

struct Issue {
    row: usize,
    part: usize,
    range: Range<usize>,
    word: String,
    suggestions: Vec<String>,
    fix: Option<String>,
}
type Lines = BTreeMap<usize, Value>;
enum Reply {
    Languages(Vec<String>),
    Checked(Vec<Issue>),
}
#[derive(Default)]
pub(crate) struct Spelling {
    open: bool,
    lang: String,
    choices: Vec<String>,
    job: Option<Receiver<Result<Reply, String>>>,
    lines: Lines,
    issues: Vec<Issue>,
    index: usize,
    replacement: String,
    message: String,
}

#[cfg(any(windows, test))]
fn byte_range(text: &str, start: u32, len: u32) -> Option<Range<usize>> {
    let at = |units: u32| {
        let mut left = units as usize;
        for (i, c) in text.char_indices() {
            if left == 0 {
                return Some(i);
            }
            left = left.checked_sub(c.len_utf16())?;
        }
        (left == 0).then_some(text.len())
    };
    (len > 0).then_some(at(start)?..at(start.checked_add(len)?)?)
}

#[cfg(windows)]
fn windows_check(lang: &str, lines: &Lines) -> windows::core::Result<Reply> {
    use windows::{
        core::{Result, HSTRING, PWSTR},
        Win32::{Globalization::*, System::Com::*},
    };
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }
    fn take(p: PWSTR) -> String {
        if p.is_null() {
            return String::new();
        }
        unsafe {
            let value = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0.cast()));
            value
        }
    }
    fn strings(items: IEnumString, limit: usize) -> Result<Vec<String>> {
        let mut out = vec![];
        for _ in 0..limit {
            let mut slot = [PWSTR::null()];
            let mut count = 0;
            unsafe { items.Next(&mut slot, Some(&mut count)).ok()? };
            if count == 0 {
                break;
            }
            out.push(take(slot[0]));
        }
        Ok(out)
    }
    // All interfaces are released on this thread before Apartment drops.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let _apartment = Apartment;
        let factory: ISpellCheckerFactory = CoCreateInstance(
            &SpellCheckerFactory,
            None,
            CLSCTX_INPROC_SERVER | CLSCTX_LOCAL_SERVER,
        )?;
        if lang.is_empty() {
            return Ok(Reply::Languages(strings(
                factory.SupportedLanguages()?,
                1024,
            )?));
        }
        let checker = factory.CreateSpellChecker(&HSTRING::from(lang))?;
        let mut issues = vec![];
        for (&row, segs) in lines {
            for (part, segment) in segs.as_array().into_iter().flatten().enumerate() {
                let Some(text) = segment.as_str().filter(|s| !s.trim().is_empty()) else {
                    continue;
                };
                let errors = checker.Check(&HSTRING::from(text))?;
                loop {
                    let mut current = None;
                    errors.Next(&mut current).ok()?;
                    let Some(error) = current else { break };
                    let Some(range) = byte_range(text, error.StartIndex()?, error.Length()?) else {
                        continue;
                    };
                    let word = text[range.clone()].to_owned();
                    let suggestions = match error.CorrectiveAction()? {
                        CORRECTIVE_ACTION_REPLACE => vec![take(error.Replacement()?)],
                        CORRECTIVE_ACTION_DELETE => vec![String::new()],
                        CORRECTIVE_ACTION_GET_SUGGESTIONS => checker
                            .Suggest(&HSTRING::from(&word))
                            .and_then(|v| strings(v, 6))
                            .unwrap_or_default(),
                        _ => continue,
                    };
                    issues.push(Issue {
                        row,
                        part,
                        range,
                        word,
                        suggestions,
                        fix: None,
                    });
                    if issues.len() == 300 {
                        return Ok(Reply::Checked(issues));
                    }
                }
            }
        }
        Ok(Reply::Checked(issues))
    }
}
impl Spelling {
    pub(crate) fn is_open(&self) -> bool {
        self.open
    }
    fn launch(&mut self, lang: String) {
        self.issues.clear();
        self.message.clear();
        let lines = self.lines.clone();
        let (tx, rx) = mpsc::channel();
        self.job = Some(rx);
        std::thread::spawn(move || {
            #[cfg(windows)]
            let result =
                windows_check(&lang, &lines).map_err(|e| format!("Ошибка проверки Windows • {e}"));
            #[cfg(not(windows))]
            let result = {
                let _ = (lines, lang);
                Err("Системная проверка доступна в Windows".to_string())
            };
            let _ = tx.send(result);
        });
    }
    fn visit(&mut self, i: usize) {
        self.index = i;
        if let Some(item) = self.issues.get(i) {
            self.replacement = item
                .fix
                .as_ref()
                .or(item.suggestions.first())
                .unwrap_or(&item.word)
                .clone();
        }
    }
    fn edits(&self, rows: &[Value]) -> Option<Vec<Value>> {
        let mut edits = Lines::new();
        // Windows enumerates in reading order. Replace from the end to retain source offsets.
        for item in self.issues.iter().rev() {
            let Some(replacement) = &item.fix else {
                continue;
            };
            let source = self.lines.get(&item.row)?;
            if rows.get(item.row)?.get("segments")? != source {
                return None;
            }
            let segments = edits.entry(item.row).or_insert_with(|| source.clone());
            let mut text = segments[item.part].as_str()?.to_owned();
            if text.get(item.range.clone())? != item.word {
                return None;
            }
            text.replace_range(item.range.clone(), replacement);
            segments[item.part] = Value::String(text);
        }
        Some(
            edits
                .into_iter()
                .map(|(i, segments)| json!({"id":i+1,"segments":segments}))
                .collect(),
        )
    }
}
impl Studio {
    pub(crate) fn start_spelling(&mut self) {
        if self.spelling.is_open() {
            return;
        }
        let s = &mut self.spelling;
        s.open = true;
        s.lines.clear();
        s.launch(String::new());
    }
    pub(crate) fn draw_spelling(&mut self, ctx: &Context) {
        let s = &mut self.spelling;
        if !s.open {
            return;
        }
        if let Some(job) = &s.job {
            match job.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(80))
                }
                result => {
                    s.job = None;
                    match result.unwrap_or_else(|_| Err("Проверка прервана".into()))
                    {
                        Err(e) => s.message = e,
                        Ok(Reply::Languages(list)) => {
                            if !list.contains(&s.lang) {
                                s.lang = list
                                    .iter()
                                    .find(|l| l.eq_ignore_ascii_case("ru-RU"))
                                    .or_else(|| list.iter().find(|l| l.starts_with("ru")))
                                    .or(list.first())
                                    .cloned()
                                    .unwrap_or_default()
                            }
                            s.choices = list;
                            if s.choices.is_empty() {
                                s.message =
                                    "Нет словарей. Добавьте язык в параметрах Windows.".into()
                            }
                        }
                        Ok(Reply::Checked(items)) => {
                            s.issues = items;
                            s.visit(0);
                            if s.issues.is_empty() {
                                s.message = "Ошибок не найдено".into()
                            }
                        }
                    }
                }
            }
        }
        let mut open = true;
        let mut apply = false;
        egui::Window::new("Проверка орфографии")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_width(480.);
                let count = s.issues.iter().filter(|i| i.fix.is_some()).count();
                ui.horizontal(|ui| {
                    ui.label("Словарь Windows");
                    ui.add_enabled_ui(s.job.is_none() && count == 0, |ui| {
                        let old = s.lang.clone();
                        egui::ComboBox::from_id_salt("spell-language")
                            .selected_text(&s.lang)
                            .show_ui(ui, |ui| {
                                for l in &s.choices {
                                    ui.selectable_value(&mut s.lang, l.clone(), l);
                                }
                            });
                        if old != s.lang {
                            s.issues.clear();
                            s.message.clear()
                        }
                        if ui
                            .add_enabled(!s.lang.is_empty(), egui::Button::new("Проверить"))
                            .clicked()
                        {
                            s.lines = self
                                .rows
                                .iter()
                                .enumerate()
                                .filter(|(_, r)| r["comment"] != true && r["segments"].is_array())
                                .map(|(i, r)| (i, r["segments"].clone()))
                                .collect();
                            s.launch(s.lang.clone());
                        }
                    });
                    if s.job.is_some() {
                        ui.spinner();
                    }
                });
                if !s.message.is_empty() {
                    ui.label(&s.message);
                }
                if s.issues.is_empty() {
                    ui.weak("Проверяются реплики без комментариев и тегов ASS.");
                    return;
                }
                ui.separator();
                let item = &s.issues[s.index];
                let word = item.word.clone();
                ui.horizontal(|ui| {
                    ui.strong(format!(
                        "{} из {}   ·   Строка {}",
                        s.index + 1,
                        s.issues.len(),
                        item.row + 1
                    ));
                    if item.fix.is_some() {
                        ui.label("Исправлено");
                    }
                });
                if s.issues.len() == 300 {
                    ui.weak("Показаны первые 300 ошибок. После правок проверьте снова.");
                }
                ui.label(
                    egui::RichText::new(&word)
                        .size(18.)
                        .color(egui::Color32::from_rgb(158, 180, 255)),
                );
                ui.add(
                    egui::Label::new(s.lines[&item.row][item.part].as_str().unwrap_or(""))
                        .truncate(),
                );
                ui.horizontal_wrapped(|ui| {
                    for alt in &item.suggestions {
                        if ui
                            .selectable_label(
                                *alt == s.replacement,
                                if alt.is_empty() {
                                    "Удалить"
                                } else {
                                    alt
                                },
                            )
                            .clicked()
                        {
                            s.replacement = alt.clone()
                        }
                    }
                });
                ui.text_edit_singleline(&mut s.replacement);
                ui.horizontal(|ui| {
                    if ui.button("Назад").clicked() {
                        s.visit(s.index.checked_sub(1).unwrap_or(s.issues.len() - 1))
                    }
                    if ui.button("Пропустить").clicked() {
                        s.visit((s.index + 1) % s.issues.len())
                    }
                    let safe = !s.replacement.contains(['{', '}', '\n', '\r', '\0'])
                        && ![r"\N", r"\n", r"\h"]
                            .iter()
                            .any(|v| s.replacement.contains(v));
                    let one = ui
                        .add_enabled(
                            safe,
                            egui::Button::new(if s.replacement.is_empty() {
                                "Удалить слово"
                            } else {
                                "Заменить"
                            }),
                        )
                        .clicked();
                    let all = ui
                        .add_enabled(safe, egui::Button::new("Заменить все"))
                        .clicked();
                    if one || all {
                        for (i, issue) in s.issues.iter_mut().enumerate() {
                            if i == s.index || all && issue.word == word {
                                issue.fix = (s.replacement != word).then(|| s.replacement.clone())
                            }
                        }
                        let next = (1..=s.issues.len())
                            .map(|n| (s.index + n) % s.issues.len())
                            .find(|&i| s.issues[i].fix.is_none())
                            .unwrap_or(s.index);
                        s.visit(next);
                    }
                });
                ui.separator();
                apply = ui
                    .add_enabled(
                        count > 0 && !self.locked && !self.dirty,
                        egui::Button::new(format!("Применить правки  ·  {count}")),
                    )
                    .clicked();
            });
        if apply {
            if let Some(edits) = s.edits(&self.rows) {
                s.open = false;
                self.send("batch", json!({"edits":edits}));
                return;
            }
            s.message = "Текст изменился. Повторите проверку.".into();
            s.issues.clear();
        }
        s.open = open;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn unicode_offsets() {
        assert_eq!(super::byte_range("🐈 кот", 3, 3), Some(5..11));
        assert_eq!(super::byte_range("🐈 кот", 1, 1), None);
    }
}
