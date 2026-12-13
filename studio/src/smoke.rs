use super::*;
static STAGE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(90);
thread_local! {
    static POINTER: std::cell::Cell<Pos2> = const {std::cell::Cell::new(Pos2::ZERO)};
    static EXPECTED: std::cell::Cell<[u8;3]> = const {std::cell::Cell::new([0;3])};
}
pub fn input(input: &mut RawInput) {
    let stage = STAGE.load(std::sync::atomic::Ordering::Relaxed);
    if matches!(stage, 60..=62) {
        let pos = POINTER.get() - vec2(0., if stage == 60 { 0. } else { 60. });
        input.events.push(Event::PointerMoved(pos));
        if stage != 61 {
            input.events.push(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: stage == 60,
                modifiers: Default::default(),
            });
        }
    }
    static SCROLLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if stage == 64 && !SCROLLED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        input.events.push(Event::PointerMoved(pos2(324., 205.)));
        input.events.push(Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0., -1.),
            modifiers: Modifiers::CTRL,
        });
    }
    if stage == 55 {
        input.events.push(Event::PointerMoved(POINTER.get()));
    }
    if matches!(stage, 47 | 48 | 52 | 53 | 56 | 57) {
        let pos = POINTER.get();
        input.events.push(Event::PointerMoved(pos));
        input.events.push(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: matches!(stage, 47 | 52 | 56),
            modifiers: Default::default(),
        });
    }
    if matches!(stage, 30 | 31 | 34 | 35) {
        let pos = pos2(129., 58.);
        input.events.push(Event::PointerMoved(pos));
        input.events.push(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: stage == 30 || stage == 34,
            modifiers: Default::default(),
        });
    }
}
impl Studio {
    pub fn smoke(&mut self, ctx: &Context) {
        use std::sync::atomic::Ordering::*;

        let args: Vec<_> = std::env::args().collect();
        if args.len() != 4 {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(100));
        if self.pending != 0 {
            return;
        }
        if self.error {
            panic!("Stage {} Studio: {}", STAGE.load(Relaxed), self.status);
        }
        match STAGE.load(Relaxed) {
            90 => ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(990., 660.))),
            91 => {
                if ctx.screen_rect().width() > 1010. {
                    return;
                }
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
            }
            92 => {
                let Some(img) = ctx.input(|i| {
                    i.events.iter().find_map(|e| {
                        if let Event::Screenshot { image, .. } = e {
                            Some(image.clone())
                        } else {
                            None
                        }
                    })
                }) else {
                    return;
                };
                let bytes = img
                    .pixels
                    .iter()
                    .flat_map(|p| p.to_array())
                    .collect::<Vec<_>>();
                image::save_buffer(
                    format!("{}.empty.png", args[3]),
                    &bytes,
                    img.width() as u32,
                    img.height() as u32,
                    image::ColorType::Rgba8,
                )
                .unwrap();
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(1370., 860.)));
                STAGE.store(0, Relaxed);
                return;
            }
            0 => self.send("project_open", json!({"path":args[1]})),
            1 => self.send("video_open", json!({"path":args[2]})),
            2 => self.select(0),
            3 => {
                assert!(self.host.editor());
                let expected = ["KADR_TEST_WIDTH", "KADR_TEST_HEIGHT"]
                    .map(|k| std::env::var(k).unwrap().parse::<usize>().unwrap());
                assert_eq!(self.texture.as_ref().unwrap().size(), expected);
                assert!(self.doc["snapshot"]["actions"].as_array().unwrap().len() > 100);
                assert!(self.texture.is_some() && self.peaks.len() > 0);
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
            }
            4 => {
                let img = ctx.input(|i| {
                    i.events.iter().find_map(|e| {
                        if let Event::Screenshot { image, .. } = e {
                            Some(image.clone())
                        } else {
                            None
                        }
                    })
                });
                let Some(img) = img else { return };
                let bytes = img
                    .pixels
                    .iter()
                    .flat_map(|p| p.to_array()[..3].to_vec())
                    .collect::<Vec<_>>();
                image::save_buffer(
                    &args[3],
                    &bytes,
                    img.width() as u32,
                    img.height() as u32,
                    image::ColorType::Rgb8,
                )
                .unwrap();
                self.text = "Тест Studio".into();
                self.dirty = true;
                self.select(1);
            }
            5 => {
                assert_eq!(self.selected, 1);
                assert_eq!(self.rows[0]["text"], "Тест Studio");
                self.select(0);
                self.send("editor_undo", json!({}));
            }
            6 => {
                assert_ne!(self.text, "Тест Studio");
                self.send("editor_redo", json!({}));
            }
            7 => {
                assert_eq!(self.text, "Тест Studio");
                self.send("project_save_as", json!({"path":format!("{}.ass",args[3])}));
            }
            8 => {
                if std::path::Path::new(&self.model).is_file() {
                    self.send("transcribe",json!({"model":self.model,"language":"en","vad":true,"backend":std::env::var("KADR_TEST_WHISPER_BACKEND").unwrap_or("auto".into()),"gpu_device":std::env::var("KADR_TEST_GPU_DEVICE").ok().and_then(|v|v.parse::<u8>().ok()).unwrap_or(0),"path":format!("{}.srt",args[3])}));
                }
            }
            9 => {
                let list = self.doc["snapshot"]["actions"].as_array().unwrap();
                eprintln!("Studio commands: {}", list.len());
                let id = list
                    .iter()
                    .find(|a| a["key"] == "subtitle/insert/after")
                    .unwrap()["id"]
                    .as_u64()
                    .unwrap();
                self.run_action(id as usize);
            }
            10 => {
                if self.classic {
                    return;
                }
                assert_eq!(self.rows.len(), 7);
                self.send("editor_undo", json!({}));
            }
            11 => {
                assert_eq!(self.rows.len(), 6);
                self.run_action(65535);
            }
            #[cfg(windows)]
            12 => {
                if !self.host.visible() {
                    return;
                }
                self.host.set("Kadr.Back", 1);
            }
            #[cfg(windows)]
            13 => {
                if self.classic || self.host.visible() {
                    return;
                }
                assert_eq!(self.text, "Тест Studio");
            }
            14 => self.send(
                "style",
                json!({"name":"StudioSmoke","base":"Default","fields":{"Fontsize":49}}),
            ),
            15 => {
                assert!(self.doc["styles"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|a| a["Name"] == "StudioSmoke"));
                self.send("editor_undo", json!({}));
            }
            16 => self.send(
                "tool",
                json!({"name":"project_select","args":{"ids":[1,2]}}),
            ),
            17 => {
                assert_eq!(self.ids(), vec![1, 2]);
                self.send(
                    "batch",
                    json!({"edits":[{"id":1,"actor":"Test"},{"id":2,"actor":"Test"}]}),
                );
            }
            18 => {
                assert_eq!(self.rows[1]["actor"], "Test");
                self.send("editor_undo", json!({}));
            }
            19 => self.send(
                "resample",
                json!({"width":850,"height":480,"stretch":false}),
            ),
            20 => {
                assert_eq!(self.doc["play_res_x"], 850);
                self.send("editor_undo", json!({}));
            }
            21 => self.send("attachment", json!({"action":"add","path":args[3]})),
            22 => {
                let a = &self.doc["snapshot"]["attachments"][0];
                assert_eq!(a["name"], "studio.jpg");
                self.send("extract",json!({"action":"extract","path":format!("{}.copy.jpg",args[3]),"index":0,"size":a["size"],"name":a["name"]}));
            }
            23 => {
                assert_eq!(
                    std::fs::read(&args[3]).unwrap(),
                    std::fs::read(format!("{}.copy.jpg", args[3])).unwrap()
                );
                self.send("editor_undo", json!({}));
            }
            24 => self.send(
                "export",
                json!({"format":"srt","path":format!("{}.export.srt",args[3])}),
            ),
            25 => {
                assert!(!self.fonts.is_empty());
                assert!(std::fs::read_to_string(format!("{}.export.srt", args[3]))
                    .unwrap()
                    .contains("Тест Studio"));
                self.select(0);
                self.status = "Проект синхронизирован".into();
            }
            26..=31 | 34 | 35 => {}
            36 => {
                self.status = "Проект синхронизирован".into();
                self.whisper = true;
            }
            37..=39 => {}
            40 | 32 => ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default())),
            41 | 33 => {
                let Some(img) = ctx.input(|i| {
                    i.events.iter().find_map(|e| {
                        if let Event::Screenshot { image, .. } = e {
                            Some(image.clone())
                        } else {
                            None
                        }
                    })
                }) else {
                    return;
                };
                let bytes = img
                    .pixels
                    .iter()
                    .flat_map(|p| p.to_array())
                    .collect::<Vec<_>>();
                image::save_buffer(
                    format!(
                        "{}.{}.png",
                        args[3],
                        if self.whisper { "speech" } else { "menu" }
                    ),
                    &bytes,
                    img.width() as u32,
                    img.height() as u32,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
            42 => {
                self.whisper = false;
                assert!(self.route_action("subtitle/properties"));
                assert!(self.tools.is_open());
            }
            43 => {
                self.tools = Default::default();
                self.send("studio_media",json!({"action":"dummy","width":640,"height":360,"fps":24,"seconds":20,"rgb":[62,62,69],"pattern":true}));
            }
            44 => {
                assert_eq!(self.doc["snapshot"]["media"]["width"], 640);
                assert_eq!(self.texture.as_ref().unwrap().size(), [640, 360]);
            }
            45 => eyedropper::smoke_begin(ctx, eyedropper::Target::Ink),
            46 | 51 => {
                let Some((point, rgb)) = eyedropper::smoke_sample(ctx) else {
                    return;
                };
                assert_ne!(
                    rgb, [255; 3],
                    "Expected dummy frame background, not white text"
                );
                POINTER.set(point);
                EXPECTED.set(rgb);
            }
            47 | 48 | 52 | 53 | 56 | 57 => {} // raw_input_hook sends press and release
            49 => {
                assert!(!eyedropper::active(ctx));
                assert_eq!(self.ink, EXPECTED.get());
                eprintln!("Studio eyedropper ink RGB {:?}", self.ink);
                self.styles.open(&self.doc, &self.style);
            }
            50 => eyedropper::smoke_begin(ctx, eyedropper::Target::Style("PrimaryColour")),
            54 => {
                assert!(!eyedropper::active(ctx));
                assert!(self.styles.is_open());
                POINTER.set(
                    ctx.data(|d| d.get_temp::<(Pos2, bool)>(Id::new("style-apply")))
                        .unwrap()
                        .0,
                );
            }
            55 => {
                // Click Apply in the restored style window, relative to its live bounds.
                let (pos, enabled) = ctx
                    .data(|d| d.get_temp::<(Pos2, bool)>(Id::new("style-apply")))
                    .unwrap();
                assert!(enabled, "Style apply disabled");
                if POINTER.get() != pos {
                    POINTER.set(pos);
                    return;
                }
            }
            58 => {
                assert!(!self.styles.is_open(), "Sampled style did not apply");
                let style = self.doc["styles"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|s| s["Name"] == self.style)
                    .unwrap();
                let raw = style["PrimaryColour"].as_str().unwrap();
                let [r, g, b, _] =
                    u32::from_str_radix(raw.trim_start_matches("&H").trim_end_matches('&'), 16)
                        .unwrap()
                        .to_le_bytes();
                assert_eq!([r, g, b], EXPECTED.get(), "Style primary colour {raw}");
                eprintln!("Studio eyedropper style RGB {:?}", [r, g, b]);
                self.send("editor_undo", json!({}));
            }
            59 => {
                POINTER.set(
                    ctx.data(|d| d.get_temp::<Pos2>(Id::new("divider-center")))
                        .unwrap(),
                );
                self.cue_time.request_frames();
            }
            60..=62 => {}
            63 => {
                assert!(
                    self.edit_height > 225.,
                    "divider height {}",
                    self.edit_height
                );
                assert!(self.cue_time.frames);
                self.player("seek", 0);
            }
            64 => {
                assert_eq!(self.frame, 0);
            }
            65 => {
                assert_eq!(self.frame, 1);
                self.select(0);
            }
            66 => {
                self.text = r"{\fnArial\fs45\bord2\move(10,20,400,320)}Тест Studio".into();
                self.dirty = true;
            }
            67 => {
                if self.dirty {
                    return;
                }
                assert_eq!(self.rows[0]["text"], self.text);
                self.send("player",json!({"action":"status","image":true,"visual":{"id":1,"text":"preview","raw":true}}));
            }
            68 => {
                assert!(self.live_preview);
                assert_eq!(self.rows[0]["text"], self.text);
                eprintln!("Studio split, auto-apply, frame wheel, live preview OK");
            }
            69 => {
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
            }
            71 => self.save(),
            70 => {
                let Some(img) = ctx.input(|i| {
                    i.events.iter().find_map(|e| {
                        if let Event::Screenshot { image, .. } = e {
                            Some(image.clone())
                        } else {
                            None
                        }
                    })
                }) else {
                    return;
                };
                let bytes = img
                    .pixels
                    .iter()
                    .flat_map(|p| p.to_array())
                    .collect::<Vec<_>>();
                image::save_buffer(
                    format!("{}.frame.png", args[3]),
                    &bytes,
                    img.width() as u32,
                    img.height() as u32,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
            _ => {
                if !self.quitting {
                    self.quit(ctx);
                }
            }
        }
        STAGE.fetch_add(1, Relaxed);
    }
}
