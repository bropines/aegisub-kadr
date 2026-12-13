//! Interactive PlayRes overlay. The texture belongs to the video player.
//! Only simple, static geometry can be rewritten; libass owns the actual render.
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CursorIcon, FontId, Painter, PointerButton, Pos2, Rect,
    Sense, Stroke, StrokeKind, Vec2,
};
use serde_json::{json, Value};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

mod visual;

const ACCENT: Color32 = Color32::from_rgb(0x9e, 0xb4, 0xff);
const INK: Color32 = Color32::from_rgb(25, 26, 30);

#[derive(Default)]
pub struct CanvasState {
    // Deliberately no texture, decoded frame, document copy or glyph cache here.
    drag: Option<Box<Drag>>,
    visual: visual::Tools,
    // Zoom is expressed in physical display pixels per source pixel. 0 = Fit.
    source: Vec2,
    zoom: f32,
    offset: Vec2, // offset of image centre relative to viewport, in image fractions
    panning: bool,
}

impl CanvasState {
    /// Consume the current frame's transient ASS edit. Never publish this as a document edit.
    pub fn draft(&mut self) -> Option<Value> {
        self.visual.preview.take().map(|edit| *edit)
    }
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some() || self.visual.busy()
    }

    /// Call when the player reports original video dimensions. Preview frames
    /// can be downsampled during playback without affecting the camera.
    pub fn set_source_size(&mut self, w: u32, h: u32) {
        let size = if w == 0 || h == 0 {
            Vec2::ZERO
        } else {
            vec2(w as f32, h as f32)
        };
        if size != self.source {
            *self = Self {
                source: size,
                ..Default::default()
            };
        }
    }

    fn fit(&mut self) {
        self.zoom = 0.;
        self.offset = Vec2::ZERO;
        self.drag = None;
        self.visual.cancel();
        self.panning = false;
    }
}

#[derive(Clone, Copy)]
struct Viewport {
    outer: Rect,
    pixels: Vec2,
    ppp: f32,
}

impl Viewport {
    fn fit(self) -> f32 {
        (self.outer.size() / self.pixels).min_elem() * self.ppp
    }

    fn zoom(self, state: &CanvasState) -> f32 {
        if state.zoom > 0. {
            state.zoom
        } else {
            self.fit()
        }
    }

    fn frame(self, state: &CanvasState) -> Rect {
        let size = self.pixels * (self.zoom(state) / self.ppp);
        let mut origin = self.outer.center() - size * 0.5 + state.offset * size;
        // Align the first texel to a physical pixel edge. In particular at
        // 1:1, an odd-sized source in an even viewport must not blur.
        if state.zoom > 0. {
            origin = ((origin.to_vec2() * self.ppp).round() / self.ppp).to_pos2();
        }
        Rect::from_min_size(origin, size)
    }

    fn place(self, state: &mut CanvasState, offset: Vec2) {
        let size = self.pixels * (self.zoom(state) / self.ppp);
        // Keep the entire viewport covered on a zoomed axis. If an axis fits,
        // allow movement within its letterbox, but never crop the fitting axis.
        let limit = (size - self.outer.size()).abs() * 0.5;
        state.offset = offset.clamp(-limit, limit) / size;
    }

    fn zoom_at(self, state: &mut CanvasState, point: Pos2, factor: f32) {
        let old = self.frame(state);
        let anchor = old.clamp(point);
        let uv = (anchor - old.center()) / old.size();
        let wanted = self.zoom(state) * factor;
        let new = wanted.clamp((self.fit() * 0.2).min(0.1), self.fit().max(16.));
        state.zoom = new;
        self.place(
            state,
            anchor - self.outer.center() - uv * self.pixels * (new / self.ppp),
        );
    }

    fn interact(self, ui: &egui::Ui, state: &mut CanvasState, toolbar: Rect, palette: Rect) {
        let (pointer, middle, pressed, delta, wheel, reset, enabled) = ui.input(|i| {
            (
                i.pointer.hover_pos(),
                i.pointer.button_down(PointerButton::Middle),
                i.pointer.button_pressed(PointerButton::Middle),
                i.pointer.delta(),
                i.raw_scroll_delta.y,
                i.pointer.button_double_clicked(PointerButton::Primary),
                i.focused && !i.modifiers.command,
            )
        });
        if !enabled || !ui.is_enabled() {
            state.panning = false;
            return;
        }
        let hover = pointer.filter(|&pt| {
            ui.rect_contains_pointer(self.outer) && !toolbar.contains(pt) && !palette.contains(pt)
        });
        if hover.is_some() && reset {
            state.fit();
            return;
        }
        if state.drag.is_some() || state.visual.busy() {
            return;
        }
        if let Some(pt) = hover.filter(|_| wheel != 0. && !middle) {
            self.zoom_at(state, pt, (wheel / 210.).clamp(-1., 1.).exp());
        }
        if pressed {
            state.panning = hover.is_some();
        }
        if state.panning {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            if !pressed {
                let size = self.frame(state).size();
                self.place(state, state.offset * size + delta);
            }
        }
        if !middle {
            state.panning = false;
        }
        // A window resize or a change in DPI can shrink the available pan.
        if state.zoom > 0. {
            self.place(state, state.offset * self.frame(state).size());
        }
    }

    fn tools(
        self,
        ui: &mut egui::Ui,
        p: &Painter,
        parent: egui::Id,
        state: &mut CanvasState,
        bar: Rect,
    ) {
        if !bar.is_positive() {
            return;
        }
        let zoom = self.zoom(state);
        let percent = if zoom < 0.1 {
            format!("{:.1} %", 100. * zoom)
        } else {
            format!("{:.0} %", 100. * zoom)
        };
        p.rect_filled(bar, 7, Color32::from_rgba_unmultiplied(25, 26, 30, 237));
        p.rect_stroke(
            bar,
            7,
            (1., Color32::from_white_alpha(43)),
            StrokeKind::Inside,
        );
        let mut x = bar.left() + 3.;
        for (i, (width, text, hint)) in [
            (23., "−", "Уменьшить"),
            (
                53.,
                percent.as_str(),
                "Колесо меняет масштаб у курсора. Для панорамы удерживайте среднюю кнопку мыши.",
            ),
            (23., "+", "Увеличить"),
            (
                36.,
                "1:1",
                "Один пиксель видео на один физический пиксель экрана",
            ),
            (64., "Вписать", "Вписать в окно двойным щелчком по кадру"),
        ]
        .into_iter()
        .enumerate()
        {
            let r = Rect::from_min_size(pos2(x, bar.top() + 3.), vec2(width, 23.));
            x += width;
            let response = ui
                .interact(
                    r,
                    parent.with(("zoom", i)),
                    if i == 1 {
                        Sense::hover()
                    } else {
                        Sense::click()
                    },
                )
                .on_hover_text(hint);
            let active = (i == 3 && state.zoom == 1.) || (i == 4 && state.zoom == 0.);
            let mut fg = if active {
                ACCENT
            } else {
                Color32::from_gray(223)
            };
            if response.hovered() && i != 1 {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                p.rect_filled(r, 4, Color32::from_white_alpha(26));
                fg = Color32::WHITE;
            } else if active {
                p.rect_filled(r, 4, ACCENT.linear_multiply(0.14));
            }
            if i == 0 || i == 2 {
                let center = r.center();
                p.hline(center.x - 4.5..=center.x + 4.5, center.y, (1.4, fg));
                if i == 2 {
                    p.vline(center.x, center.y - 4.5..=center.y + 4.5, (1.4, fg));
                }
            } else {
                p.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    text,
                    FontId::proportional(12.),
                    fg,
                );
            }
            if response.clicked() {
                match i {
                    0 => self.zoom_at(state, self.outer.center(), 0.8),
                    2 => self.zoom_at(state, self.outer.center(), 1.25),
                    3 => {
                        state.zoom = 1.;
                        state.offset = Vec2::ZERO;
                    }
                    4 => state.fit(),
                    _ => {}
                }
                ui.ctx().request_repaint();
            }
        }
    }
}

fn empty(p: &Painter, outer: Rect) {
    if outer.width() < 145. || outer.height() < 48. {
        return;
    }
    let c = outer.center();
    let tall = outer.height() > 170.;
    let roomy = outer.height() >= 236. && outer.width() >= 325.;
    let title = if outer.width() >= 225. {
        "Перетащите видео сюда"
    } else {
        "Нет видео"
    };
    let ty = if tall {
        c.y + 3.
    } else if outer.height() > 126. {
        c.y + 23.
    } else {
        c.y
    };
    if outer.height() > 126. {
        let at = pos2(c.x, ty - if roomy { 55. } else { 40. });
        let panel = Rect::from_center_size(at, vec2(54., 35.));
        p.rect_filled(panel, 6, Color32::from_rgb(39, 44, 58));
        p.rect_stroke(
            panel,
            6,
            (1., Color32::from_rgb(83, 92, 118)),
            StrokeKind::Inside,
        );
        for x in [-20., 20.] {
            for y in [-9., 0., 9.] {
                p.rect_filled(
                    Rect::from_center_size(at + vec2(x, y), vec2(4., 4.)),
                    1,
                    INK,
                );
            }
        }
        p.add(egui::Shape::convex_polygon(
            vec![at + vec2(-4., -7.), at + vec2(-4., 7.), at + vec2(7., 0.)],
            ACCENT,
            Stroke::NONE,
        ));
        if roomy {
            for dx in [-1., 1.] {
                for dy in [-1., 1.] {
                    let corner = at + vec2(38. * dx, 28. * dy);
                    p.add(egui::Shape::line(
                        vec![
                            corner - vec2(dx * 10., 0.),
                            corner,
                            corner - vec2(0., dy * 10.),
                        ],
                        Stroke::new(1.5_f32, Color32::from_rgb(82, 93, 124)),
                    ));
                }
            }
        }
    }
    p.text(
        pos2(c.x, ty),
        Align2::CENTER_CENTER,
        title,
        FontId::proportional(if roomy { 17. } else { 14. }),
        Color32::from_rgb(211, 215, 226),
    );
}

/// Overlay on an already allocated canvas. Do not advance the parent cursor:
/// ui.put() would move the next row back into the middle of the player.
pub fn open_video_button(ui: &mut egui::Ui, rect: Rect) -> bool {
    let response = ui
        .interact(rect, ui.id().with("canvas-open-video"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let p = ui.painter_at(rect);
    let fill = if response.is_pointer_button_down_on() {
        Color32::from_rgb(131, 156, 235)
    } else if response.hovered() {
        Color32::from_rgb(181, 199, 255)
    } else {
        ACCENT
    };
    p.rect_filled(rect, 7, fill);
    if response.has_focus() {
        p.rect_stroke(rect.shrink(2.), 6, (1., INK), StrokeKind::Inside);
    }
    let text = p.layout_no_wrap("Открыть видео".into(), FontId::proportional(14.), INK);
    let icon = rect.width() > text.size().x + 40.;
    let t = rect.center() - text.size() * 0.5 + vec2(if icon { 12. } else { 0. }, 0.);
    if icon {
        let c = pos2(t.x - 16., rect.center().y);
        let mut path = Vec::new();
        for (x, y) in [
            (-7., 6.),
            (-7., -6.),
            (-2., -6.),
            (0., -4.),
            (6., -4.),
            (6., -1.),
            (-4., -1.),
            (-7., 6.),
            (5., 6.),
            (8., -1.),
            (6., -1.),
        ] {
            path.push(c + vec2(x, y));
        }
        p.add(egui::Shape::line(path, Stroke::new(1.4_f32, INK)));
    }
    p.galley(t, text, INK);
    response.clicked()
}

#[derive(Clone, Copy)]
struct Drag {
    key: u64,
    frame: Rect,
    origin: Pos2,
    handle: [i8; 2], // 0,0 for movement; -1/+1 for the near/far edge
}

struct Label {
    plain: String,
    font: f32,
    block: Option<Vec2>,
    anchor: Vec2, // fraction of the box at which ASS positions the line
    position: Vec2,
    scale: Vec2,
    // Byte offsets into the original ASS, including the backslash.
    tags: [Option<Range<usize>>; 3],
}

fn number(v: &Value) -> Option<f32> {
    let n = if let Some(s) = v.as_str() {
        s.trim().parse().ok()?
    } else {
        v.as_f64()? as f32
    };
    n.is_finite().then_some(n)
}

fn bounded(s: &str, min: f32, max: f32) -> Option<f32> {
    let n = s.trim().parse::<f32>().ok()?;
    (min..=max).contains(&n).then_some(n)
}

fn block_size(path: &str) -> Option<Vec2> {
    let mut parts = path.split_whitespace();
    let mut next = || parts.next();
    if next()? != "m" || next()? != "0" || next()? != "0" || next()? != "l" {
        return None;
    }
    let w = next()?;
    if next()? != "0" || next()? != w {
        return None;
    }
    let h = next()?;
    if next()? != "0" || next()? != h || next().is_some() {
        return None;
    }
    Some(vec2(bounded(w, 1., 65535.)?, bounded(h, 1., 65535.)?))
}

impl Label {
    fn parse(line: &Value, res: Vec2) -> Option<Self> {
        let text = line["text"].as_str()?;
        if text.is_empty()
            || text.len() > 16384
            || text.contains(['\r', '\n', '\0'])
            || line["effect"]
                .as_str()
                .is_some_and(|s| !s.trim().is_empty())
        {
            return None;
        }
        let style = &line["style_data"];
        let attribute = |key: &str, fallback| number(&style[key]).unwrap_or(fallback);
        let margin = |event: &str, style_key: &str, default| {
            number(&line[event])
                .filter(|n| *n > 0.)
                .unwrap_or_else(|| attribute(style_key, default))
        };
        let mut align = attribute("Alignment", 2.) as u8;
        let mut font = attribute("Fontsize", res.y / 18.);
        let mut scale = vec2(attribute("ScaleX", 100.), attribute("ScaleY", 100.));
        let mut angle = attribute("Angle", 0.);
        let mut tags = [None, None, None];
        let mut pos = None;
        let mut plain = String::new();
        let mut rest = text;
        let is_block = text.starts_with("{KadrBlock}");
        let mut drawing = false;
        while let Some((before, tail)) = rest.split_once('{') {
            if before.contains('}') {
                return None;
            }
            plain.push_str(before);
            let start = text.len() - tail.len();
            let (body, next) = tail.split_once('}')?;
            if body.contains('{') {
                return None;
            }
            rest = next;
            for (i, _) in body.match_indices('\\') {
                let raw = body[i + 1..].split('\\').next()?.trim_end();
                let leading = plain.is_empty();
                let slot = if let Some(value) = raw.strip_prefix("pos") {
                    let (x, y) = value
                        .trim()
                        .strip_prefix('(')?
                        .strip_suffix(')')?
                        .split_once(',')?;
                    pos = Some(vec2(bounded(x, -1e6, 1e6)?, bounded(y, -1e6, 1e6)?));
                    0
                } else if let Some(value) = raw.strip_prefix("fscx") {
                    scale.x = bounded(value, 0.1, 65535.)?;
                    1
                } else if let Some(value) = raw.strip_prefix("fscy") {
                    scale.y = bounded(value, 0.1, 65535.)?;
                    2
                } else {
                    if let Some(value) = raw.strip_prefix("an") {
                        if !leading {
                            return None;
                        }
                        align = value.trim().parse().ok()?;
                    } else if let Some(value) = raw.strip_prefix("fs") {
                        if !leading || value.starts_with(['+', '-']) {
                            return None;
                        }
                        font = bounded(value, 1., 65535.)?;
                    } else if let Some(value) =
                        raw.strip_prefix("frz").or_else(|| raw.strip_prefix("fr"))
                    {
                        if !leading {
                            return None;
                        }
                        angle = value.trim().parse().ok()?;
                    } else if raw == "p1" && is_block && leading {
                        drawing = true;
                    } else if raw == "p0" && is_block && drawing && rest.is_empty() {
                        drawing = false;
                    } else if raw.starts_with('p')
                        || raw.starts_with('r')
                        || raw.starts_with('t')
                        || raw.starts_with("move")
                        || raw.starts_with("org")
                        || raw.starts_with("clip")
                        || raw.starts_with("iclip")
                        || raw.starts_with("fax")
                        || raw.starts_with("fay")
                        || (raw.starts_with('a') && !raw.starts_with("alpha"))
                    {
                        return None;
                    }
                    continue;
                };
                if !leading || tags[slot].is_some() {
                    return None;
                }
                tags[slot] = Some(start + i..start + i + 1 + raw.len());
            }
        }
        if rest.contains('}')
            || drawing
            || angle != 0.
            || !(1..=9).contains(&align)
            || !(1.0..=65535.).contains(&font)
            || scale.min_elem() < 0.1
            || scale.max_elem() > 65535.
        {
            return None;
        }
        plain.push_str(rest);
        if plain.trim().is_empty() {
            return None;
        }
        let block = if is_block {
            if !text.contains(r"\p1}") || !text.ends_with(r"{\p0}") || align != 7 {
                return None;
            }
            Some(block_size(&plain)?)
        } else {
            None
        };
        plain = plain
            .replace(r"\N", "\n")
            .replace(r"\n", "\n")
            .replace(r"\h", " ");
        if plain.chars().count() > 512 || plain.lines().count() > 12 {
            return None;
        }
        let anchor = vec2(
            f32::from((align - 1) % 3) * 0.5,
            1. - f32::from((align - 1) / 3) * 0.5,
        );
        let mv = margin("margin_v", "MarginV", res.y * 0.045);
        let position = pos.unwrap_or_else(|| {
            vec2(
                if anchor.x == 0. {
                    margin("margin_l", "MarginL", res.x * 0.03)
                } else if anchor.x == 1. {
                    res.x - margin("margin_r", "MarginR", res.x * 0.03)
                } else {
                    res.x * 0.5
                },
                if anchor.y == 0. {
                    mv
                } else if anchor.y == 1. {
                    res.y - mv
                } else {
                    res.y * 0.5
                },
            )
        });
        Some(Self {
            plain,
            font,
            block,
            anchor,
            position,
            scale,
            tags,
        })
    }

    fn edited(&self, original: &str, pos: Vec2, scale: Vec2) -> Option<String> {
        fn num(n: f32) -> String {
            ((n * 100.).round() / 100.).to_string()
        }
        let mut edits = Vec::new();
        let mut extra = String::new();
        let mut put = |idx: usize, tag: String| {
            if let Some(range) = &self.tags[idx] {
                edits.push((range.clone(), tag));
            } else {
                extra.push_str(&tag)
            }
        };
        if (pos - self.position).abs().max_elem() >= 0.005 {
            put(0, format!(r"\pos({},{})", num(pos.x), num(pos.y)));
        }
        for axis in 0..2 {
            if (scale[axis] - self.scale[axis]).abs() >= 0.005 {
                put(
                    axis + 1,
                    format!(r"\fsc{}{}", ["x", "y"][axis], num(scale[axis])),
                );
            }
        }
        if edits.is_empty() && extra.is_empty() {
            return None;
        }
        let mut text = original.to_owned();
        edits.sort_unstable_by_key(|e| std::cmp::Reverse(e.0.start));
        for (span, tag) in edits {
            text.replace_range(span, &tag);
        }
        if !extra.is_empty() {
            let marker = ["{KadrLayout}", "{KadrBlock}"]
                .iter()
                .find(|m| text.starts_with(**m))
                .map_or(0, |m| m.len());
            if text[marker..].starts_with(r"{\") {
                text.insert_str(marker + 1, &extra);
            } else {
                text.insert_str(marker, &format!("{{{extra}}}"));
            }
        }
        (original != text).then_some(text)
    }
}

fn handles(rect: Rect) -> impl Iterator<Item = ([i8; 2], Pos2)> {
    // Keep a useful body hit target on small captions.
    [
        [-1, -1],
        [1, -1],
        [1, 1],
        [-1, 1],
        [0, -1],
        [0, 1],
        [-1, 0],
        [1, 0],
    ]
    .into_iter()
    .filter(move |&[x, y]| {
        (x != 0 || rect.width() > 48.)
            && (y != 0 || rect.height() > 34.)
            && (rect.size().min_elem() > 15. || [x, y] == [1, 1])
    })
    .map(move |d| {
        (
            d,
            rect.center() + vec2(f32::from(d[0]), f32::from(d[1])) * rect.size() * 0.5,
        )
    })
}

fn hit(rect: Rect, point: Pos2) -> [i8; 2] {
    if rect.size().min_elem() <= 15. && point.distance(rect.center()) < 4. {
        return [0, 0];
    }
    handles(rect)
        .find(|(_, p)| p.distance(point) <= 7.)
        .map_or([0, 0], |(h, _)| h)
}

fn cursor(h: [i8; 2]) -> CursorIcon {
    match h {
        [0, 0] => CursorIcon::Move,
        [0, _] => CursorIcon::ResizeVertical,
        [_, 0] => CursorIcon::ResizeHorizontal,
        [a, b] if a == b => CursorIcon::ResizeNwSe,
        _ => CursorIcon::ResizeNeSw,
    }
}

impl Drag {
    fn apply(self, old: Rect, point: Pos2, scale: Vec2, mods: egui::Modifiers) -> Rect {
        let mut delta = point - self.origin;
        if delta.length_sq() < 4. {
            return old;
        }
        let mut next = old;
        let middle = self.frame.center();
        if self.handle == [0, 0] {
            if mods.shift {
                if delta.x.abs() > delta.y.abs() {
                    delta.y = 0.;
                } else {
                    delta.x = 0.;
                }
            }
            for i in 0..2 {
                let mut d = delta[i];
                let adjustment = middle[i] - old.center()[i] - d;
                if !mods.alt && d.abs() > 0.05 && adjustment.abs() < 6. {
                    d += adjustment;
                }
                next.min[i] += d;
                next.max[i] += d;
            }
        } else {
            let mut factor = Vec2::splat(1.);
            let mut low = Vec2::ZERO;
            let mut high = Vec2::ZERO;
            for i in 0..2 {
                let base = old.size()[i];
                low[i] = (4. / base).min(1.).max(0.1 / scale[i]);
                let available = if self.handle[i] < 0 {
                    old.max[i] - self.frame.min[i]
                } else {
                    self.frame.max[i] - old.min[i]
                };
                high[i] = (available / base).clamp(low[i], 65535. / scale[i]);
                factor[i] =
                    (1. + delta[i] * f32::from(self.handle[i]) / base).clamp(low[i], high[i]);
            }
            if mods.shift
                && self.handle[0] != 0
                && self.handle[1] != 0
                && low.max_elem() <= high.min_elem()
            {
                let axis = usize::from(delta.y.abs() > delta.x.abs());
                factor = Vec2::splat(factor[axis].clamp(low.max_elem(), high.min_elem()));
            }
            for i in 0..2 {
                let len = old.size()[i] * factor[i];
                if self.handle[i] < 0 {
                    next.min[i] = old.max[i] - len;
                }
                if self.handle[i] > 0 {
                    next.max[i] = old.min[i] + len;
                }
            }
        }
        next
    }
}

fn badge(p: &Painter, frame: Rect, avoid: Rect, message: &str) {
    let text = p.layout_no_wrap(message.into(), FontId::proportional(12.), Color32::WHITE);
    let sz = text.size() + vec2(18., 10.);
    if sz.x + 12. > frame.width() || sz.y * 2. > frame.height() {
        return;
    }
    let mut bounds = Rect::from_min_size(frame.min + Vec2::splat(8.), sz);
    if avoid.is_positive()
        && avoid.top() < frame.top() + 90.
        && avoid.bottom() < frame.center().y
        && bounds.intersects(avoid.expand(8.))
    {
        bounds = bounds.translate(vec2(0., avoid.bottom() + 6. - bounds.top()));
    }
    if bounds.intersects(avoid.expand(8.)) || sz.x + 232. > frame.width() {
        bounds = bounds.translate(vec2(0., frame.bottom() - 8. - bounds.bottom()));
    }
    p.rect_filled(bounds, 5, Color32::from_black_alpha(205));
    p.galley(bounds.min + vec2(9., 5.), text, Color32::WHITE);
}

fn draw_box(p: &Painter, r: Rect, hover: Option<[i8; 2]>) {
    p.rect_stroke(
        r,
        1,
        Stroke::new(3.0_f32, Color32::from_black_alpha(165)),
        StrokeKind::Middle,
    );
    p.rect_stroke(r, 1, Stroke::new(1.25_f32, ACCENT), StrokeKind::Middle);
    for (direction, pt) in handles(r) {
        let hovered = hover == Some(direction);
        let b = Rect::from_center_size(pt, Vec2::splat(if hovered { 10. } else { 7. }));
        p.rect_filled(b, 1, if hovered { Color32::WHITE } else { ACCENT });
        p.rect_stroke(b, 1, (1., INK), StrokeKind::Outside);
    }
}

// Rescale the existing glyph vertices rather than asking the atlas for a new
// font size on each pointer movement. The result is a ghost, not a libass render.
fn ghost(p: &Painter, rect: Rect, source: &egui::Galley, ax: f32) {
    let mut galley = source.clone();
    let size = source.size();
    let scale = rect.size() / size;
    let adjust = |b: Rect, x: f32| {
        Rect::from_min_max(
            ((b.min.to_vec2() + vec2(x, 0.)) * scale).to_pos2(),
            ((b.max.to_vec2() + vec2(x, 0.)) * scale).to_pos2(),
        )
    };
    galley.mesh_bounds = Rect::NOTHING;
    for row in &mut galley.rows {
        let x = (size.x - row.rect.width()) * ax;
        let mesh = &mut row.visuals;
        for v in &mut mesh.mesh.vertices {
            v.pos = ((v.pos.to_vec2() + vec2(x, 0.)) * scale).to_pos2();
        }
        mesh.mesh_bounds = adjust(mesh.mesh_bounds, x);
        galley.mesh_bounds = galley.mesh_bounds.union(mesh.mesh_bounds);
    }
    galley.rect = adjust(galley.rect, 0.);
    p.galley(rect.min, galley.into(), Color32::WHITE);
}

/// Same fallback rules as Aegisub AssFile::GetResolution for missing axes.
pub fn play_res(doc: &Value) -> [f32; 2] {
    let axis = |key: &str, tag: &str| {
        number(&doc[key])
            .or_else(|| number(&doc["script_info"][tag]))
            .filter(|&v| (1.0..=65535.).contains(&v))
            .unwrap_or_default() as u32
    };
    let (w, h) = match (
        axis("play_res_x", "PlayResX"),
        axis("play_res_y", "PlayResY"),
    ) {
        (0, 0) => (384, 288),
        (0, 1024) | (1280, 0) => (1280, 1024),
        (0, h) => (h * 4 / 3, h),
        (w, 0) => (w, w * 3 / 4),
        pair => pair,
    };
    [w.clamp(1, 65535) as f32, h.clamp(1, 65535) as f32]
}

pub fn show(
    ui: &mut egui::Ui,
    size: Vec2,
    texture: Option<&egui::TextureHandle>,
    line: &Value,
    res: [f32; 2],
    active: bool,
    state: &mut CanvasState,
) -> Option<Value> {
    state.visual.preview = None;
    let (outer, area) = ui.allocate_exact_size(size.max(Vec2::ZERO), Sense::hover());
    let p = ui.painter_at(outer);
    p.rect_filled(outer, 6, INK);
    if outer.size().min_elem() < 1. {
        state.drag = None;
        return None;
    }
    let Some(texture) = texture else {
        state.fit();
        empty(&p, outer);
        return None;
    };
    let pixels = if state.source.min_elem() > 0. {
        state.source
    } else {
        texture.size_vec2()
    };
    if pixels.min_elem() <= 0. {
        return None;
    }
    let view = Viewport {
        outer,
        pixels,
        ppp: ui.ctx().pixels_per_point(),
    };
    let bar = if outer.width() >= 225. && outer.height() >= 85. {
        Rect::from_min_size(outer.right_top() + vec2(-215., 10.), vec2(205., 29.))
    } else {
        Rect::NOTHING
    };
    let picking = crate::eyedropper::active(ui.ctx());
    let editable = active && ui.is_enabled() && line["id"].as_u64().is_some_and(|id| id > 0);
    let palette = if editable {
        visual::palette(outer)
    } else {
        Rect::NOTHING
    };
    if !picking {
        view.interact(ui, state, bar, state.visual.controls_area(palette));
    }
    let frame = view.frame(state);
    p.image(
        texture.id(),
        frame,
        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
        Color32::WHITE,
    );
    if picking {
        state.drag = None;
        state.visual.cancel();
        crate::eyedropper::overlay(ui, outer, frame);
        return None;
    }
    let edit = if editable && !state.panning && palette.is_positive() && !state.visual.basic() {
        state.drag = None;
        state
            .visual
            .overlay(ui, &area, frame, line, res, [bar, palette], pixels.y)
    } else if editable && !state.panning {
        overlay(ui, &area, frame, line, res, state, [bar, palette])
    } else {
        state.drag = None;
        None
    };
    if !editable && !state.panning && area.hovered() {
        let reason = line["inactive_reason"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                if line["id"].as_u64().is_none() {
                    "Выберите реплику в таблице"
                } else if line["comment"] == true {
                    "Комментарий не выводится на видео"
                } else if !ui.is_enabled() {
                    "Дождитесь окончания операции"
                } else {
                    "Остановите видео и выберите нужную реплику"
                }
            });
        badge(&p, outer, bar, reason);
    }
    if !editable || state.panning {
        state.visual.cancel();
    }
    state.visual.paint(ui, &p, area.id, palette);
    view.tools(ui, &p, area.id, state, bar);
    edit
}

fn overlay(
    ui: &mut egui::Ui,
    area: &egui::Response,
    frame: Rect,
    line: &Value,
    res: [f32; 2],
    state: &mut CanvasState,
    toolbar: [Rect; 2],
) -> Option<Value> {
    let prev = state.drag.take().map(|d| *d);
    if line["comment"] == true || frame.size().min_elem() < 30. {
        return None;
    }
    let visible = frame.intersect(area.rect).intersect(ui.clip_rect());
    if !visible.is_positive() {
        return None;
    }
    let p = ui.painter_at(visible);
    let id = line["id"].as_u64().filter(|n| *n > 0)?;
    let raw = line["text"].as_str()?;
    let res = Vec2::from(res);
    if !res.is_finite() || res.min_elem() < 1. || res.max_elem() > 65535. {
        return None;
    }
    let Some(label) = Label::parse(line, res) else {
        return state
            .visual
            .overlay(ui, area, frame, line, res.into(), toolbar, state.source.y);
    };
    state.visual.cancel();
    let ratio = frame.size() / res;
    let galley = label.block.is_none().then(|| {
        p.layout_no_wrap(
            label.plain.clone(),
            FontId::proportional(24.),
            Color32::WHITE,
        )
    });
    let unscaled = match (&galley, label.block) {
        (_, Some(size)) => size,
        (Some(text), _) if text.size().min_elem() > 0. => {
            text.size() * (label.font / text.rows.first()?.rect.height().max(1.))
        }
        _ => return None,
    };
    let sz = unscaled * label.scale * ratio * 0.01;
    if !sz.is_finite() || sz.min_elem() < 0.01 {
        return None;
    }
    let original = Rect::from_min_size(frame.min + label.position * ratio - sz * label.anchor, sz);
    let target = area.rect.intersect(ui.clip_rect());
    if !target.is_positive() {
        return None;
    }
    let response = ui.interact(
        target,
        area.id.with(("transform", id)),
        if ui.input(|i| i.modifiers.command) {
            Sense::click_and_drag()
        } else {
            Sense::drag()
        },
    );
    let mut hash = DefaultHasher::new();
    (id, raw).hash(&mut hash);
    for n in [res.x, res.y, original.min.x, original.min.y, sz.x, sz.y] {
        n.to_bits().hash(&mut hash);
    }
    let key = hash.finish();
    let (pointer, press, down, released, cancel, mods) = ui.input(|i| {
        (
            i.pointer.interact_pos(),
            i.pointer.press_origin(),
            i.pointer.primary_down(),
            i.pointer.primary_released(),
            i.key_pressed(egui::Key::Escape) || !i.focused,
            i.modifiers,
        )
    });
    if !cancel && mods.command && response.clicked_by(PointerButton::Primary) {
        if let Some(pt) =
            pointer.filter(|pt| target.contains(*pt) && !toolbar.iter().any(|r| r.contains(*pt)))
        {
            let pos = (pt - frame.min) / ratio;
            return label
                .edited(raw, pos, label.scale)
                .map(|text| json!({"id":id,"text":text,"raw":true}));
        }
    }
    let mut dragging = prev.filter(|d| d.key == key && d.frame == frame);
    if response.drag_started_by(PointerButton::Primary) {
        if let Some(origin) =
            press.filter(|pt| target.contains(*pt) && !toolbar.iter().any(|r| r.contains(*pt)))
        {
            dragging = Some(Drag {
                key,
                frame,
                origin,
                handle: hit(original, origin),
            });
        }
    }
    if cancel || (!down && !released) {
        dragging = None;
    }
    let drag = dragging.zip(pointer);
    let hover = drag.map(|(d, _)| d.handle).or_else(|| {
        response
            .hover_pos()
            .filter(|pos| !toolbar.iter().any(|r| r.contains(*pos)))
            .map(|pos| hit(original, pos))
    });
    if let Some(handle) = hover {
        ui.ctx().set_cursor_icon(cursor(handle));
    }
    let mut output = None;
    let mut bounds = original;
    if let Some((d, point)) = drag {
        bounds = d.apply(
            original,
            if d.handle == [0, 0] {
                point
            } else {
                visible.clamp(point)
            },
            label.scale,
            mods,
        );
        if down {
            state.drag = Some(Box::new(d));
        }
        if bounds != original {
            let position = bounds.min - frame.min;
            let position = (position + bounds.size() * label.anchor) / ratio;
            let scale = label.scale * (bounds.size() / original.size());
            if let Some(text) = label.edited(raw, position, scale) {
                let edit = json!({"id":id,"text":text,"raw":true});
                if released && response.drag_stopped_by(PointerButton::Primary) {
                    output = Some(edit);
                } else if down {
                    state.visual.preview = Some(Box::new(edit));
                }
            }
            for axis in 0..2 {
                let mut a = frame.min;
                let mut b = frame.max;
                a[axis] = frame.center()[axis];
                b[axis] = a[axis];
                let color = if (bounds.center()[axis] - a[axis]).abs() < 0.5 {
                    ACCENT
                } else {
                    Color32::from_white_alpha(85)
                };
                p.line_segment([a, b], (1., color));
            }
            if line["live_preview"] != true {
                p.rect_filled(bounds, 1, Color32::from_black_alpha(155));
                if let Some(g) = &galley {
                    ghost(&p, bounds, g, label.anchor.x);
                }
            }
            badge(
                &p,
                visible,
                bounds,
                &format!(
                    "X {:.0}    Y {:.0}    ·    {:.1}% × {:.1}%",
                    position.x, position.y, scale.x, scale.y
                ),
            );
        }
    } else if !visible.intersects(bounds) {
        badge(
            &p,
            visible,
            toolbar[1],
            &format!(
                "За кадром   X {:.1}   Y {:.1}",
                label.position.x, label.position.y
            ),
        );
    } else if hover.is_some() {
        badge(
            &p,
            visible,
            bounds.union(toolbar[1]),
            if hover == Some([0, 0]) {
                "Тяните кадр   ·   Ctrl + клик — поставить сюда"
            } else {
                "Shift — пропорции   ·   Alt — без привязки"
            },
        );
    }
    if !visible.intersects(bounds) {
        let at = visual::motion::proxy(bounds.center(), visible, toolbar);
        p.circle(at, 6., ACCENT, (1., INK));
    }
    draw_box(&p, bounds, hover);
    output
}

#[cfg(test)]
mod tests {
    #[test]
    fn open_button_does_not_move_player_controls_into_the_canvas() {
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let (player, _) = ui.allocate_exact_size(vec2(640., 360.), Sense::hover());
                let before = ui.cursor().min;
                let button =
                    Rect::from_center_size(player.center() + vec2(0., 51.), vec2(154., 36.));
                assert!(!open_video_button(ui, button));
                assert_eq!(before, ui.cursor().min);
                assert!(ui.cursor().top() >= player.bottom());
            });
        });
    }
    use super::*;
    use egui::{Event, Modifiers};
    #[test]
    fn one_to_one_uses_native_pixels_and_aligns_odd_sources() {
        for ppp in [1., 1.25, 1.5, 2., 2.25] {
            let mut s = CanvasState::default();
            s.set_source_size(1921, 1081);
            s.zoom = 1.;
            s.set_source_size(1921, 1081);
            let v = Viewport {
                outer: Rect::from_min_size(pos2(13.23, 7.77), vec2(790., 413.)),
                pixels: s.source,
                ppp,
            };
            let frame = v.frame(&s);
            assert!((frame.size() * ppp - s.source).abs().max_elem() < 0.001);
            let pt = frame.min.to_vec2() * ppp;
            assert!((pt - pt.round()).abs().max_elem() < 0.001);
            s.set_source_size(1920, 1080);
            assert_eq!(s.zoom, 0.);
        }
    }

    #[test]
    fn zoom_preserves_cursor_and_pan_cannot_lose_video() {
        let mut s = CanvasState::default();
        let v = Viewport {
            outer: Rect::from_min_size(pos2(50., 20.), vec2(800., 450.)),
            pixels: vec2(1920., 1080.),
            ppp: 1.5,
        };
        let before = v.frame(&s);
        let cursor = pos2(350., 340.);
        let uv = (cursor - before.min) / before.size();
        v.zoom_at(&mut s, cursor, 1.8);
        let after = v.frame(&s);
        assert!(cursor.distance(after.min + uv * after.size()) < 0.6);
        v.place(&mut s, vec2(1e6, -1e6));
        let panned = v.frame(&s);
        assert!(panned.expand(0.5).contains_rect(v.outer));
        s.fit();
        assert_eq!(v.frame(&s), before);
    }

    #[test]
    fn move_can_leave_frame_but_resize_is_bounded() {
        let frame = Rect::from_min_size(pos2(30., 25.), vec2(450., 300.));
        let old = Rect::from_min_size(pos2(160., 40.), vec2(120., 70.));
        for handle in [[0, 0], [-1, -1], [1, 1], [0, 1], [1, 0]] {
            let d = Drag {
                key: 0,
                frame,
                origin: old.center(),
                handle,
            };
            for corner in [pos2(-1e5, -1e5), pos2(1e5, 1e5), pos2(-1e5, 1e5)] {
                let b = d.apply(old, corner, Vec2::splat(100.), Modifiers::NONE);
                if handle == [0, 0] {
                    assert!(!frame.intersects(b));
                } else {
                    assert!(frame.expand(0.01).contains_rect(b));
                }
            }
        }
    }

    #[test]
    fn physical_zoom_and_middle_pan_edit_with_the_same_transform() {
        let ctx = egui::Context::default();
        let texture = ctx.load_texture(
            "reduced",
            egui::ColorImage::new([32, 18], INK),
            Default::default(),
        );
        let mut s = CanvasState::default();
        s.set_source_size(1280, 720);
        let tick = |s: &mut CanvasState, events: Vec<Event>| {
            let mut answer = None;
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(480., 270.))),
                events,
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(2.);
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let line = json!({"id":4,"text":r"{\an5\pos(640,360)\fs48}Кадр"});
                        answer = show(
                            ui,
                            vec2(480., 270.),
                            Some(&texture),
                            &line,
                            [1280., 720.],
                            true,
                            s,
                        );
                    });
            });
            answer
        };
        let button = |pos, button, pressed| Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let left = PointerButton::Primary;
        let middle = PointerButton::Middle;
        tick(&mut s, vec![]);
        let ratio = pos2(386., 24.);
        tick(
            &mut s,
            vec![Event::PointerMoved(ratio), button(ratio, left, true)],
        );
        tick(&mut s, vec![button(ratio, left, false)]);
        assert_eq!(s.zoom, 1.);
        let center = pos2(240., 135.);
        let start = pos2(260., 145.);
        tick(
            &mut s,
            vec![Event::PointerMoved(center), button(center, middle, true)],
        );
        tick(&mut s, vec![Event::PointerMoved(start)]);
        tick(&mut s, vec![button(start, middle, false)]);
        assert!(s.offset.x > 0.);
        tick(&mut s, vec![button(start, left, true)]);
        let end = pos2(270., 160.);
        tick(&mut s, vec![Event::PointerMoved(end)]);
        let edit = tick(&mut s, vec![button(end, left, false)]);
        assert_eq!(
            edit,
            Some(json!({"id":4,"text":r"{\an5\pos(660,390)\fs48}Кадр","raw":true}))
        );
        let point = pos2(180., 220.);
        tick(
            &mut s,
            vec![
                Event::PointerMoved(point),
                Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0., 60.),
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        assert!(s.zoom > 1.);
        for _ in 0..2 {
            tick(&mut s, vec![button(point, left, true)]);
            tick(&mut s, vec![button(point, left, false)]);
        }
        assert_eq!(s.zoom, 0.);
        assert_eq!(s.offset, Vec2::ZERO);
    }
    #[test]
    fn block_resize_preserves_path_and_style() {
        let raw = r"{KadrBlock}{\an7\pos(10,30)\bord0\shad0\fscx100\fscy100\frz0\1c&H33CCAA&\alpha&H80&\p1}m 0 0 l 180 0 180 35 0 35{\p0}";
        let l = label(raw).unwrap();
        assert_eq!(l.block, Some(vec2(180., 35.)));
        let resized = l.edited(raw, l.position, vec2(125., 100.)).unwrap();
        assert_eq!(resized, raw.replace("fscx100", "fscx125"));
        assert_eq!(label(&resized).unwrap().scale, vec2(125., 100.));
        assert!(label(&raw.replace("180 35", "200 35")).is_none());
    }

    #[test]
    fn click_center_of_tiny_caption_moves_it() {
        let rect = Rect::from_center_size(pos2(40., 44.), vec2(2., 6.));
        assert_eq!(hit(rect, rect.center()), [0, 0]);
        assert_eq!(hit(rect, rect.max + Vec2::splat(4.)), [1, 1]);
    }

    fn label(text: &str) -> Option<Label> {
        Label::parse(&json!({"id":1,"text":text}), vec2(1280., 720.))
    }

    #[test]
    fn keeps_markup_and_rewrites_only_static_geometry() {
        let src = r"{KadrLayout}{\an5\pos(26.5,118)\fscx90\fscy100\frz0}{\i1}風\NЁж{\i0}";
        let l = label(src).unwrap();
        assert_eq!(l.plain, "風\nЁж");
        assert_eq!(l.edited(src, l.position, l.scale), None);
        assert_eq!(
            l.edited(src, vec2(120., 40.), vec2(90., 75.)).unwrap(),
            r"{KadrLayout}{\an5\pos(120,40)\fscx90\fscy75\frz0}{\i1}風\NЁж{\i0}"
        );
        let text = r"Пример{\b1} текста";
        assert_eq!(
            label(text)
                .unwrap()
                .edited(text, vec2(16., 32.), Vec2::splat(100.))
                .unwrap(),
            r"{\pos(16,32)}Пример{\b1} текста"
        );
    }

    #[test]
    fn protects_animated_rotated_and_ambiguous_lines() {
        for raw in [
            r"{\move(0,0,90,90)}X",
            r"{\t(0,100,\fscx250)}X",
            r"{\pos(1,2)\pos(2,1)}X",
            r"{\clip(1,2,3,4)}X",
            r"{\pos(1,x)}X",
            r"{\frz20}X",
            r"{\p1}m 0 0 l 1 1",
            r"X{\fscy100}Y",
            r"{\an0}X",
            r"X{bad",
            r"A{\rOther}B",
        ] {
            assert!(label(raw).is_none(), "{raw}");
        }
    }

    #[test]

    fn uses_event_and_style_margins() {
        let v = json!({"text":"test","margin_l":"44","margin_v":"0","style_data":{"Alignment":"7","MarginV":"15","Fontsize":"32","ScaleX":"85"}});
        let l = Label::parse(&v, vec2(1920., 1080.)).unwrap();
        assert_eq!(l.position, vec2(44., 15.));
        assert_eq!(l.anchor, Vec2::ZERO);
        assert_eq!(l.font, 32.);
        assert_eq!(l.scale.x, 85.);
    }

    #[test]
    fn snap_and_aspect_lock() {
        let old = Rect::from_center_size(pos2(80., 50.), vec2(80., 40.));
        let mut d = Drag {
            key: 0,
            frame: Rect::from_min_size(Pos2::ZERO, vec2(200., 120.)),
            origin: old.center(),
            handle: [0, 0],
        };
        let p = pos2(96., 63.);
        let scale = Vec2::splat(100.);
        assert_eq!(
            d.apply(old, p, scale, Modifiers::NONE).center(),
            d.frame.center()
        );
        assert_eq!(d.apply(old, p, scale, Modifiers::ALT).center(), p);
        d.handle = [1, 1];
        let result = d.apply(old, d.origin + vec2(20., 3.), scale, Modifiers::SHIFT);
        assert_eq!(result.min, old.min);
        assert_eq!(result.size(), vec2(100., 50.));
    }

    #[test]
    fn drag_commits_once_in_playres_and_click_does_nothing() {
        let ctx = egui::Context::default();
        let texture = ctx.load_texture(
            "fixture",
            egui::ColorImage::new([32, 18], INK),
            Default::default(),
        );
        let mut state = CanvasState::default();
        let start = pos2(160., 160.);
        let end = pos2(200., 180.);
        let mut tick = |events: Vec<Event>| {
            let mut answer = None;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320., 320.))),
                events,
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let line = json!({"id":72,"text":r"{\an5\pos(640,360)\fs96}Кадр"});
                        answer = show(
                            ui,
                            vec2(320., 320.),
                            Some(&texture),
                            &line,
                            [1280., 720.],
                            true,
                            &mut state,
                        );
                    });
            });
            // Exercise the actual text mesh and cropping, including ghost rendering.
            for primitive in ctx.tessellate(output.shapes, output.pixels_per_point) {
                if let egui::epaint::Primitive::Mesh(mesh) = primitive.primitive {
                    assert!(mesh.vertices.iter().all(|v| v.pos.is_finite()));
                }
            }
            answer
        };
        let button = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(tick(vec![]), None);
        assert_eq!(
            tick(vec![Event::PointerMoved(start), button(start, true)]),
            None
        );
        assert_eq!(tick(vec![button(start, false)]), None);
        assert_eq!(tick(vec![button(start, true)]), None);
        assert_eq!(tick(vec![Event::PointerMoved(end)]), None);
        assert_eq!(
            tick(vec![button(end, false)]),
            Some(json!({"id":72,"text":r"{\an5\pos(800,440)\fs96}Кадр","raw":true}))
        );
        assert_eq!(tick(vec![]), None);
        assert!(std::mem::size_of::<CanvasState>() <= 96);
    }
}
