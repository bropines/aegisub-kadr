//! Interactive, millisecond-based timeline. Only commit a timing change on release.
//! Indices, unlike ASS ids, address the input slice directly.
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CursorIcon, FontId, Key, Painter, PointerButton, Pos2, Rect,
    Sense, Shape, Stroke, StrokeKind,
};
use serde_json::Value;

const BASE: Color32 = Color32::from_rgb(0x19, 0x1a, 0x1e);
const RULE: Color32 = Color32::from_rgb(0x33, 0x35, 0x3e);
const MUTED: Color32 = Color32::from_rgb(0xaa, 0xaf, 0xc0);
const LIGHT: Color32 = Color32::from_rgb(0xea, 0xf0, 0xf8);
const ACCENT: Color32 = Color32::from_rgb(0x9e, 0xb4, 0xff);
const ACTIVE: Color32 = Color32::from_rgb(0x31, 0x3e, 0x62);
const PLAYHEAD: Color32 = Color32::from_rgb(0xff, 0xae, 0x71);
const MIN_SPAN: f64 = 250.0;
const ASS_MAX: i64 = 3_599_999_990;

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Seek(i64),
    Select(usize),
    Edit(usize, i64, i64),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Part {
    Start,
    End,
    Body,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Cue {
    index: usize,
    start: i64,
    end: i64,
}

impl Cue {
    fn read(index: usize, line: &Value) -> Option<Self> {
        let start = line.get("start_ms")?.as_i64()?;
        let end = line.get("end_ms")?.as_i64()?;
        (0 <= start && start < end && end <= ASS_MAX).then_some(Self { index, start, end })
    }

    fn adjusted(mut self, part: Part, delta: f64, duration: i64) -> Self {
        // Quantize relative to the original cue, never to the last mouse event.
        let shift = (delta / 10.).round() as i64 * 10;
        let limit = (duration / 10 * 10).max(self.end);
        match part {
            Part::Start => self.start = (self.start + shift).clamp(0, (self.end - 10).max(0)),
            Part::End => {
                self.end = (self.end + shift).clamp(self.start + 10, limit.max(self.start + 10))
            }
            Part::Body => {
                let move_by = shift.clamp(-self.start, limit - self.end);
                self.start += move_by;
                self.end += move_by;
            }
        }
        self
    }
}

#[derive(Clone, Copy, Debug)]
enum Drag {
    Scrub,
    Range {
        cue: Cue,
        anchor: i64,
    },
    Pan {
        x: f32,
        from: f64,
        ms_per_point: f64,
    },
    Trim {
        cue: Cue,
        part: Part,
        grabbed_ms: f64,
    },
}

#[derive(Clone, Copy)]
struct View {
    left: f32,
    width: f32,
    from: f64,
    span: f64,
}

impl View {
    fn x(self, t: i64) -> f32 {
        self.left + ((t as f64 - self.from) / self.span) as f32 * self.width
    }
    fn fraction(self, x: f32) -> f64 {
        f64::from((x - self.left) / self.width)
    }
    fn ms(self, x: f32) -> f64 {
        self.from + self.fraction(x) * self.span
    }
    fn seek(self, x: f32, duration: i64) -> i64 {
        (self.ms(x).round() as i64).clamp(0, duration)
    }
}

#[derive(PartialEq)]
struct LayoutKey {
    source: usize,
    count: usize,
    area: Rect,
    selected: usize,
    active: Option<Cue>,
    from: f64,
    span: f64,
}

fn time_range(index: usize, first: i64, last: i64, duration: i64) -> Cue {
    let limit = (duration / 10 * 10).max(10);
    let at = |ms: i64| ((ms + 5) / 10 * 10).clamp(0, limit);
    let start = at(first.min(last)).min(limit - 10);
    let end = at(first.max(last)).max(start + 10);
    Cue { index, start, end }
}

pub struct TimelineState {
    from: f64,
    span: f64,
    adaptive: bool,
    follow: bool,
    snap: bool,
    ms_per_point: f64,
    layout_key: Option<LayoutKey>,
    drag: Option<Drag>,
    // Reuse visible geometry without copying dialogue text or the audio buffer.
    cues: Vec<Cue>,
    boxes: Vec<(Cue, Rect)>,
}

impl Default for TimelineState {
    fn default() -> Self {
        Self {
            from: 0.,
            span: 0.,
            adaptive: true,
            follow: true,
            snap: true,
            ms_per_point: 1.,
            layout_key: None,
            drag: None,
            cues: Vec::new(),
            boxes: Vec::new(),
        }
    }
}

impl TimelineState {
    // Keep snap distance in screen points. A wide overview must not silently
    // move a cue by seconds. Alt temporarily disables the magnet.
    fn nearest(&self, ms: i64, except: usize, time: i64, enabled: bool) -> Option<i64> {
        if !enabled {
            return None;
        }
        let mut best = None;
        let mut distance = (self.ms_per_point * 7.).round().clamp(1., 220.) as i64;
        for target in self
            .cues
            .iter()
            .filter(|c| c.index != except)
            .flat_map(|c| [c.start, c.end])
            .chain([time, 0])
        {
            let target = (target + 5) / 10 * 10;
            let diff = (target - ms).abs();
            if diff <= distance {
                best = Some(target);
                distance = diff - 1;
            }
        }
        best
    }
    fn trim(
        &self,
        cue: Cue,
        part: Part,
        delta: f64,
        time: i64,
        duration: i64,
        snap: bool,
    ) -> (Cue, Option<i64>) {
        let moved = cue.adjusted(part, delta, duration);
        let mut result = (moved, None);
        let mut distance = i64::MAX;
        for (edge, t) in [(Part::Start, moved.start), (Part::End, moved.end)] {
            if part != Part::Body && part != edge {
                continue;
            }
            if let Some(target) = self.nearest(t, cue.index, time, snap) {
                let shift = target - t;
                let candidate = moved.adjusted(part, shift as f64, duration);
                let actual = if edge == Part::Start {
                    candidate.start
                } else {
                    candidate.end
                };
                if actual == target && shift.abs() < distance {
                    result = (candidate, Some(actual));
                    distance = shift.abs();
                }
            }
        }
        result
    }
    fn focus(&mut self, cue: Cue, duration: f64) {
        let length = (cue.end - cue.start) as f64;
        self.adaptive = false;
        self.span = (length * 1.6).max(1000.).min(duration);
        self.from = cue.start as f64 - (self.span - length) * 0.5;
        self.follow = false;
        self.constrain(duration);
    }
    fn constrain(&mut self, duration: f64) {
        self.span = self.span.clamp(MIN_SPAN.min(duration), duration);
        self.from = self.from.clamp(0., duration - self.span);
    }
    fn zoom(&mut self, factor: f64, anchor: f64, duration: f64) {
        let (before, old_from) = (self.span, self.from);
        self.adaptive = false;
        self.span /= factor;
        self.constrain(duration);
        self.from = old_from + (before - self.span) * anchor.clamp(0., 1.);
        self.constrain(duration);
    }
    fn view(&self, rect: Rect) -> View {
        View {
            left: rect.left(),
            width: rect.width(),
            from: self.from,
            span: self.span,
        }
    }
    fn layout(&mut self, lines: &[Value], area: Rect, selected: usize) {
        // Studio swaps the whole Vec on each document refresh. The pointer is
        // an identity hint only; never dereference it. Always verify visible
        // cue timings to support edits in place as well.
        let key = LayoutKey {
            source: lines.as_ptr() as usize,
            count: lines.len(),
            area,
            selected,
            active: lines
                .get(selected)
                .and_then(|line| Cue::read(selected, line)),
            from: self.from,
            span: self.span,
        };
        if self.layout_key.as_ref() == Some(&key)
            && self
                .cues
                .iter()
                .all(|c| Cue::read(c.index, &lines[c.index]) == Some(*c))
        {
            return;
        }
        self.layout_key = Some(key);
        self.ms_per_point = self.span / f64::from(area.width().max(1.));
        let view = self.view(area);
        self.cues.clear();
        self.boxes.clear();
        for (i, line) in lines.iter().enumerate() {
            if let Some(cue) = Cue::read(i, line) {
                if cue.end as f64 > view.from && (cue.start as f64) < view.from + view.span {
                    self.cues.push(cue);
                }
            }
        }
        self.cues.sort_unstable_by_key(|c| (c.start, c.index));
        // Pack overlaps into the available rows. A single track uses the full height.
        let capacity = ((area.height() / 22.) as usize).clamp(1, 4);
        let mut ends = [i64::MIN; 4];
        let mut used = 1;
        for cue in &self.cues {
            let lane = (0..capacity)
                .find(|&i| ends[i] <= cue.start)
                .unwrap_or_else(|| (0..capacity).min_by_key(|&i| ends[i]).unwrap_or(0));
            ends[lane] = cue.end;
            used = used.max(lane + 1);
            let x = view.x(cue.start);
            let right = view.x(cue.end).max(x + 2.);
            self.boxes.push((
                *cue,
                Rect::from_min_max(pos2(x, lane as f32), pos2(right, lane as f32)),
            ));
        }
        let row = (area.height() / used as f32).min(60.);
        let inset = (area.height() - row * used as f32) * 0.5;
        let mut active = None;
        for (i, (cue, rect)) in self.boxes.iter_mut().enumerate() {
            let y = area.top() + inset + rect.top() * row;
            rect.min.y = y + 1.;
            rect.max.y = y + row - 1.;
            if cue.index == selected {
                active = Some(i)
            }
        }
        // Paint selected above overflow and use the exact same order for picking.
        if let Some(i) = active {
            self.boxes[i..].rotate_left(1)
        }
    }
    fn hit(&self, p: Pos2) -> Option<(Cue, Part)> {
        self.boxes.iter().rev().find_map(|&(cue, rect)| {
            if !rect.contains(p) {
                return None;
            }
            let grip = (rect.width() * 0.28).min(9.);
            let part = if p.x - rect.left() < grip {
                Part::Start
            } else if rect.right() - p.x < grip {
                Part::End
            } else {
                Part::Body
            };
            Some((cue, part))
        })
    }
}

fn stamp(ms: i64, decimals: bool) -> String {
    let seconds = ms / 1000;
    let mut formatted = if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    };
    if decimals {
        formatted.push_str(&format!(".{:03}", ms % 1000))
    }
    formatted
}

fn step(span: f64, width: f32) -> i64 {
    let target = span * 86. / f64::from(width);
    [
        10, 20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 15000, 30000, 60000, 120000, 300000,
        600000, 900000, 1800000, 3600000, 7200000, 14400000, 36000000, 72000000, 180000000,
        360000000, 720000000, 1800000000, 3600000000,
    ]
    .into_iter()
    .find(|&s| s as f64 >= target)
    .unwrap_or(3600000000)
}

fn rule(p: &Painter, x: f32, top: f32, bottom: f32, color: Color32) {
    p.line_segment([pos2(x, top), pos2(x, bottom)], Stroke::new(1_f32, color));
}

fn grid(p: &Painter, view: View, ruler: Rect, bottom: f32) {
    let major = step(view.span, view.width);
    let minor = major / 5;
    let mut t = (view.from as i64 / minor) * minor;
    while t as f64 <= view.from + view.span {
        let x = view.x(t);
        if t % major == 0 {
            rule(p, x, ruler.top() + 5., bottom, RULE);
            p.text(
                pos2(x + 5., ruler.center().y),
                Align2::LEFT_CENTER,
                stamp(t, major < 1000),
                FontId::monospace(11.5),
                MUTED,
            );
        } else {
            rule(p, x, ruler.bottom() - 4., ruler.bottom(), RULE);
        }
        t += minor;
    }
}

fn waveform(p: &Painter, peaks: &[f32], view: View, area: Rect, duration: i64, playhead: f32) {
    let mid = area.center().y;
    if peaks.is_empty() {
        return;
    }
    p.line_segment(
        [pos2(area.left(), mid), pos2(area.right(), mid)],
        Stroke::new(1_f32, RULE),
    );
    // Peak-hold over each column so a short transient stays visible when zoomed out.
    let columns = (area.width() / 2.).ceil() as usize;
    let offset = view.from * peaks.len() as f64 / duration as f64;
    let stride = view.span * peaks.len() as f64 / duration as f64 / columns.max(1) as f64;
    for col in 0..columns {
        let start = ((offset + stride * col as f64) as usize).min(peaks.len() - 1);
        let end =
            ((offset + stride * (col + 1) as f64).ceil() as usize).clamp(start + 1, peaks.len());
        let sample = if stride < 1.0 {
            // Interpolate neighbouring peak columns only when zoomed past the
            // source envelope's resolution; no synthetic detail is introduced.
            let centre =
                (offset + stride * (col as f64 + 0.5) - 0.5).clamp(0., (peaks.len() - 1) as f64);
            let left = centre as usize;
            let right = (left + 1).min(peaks.len() - 1);
            let mix = (centre - left as f64) as f32;
            peaks[left] * (1. - mix) + peaks[right] * mix
        } else {
            peaks[start..end].iter().copied().fold(0., f32::max)
        };
        let sample = sample.clamp(0., 1.);
        let h = ((area.height() / 2. - 2.) * sample).max(0.5);
        let x = area.left() + col as f32 * 2. + 1.;
        let color = if x <= playhead {
            Color32::from_rgb(168, 193, 244)
        } else {
            Color32::from_rgb(114, 139, 190)
        };
        rule(p, x, mid - h, mid + h, color);
    }
}

fn label(line: &Value) -> String {
    let mut result = String::new();
    if let Some(parts) = line["segments"].as_array() {
        for value in parts {
            if let Some(seg) = value.as_str() {
                if result.len() > 360 {
                    break;
                }
                if !result.is_empty() {
                    result.push(' ')
                }
                result.extend(seg.chars().take(120));
            }
        }
    }
    if result.trim().is_empty() {
        let text = line["text"].as_str().unwrap_or("");
        if text.trim().is_empty() {
            "Пустая реплика".into()
        } else if text.starts_with("{KadrBlock}") {
            "Подложка".into()
        } else if text.contains(r"\p1") {
            "Рисунок".into()
        } else {
            text.chars().take(120).collect()
        }
    } else {
        result
    }
}

fn paint_cue(
    p: &Painter,
    area: Rect,
    r: Rect,
    cue: Cue,
    line: &Value,
    active: bool,
    hovered: bool,
) {
    let shown = r.intersect(area);
    if !shown.is_positive() {
        return;
    }
    let comment = line["comment"] == true;
    let fill = match (active, hovered, comment) {
        (true, false, _) if line["text"].as_str().is_some_and(|s| s.trim().is_empty()) => {
            Color32::from_rgb(35, 38, 46)
        }
        (true, _, _) => ACTIVE,
        (_, true, _) => Color32::from_rgb(62, 68, 87),
        (_, _, true) => Color32::from_rgb(53, 47, 70),
        _ => Color32::from_rgb(44, 48, 60),
    };
    let edge = if active {
        ACCENT
    } else if comment {
        Color32::from_rgb(168, 139, 204)
    } else {
        Color32::from_rgb(140, 157, 195)
    };
    let b = r.shrink2(vec2((r.width() * 0.1).min(1.), 0.));
    p.rect_filled(b, 4., fill);
    if active || hovered {
        p.rect_stroke(b, 4., Stroke::new(1_f32, edge), StrokeKind::Inside);
    }
    // The true trim handles belong to cue boundaries, not viewport edges.
    if b.width() > 7. {
        let grip_height = (b.height() - 8.).clamp(4., 20.);
        for x in [b.left() + 3.6, b.right() - 3.6] {
            if x < area.left() || x > area.right() {
                continue;
            }
            let grip = Rect::from_center_size(
                pos2(x, b.center().y),
                vec2(if active || hovered { 2.5 } else { 1.5 }, grip_height),
            );
            p.rect_filled(
                grip,
                1.,
                if active || hovered {
                    edge
                } else {
                    edge.gamma_multiply(0.65)
                },
            );
        }
    }
    if shown.width() < 26. {
        return;
    }
    let inner = shown.shrink2(vec2(8., 0.));
    let p = p.with_clip_rect(inner);
    let id = line["id"].as_u64().unwrap_or(cue.index as u64 + 1);
    let detailed = inner.height() >= 39. && inner.width() > 86.;
    let primary_y = if detailed {
        inner.center().y + 8.
    } else {
        inner.center().y
    };
    let text_left = if detailed {
        let info = if inner.width() > 175. {
            format!(
                "#{id}   {}   {:.2} с",
                stamp(cue.start, true),
                (cue.end - cue.start) as f64 / 1000.
            )
        } else {
            format!("#{id}   {:.2} с", (cue.end - cue.start) as f64 / 1000.)
        };
        p.text(
            pos2(inner.left(), inner.center().y - 9.),
            Align2::LEFT_CENTER,
            info,
            FontId::monospace(11.5),
            edge,
        );
        inner.left()
    } else if inner.width() > 90. {
        p.text(
            inner.left_center(),
            Align2::LEFT_CENTER,
            format!("#{id}"),
            FontId::monospace(11.5),
            edge,
        )
        .right()
            + 7.
    } else {
        inner.left()
    };
    if inner.width() < 28. {
        p.text(
            inner.center(),
            Align2::CENTER_CENTER,
            id.to_string(),
            FontId::monospace(11.),
            edge,
        );
    } else {
        let mut job =
            egui::text::LayoutJob::simple_singleline(label(line), FontId::proportional(13.), LIGHT);
        job.wrap = egui::text::TextWrapping::truncate_at_width((inner.right() - text_left).max(0.));
        let galley = p.layout_job(job);
        p.galley(
            pos2(text_left, primary_y - galley.size().y * 0.5),
            galley,
            LIGHT,
        );
    }
}

fn toolbar(
    ui: &mut egui::Ui,
    p: &Painter,
    r: Rect,
    view: View,
    time: i64,
    duration: i64,
    active: Option<Cue>,
    state: &mut TimelineState,
) {
    let mut x = r.right() - 8.;
    let mut button = |tag: &str, width: f32, caption: &str, tip: &str, active: bool| {
        let rect = Rect::from_center_size(
            pos2(x - width / 2., r.center().y),
            vec2(width, r.height() - 6.),
        );
        x -= width + 4.;
        let id = ui.make_persistent_id(("kadr-timeline-control", ui.next_auto_id(), tag));
        let res = ui
            .interact(rect, id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(tip);
        p.rect_filled(
            rect,
            4.,
            if active {
                ACTIVE
            } else if res.hovered() {
                Color32::from_rgb(54, 57, 68)
            } else {
                Color32::from_rgb(39, 41, 49)
            },
        );
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            caption,
            FontId::proportional(if width < 30. { 16. } else { 12. }),
            if active { ACCENT } else { LIGHT },
        );
        res.clicked()
    };
    if button(
        "fit",
        62.,
        "Целиком",
        "Показать весь проект",
        state.span == duration as f64,
    ) {
        state.adaptive = false;
        state.span = duration as f64;
        state.from = 0.;
    }
    let zoom_in = button("in", 26., "+", "Приблизить  ·  Ctrl + колесо", false);
    let zoom_out = button("out", 26., "−", "Отдалить  ·  Ctrl + колесо", false);
    if zoom_in || zoom_out {
        let at = view.fraction(view.x(time));
        state.zoom(
            if zoom_in { 1.6 } else { 1. / 1.6 },
            if (0.0..=1.0).contains(&at) { at } else { 0.5 },
            duration as f64,
        );
    }
    if r.width() > 405.
        && button(
            "follow",
            79.,
            "Следить",
            "Удерживать позицию воспроизведения в поле зрения",
            state.follow,
        )
    {
        state.follow = !state.follow;
        if state.follow {
            state.from = time as f64 - state.span * 0.4;
            state.constrain(duration as f64);
        }
    }
    if let Some(cue) = active.filter(|_| r.width() > 445.) {
        if button(
            "cue",
            76.,
            "Реплика",
            "Показать выбранную реплику целиком",
            false,
        ) {
            state.focus(cue, duration as f64);
        }
    }
    if r.width() > 520.
        && button(
            "snap",
            72.,
            "Магнит",
            "Привязка к курсору и краям соседних реплик. Удерживайте Alt для точной правки.",
            state.snap,
        )
    {
        state.snap = !state.snap;
    }
    let text_area = Rect::from_min_max(pos2(r.left() + 10., r.top()), pos2(x - 3., r.bottom()));
    if text_area.width() < 45. {
        return;
    }
    let p = p.with_clip_rect(text_area);
    let now = p.text(
        text_area.left_center(),
        Align2::LEFT_CENTER,
        stamp(time, true),
        FontId::monospace(13.),
        PLAYHEAD,
    );
    if text_area.width() > 191. {
        let length = p.text(
            now.right_center() + vec2(8., 0.),
            Align2::LEFT_CENTER,
            format!("/  {}", stamp(duration, false)),
            FontId::monospace(11.5),
            MUTED,
        );
        if x - length.right() > 440. {
            p.text(
                text_area.right_center() - vec2(12., 0.),
                Align2::RIGHT_CENTER,
                "Shift + мышь — границы реплики     Ctrl + колесо — масштаб",
                FontId::proportional(12.),
                MUTED,
            );
        }
    }
}

fn thumb(r: Rect, view: View, duration: i64) -> Rect {
    let len =
        (r.width() * (view.span / duration as f64) as f32).clamp(18f32.min(r.width()), r.width());
    let t = (view.from / (duration as f64 - view.span).max(1.)) as f32;
    Rect::from_min_size(
        pos2(r.left() + t * (r.width() - len), r.top() + 3.),
        vec2(len, r.height() - 6.),
    )
}

/// In-place preview uses an anchored drag. Scrolling past an edge never changes
/// the grab offset. An edit is emitted once, on release, to preserve undo history.
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut egui::Ui,
    size: egui::Vec2,
    lines: &[Value],
    selected: usize,
    time: i64,
    duration: i64,
    peaks: &[f32],
    state: &mut TimelineState,
) -> Option<Action> {
    let (outer, allocation) = ui.allocate_exact_size(size, Sense::hover());
    if !ui.is_rect_visible(outer) || outer.width() < 30. || outer.height() < 40. {
        state.drag = None;
        return None;
    }
    if duration <= 0 && lines.is_empty() && peaks.is_empty() {
        let p = ui.painter_at(outer);
        p.rect_filled(outer, 5., BASE);
        p.text(
            outer.center(),
            Align2::CENTER_CENTER,
            "Откройте субтитры или видео",
            FontId::proportional(13.),
            MUTED,
        );
        state.drag = None;
        state.adaptive = true;
        state.span = 0.;
        state.from = 0.;
        return None;
    }
    let duration = if duration > 0 {
        duration.min(ASS_MAX)
    } else {
        lines
            .iter()
            .filter_map(|line| line["end_ms"].as_i64())
            .max()
            .unwrap_or(0)
            .clamp(1000, ASS_MAX)
    };
    let time = time.clamp(0, duration);
    // Keep a useful editing scale during startup and while audio is loading.
    // The visual tail never changes the real seek limit or stretches audio.
    let initial = (f64::from(outer.width()) * 12.).clamp(6000., 24000.);
    let duration_f = if peaks.is_empty() && state.adaptive {
        initial.max(duration as f64)
    } else {
        duration as f64
    };
    let active = lines.get(selected).and_then(|r| Cue::read(selected, r));
    let header = if outer.height() >= 100. && outer.width() >= 235. {
        33.
    } else {
        0.
    };
    let ruler_height = if size.y > 115. { 23. } else { 17. };
    let bounds = Rect::from_min_max(outer.left_top() + vec2(0., header), outer.right_bottom());
    let ruler = Rect::from_min_size(bounds.min, vec2(bounds.width(), ruler_height));
    let scroll = Rect::from_min_max(pos2(bounds.left(), bounds.bottom() - 11.), bounds.max);
    let available = scroll.top() - ruler.bottom();
    let tracks = if peaks.is_empty() || available < 39. {
        available
    } else {
        (available * 0.45).max(24.)
    };
    let track = Rect::from_min_max(
        pos2(bounds.left(), (scroll.top() - tracks).max(ruler.bottom())),
        scroll.right_top(),
    );
    let wave = Rect::from_min_max(ruler.left_bottom(), track.right_top());
    let p = ui.painter_at(outer);
    p.rect_filled(outer, 5., BASE);
    if state.adaptive && state.drag.is_none() {
        let span = initial.min(duration_f);
        if state.span != span {
            let at = if state.span > 0. {
                ((time as f64 - state.from) / state.span).clamp(0., 1.)
            } else {
                0.25
            };
            state.span = span;
            state.from = time as f64 - span * at;
        }
    }
    if state.follow
        && state.drag.is_none()
        && ((time as f64) < state.from || time as f64 >= state.from + state.span)
    {
        state.from = time as f64 - state.span * 0.25;
    }
    state.constrain(duration_f);
    if header > 0. {
        let r = Rect::from_min_max(outer.min, bounds.right_top());
        toolbar(ui, &p, r, state.view(bounds), time, duration, active, state);
        p.line_segment(
            [r.left_bottom(), r.right_bottom()],
            Stroke::new(1_f32, RULE),
        );
    }
    let response = ui.interact(bounds, allocation.id.with("track"), Sense::click_and_drag());
    let hover = response.hover_pos();
    let down = ui.input(|i| i.pointer.press_origin());
    let pointer = response
        .interact_pointer_pos()
        .or_else(|| ui.input(|i| i.pointer.latest_pos()));
    let mut action = None;
    let snap = state.snap && !ui.input(|i| i.modifiers.alt);
    let shift = ui.input(|i| i.modifiers.shift);
    let mut guide = None;
    if let Some(pos) = hover.filter(|_| state.drag.is_none()) {
        let (wheel, scale) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta()));
        if (scale - 1.).abs() > 0.00001 {
            let at = state.view(bounds).fraction(pos.x);
            state.zoom(scale as f64, at, duration_f);
            state.follow = false;
        } else if wheel.length_sq() > 0. {
            state.from -= f64::from(wheel.x + wheel.y) * state.span / f64::from(bounds.width());
            state.constrain(duration_f);
            state.follow = false;
        }
    }
    state.layout(lines, track, selected);
    let view = state.view(bounds);
    let scrollable = view.span < duration as f64;
    let grip = thumb(scroll, view, duration);
    let scroll_scale =
        (duration_f - state.span) / f64::from((scroll.width() - grip.width()).max(1.));
    if response.drag_started() {
        if let Some(pos) = down.or(pointer) {
            state.drag = Some(
                if response.drag_started_by(PointerButton::Middle)
                    || response.drag_started_by(PointerButton::Secondary)
                {
                    state.follow = false;
                    Drag::Pan {
                        x: pos.x,
                        from: view.from,
                        ms_per_point: -view.span / f64::from(view.width),
                    }
                } else if scrollable && scroll.contains(pos) {
                    state.follow = false;
                    let x = if grip.contains(pos) {
                        pos.x
                    } else {
                        grip.center().x
                    };
                    Drag::Pan {
                        x,
                        from: view.from,
                        ms_per_point: scroll_scale,
                    }
                } else if let Some(cue) = active.filter(|_| shift && bounds.contains(pos)) {
                    let anchor = view.seek(pos.x, duration);
                    let anchor = state
                        .nearest(anchor, cue.index, time, snap)
                        .unwrap_or(anchor);
                    Drag::Range { cue, anchor }
                } else if let Some((cue, part)) = state.hit(pos) {
                    Drag::Trim {
                        cue,
                        part,
                        grabbed_ms: view.ms(pos.x),
                    }
                } else {
                    state.follow = true;
                    Drag::Scrub
                },
            );
        }
    }
    if response.clicked() {
        if let Some(pos) = pointer {
            if scrollable && scroll.contains(pos) {
                state.from += f64::from(pos.x - grip.center().x) * scroll_scale;
                state.follow = false;
            } else if let Some((cue, _)) = state.hit(pos) {
                action = Some(Action::Select(cue.index));
            } else {
                state.follow = true;
                action = Some(Action::Seek(view.seek(pos.x, duration)));
            }
        }
    }
    let mut preview = None;
    if ui.input(|i| i.key_pressed(Key::Escape) || !i.focused) {
        state.drag = None;
    }
    if let (Some(drag), Some(pos)) = (state.drag, pointer) {
        match drag {
            Drag::Range { cue, anchor } => {
                if active != Some(cue) {
                    state.drag = None;
                } else {
                    let t = view.seek(pos.x, duration);
                    guide = state.nearest(t, cue.index, time, snap);
                    let adjusted = time_range(cue.index, anchor, guide.unwrap_or(t), duration);
                    if response.drag_stopped_by(PointerButton::Primary) && adjusted != cue {
                        action = Some(Action::Edit(cue.index, adjusted.start, adjusted.end));
                    }
                    preview = Some(adjusted);
                }
            }
            Drag::Pan {
                x,
                from,
                ms_per_point,
            } => {
                state.from = from + f64::from(pos.x - x) * ms_per_point;
            }
            Drag::Scrub => {
                let t = view.seek(pos.x, duration);
                if t != time || response.drag_stopped() {
                    action = Some(Action::Seek(t))
                }
            }
            Drag::Trim {
                cue,
                part,
                grabbed_ms,
            } => {
                if lines.get(cue.index).and_then(|v| Cue::read(cue.index, v)) != Some(cue) {
                    state.drag = None;
                } else {
                    let outside = pos.x - pos.x.clamp(bounds.left(), bounds.right());
                    if outside != 0. && response.dragged() {
                        state.follow = false;
                        let dt = ui.input(|i| i.stable_dt.min(0.05));
                        state.from += state.span * f64::from(dt * (outside / 90.).clamp(-1., 1.));
                        state.constrain(duration_f);
                        ui.ctx().request_repaint();
                    }
                    let (adjusted, target) = state.trim(
                        cue,
                        part,
                        state.view(bounds).ms(pos.x) - grabbed_ms,
                        time,
                        duration,
                        snap,
                    );
                    guide = target;
                    if response.drag_stopped_by(PointerButton::Primary) && adjusted != cue {
                        action = Some(Action::Edit(cue.index, adjusted.start, adjusted.end));
                    }
                    preview = Some(adjusted);
                }
            }
        }
    }
    if response.drag_stopped() || !ui.input(|i| i.pointer.any_down()) {
        state.drag = None;
    }
    state.constrain(duration_f);
    if state.from != view.from {
        state.layout(lines, track, selected)
    }
    let view = state.view(bounds);
    let hovered = hover.and_then(|pos| state.hit(pos));
    if response.hovered() || response.dragged() {
        let cursor = match state.drag {
            Some(Drag::Pan { .. })
            | Some(Drag::Trim {
                part: Part::Body, ..
            }) => CursorIcon::Grabbing,
            Some(Drag::Trim { .. }) => CursorIcon::ResizeHorizontal,
            Some(Drag::Scrub | Drag::Range { .. }) => CursorIcon::Crosshair,
            None => match hovered {
                Some((_, Part::Body)) => CursorIcon::Grab,
                Some(_) => CursorIcon::ResizeHorizontal,
                None if scrollable && hover.is_some_and(|p| scroll.contains(p)) => CursorIcon::Grab,
                _ => CursorIcon::Crosshair,
            },
        };
        ui.ctx().set_cursor_icon(cursor);
    }
    let p = p.with_clip_rect(bounds);
    let play_time = match action {
        Some(Action::Seek(ms)) => ms,
        _ => time,
    };
    let cursor = view.x(play_time);
    p.rect_filled(wave, 0., Color32::from_rgb(21, 22, 27));
    let highlighted = preview.or(active);
    if let Some(cue) = highlighted.filter(|_| wave.height() > 3.) {
        let r = Rect::from_min_max(
            pos2(view.x(cue.start), wave.top()),
            pos2(view.x(cue.end), wave.bottom()),
        )
        .intersect(wave);
        if r.is_positive() {
            p.rect_filled(r, 0., Color32::from_rgba_unmultiplied(158, 180, 255, 24));
            for ms in [cue.start, cue.end] {
                let x = view.x(ms);
                rule(&p, x, wave.top(), wave.bottom(), ACCENT.gamma_multiply(0.7));
            }
        }
    }
    grid(&p, view, ruler, scroll.top());
    if wave.height() > 3. {
        waveform(&p, peaks, view, wave, duration, cursor)
    }
    let mut drag_rect = track;
    for &(cue, r) in &state.boxes {
        if preview.is_some_and(|c| c.index == cue.index) {
            drag_rect = r;
            continue;
        }
        paint_cue(
            &p,
            track,
            r,
            cue,
            &lines[cue.index],
            cue.index == selected,
            hovered.is_some_and(|(c, _)| c == cue),
        );
    }
    if let Some(cue) = preview {
        drag_rect.min.x = view.x(cue.start);
        drag_rect.max.x = view.x(cue.end).max(drag_rect.min.x + 2.);
        paint_cue(&p, track, drag_rect, cue, &lines[cue.index], true, true);
        rule(
            &p,
            drag_rect.left(),
            ruler.bottom(),
            drag_rect.top(),
            ACCENT,
        );
        rule(
            &p,
            drag_rect.right(),
            ruler.bottom(),
            drag_rect.top(),
            ACCENT,
        );
    }
    if lines.is_empty() && track.height() > 18. {
        p.text(
            track.center(),
            Align2::CENTER_CENTER,
            "Нет реплик",
            FontId::proportional(12.),
            MUTED,
        );
    }
    if let Some(pos) = hover.filter(|pos| !scroll.contains(*pos) && state.drag.is_none()) {
        rule(
            &p,
            pos.x,
            ruler.top(),
            scroll.top(),
            Color32::from_white_alpha(60),
        );
    }
    if let Some(ms) = guide {
        let x = view.x(ms);
        p.line_segment(
            [pos2(x, ruler.bottom()), pos2(x, scroll.top())],
            Stroke::new(2_f32, ACCENT),
        );
        p.circle_filled(pos2(x, ruler.bottom() + 2.), 3., ACCENT);
    }
    if cursor >= bounds.left() && cursor <= bounds.right() {
        rule(&p, cursor, ruler.top(), scroll.top(), PLAYHEAD);
        p.add(Shape::convex_polygon(
            vec![
                pos2(cursor - 5., ruler.top()),
                pos2(cursor + 5., ruler.top()),
                pos2(cursor + 5., ruler.top() + 7.),
                pos2(cursor, ruler.top() + 12.),
                pos2(cursor - 5., ruler.top() + 7.),
            ],
            PLAYHEAD,
            Stroke::NONE,
        ));
    }
    if let Some(cue) = preview {
        let info = format!(
            "{}  —  {}    {:.2} с",
            stamp(cue.start, true),
            stamp(cue.end, true),
            (cue.end - cue.start) as f64 / 1000.
        );
        let center = if ruler.width() <= 246. {
            ruler.center().x
        } else {
            (drag_rect.center().x).clamp(
                ruler.left() + ruler.width().min(246.) / 2.,
                ruler.right() - ruler.width().min(246.) / 2.,
            )
        };
        let tag =
            Rect::from_center_size(pos2(center, ruler.center().y), vec2(246., ruler.height()));
        p.rect_filled(tag, 4., ACTIVE);
        p.text(
            tag.center(),
            Align2::CENTER_CENTER,
            info,
            FontId::monospace(11.),
            ACCENT,
        );
    } else if let Some((cue, part)) = hovered {
        let help = match part {
            Part::Start => "Изменить начало",
            Part::End => "Изменить конец",
            Part::Body => "Нажмите для выбора или перетащите",
        };
        response.on_hover_text_at_pointer(format!(
            "{}\n{}  —  {}\n{}",
            label(&lines[cue.index]),
            stamp(cue.start, true),
            stamp(cue.end, true),
            help
        ));
    }
    p.rect_filled(scroll, 0., Color32::from_rgb(17, 18, 22));
    if view.span >= duration as f64 {
        return action;
    }
    let handle = thumb(scroll, view, duration);
    p.rect_filled(
        handle,
        3.,
        if hover.is_some_and(|p| scroll.contains(p)) || matches!(state.drag, Some(Drag::Pan { .. }))
        {
            ACCENT
        } else {
            Color32::from_rgb(75, 79, 91)
        },
    );
    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{CentralPanel, Context, Event, RawInput};
    use serde_json::json;
    #[test]
    fn startup_adapts_until_manual_zoom() {
        let ctx = Context::default();
        let mut state = TimelineState::default();
        let rows = [json!({"start_ms":0,"end_ms":5000,"text":""})];
        let draw = |state: &mut TimelineState, width, duration, peaks: &[f32]| {
            let _ = ctx.run(RawInput::default(), |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    show(ui, vec2(width, 170.), &rows, 0, 0, duration, peaks, state);
                });
            });
        };
        draw(&mut state, 900., 5000, &[]);
        assert!(state.span > 5000.);
        assert!(state.boxes[0].1.width() < 500.);
        assert_eq!(label(&rows[0]), "Пустая реплика");
        draw(&mut state, 1200., 60000, &[0.2; 10]);
        assert_eq!(state.span, 14400.);
        state.zoom(2., 0., 60000.);
        draw(&mut state, 900., 60000, &[0.2; 10]);
        assert_eq!(state.span, 7200.);
    }

    #[test]
    fn snapping_handles_both_edges_without_warping_durations() {
        let mut state = TimelineState {
            span: 5000.,
            ..Default::default()
        };
        let rows = [
            json!({"start_ms":0,"end_ms":1000}),
            json!({"start_ms":1200,"end_ms":2500}),
        ];
        let area = Rect::from_min_size(Pos2::ZERO, vec2(1000., 60.));
        state.layout(&rows, area, 1);
        let cue = Cue::read(1, &rows[1]).unwrap();
        let (moved, target) = state.trim(cue, Part::Body, -180., 3000, 5000, true);
        assert_eq!(target, Some(1000));
        assert_eq!((moved.start, moved.end), (1000, 2300));
        assert_eq!(
            state
                .trim(cue, Part::Start, -180., 3000, 5000, false)
                .0
                .start,
            1020
        );
        let (moved, target) = state.trim(cue, Part::End, 490., 3000, 5000, true);
        assert_eq!(target, Some(3000));
        assert_eq!((moved.start, moved.end), (1200, 3000));
    }

    #[test]
    fn geometry_updates_after_edits_and_replacement() {
        let mut state = TimelineState {
            span: 2000.,
            ..Default::default()
        };
        let area = Rect::from_min_size(Pos2::ZERO, vec2(1000., 60.));
        let mut rows = [json!({"start_ms":0,"end_ms":1000})];
        state.layout(&rows, area, 0);
        state.layout(&rows, area, 0);
        assert_eq!(state.boxes[0].1.right(), 500.);
        rows[0]["end_ms"] = json!(1360);
        state.layout(&rows, area, 0);
        assert_eq!(state.boxes[0].1.right(), 680.);
        let other = [json!({"start_ms":2600,"end_ms":4800})];
        state.layout(&other, area, 0);
        assert!(state.boxes.is_empty());
    }
    #[test]
    fn range_drag_works_in_reverse_and_quantizes() {
        assert_eq!(
            time_range(7, 1998, 301, 6000),
            Cue {
                index: 7,
                start: 300,
                end: 2000
            }
        );
        assert_eq!(
            time_range(7, 1998, 2003, 2000),
            Cue {
                index: 7,
                start: 1990,
                end: 2000
            }
        );
    }

    #[test]
    fn drag_preserves_length_and_nonempty_intervals() {
        let c = Cue {
            start: 500,
            end: 1500,
            index: 0,
        };
        assert_eq!(
            c.adjusted(Part::Body, -900., 2000),
            Cue {
                start: 0,
                end: 1000,
                index: 0
            }
        );
        assert_eq!(
            c.adjusted(Part::Body, 1600., 2000),
            Cue {
                start: 1000,
                end: 2000,
                index: 0
            }
        );
        assert_eq!(c.adjusted(Part::Start, 2000., 2000).start, 1490);
        assert_eq!(c.adjusted(Part::End, -3000., 2000).end, 510);
        assert_eq!(c.adjusted(Part::End, 38., 2000).end, 1540);
    }

    #[test]
    fn zoom_preserves_cursor_time_and_respects_limits() {
        let mut state = TimelineState {
            from: 8500.,
            span: 1000.,
            ..Default::default()
        };
        state.zoom(0.5, 0.75, 10000.);
        assert_eq!(state.from, 7750.);
        assert_eq!(state.from + state.span * 0.75, 9250.);
        state.zoom(0.01, 0.25, 10000.);
        assert_eq!(state.from, 0.);
        assert_eq!(state.span, 10000.);
        state.zoom(10000., 0.25, 10000.);
        assert_eq!(state.span, MIN_SPAN);
        let view = state.view(Rect::from_min_size(pos2(40., 50.), vec2(600., 120.)));
        assert_eq!(view.seek(view.x(2493), 10000), 2493);
    }

    #[test]
    fn cues_use_source_indices_across_layers_and_unsorted_input() {
        let mut state = TimelineState {
            from: 1000.,
            span: 3000.,
            ..Default::default()
        };
        let rows = [
            json!({"start_ms":1500,"end_ms":3100}),
            json!({"start_ms":200,"end_ms":300}),
            json!({"start_ms":1000,"end_ms":2000}),
            json!({"start_ms":4500,"end_ms":5000}),
        ];
        state.layout(&rows, Rect::from_min_size(Pos2::ZERO, vec2(600., 60.)), 2);
        assert_eq!(state.boxes.len(), 2);
        assert_eq!(state.hit(pos2(180., 10.)).unwrap().0.index, 2);
        assert_eq!(state.hit(pos2(180., 45.)).unwrap().0.index, 0);
        assert_eq!(state.hit(pos2(101., 45.)).unwrap().1, Part::Start);
        assert_eq!(state.hit(pos2(418., 45.)).unwrap().1, Part::End);
    }

    #[test]
    fn synthetic_pointer_commits_once_on_release() {
        let ctx = Context::default();
        let mut state = TimelineState::default();
        let rows = [json!({"id":1,"start_ms":500,"end_ms":1500,"segments":["Привет"]})];
        let range = std::cell::Cell::new(false);
        let mut frame = |events: Vec<Event>| {
            let mut action = None;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(640., 240.))),
                focused: true,
                modifiers: egui::Modifiers {
                    shift: range.get(),
                    ..Default::default()
                },
                events,
                ..Default::default()
            };
            let _output = ctx.run(input, |ctx| {
                CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        action = show(
                            ui,
                            vec2(600., 180.),
                            &rows,
                            0,
                            500,
                            3000,
                            &[0.2, 0.4, 1.],
                            &mut state,
                        )
                    });
            });
            action
        };
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let p = pos2(200., 144.);
        let q = pos2(260., 144.);
        assert_eq!(frame(vec![]), None);
        assert_eq!(frame(vec![Event::PointerMoved(p), button(p, true)]), None);
        assert_eq!(frame(vec![button(p, false)]), Some(Action::Select(0)));
        assert_eq!(frame(vec![button(p, true)]), None);
        assert_eq!(frame(vec![Event::PointerMoved(q)]), None);
        assert_eq!(
            frame(vec![button(q, false)]),
            Some(Action::Edit(0, 800, 1800))
        );
        assert_eq!(frame(vec![]), None);
        let p = pos2(302., 70.);
        assert_eq!(frame(vec![Event::PointerMoved(p), button(p, true)]), None);
        assert_eq!(frame(vec![button(p, false)]), Some(Action::Seek(1510)));
        range.set(true);
        let p = pos2(360., 88.);
        let q = pos2(140., 88.);
        assert_eq!(frame(vec![Event::PointerMoved(p), button(p, true)]), None);
        assert_eq!(frame(vec![Event::PointerMoved(q)]), None);
        assert_eq!(
            frame(vec![button(q, false)]),
            Some(Action::Edit(0, 700, 1800))
        );
    }
}
