//! Interactive PlayRes overlay. The texture belongs to the video player.
//! Only simple, static geometry can be rewritten; libass owns the actual render.
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CursorIcon, FontId, Painter, PointerButton, Pos2, Rect,
    Sense, Stroke, StrokeKind, Vec2,
};
use serde_json::{json, Value};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

const MINT: Color32 = Color32::from_rgb(0x51, 0xdf, 0xc4);
const INK: Color32 = Color32::from_rgb(9, 14, 20);

#[derive(Default)]
pub struct CanvasState {
    // Deliberately no texture, decoded frame, document copy or glyph cache here.
    drag: Option<Drag>,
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
        let delta = point - self.origin;
        if delta.length_sq() < 4. {
            return old;
        }
        let mut next = old;
        let middle = self.frame.center();
        if self.handle == [0, 0] {
            for i in 0..2 {
                let keep = old.size()[i].min(24.) * 0.5;
                let mut d = delta[i];
                let adjustment = middle[i] - old.center()[i] - d;
                if !mods.alt && d.abs() > 0.05 && adjustment.abs() < 6. {
                    d += adjustment;
                }
                d = d.clamp(
                    self.frame.min[i] + keep - old.max[i],
                    self.frame.max[i] - keep - old.min[i],
                );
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
                high[i] = (self.frame.size()[i] * 5. / base)
                    .max(1.)
                    .min(65535. / scale[i]);
                factor[i] =
                    (1. + delta[i] * f32::from(self.handle[i]) / base).clamp(low[i], high[i]);
            }
            if mods.shift && self.handle[0] != 0 && self.handle[1] != 0 {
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
    if bounds.intersects(avoid.expand(8.)) {
        bounds = bounds.translate(vec2(0., frame.height() - sz.y - 16.));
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
    p.rect_stroke(r, 1, Stroke::new(1.25_f32, MINT), StrokeKind::Middle);
    for (direction, pt) in handles(r) {
        let hovered = hover == Some(direction);
        let b = Rect::from_center_size(pt, Vec2::splat(if hovered { 10. } else { 7. }));
        p.rect_filled(b, 1, if hovered { Color32::WHITE } else { MINT });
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

pub fn show(
    ui: &mut egui::Ui,
    size: Vec2,
    texture: Option<&egui::TextureHandle>,
    line: &Value,
    res: [f32; 2],
    active: bool,
    state: &mut CanvasState,
) -> Option<Value> {
    let (outer, area) = ui.allocate_exact_size(size.max(Vec2::ZERO), Sense::hover());
    let p = ui.painter_at(outer);
    p.rect_filled(outer, 6, INK);
    let prev = state.drag.take();
    if outer.size().min_elem() < 1. {
        return None;
    }
    let Some(texture) = texture else {
        if outer.width() > 140. && outer.height() > 48. {
            p.text(
                outer.center(),
                Align2::CENTER_CENTER,
                "Нет кадра",
                FontId::proportional(14.),
                Color32::from_rgb(146, 160, 173),
            );
        }
        return None;
    };
    let pixels = texture.size_vec2();
    if pixels.min_elem() <= 0. {
        return None;
    }
    let frame = Rect::from_center_size(outer.center(), pixels * (outer.size() / pixels).min_elem());
    p.image(
        texture.id(),
        frame,
        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
        Color32::WHITE,
    );
    if !active || line["comment"] == true || frame.size().min_elem() < 30. {
        return None;
    }
    let id = line["id"].as_u64().filter(|n| *n > 0)?;
    let raw = line["text"].as_str()?;
    let res = Vec2::from(res);
    if !res.is_finite() || res.min_elem() < 1. || res.max_elem() > 65535. {
        return None;
    }
    let p = p.with_clip_rect(frame.intersect(p.clip_rect()));
    let Some(label) = Label::parse(line, res) else {
        if area.hovered() && !raw.is_empty() {
            badge(
                &p,
                frame,
                Rect::NOTHING,
                "Сложная разметка  ·  Правка в ASS",
            );
        }
        return None;
    };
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
    let target = original.expand(7.).intersect(frame);
    if !target.is_positive() {
        return None;
    }
    let response = ui.interact(target, area.id.with(("transform", id)), Sense::drag());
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
    let mut dragging = prev.filter(|d| d.key == key && d.frame == frame);
    if response.drag_started_by(PointerButton::Primary) {
        if let Some(origin) = press.filter(|pt| target.contains(*pt)) {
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
    let hover = drag
        .map(|(d, _)| d.handle)
        .or_else(|| response.hover_pos().map(|pos| hit(original, pos)));
    if let Some(handle) = hover {
        ui.ctx().set_cursor_icon(cursor(handle));
    }
    let mut output = None;
    let mut bounds = original;
    if let Some((d, point)) = drag {
        bounds = d.apply(original, point, label.scale, mods);
        if down {
            state.drag = Some(d);
        }
        if bounds != original {
            let position = bounds.min - frame.min;
            let position = (position + bounds.size() * label.anchor) / ratio;
            let scale = label.scale * (bounds.size() / original.size());
            if released && response.drag_stopped_by(PointerButton::Primary) {
                if let Some(text) = label.edited(raw, position, scale) {
                    output = Some(json!({"id":id,"text":text,"raw":true}));
                }
            }
            for axis in 0..2 {
                let mut a = frame.min;
                let mut b = frame.max;
                a[axis] = frame.center()[axis];
                b[axis] = a[axis];
                let color = if (bounds.center()[axis] - a[axis]).abs() < 0.5 {
                    MINT
                } else {
                    Color32::from_white_alpha(85)
                };
                p.line_segment([a, b], (1., color));
            }
            p.rect_filled(bounds, 1, Color32::from_black_alpha(155));
            if let Some(g) = &galley {
                ghost(&p, bounds, g, label.anchor.x);
            }
            badge(
                &p,
                frame,
                bounds,
                &format!(
                    "X {:.0}    Y {:.0}    ·    {:.1}% × {:.1}%",
                    position.x, position.y, scale.x, scale.y
                ),
            );
        }
    } else if hover.is_some() {
        badge(
            &p,
            frame,
            bounds,
            "Shift  ·  Пропорции     Alt  ·  Без привязки",
        );
    }
    draw_box(&p, bounds, hover);
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers};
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
        assert!(std::mem::size_of::<CanvasState>() <= 64);
    }
}
