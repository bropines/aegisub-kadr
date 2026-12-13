use super::*;

/// A fixed-height divider. The parent horizontal layout can be taller than
/// the controls, especially when a video has not been loaded yet.
pub fn divider(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(9., 20.), Sense::hover());
    let c = r.center();
    ui.painter_at(r).vline(
        c.x,
        c.y - 8. ..=c.y + 8.,
        (1., Color32::from_rgb(62, 64, 74)),
    );
}

pub fn tool(ui: &mut Ui, shape: &str, caption: &str, tip: &str) -> bool {
    let compact = match shape {
        "file" | "video" | "audio" => ui.ctx().screen_rect().width() < 1090.,
        "mic" => ui.ctx().screen_rect().width() < 990.,
        "line" => ui.available_width() < 101.,
        _ => false,
    };
    let caption = if compact { "" } else { caption };
    let text = ui
        .painter()
        .layout_no_wrap(caption.to_owned(), FontId::proportional(13.), WHITE);
    let width = if caption.is_empty() {
        29.
    } else {
        36. + text.size().x
    };
    let (r, resp) = ui.allocate_exact_size(vec2(width, 28.), Sense::click());
    let p = ui.painter_at(r);
    let primary = matches!(shape, "play" | "pause");
    let pressed = resp.is_pointer_button_down_on();
    let hover = resp.hovered() || resp.has_focus();
    let color = if primary {
        BG
    } else if pressed {
        ACCENT
    } else if hover {
        WHITE
    } else {
        Color32::from_rgb(202, 207, 220)
    };
    if primary {
        let tint = if pressed {
            Color32::from_rgb(131, 156, 235)
        } else if hover {
            Color32::from_rgb(182, 200, 255)
        } else {
            ACCENT
        };
        p.rect_filled(r, 6, tint);
    } else if hover || pressed {
        p.rect_filled(
            r,
            5,
            if pressed {
                Color32::from_rgb(49, 56, 79)
            } else {
                RAISED
            },
        );
    } else if shape == "save" {
        p.rect_filled(r, 5, Color32::from_rgb(42, 47, 63));
    }
    if resp.has_focus() {
        p.rect_stroke(
            r.shrink(1.),
            5,
            (1., if primary { BG } else { ACCENT }),
            StrokeKind::Inside,
        );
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
        p.galley_with_override_text_color(
            pos2(r.left() + 27., r.center().y - text.size().y / 2.),
            text,
            if shape == "save" { ACCENT } else { color },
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
    use eframe::egui;
    #[test]
    fn divider_never_stretches_to_height_of_a_panel() {
        let ctx = egui::Context::default();
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.horizontal_centered(|ui| divider(ui));
            });
        });
        let lines: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::LineSegment { points, .. } => Some((points[1] - points[0]).length()),
                _ => None,
            })
            .collect();
        assert_eq!(lines, vec![16.]);
    }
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
