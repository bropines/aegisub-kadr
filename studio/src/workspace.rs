use super::*;
use controls::{stamp, tool};
impl Studio {
    pub(crate) fn switch(&mut self, classic: bool) {
        if self.classic == classic {
            return;
        }
        if self.dirty {
            self.fail("Примените или сбросьте изменения реплики");
            return;
        }
        if self.locked {
            return;
        }
        if classic {
            if !self.host.editor() {
                self.fail("Откройте Studio с закрытым отдельным Aegisub");
                return;
            }
            if self.playing {
                self.player("pause", 0);
            }
            self.playing = false;
        } else {
            self.host.view(0);
            self.send("project_pull", json!({}));
        }
        self.classic = classic;
    }
    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui|{
 ui.spacing_mut().item_spacing.x=5.;
 let(r,_)=ui.allocate_exact_size(vec2(24.,24.),Sense::hover());
 let p=ui.painter();
 for (i,h) in [7.,13.,20.,10.,15.].iter().enumerate(){let x=r.left()+3.+i as f32*4.;p.vline(x,r.center().y-h/2. ..=r.center().y+h/2.,Stroke::new(2.4_f32,ACCENT));}
 ui.label(RichText::new("Kadr").strong().size(17.));
 ui.add_space(12.);
 for (title,value) in [("Монтаж",false),("Aegisub",true)]{
 let active=self.classic==value;
 let b=ui.add(Button::new(RichText::new(title).color(if active {ACCENT}else{MUTED}).strong()).frame(false).min_size(vec2(78.,32.)));
 if active{ui.painter().hline(b.rect.x_range(),ui.max_rect().bottom()-1.,Stroke::new(2.0_f32,ACCENT));}
 if b.on_hover_cursor(CursorIcon::PointingHand).clicked(){self.switch(value);}
 }
 ui.separator();
 if !self.classic{
            ui.menu_button("Проект", |ui| {
                for (name, cmd) in [
                    ("Новые субтитры", "project_new"),
                    ("Открыть субтитры…", "project_open"),
                    ("Открыть видео…","video_open"),("Открыть аудио…","audio_open"),
                    ("Сохранить копию ASS…", "project_save_as"),
                    ("Экспорт аудио WAV…", "wav"),
                    ("Закрыть проект", "project_close"),
                ] {
                    if button(ui, name) {
                        ui.close_menu();
                        if matches!(cmd, "project_close" | "project_new") {
                            self.send(cmd, json!({}))
                        } else {
                            self.open(cmd)
                        }
                    }
                }
                ui.separator();
                for (title,codex) in [("Скопировать MCP для Codex",true),("Скопировать MCP в JSON",false)]{
                    if button(ui,title){
                        let exe=backend::home().join("aegisub-kadr.exe");
                        let args=json!(["--live","--bridge",backend::bridge()]);
                        let cfg=if codex {
                            format!("[mcp_servers.aegisub-kadr]\ncommand = {}\nargs = {}\ntool_timeout_sec = 3600",json!(exe),args)
                        }else{
                            serde_json::to_string_pretty(&json!({"mcpServers":{"aegisub-kadr":{"command":exe,"args":args}}})).unwrap()
                        };
                        ui.ctx().copy_text(cfg);
                        self.status="Конфигурация MCP скопирована".into();
                        self.error=false;
                        ui.close_menu();
                    }
                }
            });
 if tool(ui,"file","Субтитры","Открыть субтитры   Ctrl+O"){self.open("project_open")}
 if tool(ui,"video","Видео","Открыть видео"){self.open("video_open")}
 if tool(ui,"audio","Аудио","Открыть дорожку"){self.open("audio_open")}
 ui.separator();
 if tool(ui,"undo","","Отменить действие в проекте   Ctrl+Z"){self.send("editor_undo",json!({}));}
 if tool(ui,"redo","","Повторить действие   Ctrl+Y"){self.send("editor_redo",json!({}));}
 ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
 if tool(ui,"save","Сохранить","Сохранить проект   Ctrl+S"){self.save()}
 ui.separator();
 if tool(ui,"mic","Whisper","Создать SRT из открытой аудиодорожки"){self.whisper=true;}
 if tool(ui,"sync",if self.connected{"MCP"}else{"Подключить"},"Обновить из редактора и получить опубликованные изменения агента"){
 self.send(if self.connected{"project_pull"}else{"connect"},json!({}));}
 });
 }else{
 ui.label(label("Полный редактор"));
 ui.with_layout(Layout::right_to_left(Align::Center),|ui|{ui.label(label("Вернитесь в «Монтаж» для обновления проекта"));});
 }
 });
    }
    fn menus(&mut self, ctx: &Context) {
        TopBottomPanel::top("native-menus")
            .exact_height(31.)
            .frame(
                Frame::new()
                    .fill(RAISED)
                    .inner_margin(Margin::symmetric(8, 0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.;
                    for (i, name) in self.doc["snapshot"]["menus"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .enumerate()
                    {
                        let b = ui.add(
                            Button::new(RichText::new(name.as_str().unwrap_or("")).size(13.))
                                .frame(false),
                        );
                        if b.clicked() {
                            self.host
                                .menu(i, (b.rect.left() * ctx.pixels_per_point()) as usize);
                        }
                    }
                });
            });
        let top = (ctx.available_rect().top() * ctx.pixels_per_point()).round() as usize;
        self.host.view(top);
        CentralPanel::default()
            .frame(Frame::new().fill(BG))
            .show(ctx, |_| {});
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
        ui.horizontal(|ui| {
            for (title, edge) in [("Вход", &mut self.start), ("Выход", &mut self.end)] {
                if ui
                    .add(Button::new(RichText::new(title).size(12.)))
                    .on_hover_text("Установить по текущему кадру")
                    .clicked()
                {
                    *edge = clock(self.time);
                    self.dirty = true;
                }
                self.dirty |= ui
                    .add(
                        TextEdit::singleline(edge)
                            .font(TextStyle::Monospace)
                            .desired_width(91.),
                    )
                    .changed();
            }
            if let (Some(a), Some(b)) = (stamp(&self.start), stamp(&self.end)) {
                let dur = b - a;
                ui.label(
                    label(format!("{:.2} с", dur as f64 / 1000.)).color(if dur <= 0 {
                        Color32::LIGHT_RED
                    } else {
                        MUTED
                    }),
                );
            }
        });
        let h = (ui.available_height() - 44.).clamp(52., 102.);
        ScrollArea::vertical()
            .id_salt("edit-text")
            .max_height(h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let out = TextEdit::multiline(&mut self.text)
                    .id_salt(("cue", self.selected))
                    .desired_width(f32::INFINITY)
                    .font(FontId::proportional(16.))
                    .margin(Margin::symmetric(9, 7))
                    .hint_text("Текст реплики или разметка ASS")
                    .min_size(vec2(ui.available_width(), h))
                    .desired_rows(2)
                    .show(ui);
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
            ui.separator();
            let mut color = self.ink;
            if ui
                .color_edit_button_srgb(&mut color)
                .on_hover_text("Цвет выделения или всей реплики")
                .changed()
            {
                self.ink = color;
            }
            if ui
                .add(Button::new("Цвет").frame(false))
                .on_hover_text("Применить выбранный цвет")
                .clicked()
            {
                let [r, g, b] = self.ink;
                self.format_run(&format!("{{\\1c&H{b:02X}{g:02X}{r:02X}&}}"), "{\\1c}");
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(self.dirty, |ui| {
                    if primary(ui, "Применить") {
                        self.apply();
                    }
                    if ui.add(Button::new("Сбросить").frame(false)).clicked() {
                        self.reload();
                    }
                });
            });
        });
    }
    fn format_run(&mut self, left: &str, right: &str) {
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
        self.text.insert_str(end, right);
        self.text.insert_str(start, left);
        self.selection = (0, 0);
        self.dirty = true;
    }
    fn transcript(&mut self, ui: &mut Ui) {
        let h = ui.available_height();
        let size = vec2(ui.available_width(), (h - 195.).max(122.));
        match grid::show(
            ui,
            size,
            &self.rows,
            self.selected,
            self.time,
            &mut self.grid,
        ) {
            Some(grid::Action::Select(i)) => self.select(i),
            Some(grid::Action::Add) => self.send(
                "add",
                json!({"text":"Новая реплика","start_ms":self.time,"end_ms":self.time+2000}),
            ),
            Some(grid::Action::Delete) => {
                if !self.dirty && self.rows.len() > 1 {
                    self.confirm = true;
                }
            }
            None => {}
        }
        ui.separator();
        Frame::new()
            .inner_margin(Margin::symmetric(10, 2))
            .show(ui, |ui| self.editor(ui));
    }
    fn preview(&mut self, ui: &mut Ui) {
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
                    )));
                }
            });
        });
        let mut row = self.rows.get(self.selected).cloned().unwrap_or(Value::Null);
        if let Some(style) = self.doc["styles"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|s| s["Name"] == row["style"])
        {
            row["style_data"] = style.clone();
        }
        let res = [
            self.doc["play_res_x"].as_f64().unwrap_or(1280.) as f32,
            self.doc["play_res_y"].as_f64().unwrap_or(720.) as f32,
        ];
        let active = self.host.get("Kadr.Draft") == 0
            && !self.playing
            && !self.dirty
            && row["comment"] != true
            && row["start_ms"].as_i64().unwrap_or(0) <= self.time
            && self.time < row["end_ms"].as_i64().unwrap_or(0);
        let size = vec2(ui.available_width(), (ui.available_height() - 52.).max(40.));
        let before = ui.cursor().min;
        if let Some(edit) = canvas::show(
            ui,
            size,
            self.texture.as_ref(),
            &row,
            res,
            active,
            &mut self.canvas,
        ) {
            self.send("edit", edit);
        }
        if !self.video() && size.y > 170. {
            let r = Rect::from_center_size(before + size / 2. + vec2(0., 51.), vec2(154., 36.));
            if ui
                .put(
                    r,
                    Button::new(RichText::new("Открыть видео").color(BG).strong())
                        .fill(ACCENT)
                        .corner_radius(8),
                )
                .clicked()
            {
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
                ui.separator();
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
        if self.owned
            && !self.classic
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
            self.fail("Не удалось встроить окно Aegisub");
        }
        if self.host.editor() {
            self.owned = true;
        }
        if self.owned && !self.host.editor() {
            self.owned = false;
            self.host.set("Kadr.Close", 0);
            self.host.view(0);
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
            if self.dirty && !self.locked {
                self.closing = true;
            } else if self.owned && !self.locked && !self.quitting {
                self.quit(ctx);
            }
        }
        if self.owned {
            ctx.request_repaint_after(Duration::from_millis(if self.quitting { 50 } else { 500 }));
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
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.receive(ctx);
        self.lifecycle(ctx);
        #[cfg(feature = "smoke")]
        self.smoke(ctx);
        let enabled =
            !self.locked && !self.whisper && !self.confirm && !self.closing && !self.quitting;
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
            if !ctx.wants_keyboard_input() {
                if ctx.input(|i| i.key_pressed(Key::Space)) {
                    self.toggle();
                }
                for (key, n) in [(Key::ArrowLeft, -1), (Key::ArrowRight, 1)] {
                    if ctx.input(|i| i.key_pressed(key)) {
                        self.player("step", n);
                    }
                }
                if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::S)) {
                    self.save();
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
        if self.classic {
            self.menus(ctx);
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
                    if self.locked {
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
                if !enabled || !self.connected {
                    ui.disable()
                }
                self.preview(ui);
            });
        self.dialogs(ctx);
    }
}
