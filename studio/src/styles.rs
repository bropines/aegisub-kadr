//! Project style manager. Submit only changed ASS fields, preserving unfamiliar
//! fields and values not edited in the dialog.
use eframe::egui::*;
use serde_json::{json, Value};

const ACCENT: Color32 = Color32::from_rgb(158, 180, 255);
const MUTED: Color32 = Color32::from_rgb(166, 169, 184);
const DEEP: Color32 = Color32::from_rgb(25, 26, 30);
const COLORS: [(&str, &str); 4] = [
    ("PrimaryColour", "Текст"),
    ("SecondaryColour", "Караоке"),
    ("OutlineColour", "Контур"),
    ("BackColour", "Тень"),
];
const FLAGS: [(&str, &str); 4] = [
    ("Bold", "Жирный"),
    ("Italic", "Курсив"),
    ("Underline", "Подчёркнутый"),
    ("StrikeOut", "Зачёркнутый"),
];

fn styles(doc: &Value) -> &[Value] {
    doc["styles"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
}
fn name(style: &Value) -> &str {
    style["Name"].as_str().unwrap_or("")
}
fn number(style: &Value, k: &str) -> f64 {
    style[k]
        .as_f64()
        .or_else(|| style[k].as_str()?.trim().parse::<f64>().ok())
        .filter(|n| n.is_finite())
        .unwrap_or_default()
}
fn fallback() -> Value {
    json!({"Name":"Default","Fontname":"Arial","Fontsize":40,"PrimaryColour":"&H00FFFFFF",
        "SecondaryColour":"&H000000FF","OutlineColour":"&H00000000","BackColour":"&H80000000",
        "Bold":0,"Italic":0,"Underline":0,"StrikeOut":0,"ScaleX":100,"ScaleY":100,
        "Spacing":0,"Angle":0,"BorderStyle":1,"Outline":2,"Shadow":1,"Alignment":2,
        "MarginL":20,"MarginR":20,"MarginV":20,"Encoding":1})
}
fn rgba(value: &str) -> [u8; 4] {
    let raw = value.trim().trim_end_matches('&');
    let color = if let Some(h) = raw.strip_prefix("&H").or_else(|| raw.strip_prefix("&h")) {
        u32::from_str_radix(h, 16).unwrap_or_default()
    } else {
        raw.parse::<i64>().unwrap_or_default() as u32
    };
    let [r, g, b, a] = color.to_le_bytes();
    [r, g, b, 255 - a]
}
fn ass([r, g, b, a]: [u8; 4]) -> String {
    format!("&H{:02X}{b:02X}{g:02X}{r:02X}", 255 - a)
}

fn slider(
    ui: &mut Ui,
    draft: &mut Value,
    key: &str,
    caption: &str,
    range: std::ops::RangeInclusive<f64>,
    integer: bool,
) {
    ui.label(RichText::new(caption).size(12.).color(MUTED));
    let mut x = number(draft, key);
    let response = ui.add_sized(
        [63., 23.],
        DragValue::new(&mut x)
            .speed(if integer { 1. } else { 0.1 })
            .range(range)
            .clamp_existing_to_range(false)
            .max_decimals(if integer { 0 } else { 2 }),
    );
    if response.changed() {
        draft[key] = json!(x)
    }
}
fn heading(ui: &mut Ui, title: &str) {
    ui.add_space(3.);
    ui.label(RichText::new(title).size(13.).strong().color(ACCENT));
}
fn edit_fields(
    ui: &mut Ui,
    draft: &mut Value,
    picker: &mut crate::fonts::FontPicker,
    fonts: &[String],
) {
    heading(ui, "Шрифт");
    ui.horizontal(|ui| {
        let mut font = draft["Fontname"].as_str().unwrap_or_default().to_owned();
        if ui
            .add(
                TextEdit::singleline(&mut font)
                    .desired_width(209.)
                    .hint_text("Название шрифта"),
            )
            .changed()
        {
            draft["Fontname"] = json!(font)
        }
        if ui.button("Выбрать…").clicked() {
            picker.start("", fonts, draft["Fontname"].as_str().unwrap_or_default());
        }
        slider(ui, draft, "Fontsize", "Размер", 0.1..=10000., false);
    });
    ui.horizontal(|ui| {
        for (k, caption) in FLAGS {
            let mut active = number(draft, k) != 0.;
            if ui.checkbox(&mut active, caption).changed() {
                draft[k] = json!(if active { -1 } else { 0 });
            }
        }
    });
    heading(ui, "Цвет и прозрачность");
    Grid::new("palette")
        .num_columns(4)
        .spacing(vec2(12., 3.))
        .show(ui, |ui| {
            for (_, title) in COLORS {
                ui.label(RichText::new(title).size(12.).color(MUTED));
            }
            ui.end_row();
            for (k, _) in COLORS {
                ui.horizontal(|ui| {
                    let mut color = rgba(draft[k].as_str().unwrap_or(""));
                    let value = ass(color);
                    ui.spacing_mut().item_spacing.x = 3.;
                    ui.spacing_mut().interact_size.x = 29.;
                    if crate::workspace::colour_button(
                        ui,
                        &mut color,
                        crate::eyedropper::Target::Style(k),
                    )
                    .on_hover_text(&value)
                    .changed()
                    {
                        draft[k] = json!(ass(color))
                    }
                    ui.label(
                        RichText::new(format!("#{:02X}{:02X}{:02X}", color[0], color[1], color[2]))
                            .monospace()
                            .size(11.5),
                    )
                    .on_hover_text(format!(
                        "{}   Непрозрачность {:.0} %",
                        value,
                        color[3] as f32 / 2.55
                    ));
                });
            }
            ui.end_row();
        });
    heading(ui, "Контур и геометрия");
    ui.horizontal(|ui| {
        let mut box_bg = number(draft, "BorderStyle") == 3.;
        if ui
            .checkbox(&mut box_bg, "Подложка")
            .on_hover_text("Рамка вокруг текста вместо обводки")
            .changed()
        {
            draft["BorderStyle"] = json!(if box_bg { 3 } else { 1 })
        }
        ui.add_space(10.);
        slider(ui, draft, "Outline", "Толщина", 0.0..=1000., false);
        slider(ui, draft, "Shadow", "Тень", 0.0..=1000., false);
    });
    Grid::new("shape-fields")
        .num_columns(6)
        .spacing(vec2(6., 4.))
        .show(ui, |ui| {
            slider(ui, draft, "ScaleX", "Ширина, %", 0.1..=10000., false);
            slider(ui, draft, "ScaleY", "Высота, %", 0.1..=10000., false);
            slider(ui, draft, "Angle", "Угол, °", -3600.0..=3600., false);
            ui.end_row();
            slider(ui, draft, "Spacing", "Интервал", -1000.0..=1000., false);
            slider(ui, draft, "Encoding", "Кодировка", 0.0..=255., true);
            ui.end_row();
        });
    heading(ui, "Положение и отступы");
    ui.horizontal(|ui| {
        Grid::new("alignment").spacing(vec2(3., 3.)).show(ui, |ui| {
            for n in [7, 8, 9, 4, 5, 6, 1, 2, 3] {
                let selected = number(draft, "Alignment") == n as f64;
                let b = Button::new(RichText::new(n.to_string()).color(if selected {
                    DEEP
                } else {
                    MUTED
                }))
                .min_size(vec2(34., 22.))
                .fill(if selected {
                    ACCENT
                } else {
                    Color32::from_rgb(42, 44, 52)
                });
                if ui.add(b).clicked() {
                    draft["Alignment"] = json!(n)
                }
                if n % 3 == 0 {
                    ui.end_row()
                }
            }
        });
        ui.add_space(14.);
        Grid::new("margins").spacing(vec2(12., 3.)).show(ui, |ui| {
            for (k, caption) in [
                ("MarginL", "Слева"),
                ("MarginR", "Справа"),
                ("MarginV", "По вертикали"),
            ] {
                slider(ui, draft, k, caption, 0.0..=9999., true);
                ui.end_row();
            }
        });
    });
}

#[derive(Default)]
pub struct StyleEditor {
    open: bool,
    creating: bool,
    target: String,
    original: Value,
    draft: Value,
    picker: crate::fonts::FontPicker,
}
impl StyleEditor {
    pub(crate) fn sample_colour(&mut self, key: &str, rgb: [u8; 3]) {
        let mut color = rgba(self.draft[key].as_str().unwrap_or(""));
        color[..3].copy_from_slice(&rgb);
        self.draft[key] = json!(ass(color));
    }
    pub fn is_open(&self) -> bool {
        self.open
    }
    pub fn open(&mut self, doc: &Value, current: &str) {
        self.open = true;
        let list = styles(doc);
        if let Some(style) = list
            .iter()
            .find(|v| name(v) == current)
            .or_else(|| list.first())
        {
            self.select(style)
        } else {
            self.select(&fallback());
            self.creating = true;
        }
    }
    fn select(&mut self, style: &Value) {
        self.creating = false;
        self.target = name(style).to_owned();
        self.original = style.clone();
        self.draft = style.clone();
    }
    fn create(&mut self, doc: &Value) {
        let list = styles(doc);
        self.creating = true;
        self.target = (1..)
            .map(|i| format!("Стиль {i}"))
            .find(|s| !list.iter().any(|v| name(v) == s))
            .unwrap();
    }
    fn request(&self, doc: &Value) -> Result<Value, &'static str> {
        let target = self.target.trim();
        let base = name(&self.original);
        if target.is_empty() || target.contains([',', '\r', '\n', '\0']) {
            return Err("Укажите имя без запятых.");
        }
        if self.creating && styles(doc).iter().any(|v| name(v) == target) {
            return Err("Это имя уже занято.");
        }
        let font = self.draft["Fontname"].as_str().unwrap_or_default().trim();
        if font.is_empty() || font.contains([',', '\r', '\n', '\0']) {
            return Err("Проверьте название шрифта.");
        }
        if let Some(style) = styles(doc).iter().find(|v| name(v) == base) {
            if style != &self.original {
                return Err("Стиль изменился. Откройте окно заново.");
            }
        } else if !styles(doc).is_empty() || !self.creating {
            return Err("Исходный стиль удалён.");
        }
        let mut fields = json!({});
        for (k, v) in self.draft.as_object().ok_or("Нет стиля")? {
            if k != "Name" && self.original[k] != *v {
                fields[k] = v.clone();
            }
        }
        Ok(json!({"name":target,"base":base,"fields":fields}))
    }
    pub fn show(&mut self, ctx: &Context, doc: &Value, fonts: &[String]) -> Option<Value> {
        if !self.open || crate::eyedropper::active(ctx) {
            return None;
        }
        if self.picker.is_open() {
            if let Some(name) = self.picker.show(ctx, fonts) {
                self.draft["Fontname"] = json!(name)
            }
            return None;
        }
        let mut result = None;
        let mut close = false;
        let mut open = true;
        let height = (ctx.screen_rect().height() - 162.).clamp(210., 430.);
        Window::new("Стили проекта")
            .id(Id::new("kadr-styles"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = vec2(7., 5.);
                ui.set_min_width(680.);
                ui.visuals_mut().selection.bg_fill = Color32::from_rgb(47, 56, 81);
                ui.visuals_mut().selection.stroke = Stroke::new(1_f32, ACCENT);
                let dirty = self.creating || self.draft != self.original;
                ui.allocate_ui_with_layout(
                    vec2(680., height),
                    Layout::left_to_right(Align::Min),
                    |ui| {
                        ui.allocate_ui_with_layout(
                            vec2(177., height),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.set_width(177.);
                                heading(ui, &format!("В проекте   {}", styles(doc).len()));
                                if ui
                                    .add_enabled(
                                        !dirty,
                                        Button::new("+  Создать на основе")
                                            .min_size(vec2(177., 27.)),
                                    )
                                    .clicked()
                                {
                                    self.create(doc);
                                }
                                ui.add_enabled_ui(!dirty, |ui| {
                                    ScrollArea::vertical()
                                        .id_salt("style-list")
                                        .max_height(height - 70.)
                                        .show(ui, |ui| {
                                            for style in styles(doc) {
                                                let label = name(style);
                                                let b = Button::new(label)
                                                    .selected(label == name(&self.original))
                                                    .truncate()
                                                    .min_size(vec2(166., 25.));
                                                if ui.add(b).on_hover_text(label).clicked() {
                                                    self.select(style)
                                                }
                                            }
                                        });
                                });
                            },
                        );
                        ui.separator();
                        ui.allocate_ui_with_layout(
                            vec2(480., height),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.set_width(480.);
                                ScrollArea::vertical()
                                    .id_salt("style-fields")
                                    .max_height(height)
                                    .show(ui, |ui| {
                                        if self.creating {
                                            ui.horizontal(|ui| {
                                                ui.label("Новый стиль");
                                                ui.add(
                                                    TextEdit::singleline(&mut self.target)
                                                        .desired_width(302.),
                                                );
                                            });
                                        } else {
                                            ui.add(
                                                Label::new(
                                                    RichText::new(&self.target).strong().size(17.),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(&self.target);
                                        }
                                        edit_fields(ui, &mut self.draft, &mut self.picker, fonts)
                                    });
                            },
                        );
                    },
                );
                ui.separator();
                let request = self.request(doc);
                let changed = self.creating || self.original != self.draft;
                ui.horizontal(|ui| {
                    let hint = if let Err(err) = &request {
                        *err
                    } else if self.creating {
                        "Название должно быть уникальным."
                    } else if changed {
                        "Изменятся все реплики с этим стилем."
                    } else {
                        "Выберите стиль или создайте копию."
                    };
                    ui.label(RichText::new(hint).size(12.).color(if request.is_err() {
                        Color32::LIGHT_RED
                    } else {
                        MUTED
                    }));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let title = if self.creating {
                            "Создать"
                        } else {
                            "Применить"
                        };
                        let b = Button::new(RichText::new(title).color(DEEP).strong())
                            .fill(ACCENT)
                            .min_size(vec2(110., 29.));
                        let apply = ui.add_enabled(changed && request.is_ok(), b);
                        #[cfg(feature = "smoke")]
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(
                                Id::new("style-apply"),
                                (apply.rect.center(), apply.enabled()),
                            )
                        });
                        if apply.clicked() {
                            result = request.ok();
                            close = true;
                        }
                        if ui.button("Отмена").clicked() {
                            close = true;
                        }
                        if ui.add_enabled(changed, Button::new("Сбросить")).clicked() {
                            self.open(doc, &name(&self.original).to_owned());
                        }
                    });
                });
            });
        if !ctx.wants_keyboard_input()
            && !ctx.memory(|m| m.any_popup_open())
            && ctx.input(|i| i.key_pressed(Key::Escape))
        {
            close = true;
        }
        self.open = open && !close;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sampled_outline_retains_alpha() {
        let mut editor = StyleEditor::default();
        editor.draft = json!({"OutlineColour":"&H57123456","PrimaryColour":"&HFF112233"});
        editor.sample_colour("OutlineColour", [0x88, 0x77, 0x66]);
        assert_eq!(editor.draft["OutlineColour"], "&H57667788");
        assert_eq!(editor.draft["PrimaryColour"], "&HFF112233");
    }
    #[test]
    fn rgb_inverts_ass_opacity() {
        assert_eq!(rgba("&H80123456"), [0x56, 0x34, 0x12, 127]);
        assert_eq!(ass([1, 2, 3, 255]), "&H00030201");
        assert_eq!(ass(rgba("&HFF001122&")), "&HFF001122");
    }
    #[test]
    fn create_and_update_keep_unedited_fields() {
        let mut editor = StyleEditor::default();
        let mut sign = fallback();
        sign["Name"] = json!("Стиль 1");
        let doc = json!({"styles":[fallback(),sign]});
        editor.open(&doc, "Стиль 1");
        assert!(editor.is_open());
        editor.draft["Fontsize"] = json!(48.);
        editor.draft["Bold"] = json!(-1);
        assert_eq!(
            editor.request(&doc).unwrap(),
            json!({"name":"Стиль 1","base":"Стиль 1","fields":{"Fontsize":48.,"Bold":-1}})
        );
        editor.open(&doc, "Default");
        editor.create(&doc);
        assert_eq!(
            editor.request(&doc).unwrap(),
            json!({"name":"Стиль 2","base":"Default","fields":{}})
        );
        for n in ["Default", " ", "ab,cd", "Стиль 1"] {
            editor.target = n.into();
            assert!(editor.request(&doc).is_err());
        }
        editor.target = "Вывеска".into();
        editor.draft["Fontname"] = json!("A,B");
        assert!(editor.request(&doc).is_err());
    }
    #[test]
    fn stale_style_and_empty_project() {
        let mut editor = StyleEditor::default();
        editor.open(&json!({}), "");
        assert_eq!(editor.request(&json!({})).unwrap()["name"], "Default");
        let mut doc = json!({"styles":[fallback()]});
        editor.open(&doc, "Default");
        doc["styles"][0]["ScaleX"] = json!("110");
        assert!(editor.request(&doc).is_err());
    }
}
