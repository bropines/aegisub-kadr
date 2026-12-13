use super::*;
use std::fs;

#[derive(Clone, Copy, PartialEq)]
struct Settings {
    zoom: u32,
    size: u32,
    mono: bool,
    repeat: bool,
    delay: u32,
    selection: usize,
}
const COLORS: [Color32; 4] = [
    Color32::from_rgb(59, 75, 120),
    Color32::from_rgb(28, 92, 86),
    Color32::from_rgb(101, 65, 136),
    Color32::from_rgb(129, 77, 47),
];
impl Settings {
    fn parse(v: &Value) -> Self {
        Self {
            zoom: v["zoom"].as_u64().unwrap_or(100).clamp(80, 150) as u32,
            size: v["font"].as_u64().unwrap_or(16).clamp(12, 30) as u32,
            mono: v["mono"] == true,
            repeat: v["repeat"] == true,
            delay: v["delay"].as_u64().unwrap_or(500).min(2000) as u32,
            selection: v["selection"]
                .as_u64()
                .filter(|&n| n < COLORS.len() as u64)
                .unwrap_or(0) as usize,
        }
    }
    fn font(self) -> FontId {
        if self.mono {
            FontId::monospace(self.size as f32)
        } else {
            FontId::proportional(self.size as f32)
        }
    }
    fn apply(self, ctx: &Context) {
        ctx.set_zoom_factor(self.zoom as f32 / 100.);
        ctx.style_mut(|s| {
            s.interaction.tooltip_delay = self.delay as f32 / 1000.;
            s.visuals.selection.bg_fill = COLORS[self.selection];
        });
    }
    fn save(self) -> std::io::Result<()> {
        if cfg!(feature = "smoke") {
            return Ok(());
        }
        let dir =
            directory().ok_or_else(|| std::io::Error::other("Папка LOCALAPPDATA недоступна"))?;
        fs::create_dir_all(&dir)?;
        let tmp = dir.join(format!("preferences-{}.tmp", std::process::id()));
        fs::write(&tmp,json!({"zoom":self.zoom,"font":self.size,"mono":self.mono,"repeat":self.repeat,"delay":self.delay,"selection":self.selection}).to_string())?;
        fs::rename(tmp, dir.join("preferences.json"))
    }
}
fn directory() -> Option<std::path::PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join("Kadr"))
}

pub(crate) struct Preferences {
    active: Settings,
    edit: Option<Settings>,
    initialized: bool,
    error: Option<String>,
}
impl Default for Preferences {
    fn default() -> Self {
        let data = if cfg!(feature = "smoke") {
            None
        } else {
            directory()
                .and_then(|d| fs::read(d.join("preferences.json")).ok())
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        };
        Self {
            active: Settings::parse(&data.unwrap_or_default()),
            edit: None,
            initialized: false,
            error: None,
        }
    }
}
impl Preferences {
    pub(crate) fn is_open(&self) -> bool {
        self.edit.is_some()
    }
    pub(crate) fn open(&mut self) {
        self.edit = Some(self.active);
        self.error = None;
    }
    pub(crate) fn editor_font(&self) -> FontId {
        self.active.font()
    }
}

impl Studio {
    pub(crate) fn draw_preferences(&mut self, ctx: &Context) {
        let prefs = &mut self.prefs;
        if !prefs.initialized {
            prefs.initialized = true;
            prefs.active.apply(ctx);
            self.loop_line = prefs.active.repeat;
        } else if prefs.active.repeat != self.loop_line {
            prefs.active.repeat = self.loop_line;
            if let Some(edit) = prefs.edit.as_mut() {
                edit.repeat = self.loop_line;
            }
        }
        let Some(mut edit) = prefs.edit else { return };
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        Window::new("Настройки Studio")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                let screen = ctx.screen_rect();
                ui.set_width((screen.width() - 48.).clamp(320., 458.));
                ScrollArea::vertical()
                    .max_height((screen.height() - 106.).max(176.))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 9.;
                        ui.label(RichText::new("Интерфейс").strong().color(ACCENT));
                        Grid::new("studio-font")
                            .spacing(vec2(22., 10.))
                            .show(ui, |ui| {
                                ui.label("Масштаб");
                                ui.add(
                                    Slider::new(&mut edit.zoom, 80..=150)
                                        .step_by(5.)
                                        .suffix(" %"),
                                );
                                ui.end_row();
                                ui.label("Задержка подсказок");
                                ui.add(
                                    Slider::new(&mut edit.delay, 0..=2000)
                                        .step_by(100.)
                                        .suffix(" мс"),
                                );
                                ui.end_row();
                                ui.label("Выделение текста");
                                ui.horizontal(|ui| {
                                    for (i, c) in COLORS.iter().enumerate() {
                                        let b = Button::new(if i == edit.selection {
                                            "✓"
                                        } else {
                                            " "
                                        })
                                        .min_size(vec2(36., 23.))
                                        .fill(*c);
                                        if ui
                                            .add(b)
                                            .on_hover_text(
                                                ["Синий", "Бирюзовый", "Фиолетовый", "Медный"][i],
                                            )
                                            .clicked()
                                        {
                                            edit.selection = i;
                                        }
                                    }
                                });
                                ui.end_row();
                            });
                        ui.separator();
                        ui.label(RichText::new("Редактор реплик").strong().color(ACCENT));
                        ui.horizontal_wrapped(|ui| {
                            ui.add(Slider::new(&mut edit.size, 12..=30).suffix(" пт"));
                            ui.checkbox(&mut edit.mono, "Моноширинный шрифт");
                        });
                        Frame::new()
                            .fill(BG)
                            .corner_radius(6)
                            .inner_margin(10)
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.label(
                                    RichText::new("Первая реплика")
                                        .font(edit.font())
                                        .background_color(COLORS[edit.selection]),
                                );
                            });
                        ui.checkbox(
                            &mut edit.repeat,
                            "Повторять выбранную реплику при прослушивании",
                        );
                        ui.separator();
                        if let Some(e) = &prefs.error {
                            ui.colored_label(Color32::LIGHT_RED, e);
                        }
                        ui.horizontal(|ui| {
                            if button(ui, "Сбросить") {
                                edit = Settings::parse(&Value::Null);
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                apply = primary(ui, "Сохранить");
                                cancel = button(ui, "Отмена");
                            });
                        });
                    });
            });
        prefs.edit = Some(edit);
        if !open || cancel || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            prefs.edit = None;
        } else if apply {
            match edit.save() {
                Ok(()) => {
                    edit.apply(ctx);
                    self.loop_line = edit.repeat;
                    prefs.active = edit;
                    prefs.edit = None;
                }
                Err(e) => prefs.error = Some(format!("Не удалось записать настройки: {e}")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn malformed_settings_are_bounded() {
        let s = Settings::parse(&json!({"zoom":0,"font":400,"selection":999,"delay":"?"}));
        assert_eq!((s.zoom, s.size, s.selection, s.delay), (80, 30, 0, 500));
    }
}
