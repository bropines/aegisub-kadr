//! Separate real and screen-clipped positions. Dragging a proxy moves the
//! original point by the same delta, even when it is off-screen at mouse-down.
use super::*;

pub(in crate::canvas) fn proxy(pt: Pos2, visible: Rect, bars: [Rect; 2]) -> Pos2 {
    let inset = (visible.size().min_elem() * 0.22).min(13.);
    let safe = visible.shrink(inset);
    let mut at = safe.clamp(pt);
    for bar in bars {
        if bar.expand(12.).contains(at) {
            at.y = (bar.bottom() + 13.).min(safe.bottom());
        }
    }
    at
}

fn proxies(path: [Pos2; 2], visible: Rect, bars: [Rect; 2]) -> [Pos2; 2] {
    let [a, mut b] = path.map(|v| proxy(v, visible, bars));
    if a.distance(b) < 24. {
        let d = if a.x > visible.center().x { -1. } else { 1. };
        b = proxy(a + vec2(d * 28., 0.), visible, bars);
    }
    [a, b]
}

fn arrowhead(a: Pos2, b: Pos2) -> [Pos2; 3] {
    let d = (b - a).normalized();
    let tip = b - d * 12.;
    [
        tip - d * 11. + d.rot90() * 5.,
        tip,
        tip - d * 11. - d.rot90() * 5.,
    ]
}

fn arrow(p: &Painter, [a, b]: [Pos2; 2]) {
    stroke_path(p, vec![a, b]);
    if a.distance(b) >= 31. {
        let points = arrowhead(a, b);
        stroke_path(p, points.to_vec());
    }
}

pub(super) fn paint(p: &Painter, path: [Pos2; 2], bars: [Rect; 2], hover: Option<Pos2>) {
    let handles = proxies(path, p.clip_rect(), bars);
    arrow(p, handles);
    for i in 0..2 {
        let at = handles[i];
        let outside = at.distance(path[i]) > 1.;
        let c = if i == 0 {
            Color32::from_rgb(116, 234, 201)
        } else {
            ACCENT
        };
        let hot = hover.is_some_and(|h| at.distance(h) < 13.);
        p.circle(
            at,
            if hot { 11. } else { 9.5 },
            if hot { Color32::WHITE } else { c },
            (1.7, INK),
        );
        p.text(
            at,
            Align2::CENTER_CENTER,
            if i == 0 { "А" } else { "Б" },
            FontId::proportional(12.),
            INK,
        );
        if outside {
            let d = (path[i] - at).normalized();
            p.line_segment([at + d * 10., at + d * 17.], (2., c));
        }
    }
}

pub(super) fn edit(
    p: &Painter,
    tags: &Tags,
    frame: Rect,
    ratio: Vec2,
    bars: [Rect; 2],
    moving: Option<(Pos2, Pos2)>,
    hover: Option<Pos2>,
    info: impl Fn(&str),
) -> Option<String> {
    let screen = |pt: Vec2| frame.min + pt * ratio;
    let script = |pt: Pos2| (pt - frame.min) / ratio;
    let mut path = tags.path;
    let selected = path.and_then(|path| {
        let handles = proxies(path.map(screen), p.clip_rect(), bars);
        let at = moving.map(|v| v.0).or(hover)?;
        handles
            .iter()
            .enumerate()
            .min_by(|(_, x), (_, y)| x.distance(at).total_cmp(&y.distance(at)))
            .filter(|(_, pt)| pt.distance(at) <= 13.)
            .map(|(i, _)| i)
    });
    if let Some((a, b)) = moving {
        if let (Some(ref mut points), Some(i)) = (&mut path, selected) {
            points[i] += (b - a) / ratio;
        } else {
            path = Some([script(a), script(b)]);
        }
    }
    let coords = path?;
    let screen_path = coords.map(screen);
    paint(p, screen_path, bars, hover);
    let [a, b] = coords;
    if moving.is_some()
        || hover.is_some()
        || screen_path.iter().any(|pt| !p.clip_rect().contains(*pt))
    {
        info(&format!(
            "А  {:.1}, {:.1}     Б  {:.1}, {:.1}",
            a.x, a.y, b.x, b.y
        ));
    }
    (moving.is_some() && (a - b).length() > 0.01).then(|| {
        format!(
            r"\move({},{},{},{}{})",
            dec(a.x),
            dec(a.y),
            dec(b.x),
            dec(b.y),
            tags.timing
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn head_is_constant_at_any_zoom_or_path_length() {
        for d in [vec2(50., 0.), vec2(-1400., 300.), vec2(12., -100.)] {
            let b = Pos2::ZERO + d;
            let [l, t, r] = arrowhead(Pos2::ZERO, b);
            assert!((l.distance(r) - 10.).abs() < 0.001);
            assert!((t.distance(b) - 12.).abs() < 0.001);
        }
    }
    #[test]
    fn offscreen_handles_avoid_toolbars_and_each_other() {
        let visible = Rect::from_min_size(Pos2::ZERO, vec2(400., 200.));
        let bars = [
            Rect::from_min_size(Pos2::ZERO, vec2(180., 40.)),
            Rect::NOTHING,
        ];
        let [a, b] = proxies([pos2(-800., -300.), pos2(-100., -100.)], visible, bars);
        assert!(visible.contains(a) && visible.contains(b));
        assert!(a.distance(b) >= 24.);
        assert!(!bars[0].contains(a) && !bars[0].contains(b));
    }
}
