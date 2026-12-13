use super::*;

// Outline icons on a 16 pt grid, independent of the installed fonts and DPI.
pub(super) fn icon(p: &Painter, center: Pos2, key: &str, color: Color32) {
    let pt = |x: f32, y: f32| center + vec2(x - 8., y - 8.);
    let s = Stroke::new(1.35_f32, color);
    let path = |a: &[(u8, u8)]| {
        p.add(Shape::line(
            a.iter().map(|&(x, y)| pt(x as f32, y as f32)).collect(),
            s,
        ));
    };
    let frame = |x, y, w, h| {
        p.rect_stroke(
            Rect::from_min_size(pt(x, y), vec2(w, h)),
            1.5,
            s,
            StrokeKind::Middle,
        );
    };
    let circle = |x, y, r| {
        p.circle_stroke(pt(x, y), r, s);
    };
    match key {
        "undo" | "edit/undo" | "edit/revert" => {
            path(&[(6, 2), (2, 6), (6, 10)]);
            path(&[(2, 6), (11, 6), (14, 9), (14, 13)]);
        }
        "redo" | "edit/redo" => {
            path(&[(10, 2), (14, 6), (10, 10)]);
            path(&[(14, 6), (5, 6), (2, 9), (2, 13)]);
        }
        "edit/line/cut" | "cut" => {
            circle(4., 4., 2.);
            circle(4., 12., 2.);
            path(&[(6, 5), (14, 13)]);
            path(&[(6, 11), (14, 3)]);
        }
        k if k.contains("copy") || k.contains("duplicate") => {
            frame(6., 6., 8., 8.);
            path(&[(3, 10), (2, 10), (2, 2), (10, 2), (10, 3)]);
        }
        k if k.contains("paste") => {
            frame(3., 4., 10., 10.);
            frame(6., 2., 4., 3.);
            path(&[(6, 8), (10, 8)]);
            path(&[(6, 11), (9, 11)]);
        }
        k if k.contains("delete") || k.contains("clear") => {
            path(&[(2, 4), (14, 4)]);
            path(&[(6, 2), (10, 2)]);
            path(&[(4, 4), (5, 14), (11, 14), (12, 4)]);
        }
        k if k.contains("find") || k == "search" => {
            circle(6.7, 6.7, 4.7);
            path(&[(10, 10), (14, 14)]);
        }
        k if k.contains("open") => path(&[
            (2, 13),
            (2, 3),
            (6, 3),
            (8, 5),
            (14, 5),
            (14, 7),
            (5, 7),
            (2, 13),
            (13, 13),
            (15, 7),
        ]),
        k if k.contains("save") => {
            frame(2., 2., 12., 12.);
            frame(5., 9., 6., 5.);
            path(&[(6, 2), (6, 5), (10, 5), (10, 2)]);
        }
        k if k.contains("insert") || k.ends_with("new") || k == "add" => {
            path(&[(2, 8), (14, 8)]);
            path(&[(8, 2), (8, 14)]);
        }
        k if k.contains("close") => {
            path(&[(3, 3), (13, 13)]);
            path(&[(3, 13), (13, 3)]);
        }
        k if k.contains("play") => path(&[(4, 2), (14, 8), (4, 14), (4, 2)]),
        k if k.ends_with("stop") => frame(3., 3., 10., 10.),
        k if k.contains("join") => {
            path(&[(2, 3), (5, 3), (9, 8), (14, 8)]);
            path(&[(2, 13), (5, 13), (9, 8)]);
        }
        k if k.contains("split") => {
            path(&[(2, 8), (7, 8), (11, 3), (14, 3)]);
            path(&[(7, 8), (11, 13), (14, 13)]);
        }
        k if k.contains("color") => {
            circle(8., 8., 6.);
            p.circle_filled(center, 3., color);
        }
        k if k.starts_with("time") || k.starts_with("keyframe") => {
            circle(8., 8., 6.);
            path(&[(8, 4), (8, 8), (11, 10)]);
        }
        k if k.starts_with("video") => {
            frame(1., 4., 10., 8.);
            path(&[(11, 7), (15, 4), (15, 12), (11, 9)]);
        }
        k if k.starts_with("audio") => {
            for (x, h) in [(2, 2), (5, 5), (8, 3), (11, 6), (14, 2)] {
                path(&[(x, 8 - h), (x, 8 + h)]);
            }
        }
        k if k.starts_with("grid") => {
            frame(2., 2., 12., 12.);
            path(&[(2, 6), (14, 6)]);
            path(&[(2, 10), (14, 10)]);
            path(&[(6, 2), (6, 14)]);
        }
        k if k.starts_with("subtitle") => {
            frame(1., 3., 14., 10.);
            path(&[(4, 7), (12, 7)]);
            path(&[(4, 10), (10, 10)]);
        }
        k if k.starts_with("edit") || k == "kadr/text" => {
            path(&[(2, 6), (2, 3), (14, 3), (14, 6)]);
            path(&[(8, 3), (8, 13)]);
            path(&[(5, 13), (11, 13)]);
        }
        k if k.starts_with("help") => {
            circle(8., 8., 6.);
            path(&[(8, 7), (8, 12)]);
            p.circle_filled(pt(8., 4.8), 0.9, color);
        }
        _ => {
            path(&[(2, 5), (14, 5)]);
            path(&[(2, 11), (14, 11)]);
            p.circle_filled(pt(6., 5.), 2., color);
            p.circle_filled(pt(10., 11.), 2., color);
        }
    }
}
