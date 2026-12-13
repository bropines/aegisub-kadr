use super::*;
use controls::stamp;

#[derive(Default)]
pub(crate) struct CueTime {
    pub(crate) frames: bool,
    loading: bool,
    times: Vec<u32>,
    wheel: i64,
}
impl CueTime {
    pub fn request_frames(&mut self) {
        self.loading = true;
    }
    // ASS stores centiseconds. Use the latest representable boundary no later
    // than the requested frame. The UI shows the last visible frame inclusively.
    fn boundary(&self, n: usize) -> i64 {
        i64::from(self.times[n] / 10) * 10
    }
    fn index(&self, ms: i64) -> usize {
        self.times
            .partition_point(|&t| i64::from(t) < ms)
            .min(self.times.len() - 1)
    }
    pub fn page(&mut self, v: &Value, duration: i64) -> Result<(), String> {
        let data = v["timecodes_ms"].as_array().ok_or("Нет таймкодов")?;
        let count = v["frame_count"].as_u64().ok_or("Нет количества кадров")? as usize;
        if data.is_empty()
            || v["offset"].as_u64() != Some(self.times.len() as u64)
            || self.times.len() + data.len() > count
        {
            return Err("Не удалось прочитать таймкоды".into());
        }
        for item in data {
            let time = item
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or("Неверный таймкод")?;
            if self.times.last().is_some_and(|&prev| prev > time) {
                return Err("Нарушен порядок таймкодов".into());
            }
            self.times.push(time);
        }
        if self.times.len() == count {
            let end = duration.max(i64::from(*self.times.last().unwrap()) + 1);
            self.times.push(end as u32);
            self.loading = false;
            self.frames = true;
        }
        Ok(())
    }
}
impl Studio {
    pub(crate) fn cue_controls(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            ui.spacing_mut().button_padding.x = 4.;
            let compact = ui.available_width() < 480.;
            let ft = &mut self.cue_time;
            if ui
                .selectable_label(!ft.frames, RichText::new("Время").size(12.))
                .clicked()
            {
                ft.frames = false;
            }
            let enabled = self.duration > 0 && !ft.loading;
            if ui
                .add_enabled(
                    enabled,
                    SelectableLabel::new(
                        ft.frames,
                        RichText::new(if ft.loading { "…" } else { "Кадр" }).size(12.),
                    ),
                )
                .on_hover_text(
                    "Показать номера кадров. Первый кадр — 0, выход включён в длительность.",
                )
                .on_disabled_hover_text("Для кадров откройте видео и дождитесь таймкодов")
                .clicked()
            {
                if ft.times.is_empty() {
                    ft.loading = true;
                } else {
                    ft.frames = true;
                }
            }
            ui.separator();
            for (end, title, edge) in [
                (false, "Вход", &mut self.start),
                (true, "Выход", &mut self.end),
            ] {
                if ui
                    .add_enabled(
                        self.duration > 0,
                        Button::new(RichText::new(title).size(12.)),
                    )
                    .on_hover_text("Установить по текущему кадру")
                    .clicked()
                {
                    let ms = if ft.frames {
                        ft.boundary(
                            (self.frame as usize + usize::from(end)).min(ft.times.len() - 1),
                        )
                    } else if end {
                        self.next_time
                    } else {
                        self.time
                    };
                    *edge = clock(ms);
                    self.dirty = true;
                }
                if ft.frames {
                    let mut n = ft
                        .index(stamp(edge).unwrap_or(0))
                        .saturating_sub(usize::from(end));
                    if ui
                        .add_sized(
                            [77., 21.],
                            DragValue::new(&mut n)
                                .range(0..=ft.times.len() - 2)
                                .clamp_existing_to_range(false),
                        )
                        .on_hover_text("Тяните для прокрутки или щёлкните для ввода номера кадра")
                        .changed()
                    {
                        *edge = clock(ft.boundary(n.min(ft.times.len() - 2) + usize::from(end)));
                        self.dirty = true;
                    }
                } else {
                    self.dirty |= ui
                        .add(
                            TextEdit::singleline(edge)
                                .font(FontId::monospace(12.))
                                .desired_width(80.)
                                .margin(Margin::symmetric(3, 3)),
                        )
                        .changed();
                }
            }
            ui.label(label(if compact { "Дл." } else { "Длина" }))
                .on_hover_text("Длительность реплики");
            if let (Some(a), Some(b)) = (stamp(&self.start), stamp(&self.end)) {
                let tip = "Меняет выход, сохраняя начало. Тяните мышью или щёлкните для ввода.";
                if ft.frames {
                    let first = ft.index(a);
                    let mut n = ft.index(b).saturating_sub(first);
                    if first < ft.times.len() - 1
                        && ui
                            .add(
                                DragValue::new(&mut n)
                                    .range(1..=ft.times.len() - 1 - first)
                                    .clamp_existing_to_range(false),
                            )
                            .on_hover_text(tip)
                            .changed()
                    {
                        self.end = clock(ft.boundary(first + n));
                        self.dirty = true;
                    }
                } else {
                    let mut sec = (b - a) as f64 / 1000.;
                    if ui
                        .add(
                            DragValue::new(&mut sec)
                                .speed(0.01)
                                .fixed_decimals(2)
                                .suffix(" с")
                                .range(0.01..=35999.99)
                                .clamp_existing_to_range(false),
                        )
                        .on_hover_text(tip)
                        .changed()
                    {
                        self.end = clock((a + (sec * 1000.).round() as i64).min(35_999_990));
                        self.dirty = true;
                    }
                }
            }
        });
    }
    pub fn cue_requests(&mut self, ctx: &Context) {
        if self.locked || self.fetching || self.pending != 0 {
            return;
        }
        if self.cue_time.wheel != 0 {
            let steps = std::mem::take(&mut self.cue_time.wheel);
            self.player("step", steps);
        } else if self.cue_time.loading {
            self.send(
                "cue_page",
                json!({"offset":self.cue_time.times.len(),"limit":10000}),
            );
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
    pub fn frame_wheel(&mut self, ui: &Ui, area: Rect) {
        if !self.video()
            || !ui.is_enabled()
            || !ui.rect_contains_pointer(area)
            || self.canvas.is_dragging()
        {
            return;
        }
        let n = ui.input(|i| {
            i.events
                .iter()
                .filter_map(|ev| match ev {
                    Event::MouseWheel {
                        delta, modifiers, ..
                    } if modifiers.ctrl && delta.y != 0. => Some(if delta.y > 0. { -1 } else { 1 }),
                    _ => None,
                })
                .sum::<i64>()
        });
        if n != 0 {
            self.cue_time.wheel = (self.cue_time.wheel + n).clamp(-100, 100);
        }
    }
}
#[test]
fn variable_frame_intervals_and_inclusive_end() {
    let mut t = CueTime::default();
    t.page(
        &json!({"timecodes_ms":[0,41,83],"offset":0,"frame_count":5}),
        251,
    )
    .unwrap();
    t.page(
        &json!({"timecodes_ms":[149,180],"offset":3,"frame_count":5}),
        251,
    )
    .unwrap();
    for i in 0..6 {
        assert_eq!(t.index(t.boundary(i)), i);
    }
    assert_eq!(t.index(80), 2);
    assert_eq!(t.index(140) - 1, 2);
    assert_eq!(t.boundary(5), 250);
}
