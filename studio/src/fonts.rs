//! Font selection without loading system typefaces into egui's shared atlas.
use eframe::egui::*;
use serde_json::Value;
use std::collections::VecDeque;

const SAMPLE: &str = "Аа Бб Вв    Aa Bb Cc    0123456789";
const ROW: f32 = 32.;
const LIMIT: usize = 40;

#[derive(Default)]
pub(crate) struct FontPicker {
    open: bool,
    focus: bool,
    query: String,
    sample: String,
    selected: usize,
    filtered: Vec<usize>,
    count: usize,
    center: bool,
    cache: VecDeque<Preview>,
}

struct Preview {
    name: String,
    large: bool,
    bitmap: Option<(TextureHandle, String)>,
}

fn line_sample(text: &str) -> String {
    let mut tag = false;
    let visible: String = text
        .chars()
        .filter(|c| match c {
            '{' => {
                tag = true;
                false
            }
            '}' => {
                tag = false;
                false
            }
            _ => !tag,
        })
        .take(160)
        .collect();
    let flat = visible
        .replace(r"\N", " ")
        .replace(r"\n", " ")
        .replace(r"\h", " ");
    let result = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    if result.is_empty() {
        SAMPLE.into()
    } else {
        result
    }
}

impl FontPicker {
    pub(crate) fn is_open(&self) -> bool {
        self.open
    }
    pub(crate) fn open(&mut self, text: &str, fonts: &[String], style: &str, doc: &Value) {
        let base = doc["styles"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|s| s["Name"] == style)
            .and_then(|s| s["Fontname"].as_str())
            .unwrap_or_default();
        let face = text
            .strip_prefix('{')
            .and_then(|s| s.split_once('}'))
            .and_then(|(tags, _)| {
                tags.split('\\')
                    .filter_map(|s| s.strip_prefix("fn"))
                    .next_back()
            })
            .filter(|s| !s.is_empty())
            .unwrap_or(base);
        self.start(text, fonts, face);
    }
    pub(crate) fn start(&mut self, text: &str, fonts: &[String], face: &str) {
        *self = Self {
            open: true,
            focus: true,
            sample: line_sample(text),
            ..Self::default()
        };
        self.filter(fonts);
        let current = face.to_lowercase();
        self.selected = self
            .filtered
            .iter()
            .position(|&i| fonts[i].to_lowercase() == current)
            .unwrap_or(0);
    }
    fn filter(&mut self, fonts: &[String]) {
        let search = self.query.trim().to_lowercase();
        self.filtered = fonts
            .iter()
            .enumerate()
            .filter(|(_, name)| {
                !name.trim().is_empty()
                    && !name.contains(['{', '}', '\\', '\0', '\r', '\n', ','])
                    && (search.is_empty() || name.to_lowercase().contains(&search))
            })
            .map(|(i, _)| i)
            .collect();
        self.count = fonts.len();
        self.selected = 0;
        self.center = true;
    }
    fn preview(&mut self, ui: &Ui, rect: Rect, name: &str, large: bool) -> Option<String> {
        let hit = self
            .cache
            .iter()
            .position(|p| p.large == large && p.name == name);
        let item = if let Some(i) = hit {
            self.cache.remove(i).unwrap()
        } else {
            let text = if self.sample.trim().is_empty() {
                SAMPLE
            } else {
                &self.sample
            };
            let bitmap = raster(name, text, large).map(|(img, actual)| {
                (
                    ui.ctx()
                        .load_texture("font-preview", img, TextureOptions::LINEAR),
                    actual,
                )
            });
            Preview {
                name: name.into(),
                large,
                bitmap,
            }
        };
        let mut fallback = None;
        let p = ui.painter_at(rect);
        if let Some((texture, actual)) = &item.bitmap {
            let size = texture.size_vec2() * (rect.height() / texture.size_vec2().y);
            p.image(
                texture.id(),
                Rect::from_min_size(rect.min, size),
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::from_rgb(229, 234, 244),
            );
            if !actual.is_empty() && !actual.eq_ignore_ascii_case(name) {
                fallback = Some(actual.clone())
            }
        } else {
            p.text(
                rect.left_center(),
                Align2::LEFT_CENTER,
                "Нет предпросмотра",
                FontId::proportional(12.),
                Color32::GRAY,
            );
        }
        self.cache.push_front(item);
        self.cache.truncate(LIMIT);
        fallback
    }
    pub(crate) fn show(&mut self, ctx: &Context, fonts: &[String]) -> Option<String> {
        if !self.open {
            return None;
        }
        if self.count != fonts.len() {
            self.filter(fonts)
        }
        let mut open = true;
        let mut cancel = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let mut submit = false;
        let height = (ctx.screen_rect().height() - 314.).clamp(96., 365.);
        Window::new("Выбор шрифта")
            .id(Id::new("studio-font-picker"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_width(550.);
                ui.spacing_mut().item_spacing = vec2(8., 7.);
                ui.horizontal(|ui| {
                    let query = ui.add(
                        TextEdit::singleline(&mut self.query)
                            .hint_text("Найти шрифт")
                            .desired_width(410.),
                    );
                    if self.focus {
                        query.request_focus();
                        self.focus = false
                    }
                    if query.changed() {
                        self.filter(fonts)
                    }
                    ui.weak(format!("{} из {}", self.filtered.len(), fonts.len()));
                });
                let delta = ctx.input_mut(|i| {
                    i.count_and_consume_key(Modifiers::NONE, Key::ArrowDown) as isize
                        - i.count_and_consume_key(Modifiers::NONE, Key::ArrowUp) as isize
                });
                if delta != 0 {
                    self.selected = self
                        .selected
                        .saturating_add_signed(delta)
                        .min(self.filtered.len().saturating_sub(1));
                    self.center = true;
                }
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.;
                    let mut scroll = ScrollArea::vertical()
                        .id_salt("font-options")
                        .max_height(height)
                        .auto_shrink([false, false]);
                    if self.center {
                        self.center = false;
                        scroll = scroll.vertical_scroll_offset(
                            ((self.selected as f32 + 0.5) * (ROW + 1.) - height / 2.).max(0.),
                        );
                    }
                    if self.filtered.is_empty() {
                        let (r, _) = ui.allocate_exact_size(
                            vec2(ui.available_width(), height),
                            Sense::hover(),
                        );
                        ui.painter().text(
                            r.center(),
                            Align2::CENTER_CENTER,
                            if fonts.is_empty() {
                                "Нет установленных шрифтов в списке"
                            } else {
                                "Совпадений нет"
                            },
                            FontId::proportional(14.),
                            Color32::GRAY,
                        );
                    } else {
                        scroll.show_rows(ui, ROW, self.filtered.len(), |ui, range| {
                            for n in range {
                                let name = &fonts[self.filtered[n]];
                                let (r, row) = ui.allocate_exact_size(
                                    vec2(ui.available_width(), ROW),
                                    Sense::click(),
                                );
                                if row.clicked() {
                                    self.selected = n
                                }
                                if row.double_clicked() {
                                    self.selected = n;
                                    submit = true
                                }
                                if n == self.selected || row.hovered() {
                                    ui.painter().rect_filled(
                                        r,
                                        4,
                                        if n == self.selected {
                                            ui.visuals().selection.bg_fill
                                        } else {
                                            ui.visuals().widgets.hovered.weak_bg_fill
                                        },
                                    );
                                }
                                let label =
                                    Rect::from_min_size(r.min + vec2(8., 0.), vec2(241., ROW));
                                ui.painter_at(label).text(
                                    label.left_center(),
                                    Align2::LEFT_CENTER,
                                    name,
                                    FontId::proportional(14.),
                                    Color32::from_gray(230),
                                );
                                let area = Rect::from_min_max(
                                    r.min + vec2(258., 2.),
                                    r.max - vec2(7., 2.),
                                );
                                self.preview(ui, area, name, false);
                                row.on_hover_text(name);
                            }
                        });
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Образец");
                    if ui
                        .add(
                            TextEdit::singleline(&mut self.sample)
                                .char_limit(160)
                                .hint_text(SAMPLE)
                                .desired_width(451.),
                        )
                        .changed()
                    {
                        self.cache.clear();
                    }
                });
                let face = self.filtered.get(self.selected).map(|&i| fonts[i].as_str());
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 74.), Sense::hover());
                ui.painter()
                    .rect_filled(r, 5, Color32::from_rgb(17, 18, 21));
                if let Some(name) = face {
                    if let Some(actual) = self.preview(ui, r.shrink(8.), name, true) {
                        ui.weak(format!("Windows подставила шрифт {actual}"));
                    }
                }
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [305., 25.],
                        Label::new(RichText::new(face.unwrap_or("")).strong())
                            .truncate()
                            .halign(Align::Min),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let accept = Button::new(
                            RichText::new("Выбрать")
                                .strong()
                                .color(Color32::from_gray(18)),
                        )
                        .fill(Color32::from_rgb(158, 180, 255))
                        .min_size(vec2(105., 28.));
                        submit |= ui.add_enabled(face.is_some(), accept).clicked()
                            || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
                        cancel |= ui.button("Отмена").clicked();
                    });
                });
            });
        let result = if submit && !cancel && open {
            self.filtered.get(self.selected).map(|&i| fonts[i].clone())
        } else {
            None
        };
        if result.is_some() || cancel || !open {
            *self = Self::default();
            ctx.request_repaint();
        }
        result
    }
}

#[cfg(not(windows))]
fn raster(_: &str, _: &str, _: bool) -> Option<(ColorImage, String)> {
    None
}

#[cfg(windows)]
fn raster(name: &str, text: &str, large: bool) -> Option<(ColorImage, String)> {
    use std::ptr::null_mut;
    use windows_sys::Win32::{Foundation::SIZE, Graphics::Gdi::*};
    let (w, h, em) = if large {
        (1080, 116, 76)
    } else {
        (540, 56, 35)
    };
    let face: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let chars: Vec<u16> = text.encode_utf16().collect();
    if chars.is_empty() || chars.len() > 512 {
        return None;
    }
    struct Surface {
        dc: HDC,
        font: HFONT,
        bmp: HBITMAP,
    }
    impl Drop for Surface {
        fn drop(&mut self) {
            unsafe {
                // Destroy the private DC first to deselect both owned objects.
                DeleteDC(self.dc);
                if !self.font.is_null() {
                    DeleteObject(self.font);
                }
                if !self.bmp.is_null() {
                    DeleteObject(self.bmp);
                }
            }
        }
    }
    // A top-down 32-bit DIB has exactly w * h pixels. GDI draws white
    // antialiased glyphs on black; the intensity becomes an alpha mask.
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return None;
        }
        let mut surface = Surface {
            dc,
            font: null_mut(),
            bmp: null_mut(),
        };
        let mut info = BITMAPINFO::default();
        info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = w;
        info.bmiHeader.biHeight = -h;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let mut bits = null_mut();
        surface.bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if surface.bmp.is_null() || bits.is_null() || SelectObject(dc, surface.bmp).is_null() {
            return None;
        }
        surface.font = CreateFontW(
            -em,
            0,
            0,
            0,
            FW_NORMAL as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            0,
            0,
            ANTIALIASED_QUALITY as u32,
            0,
            face.as_ptr(),
        );
        if surface.font.is_null() || SelectObject(dc, surface.font).is_null() {
            return None;
        }
        let mut actual = [0u16; 64];
        let n = GetTextFaceW(dc, actual.len() as i32, actual.as_mut_ptr());
        let actual = String::from_utf16_lossy(&actual[..n.clamp(0, 64) as usize])
            .trim_end_matches('\0')
            .to_owned();
        let mut size = SIZE::default();
        let count = chars.len() as i32;
        if GetTextExtentPoint32W(dc, chars.as_ptr(), count, &mut size) == 0 {
            return None;
        }
        let len = (w * h) as usize;
        bits.cast::<u32>().write_bytes(0, len);
        SetBkColor(dc, 0);
        SetTextColor(dc, 0x00ffffff);
        if TextOutW(dc, 2, (h - size.cy) / 2, chars.as_ptr(), count) == 0 || GdiFlush() == 0 {
            return None;
        }
        let pixels = std::slice::from_raw_parts(bits.cast::<u32>(), len)
            .iter()
            .map(|px| Color32::from_white_alpha(*px as u8))
            .collect();
        Some((
            ColorImage {
                size: [w as usize, h as usize],
                pixels,
            },
            actual,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overrides_and_filtering() {
        let mut picker = FontPicker::default();
        let fonts = ["Arial", "Tahoma", "Шрифт 1", "Bad\\name"].map(String::from);
        let doc = serde_json::json!({"styles":[{"Name":"Default","Fontname":"Tahoma"}]});
        picker.open("слово", &fonts, "Default", &doc);
        assert_eq!(picker.selected, 1);
        picker.open(r"{\b1\fnArial}тест\N{\i1}пример", &fonts, "Default", &doc);
        assert_eq!(picker.sample, "тест пример");
        assert_eq!(picker.selected, 0);
        assert_eq!(picker.filtered, [0, 1, 2]);
        picker.query = "шрИФТ".into();
        picker.filter(&fonts);
        assert_eq!(picker.filtered, [2]);
        picker.query = "no match".into();
        picker.filter(&fonts);
        assert!(picker.filtered.is_empty());
    }
    #[test]
    fn list_is_virtual_and_textures_bounded() {
        let mut picker = FontPicker::default();
        let fonts: Vec<_> = (0..2000).map(|i| format!("Sample {i}")).collect();
        picker.start("Aa", &fonts, "Sample 1500");
        let ctx = Context::default();
        for n in 0..5 {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(920., 690.))),
                    ..Default::default()
                },
                |ctx| {
                    picker.show(ctx, &fonts);
                },
            );
            assert!(!picker.cache.is_empty());
            if n == 0 {
                assert!(picker.cache.len() < 30);
            }
            assert!(picker.cache.len() <= LIMIT);
            picker.selected += 50;
            picker.center = true;
        }
    }

    #[cfg(windows)]
    #[test]
    fn gdi_preview() {
        let (bitmap, _) = raster("Arial", "Hello", true).unwrap();
        assert!(bitmap.pixels.iter().any(|c| c.a() > 0));
        assert!(bitmap.pixels.iter().any(|c| c.a() == 0));
    }
}
