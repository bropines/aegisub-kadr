//! Cubic ASS paths. Coordinates of nodes and both handles are always in PlayRes,
//! independently of the current viewport, ASS drawing scale and clip scale.
use super::*;
use std::fmt::Write;

const LIMIT: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Knot {
    at: Vec2,
    incoming: Option<Vec2>,
    outgoing: Option<Vec2>,
}
impl Knot {
    fn corner(at: Vec2) -> Self {
        Self {
            at,
            incoming: None,
            outgoing: None,
        }
    }
    fn tangent(at: Vec2, v: Vec2) -> Self {
        if v == Vec2::ZERO {
            return Self::corner(at);
        }
        Self {
            at,
            incoming: Some(at - v),
            outgoing: Some(at + v),
        }
    }
    fn translate(&mut self, delta: Vec2) {
        self.at += delta;
        for v in [&mut self.incoming, &mut self.outgoing]
            .into_iter()
            .flatten()
        {
            *v += delta;
        }
    }
}

#[derive(Default, Clone, Debug, PartialEq)]
pub(super) struct Curve(Vec<Knot>);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    Knot(usize),
    Handle(usize, bool),
    Edge(usize, f32),
}

fn mix(a: Vec2, b: Vec2, t: f32) -> Vec2 {
    a + (b - a) * t
}
fn cubic([a, b, c, d]: [Vec2; 4], t: f32) -> Vec2 {
    let l = 1. - t;
    a * (l * l * l) + b * (3. * l * l * t) + c * (3. * l * t * t) + d * (t * t * t)
}

impl Curve {
    fn polygon(pts: &[Vec2]) -> Self {
        Self(pts.iter().copied().map(Knot::corner).collect())
    }
    fn parse(path: &str, origin: Vec2, scale: Vec2) -> Option<Self> {
        let mut words = path.split_whitespace().peekable();
        let point = |s: &mut std::iter::Peekable<std::str::SplitWhitespace<'_>>| -> Option<Vec2> {
            Some(
                origin
                    + scale
                        * vec2(
                            bounded(s.next()?, -1e7, 1e7)?,
                            bounded(s.next()?, -1e7, 1e7)?,
                        ),
            )
        };
        if words.next()? != "m" {
            return None;
        }
        let mut knots = vec![Knot::corner(point(&mut words)?)];
        let mut cmd = "";
        while let Some(&next) = words.peek() {
            if matches!(next, "l" | "b") {
                cmd = words.next()?;
            }
            if knots.len() > LIMIT {
                return None;
            }
            match cmd {
                "l" => knots.push(Knot::corner(point(&mut words)?)),
                "b" => {
                    knots.last_mut()?.outgoing = Some(point(&mut words)?);
                    let handle = point(&mut words)?;
                    let mut k = Knot::corner(point(&mut words)?);
                    k.incoming = Some(handle);
                    knots.push(k);
                }
                _ => return None,
            }
        }
        if knots.len() > 2 && knots[0].at == knots.last()?.at {
            knots[0].incoming = knots.pop()?.incoming;
        }
        let curve = Self(knots);
        curve.valid().then_some(curve)
    }
    fn valid(&self) -> bool {
        let n = self.0.len();
        if !(2..=LIMIT).contains(&n) {
            return false;
        }
        let a = self.0[0].at;
        let Some(v) = self.0.iter().map(|k| k.at - a).find(|v| v.length_sq() > 0.) else {
            return false;
        };
        self.0
            .iter()
            .flat_map(|k| [Some(k.at), k.incoming, k.outgoing])
            .flatten()
            .any(|pt| v.rot90().dot(pt - a).abs() > 1e-5)
    }
    fn next(&self, i: usize) -> usize {
        (i + 1) % self.0.len()
    }
    fn segment(&self, i: usize) -> [Vec2; 4] {
        let a = self.0[i];
        let b = self.0[self.next(i)];
        [
            a.at,
            a.outgoing.unwrap_or_else(|| mix(a.at, b.at, 1. / 3.)),
            b.incoming.unwrap_or_else(|| mix(a.at, b.at, 2. / 3.)),
            b.at,
        ]
    }
    fn curved(&self, i: usize) -> bool {
        self.0[i].outgoing.is_some() || self.0[self.next(i)].incoming.is_some()
    }
    fn encode(&self, origin: Vec2, unit: Vec2) -> Option<String> {
        if !self.valid() {
            return None;
        }
        let pt = |p: Vec2| {
            let v = ((p - origin) / unit * 1000.).round() / 1000.;
            format!(
                "{} {}",
                if v.x == 0. { 0. } else { v.x },
                if v.y == 0. { 0. } else { v.y }
            )
        };
        let mut s = format!("m {}", pt(self.0[0].at));
        let mut line = false;
        for i in 0..self.0.len() {
            let [_, a, b, end] = self.segment(i);
            if self.curved(i) {
                write!(s, " b {} {} {}", pt(a), pt(b), pt(end)).ok()?;
                line = false;
            } else if self.next(i) != 0 {
                if !line {
                    s.push_str(" l");
                }
                write!(s, " {}", pt(end)).ok()?;
                line = true;
            }
        }
        Self::parse(&s, origin, unit)?;
        Some(s)
    }
    fn split(&mut self, i: usize, t: f32) {
        if self.0.len() >= LIMIT {
            return;
        }
        let j = self.next(i);
        let [a, b, c, d] = self.segment(i);
        let mut middle = Knot::corner(cubic([a, b, c, d], t));
        if self.curved(i) {
            let ab = mix(a, b, t);
            let bc = mix(b, c, t);
            let cd = mix(c, d, t);
            self.0[i].outgoing = Some(ab);
            self.0[j].incoming = Some(cd);
            middle.incoming = Some(mix(ab, bc, t));
            middle.outgoing = Some(mix(bc, cd, t));
        }
        self.0.insert(i + 1, middle);
    }
    fn remove(&mut self, hit: Hit) {
        match hit {
            Hit::Knot(i) if self.0.len() > 2 => {
                self.0.remove(i);
            }
            Hit::Edge(i, _) => {
                let j = self.next(i);
                self.0[i].outgoing = None;
                self.0[j].incoming = None;
            }
            Hit::Handle(i, out) => {
                if out {
                    self.0[i].outgoing = None;
                } else {
                    self.0[i].incoming = None;
                }
            }
            _ => {}
        }
    }
    fn stretch(&mut self, hit: Hit, delta: Vec2, linked: bool) {
        match hit {
            Hit::Knot(i) => self.0[i].translate(delta),
            Hit::Handle(i, out) => {
                let k = &mut self.0[i];
                let (handle, opposite) = if out {
                    (&mut k.outgoing, &mut k.incoming)
                } else {
                    (&mut k.incoming, &mut k.outgoing)
                };
                if let Some(h) = handle {
                    *h += delta;
                    if linked {
                        *opposite = Some(k.at * 2. - *h);
                    }
                }
            }
            Hit::Edge(i, t) => {
                // Change both controls equally so the grabbed point follows
                // the cursor, while the two end points remain fixed.
                let j = self.next(i);
                let [_, a, b, _] = self.segment(i);
                let shift = delta / (3. * t * (1. - t)).max(0.08);
                self.0[i].outgoing = Some(a + shift);
                self.0[j].incoming = Some(b + shift);
            }
        }
    }
    fn steps(&self, i: usize, screen: impl Fn(Vec2) -> Pos2) -> usize {
        if !self.curved(i) {
            return 1;
        }
        let [a, b, c, d] = self.segment(i).map(screen);
        let curvature = (a - b - (b - c)).length().max((b - c - (c - d)).length());
        (curvature.sqrt() * 2.).clamp(8., 128.) as usize
    }
    fn hit(&self, p: Pos2, screen: impl Fn(Vec2) -> Pos2 + Copy) -> Option<Hit> {
        let mut best = 8.;
        let mut hit = None;
        for (i, k) in self.0.iter().enumerate() {
            for (v, h) in [
                (Some(k.at), Hit::Knot(i)),
                (k.incoming, Hit::Handle(i, false)),
                (k.outgoing, Hit::Handle(i, true)),
            ] {
                if let Some(pt) = v {
                    let dist = screen(pt).distance(p);
                    if dist < best {
                        best = dist;
                        hit = Some(h);
                    }
                }
            }
        }
        if hit.is_some() {
            return hit;
        }
        best = 6.;
        for i in 0..self.0.len() {
            let steps = self.steps(i, screen);
            let seg = self.segment(i);
            let mut a = screen(seg[0]);
            for sub in 1..=steps {
                let b = screen(cubic(seg, sub as f32 / steps as f32));
                let d = b - a;
                let local = ((p - a).dot(d) / d.length_sq().max(0.0001)).clamp(0., 1.);
                let dist = (a + d * local).distance(p);
                if dist < best {
                    best = dist;
                    hit = Some(Hit::Edge(i, (sub as f32 - 1. + local) / steps as f32));
                }
                a = b;
            }
        }
        hit
    }
    pub(super) fn paint(
        &self,
        p: &Painter,
        screen: impl Fn(Vec2) -> Pos2 + Copy,
        controls: bool,
        hover: Option<Pos2>,
    ) {
        if self.0.is_empty() {
            return;
        }
        if self.0.len() > 1 {
            let mut pts = vec![screen(self.0[0].at)];
            for i in 0..self.0.len() {
                let steps = self.steps(i, screen);
                let seg = self.segment(i);
                for k in 1..=steps {
                    pts.push(screen(cubic(seg, k as f32 / steps as f32)));
                }
            }
            stroke_path(p, pts);
        }
        if !controls {
            return;
        }
        let selected = hover.and_then(|pt| self.hit(pt, screen));
        for (i, k) in self.0.iter().enumerate() {
            let center = screen(k.at);
            let highlighted = selected == Some(Hit::Knot(i));
            for (out, handle) in [(false, k.incoming), (true, k.outgoing)] {
                if let Some(h) = handle {
                    let pt = screen(h);
                    let color = if selected == Some(Hit::Handle(i, out)) {
                        Color32::WHITE
                    } else {
                        Color32::from_rgb(255, 199, 112)
                    };
                    p.line_segment([center, pt], (1., color));
                    p.circle(pt, 4., color, (1., INK));
                }
            }
            if self.0.len() < 64 || hover.is_some_and(|h| h.distance(center) < 36.) {
                let r =
                    Rect::from_center_size(center, Vec2::splat(if highlighted { 10. } else { 7. }));
                p.rect_filled(r, 1, if highlighted { Color32::WHITE } else { ACCENT });
                p.rect_stroke(r, 1, (1., INK), StrokeKind::Outside);
            }
        }
        if let Some(Hit::Edge(i, t)) = selected {
            node(p, screen(cubic(self.segment(i), t)));
        }
    }
}

pub(super) fn clip(path: &str) -> Option<(Curve, u8)> {
    let (scale, cmd) = if let Some((v, s)) = path.split_once(',') {
        (v.trim().parse::<u8>().ok()?, s)
    } else {
        (1, path)
    };
    if !(1..=10).contains(&scale) {
        return None;
    }
    Some((
        Curve::parse(
            cmd,
            Vec2::ZERO,
            Vec2::splat(1. / (1u32 << (scale - 1)) as f32),
        )?,
        scale,
    ))
}

struct Drawing {
    span: Range<usize>,
    origin: Vec2,
    unit: Vec2,
    path: Curve,
}
impl Drawing {
    fn existing(raw: &str, tags: &Tags, line: &Value) -> Option<Self> {
        // Only a single, static, top-left aligned drawing can be projected
        // without libass font metrics or an animated transformation matrix.
        if tags.path.is_some() || tags.angles != [0.; 3] {
            return None;
        }
        let position = raw
            .get(tags.position.clone()?)?
            .strip_prefix("pos")
            .or_else(|| raw.get(tags.position.clone()?)?.strip_prefix(r"\pos"))?;
        let n = numbers(position)?;
        let origin = vec2(n[0], n[1]);
        let mut scale = vec2(
            number(&line["style_data"]["ScaleX"]).unwrap_or(100.),
            number(&line["style_data"]["ScaleY"]).unwrap_or(100.),
        );
        let mut mode = 0;
        let mut top = false;
        let mut tail = raw;
        while tail.starts_with('{') {
            let (block, next) = tail.split_once('}')?;
            for tag in block.split('\\').skip(1).map(str::trim) {
                if let Some(a) = tag.strip_prefix("an") {
                    top = a == "7";
                } else if let Some(x) = tag.strip_prefix("fscx") {
                    scale.x = bounded(x, 0.1, 10000.)?;
                } else if let Some(y) = tag.strip_prefix("fscy") {
                    scale.y = bounded(y, 0.1, 10000.)?;
                } else if tag.starts_with("pos") {
                    continue;
                } else if let Some(p) = tag.strip_prefix('p') {
                    mode = p.parse::<u8>().ok()?;
                } else if tag.starts_with("fax") || tag.starts_with("fay") {
                    return None;
                }
            }
            tail = next;
        }
        if !top || !(1..=10).contains(&mode) || scale.min_elem() <= 0. {
            return None;
        }
        let path = tail.strip_suffix(r"{\p0}").unwrap_or(tail);
        let start = raw.len() - tail.len();
        let unit = scale / (100. * (1u32 << (mode - 1)) as f32);
        Some(Self {
            span: start..start + path.len(),
            origin,
            unit,
            path: Curve::parse(path, origin, unit)?,
        })
    }
}

#[derive(Default)]
pub(super) struct Draft {
    key: u64,
    path: Curve,
}
#[derive(Default)]
struct Actions {
    finish: bool,
    back: bool,
    clear: bool,
}
impl Tools {
    pub(super) fn path_tool(&self) -> bool {
        matches!(self.tool, Mask | Pen)
    }
    pub(in crate::canvas) fn controls_area(&self, r: Rect) -> Rect {
        if self.path_tool() && r.is_positive() {
            Rect::from_min_max(r.min, r.max + vec2(0., 33.))
        } else {
            r
        }
    }
    fn curve_bar(&mut self, ui: &mut egui::Ui, parent: egui::Id, r: Rect) -> Actions {
        let r = r.translate(vec2(0., 33.));
        let p = ui.painter();
        p.rect_filled(r, 7, Color32::from_rgba_unmultiplied(25, 26, 30, 242));
        p.rect_stroke(
            r,
            7,
            (1., Color32::from_white_alpha(43)),
            StrokeKind::Inside,
        );
        let mut a = Actions::default();
        let mut x = r.left() + 3.;
        for (i,(name,width,tip)) in [
            ("Кисть",47.,"Обведите область свободной линией"),
            ("Безье",52.,"Щелчок — угол. Потяните от узла — касательные. Замкните первую точку или нажмите «Готово»."),
            ("Назад",47.,"Вернуть последний узел в черновике (Backspace)"),
            ("Готово",57.,"Применить замкнутый контур (Enter)"),
            ("×",29.,"Отменить рисование (Esc)"),
        ].into_iter().enumerate(){
            let w=width*(r.width()-6.)/232.;
            let b=Rect::from_min_size(pos2(x,r.top()+3.),vec2(w,23.));
            x+=w;
            let response=ui.interact(b,parent.with(("curve-tool",i)),Sense::click()).on_hover_text(tip);
            let active=i==usize::from(self.bezier);
            let enabled=i<2||self.draft.is_some();
            let color=if active{ACCENT}else if enabled{Color32::WHITE}else{Color32::from_gray(131)};
            if enabled&&response.hovered(){ui.ctx().set_cursor_icon(CursorIcon::PointingHand);}
            if active||enabled&&response.hovered(){p.rect_filled(b,4,color.linear_multiply(0.18));}
            p.text(b.center(),Align2::CENTER_CENTER,name,FontId::proportional(if r.width()>205.{12.}else{10.}),color);
            if enabled&&response.clicked(){
                match i{
                    0|1=>{self.bezier=i==1;if !self.bezier{a.clear=true;}}
                    2=>a.back=true,3=>a.finish=true,_=>a.clear=true
                }
                ui.ctx().request_repaint();
            }
        }
        a
    }

    pub(super) fn vectors(
        &mut self,
        ui: &mut egui::Ui,
        area: &egui::Response,
        bars: [Rect; 2],
        p: &Painter,
        visible: Rect,
        frame: Rect,
        ratio: Vec2,
        key: u64,
        line: &Value,
        tags: Tags,
        prev: Option<std::boxed::Box<Gesture>>,
    ) -> Option<String> {
        let raw = line["text"].as_str()?;
        let screen = |pt: Vec2| frame.min + pt * ratio;
        let script = |pt: Pos2| (pt - frame.min) / ratio;
        let bar = self.controls_area(bars[1]);
        let info = |msg: &str| badge(p, visible, bar, msg);
        let pen = self.tool == Pen;
        let drawing = if pen && !raw.is_empty() {
            let Some(d) = Drawing::existing(raw, &tags, line) else {
                info("Выберите пустую строку или рисунок с привязкой 7");
                return None;
            };
            Some(d)
        } else {
            None
        };
        let existing = if pen {
            drawing.as_ref().map(|d| d.path.clone()).unwrap_or_default()
        } else if tags.rectangular {
            Curve::polygon(&tags.contour)
        } else {
            tags.curve.clone()
        };
        let resp = ui.interact(
            visible,
            area.id.with(("curve", line["id"].as_u64())),
            Sense::click_and_drag(),
        );
        let allowed = |a: &Pos2| visible.contains(*a) && !bars[0].contains(*a) && !bar.contains(*a);
        let hover = resp.hover_pos().filter(allowed);
        let (origin, pointer, pressed, down, released, mods, esc, back, finish) = ui.input(|i| {
            (
                i.pointer.press_origin(),
                i.pointer.interact_pos(),
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.primary_released(),
                i.modifiers,
                !i.focused || i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::Backspace),
                i.key_pressed(egui::Key::Enter),
            )
        });
        let mut hasher = DefaultHasher::new();
        (raw, line["id"].as_u64(), self.tool as usize).hash(&mut hasher);
        let identity = hasher.finish();
        if self.draft.as_ref().is_some_and(|d| d.key != identity) {
            self.draft = None;
        }
        let mut actions = self.curve_bar(ui, area.id, bars[1]);
        if actions.clear || esc {
            self.draft = None;
            self.gesture = None;
            return None;
        }
        if actions.back || back {
            if let Some(draft) = &mut self.draft {
                draft.path.0.pop();
                if draft.path.0.is_empty() {
                    self.draft = None;
                }
            }
        }
        let mut drag = prev.filter(|g| g.key == key);
        if pressed && resp.is_pointer_button_down_on()
            || resp.drag_started_by(PointerButton::Primary)
        {
            if let Some(start) = origin.filter(allowed) {
                if drag.is_none() {
                    drag = Some(std::boxed::Box::new(Gesture {
                        key,
                        start,
                        points: vec![start],
                    }));
                }
            }
        }
        if !down && !released {
            drag = None;
        }
        let click = resp
            .clicked_by(PointerButton::Primary)
            .then_some(pointer)
            .flatten()
            .filter(allowed);
        let commit = released && (resp.drag_stopped_by(PointerButton::Primary) || click.is_some());
        let gesture = drag
            .as_ref()
            .map(|g| g.start)
            .or(click)
            .zip(pointer.map(|pt| visible.clamp(pt)));
        let inverse = tags.inverse ^ mods.shift;
        let export = |path: &Curve| -> Option<String> {
            if pen {
                if let Some(draw) = &drawing {
                    return patch(
                        raw,
                        vec![(
                            Some(draw.span.clone()),
                            path.encode(draw.origin, draw.unit)?,
                        )],
                    );
                }
                let min = path
                    .0
                    .iter()
                    .fold(Vec2::INFINITY, |a, b| a.min(b.at))
                    .floor();
                let data = path.encode(min, Vec2::splat(1.))?;
                let out = format!(
                    r"{{KadrSketch}}{{\an7\pos({},{})\fscx100\fscy100\frz0\bord0\shad0\p1}}{}{{\p0}}",
                    min.x, min.y, data
                );
                return (out.len() <= 16384).then_some(out);
            }
            let scale = tags.clip_scale.max(1);
            let unit = Vec2::splat(1. / (1u32 << (scale - 1)) as f32);
            let data = path.encode(Vec2::ZERO, unit)?;
            let spec = if scale == 1 {
                data
            } else {
                format!("{scale},{data}")
            };
            let prefix = if inverse { "iclip" } else { "clip" };
            patch(
                raw,
                vec![(tags.clip.clone(), format!(r"\{prefix}({spec})"))],
            )
        };
        let mut path = existing;
        let mut apply = false;
        let mut freehand = false;
        let mut note = None;
        if self.draft.is_none() && resp.secondary_clicked() {
            if let Some(hit) = hover.and_then(|pt| path.hit(pt, screen)) {
                path.remove(hit);
                apply = true;
            }
        }
        if let Some((a, b)) = gesture {
            let moved = a.distance(b) > 2.;
            if let Some(hit) = path.hit(a, screen).filter(|_| self.draft.is_none()) {
                if moved {
                    path.stretch(hit, (b - a) / ratio, mods.alt);
                    note = Some(match hit {
                        Hit::Edge(..) => "Изгиб сегмента",
                        Hit::Handle(..) => "Ручка   ·   Alt — симметрично",
                        Hit::Knot(..) => "Перемещение узла",
                    });
                    apply = commit;
                } else if commit {
                    if let Hit::Edge(i, t) = hit {
                        path.split(i, t);
                        apply = true;
                    }
                }
            } else if self.bezier {
                let draft = self.draft.get_or_insert_with(|| {
                    std::boxed::Box::new(Draft {
                        key: identity,
                        ..Default::default()
                    })
                });
                let close = draft.path.0.len() >= 2 && screen(draft.path.0[0].at).distance(a) <= 8.;
                path = draft.path.clone();
                if close {
                    actions.finish |= commit;
                } else if path.0.len() < LIMIT {
                    let delta = if moved { (b - a) / ratio } else { Vec2::ZERO };
                    path.0.push(Knot::tangent(script(a), delta));
                    if commit {
                        draft.path = path.clone();
                    }
                }
                note = Some("Безье   ·   Тяните ручки   ·   Enter — замкнуть");
            } else if moved || drag.as_ref().is_some_and(|g| g.points.len() > 2) {
                if let Some(g) = &mut drag {
                    if g.points.last()?.distance(b) >= 3. || commit {
                        if g.points.len() >= LIMIT {
                            g.points = g.points.iter().step_by(2).copied().collect();
                        }
                        g.points.push(b);
                    }
                    let mut points = g
                        .points
                        .iter()
                        .copied()
                        .map(|p| script(p).round())
                        .collect::<Vec<_>>();
                    points.dedup();
                    if points.len() > 2 && points.first() == points.last() {
                        points.pop();
                    }
                    path = Curve::polygon(&points);
                    freehand = true;
                    apply = commit;
                }
            }
        } else if let Some(draft) = &self.draft {
            path = draft.path.clone();
        }
        if actions.finish || finish {
            if let Some(d) = &self.draft {
                path = d.path.clone();
                apply = true;
            }
        }
        if down {
            self.gesture = drag;
        }
        if hover.is_some() || self.gesture.is_some() {
            ui.ctx()
                .set_cursor_icon(if hover.and_then(|pt| path.hit(pt, screen)).is_some() {
                    CursorIcon::Grab
                } else {
                    CursorIcon::Crosshair
                });
        }
        path.paint(p, screen, !freehand, hover);
        if let Some(msg) = note {
            info(msg);
        } else if self.draft.is_some() {
            info("Безье   ·   Enter — замкнуть   ·   Esc — отменить");
        } else if hover.is_some() {
            info(if path.0.is_empty() {
                if self.bezier {
                    "Щелчок — узел   ·   Протяжка — касательные"
                } else if pen {
                    "Обведите фигуру или выберите «Безье»"
                } else {
                    "Обведите область   ·   Shift — инверсия"
                }
            } else {
                "Тяните сегмент   ·   Щелчок — узел   ·   ПКМ — убрать"
            });
        }
        if apply {
            if let Some(text) = export(&path) {
                self.draft = None;
                return Some(text);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers};
    #[test]
    fn exact_subdivision_and_joined_endpoints() {
        let (mut path, scale) =
            clip("2,m 200 200 b 200 100 300 100 300 200 300 300 200 300 200 200").unwrap();
        assert_eq!(scale, 2);
        assert_eq!(path.0.len(), 2);
        let old = path.segment(0);
        path.split(0, 0.35);
        for i in 0..=50 {
            let t = i as f32 / 50.;
            let after = if t < 0.35 {
                cubic(path.segment(0), t / 0.35)
            } else {
                cubic(path.segment(1), (t - 0.35) / 0.65)
            };
            assert!((cubic(old, t) - after).length() < 0.001);
        }
        let encoded = path.encode(Vec2::ZERO, Vec2::splat(0.5)).unwrap();
        let reread = clip(&format!("2,{encoded}")).unwrap().0;
        assert_eq!(reread.0.len(), 3);
        assert!(reread.curved(2));
        let offset = vec2(12., 8.);
        let first = path.0[0];
        path.stretch(Hit::Knot(0), offset, false);
        assert_eq!(path.0[0].incoming, Some(first.incoming.unwrap() + offset));
        assert_eq!(path.0[0].outgoing, Some(first.outgoing.unwrap() + offset));
        path.stretch(Hit::Handle(0, true), offset, true);
        let first = path.0[0];
        assert!(
            (first.outgoing.unwrap() + first.incoming.unwrap() - first.at * 2.).length() < 0.001
        );
    }

    #[test]
    fn hit_testing_bend_split_delete_and_flatten() {
        let (mut path, _) = clip("m 0 0 l 100 0 100 100").unwrap();
        let screen = |pt: Vec2| pos2(10., 20.) + pt * 2.;
        let hit = path.hit(pos2(110., 20.), screen).unwrap();
        assert_eq!(hit, Hit::Edge(0, 0.5));
        path.stretch(hit, vec2(0., 30.), false);
        assert!((cubic(path.segment(0), 0.5) - vec2(50., 30.)).length() < 0.001);
        assert_eq!(
            path.hit(screen(path.0[0].outgoing.unwrap()), screen),
            Some(Hit::Handle(0, true))
        );
        path.remove(hit);
        assert!(!path.curved(0));
        path.split(0, 0.5);
        assert_eq!(path.0.len(), 4);
        path.remove(Hit::Knot(1));
        assert_eq!(path.0.len(), 3);
    }

    #[test]
    fn protects_unsupported_drawing_commands() {
        for s in [
            "m 1 1 s 20 20 30 30 40 40",
            "m 1 1 l 40 40 m 5 5 l 10 5 20 20",
            "0,m 1 1 l 20 20 50 0",
            "m 0 0 b 0 0 10 10 NaN 40",
        ] {
            assert!(clip(s).is_none());
        }
    }

    #[test]
    fn bezier_toolbutton_and_mouse_drafts_commit_once() {
        for tool in [Mask, Pen] {
            let ctx = egui::Context::default();
            let texture = ctx.load_texture(
                "fixture",
                egui::ColorImage::new([64, 36], INK),
                Default::default(),
            );
            let mut state = CanvasState::default();
            state.visual.tool = tool;
            let size = vec2(640., 360.);
            let mut line = json!({"id":8,"text":if tool==Mask{"Text"}else{""}});
            let mut tick = |events: Vec<Event>| {
                let mut answer = None;
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                        events,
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
                                    [640., 360.],
                                    true,
                                    &mut state,
                                );
                            });
                    },
                );
                for prim in ctx.tessellate(output.shapes, output.pixels_per_point) {
                    if let egui::epaint::Primitive::Mesh(m) = prim.primitive {
                        assert!(m.vertices.iter().all(|v| v.pos.is_finite()));
                    }
                }
                if let Some(ref a) = answer {
                    line["text"] = a["text"].clone();
                }
                answer.map(|a| a["text"].as_str().unwrap().to_string())
            };
            let btn = |pos, pressed| Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            };
            tick(vec![]);
            let mut stroke = |a: Pos2, b: Pos2| {
                assert_eq!(tick(vec![Event::PointerMoved(a)]), None);
                assert_eq!(tick(vec![btn(a, true)]), None);
                assert_eq!(tick(vec![Event::PointerMoved(b)]), None);
                tick(vec![btn(b, false)])
            };
            let bezier = pos2(87., 57.);
            assert_eq!(stroke(bezier, bezier), None);
            assert_eq!(stroke(pos2(100., 180.), pos2(100., 120.)), None);
            assert_eq!(stroke(pos2(300., 180.), pos2(300., 240.)), None);
            let finish = pos2(190., 57.);
            let out = stroke(finish, finish).unwrap();
            assert!(out.contains(" b "), "{out}");
            let edited = stroke(pos2(100., 120.), pos2(150., 135.)).unwrap();
            if tool == Mask {
                assert!(edited.contains(" b 150 135 300 120 300 180"), "{edited}");
            } else {
                assert!(edited.contains(" b 50 -45 200 -60 200 0"), "{edited}");
            }
            assert!(stroke(pos2(100., 180.), pos2(120., 180.)).is_some());
        }
    }
}
