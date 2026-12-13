//! Sample the exact decoded player frame. Keep an Arc to the upload pixels only
//! while the user is picking; the ordinary playback path retains no CPU copy.
use super::Studio;
use eframe::egui::*;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Target {
    Ink,
    Dialog,
    Style(&'static str),
}

#[derive(Clone)]
struct Session {
    target: Target,
    requested: Option<f64>,
    frame: Option<Arc<ColorImage>>,
    picked: Option<[u8; 3]>,
}

fn id() -> Id {
    Id::new("kadr-eyedropper")
}
fn session(ctx: &Context) -> Option<Session> {
    ctx.data(|d| d.get_temp(id()))
}
pub(crate) fn active(ctx: &Context) -> bool {
    session(ctx).is_some()
}

pub(crate) fn capture(ctx: &Context, img: ColorImage) -> ImageData {
    let image = Arc::new(img);
    if let Some(mut s) = session(ctx) {
        s.frame = Some(image.clone());
        ctx.data_mut(|d| d.insert_temp(id(), s));
    }
    ImageData::Color(image)
}

#[cfg(test)]
pub(crate) fn ink_button(ui: &mut Ui, ink: &mut [u8; 3]) {
    button(ui, Target::Ink, *ink);
}

pub(crate) fn button(ui: &mut Ui, target: Target, rgb: [u8; 3]) {
    let (r, response) = ui.allocate_exact_size(vec2(23., 23.), Sense::click());
    let p = ui.painter();
    let v = ui.style().interact(&response);
    if response.hovered() || response.has_focus() {
        p.rect_filled(r, 4, v.bg_fill);
    }
    let point = |x: f32, y: f32| r.center() + vec2(x, y);
    let stroke = Stroke::new(1.45_f32, v.fg_stroke.color);
    p.line_segment([point(1., -5.), point(5., -1.)], stroke);
    p.line_segment(
        [point(3., -3.), point(6., -6.)],
        Stroke::new(4_f32, v.fg_stroke.color),
    );
    p.add(Shape::line(
        vec![
            point(1., -4.),
            point(-5., 2.),
            point(-6., 6.),
            point(-2., 5.),
            point(4., -1.),
        ],
        stroke,
    ));
    p.circle_filled(
        point(5., 5.),
        2.5,
        Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
    );
    if response
        .on_hover_text("Пипетка • Взять цвет с кадра видео")
        .clicked()
    {
        begin(ui.ctx(), target);
    }
}

fn begin(ctx: &Context, target: Target) {
    ctx.data_mut(|d| {
        d.insert_temp(
            id(),
            Session {
                target,
                requested: None,
                frame: None,
                picked: None,
            },
        )
    });
    ctx.request_repaint();
}

#[cfg(feature = "smoke")]
pub(crate) fn smoke_begin(ctx: &Context, target: Target) {
    assert!(!active(ctx));
    ctx.data_mut(|d| d.remove::<Rect>(id().with("smoke-frame")));
    begin(ctx, target);
}

// Read a known source pixel independently of overlay's screen-to-pixel transform.
#[cfg(feature = "smoke")]
pub(crate) fn smoke_sample(ctx: &Context) -> Option<(Pos2, [u8; 3])> {
    let s = session(ctx)?;
    let img = s.frame?;
    let rect = ctx.data(|d| d.get_temp::<Rect>(id().with("smoke-frame")))?;
    let [w, h] = img.size;
    assert_eq!([w, h], [640, 360]);
    let (x, y) = (w / 4 + 5, h / 4 + 5);
    let at =
        rect.min + rect.size() * vec2((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
    let [r, g, b, _] = img[(x, y)].to_array();
    Some((at, [r, g, b]))
}

impl Studio {
    pub(crate) fn update_eyedropper(&mut self, ctx: &Context) {
        let Some(mut s) = session(ctx) else { return };
        let now = ctx.input(|i| i.time);
        if let Some(rgb) = s.picked {
            match s.target {
                Target::Ink => self.ink = rgb,
                Target::Style(key) => self.styles.sample_colour(key, rgb),
                Target::Dialog => self.tools.sample_colour(rgb),
            }
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
            || ctx.input(|i| i.pointer.secondary_clicked())
        {
            // Cancel before restoring the dialog so Esc doesn't also close it.
        } else if !self.video() || !self.connected || self.texture.is_none() {
            self.fail("Чтобы взять цвет, откройте видео");
        } else if s.requested.is_none() {
            self.player(if self.playing { "pause" } else { "status" }, 0);
            s.requested = Some(now);
            ctx.data_mut(|d| d.insert_temp(id(), s));
            ctx.request_repaint_after(std::time::Duration::from_secs(8));
            return;
        } else if s.frame.is_none() && now - s.requested.unwrap() >= 8. {
            self.fail("Пипетка не получила кадр. Повторите попытку");
        } else {
            return;
        }
        ctx.data_mut(|d| d.remove::<Session>(id()));
        ctx.request_repaint();
    }
}

// Use the unclipped transformed frame for coordinates, including pan and zoom.
fn pixel(frame: Rect, visible: Rect, pos: Pos2, [w, h]: [usize; 2]) -> Option<[usize; 2]> {
    if w == 0 || h == 0 || !frame.is_positive() || !visible.contains(pos) || !frame.contains(pos) {
        return None;
    }
    let uv = (pos - frame.min) / frame.size();
    Some([
        ((uv.x * w as f32) as usize).min(w - 1),
        ((uv.y * h as f32) as usize).min(h - 1),
    ])
}

pub(crate) fn overlay(ui: &mut Ui, outer: Rect, frame: Rect) {
    let ctx = ui.ctx();
    let Some(mut s) = session(ctx) else { return };
    let p = ctx.layer_painter(LayerId::new(Order::Tooltip, id()));
    let visible = frame.intersect(outer).intersect(ui.clip_rect());
    #[cfg(feature = "smoke")]
    ctx.data_mut(|d| d.insert_temp(id().with("smoke-frame"), frame));
    let cursor = ctx.pointer_hover_pos();
    let caption = if s.frame.is_some() {
        "Выберите цвет   ·   Esc — отмена"
    } else {
        "Получаю кадр…   ·   Esc — отмена"
    };
    let near_top = cursor.is_some_and(|pos| pos.y < outer.top() + 50.);
    let center = if near_top {
        outer.center_bottom() - vec2(0., 24.)
    } else {
        outer.center_top() + vec2(0., 24.)
    };
    let bg = Color32::from_rgb(25, 26, 30);
    p.rect_filled(Rect::from_center_size(center, vec2(246., 30.)), 6, bg);
    p.text(
        center,
        Align2::CENTER_CENTER,
        caption,
        FontId::proportional(13.),
        Color32::WHITE,
    );
    let (Some(pos), Some(img)) = (cursor, s.frame.as_deref()) else {
        return;
    };
    let Some([x, y]) = pixel(frame, visible, pos, img.size) else {
        return;
    };
    ctx.set_cursor_icon(CursorIcon::Crosshair);
    let color = img[(x, y)];
    let [r, g, b, _] = color.to_array();
    let size = vec2(132., 165.);
    let screen = ctx.screen_rect().shrink(4.);
    let mut origin = pos + vec2(24., 20.);
    if origin.x + size.x > screen.right() {
        origin.x = pos.x - size.x - 24.;
    }
    if origin.y + size.y > screen.bottom() {
        origin.y = pos.y - size.y - 20.;
    }
    origin = origin.min(screen.max - size).max(screen.min);
    let card = Rect::from_min_size(origin, size);
    p.rect_filled(card, 7, bg);
    p.rect_stroke(card, 7, (1., Color32::from_gray(86)), StrokeKind::Inside);
    let start = origin + vec2(11., 10.);
    for dy in 0..11 {
        for dx in 0..11 {
            let cell =
                Rect::from_min_size(start + vec2(dx as f32, dy as f32) * 10., Vec2::splat(10.));
            if let (Some(ix), Some(iy)) =
                (x.checked_add_signed(dx - 5), y.checked_add_signed(dy - 5))
            {
                if ix < img.width() && iy < img.height() {
                    p.rect_filled(cell, 0, img[(ix, iy)]);
                }
            }
        }
    }
    let focus = Rect::from_min_size(start + Vec2::splat(50.), Vec2::splat(10.));
    p.rect_stroke(focus, 0, (3., Color32::BLACK), StrokeKind::Middle);
    p.rect_stroke(focus, 0, (1., Color32::WHITE), StrokeKind::Middle);
    p.rect_filled(
        Rect::from_min_size(origin + vec2(11., 126.), vec2(23., 15.)),
        3,
        color,
    );
    p.text(
        origin + vec2(42., 133.),
        Align2::LEFT_CENTER,
        format!("#{r:02X}{g:02X}{b:02X}"),
        FontId::monospace(14.),
        Color32::WHITE,
    );
    p.text(
        origin + vec2(11., 152.),
        Align2::LEFT_CENTER,
        format!("X {x}   Y {y}"),
        FontId::monospace(11.),
        Color32::from_gray(188),
    );
    if ctx.input(|i| i.pointer.primary_clicked()) {
        s.picked = Some([r, g, b]);
        ctx.data_mut(|d| d.insert_temp(id(), s));
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn button_and_canvas_click_sample_the_pixel_in_the_loupe() {
        let ctx = Context::default();
        let texture = ctx.load_texture(
            "picker",
            ColorImage::new([32, 18], Color32::BLACK),
            Default::default(),
        );
        let mut canvas = crate::canvas::CanvasState::default();
        let mut ink = [7, 8, 9];
        let sample = Color32::from_rgb(27, 139, 220);
        let mut tick = |events: Vec<Event>| {
            let mut button = Pos2::ZERO;
            let out = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(640., 440.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                        let line = serde_json::json!({"id":1,"text":"Проба"});
                        let edit = crate::canvas::show(
                            ui,
                            vec2(640., 360.),
                            Some(&texture),
                            &line,
                            [1280., 720.],
                            true,
                            &mut canvas,
                        );
                        assert!(edit.is_none() && !canvas.is_dragging());
                        button = ui.next_widget_position() + vec2(11., 11.);
                        ink_button(ui, &mut ink);
                    });
                },
            );
            let visible=ctx.tessellate(out.shapes,out.pixels_per_point).iter().any(|prim|{
                matches!(&prim.primitive,epaint::Primitive::Mesh(m) if m.vertices.iter().any(|v|v.color==sample))
            });
            (button, visible)
        };
        let click = |pos, pressed| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                },
            ]
        };
        let button = tick(vec![]).0;
        tick(click(button, true));
        tick(click(button, false));
        assert!(active(&ctx));
        let mut image = ColorImage::new([32, 18], Color32::BLACK);
        image[(12, 7)] = sample;
        let _pixels = capture(&ctx, image);
        // Pixel centres are 20 logical points apart at this display size.
        let point = pos2(250., 150.);
        assert!(tick(vec![Event::PointerMoved(point)]).1);
        assert!(session(&ctx).unwrap().picked.is_none());
        tick(click(point, true));
        assert!(session(&ctx).unwrap().picked.is_none());
        tick(click(point, false));
        let result = session(&ctx).unwrap();
        assert!(result.target == Target::Ink);
        assert_eq!(result.picked, Some([27, 139, 220]));
    }

    #[test]
    fn panned_zoomed_and_clipped() {
        let frame = Rect::from_min_max(pos2(-250., 10.), pos2(750., 510.));
        let clip = Rect::from_min_max(pos2(0., 0.), pos2(750., 530.));
        let at = |x, y| pixel(frame, clip, pos2(x, y), [3840, 1920]);
        assert_eq!(at(0., 260.), Some([960, 960]));
        assert_eq!(at(750., 510.), Some([3839, 1919]));
        assert_eq!(at(-1., 80.), None);
        assert_eq!(at(0., 511.), None);
    }
    #[test]
    fn only_keep_pixels_while_picking() {
        let ctx = Context::default();
        let image = || ColorImage::new([2, 2], Color32::RED);
        let ImageData::Color(first) = capture(&ctx, image()) else {
            panic!()
        };
        assert_eq!(Arc::strong_count(&first), 1);
        ctx.data_mut(|d| {
            d.insert_temp(
                id(),
                Session {
                    target: Target::Ink,
                    requested: None,
                    frame: None,
                    picked: None,
                },
            )
        });
        let ImageData::Color(next) = capture(&ctx, image()) else {
            panic!()
        };
        assert!(Arc::ptr_eq(&next, &session(&ctx).unwrap().frame.unwrap()));
        ctx.data_mut(|d| d.remove::<Session>(id()));
        assert_eq!(Arc::strong_count(&next), 1);
    }
}
