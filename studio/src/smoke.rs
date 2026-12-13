use super::*;
impl Studio {
    pub fn smoke(&mut self, ctx: &Context) {
        use std::sync::atomic::{AtomicU8, Ordering::*};
        static STAGE: AtomicU8 = AtomicU8::new(90);
        let args: Vec<_> = std::env::args().collect();
        if args.len() != 4 {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(100));
        if self.pending != 0 {
            return;
        }
        if self.error {
            panic!("Studio: {}", self.status);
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
                self.apply();
            }
            5 => {
                assert_eq!(self.text, "Тест Studio");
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
                    self.send("transcribe",json!({"model":self.model,"language":"en","path":format!("{}.srt",args[3])}));
                }
            }
            9 => {
                let list = self.doc["snapshot"]["actions"].as_array().unwrap();
                eprintln!("Studio commands: {}", list.len());
                let id = list
                    .iter()
                    .find(|a| a["key"] == "edit/line/duplicate")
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
            _ => {
                if !self.quitting {
                    self.quit(ctx);
                }
            }
        }
        STAGE.fetch_add(1, Relaxed);
    }
}
