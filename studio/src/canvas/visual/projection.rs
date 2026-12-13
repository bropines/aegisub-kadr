//! Projection and translation in ASS script coordinates. Geometry is an
//! interactive guide. A committed edit and any live previews use libass.
use super::*;

const X: Color32 = Color32::from_rgb(255, 157, 127);
const Y: Color32 = Color32::from_rgb(112, 229, 199);

impl Tags {
    // Geometry-only fallback. A transform on e.g. opacity or a spline clip
    // must not prevent translating a subtitle. Never rewrite a nested tag.
    pub(super) fn placement(raw: &str) -> Option<Self> {
        if raw.len() > 16384 || raw.contains(['\n', '\r', '\0']) {
            return None;
        }
        let mut tags = Self::default();
        let mut rest = raw;
        while let Some((before, tail)) = rest.split_once('{') {
            if before.contains('}') {
                return None;
            }
            let offset = raw.len() - tail.len();
            let (body, next) = tail.split_once('}')?;
            if body.contains('{') {
                return None;
            }
            rest = next;
            let mut depth = 0;
            let mut last = 0;
            for (i, _) in body.match_indices('\\') {
                for c in body[last..i].chars() {
                    match c {
                        '(' => depth += 1,
                        ')' => depth -= 1,
                        _ => {}
                    }
                }
                last = i;
                let tag = body[i + 1..].split('\\').next()?.trim_end();
                let span = offset + i..offset + i + 1 + tag.len();
                if let Some(args) = tag.strip_prefix("org") {
                    let n = numbers(args)?;
                    if depth != 0 || tags.pivot.is_some() || n.len() != 2 {
                        return None;
                    }
                    tags.pivot = Some((span, vec2(n[0], n[1])));
                } else if tag.starts_with("pos") || tag.starts_with("move") {
                    if depth != 0 || tags.position.is_some() {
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
                } else if depth == 0 {
                    if let Some(args) = tag.strip_prefix("fr") {
                        let axis = match args.chars().next() {
                            Some('x') => 0,
                            Some('y') => 1,
                            _ => 2,
                        };
                        if let Some(v) = bounded(
                            args.strip_prefix(['x', 'y', 'z']).unwrap_or(args),
                            -1e6,
                            1e6,
                        ) {
                            tags.axes[axis] = Some(span);
                            tags.angles[axis] = v;
                        }
                    }
                }
            }
        }
        (!rest.contains('}')).then_some(tags)
    }

    fn translated(&self, raw: &str, pos: Vec2, delta: Vec2) -> Option<String> {
        if delta.length_sq() < 1e-8 {
            return None;
        }
        let pair = |v: Vec2| format!("{},{}", dec(v.x), dec(v.y));
        let position = if let Some([a, b]) = self.path {
            format!(
                r"\move({},{}{})",
                pair(a + delta),
                pair(b + delta),
                self.timing
            )
        } else {
            format!(r"\pos({})", pair(pos + delta))
        };
        let mut edits = vec![(self.position.clone(), position)];
        // Move the pivot by the same amount, otherwise the rotated subtitle
        // orbits a stationary point instead of following the mouse.
        if let Some((span, org)) = &self.pivot {
            edits.push((Some(span.clone()), format!(r"\org({})", pair(*org + delta))));
        }
        patch(raw, edits)
    }
    pub(super) fn place_at(&self, line: &Value, res: Vec2, at: Vec2) -> Option<String> {
        let fallback = layout(line, res).map_or(res * 0.5, |l| l.position);
        let pos = self.position_at(line, fallback);
        let pivot = self.pivot.as_ref().map_or(pos, |v| v.1);
        self.translated(
            line["text"].as_str()?,
            pos,
            at - project(pos, pivot, self.angles, 312.5),
        )
    }
    fn position_at(&self, line: &Value, fallback: Vec2) -> Vec2 {
        if let Some([a, b]) = self.path {
            let start = number(&line["start_ms"]).unwrap_or(0.);
            let elapsed = number(&line["time_ms"]).unwrap_or(start) - start;
            let duration = number(&line["end_ms"]).unwrap_or(start) - start;
            let (lo, hi) = self
                .timing
                .trim_start_matches(',')
                .split_once(',')
                .and_then(|(x, y)| Some((x.parse::<f32>().ok()?, y.parse::<f32>().ok()?)))
                .filter(|&(x, y)| x != 0. || y != 0.)
                .unwrap_or((0., duration));
            let t = if hi == lo {
                if elapsed > lo {
                    1.
                } else {
                    0.
                }
            } else {
                ((elapsed - lo.min(hi)) / (hi - lo).abs()).clamp(0., 1.)
            };
            return a + (b - a) * t;
        }
        if let Some(span) = self.position.clone() {
            if let Some(v) = line["text"]
                .as_str()
                .and_then(|s| s.get(span))
                .and_then(|s| s.strip_prefix(r"\pos"))
                .and_then(numbers)
            {
                return vec2(v[0], v[1]);
            }
        }
        fallback
    }
}

// Reuse the standard ASS anchor/margin calculation, retaining static sizing
// tags only. This extraction never changes the raw line submitted to ass_edit.
fn layout(line: &Value, res: Vec2) -> Option<Label> {
    let mut simple = line.clone();
    let mut rest = line["text"].as_str()?;
    let mut plain = String::new();
    let mut tags = String::new();
    let mut drawing = false;
    while let Some((head, tail)) = rest.split_once('{') {
        if !drawing {
            plain.push_str(head);
        }
        let (body, next) = tail.split_once('}')?;
        rest = next;
        for tag in body.split('\\').skip(1).map(str::trim) {
            if let Some(v) = tag.strip_prefix('p').and_then(|v| v.parse::<u8>().ok()) {
                drawing = v > 0;
            }
            if tag.starts_with("t(") {
                break;
            }
            if plain.is_empty()
                && ["an", "fs", "fscx", "fscy"].iter().any(|key| {
                    tag.strip_prefix(key)
                        .and_then(|n| bounded(n, 0.1, 65535.))
                        .is_some()
                })
            {
                tags.push('\\');
                tags.push_str(tag);
            }
        }
    }
    if !drawing {
        plain.push_str(rest);
    }
    plain = plain.chars().take(490).collect();
    if plain.trim().is_empty() {
        plain = "ASS".into();
    }
    simple["text"] = json!(format!("{{{tags}}}{plain}"));
    simple["effect"] = Value::Null;
    if simple["style_data"].is_object() {
        simple["style_data"]["Angle"] = json!(0);
    }
    Label::parse(&simple, res)
}

fn project(point: Vec2, pivot: Vec2, angles: [f32; 3], focal: f32) -> Vec2 {
    let [x, y, z] = angles.map(f32::to_radians);
    let rel = point - pivot;
    let u = rel.x * z.cos() + rel.y * z.sin();
    let v = rel.y * z.cos() - rel.x * z.sin();
    let depth = u * y.sin() - v * x.sin() * y.cos();
    let perspective = focal / (focal + depth).max(focal * 0.08);
    pivot + vec2(u * y.cos() + v * x.sin() * y.sin(), v * x.cos()) * perspective
}

fn handle(p: &Painter, point: Pos2, text: &str, color: Color32, hover: Option<Pos2>) {
    let hot = hover.is_some_and(|h| h.distance(point) < 13.);
    p.circle(
        point,
        if hot { 12. } else { 10. },
        if hot { Color32::WHITE } else { color },
        (1.5, INK),
    );
    p.text(
        point,
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(13.),
        INK,
    );
}

pub(super) struct Transform<'a> {
    pub tool: Tool,
    pub tags: &'a Tags,
    pub line: &'a Value,
    pub frame: Rect,
    pub res: Vec2,
    pub bars: [Rect; 2],
    pub source_height: f32,
}
impl Transform<'_> {
    pub(super) fn edit(
        &self,
        p: &Painter,
        hover: Option<Pos2>,
        moving: Option<(Pos2, Pos2)>,
        mods: egui::Modifiers,
        info: impl Fn(&str),
    ) -> Option<String> {
        let Self {
            tool,
            tags,
            line,
            frame,
            res,
            bars,
            source_height,
        } = *self;
        let raw = line["text"].as_str()?;
        let ratio = frame.size() / res;
        let layout_h =
            number(&line["layout_res_y"])
                .filter(|v| *v > 0.)
                .unwrap_or(if source_height > 0. {
                    source_height
                } else {
                    res.y
                });
        let focal = 312.5 * res.y / layout_h;
        let screen = |pt: Vec2| frame.min + pt * ratio;
        let script = |pt: Pos2| (pt - frame.min) / ratio;
        let label = layout(line, res);
        let mut pos = tags.position_at(line, label.as_ref().map_or(res * 0.5, |l| l.position));
        let mut pivot = tags.pivot.as_ref().map_or(pos, |(_, v)| *v);
        let mut angles = tags.angles;
        let mut delta = Vec2::ZERO;
        let mut changes = vec![];
        let center = screen(pivot);
        let visible = p.clip_rect();
        let size = visible.size().min_elem();
        let radius = (size * 0.18).clamp(32., 65.);
        // Axis controls face into the frame for bottom- and side-aligned lines.
        let dx = if center.x > visible.center().x {
            -1.
        } else {
            1.
        };
        let dy = if center.y >= visible.center().y {
            -1.
        } else {
            1.
        };
        let axis_x = center + vec2(0., dy * radius);
        let axis_y = center + vec2(dx * radius, 0.);
        let sensitivity = if mods.command { 0.2 } else { 1. };
        let snap = |v: f32| {
            if mods.shift {
                (v / 15.).round() * 15.
            } else {
                dec(v)
            }
        };
        if let Some((a, b)) = moving {
            match tool {
                Box => {
                    delta = (b - a) / ratio;
                    if mods.shift {
                        if delta.x.abs() > delta.y.abs() {
                            delta.y = 0.;
                        } else {
                            delta.x = 0.;
                        }
                    }
                    if !mods.alt {
                        for i in 0..2 {
                            let snap = res[i] * 0.5 - pos[i] - delta[i];
                            if delta[i] != 0. && (snap * ratio[i]).abs() < 5. {
                                delta[i] += snap;
                            }
                        }
                    }
                    pivot += delta;
                    pos += delta;
                    info(&format!("Положение   X {:.1}   Y {:.1}", pos.x, pos.y));
                }
                Origin => {
                    pivot = script(b);
                    changes.push((
                        tags.pivot.as_ref().map(|(r, _)| r.clone()),
                        format!(r"\org({},{})", dec(pivot.x), dec(pivot.y)),
                    ));
                    info(&format!("Центр   {:.1}, {:.1}", pivot.x, pivot.y));
                }
                Rotate => {
                    let delta = if a.distance(center) < 5. {
                        b.x - a.x
                    } else {
                        let u = (a - center) / ratio;
                        let v = (b - center) / ratio;
                        ((u.angle() - v.angle()).to_degrees() + 180.).rem_euclid(360.) - 180.
                    };
                    angles[2] = snap(angles[2] + delta * sensitivity);
                    changes.push((tags.axes[2].clone(), format!(r"\frz{}", angles[2])));
                    info(&format!("Z   {}°", angles[2]));
                    stroke_path(p, vec![center, b]);
                }
                Tilt => {
                    let [x, y, ..] = angles;
                    if a.distance(axis_y) > 13. {
                        angles[0] = snap(x + (a.y - b.y) * sensitivity);
                        changes.push((tags.axes[0].clone(), format!(r"\frx{}", angles[0])));
                    }
                    if a.distance(axis_x) > 13. {
                        angles[1] = snap(y + (b.x - a.x) * sensitivity);
                        changes.push((tags.axes[1].clone(), format!(r"\fry{}", angles[1])));
                    }
                    info(&format!("X   {}°      Y   {}°", angles[0], angles[1]));
                }
                _ => {}
            }
        }
        let map = |v: Vec2| screen(project(v, pivot, angles, focal));
        if let Some(l) = label {
            let g = p.layout_no_wrap(l.plain, FontId::proportional(24.), Color32::WHITE);
            let scale =
                l.scale * 0.01 * (l.font / g.rows.first().map_or(24., |r| r.rect.height().max(1.)));
            let sz = g.size() * scale;
            let start = pos - sz * l.anchor;
            if sz.is_finite() && sz.min_elem() > 0. {
                let [a, b, c, d] = [
                    start,
                    start + vec2(sz.x, 0.),
                    start + sz,
                    start + vec2(0., sz.y),
                ]
                .map(map);
                stroke_path(p, vec![a, b, c, d, a]);
                if moving.is_some() && line["live_preview"] != true && !raw.contains(r"\p1") {
                    for row in &g.rows {
                        let mut mesh = row.visuals.mesh.clone();
                        let x = (g.size().x - row.rect.width()) * l.anchor.x;
                        for v in &mut mesh.vertices {
                            v.pos = map(start + (v.pos.to_vec2() + vec2(x, 0.)) * scale);
                            v.color = Color32::from_white_alpha(205);
                        }
                        p.add(egui::Shape::mesh(mesh));
                    }
                }
            }
        }
        let c = screen(pivot);
        if tool == Box {
            if let Some(path) = tags.path {
                motion::paint(p, path.map(|v| screen(v + delta)), bars, hover);
            }
            if moving.is_some() {
                let at = screen(pos);
                p.hline(visible.x_range(), at.y, (1., Color32::from_white_alpha(85)));
                p.vline(at.x, visible.y_range(), (1., Color32::from_white_alpha(85)));
            }
            let at = map(pos);
            let proxy = motion::proxy(at, visible, bars);
            node(p, proxy);
            if !visible.contains(at) && moving.is_none() {
                info(&format!("За кадром   X {:.1}   Y {:.1}", pos.x, pos.y));
            }
            if tags.pivot.is_some() {
                p.line_segment([map(pos), c], (1., ACCENT));
                p.circle_stroke(c, 6., (1.4, ACCENT));
            }
        } else {
            if tool == Rotate {
                p.circle_stroke(c, radius, (1.5, ACCENT));
                for k in 0..24 {
                    let u = Vec2::angled(k as f32 * std::f32::consts::TAU / 24.);
                    p.line_segment([c + u * (radius - 4.), c + u * (radius + 2.)], (1., ACCENT));
                }
                let unit = Vec2::angled(-angles[2].to_radians());
                for sign in [1., -1.] {
                    let h = c + unit * radius * sign;
                    p.line_segment([c, h], (1.6, ACCENT));
                    handle(p, h, "Z", ACCENT, hover);
                }
            } else if tool == Tilt {
                for (pt, color, name) in [(axis_x, X, "X"), (axis_y, Y, "Y")] {
                    p.line_segment([c, pt], (2., color));
                    handle(p, pt, name, color, hover);
                }
                let offsets = [-1., -0.5, 0., 0.5, 1.];
                let grid = |u: f32, v: f32| map(pivot + vec2(u, v) * radius * 0.72 / ratio);
                for i in offsets {
                    p.line_segment([grid(i, -1.), grid(i, 1.)], (1., Y.linear_multiply(0.55)));
                    p.line_segment([grid(-1., i), grid(1., i)], (1., X.linear_multiply(0.55)));
                }
            }
            p.circle_stroke(c, 8., (1.5, ACCENT));
            node(p, c);
        }
        moving?;
        if tool == Box {
            tags.translated(raw, pos - delta, delta)
        } else {
            patch(raw, changes)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers};

    // 16:9 video in a square canvas, 4:3 PlayRes. The frame starts at y=140,
    // with an independent x and y scale of 1/2 and 3/8 respectively.
    fn interact(
        tool: Tool,
        raw: &str,
        a: Pos2,
        b: Pos2,
        mods: Modifiers,
        escape: bool,
    ) -> Option<String> {
        let ctx = egui::Context::default();
        let texture = ctx.load_texture(
            "fixture",
            egui::ColorImage::new([64, 36], INK),
            Default::default(),
        );
        let mut state = CanvasState::default();
        state.set_source_size(1920, 1080);
        state.visual.tool = tool;
        let size = vec2(640., 640.);
        let mut tick = |events: Vec<Event>, live: bool| {
            let mut answer = None;
            let line = json!({"id":7,"text":raw,"time_ms":1600,"start_ms":1000,"end_ms":2000,"live_preview":live});
            let out = ctx.run(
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
                                [1280., 960.],
                                true,
                                &mut state,
                            );
                        });
                },
            );
            for prim in ctx.tessellate(out.shapes, out.pixels_per_point) {
                if let egui::epaint::Primitive::Mesh(m) = prim.primitive {
                    assert!(m.vertices.iter().all(|v| v.pos.is_finite()));
                }
            }
            (answer, state.draft(), state.is_dragging())
        };
        let btn = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: mods,
        };
        tick(vec![], false);
        tick(vec![Event::PointerMoved(a)], false);
        assert!(tick(vec![btn(a, true)], false).0.is_none());
        let (committed, preview, dragging) = tick(vec![Event::PointerMoved(b)], false);
        assert!(committed.is_none());
        if a != b {
            assert!(dragging && preview.is_some(), "No draft for {raw}");
            let repeat = tick(vec![], true);
            assert_eq!(repeat.1, preview);
            assert!(repeat.0.is_none());
        }
        if escape {
            let cancelled = tick(
                vec![Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: mods,
                }],
                true,
            );
            assert_eq!(cancelled, (None, None, false));
        }
        let (edit, after, still) = tick(vec![btn(b, false)], true);
        assert!(!still && after.is_none());
        if a != b && !escape {
            assert_eq!(preview, edit);
        }
        assert_eq!(tick(vec![], false), (None, None, false));
        edit.map(|v| v["text"].as_str().unwrap().to_string())
    }

    #[test]
    fn drag_anywhere_moves_simple_animated_and_rotated_rows_and_their_origin() {
        let a = pos2(230., 220.);
        let b = pos2(130., 295.);
        for (src, want) in [
            (r"{\an5\pos(600,300)}Hi", r"{\an5\pos(400,500)}Hi"),
            (
                r"{\pos(90,20)\frz32\frx25\fry-4\org(120,50)}Я",
                r"{\pos(-110,220)\frz32\frx25\fry-4\org(-80,250)}Я",
            ),
            (
                r"{\move(-10,120,1050,800,100,900)\org(300,600)\frz12}AB",
                r"{\move(-210,320,850,1000,100,900)\org(100,800)\frz12}AB",
            ),
            (
                r"{\an5\t(0,200,\frx30)\clip(0,0,10,20)}C",
                r"{\pos(440,680)\an5\t(0,200,\frx30)\clip(0,0,10,20)}C",
            ),
        ] {
            assert_eq!(
                interact(Box, src, a, b, Modifiers::NONE, false).as_deref(),
                Some(want)
            );
        }
        assert_eq!(
            interact(Box, r"{\frz50}X", a, b, Modifiers::NONE, true),
            None
        );
    }

    #[test]
    fn arrow_drag_can_cross_edges_or_start_in_the_letterbox() {
        let edit = |s, a, b| interact(Motion, s, a, b, Modifiers::NONE, false).unwrap();
        assert_eq!(
            edit("Надпись", pos2(200., 80.), pos2(690., 530.)),
            r"{\move(400,-160,1380,1040)}Надпись"
        );
        assert_eq!(
            edit(
                r"{\move(400,480,100,400,200,600)}T",
                pos2(200., 320.),
                pos2(-80., 110.)
            ),
            r"{\move(-160,-80,100,400,200,600)}T"
        );
        assert_eq!(
            edit(
                r"{\move(10,40,1300,400)}T",
                pos2(627., 290.),
                pos2(577., 260.)
            ),
            r"{\move(10,40,1200,320)}T"
        );
    }

    #[test]
    fn x_y_handles_lock_the_other_axis_and_ctrl_click_places_anchor() {
        let src = r"{\an5\pos(640,480)}X";
        for (a, expected) in [
            (pos2(320., 255.), r"{\frx30\an5\pos(640,480)}X"),
            (pos2(385., 320.), r"{\fry50\an5\pos(640,480)}X"),
        ] {
            let out = interact(Tilt, src, a, a + vec2(50., -30.), Modifiers::NONE, false);
            assert_eq!(out.as_deref(), Some(expected));
        }
        let place = pos2(90., 260.);
        assert_eq!(
            interact(Box, src, place, place, Modifiers::COMMAND, false).as_deref(),
            Some(r"{\an5\pos(180,320)}X")
        );
        assert_eq!(
            interact(
                Box,
                r"{\frx35\pos(-100,0)}X",
                place,
                place,
                Modifiers::COMMAND,
                false
            )
            .as_deref(),
            Some(r"{\frx35\pos(180,320)}X")
        );
    }

    #[test]
    fn motion_time_and_aegisub_resolution_fallbacks() {
        let tags = Tags::parse(r"{\move(10,20,110,220,100,900)}X").unwrap();
        assert_eq!(
            tags.position_at(
                &json!({"time_ms":1500,"start_ms":1000,"end_ms":2000}),
                Vec2::ZERO
            ),
            vec2(60., 120.)
        );
        assert_eq!(play_res(&json!({})), [384., 288.]);
        assert_eq!(play_res(&json!({"play_res_x":1280})), [1280., 1024.]);
        assert_eq!(
            play_res(&json!({"script_info":{"PlayResY":"720"}})),
            [960., 720.]
        );
        assert_eq!(
            play_res(&json!({"play_res_x":1920,"play_res_y":1080})),
            [1920., 1080.]
        );
        assert!(Tags::placement(r"{\t(\pos(0,0))}X").is_none());
        assert!(Tags::placement(r"{\move(0,0,0,0)\pos(0,0)}X").is_none());
    }
}
