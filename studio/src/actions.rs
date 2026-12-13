use super::*;
const GROUPS: [&str; 9] = [
    "Правка",
    "Субтитры",
    "Тайминг",
    "Видео",
    "Аудио",
    "Таблица",
    "Инструменты",
    "Автоматизация",
    "Справка",
];
fn group(key: &str) -> usize {
    match key.split('/').next().unwrap_or("") {
        "edit" => 0,
        "subtitle" => 1,
        "time" | "timecode" | "keyframe" => 2,
        "video" => 3,
        "audio" => 4,
        "grid" => 5,
        "tool" | "app" => 6,
        "help" => 8,
        _ => 7,
    }
}
fn matches_query(a: &Value, q: &str) -> bool {
    q.is_empty()
        || ["title", "key", "help"]
            .iter()
            .any(|k| a[*k].as_str().unwrap_or("").to_lowercase().contains(q))
}
fn choice(ui: &mut Ui, a: &Value) -> Option<usize> {
    let title = a["title"].as_str()?;
    let id = a["id"].as_u64()? as usize;
    ui.push_id(id, |ui| {
        ui.add_sized(
            [ui.available_width().max(230.), 24.],
            Button::new(title)
                .frame(false)
                .wrap_mode(TextWrapMode::Wrap),
        )
        .on_hover_text(format!(
            "{}\n{}",
            a["help"].as_str().unwrap_or(""),
            a["key"].as_str().unwrap_or("")
        ))
        .clicked()
        .then_some(id)
    })
    .inner
}
impl Studio {
    pub(crate) fn run_action(&mut self, id: usize) {
        if self.dirty {
            self.fail("Сначала примените или сбросьте правку реплики");
            return;
        }
        if !self.host.editor() || !self.connected || !self.doc["snapshot"]["actions"].is_array() {
            self.fail("Для команд запустите Studio с комплектным движком");
            return;
        }
        if self.pending != 0 || self.locked || self.classic {
            self.fail("Дождитесь синхронизации или остановите воспроизведение");
            return;
        }
        if self.host.get("Kadr.Update") != 0 {
            self.fail("Проект обновляется. Повторите команду");
            return;
        }
        self.looping = false;
        self.host.set("Kadr.Action", id);
        self.classic = true;
    }
    pub(crate) fn actions(&mut self, ctx: &Context, enabled: bool) {
        let mut selected = None;
        let mut search = enabled && ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::K));
        TopBottomPanel::top("commands")
            .exact_height(30.)
            .frame(
                Frame::new()
                    .fill(RAISED)
                    .inner_margin(Margin::symmetric(10, 0)),
            )
            .show(ctx, |ui| {
                if !enabled || !self.connected {
                    ui.disable()
                }
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 9.;
                    if ui.button(RichText::new("Стили…").color(ACCENT)).clicked() {
                        if self.dirty {
                            self.fail("Сначала примените правку текста")
                        } else {
                            self.styles.open(&self.doc, &self.style)
                        }
                    }
                    controls::divider(ui);
                    if let Some(list) = self.doc["snapshot"]["actions"].as_array() {
                        for (idx, title) in GROUPS.iter().enumerate() {
                            ui.menu_button(*title, |ui| {
                                ui.set_width(313.);
                                ScrollArea::vertical()
                                    .max_height((ctx.screen_rect().height() - 138.).max(170.))
                                    .show(ui, |ui| {
                                        for a in list.iter().filter(|a| {
                                            group(a["key"].as_str().unwrap_or("")) == idx
                                        }) {
                                            if let Some(id) = choice(ui, a) {
                                                selected = Some(id);
                                                ui.close_menu();
                                            }
                                        }
                                    });
                            });
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            search |= ui
                                .button(if ui.available_width() > 131. {
                                    "Команды    Ctrl+K"
                                } else {
                                    "Ctrl+K"
                                })
                                .clicked();
                        });
                    } else {
                        ui.label(label("Команды доступны с комплектным Aegisub"));
                    }
                });
            });
        if search {
            self.search = Some(String::new());
        }
        if let Some(id) = selected {
            self.run_action(id)
        }
    }
    pub(crate) fn action_search(&mut self, ctx: &Context) {
        let Some(q) = &mut self.search else { return };
        let mut open = true;
        let mut selected = None;
        Window::new("Поиск команд")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_width(490.);
                ui.add(
                    TextEdit::singleline(q)
                        .desired_width(f32::INFINITY)
                        .hint_text("Название или действие…"),
                )
                .request_focus();
                let filter = q.trim().to_lowercase();
                ScrollArea::vertical().max_height(380.).show(ui, |ui| {
                    let mut count = 0;
                    for a in self.doc["snapshot"]["actions"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|a| matches_query(a, &filter))
                    {
                        if let Some(id) = choice(ui, a) {
                            selected = Some(id)
                        }
                        count += 1;
                    }
                    if count == 0 {
                        ui.label("Совпадений нет");
                    }
                });
            });
        if !open || selected.is_some() || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.search = None
        }
        if let Some(id) = selected {
            self.run_action(id)
        }
    }
}
