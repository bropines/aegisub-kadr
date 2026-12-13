//! ASS visual tools. Never retain a video texture or document between frames.
use super::*;
mod curves;
pub(super) mod motion;
mod projection;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Tool {
    #[default]
    Box,
    Motion,
    Rotate,
    Tilt,
    Origin,
    Clip,
    Mask,
    Pen,
}
use Tool::*;
const TOOLS: [(Tool, &str, &str); 8] = [
    (Box, "Положение и размер", "Тяните в любом месте кадра. Ctrl + клик — поставить сюда. Shift — по оси, Alt — без привязки."),
    (
        Motion,
        "Движение",
        "Проведите путь от начала к концу. Тяните точки для правки",
    ),
    (
        Rotate,
        "Поворот Z",
        "Вращайте вокруг центра. Shift — шаг 15°",
    ),
    (
        Tilt,
        "Поворот X / Y",
        "Тяните ручку X или Y либо весь кадр для двух осей. Shift — шаг 15°, Ctrl — точно",
    ),
    (
        Origin,
        "Центр вращения",
        "Перетащите центр вращения в нужную точку",
    ),
    (
        Clip,
        "Прямоугольная маска",
        "Тяните угол или создайте рамку. Shift — инверсия",
    ),
    (
        Mask,
        "Векторная маска",
        "Рисуйте кистью или кривыми Безье. Shift — инверсия. Тяните сегмент для изгиба. Щелчок — добавить узел, ПКМ — убрать.",
    ),
    (Pen, "Рисунок ASS", "Кисть и кривые Безье на пустой строке. Тяните узлы, сегменты и ручки. Alt — зеркальные ручки."),
];

#[derive(Default)]
pub(super) struct Tools {
    tool: Tool,
    pub(super) preview: Option<std::boxed::Box<Value>>,
    bezier: bool,
    draft: Option<std::boxed::Box<curves::Draft>>,
    gesture: Option<std::boxed::Box<Gesture>>,
}

struct Gesture {
    key: u64,
    start: Pos2,
    points: Vec<Pos2>,
}

pub(super) fn palette(outer: Rect) -> Rect {
    if outer.height() < 84. || outer.width() < 190. {
        return Rect::NOTHING;
    }
    let y = if outer.width() >= 468. || outer.width() < 225. || outer.height() < 85. {
        10.
    } else {
        45.
    };
    Rect::from_min_size(
        outer.min + vec2(10., y),
        vec2((outer.width() - 20.).min(238.), 29.),
    )
}

fn icon(p: &Painter, c: Pos2, t: Tool, fg: Color32) {
    let s = Stroke::new(1.45_f32, fg);
    let path = |pts: &[(f32, f32)]| {
        p.add(egui::Shape::line(
            pts.iter().map(|&(x, y)| c + vec2(x, y)).collect(),
            s,
        ));
    };
    let dot = |x, y| {
        p.circle_filled(c + vec2(x, y), 2.2, fg);
    };
    match t {
        Box => {
            for d in [-1., 1.] {
                path(&[(-3., 5. * d), (0., 8. * d), (3., 5. * d)]);
                path(&[(5. * d, -3.), (8. * d, 0.), (5. * d, 3.)]);
            }
            path(&[(-8., 0.), (8., 0.)]);
            path(&[(0., -8.), (0., 8.)]);
        }
        Motion => {
            dot(-6., 5.);
            path(&[(-6., 5.), (6., -5.), (1., -5.)]);
            path(&[(6., -5.), (6., 0.)]);
        }
        Rotate => {
            let arc = (0..23)
                .map(|i| c + Vec2::angled(-2.95 + i as f32 * 0.235) * 7.)
                .collect();
            p.add(egui::Shape::line(arc, s));
            path(&[(-8., -6.), (-7., -1.), (-2., -3.)]);
            dot(0., 0.);
        }
        Tilt => {
            path(&[(-7., -4.), (7., -8.), (7., 5.), (-7., 8.), (-7., -4.)]);
            path(&[(0., -6.), (0., 6.)]);
            path(&[(-7., 2.), (7., -1.)]);
        }
        Origin => {
            p.circle_stroke(c, 5.5, s);
            dot(0., 0.);
            for d in [-1., 1.] {
                path(&[(0., 9. * d), (0., 5. * d)]);
                path(&[(9. * d, 0.), (5. * d, 0.)]);
            }
        }
        Clip => {
            p.rect_stroke(
                Rect::from_center_size(c, vec2(14., 11.)),
                1,
                s,
                StrokeKind::Middle,
            );
            dot(-7., -5.5);
            dot(7., 5.5);
        }
        Mask => {
            path(&[(-7., -3.), (4., -7.), (7., 4.), (-3., 7.), (-7., -3.)]);
            dot(-7., -3.);
            dot(4., -7.);
            dot(7., 4.);
            dot(-3., 7.);
        }
        Pen => {
            path(&[
                (-7., 7.),
                (-6., 2.),
                (4., -8.),
                (8., -4.),
                (-2., 6.),
                (-7., 7.),
            ]);
            path(&[(1., -5.), (5., -1.)]);
        }
    }
}

impl Tools {
    pub(super) fn basic(&self) -> bool {
        self.tool == Box
    }
    pub(super) fn busy(&self) -> bool {
        self.gesture.is_some()
    }
    pub(super) fn cancel(&mut self) {
        self.gesture = None;
    }
    pub(super) fn paint(&mut self, ui: &mut egui::Ui, p: &Painter, id: egui::Id, r: Rect) {
        if !r.is_positive() {
            return;
        }
        p.rect_filled(r, 7, Color32::from_rgba_unmultiplied(25, 26, 30, 237));
        p.rect_stroke(
            r,
            7,
            (1., Color32::from_white_alpha(43)),
            StrokeKind::Inside,
        );
        let w = (r.width() - 6.) / 8.;
        for (i, (tool, name, hint)) in TOOLS.into_iter().enumerate() {
            let b = Rect::from_min_size(r.min + vec2(3. + i as f32 * w, 3.), vec2(w, 23.));
            let hit = ui
                .interact(b, id.with(("ass-tool", i)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(format!("{name}\n{hint}"));
            if hit.clicked() {
                if self.tool != tool {
                    self.draft = None;
                }
                self.tool = tool;
                self.cancel();
                ui.ctx().request_repaint();
            }
            let selected = self.tool == tool;
            if selected || hit.hovered() {
                p.rect_filled(
                    b,
                    4,
                    if selected {
                        ACCENT.linear_multiply(0.23)
                    } else {
                        Color32::from_white_alpha(29)
                    },
                );
            }
            icon(
                p,
                b.center(),
                tool,
                if selected {
                    ACCENT
                } else {
                    Color32::from_gray(228)
                },
            );
        }
    }
}

fn tuple(s: &str) -> Option<&str> {
    s.trim().strip_prefix('(')?.strip_suffix(')')
}
fn numbers(s: &str) -> Option<Vec<f32>> {
    tuple(s)?
        .split(',')
        .map(|x| bounded(x, -1e8, 1e8))
        .collect()
}

#[derive(Default)]
struct Tags {
    position: Option<Range<usize>>,
    path: Option<[Vec2; 2]>,
    timing: String,
    pivot: Option<(Range<usize>, Vec2)>,
    axes: [Option<Range<usize>>; 3],
    angles: [f32; 3],
    clip: Option<Range<usize>>,
    inverse: bool,
    contour: Vec<Vec2>,
    rectangular: bool,
    curve: curves::Curve,
    clip_scale: u8,
}

impl Tags {
    fn parse(raw: &str) -> Option<Self> {
        if raw.len() > 16384 || raw.contains(['\n', '\r', '\0']) {
            return None;
        }
        let mut tags = Tags::default();
        let mut rest = raw;
        let mut leading = true;
        while let Some((before, tail)) = rest.split_once('{') {
            if before.contains('}') {
                return None;
            }
            leading &= before.is_empty();
            let start = raw.len() - tail.len();
            let (body, next) = tail.split_once('}')?;
            if body.contains('{') {
                return None;
            }
            rest = next;
            for (i, _) in body.match_indices('\\') {
                let tag = body[i + 1..].split('\\').next()?.trim_end();
                let span = start + i..start + i + 1 + tag.len();
                if tag.starts_with('t') || tag.starts_with('r') {
                    return None;
                }
                if tag.starts_with("pos") || tag.starts_with("move") {
                    if !leading || tags.position.is_some() {
                        return None;
                    }
                    tags.position = Some(span);
                    if let Some(args) = tag.strip_prefix("move") {
                        let n = numbers(args)?;
                        if !matches!(n.len(), 4 | 6) {
                            return None;
                        }
                        tags.path = Some([vec2(n[0], n[1]), vec2(n[2], n[3])]);
                        if n.len() == 6 {
                            tags.timing = format!(",{},{}", n[4], n[5]);
                        }
                    } else if numbers(&tag[3..])?.len() != 2 {
                        return None;
                    }
                } else if let Some(args) = tag.strip_prefix("org") {
                    let n = numbers(args)?;
                    if !leading || tags.pivot.is_some() || n.len() != 2 {
                        return None;
                    }
                    tags.pivot = Some((span, vec2(n[0], n[1])));
                } else if let Some(args) = tag.strip_prefix("fr") {
                    let axis = match args.chars().next()? {
                        'x' => 0,
                        'y' => 1,
                        _ => 2,
                    };
                    if !leading || tags.axes[axis].is_some() {
                        return None;
                    }
                    tags.axes[axis] = Some(span);
                    tags.angles[axis] = bounded(
                        args.strip_prefix(['x', 'y', 'z']).unwrap_or(args),
                        -1e6,
                        1e6,
                    )?;
                } else if let Some(args) = tag
                    .strip_prefix("clip")
                    .or_else(|| tag.strip_prefix("iclip"))
                {
                    if !leading || tags.clip.is_some() {
                        return None;
                    }
                    tags.inverse = tag.starts_with('i');
                    tags.clip = Some(span);
                    if let Some(n) = numbers(args) {
                        if n.len() != 4 {
                            return None;
                        }
                        tags.rectangular = true;
                        tags.contour = vec![
                            vec2(n[0], n[1]),
                            vec2(n[2], n[1]),
                            vec2(n[2], n[3]),
                            vec2(n[0], n[3]),
                        ];
                    } else {
                        (tags.curve, tags.clip_scale) = curves::clip(tuple(args)?)?;
                    }
                }
            }
        }
        (!rest.contains('}')).then_some(tags)
    }
}

fn patch(raw: &str, changes: Vec<(Option<Range<usize>>, String)>) -> Option<String> {
    let mut out = raw.to_owned();
    let mut changes = changes;
    changes.sort_by_key(|(span, _)| std::cmp::Reverse(span.as_ref().map(|s| s.start)));
    let mut added = String::new();
    for (span, tag) in changes {
        if let Some(range) = span {
            out.replace_range(range, &tag);
        } else {
            added.push_str(&tag);
        }
    }
    if !added.is_empty() {
        let offset = ["{KadrLayout}", "{KadrBlock}"]
            .iter()
            .find(|m| out.starts_with(**m))
            .map_or(0, |m| m.len());
        if out[offset..].starts_with(r"{\") {
            out.insert_str(offset + 1, &added);
        } else {
            out.insert_str(offset, &format!("{{{added}}}"));
        }
    }
    (out != raw && out.len() <= 16384).then_some(out)
}

fn closest(vertices: &[Vec2], at: Pos2, screen: impl Fn(Vec2) -> Pos2) -> Option<usize> {
    vertices
        .iter()
        .enumerate()
        .map(|(i, &pt)| (i, screen(pt).distance(at)))
        .filter(|&(_, dist)| dist <= 8.)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

fn stroke_path(p: &Painter, pts: Vec<Pos2>) {
    if pts.len() < 2 {
        return;
    }
    p.add(egui::Shape::line(
        pts.clone(),
        Stroke::new(3.5_f32, Color32::from_black_alpha(180)),
    ));
    p.add(egui::Shape::line(pts, Stroke::new(1.5_f32, ACCENT)));
}
fn node(p: &Painter, pt: Pos2) {
    p.circle(pt, 4., ACCENT, (1., INK));
}
fn dec(v: f32) -> f32 {
    (v * 100.).round() / 100.
}
impl Tools {
    pub(super) fn overlay(
        &mut self,
        ui: &mut egui::Ui,
        area: &egui::Response,
        frame: Rect,
        line: &Value,
        res: [f32; 2],
        bars: [Rect; 2],
        source_height: f32,
    ) -> Option<Value> {
        let prev = self.gesture.take();
        let res = Vec2::from(res);
        let visible = if self.tool == Motion {
            area.rect.intersect(ui.clip_rect())
        } else {
            frame.intersect(area.rect).intersect(ui.clip_rect())
        };
        if !res.is_finite()
            || res.min_elem() < 1.
            || res.max_elem() > 65535.
            || !visible.is_positive()
        {
            return None;
        }
        let p = ui.painter_at(visible);
        let raw = line["text"].as_str()?;
        let id = line["id"].as_u64()?;
        let info = |msg: &str| badge(&p, visible, bars[1], msg);
        let Some(mut tags) = Tags::parse(raw).or_else(|| {
            if matches!(self.tool, Box | Motion | Origin) {
                Tags::placement(raw)
            } else {
                None
            }
        }) else {
            info(if self.basic() {
                "Проверьте теги положения и скобки в ASS"
            } else {
                "Сложные теги   ·   Выберите «Положение»"
            });
            return None;
        };
        if tags.axes[2].is_none() {
            tags.angles[2] = number(&line["style_data"]["Angle"]).unwrap_or(0.);
        }
        let ratio = frame.size() / res;
        let screen = |pt: Vec2| frame.min + pt * ratio;
        let script = |pt: Pos2| (pt - frame.min) / ratio;
        let mut hash = DefaultHasher::new();
        (
            id,
            raw,
            res.x.to_bits(),
            res.y.to_bits(),
            frame.min.x.to_bits(),
            frame.min.y.to_bits(),
            frame.max.x.to_bits(),
            frame.max.y.to_bits(),
        )
            .hash(&mut hash);
        let key = hash.finish();
        if self.path_tool() {
            return self
                .vectors(
                    ui, area, bars, &p, visible, frame, ratio, key, line, tags, prev,
                )
                .map(|text| json!({"id":id,"text":text,"raw":true}));
        }
        let target = if self.basic() {
            area.rect.intersect(ui.clip_rect())
        } else {
            visible
        };
        let click_place = self.basic() && ui.input(|i| i.modifiers.command);
        let resp = ui.interact(
            target,
            area.id.with(("visual", id)),
            if click_place {
                Sense::click_and_drag()
            } else {
                Sense::drag()
            },
        );
        let allowed = |a: &Pos2| target.contains(*a) && !bars.iter().any(|r| r.contains(*a));
        let (press, pointer, down, release, shift, cancel) = ui.input(|i| {
            (
                i.pointer.press_origin(),
                i.pointer.interact_pos(),
                i.pointer.primary_down(),
                i.pointer.primary_released(),
                i.modifiers.shift,
                !i.focused || i.key_pressed(egui::Key::Escape),
            )
        });
        if !cancel && click_place && resp.clicked_by(PointerButton::Primary) {
            if let Some(pt) = pointer.filter(allowed) {
                let text = tags.place_at(line, res, script(pt))?;
                return Some(json!({"id":id,"text":text,"raw":true}));
            }
        }
        let mut drag = prev.filter(|g| g.key == key);
        if resp.drag_started_by(PointerButton::Primary) {
            if let Some(start) = press.filter(allowed) {
                drag = Some(std::boxed::Box::new(Gesture {
                    key,
                    start,
                    points: vec![start],
                }));
            }
        }
        if cancel || (!down && !release) {
            drag = None;
        }
        let hover = resp.hover_pos().filter(allowed);
        if hover.is_some() || drag.is_some() {
            ui.ctx().set_cursor_icon(if self.basic() {
                CursorIcon::Move
            } else if drag.is_some() {
                CursorIcon::Grabbing
            } else {
                CursorIcon::Grab
            });
        }
        let start = drag.as_ref().map(|d| d.start);
        let current = pointer.map(|pt| {
            if self.tool == Clip {
                visible.clamp(pt)
            } else {
                pt
            }
        });
        let moving = start.zip(current).filter(|(a, b)| {
            a.distance(*b) > 2. || drag.as_ref().is_some_and(|g| g.points.len() > 2)
        });
        let commit = moving.is_some() && release && resp.drag_stopped_by(PointerButton::Primary);
        if moving.is_none() && hover.is_some() && !(self.tool == Motion && tags.path.is_some()) {
            info(match self.tool {
                Box => "Тяните кадр   ·   Ctrl + клик — поставить сюда",
                Tilt => "X и Y — тяните ручки   ·   Shift — шаг 15°",
                Motion => "Тяните от А к Б, в том числе за кадр",
                _ => TOOLS[self.tool as usize].2,
            });
        }
        let mut changed = None;
        match self.tool {
            Motion => {
                if let Some(tag) = motion::edit(&p, &tags, frame, ratio, bars, moving, hover, info)
                {
                    changed = patch(raw, vec![(tags.position, tag)]);
                }
            }
            Box | Rotate | Tilt | Origin => {
                changed = projection::Transform {
                    tool: self.tool,
                    tags: &tags,
                    line,
                    frame,
                    res,
                    bars,
                    source_height,
                }
                .edit(&p, hover, moving, ui.input(|i| i.modifiers), info);
            }
            Clip => {
                let inverse = tags.inverse ^ shift;
                let prefix = if inverse { "iclip" } else { "clip" };
                if let Some((a, b)) = moving {
                    let opposite = if tags.rectangular {
                        closest(&tags.contour, a, screen).map(|i| screen(tags.contour[(i + 2) % 4]))
                    } else {
                        None
                    };
                    let rect = Rect::from_two_pos(opposite.unwrap_or(a), b);
                    let lo = script(rect.min).round();
                    let hi = script(rect.max).round();
                    p.rect_filled(rect, 0, ACCENT.linear_multiply(0.12));
                    draw_box(&p, rect, None);
                    info(&format!("{prefix}    {} × {}", hi.x - lo.x, hi.y - lo.y));
                    if commit && (hi - lo).min_elem() >= 1. {
                        changed = patch(
                            raw,
                            vec![(
                                tags.clip,
                                format!(r"\{prefix}({},{},{},{})", lo.x, lo.y, hi.x, hi.y),
                            )],
                        );
                    }
                } else if !tags.contour.is_empty() {
                    if tags.rectangular == (self.tool == Clip) {
                        for &v in &tags.contour {
                            let pt = screen(v);
                            if tags.contour.len() <= 16
                                || hover.is_some_and(|h| h.distance(pt) < 22.)
                            {
                                node(&p, pt);
                            }
                        }
                    }
                    let mut pts: Vec<_> = tags.contour.into_iter().map(screen).collect();
                    pts.push(pts[0]);
                    stroke_path(&p, pts);
                } else {
                    tags.curve.paint(&p, screen, false, None);
                }
            }
            Mask | Pen => {}
        }
        let result = changed.map(|text| json!({"id":id,"text":text,"raw":true}));
        if down {
            self.gesture = drag;
            self.preview = result.map(std::boxed::Box::new);
            return None;
        }
        result.filter(|_| commit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers};

    fn edit(tool: Tool, text: &str, shift: bool, escape: bool) -> Option<String> {
        let ctx = egui::Context::default();
        let texture = ctx.load_texture(
            "fixture",
            egui::ColorImage::new([64, 36], INK),
            Default::default(),
        );
        let mut state = CanvasState::default();
        let size = vec2(640., 360.);
        let line = json!({"id":8,"text":text});
        let mods = if shift {
            Modifiers::SHIFT
        } else {
            Modifiers::NONE
        };
        let mut tick = |events: Vec<Event>| {
            let mut answer = None;
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    events,
                    modifiers: mods,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            answer = show(
                                ui,
                                size,
                                Some(&texture),
                                &line,
                                [1280., 720.],
                                true,
                                &mut state,
                            );
                        });
                },
            );
            for primitive in ctx.tessellate(output.shapes, output.pixels_per_point) {
                if let egui::epaint::Primitive::Mesh(m) = primitive.primitive {
                    assert!(m.vertices.iter().all(|v| v.pos.is_finite()));
                }
            }
            answer.map(|v| v["text"].as_str().unwrap().to_string())
        };
        let btn = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: mods,
        };
        let select = pos2(27. + tool as usize as f32 * 29., 24.);
        let a = pos2(400., 180.);
        let b = pos2(320., 100.);
        tick(vec![]);
        tick(vec![Event::PointerMoved(select), btn(select, true)]);
        tick(vec![btn(select, false)]);
        tick(vec![Event::PointerMoved(a)]);
        assert!(tick(vec![btn(a, true)]).is_none());
        assert!(tick(vec![Event::PointerMoved(pos2(400., 100.))]).is_none());
        assert!(tick(vec![Event::PointerMoved(b)]).is_none());
        if escape {
            tick(vec![Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: mods,
            }]);
        }
        let result = tick(vec![btn(b, false)]);
        assert!(tick(vec![]).is_none());
        result
    }

    #[test]
    fn tools_use_playres_and_keep_existing_tags() {
        let src = r"{\an5\pos(640,360)\b1}Кадр";
        for (t, expected) in [
            (Motion, r"{\an5\move(800,360,640,200)\b1}Кадр"),
            (Rotate, r"{\frz90\an5\pos(640,360)\b1}Кадр"),
            (Tilt, r"{\frx80\fry-80\an5\pos(640,360)\b1}Кадр"),
            (Origin, r"{\org(640,200)\an5\pos(640,360)\b1}Кадр"),
            (Clip, r"{\clip(640,200,800,360)\an5\pos(640,360)\b1}Кадр"),
            (
                Mask,
                r"{\clip(m 800 360 l 800 200 640 200)\an5\pos(640,360)\b1}Кадр",
            ),
        ] {
            let out = edit(t, src, false, false);
            assert_eq!(out.as_deref(), Some(expected));
            assert!(Tags::parse(expected).is_some());
        }
    }

    #[test]
    fn pen_only_draws_on_blank_and_uses_local_coordinates() {
        assert_eq!(
            edit(Pen, "", false, false).unwrap(),
            r"{KadrSketch}{\an7\pos(640,200)\fscx100\fscy100\frz0\bord0\shad0\p1}m 160 160 l 160 0 0 0{\p0}"
        );
        assert_eq!(edit(Pen, "Existing", false, false), None);
    }

    #[test]
    fn preserves_move_timing_and_updates_existing_tags() {
        assert_eq!(
            edit(Motion, r"{\move(800,360,0,0,100,1500)}Я", false, false).unwrap(),
            r"{\move(640,200,0,0,100,1500)}Я"
        );
        assert_eq!(
            edit(Clip, r"{\iclip(0,0,1,1)}X", true, false).unwrap(),
            r"{\clip(640,200,800,360)}X"
        );
        assert_eq!(
            edit(Tilt, r"{\fry10\i1\frx10}X", true, false).unwrap(),
            r"{\fry-75\i1\frx90}X"
        );
    }

    #[test]
    fn adjusts_existing_corner_or_polygon_node() {
        assert_eq!(
            edit(Clip, r"{\clip(100,50,800,360)}X", false, false).unwrap(),
            r"{\clip(100,50,640,200)}X"
        );
        assert_eq!(
            edit(Mask, r"{\clip(m 100 50 l 800 360 100 300)}X", false, false).unwrap(),
            r"{\clip(m 100 50 l 640 200 100 300)}X"
        );
    }

    #[test]
    fn protects_unsafe_tags_and_cancelled_drags() {
        for raw in [
            r"{\clip(1,2,3,4)\iclip(0,0,1,1)}X",
            r"{\t(\frz10)}Y",
            r"{\move(0,0,10,10)\pos(1,2)}X",
            r"{\fr20\frz30}X",
            r"{\clip(m 0 0 b 1 1 2 2 3)}X",
        ] {
            assert!(Tags::parse(raw).is_none());
        }
        assert_eq!(edit(Mask, "X", false, true), None);
    }
}
