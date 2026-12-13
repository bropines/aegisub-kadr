use super::*;
impl Studio {
    pub fn smoke(&mut self, ctx: &Context) {
        use std::sync::atomic::{AtomicU8, Ordering::*};
        static STAGE: AtomicU8 = AtomicU8::new(0);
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
            0 => self.send("project_open", json!({"path":args[1]})),
            1 => self.send("video_open", json!({"path":args[2]})),
            2 => self.select(0),
            3 => {
                assert!(self.host.editor());
                let expected = ["KADR_TEST_WIDTH", "KADR_TEST_HEIGHT"]
                    .map(|k| std::env::var(k).unwrap().parse::<usize>().unwrap());
                assert_eq!(self.texture.as_ref().unwrap().size(), expected);
                assert!(self.doc["snapshot"]["menus"].as_array().unwrap().len() > 5);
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
            9 => self.switch(true),
            #[cfg(windows)]
            10 => {
                if !self.host.visible() {
                    return;
                }
                self.switch(false);
            }
            #[cfg(windows)]
            11 => {
                if self.host.visible() {
                    return;
                }
                assert_eq!(self.text, "Тест Studio");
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
