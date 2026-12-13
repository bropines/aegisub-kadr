use super::*;
use controls::tool;
pub(crate) fn colour_button(
    ui: &mut Ui,
    colour: &mut [u8; 4],
    target: eyedropper::Target,
) -> Response {
    let [r, g, b, a] = *colour;
    let mut c = Color32::from_rgb(r, g, b);
    let id = ui.auto_id_with("palette");
    let mut res = ui.add(Button::new("").fill(c).min_size(vec2(32., 22.)));
    if res.clicked() {
        ui.memory_mut(|m| m.toggle_popup(id));
    }
    let mut changed = false;
    let direction = if res.rect.top() > ui.ctx().screen_rect().center().y {
        AboveOrBelow::Above
    } else {
        AboveOrBelow::Below
    };
    popup_above_or_below_widget(
        ui,
        id,
        &res,
        direction,
        PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            ui.set_width(268.);
            ui.spacing_mut().slider_width = 260.;
            changed = color_picker::color_picker_color32(ui, &mut c, color_picker::Alpha::Opaque);
            ui.separator();
            ui.horizontal(|ui| {
                eyedropper::button(ui, target, [r, g, b]);
                ui.label("Пипетка с кадра");
                ui.monospace(format!("#{r:02X}{g:02X}{b:02X}"));
            });
            if matches!(target, eyedropper::Target::Style(_)) {
                let mut opacity = a;
                if ui
                    .add(Slider::new(&mut opacity, 0..=255).text("Непрозрачность"))
                    .changed()
                {
                    colour[3] = opacity;
                    changed = true;
                }
            }
            if eyedropper::active(ui.ctx()) {
                ui.memory_mut(|m| m.close_popup())
            }
        },
    );
    if changed {
        colour[..3].copy_from_slice(&c.to_array()[..3]);
        res.mark_changed();
    }
    res
}
impl Studio {
    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            let (r, _) = ui.allocate_exact_size(vec2(24., 24.), Sense::hover());
            let p = ui.painter();
            for (i, h) in [7., 13., 20., 10., 15.].iter().enumerate() {
                let x = r.left() + 3. + i as f32 * 4.;
                p.vline(
                    x,
                    r.center().y - h / 2. ..=r.center().y + h / 2.,
                    Stroke::new(2.4_f32, ACCENT),
                );
            }
            ui.label(RichText::new("Kadr").strong().size(17.));
            ui.add_space(12.);
            ui.separator();
            ui.menu_button("Проект", |ui| self.project_menu(ui));
            if tool(ui, "file", "Субтитры", "Открыть субтитры   Ctrl+O") {
                self.open("project_open")
            }
            if tool(ui, "video", "Видео", "Открыть видео") {
                self.open("video_open")
            }
            if tool(ui, "audio", "Аудио", "Открыть дорожку") {
                self.open("audio_open")
            }
            ui.separator();
            if tool(ui, "undo", "", "Отменить действие в проекте   Ctrl+Z")
            {
                self.send("editor_undo", json!({}));
            }
            if tool(ui, "redo", "", "Повторить действие   Ctrl+Y") {
                self.send("editor_redo", json!({}));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tool(ui, "save", "Сохранить", "Записать изменения на диск. Для нового проекта выберите имя файла.   Ctrl+S")
                {
                    self.save()
                }
                ui.separator();
                if tool(ui, "mic", "Whisper", "Распознать речь в SRT. Откройте аудио, выберите модель и язык, затем укажите файл для записи.")
                {
                    self.whisper = true;
                }
                if tool(
                    ui,
                    "sync",
                    if self.connected {
                        "Синхронизация MCP"
                    } else {
                        "Подключить"
                    },
                    "Получить проект и опубликованные правки агента из Aegisub. Для подключения агента добавьте сервер Kadr в настройках MCP.",
                ) {
                    self.send(
                        if self.connected {
                            "project_pull"
                        } else {
                            "connect"
                        },
                        json!({}),
                    );
                }
            });
        });
    }
    fn editor(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing = vec2(6., 5.);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("№ {}", self.selected + 1))
                    .strong()
                    .color(ACCENT),
            );
            ui.separator();
            ui.label(label("Стиль"));
            ComboBox::from_id_salt("styles")
                .selected_text(short(&self.style, 15))
                .width(112.)
                .show_ui(ui, |ui| {
                    for s in self.doc["styles"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|s| s["Name"].as_str())
                    {
                        self.dirty |= ui.selectable_value(&mut self.style, s.into(), s).changed();
                    }
                });
            ui.label(label("Актёр"));
            self.dirty |= ui
                .add(
                    TextEdit::singleline(&mut self.actor)
                        .desired_width((ui.available_width() - 98.).clamp(50., 180.))
                        .hint_text("—"),
                )
                .changed();
            ui.label(label("Слой"));
            self.dirty |= ui
                .add(DragValue::new(&mut self.layer).range(0..=i32::MAX))
                .changed();
        });
        self.cue_controls(ui);
        let h = (ui.available_height() - 44.).max(48.);
        ScrollArea::vertical()
            .id_salt("edit-text")
            .max_height(h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let font = self.prefs.editor_font();
                let mut layout = |ui: &Ui, s: &str, width: f32| {
                    ui.fonts(|f| f.layout_job(markup::highlight(s, font.clone(), width)))
                };
                let out = TextEdit::multiline(&mut self.text)
                    .id_salt(("cue", self.selected))
                    .desired_width(f32::INFINITY)
                    .font(font.clone())
                    .layouter(&mut layout)
                    .margin(Margin::symmetric(9, 7))
                    .hint_text("Текст реплики или разметка ASS")
                    .min_size(vec2(ui.available_width(), h))
                    .desired_rows(2)
                    .show(ui);
                ui.ctx()
                    .data_mut(|d| d.insert_temp(Id::new("kadr-cue-text"), out.response.id));
                if out.response.changed() {
                    self.dirty = true;
                }
                if let Some(range) = out.cursor_range {
                    let r = range.as_sorted_char_range();
                    self.selection = (r.start, r.end);
                }
            });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            for (name, tag, hint) in [
                ("Ж", "b", "Полужирный"),
                ("К", "i", "Курсив"),
                ("Ч", "u", "Подчёркнутый"),
            ] {
                let text = match tag {
                    "b" => RichText::new(name).strong(),
                    "i" => RichText::new(name).italics(),
                    _ => RichText::new(name).underline(),
                };
                if ui
                    .add(Button::new(text).frame(false).min_size(vec2(23., 26.)))
                    .on_hover_text(hint)
                    .clicked()
                {
                    self.format_run(&format!("{{\\{tag}1}}"), &format!("{{\\{tag}0}}"));
                }
            }
            if ui.button(RichText::new("fn").monospace().color(ACCENT)).on_hover_text("Шрифт · выберите начертание для выделения или всей реплики").clicked(){
                self.font_picker.open(&self.text,&self.fonts,&self.style,&self.doc);
            }
            ui.separator();
            let [r,g,b]=self.ink;
            let mut color=[r,g,b,255];
            if colour_button(ui,&mut color,eyedropper::Target::Ink).on_hover_text("Палитра и пипетка с кадра").changed(){self.ink=[color[0],color[1],color[2]];}
            if ui
                .add(Button::new("Цвет").frame(false))
                .on_hover_text("Применить выбранный цвет")
                .clicked()
            {
                let [r, g, b] = self.ink;
                self.format_run(&format!("{{\\1c&H{b:02X}{g:02X}{r:02X}&}}"), "{\\1c}");
            }
            ui.separator();
            self.effects_button(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(self.dirty && self.submitting.is_none(), |ui| {
                    if ui.button("Сбросить").on_hover_text("Отменить ввод до автоматического применения").clicked() {self.reload();}
                });
                if ui.available_width()>57. {ui.label(label(if self.dirty {"Ввод…"} else {"Авто"})).on_hover_text("Правки применяются после паузы или при смене строки. Ctrl+Enter — сразу. Ctrl+S — сохранить файл.");}
            });
        });
    }
    pub(crate) fn format_run(&mut self, left: &str, right: &str) {
        let (a, b) = self.selection;
        let char_offset = |n| {
            self.text
                .char_indices()
                .nth(n)
                .map_or(self.text.len(), |(i, _)| i)
        };
        let (start, end) = if a < b {
            (char_offset(a), char_offset(b))
        } else {
            (0, self.text.len())
        };
        let inside = |i| {
            self.text[..i]
                .rsplit_once('{')
                .is_some_and(|(_, s)| !s.contains('}'))
        };
        if inside(start) || inside(end) {
            self.fail("Выделение пересекает границу тега ASS");
            return;
        }
        if start != end {
            self.text.insert_str(end, right);
        }
        self.text.insert_str(start, left);
        self.selection = (0, 0);
        self.dirty = true;
    }
    fn transcript(&mut self, ui: &mut Ui) {
        let h = ui.available_height();
        ui.spacing_mut().item_spacing.y = 0.;
        let max = (h - 120.).max(155.);
        let height = self.edit_height.clamp(155., max);
        let size = vec2(ui.available_width(), (h - height - 10.).max(60.));
        match grid::show(
            ui,
            size,
            &self.rows,
            self.selected,
            self.time,
            &mut self.grid,
        ) {
            Some(grid::Action::Select(i)) => self.grid_select(ui, i),
            Some(grid::Action::Menu(i, key)) => {
                if i == self.selected || self.grid.marked.contains(&i) {
                    self.dispatch(key, ui.ctx())
                } else {
                    self.fail("Сначала примените правку текущей реплики")
                }
            }
            Some(grid::Action::Add) => self.send(
                "add",
                json!({"text":"","start_ms":self.time,"end_ms":self.time+2000}),
            ),
            Some(grid::Action::Delete) => {
                self.route_action("edit/line/delete");
            }
            None => {}
        }
        let (r, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 10.), Sense::click_and_drag());
        let response=response.on_hover_cursor(CursorIcon::ResizeVertical).on_hover_text("Тяните вверх или вниз для изменения высоты редактора. Двойной щелчок сбрасывает высоту.");
        if response.dragged() {
            self.edit_height = (height - response.drag_delta().y).clamp(155., max);
        }
        if response.double_clicked() {
            self.edit_height = 190.;
        }
        #[cfg(feature = "smoke")]
        ui.ctx()
            .data_mut(|d| d.insert_temp(Id::new("divider-center"), r.center()));
        let hot = response.hovered() || response.dragged();
        ui.painter().hline(
            r.x_range(),
            r.center().y,
            Stroke::new(1_f32, if hot { ACCENT } else { EDGE }),
        );
        ui.painter().rect_filled(
            Rect::from_center_size(r.center(), vec2(52., 4.)),
            2,
            if hot { ACCENT } else { MUTED },
        );
        Frame::new()
            .inner_margin(Margin::symmetric(10, 2))
            .show(ui, |ui| self.editor(ui));
    }
    fn preview(&mut self, ui: &mut Ui) {
        if self.video() || self.texture.is_some() {
            ui.horizontal(|ui| {
                ui.add_space(7.);
                ui.label(RichText::new(short(leaf(self.file("video")), 40)).size(13.));
                if self.host.get("Kadr.Draft") != 0 {
                    ui.label(RichText::new("Черновик агента").size(12.).color(ACCENT));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(8.);
                    if let Some(texture) = &self.texture {
                        ui.label(label(format!(
                            "{} × {}     •     Кадр {}",
                            texture.size()[0],
                            texture.size()[1],
                            self.frame
                        )))
                        .on_hover_text("Ctrl + колесо над видео — сменить кадр. Колесо — масштаб.");
                    }
                });
            });
        }
        let mut row = self.rows.get(self.selected).cloned().unwrap_or(Value::Null);
        if let Some(style) = self.doc["styles"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|s| s["Name"] == row["style"])
        {
            row["style_data"] = style.clone();
        }
        let res = canvas::play_res(&self.doc);
        let reason = if self.host.get("Kadr.Draft") != 0 {
            "Активен черновик агента"
        } else if self.playing {
            "Поставьте видео на паузу"
        } else if self.dirty {
            "Идёт редактирование текста"
        } else if row["comment"] == true {
            "Комментарий не отображается"
        } else if row["start_ms"].as_i64().unwrap_or(0) > self.time
            || row["end_ms"].as_i64().unwrap_or(0) <= self.time
        {
            "Нажмите на строку, чтобы перейти к реплике"
        } else {
            ""
        };
        let active = reason.is_empty() && !eyedropper::active(ui.ctx());
        if row.is_object() {
            row["time_ms"] = json!(self.time);
            row["layout_res_y"] = self.doc["script_info"]["LayoutResY"].clone();
            row["live_preview"] = json!(self.live_preview);
            if !reason.is_empty() {
                row["inactive_reason"] = json!(reason);
            }
        }
        let size = vec2(ui.available_width(), (ui.available_height() - 52.).max(40.));
        let before = ui.cursor().min;
        self.frame_wheel(ui, Rect::from_min_size(before, size));
        if let Some(edit) = canvas::show(
            ui,
            size,
            self.texture.as_ref(),
            &row,
            res,
            active,
            &mut self.canvas,
        ) {
            self.last_draft = Value::Null;
            self.send("edit", edit);
        } else if !self.locked && !self.fetching && self.video() {
            if self.canvas.is_dragging() && active {
                if let Some(draft) = self.canvas.draft() {
                    if draft != self.last_draft {
                        self.send(
                            "player",
                            json!({"action":"status","image":true,"visual":draft}),
                        );
                        if self.fetching {
                            self.last_draft = draft;
                        }
                    }
                }
            } else if self.live_preview || !self.last_draft.is_null() {
                self.last_draft = Value::Null;
                self.live_preview = false;
                self.player("status", 0);
            }
        }
        if !self.video() && size.y > 170. {
            let r = Rect::from_center_size(before + size / 2. + vec2(0., 51.), vec2(154., 36.));
            if canvas::open_video_button(ui, r) {
                self.open("video_open");
            }
        }
        ui.horizontal_centered(|ui| {
            ui.add_space(6.);
            ui.spacing_mut().item_spacing.x = 3.;
            ui.label(
                RichText::new(clock(self.time))
                    .monospace()
                    .size(14.)
                    .color(ACCENT),
            );
            ui.label(label(format!(" / {}", clock(self.duration))).monospace());
            ui.add_space(8.);
            ui.add_enabled_ui(self.video(), |ui| {
                if tool(ui, "prev", "", "Предыдущий кадр   Влево") {
                    self.player("step", -1);
                }
                if tool(
                    ui,
                    if self.playing { "pause" } else { "play" },
                    "",
                    "Воспроизвести или поставить на паузу   Пробел",
                ) {
                    self.toggle()
                }
                if tool(ui, "next", "", "Следующий кадр   Вправо") {
                    self.player("step", 1);
                }
                controls::divider(ui);
                if tool(ui, "line", "Реплика", "Воспроизвести выделенную реплику")
                {
                    self.send("select", json!({"id":self.selected+1}));
                    self.player("line", 0);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(6.);
                    if ui.available_width() > 88. {
                        ui.checkbox(&mut self.loop_line, "Повтор");
                    }
                });
            });
        });
    }
    fn timeline(&mut self, ui: &mut Ui) {
        let dur = self.duration.max(self.wave_duration).max(self.max_end);
        let count = if self.wave_duration > 0 {
            ((self.peaks.len() as i64 * dur / self.wave_duration) as usize).min(65536)
        } else {
            0
        };
        if count != self.padded.len() {
            self.padded.clear();
            if count > self.peaks.len() {
                self.padded.extend_from_slice(&self.peaks);
                self.padded.resize(count, 0.);
            }
        }
        let peaks = if self.padded.is_empty() {
            &self.peaks
        } else {
            &self.padded
        };
        if let Some(action) = timeline::show(
            ui,
            ui.available_size(),
            &self.rows,
            self.selected,
            self.time,
            dur,
            peaks,
            &mut self.timeline,
        ) {
            match action {
                timeline::Action::Select(i) => {
                    self.grid.refresh(&self.rows, Some(i));
                    self.select(i);
                }
                timeline::Action::Seek(t) => {
                    self.time = t;
                    self.player("seek", t);
                }
                timeline::Action::Edit(i, s, e) => {
                    self.send("edit", json!({"id":i+1,"start_ms":s,"end_ms":e}));
                }
            }
        }
    }
    fn lifecycle(&mut self, ctx: &Context) {
        if self.classic && self.host.get("Kadr.Action") == 0 {
            self.classic = false;
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
        if self.owned
            && !self.classic
            && !self.dialog_open()
            && !self.confirm
            && self.connected
            && !self.quitting
            && !self.locked
            && self.pending == 0
        {
            if self.host.get("Kadr.Update") != 0 {
                if self.dirty {
                    self.fail(
                        "Проект изменён извне. Скопируйте текст и сбросьте правку для обновления.",
                    );
                } else {
                    self.host.set("Kadr.Update", 0);
                    self.host.set("Kadr.Frame", 0);
                    self.send("project_pull", json!({}));
                }
            } else if self.host.get("Kadr.Frame") != 0 {
                self.host.set("Kadr.Frame", 0);
                self.player("status", 0);
            }
        }
        if self.host.get("Kadr.Failed") != 0 {
            self.classic = false;
            self.host.set("Kadr.Failed", 0);
            self.fail("Команда недоступна для текущего проекта или выделения");
        }
        if self.host.editor() {
            self.owned = true;
        }
        if self.owned && !self.host.editor() {
            self.owned = false;
            self.host.set("Kadr.Close", 0);
            self.host.set("Kadr.Action", 0);
            self.host.set("Kadr.Editor", 0);
            self.connected = false;
            self.classic = false;
            self.playing = false;
            if self.quitting {
                self.quitting = false;
                ctx.send_viewport_cmd(ViewportCommand::Close);
                return;
            }
            self.fail("Aegisub закрыт. Нажмите «Подключить», чтобы запустить редактор");
        }
        if self.quitting && self.host.get("Kadr.Close") == 0 {
            self.quitting = false;
        }
        if ctx.input(|i| i.viewport().close_requested())
            && (self.owned || self.dirty || self.locked)
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            if self.classic {
                if self.host.get("Kadr.Action") == 65535 {
                    self.host.set("Kadr.Back", 1);
                }
                return;
            }
            if self.dirty && !self.locked {
                self.closing = true;
            } else if self.owned && !self.locked && !self.quitting {
                self.quit(ctx);
            }
        }
        if self.owned {
            ctx.request_repaint_after(Duration::from_millis(if self.quitting || self.classic {
                50
            } else {
                500
            }));
        }
    }
    pub(crate) fn quit(&mut self, ctx: &Context) {
        if self.host.editor() {
            self.host.set("Kadr.Close", 1);
            self.quitting = true;
            ctx.request_repaint_after(Duration::from_millis(80));
        } else {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
}
impl eframe::App for Studio {
    #[cfg(feature = "smoke")]
    fn raw_input_hook(&mut self, _: &Context, input: &mut RawInput) {
        smoke::input(input);
    }
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.receive(ctx);
        self.update_eyedropper(ctx);
        if !self.cjk_checked && self.dirty && cjk(&self.text) {
            self.ensure_cjk(ctx);
        }
        self.lifecycle(ctx);
        #[cfg(feature = "smoke")]
        self.smoke(ctx);
        let enabled = !eyedropper::active(ctx)
            && !self.dialog_open()
            && self.search.is_none()
            && !self.classic
            && (!self.locked || self.submitting.is_some())
            && self.after.is_none()
            && !self.whisper
            && !self.confirm
            && !self.closing
            && !self.quitting;
        if enabled && !self.classic {
            if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::O)) {
                self.open("project_open");
            }
            if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::Y))
                && !ctx.wants_keyboard_input()
            {
                self.send("editor_redo", json!({}));
            }
            if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::Enter)) {
                self.apply();
            }
            if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::S)) {
                self.save();
            }
            if !ctx.wants_keyboard_input() {
                if ctx.input(|i| i.key_pressed(Key::Space)) {
                    self.toggle();
                }
                for (key, n) in [(Key::ArrowLeft, -1), (Key::ArrowRight, 1)] {
                    if ctx.input(|i| i.key_pressed(key)) {
                        self.player("step", n);
                    }
                }

                if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::Z)) {
                    self.send("editor_undo", json!({}));
                }
            }
            if let Some(path) =
                ctx.input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()))
            {
                let op = match path
                    .extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase()
                    .as_str()
                {
                    "ass" | "ssa" | "srt" | "ttxt" => "project_open",
                    "wav" | "flac" | "aac" | "mp3" | "opus" | "ogg" => "audio_open",
                    _ => "video_open",
                };
                self.send(op, json!({"path":path}));
            }
        }
        TopBottomPanel::top("top")
            .exact_height(42.)
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .inner_margin(Margin::symmetric(12, 0)),
            )
            .show(ctx, |ui| {
                if !enabled {
                    ui.disable()
                }
                self.header(ui);
            });
        if self.classic && self.host.get("Kadr.Action") == 65535 {
            CentralPanel::default().show(ctx, |ui| {
                ui.add_space(ui.available_height() * 0.38);
                ui.vertical_centered(|ui| {
                    ui.heading("Проект открыт в полном редакторе");
                    if primary(ui, "Вернуться в Studio") {
                        self.host.set("Kadr.Back", 1);
                    }
                });
            });
            return;
        }
        TopBottomPanel::bottom("status")
            .exact_height(25.)
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .inner_margin(Margin::symmetric(10, 0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if self.locked || self.classic {
                        ui.spinner();
                    } else {
                        let (r, _) = ui.allocate_exact_size(vec2(8., 8.), Sense::hover());
                        ui.painter().circle_filled(
                            r.center(),
                            3.,
                            if self.error {
                                Color32::LIGHT_RED
                            } else {
                                Color32::from_rgb(125, 215, 164)
                            },
                        );
                    }
                    ui.label(label(short(&self.status, 60)).color(if self.error {
                        Color32::LIGHT_RED
                    } else {
                        MUTED
                    }))
                    .on_hover_text(&self.status);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let file = leaf(self.file("subtitle"));
                        ui.label(label(format!(
                            "{}{}   •   {} репл.",
                            if self.doc["snapshot"]["modified"] == true || self.dirty {
                                "* "
                            } else {
                                ""
                            },
                            if file.is_empty() {
                                "Без имени".into()
                            } else {
                                short(file, 49)
                            },
                            self.rows.len()
                        )));
                    });
                });
            });
        self.actions(ctx, enabled);
        let h = ctx.screen_rect().height();
        TopBottomPanel::bottom("timeline")
            .resizable(true)
            .height_range(114.0..=(h - 455.).clamp(135., 420.))
            .default_height((h * 0.235).clamp(153., 255.))
            .frame(Frame::new().fill(PANEL).inner_margin(0))
            .show(ctx, |ui| {
                if !enabled {
                    ui.disable()
                }
                self.timeline(ui);
            });
        let w = ctx.available_rect().width();
        SidePanel::right("lines")
            .resizable(true)
            .default_width((w * 0.397).max(455.))
            .width_range(455.0..=(w - 457.).max(455.))
            .frame(Frame::new().fill(PANEL).inner_margin(0))
            .show(ctx, |ui| {
                if !enabled || !self.connected {
                    ui.disable()
                }
                self.transcript(ui);
            });
        CentralPanel::default()
            .frame(Frame::new().fill(BG).inner_margin(Margin::symmetric(4, 6)))
            .show(ctx, |ui| {
                if (!enabled && !eyedropper::active(ctx)) || !self.connected {
                    ui.disable()
                }
                self.preview(ui);
            });
        self.draw_extra(ctx);
        if let Some(name) = self.font_picker.show(ctx, &self.fonts) {
            self.format_run(&format!("{{\\fn{name}}}"), "{\\fn}");
        }
        self.auto_edit(ctx);
        self.cue_requests(ctx);
        self.dialogs(ctx);
        self.draw_dialogs(ctx);
        self.draw_panel(ctx);
        self.draw_spelling(ctx);
        self.draw_preferences(ctx);
        self.draw_media(ctx);
        self.action_search(ctx);
        if let Some(args) = self.styles.show(ctx, &self.doc, &self.fonts) {
            self.send("style", args);
        }
    }
}
