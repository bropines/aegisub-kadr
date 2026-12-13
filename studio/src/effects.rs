use super::*;
use eframe::egui::text::{CCursor, CCursorRange};

#[derive(Clone, Copy, PartialEq, Default)]
enum Effect {
    #[default]
    Fade,
    Border,
    Shadow,
    Blur,
}
impl Effect {
    fn name(self) -> &'static str {
        match self {
            Self::Fade => "fad",
            Self::Border => "bord",
            Self::Shadow => "shad",
            Self::Blur => "blur",
        }
    }
    fn tag_kind(self, t: &str) -> Option<usize> {
        let tag = t.strip_prefix('\\')?;
        if self == Self::Fade {
            return ["fad", "fade"]
                .iter()
                .any(|key| {
                    tag.strip_prefix(key)
                        .is_some_and(|s| s.trim().starts_with('('))
                })
                .then_some(0);
        }
        let (axis, tag) = if matches!(self, Self::Border | Self::Shadow) {
            match tag.as_bytes().first() {
                Some(b'x') => (1, &tag[1..]),
                Some(b'y') => (2, &tag[1..]),
                _ => (0, tag),
            }
        } else {
            (0, tag)
        };
        let arg = tag.strip_prefix(self.name())?.trim();
        (arg.is_empty() || arg.parse::<f32>().is_ok_and(f32::is_finite)).then_some(axis)
    }
}

#[derive(Clone, Copy, Default)]
struct Settings {
    effect: Effect,
    entry: u32,
    exit: u32,
    width: [f32; 3],
}
impl Settings {
    fn tag(self) -> String {
        let effect = self.effect;
        if effect == Effect::Fade {
            format!(r"\fad({},{})", self.entry, self.exit)
        } else {
            format!(r"\{}{}", effect.name(), self.width[effect as usize - 1])
        }
    }
    fn initial(line: &str, cursor: usize) -> Self {
        let mut settings = Self {
            width: [2., 2., 1.],
            ..Default::default()
        };
        let mut visible = false;
        let mut offset = 0;
        for text in line.split_inclusive('}') {
            let Some((before, block)) = text.split_once('{') else {
                continue;
            };
            offset += before.chars().count();
            visible |= offset > cursor;
            let block = block.trim_end_matches('}');
            offset += block.chars().count() + 2;
            let _ = tokens(block, |t| {
                if Effect::Fade.tag_kind(t).is_some() {
                    if let Some((a, b)) = t
                        .strip_prefix(r"\fad(")
                        .and_then(|s| s.strip_suffix(')'))
                        .and_then(|s| s.split_once(','))
                    {
                        settings.entry = a.trim().parse().unwrap_or(0);
                        settings.exit = b.trim().parse().unwrap_or(0);
                    }
                }
                if !visible {
                    for (i, key) in [r"\bord", r"\shad", r"\blur"].iter().enumerate() {
                        if let Some(value) = t
                            .strip_prefix(key)
                            .and_then(|s| s.parse::<f32>().ok())
                            .filter(|f| f.is_finite())
                        {
                            settings.width[i] = value.clamp(0., 100.);
                        }
                    }
                }
            });
        }
        settings
    }
}

// Split direct tags only. A transform may contain other tags and parentheses.
fn tokens(s: &str, mut visit: impl FnMut(&str)) -> Result<(), &'static str> {
    let mut start = 0;
    let mut depth = 0;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth > 0 => depth -= 1,
            '\\' if depth == 0 => {
                if i > start {
                    visit(&s[start..i]);
                }
                start = i;
            }
            _ => {}
        }
    }
    if depth != 0 && s.contains('\\') {
        return Err("Проверьте скобки в тегах ASS");
    }
    if start < s.len() {
        visit(&s[start..]);
    }
    Ok(())
}

fn byte_at(line: &str, pos: usize) -> usize {
    line.char_indices().nth(pos).map_or(line.len(), |(i, _)| i)
}
fn edit(
    line: &str,
    range: (usize, usize),
    settings: Settings,
) -> Result<(String, (usize, usize)), &'static str> {
    let effect = settings.effect;
    let selected = range.0 < range.1 && effect != Effect::Fade;
    let (a, b) = if selected {
        (byte_at(line, range.0), byte_at(line, range.1))
    } else {
        (0, line.len())
    };
    let mut left = a;
    // Include adjacent opening overrides, never bisect an ASS block.
    while line[..left].ends_with('}') {
        left = line[..left].rfind('{').ok_or("Проверьте разметку ASS")?;
    }
    let tag = settings.tag();
    let mut current = [None::<String>, None, None];
    let mut result = String::new();
    let mut cursor = 0;
    let mut pending = true;
    let mut restored = false;
    let mut first = None;
    let mut last = 0;
    while cursor < line.len() {
        if line[cursor..].starts_with('{') {
            let end = cursor + line[cursor..].find('}').ok_or("Незакрытый блок ASS")? + 1;
            if (cursor < a && a < end) || (cursor < b && b < end) {
                return Err("Выделение пересекает границу тега ASS");
            }
            let raw = &line[cursor + 1..end - 1];
            if raw.contains('{') {
                return Err("Проверьте вложенные скобки ASS");
            }
            let mut kept = String::new();
            tokens(raw, |t| {
                let reset = t.starts_with(r"\r");
                if reset {
                    current.fill(None);
                }
                // Static overrides must precede transforms, or they hide the animation.
                if pending
                    && cursor >= left
                    && cursor < b
                    && t.starts_with(r"\t(")
                    && effect != Effect::Fade
                {
                    kept.push_str(&tag);
                    pending = false;
                }
                if let Some(axis) = effect.tag_kind(t) {
                    if cursor >= b {
                        if axis == 0 {
                            restored = true;
                        } else {
                            current[axis] = None;
                        }
                        kept.push_str(t);
                        return;
                    }
                    if axis == 0 {
                        current.fill(None);
                    }
                    current[axis] = Some(t.to_owned());
                    if cursor >= left && cursor < b {
                        return;
                    }
                }
                if reset && effect != Effect::Fade {
                    if cursor >= b {
                        restored = true;
                    }
                    if cursor >= left && cursor < b {
                        pending = true;
                    }
                }
                kept.push_str(t);
            })?;
            if !kept.is_empty() || raw.is_empty() {
                result.push('{');
                result.push_str(&kept);
                result.push('}');
            }
            cursor = end;
            continue;
        }
        let mut end = cursor + line[cursor..].find('{').unwrap_or(line.len() - cursor);
        for edge in [left, b] {
            if cursor < edge {
                end = end.min(edge);
            }
        }
        if cursor >= left && cursor < b {
            if pending {
                result.push_str(&format!("{{{tag}}}"));
                pending = false;
            }
            first.get_or_insert_with(|| result.chars().count());
            last = result.len() + (end - cursor);
        } else if cursor >= b && !restored && selected {
            // Restore before following axis overrides or transforms.
            let mut reset = String::from("{");
            if current[0].is_none() {
                reset.push('\\');
                reset.push_str(effect.name());
            }
            for previous in current.iter().flatten() {
                reset.push_str(previous);
            }
            reset.push('}');
            result.insert_str(last, &reset);
            restored = true;
        }
        result.push_str(&line[cursor..end]);
        cursor = end;
    }
    let start = first.ok_or("Добавьте текст реплики")?;
    let selection = if selected {
        (start, result[..last].chars().count())
    } else {
        (0, 0)
    };
    Ok((result, selection))
}

impl Studio {
    pub(crate) fn effects_button(&mut self, ui: &mut Ui) {
        let response = ui
            .add(Button::new("Эффекты").frame(false))
            .on_hover_text("Появление и затухание, границы, тень и размытие");
        let popup = response.id.with("effects");
        let key = popup.with("values");
        if response.clicked() {
            let cursor = if self.selection.0 < self.selection.1 {
                self.selection.0
            } else {
                0
            };
            let values = Settings::initial(&self.text, cursor);
            ui.data_mut(|d| d.insert_temp(key, values));
            ui.memory_mut(|m| m.toggle_popup(popup));
        }
        let side = if response.rect.top() > ui.ctx().screen_rect().center().y {
            AboveOrBelow::Above
        } else {
            AboveOrBelow::Below
        };
        popup_above_or_below_widget(
            ui,
            popup,
            &response,
            side,
            PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                let mut values = ui.data(|d| d.get_temp::<Settings>(key)).unwrap_or_default();
                ui.set_width(334.);
                ui.spacing_mut().item_spacing = vec2(5., 6.);
                ui.horizontal_wrapped(|ui| {
                    for (id, name, hint) in [
                        (
                            Effect::Fade,
                            "Появление и затухание",
                            "Плавно показать и скрыть реплику. Заменяет fad и fade.",
                        ),
                        (
                            Effect::Border,
                            "Границы",
                            "Толщина контура текста в пикселях",
                        ),
                        (
                            Effect::Shadow,
                            "Тень",
                            "Смещение тени по обеим осям в пикселях",
                        ),
                        (
                            Effect::Blur,
                            "Размытие",
                            "Гауссово размытие краёв текста в пикселях",
                        ),
                    ] {
                        ui.selectable_value(&mut values.effect, id, name)
                            .on_hover_text(hint);
                    }
                });
                ui.separator();
                ui.spacing_mut().slider_width = 156.;
                if values.effect == Effect::Fade {
                    ui.label(label("Вся реплика · 0 мс отключает переход"));
                    for (name, value) in [
                        ("Появление", &mut values.entry),
                        ("Затухание", &mut values.exit),
                    ] {
                        ui.horizontal(|ui| {
                            ui.add_sized(vec2(90., 20.), Label::new(name));
                            ui.add(
                                Slider::new(value, 0..=3000)
                                    .suffix(" мс")
                                    .clamping(SliderClamping::Never),
                            )
                            .on_hover_text("Нажмите на число для ручного ввода в миллисекундах");
                        });
                    }
                } else {
                    ui.label(label(if self.selection.0 < self.selection.1 {
                        "Выделенный текст"
                    } else {
                        "Вся реплика"
                    }));
                    let i = values.effect as usize - 1;
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            vec2(90., 20.),
                            Label::new(["Толщина", "Смещение", "Радиус"][i]),
                        );
                        ui.add(
                            Slider::new(&mut values.width[i], 0.0..=24.)
                                .step_by(0.1)
                                .suffix(" пкс")
                                .clamping(SliderClamping::Never),
                        )
                        .on_hover_text(
                            "Нажмите на число для точного значения. 0 отключает эффект.",
                        );
                        values.width[i] = values.width[i].clamp(0., 100.);
                    });
                }
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{{{}}}", values.tag()))
                            .monospace()
                            .color(ACCENT),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary(ui, "Применить") {
                            match edit(&self.text, self.selection, values) {
                                Err(reason) => self.fail(reason),
                                Ok((text, selection)) => {
                                    self.dirty |= text != self.text;
                                    self.text = text;
                                    self.selection = selection;
                                    if let Some(id) =
                                        ui.data(|d| d.get_temp::<Id>(Id::new("kadr-cue-text")))
                                    {
                                        if let Some(mut state) = TextEdit::load_state(ui.ctx(), id)
                                        {
                                            state.cursor.set_char_range(Some(CCursorRange::two(
                                                CCursor::new(selection.0),
                                                CCursor::new(selection.1),
                                            )));
                                            state.store(ui.ctx(), id);
                                        }
                                    }
                                }
                            }
                            ui.memory_mut(|m| m.close_popup());
                        }
                    });
                });
                ui.data_mut(|d| d.insert_temp(key, values));
            },
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn effect(effect: Effect) -> Settings {
        Settings {
            effect,
            width: [2., 3., 1.5],
            ..Default::default()
        }
    }
    #[test]
    fn line_fade_replaces_both_syntaxes_and_keeps_transforms() {
        let text = r"{\fad(120,50)\b1\t(0,200,\blur4\clip(1,2,3,4))}Текст{\fade(1,2,3,4,5,6,7)}!";
        let (s, _) = edit(text, (3, 6), effect(Effect::Fade)).unwrap();
        assert_eq!(s, r"{\b1\t(0,200,\blur4\clip(1,2,3,4))}{\fad(0,0)}Текст!");
        assert_eq!(edit(&s, (0, 0), effect(Effect::Fade)).unwrap().0, s);
    }
    #[test]
    fn direct_replacements_preserve_animations_and_reset_styles() {
        let text = r"{\bord1\xbord4\ybord3\t(0,120,\bord9)}Привет{\rOther\bord6}!";
        let (s, _) = edit(text, (0, 0), effect(Effect::Border)).unwrap();
        assert_eq!(s, r"{\bord2\t(0,120,\bord9)}Привет{\rOther}{\bord2}!");
        assert_eq!(edit(&s, (0, 0), effect(Effect::Border)).unwrap().0, s);
    }
    #[test]
    fn selection_uses_unicode_and_restores_prior_state() {
        let text = r"{\shad7}АБ🙂Г";
        let start = r"{\shad7}А".chars().count();
        let (s, range) = edit(text, (start, start + 2), effect(Effect::Shadow)).unwrap();
        assert_eq!(s, r"{\shad7}А{\shad3}Б🙂{\shad7}Г");
        assert_eq!(edit(&s, range, effect(Effect::Shadow)).unwrap().0, s);
        assert!(edit(text, (2, 6), effect(Effect::Shadow)).is_err());
    }
    #[test]
    fn axis_restoration_precedes_following_overrides() {
        let text = r"{\bord5\xbord6}A{\xbord7}B";
        let a = text.find('A').unwrap();
        let (s, _) = edit(text, (a, a + 1), effect(Effect::Border)).unwrap();
        assert_eq!(s, r"{\bord2}A{\bord5}{\xbord7}B");
    }
    #[test]
    fn selection_preserves_other_tags_and_no_duplicate_restoration() {
        let (s, _) = edit(r"Test{\blur3}rest", (0, 4), effect(Effect::Blur)).unwrap();
        assert_eq!(s, r"{\blur1.5}Test{\blur3}rest");
        assert_eq!(
            edit("ABC", (1, 2), effect(Effect::Blur)).unwrap().0,
            r"A{\blur1.5}B{\blur}C"
        );
    }
}
