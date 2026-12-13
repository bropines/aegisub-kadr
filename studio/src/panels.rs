use super::*;
use actions::item;

#[derive(Default)]
pub(crate) enum Panel {
    #[default]
    Closed,
    Line {
        effect: String,
        margins: [i32; 3],
        comment: bool,
    },
    Attach {
        remove: Option<usize>,
    },
    Export(usize),
    About,
    Automation,
    Paste {
        buffer: String,
        fields: [bool; 6],
    },
    Dummy {
        width: i32,
        height: i32,
        fps: i32,
        seconds: i32,
        rgb: [u8; 3],
        pattern: bool,
    },
}
impl Studio {
    pub(crate) fn dialog_open(&self) -> bool {
        self.extra.is_open()
            || self.font_picker.is_open()
            || self.prefs.is_open()
            || self.styles.is_open()
            || self.spelling.is_open()
            || self.tools.is_open()
            || self.media.is_open()
            || !matches!(self.panel, Panel::Closed)
    }
    pub(crate) fn ids(&self) -> Vec<usize> {
        if self.grid.marked.is_empty() {
            vec![self.selected + 1]
        } else {
            self.grid.marked.iter().map(|n| n + 1).collect()
        }
    }
    pub(crate) fn grid_select(&mut self, ui: &Ui, i: usize) {
        let mods = ui.input(|i| i.modifiers);
        if (!mods.shift && !mods.ctrl) || self.dirty {
            self.select(i);
            return;
        }
        let mut selection = self.grid.marked.clone();
        selection.insert(self.selected);
        if mods.shift {
            selection = self.grid.range(self.selected, i);
        } else if !selection.insert(i) && selection.len() > 1 {
            selection.remove(&i);
        }
        let ids: Vec<_> = selection.into_iter().map(|j| j + 1).collect();
        self.send("tool", json!({"name":"project_select","args":{"ids":ids}}));
    }
    pub(crate) fn dispatch(&mut self, key: &str, ctx: &Context) {
        if key == "kadr/copy" {
            let text = self
                .ids()
                .iter()
                .filter_map(|&id| self.rows.get(id - 1)?["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n");
            ctx.copy_text(text);
            self.status = "Текст скопирован".into();
            self.error = false;
        } else if let Some(id) = self.doc["snapshot"]["actions"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|a| a["key"] == key)
            .and_then(|a| a["id"].as_u64())
        {
            self.run_action(id as usize);
        } else if !self.route_action(key) {
            self.fail("Команда недоступна");
        }
    }
    pub(crate) fn route_action(&mut self, key: &str) -> bool {
        let tag = match key {
            "edit/style/bold" => "b",
            "edit/style/italic" => "i",
            "edit/style/underline" => "u",
            "edit/style/strikeout" => "s",
            _ => "",
        };
        if !tag.is_empty() {
            self.format_run(&format!("{{\\{tag}1}}"), &format!("{{\\{tag}0}}"));
            return true;
        }
        if self.dirty && key != "app/about" {
            self.defer(crate::After::Route(key.into()));
            return true;
        }
        if self.extra_action(key) || self.open_dialog(key) || self.media_action(key) {
            return true;
        }
        match key {
            "tool/style/manager" => self.styles.open(&self.doc, &self.style),
            "video/open/dummy" => {
                self.panel = Panel::Dummy {
                    width: 1920,
                    height: 1080,
                    fps: 24,
                    seconds: (self.max_end / 1000 + 1).clamp(60, 7200) as i32,
                    rgb: [57, 61, 75],
                    pattern: false,
                }
            }
            "keyframe/open" | "timecode/open" => {
                if let Some(path) = picker::pick(key) {
                    self.send("studio_media", json!({"action":key,"path":path}));
                }
            }
            "subtitle/spellcheck" => self.start_spelling(),
            "kadr/prefs" => self.prefs.open(),
            "am/manager" | "am/meta" => self.panel = Panel::Automation,
            "edit/line/paste/over" => {
                self.panel = Panel::Paste {
                    buffer: String::new(),
                    fields: [true, false, false, false, false, false],
                }
            }
            "app/about" => self.panel = Panel::About,
            "subtitle/open" => self.open("project_open"),
            "subtitle/save" => self.save(),
            "subtitle/save/as" => self.open("project_save_as"),
            "subtitle/close" => self.send("project_close", json!({})),
            "subtitle/new" => self.send("project_new", json!({})),
            "video/open" => self.open("video_open"),
            "audio/open" => self.open("audio_open"),
            "tool/export" => self.panel = Panel::Export(0),
            "subtitle/attachment" => self.panel = Panel::Attach { remove: None },
            "kadr/line" => {
                let Some(row) = self.rows.get(self.selected) else {
                    return true;
                };
                self.panel = Panel::Line {
                    effect: row["effect"].as_str().unwrap_or("").into(),
                    margins: ["margin_l", "margin_r", "margin_v"]
                        .map(|k| row[k].as_str().and_then(|v| v.parse().ok()).unwrap_or(0)),
                    comment: row["comment"] == true,
                };
            }
            "kadr/comment" => {
                let comment = self.rows[self.selected]["comment"] != true;
                let edits = self
                    .ids()
                    .into_iter()
                    .map(|id| json!({"id":id,"comment":comment}))
                    .collect::<Vec<_>>();
                self.send("batch", json!({"edits":edits}));
            }
            "edit/line/delete" => {
                if self.ids().len() < self.rows.len() {
                    self.confirm = true
                } else {
                    self.fail("В проекте должна остаться хотя бы одна реплика")
                }
            }
            "edit/undo" => self.send("editor_undo", json!({})),
            "edit/redo" => self.send("editor_redo", json!({})),
            "video/play" => self.toggle(),
            "video/play/line" => self.player("line", 0),
            "video/stop" => self.player("pause", 0),
            "video/frame/prev" => self.player("step", -1),
            "video/frame/next" => self.player("step", 1),
            _ => return false,
        }
        true
    }
    pub(crate) fn project_menu(&mut self, ui: &mut Ui) {
        ui.set_width(296.);
        ui.spacing_mut().item_spacing.y = 1.;
        for (key, title, hot) in [
            ("subtitle/new", "Новые субтитры", "Ctrl+N"),
            ("subtitle/open", "Открыть субтитры…", "Ctrl+O"),
            ("video/open", "Открыть видео…", ""),
            ("audio/open", "Открыть аудио…", ""),
            ("", "", ""),
            ("subtitle/save", "Сохранить", "Ctrl+S"),
            ("subtitle/save/as", "Сохранить копию ASS…", ""),
            ("tool/export", "Экспорт субтитров…", ""),
            ("audio/save/clip", "Экспорт аудио WAV…", ""),
            ("", "", ""),
            ("subtitle/properties", "Свойства проекта…", ""),
            ("subtitle/attachment", "Вложения…", ""),
            ("kadr/prefs", "Настройки Studio…", ""),
            ("subtitle/close", "Закрыть проект", ""),
        ] {
            if key.is_empty() {
                ui.separator();
                continue;
            }
            if item(ui, key, title, hot) {
                if key == "audio/save/clip" {
                    self.open("wav")
                } else {
                    self.route_action(key);
                }
            }
        }
        ui.separator();
        for (title, codex) in [
            ("Скопировать MCP для Codex", true),
            ("Скопировать MCP в JSON", false),
        ] {
            if item(ui, "am/manager", title, "") {
                let exe = backend::home().join("aegisub-kadr.exe");
                let args = json!(["--live", "--bridge", backend::bridge()]);
                let cfg = if codex {
                    format!("[mcp_servers.aegisub-kadr]\ncommand = {}\nargs = {}\ntool_timeout_sec = 3600",json!(exe),args)
                } else {
                    serde_json::to_string_pretty(
                        &json!({"mcpServers":{"aegisub-kadr":{"command":exe,"args":args}}}),
                    )
                    .unwrap()
                };
                ui.ctx().copy_text(cfg);
                self.status = "Конфигурация MCP скопирована".into();
                self.error = false;
            }
        }
    }
    pub(crate) fn draw_panel(&mut self, ctx: &Context) {
        let title = match self.panel {
            Panel::Closed => return,
            Panel::Automation => "Сценарии автоматизации",
            Panel::Paste { .. } => "Вставить поверх реплик",
            Panel::Line { .. } => "Параметры реплики",
            Panel::Export(_) => "Экспорт субтитров",
            Panel::Attach { .. } => "Вложения проекта",
            Panel::About => "О программе",
            Panel::Dummy { .. } => "Тестовое видео",
        };
        let mut open = true;
        let mut job = None;
        let ids = self.ids();
        Window::new(title).open(&mut open).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER,Vec2::ZERO).show(ctx,|ui|{
   ui.set_width(466.);
   ui.spacing_mut().item_spacing.y=9.;
   match &mut self.panel {
    Panel::Line{effect,margins,comment}=>{
     ui.horizontal(|ui|{ui.label(label(format!("№ {}    {}",self.selected+1,self.style)));ui.checkbox(comment,"Комментарий");});
     ui.separator();
     ui.label("Отступы в пикселях сценария");
     ui.horizontal(|ui|{
      for (v,s) in margins.iter_mut().zip(["Слева","Справа","По вертикали"]){
       ui.label(label(s));ui.add(DragValue::new(v).range(0..=9999));
      }
     });
     ui.label(label("Ноль наследует отступ из стиля"));
     ui.add(TextEdit::singleline(effect).hint_text("Эффект ASS").desired_width(f32::INFINITY));
     if effect.contains([',','\n','\r']){ui.colored_label(Color32::LIGHT_RED,"Эффект не должен содержать запятых и переносов");}
     else if primary(ui,"Применить"){job=Some(("edit",json!({"id":self.selected+1,"margin_l":margins[0],"margin_r":margins[1],"margin_v":margins[2],"comment":comment,"effect":effect})))}
    }
    Panel::Export(n)=>{
     let choices=[("SubRip","srt"),("SubStation Alpha","ssa"),("MPEG-4 Timed Text","ttxt"),("Текст","txt"),("Advanced SubStation Alpha","ass")];
     for (i,(name,ext)) in choices.iter().enumerate(){ui.radio_value(n,i,format!("{name}    .{ext}"));}
     ui.separator();
     ui.label(label("Для сохранения вложений используйте «Сохранить копию ASS». При конвертации могут потеряться оформление и метаданные."));
     if primary(ui,"Выбрать файл…"){
      let ext=choices[*n].1;
      let kind=format!("save_{ext}");if let Some(path)=picker::pick(if ext=="ass"{"project_save_as"}else{&kind}){job=Some(("export",json!({"format":ext,"path":path})))}
     }
    }
    Panel::Attach{remove}=>{
     let entries=self.doc["snapshot"]["attachments"].as_array().map(Vec::as_slice).unwrap_or_default();
     if entries.is_empty(){ui.label(label("В проекте пока нет вложений"));}
     ScrollArea::vertical().max_height(280.).show(ui,|ui|{
      for (i,v) in entries.iter().enumerate(){
       ui.push_id(i,|ui|{
        ui.horizontal(|ui|{
         ui.label(short(v["name"].as_str().unwrap_or(""),23)).on_hover_text(v["name"].as_str().unwrap_or(""));
         ui.label(label(if v["font"]==true{"Шрифт"}else{"Изображение"}));
         ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
          if *remove==Some(i){
           if button(ui,"Отмена"){*remove=None;}
           if button(ui,"Удалить?"){job=Some(("attachment",json!({"action":"remove","index":i,"name":v["name"],"size":v["size"]})))}
          }else{
           if button(ui,"Удалить"){*remove=Some(i);}
           if button(ui,"Извлечь…"){if let Some(path)=picker::pick("extract"){job=Some(("extract",json!({"action":"extract","path":path,"index":i,"name":v["name"],"size":v["size"]}))) }}
          }
         });
        });
        ui.separator();
       });
      }
     });
     ui.label(label("Шрифты и изображения до 16 МиБ. Сохраните проект в ASS, чтобы сохранить вложения."));
     if primary(ui,"Добавить файл…"){if let Some(path)=picker::pick("attachment"){job=Some(("attachment",json!({"action":"add","path":path}))) }}
    }
    Panel::Dummy{width,height,fps,seconds,rgb,pattern}=>{
     ui.label(label("Работайте с субтитрами на цветном фоне без исходного видео."));
     ui.horizontal(|ui|{
        for (x,y) in [(1280,720),(1920,1080),(1080,1920),(3840,2160)]{
            if button(ui,&format!("{x} × {y}")){*width=x;*height=y;}
        }
     });
     Grid::new("placeholder-controls").num_columns(2).show(ui,|ui|{
        for (s,v,r) in [("Ширина",&mut *width,16..=4096),("Высота",&mut *height,16..=4096),("Кадров в секунду",&mut *fps,1..=120),("Длительность, с",&mut *seconds,1..=7200)]{
            ui.label(s);ui.add(DragValue::new(v).range(r));ui.end_row();
        }
     });
     ui.horizontal(|ui|{ui.color_edit_button_srgb(rgb);ui.checkbox(pattern,"Шахматный фон");});
     if primary(ui,"Открыть фон"){job=Some(("studio_media",json!({"action":"dummy","width":width,"height":height,"fps":fps,"seconds":seconds,"rgb":rgb,"pattern":pattern})))}
    }
    Panel::Automation=>{
     ui.set_width(580.);
     ui.label(label("Добавляйте только доверенные скрипты. Код выполняется при загрузке."));
     let scripts=self.doc["snapshot"]["scripts"].as_array().map(Vec::as_slice).unwrap_or_default();
     ScrollArea::vertical().max_height(340.).show(ui,|ui|{
      for global in [false,true]{
       ui.label(RichText::new(if global{"Автозагрузка"}else{"В проекте"}).color(ACCENT));
       let mut count=0;
       for (i,s) in scripts.iter().filter(|v|v["global"]==global).enumerate(){
        count+=1;
        ui.push_id((global,i),|ui|{
         ui.horizontal(|ui|{
          let label=if s["loaded"]==true {WHITE}else{Color32::LIGHT_RED};
          ui.colored_label(label,short(s["name"].as_str().filter(|n|!n.is_empty()).or_else(||s["file"].as_str()).unwrap_or("—"),38)).on_hover_text(format!("{}   {}    {}\n{}",s["file"].as_str().unwrap_or(""),s["author"].as_str().unwrap_or(""),s["version"].as_str().unwrap_or(""),s["description"].as_str().unwrap_or("")));
          ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
           for (action,title) in [("reload","Обновить"),("remove","Отключить")]{
            if global&&action=="remove"{continue}
            if button(ui,title){job=Some(("studio_script",json!({"action":action,"index":i,"global":global,"file":s["file"]})))}
           }
          });
         });
        });
       }
       if count==0{ui.label(label("Нет скриптов"));}
       ui.separator();
      }
     });
     if primary(ui,"Добавить скрипт…"){job=Some(("studio_script",json!({"action":"add"})))}
    }
    Panel::Paste{buffer,fields}=>{
     ui.label(label("Вставьте строки текста или Dialogue из ASS. Одна строка на реплику. Для одной выбранной реплики вставка продолжается ниже."));
     ui.add(TextEdit::multiline(buffer).desired_width(f32::INFINITY).desired_rows(5).hint_text("Ctrl+V"));
     ui.horizontal_wrapped(|ui|{
      for (v,s) in fields.iter_mut().zip(["Текст","Время","Стиль","Актёр","Слой","Эффект"]){ui.checkbox(v,s);}
     });
     match paste_edits(buffer,fields,&ids,self.rows.len()){
      Ok(edits)=>if primary(ui,&format!("Заменить в репликах ({})",edits.len())){job=Some(("batch",json!({"edits":edits})))},
      Err(error)=>{ui.label(label(error));}
     }
    }
    Panel::About=>{
     ui.heading(format!("Kadr Studio {}",env!("CARGO_PKG_VERSION")));
     ui.label("Редактор субтитров на базе Aegisub и whisper.cpp");
     ui.hyperlink_to("Исходники и лицензии","https://github.com/bropines/aegisub-kadr");
    }
    Panel::Closed=>{}
   }
  });
        if !open || job.is_some() || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.panel = Panel::Closed;
        }
        if let Some((op, args)) = job {
            self.send(op, args);
        }
    }
}

fn paste_edits(
    input: &str,
    fields: &[bool; 6],
    ids: &[usize],
    total: usize,
) -> Result<Vec<Value>, &'static str> {
    if !fields.iter().any(|v| *v) {
        return Err("Выберите поля для вставки");
    }
    if ids.is_empty() || input.is_empty() {
        return Err("Вставьте строки для замены");
    }
    let mut edits = vec![];
    for (n, line) in input.lines().enumerate() {
        let id = if ids.len() == 1 {
            ids[0] + n
        } else {
            *ids.get(n).ok_or("Недостаточно выделенных реплик")?
        };
        if id > total {
            return Err("Вставка выходит за конец проекта");
        }
        let mut edit = json!({"id":id});
        if let Some(raw) = line
            .strip_prefix("Dialogue:")
            .or_else(|| line.strip_prefix("Comment:"))
        {
            let parts = raw.trim_start().splitn(10, ',').collect::<Vec<_>>();
            if parts.len() != 10 {
                return Err("Строка ASS неполная");
            }
            if fields[0] {
                edit["text"] = json!(parts[9]);
                edit["raw"] = json!(true);
            }
            if fields[1] {
                edit["start_ms"] = json!(controls::stamp(parts[1]).ok_or("Проверьте начало")?);
                edit["end_ms"] = json!(controls::stamp(parts[2]).ok_or("Проверьте конец")?);
            }
            if fields[2] {
                edit["style"] = json!(parts[3]);
            }
            if fields[3] {
                edit["actor"] = json!(parts[4]);
            }
            if fields[4] {
                edit["layer"] = json!(parts[0].parse::<i32>().map_err(|_| "Проверьте слой")?);
            }
            if fields[5] {
                edit["effect"] = json!(parts[8]);
            }
        } else {
            if fields[1..].iter().any(|v| *v) {
                return Err("Для этих полей нужны строки Dialogue или Comment");
            }
            edit["text"] = json!(line);
            edit["raw"] = json!(true);
        }
        edits.push(edit);
    }
    Ok(edits)
}
#[test]
fn paste_respects_selection_and_commas() {
    let fields = [true, false, false, false, false, false];
    let changes = paste_edits(
        "Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,Я, ты\nB",
        &fields,
        &[1, 3],
        3,
    )
    .unwrap();
    assert_eq!(changes[0]["text"], "Я, ты");
    assert_eq!(changes[1]["id"], 3);
    assert!(paste_edits("one\ntwo", &fields, &[3], 3).is_err());
}
