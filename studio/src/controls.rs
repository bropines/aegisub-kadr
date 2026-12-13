use super::*;

pub fn tool(ui: &mut Ui, shape: &str, caption: &str, tip: &str) -> bool {
    let font = FontId::proportional(13.);
    let text = ui
        .painter()
        .layout_no_wrap(caption.to_string(), font, WHITE);
    let width = if caption.is_empty() {
        29.
    } else {
        32. + text.size().x
    };
    let (r, resp) = ui.allocate_exact_size(vec2(width, 28.), Sense::click());
    let p = ui.painter();
    let color = if shape == "play" || shape == "pause" {
        ACCENT
    } else if resp.hovered() {
        WHITE
    } else {
        Color32::from_rgb(201, 205, 216)
    };
    if resp.hovered() {
        p.rect_filled(r, 4, RAISED);
    }
    let c = pos2(r.left() + 14., r.center().y);
    let stroke = Stroke::new(1.45f32, color);
    let q = |x, y| c + vec2(x, y);
    let path = |a: &[(f32, f32)]| {
        p.add(Shape::line(
            a.iter().map(|(x, y)| q(*x, *y)).collect(),
            stroke,
        ))
    };
    let tri = |x: f32, s: f32| {
        p.add(Shape::convex_polygon(
            vec![q(x - 4. * s, -6.), q(x + 5. * s, 0.), q(x - 4. * s, 6.)],
            color,
            Stroke::NONE,
        ))
    };
    match shape {
        "play" => {
            tri(0., 1.);
        }
        "pause" => {
            for x in [-3., 3.] {
                p.rect_filled(Rect::from_center_size(q(x, 0.), vec2(3.2, 12.)), 1, color);
            }
        }
        "prev" | "next" => {
            let s = if shape == "prev" { -1. } else { 1. };
            tri(-1. * s, s);
            path(&[(6. * s, -6.), (6. * s, 6.)]);
        }
        "line" => {
            tri(0., 1.);
            for x in [-7., 7.] {
                path(&[(x, -6.), (x, 6.)]);
            }
        }
        "undo" | "redo" => {
            let s = if shape == "undo" { 1. } else { -1. };
            path(&[(-2. * s, -7.), (-7. * s, -2.), (-2. * s, 3.)]);
            path(&[
                (-7. * s, -2.),
                (2. * s, -2.),
                (5. * s, -1.),
                (7. * s, 2.),
                (7. * s, 6.),
            ]);
        }
        "save" => {
            path(&[
                (-6., -7.),
                (3., -7.),
                (7., -3.),
                (7., 7.),
                (-6., 7.),
                (-6., -7.),
            ]);
            path(&[(-3., 7.), (-3., 1.), (4., 1.), (4., 7.)]);
            path(&[(-2., -7.), (-2., -3.), (3., -3.), (3., -7.)]);
        }
        "file" => {
            path(&[
                (-7., 6.),
                (-7., -6.),
                (-2., -6.),
                (0., -4.),
                (6., -4.),
                (6., -1.),
            ]);
            path(&[(-7., 6.), (-4., -1.), (8., -1.), (5., 6.), (-7., 6.)]);
        }
        "video" => {
            p.rect_stroke(
                Rect::from_center_size(q(-2., 0.), vec2(11., 10.)),
                2,
                stroke,
                StrokeKind::Middle,
            );
            path(&[(3.5, -1.), (7., -4.), (7., 4.), (3.5, 1.)]);
        }
        "audio" => {
            for (x, h) in [(-7., 2.), (-3.5, 5.), (0., 7.), (3.5, 4.), (7., 1.5)] {
                path(&[(x, -h), (x, h)]);
            }
        }
        "mic" => {
            p.rect_stroke(
                Rect::from_center_size(q(0., -3.), vec2(6., 10.)),
                3,
                stroke,
                StrokeKind::Middle,
            );
            path(&[
                (-6., -2.),
                (-6., 1.),
                (-4., 4.),
                (0., 5.),
                (4., 4.),
                (6., 1.),
                (6., -2.),
            ]);
            path(&[(0., 5.), (0., 8.)]);
        }
        "sync" => {
            path(&[
                (-6., -1.),
                (-5., -4.),
                (-2., -6.),
                (2., -6.),
                (6., -2.),
                (6., -6.),
            ]);
            path(&[(6., -2.), (2., -2.)]);
            path(&[
                (6., 1.),
                (5., 4.),
                (2., 6.),
                (-2., 6.),
                (-6., 2.),
                (-6., 6.),
            ]);
            path(&[(-6., 2.), (-2., 2.)]);
        }
        _ => {}
    }
    if !caption.is_empty() {
        p.galley(
            pos2(r.left() + 27., r.center().y - text.size().y / 2.),
            text,
            WHITE,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tip)
        .clicked()
}

pub fn stamp(time: &str) -> Option<i64> {
    let mut pieces = time.split(':');
    let (h, m, s) = (
        pieces.next()?.parse::<u32>().ok()?,
        pieces.next()?.parse::<u32>().ok()?,
        pieces.next()?,
    );
    if pieces.next().is_some() || h > 9 || m > 59 {
        return None;
    }
    let (sec, frac) = s.split_once(['.', ',']).unwrap_or((s, "0"));
    let sec = sec.parse::<u32>().ok()?;
    if sec > 59 || frac.len() > 3 || !frac.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let ms = frac.parse::<u32>().ok()? * 10u32.pow(3 - frac.len() as u32);
    Some((h * 3600000 + m * 60000 + sec * 1000 + ms) as i64)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timestamps() {
        assert_eq!(stamp("01:21:02.03"), Some(4862030));
        assert_eq!(stamp("0:00:02,350"), Some(2350));
        for invalid in [
            "00:61:01.2",
            "01:00:60",
            "00:00:00.1234",
            "1:00",
            "10:00:00",
        ] {
            assert_eq!(stamp(invalid), None);
        }
    }
}
