use super::*;
use std::{
    fs,
    path::{Path, PathBuf},
};
mod charset;
mod timing;
pub(crate) use timing::save_timing;

enum Dialog {
    Aspect(String),
    Charset(charset::Charset),
    Backup(Vec<PathBuf>, String),
}
#[derive(Default)]
pub(crate) struct Extra {
    dialog: Option<Dialog>,
    video: String,
    original: [u32; 2],
    aspect: Option<f64>,
}
impl Extra {
    pub(crate) fn is_open(&self) -> bool {
        self.dialog.is_some()
    }
    fn size(&self) -> [u32; 2] {
        let [w, h] = self.original;
        match self.aspect {
            Some(r) if h > 0 => [(h as f64 * r).round().max(1.) as u32, h],
            _ => [w, h],
        }
    }
}

fn parse_ratio(value: &str) -> Option<f64> {
    let s = value.trim().replace(',', ".");
    let parse = |s: &str| {
        s.trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.)
    };
    let r = if let Some((a, b)) = s.split_once([':', '/', '×', 'x', 'X']) {
        parse(a)? / parse(b)?
    } else {
        parse(&s)?
    };
    (0.5..=5.).contains(&r).then_some(r)
}

fn backups() -> Vec<PathBuf> {
    // Match Aegisub's explicit, portable and per-user profile precedence.
    let local = backend::home().join("Aegisub");
    let absolute = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let home = if cfg!(feature = "smoke") {
        local
    } else if let Some(user) = absolute("AEGISUB_USER_DIR") {
        user
    } else {
        let data = absolute("AEGISUB_DATA_DIR").unwrap_or(local);
        if data.join("config.json").is_file() {
            data
        } else {
            absolute("APPDATA")
                .map(|d| d.join("Aegisub"))
                .unwrap_or(data)
        }
    };
    let mut files = Vec::new();
    for dir in ["autosave", "autoback", "recovered"] {
        if let Ok(entries) = fs::read_dir(home.join(dir)) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("ass"))
                    && entry.file_type().is_ok_and(|t| t.is_file())
                {
                    files.push(p);
                }
            }
        }
    }
    files.sort_by_cached_key(|p| std::cmp::Reverse(p.metadata().and_then(|m| m.modified()).ok()));
    files
}

impl Studio {
    pub(crate) fn extra_source_size(&mut self, w: u32, h: u32) {
        self.sync_video_path();
        self.extra.original = [w, h];
        let [w, h] = self.extra.size();
        self.canvas.set_source_size(w, h);
    }
    fn sync_video_path(&mut self) {
        if self.extra.video != self.file("video") {
            self.extra.video = self.file("video").to_owned();
            self.extra.aspect = None;
            self.extra.original = [0, 0];
            if matches!(self.extra.dialog, Some(Dialog::Aspect(_))) {
                self.extra.dialog = None;
            }
        }
    }
    fn set_aspect(&mut self, aspect: Option<f64>) {
        self.extra.aspect = aspect;
        let [w, h] = self.extra.size();
        self.canvas.set_source_size(w, h);
    }
    pub(crate) fn extra_action(&mut self, key: &str) -> bool {
        match key {
            "subtitle/open/charset" => {
                if let Some(path) = picker::pick(key) {
                    match charset::Charset::new(path) {
                        Ok(state) => self.extra.dialog = Some(Dialog::Charset(state)),
                        Err(e) => self.fail(&e),
                    }
                }
            }
            "subtitle/open/autosave" => {
                self.extra.dialog = Some(Dialog::Backup(backups(), String::new()))
            }
            "keyframe/save" | "timecode/save" => {
                if !self.video() {
                    self.fail("Сначала откройте видео");
                } else if let Some(path) = picker::pick(key) {
                    self.send("save_timing", json!({"action":key,"path":path}));
                }
            }
            k if k.starts_with("video/aspect/") => {
                self.sync_video_path();
                let [w, h] = self.extra.original;
                if !self.video() || w == 0 || h == 0 {
                    self.fail("Сначала откройте видео");
                    return true;
                }
                match k {
                    "video/aspect/default" => self.set_aspect(None),
                    "video/aspect/wide" => self.set_aspect(Some(16. / 9.)),
                    "video/aspect/full" => self.set_aspect(Some(4. / 3.)),
                    "video/aspect/cinematic" => self.set_aspect(Some(2.35)),
                    "video/aspect/custom" => {
                        self.extra.dialog = Some(Dialog::Aspect(
                            self.extra
                                .aspect
                                .map(|v| v.to_string())
                                .unwrap_or_else(|| format!("{w}×{h}")),
                        ))
                    }
                    _ => return false,
                }
            }
            _ => return false,
        }
        true
    }

    pub(crate) fn draw_extra(&mut self, ctx: &Context) {
        self.sync_video_path();
        let Some(mut state) = self.extra.dialog.take() else {
            return;
        };
        let title = match state {
            Dialog::Aspect(_) => "Пропорции видео",
            Dialog::Charset(_) => "Открыть с выбором кодировки",
            Dialog::Backup(..) => "Автосохранения и резервные копии",
        };
        let mut open = true;
        let mut done = false;
        let mut args = None;
        Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_width((ctx.screen_rect().width() - 60.).clamp(345., 482.));
                match &mut state {
                    Dialog::Aspect(input) => {
                        ui.label(label("Меняет только отображение видео в Studio."));
                        let field = ui.add(
                            TextEdit::singleline(input)
                                .desired_width(f32::INFINITY)
                                .hint_text("16:9, 2,35 или 1920×1080"),
                        );
                        ui.horizontal_wrapped(|ui| {
                            for s in ["4:3", "16:9", "2,35", "1:1", "9:16"] {
                                if ui.selectable_label(*input == s, s).clicked() {
                                    *input = s.into();
                                }
                            }
                        });
                        if let Some(r) = parse_ratio(input) {
                            let (area, _) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 118.),
                                Sense::hover(),
                            );
                            ui.painter().rect_filled(area, 6., BG);
                            let height = 102f32.min((area.width() - 16.) / r as f32);
                            let frame = Rect::from_center_size(
                                area.center(),
                                vec2(height * r as f32, height),
                            );
                            ui.painter()
                                .rect_filled(frame, 3., Color32::from_rgb(46, 57, 84));
                            ui.painter().rect_stroke(
                                frame,
                                3.,
                                Stroke::new(1.0_f32, ACCENT),
                                StrokeKind::Inside,
                            );
                            ui.painter().text(
                                frame.center(),
                                Align2::CENTER_CENTER,
                                format!("{r:.3}"),
                                FontId::monospace(13.),
                                WHITE,
                            );
                        } else {
                            ui.colored_label(
                                Color32::LIGHT_RED,
                                "Введите пропорцию от 0,5 до 5,0.",
                            );
                        }
                        ui.horizontal(|ui| {
                            if let Some(r) = parse_ratio(input) {
                                if primary(ui, "Применить")
                                    || (field.lost_focus()
                                        && ui.input(|i| i.key_pressed(Key::Enter)))
                                {
                                    self.set_aspect(Some(r));
                                    done = true;
                                }
                            }
                            if button(ui, "Исходные пропорции") {
                                self.set_aspect(None);
                                done = true;
                            }
                        });
                    }
                    Dialog::Charset(encoding) => {
                        args = encoding.draw(ui);
                    }
                    Dialog::Backup(files, filter) => {
                        ui.add(
                            TextEdit::singleline(filter)
                                .desired_width(f32::INFINITY)
                                .hint_text("Название файла…"),
                        );
                        let q = filter.trim().to_lowercase();
                        let mut visible = 0;
                        ScrollArea::vertical().max_height(280.).show(ui, |ui| {
                            for file in files.iter() {
                                let Some(path) = file.to_str() else { continue };
                                let name = leaf(path);
                                if !name.to_lowercase().contains(&q) {
                                    continue;
                                }
                                visible += 1;
                                if ui
                                    .selectable_label(false, name)
                                    .on_hover_text(path)
                                    .clicked()
                                {
                                    args = Some(json!({"path":path}));
                                }
                            }
                            if visible == 0 {
                                ui.label("Копий не найдено");
                            }
                        });
                        ui.separator();
                        ui.label(label("После открытия сохраните проект под новым именем."));
                        if button(ui, "Выбрать другой файл…") {
                            if let Some(path) = picker::pick("subtitle/open/autosave") {
                                args = Some(json!({"path":path}));
                            }
                        }
                    }
                }
            });
        if let Some(a) = args {
            self.send("project_open", a);
        } else if open && !done && !ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.extra.dialog = Some(state);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ratio_accepts_common_forms_and_rejects_nonfinite_or_invalid_values() {
        for s in ["16:9", "1920×1080", "1280x720", "16 / 9"] {
            assert_eq!(parse_ratio(s), Some(16. / 9.));
        }
        assert_eq!(parse_ratio("2,35"), Some(2.35));
        for s in ["", "0:0", "1:0", "1:2:3", "-4:-3", "NaN", "0.1", "5.1"] {
            assert_eq!(parse_ratio(s), None);
        }
    }
}
