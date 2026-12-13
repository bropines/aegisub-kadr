//! Virtualized subtitle sheet. Filter indices always refer to original document rows.
use eframe::egui::{self, *};
use serde_json::Value;
use std::collections::BTreeSet;

const BASE: Color32 = Color32::from_rgb(25, 26, 30);
const ODD: Color32 = Color32::from_rgb(28, 29, 34);
const HEADER: Color32 = Color32::from_rgb(34, 35, 41);
const HOVER: Color32 = Color32::from_rgb(42, 44, 52);
const DIVIDER: Color32 = Color32::from_rgb(51, 53, 61);
const TEXT: Color32 = Color32::from_rgb(231, 233, 241);
const SUB: Color32 = Color32::from_rgb(162, 165, 181);
const ACCENT: Color32 = Color32::from_rgb(158, 180, 255);
const SELECTED: Color32 = Color32::from_rgb(47, 56, 81);
const PLAYING: Color32 = Color32::from_rgb(35, 42, 58);
const WARN: Color32 = Color32::from_rgb(246, 190, 126);
const HIGH: Color32 = Color32::from_rgb(255, 144, 146);
const ROW: f32 = 26.;
const BAR: f32 = 38.;
const HEAD: f32 = 27.;
const SEARCH: f32 = 34.;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Action {
    Select(usize),
    Menu(usize, &'static str),
    Add,
    Delete,
}

#[derive(Default)]
pub struct GridState {
    pub marked: BTreeSet<usize>,
    visible: Vec<usize>,
    styles: Vec<String>,
    style: Option<String>,
    query: String,
    searching: bool,
    keyboard: bool,
    row_count: usize,
    // Pending index in the filtered list. Never seeks or edits the document.
    center: Option<usize>,
}

fn field<'a>(row: &'a Value, k: &str) -> &'a str {
    row[k].as_str().unwrap_or("")
}
fn time_of(row: &Value, k: &str) -> i64 {
    row[k].as_i64().unwrap_or(0)
}
fn playing(row: &Value, time: i64) -> bool {
    row["comment"] != true && time_of(row, "start_ms") <= time && time < time_of(row, "end_ms")
}
impl GridState {
    pub fn range(&self, a: usize, b: usize) -> BTreeSet<usize> {
        self.visible
            .iter()
            .copied()
            .filter(|i| (a.min(b)..=a.max(b)).contains(i))
            .collect()
    }
    /// Call on document replacement or edits. Focus from the timeline takes
    /// precedence over a stale filter which would hide the requested row.
    pub fn refresh(&mut self, rows: &[Value], focus: Option<usize>) {
        self.row_count = rows.len();
        self.styles = rows
            .iter()
            .map(|r| field(r, "style"))
            .filter(|s| !s.is_empty())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(str::to_owned)
            .collect();
        if self
            .style
            .as_ref()
            .is_some_and(|s| self.styles.binary_search(s).is_err())
        {
            self.style = None;
        }
        self.filter(rows);
        if let Some(i) = focus.filter(|&i| i < rows.len()) {
            self.reveal(rows, i);
        } else {
            self.center = None;
        }
    }
    fn filter(&mut self, rows: &[Value]) {
        let q = self.query.trim().to_lowercase();
        self.visible.clear();
        self.visible.extend(
            rows.iter()
                .enumerate()
                .filter(|(_, r)| {
                    self.style.as_deref().is_none_or(|s| s == field(r, "style"))
                        && (q.is_empty()
                            || ["text", "actor", "style"]
                                .iter()
                                .any(|k| field(r, k).to_lowercase().contains(&q)))
                })
                .map(|(i, _)| i),
        );
        self.center = Some(0);
    }
    fn reveal(&mut self, rows: &[Value], index: usize) {
        if let Ok(pos) = self.visible.binary_search(&index) {
            self.center = Some(pos)
        } else if index < rows.len() {
            self.style = None;
            self.query.clear();
            self.filter(rows);
            self.center = Some(index);
        }
    }
    fn move_to(&mut self, key: Key, selected: usize, page: usize) -> Option<Action> {
        let last = self.visible.len().checked_sub(1)?;
        let current = self.visible.binary_search(&selected);
        let target = match key {
            Key::Home => 0,
            Key::End => last,
            Key::ArrowUp | Key::PageUp => current
                .unwrap_or_else(|i| i)
                .saturating_sub(if key == Key::PageUp { page } else { 1 }),
            Key::ArrowDown | Key::PageDown => current
                .map(|i| i + if key == Key::PageDown { page } else { 1 })
                .unwrap_or_else(|i| i)
                .min(last),
            _ => return None,
        };
        self.center = Some(target);
        Some(Action::Select(self.visible[target]))
    }
}

fn clock(ms: i64) -> String {
    let t = ms.max(0);
    if t < 3600000 {
        format!("{:02}:{:02}.{:02}", t / 60000, t / 1000 % 60, t / 10 % 100)
    } else {
        format!(
            "{}:{:02}:{:02}.{:02}",
            t / 3600000,
            t / 60000 % 60,
            t / 1000 % 60,
            t / 10 % 100
        )
    }
}

// Keep tag syntax in the full tooltip. Do not count vector paths or spaces
// towards reading speed. Cap the displayed string even for complex artwork.
fn preview(text: &str) -> (String, usize) {
    let mut result = String::with_capacity(text.len().min(160));
    let mut chars = text.chars().peekable();
    let mut drawing = false;
    let mut visible = 0;
    let mut tag = String::new();
    let mut vector = false;
    while let Some(c) = chars.next() {
        if c == '{' {
            tag.clear();
            for t in chars.by_ref() {
                if t == '}' {
                    break;
                }
                tag.push(t)
            }
            for code in tag.split('\\').skip(1) {
                if code.starts_with('r') {
                    drawing = false
                }
                if let Some(value) = code
                    .strip_prefix('p')
                    .and_then(|v| v.trim().parse::<i32>().ok())
                {
                    drawing = value > 0;
                }
            }
        } else if drawing {
            vector = true
        } else if c == '\\' && matches!(chars.peek(), Some('N' | 'n' | 'h')) {
            let esc = chars.next();
            if result.len() < 320 {
                result.push_str(if esc == Some('h') { " " } else { "  /  " })
            }
        } else {
            if !c.is_whitespace() {
                visible += 1;
            }
            if result.len() < 320 {
                result.push(if c.is_control() { ' ' } else { c });
            }
        }
    }
    if visible == 0 && vector {
        result = "Векторный рисунок".into()
    }
    (result, visible)
}

fn cell(ui: &Ui, rect: Rect, s: impl Into<String>, font: FontId, color: Color32, right: bool) {
    if rect.width() < 2. {
        return;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(s.into(), font, color);
    job.wrap.max_width = rect.width();
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let g = ui.painter().layout_job(job);
    let x = if right {
        rect.right() - g.size().x
    } else {
        rect.left()
    };
    ui.painter()
        .with_clip_rect(rect)
        .galley(pos2(x, rect.center().y - g.size().y * 0.5), g, color);
}

fn columns(width: f32, total: usize) -> [f32; 7] {
    let id = if total >= 10000 {
        54.
    } else if total >= 1000 {
        46.
    } else {
        39.
    };
    let clock = (width * 0.151).clamp(67., 83.);
    let style = (width * 0.167).clamp(72., 103.);
    let cps = if width >= 550. { 43. } else { 37. };
    let split = id + clock * 2.;
    [
        0.,
        id,
        id + clock,
        split,
        split + style,
        split + style + cps,
        width - 9.,
    ]
}
fn area(r: Rect, cols: &[f32; 7], i: usize) -> Rect {
    Rect::from_x_y_ranges(
        (r.left() + cols[i] + if i == 5 { 8. } else { 4. })..=(r.left() + cols[i + 1] - 4.),
        r.y_range(),
    )
}

#[derive(Clone, Copy)]
enum Icon {
    Add,
    Remove,
    Search,
    Jump,
    Close,
}
fn control(
    ui: &Ui,
    r: Rect,
    kind: Icon,
    label: &str,
    tip: &str,
    enabled: bool,
    active: bool,
) -> bool {
    let id = ui.make_persistent_id(("grid-toolbar", label));
    let enabled = enabled && ui.is_enabled();
    let response = ui.interact(
        r,
        id,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let hot = enabled && response.hovered();
    let color = if !enabled {
        Color32::from_gray(103)
    } else if hot && matches!(kind, Icon::Remove) {
        HIGH
    } else if active || matches!(kind, Icon::Add) {
        ACCENT
    } else if hot {
        TEXT
    } else {
        SUB
    };
    let p = ui.painter();
    p.rect_filled(
        r,
        5,
        if response.is_pointer_button_down_on() {
            SELECTED
        } else if hot {
            HOVER
        } else if active {
            SELECTED
        } else if matches!(kind, Icon::Add) {
            PLAYING
        } else {
            Color32::TRANSPARENT
        },
    );
    let center = if label.is_empty() {
        r.center()
    } else {
        pos2(r.left() + 13., r.center().y)
    };
    let line = |x1, y1, x2, y2| {
        p.line_segment(
            [center + vec2(x1, y1), center + vec2(x2, y2)],
            Stroke::new(1.45_f32, color),
        );
    };
    match kind {
        Icon::Add => {
            line(-5., 0., 5., 0.);
            line(0., -5., 0., 5.);
        }
        Icon::Remove => {
            line(-5., -4., 5., -4.);
            line(-1.5, -6., 1.5, -6.);
            line(-4., -2., -3., 5.);
            line(4., -2., 3., 5.);
            line(-3., 5., 3., 5.);
            line(-1., -1., -1., 2.);
            line(1., -1., 1., 2.);
        }
        Icon::Search => {
            p.circle_stroke(center - vec2(1., 1.), 4., Stroke::new(1.45_f32, color));
            line(2., 2., 5.5, 5.5);
        }
        Icon::Jump => {
            p.circle_stroke(center, 4.6, Stroke::new(1.3_f32, color));
            line(-7., 0., -3., 0.);
            line(3., 0., 7., 0.);
            line(0., -7., 0., -3.);
            line(0., 3., 0., 7.);
        }
        Icon::Close => {
            line(-4., -4., 4., 4.);
            line(-4., 4., 4., -4.);
        }
    }
    if !label.is_empty() {
        p.text(
            center + vec2(11., 0.),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(12.5),
            color,
        );
    }
    let clicked = enabled && response.clicked();
    response.on_hover_text(tip);
    clicked
}

fn toolbar(
    ui: &mut Ui,
    r: Rect,
    rows: &[Value],
    selected: usize,
    time: i64,
    state: &mut GridState,
) -> (Option<Action>, bool) {
    let mut action = None;
    let mut x = r.right() - 4.;
    let mut next = |w: f32| {
        x -= w + 2.;
        Rect::from_min_size(pos2(x, r.top() + 5.), vec2(w, BAR - 10.))
    };
    let playing_row = || {
        rows.iter()
            .enumerate()
            .filter(|(_, r)| playing(r, time))
            .max_by_key(|(_, r)| time_of(r, "start_ms"))
            .map(|(i, _)| i)
    };
    if control(
        ui,
        next(77.),
        Icon::Jump,
        "К кадру",
        "Прокрутить таблицу к видимой или ближайшей реплике. Видео останется на месте.   Ctrl+J",
        !rows.is_empty(),
        false,
    ) || ui.is_enabled() && ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::J))
    {
        let nearest = playing_row().or_else(|| {
            rows.iter()
                .enumerate()
                .filter(|(_, r)| r["comment"] != true)
                .min_by_key(|(_, r)| time_of(r, "start_ms").abs_diff(time))
                .map(|(i, _)| i)
        });
        if let Some(index) = nearest {
            state.reveal(rows, index);
        }
    }
    let search = control(
        ui,
        next(69.),
        Icon::Search,
        "Поиск",
        "Введите текст, стиль или актёра для отбора строк. Повторный щелчок закрывает поиск.   Ctrl+Shift+F",
        true,
        state.searching,
    );
    let can_remove = rows.len() > 1 && state.visible.binary_search(&selected).is_ok();
    if control(
        ui,
        next(80.),
        Icon::Remove,
        "Удалить",
        "Удалить выбранные строки после подтверждения. Для диапазона удерживайте Shift.   Delete",
        can_remove,
        false,
    ) {
        action = Some(Action::Delete)
    }
    if control(
        ui,
        next(71.),
        Icon::Add,
        "Новая",
        "Добавить реплику на 2 секунды от текущего кадра. Затем введите текст внизу.   Insert",
        true,
        false,
    ) {
        action = Some(Action::Add)
    }
    let p = ui.painter();
    let title = p.text(
        pos2(r.left() + 7., r.center().y),
        Align2::LEFT_CENTER,
        "Реплики",
        FontId::proportional(15.),
        TEXT,
    );
    let count = if state.visible.len() == rows.len() {
        format!("{}", rows.len())
    } else {
        format!("{}/{}", state.visible.len(), rows.len())
    };
    cell(
        ui,
        Rect::from_x_y_ranges(title.right() + 7. ..=x - 2., r.y_range()),
        count,
        FontId::proportional(12.),
        if state.visible.len() == rows.len() {
            SUB
        } else {
            ACCENT
        },
        false,
    );
    let shortcut = ui.is_enabled()
        && ui.input_mut(|i| i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::F));
    if shortcut || search {
        state.searching = shortcut || !state.searching;
        if !state.searching {
            state.query.clear();
            state.filter(rows);
        }
    }
    (action, shortcut || search)
}
fn header(ui: &mut Ui, r: Rect, cols: &[f32; 7], rows: &[Value], state: &mut GridState) {
    ui.painter().rect_filled(r, 0, HEADER);
    for (i, s) in ["№", "Начало", "Конец", "", "CPS", "Текст"]
        .iter()
        .enumerate()
    {
        if i != 3 {
            cell(
                ui,
                area(r, cols, i),
                *s,
                FontId::proportional(11.5),
                SUB,
                i == 0 || i == 4,
            );
        }
        if i > 0 {
            let x = r.left() + cols[i];
            ui.painter().vline(
                x,
                r.top() + 6. ..=r.bottom() - 6.,
                Stroke::new(1_f32, DIVIDER),
            );
        }
    }
    ui.interact(area(r, cols, 4), ui.id().with("cps-label"), Sense::hover())
        .on_hover_text(
            "Знаков в секунду без пробелов и тегов. Оранжевый — свыше 17, красный — свыше 22.",
        );
    let rr = area(r, cols, 3).shrink2(vec2(0., 2.));
    let mut chooser = ui.new_child(
        UiBuilder::new()
            .id_salt("style-filter")
            .max_rect(rr)
            .layout(Layout::left_to_right(Align::Center)),
    );
    chooser.spacing_mut().button_padding = vec2(2., 2.);
    chooser.spacing_mut().icon_width = 12.;
    chooser.spacing_mut().icon_spacing = 2.;
    chooser.spacing_mut().item_spacing = vec2(4., 3.);
    chooser.visuals_mut().selection.bg_fill = SELECTED;
    chooser.visuals_mut().selection.stroke = Stroke::new(1_f32, ACCENT);
    chooser.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    let label = state.style.as_deref().unwrap_or("Стиль");
    let mut changed = false;
    ComboBox::from_id_salt("style")
        .width(rr.width())
        .height(230.)
        .truncate()
        .selected_text(
            RichText::new(label)
                .size(11.5)
                .color(if state.style.is_some() { ACCENT } else { SUB }),
        )
        .show_ui(&mut chooser, |ui| {
            ui.set_min_width(148.);
            ui.set_max_width(240.);
            if ui
                .selectable_label(state.style.is_none(), "Все стили")
                .clicked()
            {
                state.style = None;
                changed = true;
            }
            ui.separator();
            for s in &state.styles {
                if ui
                    .selectable_label(state.style.as_ref() == Some(s), s)
                    .clicked()
                {
                    state.style = Some(s.clone());
                    changed = true;
                }
            }
        })
        .response
        .on_hover_text("Отбор по стилю");
    if changed {
        state.filter(rows);
    }
}

fn draw_row(
    ui: &mut Ui,
    r: Rect,
    cols: &[f32; 7],
    row: &Value,
    index: usize,
    odd: bool,
    selected: bool,
    playing: bool,
    marked: usize,
) -> Option<Action> {
    let response = ui.interact(r, ui.id().with(("event", index)), Sense::click());
    let p = ui.painter();
    let hover = response.hovered();
    let bg = if selected {
        SELECTED
    } else if hover {
        HOVER
    } else if playing {
        PLAYING
    } else if odd {
        ODD
    } else {
        BASE
    };
    p.rect_filled(r, 0, bg);
    if selected {
        p.rect_filled(Rect::from_min_size(r.min, vec2(3., r.height())), 0, ACCENT);
    }
    if playing {
        let at = pos2(r.left() + 8., r.center().y);
        p.add(Shape::convex_polygon(
            vec![at + vec2(-2., -4.), at + vec2(4., 0.), at + vec2(-2., 4.)],
            ACCENT,
            Stroke::NONE,
        ));
    }
    let comment = row["comment"] == true;
    let color = if selected {
        TEXT
    } else if playing {
        ACCENT
    } else {
        SUB
    };
    let (start, end) = (time_of(row, "start_ms"), time_of(row, "end_ms"));
    let (mut text, count) = preview(field(row, "text"));
    let duration = end.saturating_sub(start);
    let rate = (count as f64 * 1000. / duration.max(1) as f64).round();
    let cps = if comment || count == 0 {
        "–".to_owned()
    } else if duration <= 0 {
        "!".into()
    } else if rate >= 100. {
        "99+".into()
    } else {
        format!("{rate:.0}")
    };
    if comment {
        text = format!("// {text}");
    }
    let speed = if comment || count == 0 {
        SUB
    } else if duration <= 0 || rate > 22. {
        HIGH
    } else if rate > 17. {
        WARN
    } else {
        color
    };
    let mut num = area(r, cols, 0);
    num.min.x += if playing { 9. } else { 1. };
    let id = index + 1;
    let digits = id.ilog10() + 1;
    cell(
        ui,
        num,
        id.to_string(),
        FontId::monospace((num.width() / (digits as f32 * 0.63)).clamp(8., 11.5)),
        if selected || playing { ACCENT } else { SUB },
        true,
    );
    for (col, ms) in [(1, start), (2, end)] {
        let rr = area(r, cols, col);
        let stamp = clock(ms);
        let f = (rr.width() / (stamp.len() as f32 * 0.62)).clamp(8., 12.);
        cell(
            ui,
            rr,
            stamp,
            FontId::monospace(f),
            if duration <= 0 && !comment {
                HIGH
            } else {
                color
            },
            false,
        );
    }
    cell(
        ui,
        area(r, cols, 3),
        field(row, "style"),
        FontId::proportional(12.),
        color,
        false,
    );
    cell(
        ui,
        area(r, cols, 4),
        cps,
        FontId::monospace(11.5),
        speed,
        true,
    );
    cell(
        ui,
        area(r, cols, 5),
        text,
        FontId::proportional(13.),
        if comment { SUB } else { TEXT },
        false,
    );
    let mut result = if response.clicked() || (response.secondary_clicked() && !selected) {
        Some(Action::Select(index))
    } else {
        None
    };
    response.context_menu(|ui| {
        use crate::actions::item;
        ui.set_width(258.);
        ui.spacing_mut().item_spacing.y = 1.;
        ui.label(
            RichText::new(if selected && marked > 1 {
                format!("Выбрано реплик   {marked}")
            } else {
                format!("Реплика № {id}     {}", clock(start))
            })
            .size(12.)
            .color(ACCENT),
        );
        ui.separator();
        for (k, name, hot) in [
            ("kadr/line", "Параметры реплики…", ""),
            ("kadr/copy", "Копировать текст", ""),
            ("edit/line/duplicate", "Дублировать…", "Ctrl+D"),
            ("subtitle/insert/before", "Вставить перед", ""),
            ("subtitle/insert/after", "Вставить после", ""),
            ("", "", ""),
            ("edit/line/split/estimate", "Разделить…", ""),
            ("time/shift", "Сдвинуть время…", ""),
            (
                "kadr/comment",
                if comment {
                    "Вернуть в диалог"
                } else {
                    "В комментарий"
                },
                "",
            ),
            ("kadr/text", "Обработка текста…", ""),
            ("", "", ""),
            ("edit/line/delete", "Удалить", "Del"),
        ] {
            if k.is_empty() {
                ui.separator();
            } else if item(ui, k, name, hot) {
                result = Some(Action::Menu(index, k));
            }
        }
    });
    response.on_hover_ui(|ui| {
        ui.set_max_width(410.);
        let actor = field(row, "actor");
        ui.label(
            RichText::new(format!(
                "№{id}    {} – {}    {}    {actor}",
                clock(start),
                clock(end),
                field(row, "style")
            ))
            .color(ACCENT)
            .size(12.),
        );
        let raw = field(row, "text");
        let body = if let Some((cut, _)) = raw.char_indices().nth(1400) {
            format!("{}…", &raw[..cut])
        } else {
            raw.to_owned()
        };
        ui.add(Label::new(body).wrap());
    });
    result
}

/// The caller owns selection and may reject changes while an edit is pending.
pub fn show(
    ui: &mut egui::Ui,
    size: egui::Vec2,
    rows: &[Value],
    selected: usize,
    time: i64,
    state: &mut GridState,
) -> Option<Action> {
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if !ui.is_rect_visible(rect) || rect.width() < 100. || rect.height() < 70. {
        return None;
    }
    if rows.len() != state.row_count {
        state.refresh(rows, Some(selected));
    }
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(("subtitle-grid", response.id))
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    let ui = &mut child;
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    ui.spacing_mut().interact_size.y = 22.;
    ui.painter().rect_filled(rect, 0, BASE);
    let (bar, _) = ui.allocate_exact_size(vec2(size.x, BAR), Sense::hover());
    let (mut action, focus) = toolbar(ui, bar, rows, selected, time, state);
    if state.searching {
        let (search, _) = ui.allocate_exact_size(vec2(size.x, SEARCH), Sense::hover());
        let search_box = Rect::from_min_max(search.min + vec2(5., 2.), search.max - vec2(34., 5.));
        let field = ui
            .new_child(UiBuilder::new().id_salt("search-box").max_rect(search_box))
            .put(
                search_box,
                TextEdit::singleline(&mut state.query)
                    .desired_width(search_box.width())
                    .hint_text("Текст, стиль или актёр…")
                    .margin(Margin::symmetric(8, 4))
                    .font(FontId::proportional(13.)),
            );
        if focus {
            field.request_focus();
        }
        if field.changed() {
            state.filter(rows);
        }
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if enter {
            if let Some(&first) = state.visible.first() {
                state.center = Some(0);
                state.keyboard = true;
                action = Some(Action::Select(first));
            }
        }
        let close = Rect::from_center_size(
            pos2(search.right() - 17., search.center().y - 1.),
            vec2(24., 24.),
        );
        if control(
            ui,
            close,
            Icon::Close,
            "",
            "Закрыть поиск (Esc)",
            true,
            false,
        ) || ui.is_enabled()
            && (field.lost_focus() || field.has_focus())
            && ui.input(|i| i.key_pressed(Key::Escape))
        {
            field.surrender_focus();
            state.searching = false;
            state.query.clear();
            state.filter(rows);
        }
    }
    let cols = columns(size.x, rows.len());
    let (r, _) = ui.allocate_exact_size(vec2(size.x, HEAD), Sense::hover());
    header(ui, r, &cols, rows, state);
    let body = ui.available_rect_before_wrap();
    let h = body.height();
    if h < 1. {
        return action;
    }
    if ui.input(|i| i.pointer.any_pressed()) {
        state.keyboard = ui.rect_contains_pointer(body);
    }
    if ui.is_enabled()
        && !ui.ctx().wants_keyboard_input()
        && !ui.memory(|m| m.any_popup_open())
        && (state.keyboard || ui.rect_contains_pointer(body))
    {
        let page = (h / ROW).floor().max(1.) as usize;
        for key in [
            Key::ArrowUp,
            Key::ArrowDown,
            Key::PageUp,
            Key::PageDown,
            Key::Home,
            Key::End,
            Key::Insert,
            Key::Delete,
        ] {
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
                action = match key {
                    Key::Insert => Some(Action::Add),
                    Key::Delete
                        if rows.len() > 1 && state.visible.binary_search(&selected).is_ok() =>
                    {
                        Some(Action::Delete)
                    }
                    _ => state.move_to(key, selected, page),
                };
                break;
            }
        }
    }
    if state.visible.is_empty() {
        ui.painter().text(
            body.center(),
            Align2::CENTER_CENTER,
            if rows.is_empty() {
                "Нет реплик"
            } else {
                "Ничего не найдено"
            },
            FontId::proportional(13.),
            SUB,
        );
        return action;
    }
    let row_height = h / (h / ROW).floor().max(1.0);
    let mut scroll = ScrollArea::vertical()
        .id_salt("lines")
        .auto_shrink([false, false])
        .max_height(h);
    if let Some(pos) = state.center.take() {
        scroll = scroll.vertical_scroll_offset(((pos as f32 + 0.5) * row_height - h * 0.5).max(0.));
    }
    scroll.show_rows(ui, row_height, state.visible.len(), |ui, range| {
        for pos in range {
            let i = state.visible[pos];
            let row = &rows[i];
            let (r, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), row_height), Sense::hover());
            if !ui.is_rect_visible(r) {
                continue;
            }
            if let Some(next) = draw_row(
                ui,
                r,
                &cols,
                row,
                i,
                pos % 2 == 1,
                i == selected || state.marked.contains(&i),
                playing(row, time),
                state.marked.len(),
            ) {
                state.keyboard = true;
                action = Some(next);
            }
        }
    });
    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn rows() -> Vec<Value> {
        vec![
            json!({"start_ms":0,"end_ms":600,"text":"Привет!","style":"Default","actor":"Яна"}),
            json!({"start_ms":500,"end_ms":1800,"text":"Станция","style":"Знак"}),
            json!({"start_ms":1200,"end_ms":1600,"text":"Дождь","style":"Default","actor":"Яна"}),
            json!({"start_ms":1400,"end_ms":2000,"text":"Привет!","style":"Default","comment":true}),
        ]
    }
    #[test]
    fn filter_refocus_and_external_edits() {
        let mut rows = rows();
        let mut s = GridState::default();
        s.refresh(&rows, None);
        assert_eq!(s.visible, [0, 1, 2, 3]);
        assert_eq!(s.styles, ["Default", "Знак"]);
        s.query = "ЯНА".into();
        s.style = Some("Default".into());
        s.filter(&rows);
        assert_eq!(s.visible, [0, 2]);
        s.refresh(&rows, Some(2));
        assert_eq!(s.center, Some(1));
        s.reveal(&rows, 1);
        assert!(s.query.is_empty() && s.style.is_none());
        assert_eq!(s.center, Some(1));
        s.style = Some("Знак".into());
        rows[1]["style"] = json!("Default");
        s.refresh(&rows, Some(3));
        assert_eq!(s.center, Some(3));
        assert!(s.style.is_none());
    }
    #[test]
    fn keyboard_tracks_source_indices() {
        let mut s = GridState {
            visible: vec![0, 7, 30, 31, 45],
            ..Default::default()
        };
        assert_eq!(s.move_to(Key::ArrowDown, 7, 3), Some(Action::Select(30)));
        assert_eq!(s.move_to(Key::ArrowUp, 29, 3), Some(Action::Select(7)));
        assert_eq!(s.move_to(Key::PageDown, 7, 3), Some(Action::Select(45)));
        assert_eq!(s.move_to(Key::PageUp, 7, 3), Some(Action::Select(0)));
        assert_eq!(s.move_to(Key::End, 0, 3), Some(Action::Select(45)));
        s.visible.clear();
        assert_eq!(s.move_to(Key::Home, 0, 3), None);
    }
    #[test]
    fn text_cps_time_and_comments() {
        assert_eq!(
            preview(r"{\pos(40,8)}Я\Nねえ\h!{\i0}"),
            ("Я  /  ねえ !".into(), 4)
        );
        assert_eq!(
            preview(r"{\p1}m 0 0 l 1 1{\p0}"),
            ("Векторный рисунок".into(), 0)
        );
        assert_eq!(preview(r"{\p1}m 0 0 l 1 1{\r}ABC"), ("ABC".into(), 3));
        assert_eq!(clock(3601110), "1:00:01.11");
        assert_eq!(clock(-1), "00:00.00");
        assert!(!playing(&rows()[3], 1500));
        assert!(playing(&rows()[1], 500));
        assert!(!playing(&rows()[1], 1800));
    }
    #[test]
    fn viewport_is_virtualized_and_keeps_bounds() {
        let rows:Vec<_>=(0..10000).map(|i|json!({"style":"Default","text":format!("Реплика {i}"),"start_ms":i*1000,"end_ms":i*1000+1000})).collect();
        let mut s = GridState::default();
        let ctx = Context::default();
        for size in [vec2(450., 230.), vec2(660., 440.)] {
            s.refresh(&rows, Some(9999));
            let out = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size + vec2(50., 50.))),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        let before = ui.cursor().min;
                        assert_eq!(show(ui, size, &rows, 9999, 9999000, &mut s), None);
                        assert!(
                            ui.cursor().min.y - before.y
                                <= size.y + ui.spacing().item_spacing.y + 1.
                        );
                    });
                },
            );
            assert!(
                out.shapes.len() < 350,
                "painted {} shapes",
                out.shapes.len()
            );
            assert!(s.center.is_none());
            assert!(columns(size.x, rows.len()).windows(2).all(|c| c[0] < c[1]));
        }
    }
}
