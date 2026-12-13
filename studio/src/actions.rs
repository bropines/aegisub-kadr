use super::*;
mod catalog;
mod icons;
use catalog::{group, key, position, title, GROUPS};

const KEYS: &[(&str, &str, Modifiers, Key)] = &[
    ("edit/line/duplicate", "Ctrl+D", Modifiers::CTRL, Key::D),
    ("edit/find_replace", "Ctrl+H", Modifiers::CTRL, Key::H),
    ("subtitle/find", "Ctrl+F", Modifiers::CTRL, Key::F),
    ("subtitle/find/next", "F3", Modifiers::NONE, Key::F3),
    ("subtitle/new", "Ctrl+N", Modifiers::CTRL, Key::N),
    ("edit/style/bold", "Ctrl+B", Modifiers::CTRL, Key::B),
    ("edit/style/italic", "Ctrl+I", Modifiers::CTRL, Key::I),
    ("edit/style/underline", "Ctrl+U", Modifiers::CTRL, Key::U),
    ("grid/move/up", "Alt+↑", Modifiers::ALT, Key::ArrowUp),
    ("grid/move/down", "Alt+↓", Modifiers::ALT, Key::ArrowDown),
    (
        "time/shift",
        "Ctrl+Shift+T",
        Modifiers::CTRL.plus(Modifiers::SHIFT),
        Key::T,
    ),
];
fn shortcut(key: &str) -> &'static str {
    match key {
        "subtitle/open" => "Ctrl+O",
        "subtitle/save" => "Ctrl+S",
        "edit/undo" => "Ctrl+Z",
        "edit/redo" => "Ctrl+Y",
        "video/play" => "Пробел",
        "edit/line/delete" => "Delete",
        _ => KEYS.iter().find(|k| k.0 == key).map_or("", |k| k.1),
    }
}
fn id(a: &Value) -> Option<usize> {
    a["id"].as_u64().map(|n| n as usize)
}

fn row(ui: &mut Ui, key: &str, text: &str, hint: &str, focused: bool) -> Response {
    let w = ui.available_width().max(226.);
    let (r, response) = ui.allocate_exact_size(vec2(w, 27.), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), text));
    if ui.is_rect_visible(r) {
        let p = ui.painter();
        let hot = response.hovered() || response.has_focus();
        if hot || focused {
            p.rect_filled(
                r,
                5.,
                if hot {
                    Color32::from_rgb(53, 61, 83)
                } else {
                    RAISED
                },
            );
        }
        let danger = key.ends_with("delete");
        let ink = if danger {
            Color32::from_rgb(255, 157, 154)
        } else if hot || focused {
            ACCENT
        } else {
            MUTED
        };
        icons::icon(p, r.left_center() + vec2(16., 0.), key, ink);
        let mut right = r.right() - 10.;
        if !hint.is_empty() {
            right = p
                .text(
                    pos2(right, r.center().y),
                    Align2::RIGHT_CENTER,
                    hint,
                    FontId::proportional(12.),
                    if hot { WHITE } else { MUTED },
                )
                .left()
                - 12.;
        }
        let mut job = text::LayoutJob::simple_singleline(
            text.to_owned(),
            FontId::proportional(14.),
            if danger { ink } else { WHITE },
        );
        job.wrap = text::TextWrapping::truncate_at_width((right - r.left() - 34.).max(1.));
        let g = p.layout_job(job);
        p.galley(
            pos2(r.left() + 34., r.center().y - g.size().y * 0.5),
            g,
            WHITE,
        );
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub(crate) fn item(ui: &mut Ui, key: &str, label: &str, shortcut: &str) -> bool {
    let clicked = row(ui, key, label, shortcut, false).clicked();
    if clicked {
        ui.close_menu();
    }
    clicked
}

fn choice(ui: &mut Ui, a: &Value, focused: bool) -> Response {
    let resp = row(ui, key(a), title(a), shortcut(key(a)), focused);
    let help = a["help"].as_str().unwrap_or_default();
    if !help.is_empty() {
        resp.on_hover_text(help)
    } else {
        resp.on_hover_text(title(a))
    }
}

fn popup(ui: &mut Ui, draw: impl FnOnce(&mut Ui)) {
    let screen = ui.ctx().screen_rect();
    ui.set_width((screen.width() - 26.).clamp(226., 322.));
    ui.spacing_mut().item_spacing.y = 1.;
    ui.spacing_mut().interact_size.y = 27.;
    ScrollArea::vertical()
        .max_height((screen.height() - 132.).max(135.))
        .show(ui, draw);
}

fn menu(ui: &mut Ui, list: &[Value], idx: usize, selected: &mut Option<usize>) {
    let mut entries: Vec<_> = list
        .iter()
        .filter(|a| group(key(a)) == idx && id(a).is_some())
        .collect();
    entries.sort_by_key(|a| position(key(a)));
    popup(ui, |ui| {
        if entries.is_empty() {
            ui.label(label("Нет доступных команд"));
            return;
        }
        let mut last = None;
        for chunk in entries.chunk_by(|a, b| position(key(a)) == position(key(b))) {
            let (order, sub) = position(key(chunk[0]));
            if last.is_some_and(|s| s != order / 10) {
                ui.separator();
            }
            last = Some(order / 10);
            let mut draw = |ui: &mut Ui| {
                for &a in chunk {
                    if choice(ui, a, false).clicked() {
                        *selected = id(a);
                        ui.close_menu();
                    }
                }
            };
            if sub.is_empty() {
                draw(ui);
            } else {
                let padding = ui.spacing().button_padding.x;
                ui.spacing_mut().button_padding.x = 34.;
                let r = ui
                    .menu_button(RichText::new(sub).size(14.), |ui| popup(ui, draw))
                    .response;
                ui.spacing_mut().button_padding.x = padding;
                icons::icon(
                    ui.painter(),
                    r.rect.left_center() + vec2(16., 0.),
                    key(chunk[0]),
                    if r.hovered() { ACCENT } else { MUTED },
                );
            }
        }
    });
}

fn matches_query(a: &Value, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    let k = key(a);
    let haystack = format!(
        "{} {} {} {} {} {} {}",
        title(a),
        k,
        a["title"].as_str().unwrap_or_default(),
        a["help"].as_str().unwrap_or_default(),
        GROUPS[group(k)],
        position(k).1,
        shortcut(k)
    )
    .to_lowercase();
    q.split_whitespace().all(|word| haystack.contains(word))
}

impl Studio {
    pub(crate) fn run_action(&mut self, id: usize) {
        if let Some(key) = self.doc["snapshot"]["actions"]
            .as_array()
            .and_then(|list| list.iter().find(|a| self::id(a) == Some(id)))
            .map(|a| key(a).to_owned())
        {
            if self.route_action(&key) {
                return;
            }
        }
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
        let enabled = enabled && self.connected;
        let mut selected = None;
        let mut search = enabled && ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::K));
        if enabled && !ctx.wants_keyboard_input() {
            if let Some(list) = self.doc["snapshot"]["actions"].as_array() {
                for &(k, _, mods, button) in KEYS {
                    if ctx.input_mut(|i| i.consume_key(mods, button)) {
                        selected = list.iter().find(|a| key(a) == k).and_then(id);
                        break;
                    }
                }
            }
        }
        TopBottomPanel::top("commands")
            .exact_height(32.)
            .frame(
                Frame::new()
                    .fill(RAISED)
                    .inner_margin(Margin::symmetric(10, 0)),
            )
            .show(ctx, |ui| {
                if !enabled {
                    ui.disable()
                }
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.;
                    if ui.button(RichText::new("Стили…").color(ACCENT)).clicked() {
                        if self.dirty {
                            self.fail("Сначала примените правку текста")
                        } else {
                            self.styles.open(&self.doc, &self.style)
                        }
                    }
                    controls::divider(ui);
                    if let Some(list) = self.doc["snapshot"]["actions"].as_array() {
                        let width = ui.available_width();
                        let n = if width >= 840. {
                            9
                        } else if width >= 570. {
                            5
                        } else if width >= 380. {
                            3
                        } else {
                            0
                        };
                        for (idx, name) in GROUPS[..n].iter().enumerate() {
                            ui.menu_button(*name, |ui| menu(ui, list, idx, &mut selected));
                        }
                        if n < 9 {
                            ui.menu_button(if n == 0 { "Меню" } else { "Ещё" }, |ui| {
                                ui.set_width(184.);
                                ui.spacing_mut().interact_size.y = 27.;
                                for (idx, name) in GROUPS.iter().enumerate().skip(n) {
                                    ui.menu_button(*name, |ui| menu(ui, list, idx, &mut selected));
                                }
                            });
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let r = ui.button(if ui.available_width() > 163. {
                                "       Команды   Ctrl+K"
                            } else {
                                "       Ctrl+K"
                            });
                            icons::icon(
                                ui.painter(),
                                r.rect.left_center() + vec2(15., 0.),
                                "search",
                                ACCENT,
                            );
                            search |= r.on_hover_text("Найти команду").clicked();
                        });
                    } else {
                        ui.label(label("Команды доступны с комплектным Aegisub"));
                    }
                });
            });
        if search {
            self.search = Some(String::new());
            ctx.data_mut(|d| d.insert_temp(Id::new("command_cursor"), 0usize));
        }
        if let Some(id) = selected {
            self.run_action(id)
        }
    }

    pub(crate) fn action_search(&mut self, ctx: &Context) {
        let Some(q) = &mut self.search else { return };
        let mut open = true;
        let mut selected = None;
        let cursor_id = Id::new("command_cursor");
        let mut cursor = ctx
            .data(|d| d.get_temp::<usize>(cursor_id))
            .unwrap_or_default();
        let (up, down, enter, esc) = ctx.input_mut(|i| {
            [Key::ArrowUp, Key::ArrowDown, Key::Enter, Key::Escape]
                .map(|k| i.consume_key(Modifiers::NONE, k))
                .into()
        });
        Window::new("Поиск команд")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_width((ctx.screen_rect().width() - 56.).clamp(245., 540.));
                let field = ui.add(
                    TextEdit::singleline(q)
                        .desired_width(f32::INFINITY)
                        .hint_text("Название, сочетание клавиш или действие…"),
                );
                field.request_focus();
                if field.changed() {
                    cursor = 0;
                }
                let filter = q.trim().to_lowercase();
                let mut found: Vec<_> = self.doc["snapshot"]["actions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|a| id(a).is_some() && matches_query(a, &filter))
                    .collect();
                found.sort_by_key(|a| {
                    (
                        !filter.is_empty() && !title(a).to_lowercase().starts_with(&filter),
                        group(key(a)),
                        position(key(a)),
                    )
                });
                let count = found.len();
                cursor = cursor.min(count.saturating_sub(1));
                if count > 0 {
                    if up {
                        cursor = (cursor + count - 1) % count;
                    }
                    if down {
                        cursor = (cursor + 1) % count;
                    }
                    if enter {
                        selected = id(found[cursor]);
                    }
                }
                ui.label(label(format!(
                    "Найдено {count}       ↑ ↓  выбор       Enter  выполнить       Esc  закрыть"
                )));
                ui.separator();
                ui.spacing_mut().item_spacing.y = 1.;
                ScrollArea::vertical()
                    .max_height((ctx.screen_rect().height() - 224.).clamp(100., 390.))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if count == 0 {
                            ui.label("Совпадений нет");
                        }
                        for (i, a) in found.into_iter().enumerate() {
                            let r = choice(ui, a, cursor == i);
                            if cursor == i && (up || down || field.changed()) {
                                r.scroll_to_me(None);
                            }
                            if r.clicked() {
                                selected = id(a);
                            }
                        }
                    });
            });
        ctx.data_mut(|d| d.insert_temp(cursor_id, cursor));
        if !open || selected.is_some() || esc {
            self.search = None;
        }
        if let Some(id) = selected.filter(|_| !esc) {
            self.run_action(id)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn left_aligned_rows_leave_room_for_shortcuts() {
        let ctx = Context::default();
        let output = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                ui.set_width(322.);
                row(ui, "edit/undo", "Отменить", "Ctrl+Z", false);
                row(ui, "edit/line/duplicate", "Дублировать", "Ctrl+D", true);
            });
        });
        let left = |text: &str| {
            output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == text => Some(t.pos.x),
                    _ => None,
                })
                .unwrap()
        };
        assert_eq!(left("Отменить"), left("Дублировать"));
        assert!(left("Ctrl+Z") > left("Отменить") + 175.);
    }
    #[test]
    fn search_handles_shortcuts_and_nested_groups() {
        let a = json!({"key":"edit/style/bold","title":"Bold"});
        assert!(matches_query(&a, "оформление жирный"));
        assert!(matches_query(&a, "ctrl+b"));
        assert!(!matches_query(&a, "цвет"));
        assert_ne!(
            position("grid/sort/start"),
            position("grid/sort/start/selected")
        );
        assert_eq!(group("kadr/text"), 0);
        assert_eq!(group("kadr/qc"), 6);
    }
}
