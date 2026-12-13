use super::*;

// All spans borrow the editor text. Never normalize it: egui maps characters
// in the resulting galley back to cursor positions and selection ranges.
pub fn highlight(mut s: &str, font: FontId, width: f32) -> text::LayoutJob {
    let mut job = text::LayoutJob::default();
    job.wrap.max_width = width;
    let mut push = |part: &str, color| {
        if !part.is_empty() {
            job.append(part, 0., TextFormat::simple(font.clone(), color));
        }
    };
    let command = Color32::from_rgb(113, 200, 255);
    let value = Color32::from_rgb(242, 189, 129);
    let special = Color32::from_rgb(209, 158, 255);
    while !s.is_empty() {
        if let Some(tail) = s.strip_prefix('{') {
            let (mut body, rest) = tail
                .split_once('}')
                .map_or((tail, None), |(a, b)| (a, Some(b)));
            push(
                "{",
                if rest.is_none() {
                    Color32::LIGHT_RED
                } else {
                    special
                },
            );
            let mut parameter = false;
            while !body.is_empty() {
                if let Some(tag) = body.strip_prefix('\\') {
                    let n = if tag.starts_with("fn") {
                        2
                    } else if tag.starts_with('r') {
                        1
                    } else {
                        let prefix =
                            usize::from(matches!(tag.as_bytes().first(), Some(b'1'..=b'4')));
                        prefix
                            + tag[prefix..]
                                .bytes()
                                .take_while(u8::is_ascii_alphabetic)
                                .count()
                    };
                    push(&body[..1 + n], command);
                    body = &tag[n..];
                    parameter = true;
                } else {
                    let n = body.find('\\').unwrap_or(body.len());
                    push(&body[..n], if parameter { value } else { MUTED });
                    body = &body[n..];
                }
            }
            if rest.is_some() {
                push("}", special);
            }
            s = rest.unwrap_or("");
        } else if s.starts_with('\\') {
            let n = if matches!(s.as_bytes().get(1), Some(b'N' | b'n' | b'h' | b'{' | b'}')) {
                2
            } else {
                1
            };
            push(&s[..n], if n == 2 { special } else { WHITE });
            s = &s[n..];
        } else {
            let n = s.find(['{', '\\']).unwrap_or(s.len());
            push(&s[..n], WHITE);
            s = &s[n..];
        }
    }
    job
}

#[test]
fn ass_highlighting_preserves_cursor_offsets() {
    let s = r"{\frx-360\fry-17\fnRounded Mplus 1c Black\fs75\3c&HFFFFFF&\move(556.43,536.58,491.35,553.7)}Побеги бамбука\N150¥{комментарий}{\";
    let j = highlight(s, FontId::proportional(16.), 320.);
    assert_eq!(j.text, s);
    let color = |needle: &str| {
        j.sections
            .iter()
            .find(|x| &s[x.byte_range.clone()] == needle)
            .unwrap()
            .format
            .color
    };
    assert_eq!(color("Побеги бамбука"), WHITE);
    assert_ne!(color(r"\fn"), color("Rounded Mplus 1c Black"));
    assert_ne!(color(r"\3c"), WHITE);
    assert_ne!(color(r"\N"), WHITE);
    assert_eq!(color("комментарий"), MUTED);
}
