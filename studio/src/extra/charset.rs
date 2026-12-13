use super::*;
use std::io::Read;

// Names accepted by iconv in Aegisub and corresponding Windows code pages.
const ENCODINGS: &[(&str, u32, &str)] = &[
    ("UTF-8", 65001, "Юникод"),
    ("WINDOWS-1251", 1251, "Кириллица"),
    ("KOI8-R", 20866, "Русский"),
    ("KOI8-U", 21866, "Украинский"),
    ("CP866", 866, "Кириллица DOS"),
    ("ISO-8859-5", 28595, "Кириллица ISO"),
    ("UTF-16LE", 1200, "Юникод LE"),
    ("UTF-16BE", 1201, "Юникод BE"),
    ("WINDOWS-1252", 1252, "Западная Европа"),
    ("WINDOWS-1250", 1250, "Центральная Европа"),
    ("ISO-8859-1", 28591, "Латиница"),
    ("SHIFT_JIS", 932, "Японский"),
    ("EUC-JP", 51932, "Японский"),
    ("GB18030", 54936, "Китайский"),
    ("BIG5", 950, "Традиционный китайский"),
    ("EUC-KR", 51949, "Корейский"),
    ("WINDOWS-1253", 1253, "Греческий"),
    ("WINDOWS-1254", 1254, "Турецкий"),
    ("WINDOWS-1255", 1255, "Иврит"),
    ("WINDOWS-1256", 1256, "Арабский"),
    ("WINDOWS-1257", 1257, "Балтийские языки"),
    ("WINDOWS-1258", 1258, "Вьетнамский"),
];
pub(super) struct Charset {
    path: String,
    sample: Vec<u8>,
    index: usize,
    preview: String,
}
impl Charset {
    pub fn new(path: String) -> Result<Self, String> {
        let mut sample = Vec::new();
        fs::File::open(&path)
            .and_then(|f| f.take(16384).read_to_end(&mut sample))
            .map_err(|e| format!("Ошибка чтения файла: {e}"))?;
        let cp = if sample.starts_with(&[255, 254]) {
            1200
        } else if sample.starts_with(&[254, 255]) {
            1201
        } else if std::str::from_utf8(&sample).is_err_and(|e| e.error_len().is_some()) {
            1251
        } else {
            65001
        };
        let index = ENCODINGS.iter().position(|v| v.1 == cp).unwrap_or_default();
        let preview = decode(&sample, cp);
        Ok(Self {
            path,
            sample,
            index,
            preview,
        })
    }
    pub fn draw(&mut self, ui: &mut Ui) -> Option<Value> {
        ui.label(short(leaf(&self.path), 55))
            .on_hover_text(&self.path);
        let before = self.index;
        ui.horizontal(|ui| {
            ui.label(label("Кодировка"));
            ComboBox::from_id_salt("input-charset")
                .width(300.)
                .selected_text(ENCODINGS[self.index].0)
                .show_ui(ui, |ui| {
                    for (i, (name, _, desc)) in ENCODINGS.iter().enumerate() {
                        ui.selectable_value(&mut self.index, i, format!("{name}    ·    {desc}"));
                    }
                });
        });
        if self.index != before {
            self.preview = decode(&self.sample, ENCODINGS[self.index].1);
        }
        ui.label(label("Проверьте текст перед открытием"));
        Frame::new()
            .fill(BG)
            .corner_radius(6)
            .inner_margin(9)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ScrollArea::both()
                    .id_salt("encoding-example")
                    .max_height(172.)
                    .show(ui, |ui| {
                        ui.add(
                            Label::new(RichText::new(&self.preview).monospace().size(13.)).extend(),
                        );
                    });
            });
        if primary(ui, "Открыть субтитры") {
            Some(json!({"path":self.path,"charset":ENCODINGS[self.index].0}))
        } else {
            None
        }
    }
}
fn decode(sample: &[u8], cp: u32) -> String {
    let text = match cp {
        65001 => String::from_utf8_lossy(sample).into_owned(),
        1200 | 1201 => String::from_utf16_lossy(
            &sample
                .chunks_exact(2)
                .map(|p| {
                    if cp == 1200 {
                        u16::from_le_bytes([p[0], p[1]])
                    } else {
                        u16::from_be_bytes([p[0], p[1]])
                    }
                })
                .collect::<Vec<_>>(),
        ),
        _ => legacy(sample, cp),
    };
    text.trim_start_matches('\u{feff}').to_owned()
}

#[cfg(windows)]
fn legacy(bytes: &[u8], cp: u32) -> String {
    use windows::Win32::Globalization::{MultiByteToWideChar, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
    let mut out = vec![0u16; bytes.len() * 2];
    let len =
        unsafe { MultiByteToWideChar(cp, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, Some(&mut out)) };
    if len == 0 {
        return "Предпросмотр недоступен для этой кодировки".to_string();
    }
    String::from_utf16_lossy(&out[..len as usize])
}
#[cfg(not(windows))]
fn legacy(_: &[u8], _: u32) -> String {
    "Предпросмотр этой кодировки доступен в Windows".into()
}

#[cfg(test)]
mod tests {
    #[test]
    fn unicode_preview() {
        assert_eq!(super::decode(&[255, 254, 0x10, 4, 0x11, 4], 1200), "АБ");
        assert_eq!(super::decode(&[254, 255, 4, 0x10, 4, 0x11], 1201), "АБ");
        assert_eq!(super::decode("Привет".as_bytes(), 65001), "Привет");
    }
}
