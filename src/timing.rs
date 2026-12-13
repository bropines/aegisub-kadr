//! Timing and karaoke tools. All times are milliseconds unless a field ends in _cs.
//! The caller owns undo/history. Every batch is validated before ASS is replaced.
use crate::ass;
use serde_json::{json, Value};
use std::collections::HashSet;
type Res<T> = Result<T, String>;
const MAX: i64 = 3_599_999_990;
const LIMIT: usize = 200_000;
pub fn tools() -> Vec<Value> {
    let int = json!({"type":"integer","minimum":0,"maximum":MAX});
    let signed = json!({"type":"integer","minimum":-MAX,"maximum":MAX});
    let num = json!({"type":"number","exclusiveMinimum":0});
    let array = json!({"type":"array","items":int,"minItems":1});
    let ids = json!({"type":"array","items":{"type":"integer","minimum":1},"uniqueItems":true,"minItems":1});
    let kind = json!({"enum":["k","K","kf","ko"],"type":"string"});
    let mut out = vec![];
    let mut add = |name: &str, description: &str, props: Value, required: &[&str]| {
        let mut props = props;
        let mut desc = description.to_string();
        if props.get("ids").is_some() && !required.contains(&"ids") {
            desc.push_str(" IDs are 1-based. Omitted ids select all non-comment lines.");
        }
        if name.starts_with("timing_snap")
            || name == "timing_shift"
            || name == "timing_scale"
            || name == "timing_align_to_silence"
        {
            props["which"] = json!({"type":"string","enum":["start","end","both"]})
        }
        out.push(json!({"name":name,"description":desc,"inputSchema":{"type":"object","properties":props,"required":required,"additionalProperties":false}}));
    };
    let clock = json!({"fps":num,"timecodes_ms":array});
    add("karaoke_styles","List or create missing Karaoke, Translation and Furigana styles. Never overwrites existing styles.",json!({"prefix":{"type":"string"},"create":{"type":"boolean"}}),&[]);
    add("karaoke_template","Preview or append one timed event per positive-duration syllable. Substitutes $syl (plain text) and $sdur (centiseconds). Source stays intact. No Lua evaluation.",json!({"ids":ids,"template":{"type":"string"},"style":{"type":"string"},"apply":{"type":"boolean"}}),&["ids","template"]);
    add(
        "timing_read_silence",
        "Parse supplied FFmpeg silencedetect log text into silence intervals in milliseconds.",
        json!({"text":{"type":"string"}}),
        &["text"],
    );
    add("timing_align_lines_to_silence","Preview starts pushed out of supplied silent intervals, sorted [start_ms,end_ms] pairs. Preserve durations unless keep_end. Pass apply:true to edit.",json!({"ids":ids,"silences":{"type":"array","minItems":1,"items":{"type":"array","items":int,"minItems":2,"maxItems":2}},"max_shift_ms":int,"apply":{"type":"boolean"},"keep_end":{"type":"boolean"}}),&["silences"]);
    for (name, k, desc) in [
        (
            "timing_frame_from_ms",
            "ms",
            "Find zero-based frame containing ms. Supply fps or sorted frame starts timecodes_ms.",
        ),
        (
            "timing_ms_from_frame",
            "frame",
            "Get frame start ms. Supply fps or sorted frame starts timecodes_ms.",
        ),
    ] {
        let mut p = clock.clone();
        p[k] = int.clone();
        add(name, desc, p, &[k]);
    }
    add("timing_read_timecodes","Parse inline Matroska timecodes v1 or v2. For v1 supply frame_count to include trailing default-rate frames.",json!({"text":{"type":"string"},"frame_count":int}),&["text"]);
    add(
        "timing_write_timecodes",
        "Return Matroska v2 text from timecodes_ms or fps + frame_count.",
        json!({"timecodes_ms":array,"fps":num,"frame_count":int}),
        &[],
    );
    add(
        "timing_read_keyframes",
        "Parse inline Aegisub keyframes text to sorted frame numbers.",
        json!({"text":{"type":"string"}}),
        &["text"],
    );
    add(
        "timing_shift",
        "Add signed offset_ms to start/end. Negative results fail the entire batch.",
        json!({"ids":ids,"offset_ms":signed}),
        &["offset_ms"],
    );
    add(
        "timing_scale",
        "Multiply times around anchor_ms (default 0) by factor.",
        json!({"ids":ids,"factor":num,"anchor_ms":int}),
        &["factor"],
    );
    add(
        "timing_set_durations",
        "Clamp durations with min_ms and/or max_ms, keeping starts.",
        json!({"ids":ids,"min_ms":int,"max_ms":int}),
        &[],
    );
    add("timing_fix","Chronologically separate selected lines by gap_ms (default 0). Trim previous end or push next start to retain min_ms (default 10).",json!({"ids":ids,"gap_ms":int,"min_ms":int}),&[]);
    add(
        "timing_snap_to_frames",
        "Snap to nearest frame starts using fps or timecodes_ms. ASS times round to 10ms.",
        json!({"ids":ids,"fps":num,"timecodes_ms":array}),
        &[],
    );
    add("timing_snap_to_keyframes","Snap within tolerance_ms (default 100) to keyframe numbers converted with fps or timecodes_ms.",json!({"ids":ids,"fps":num,"timecodes_ms":array,"keyframes":array,"tolerance_ms":int}),&["keyframes"]);
    add("timing_align_to_silence","Snap starts to silence ends and ends to silence starts within tolerance_ms (default 100). Supply measured [start_ms,end_ms] pairs. No audio decoding.",json!({"ids":ids,"silences":{"type":"array","minItems":1,"items":{"type":"array","items":int,"minItems":2,"maxItems":2}},"tolerance_ms":int}),&["silences"]);
    add("qc_cps","Read per-line visible non-space character counts and characters per second excluding tags and drawings.",json!({"ids":ids}),&[]);
    add("qc_overlaps","Report overlapping pairs. Optional same_layer restricts comparison to one layer at a time.",json!({"ids":ids,"same_layer":{"type":"boolean"}}),&[]);
    add("qc_check","Report invalid or short/long times, overlaps, high CPS, empty text, undefined styles, long lines and broken braces. Defaults: 500..7000 ms, 20 CPS and 42 characters.",json!({"ids":ids,"min_ms":int,"max_ms":int,"max_cps":num,"max_chars":int,"same_layer":{"type":"boolean"}}),&[]);
    let split = json!({"ids":ids,"mode":{"type":"string","enum":["marker","word","char"]},"marker":{"type":"string","minLength":1},"kind":kind,"weights":{"type":"string","enum":["char","equal"]}});
    add(
        "karaoke_split",
        "Preview syllables. Default marker |, or split by word or Unicode scalar.",
        split.clone(),
        &[],
    );
    add(
        "karaoke_auto_timings",
        "Preview duration allocation in centiseconds, weighted by visible characters or equally.",
        split.clone(),
        &[],
    );
    add("karaoke_generate","Insert karaoke tags fitted to each event. Use | markers, word or char mode. Refuses existing karaoke.",split,&["ids"]);
    add(
        "karaoke_get",
        "Read karaoke tags, text and absolute syllable times.",
        json!({"ids":ids}),
        &[],
    );
    add(
        "karaoke_export",
        "Export timed syllables as JSON and tab-separated text.",
        json!({"ids":ids}),
        &[],
    );
    add("karaoke_set_timings","Replace durations of existing karaoke tags with one durations_ms value per syllable, rounded to centiseconds.",json!({"ids":ids,"durations_ms":array}),&["ids","durations_ms"]);
    add(
        "karaoke_retime",
        "Fit existing syllable durations proportionally to each event.",
        json!({"ids":ids}),
        &["ids"],
    );
    add(
        "karaoke_shift",
        "Add signed offset_ms to each karaoke duration, floored at zero.",
        json!({"ids":ids,"offset_ms":signed}),
        &["ids", "offset_ms"],
    );
    add(
        "karaoke_scale",
        "Multiply karaoke durations by factor.",
        json!({"ids":ids,"factor":num}),
        &["ids", "factor"],
    );
    add(
        "karaoke_set_kind",
        "Change duration tag kind without disturbing other overrides.",
        json!({"ids":ids,"kind":kind}),
        &["ids", "kind"],
    );
    add(
        "karaoke_remove",
        "Remove only karaoke timing tags, retaining text and other overrides.",
        json!({"ids":ids}),
        &["ids"],
    );
    out
}

fn valid(n: i64) -> Res<i64> {
    if (0..=MAX).contains(&n) {
        Ok(n)
    } else {
        Err("Time out of range".into())
    }
}
fn number(v: &Value) -> Res<i64> {
    valid(v.as_i64().ok_or("Expected nonnegative integer")?)
}
fn arg(a: &Value, key: &str, d: i64) -> Res<i64> {
    a.get(key).map(number).unwrap_or(Ok(d))
}
fn offset(a: &Value) -> Res<i64> {
    a["offset_ms"]
        .as_i64()
        .filter(|x| (-MAX..=MAX).contains(x))
        .ok_or_else(|| "Invalid offset_ms".into())
}
fn positive(v: &Value) -> Res<f64> {
    v.as_f64()
        .filter(|n| *n > 0.)
        .ok_or_else(|| "Expected positive number".into())
}
fn array(v: &Value) -> Res<&Vec<Value>> {
    v.as_array()
        .filter(|a| !a.is_empty())
        .ok_or_else(|| "Expected nonempty array".into())
}
fn sorted(values: Vec<i64>) -> Res<Vec<i64>> {
    if values.is_empty() || values.windows(2).any(|p| p[0] >= p[1]) {
        return Err("Expected strictly increasing timestamps".into());
    }
    Ok(values)
}
fn rate(s: &str) -> Res<f64> {
    s.trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && *n > 0.)
        .ok_or_else(|| "Invalid frame rate".into())
}
fn count(a: &Value, d: usize) -> Res<usize> {
    let n = arg(a, "frame_count", d as i64)? as usize;
    if !(1..=LIMIT).contains(&n) {
        return Err(format!("Expected frame_count in 1..={LIMIT}"));
    }
    Ok(n)
}
fn timecodes(a: &Value) -> Res<Vec<i64>> {
    let mut lines = a["text"]
        .as_str()
        .ok_or("Expected text")?
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'));
    let first = lines.next().ok_or("Empty timecodes")?;
    let Some(base) = first.to_ascii_lowercase().strip_prefix("assume ").map(rate) else {
        let mut values = vec![];
        for line in std::iter::once(first).chain(lines) {
            if values.len() == LIMIT {
                return Err("Too many frame starts".into());
            }
            let ms = line.parse::<f64>().map_err(|_| "Invalid v2 timestamp")?;
            if !(0.0..=MAX as f64).contains(&ms) {
                return Err("Invalid v2 timestamp".into());
            }
            values.push(ms.round() as i64);
        }
        return sorted(values);
    };
    let base = base?;
    let mut rates = vec![];
    for line in lines {
        let mut cols = line.split(',').map(str::trim);
        let mut index = || {
            cols.next()
                .and_then(|v| v.parse::<usize>().ok())
                .ok_or("Invalid v1 frame range")
        };
        let start = index()?;
        let end = index()?;
        let rate = rate(cols.next().ok_or("Missing frame rate")?)?;
        if cols.next().is_some() || start < rates.len() || end < start || end >= LIMIT {
            return Err("Invalid v1 frame ranges".into());
        }
        rates.resize(start, base);
        rates.resize(end + 1, rate);
    }
    let n = count(a, rates.len())?;
    if n < rates.len() {
        return Err("frame_count truncates v1 ranges".into());
    }
    rates.resize(n, base);
    let mut t: f64 = 0.;
    sorted(
        rates
            .into_iter()
            .map(|r| {
                let v = valid(t.round() as i64);
                t += 1000. / r;
                v
            })
            .collect::<Res<_>>()?,
    )
}
enum Clock {
    Cfr(f64),
    Vfr(Vec<i64>),
}
impl Clock {
    fn new(a: &Value) -> Res<Self> {
        if let Some(t) = a.get("timecodes_ms") {
            if a.get("fps").is_some() {
                return Err("Use fps or timecodes_ms".into());
            }
            return Ok(Self::Vfr(sorted(
                array(t)?.iter().map(number).collect::<Res<_>>()?,
            )?));
        }
        Ok(Self::Cfr(positive(&a["fps"])?))
    }
    fn ms(&self, n: i64) -> Res<i64> {
        match self {
            Self::Cfr(f) => valid((n as f64 * 1000. / f).round() as i64),
            Self::Vfr(v) => v
                .get(n as usize)
                .copied()
                .ok_or("Frame outside timecodes".into()),
        }
    }
    fn frame(&self, t: i64) -> Res<i64> {
        match self {
            Self::Cfr(f) => valid((((t as f64 + 0.5) * f / 1000.).ceil() as i64).saturating_sub(1)),
            Self::Vfr(v) => v
                .partition_point(|x| *x <= t)
                .checked_sub(1)
                .map(|i| i as i64)
                .ok_or("Before first timecode".into()),
        }
    }
    fn nearest(&self, t: i64) -> Res<i64> {
        match self {
            Self::Cfr(f) => self.ms(valid((t as f64 * f / 1000.).round() as i64)?),
            Self::Vfr(v) => {
                if t > *v.last().unwrap() {
                    return Err("Supply timecodes through the last boundary".into());
                }
                Ok(near(v, t, MAX))
            }
        }
    }
}
fn near(values: &[i64], t: i64, limit: i64) -> i64 {
    let idx = values.partition_point(|x| *x < t);
    values[idx.saturating_sub(1)..]
        .iter()
        .take(2)
        .min_by_key(|x| (**x - t).abs())
        .copied()
        .filter(|x| (*x - t).abs() <= limit)
        .unwrap_or(t)
}
fn rows(doc: &mut String, a: &Value) -> Res<Vec<Value>> {
    let mut ids = HashSet::new();
    if let Some(selection) = a.get("ids") {
        for id in array(selection)? {
            let n = number(id)?;
            if n == 0 || !ids.insert(n) {
                return Err("Invalid or duplicate ID".into());
            }
        }
    }
    let mut offset = 0;
    let mut result = vec![];
    loop {
        let page = ass::run("ass_read", &json!({"offset":offset,"limit":500}), doc)?;
        for row in page["lines"].as_array().unwrap() {
            if if a.get("ids").is_some() {
                ids.remove(&row["id"].as_i64().unwrap())
            } else {
                row["comment"] == false
            } {
                result.push(row.clone())
            }
        }
        offset += 500;
        if offset >= page["total"].as_u64().unwrap() {
            break;
        }
    }
    if !ids.is_empty() {
        return Err("Unknown event ID".into());
    }
    Ok(result)
}
fn bounds(r: &Value) -> (i64, i64) {
    (
        r["start_ms"].as_i64().unwrap(),
        r["end_ms"].as_i64().unwrap(),
    )
}
fn text(r: &Value) -> &str {
    r["text"].as_str().unwrap()
}
fn apply(doc: &mut String, edits: Vec<Value>) -> Res<Value> {
    if edits.is_empty() {
        return Ok(json!({"updated":0}));
    }
    ass::run("ass_edit", &json!({"edits":edits}), doc)
}
fn change(name: &str, a: &Value, rows: &mut [Value], doc: &mut String) -> Res<Value> {
    let which = a
        .get("which")
        .map_or(Some("both"), Value::as_str)
        .ok_or("Invalid which")?;
    if !matches!(which, "both" | "start" | "end") {
        return Err("Expected which start, end or both".into());
    }
    let tolerance = arg(a, "tolerance_ms", 100)?;
    let anchor = arg(a, "anchor_ms", 0)?;
    let min = arg(a, "min_ms", 10)?;
    let max = arg(a, "max_ms", MAX)?;
    if min > max || min < 1 {
        return Err("Invalid min_ms/max_ms".into());
    }
    let gap = arg(a, "gap_ms", 0)?;
    let clock = if name.starts_with("timing_snap") {
        Some(Clock::new(a)?)
    } else {
        None
    };
    let mut starts = vec![];
    let mut ends = vec![];
    match name {
        "timing_snap_to_keyframes" => {
            for f in array(&a["keyframes"])? {
                starts.push(clock.as_ref().unwrap().ms(number(f)?)?)
            }
            starts.sort_unstable();
            ends = starts.clone();
        }
        "timing_align_to_silence" => {
            for span in array(&a["silences"])? {
                if array(span)?.len() != 2 {
                    return Err("Expected [start,end] pairs".into());
                }
                let s = number(&span[0])?;
                let e = number(&span[1])?;
                if e <= s {
                    return Err("Invalid silence range".into());
                }
                starts.push(e);
                ends.push(s);
            }
            starts.sort_unstable();
            ends.sort_unstable();
        }
        "timing_set_durations" if a.get("min_ms").is_none() && a.get("max_ms").is_none() => {
            return Err("Supply min_ms or max_ms".into())
        }
        "timing_fix" => rows.sort_by_key(bounds),
        _ => {}
    }
    let round = |n: i64| ((n + 5) / 10) * 10;
    let mut times: Vec<(i64, i64)> = vec![];
    for r in rows.iter() {
        let (s, e) = bounds(r);
        let adjust = |t: i64, edge: &str| -> Res<i64> {
            if which != "both" && which != edge {
                return Ok(t);
            }
            match name {
                "timing_shift" => valid(t + offset(a)?),
                "timing_scale" => valid(
                    (anchor as f64 + (t - anchor) as f64 * positive(&a["factor"])?).round() as i64,
                ),
                "timing_snap_to_frames" => clock.as_ref().unwrap().nearest(t),
                "timing_snap_to_keyframes" | "timing_align_to_silence" => Ok(near(
                    if edge == "start" { &starts } else { &ends },
                    t,
                    tolerance,
                )),
                _ => Err(format!("Unknown timing tool {name}")),
            }
        };
        let (s, e) = match name {
            "timing_set_durations" => (s, s + (e - s).clamp(min, max)),
            "timing_fix" => {
                let gap = ((gap + 9) / 10) * 10;
                let min = ((min + 9) / 10) * 10;
                let start = if let Some((ps, pe)) = times.last_mut() {
                    *pe = (*pe).min(s - gap).max(*ps + min);
                    s.max(*pe + gap)
                } else {
                    s
                };
                (start, e.max(start + min))
            }
            _ => (adjust(s, "start")?, adjust(e, "end")?),
        };
        let s = round(valid(s)?);
        let e = round(valid(e)?);
        if e <= s {
            return Err(format!("Event {} would collapse after rounding", r["id"]));
        }
        times.push((s, e))
    }
    let edits = rows
        .iter()
        .zip(times)
        .filter_map(|(r, (s, e))| {
            (bounds(r) != (s, e)).then(|| json!({"id":r["id"],"start_ms":s,"end_ms":e}))
        })
        .collect();
    apply(doc, edits)
}
fn qc(name: &str, a: &Value, rows: &mut [Value], doc: &mut String) -> Res<Value> {
    let min = arg(a, "min_ms", 500)?;
    let max = arg(a, "max_ms", 7000)?;
    if min > max {
        return Err("Invalid duration range".into());
    }
    let cps_limit = a.get("max_cps").map(positive).transpose()?.unwrap_or(20.);
    let width = arg(a, "max_chars", 42)? as usize;
    let mut issues = vec![];
    let mut stats = vec![];
    let styles = ass::run("ass_read", &json!({"limit":1}), doc)?;
    let names: HashSet<_> = styles["styles"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s["Name"].as_str())
        .collect();
    rows.sort_by_key(bounds);
    let mut total_chars = 0;
    let mut total_ms = 0;
    for r in rows.iter() {
        let (s, e) = bounds(r);
        let d = e - s;
        let chars: usize = r["segments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|seg| {
                seg.as_str()
                    .unwrap()
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .count()
            })
            .sum();
        let cps = (d > 0).then(|| chars as f64 * 1000. / d as f64);
        total_chars += chars;
        total_ms += d.max(0);
        if name == "qc_cps" {
            stats.push(json!({"id":r["id"],"characters":chars,"duration_ms":d,"cps":cps}));
            continue;
        }
        if name == "qc_check" {
            let mut tags = false;
            let mut broken = false;
            let mut longest = 0;
            let mut current = 0;
            let mut plain = text(r).chars().peekable();
            while let Some(c) = plain.next() {
                match c {
                    '{' => {
                        broken |= tags;
                        tags = true
                    }
                    '}' => {
                        broken |= !tags;
                        tags = false
                    }
                    _ if tags => {}
                    '\\' if matches!(plain.peek(), Some('N' | 'n')) => {
                        plain.next();
                        current = 0
                    }
                    _ => {
                        current += 1;
                        longest = longest.max(current)
                    }
                }
            }
            let drawing = text(r).contains(r"\p") && r["segments"].as_array().unwrap().is_empty();
            for (bad, code) in [
                (d <= 0, "invalid_duration"),
                (d > 0 && d < min, "short"),
                (d > max, "long"),
                (cps.is_some_and(|x| x > cps_limit), "high_cps"),
                (chars == 0 && !drawing, "empty"),
                (!drawing && longest > width, "long_line"),
                (broken || tags, "unbalanced_braces"),
                (
                    !names.contains(r["style"].as_str().unwrap()),
                    "unknown_style",
                ),
            ] {
                if bad {
                    issues.push(json!({"id":r["id"],"code":code,"duration_ms":d,"cps":cps}))
                }
            }
        }
    }
    if name == "qc_cps" {
        return Ok(
            json!({"lines":stats,"characters":total_chars,"duration_ms":total_ms,"cps":(total_ms>0).then(||total_chars as f64*1000./total_ms as f64)}),
        );
    }
    if !matches!(name, "qc_check" | "qc_overlaps") {
        return Err(format!("Unknown QC tool {name}"));
    }
    let mut overlaps = vec![];
    for (i, r) in rows.iter().enumerate() {
        let (_, e) = bounds(r);
        for other in &rows[i + 1..] {
            let (s, end) = bounds(other);
            if s >= e {
                break;
            }
            if end <= s || a["same_layer"] == true && r["layer"] != other["layer"] {
                continue;
            }
            if overlaps.len() >= 5000 {
                return Ok(
                    json!({"issues":issues,"overlaps":overlaps,"truncated":true,"checked":rows.len()}),
                );
            }
            overlaps.push(json!({"id":r["id"],"other":other["id"],"overlap_ms":e.min(end)-s}));
        }
    }
    Ok(json!({"issues":issues,"overlaps":overlaps,"checked":rows.len(),"truncated":false}))
}

// Offsets are byte ranges into UTF-8. Replace only the tags, never whole override blocks.
struct Tag {
    start: usize,
    end: usize,
    kind: String,
    cs: i64,
}
fn tags(s: &str) -> Res<Vec<Tag>> {
    let mut result = vec![];
    let mut inside = false;
    for (i, c) in s.char_indices() {
        match c {
            '{' => inside = true,
            '}' => inside = false,
            '\\' if inside => {
                let raw = &s[i + 1..];
                let Some(k) = ["kf", "ko", "kt", "k", "K"]
                    .into_iter()
                    .find(|k| raw.starts_with(k))
                else {
                    continue;
                };
                let rest = &raw[k.len()..];
                let trimmed = rest.trim_start();
                let n = trimmed.bytes().take_while(u8::is_ascii_digit).count();
                if n == 0 {
                    continue;
                }
                let cs = trimmed[..n]
                    .parse::<i64>()
                    .ok()
                    .filter(|n| *n <= MAX / 10)
                    .ok_or("Invalid karaoke duration")?;
                result.push(Tag {
                    start: i,
                    end: i + 1 + k.len() + rest.len() - trimmed.len() + n,
                    kind: k.into(),
                    cs,
                });
            }
            _ => {}
        }
    }
    Ok(result)
}
fn syllables(s: &str, mode: &str, marker: &str) -> Res<Vec<String>> {
    if marker.is_empty() || marker.contains(['{', '}', '\\']) {
        return Err("Invalid marker".into());
    }
    let mut chunks = vec![];
    let mut chunk = String::new();
    let mut visible = false;
    let mut after_word = false;
    let mut rest = s;
    while !rest.is_empty() {
        if rest.starts_with('{') {
            let n = rest.find('}').ok_or("Unclosed override")? + 1;
            let tag = &rest[..n];
            if tag.split('\\').any(|p| {
                p.strip_prefix('p')
                    .and_then(|v| v.as_bytes().first())
                    .is_some_and(|b| matches!(b, b'1'..=b'9'))
            }) {
                return Err("Cannot generate karaoke on drawings".into());
            }
            chunk.push_str(tag);
            rest = &rest[n..];
            continue;
        }
        if mode == "marker" && rest.starts_with(marker) {
            if !visible {
                return Err("Empty syllable".into());
            }
            chunks.push(std::mem::take(&mut chunk));
            visible = false;
            rest = &rest[marker.len()..];
            continue;
        }
        if rest.starts_with(r"\N") || rest.starts_with(r"\n") || rest.starts_with(r"\h") {
            chunk.push_str(&rest[..2]);
            rest = &rest[2..];
            after_word = true;
            continue;
        }
        let c = rest.chars().next().unwrap();
        if !c.is_whitespace() {
            if visible && (mode == "char" || mode == "word" && after_word) {
                chunks.push(std::mem::take(&mut chunk))
            }
            visible = true;
            after_word = false;
        } else {
            after_word = true
        }
        chunk.push(c);
        rest = &rest[c.len_utf8()..];
    }
    if !visible {
        return Err("Empty syllable".into());
    }
    chunks.push(chunk);
    Ok(chunks)
}
fn plain(s: &str, mut inside: bool) -> String {
    s.chars()
        .filter(|&c| match c {
            '{' => {
                inside = true;
                false
            }
            '}' => {
                inside = false;
                false
            }
            _ => !inside,
        })
        .collect()
}
fn distribute(weights: &[i64], total: i64) -> Vec<i64> {
    let sum: i128 = weights.iter().map(|v| *v as i128).sum();
    let mut accum = 0i128;
    let mut last = 0;
    weights
        .iter()
        .enumerate()
        .map(|(i, w)| {
            accum += *w as i128;
            let next = if sum > 0 {
                ((accum * total as i128 + sum / 2) / sum) as i64
            } else {
                (i as i64 + 1) * total / weights.len() as i64
            };
            let d = next - last;
            last = next;
            d
        })
        .collect()
}
fn karaoke(name: &str, a: &Value, rows: &[Value], doc: &mut String) -> Res<Value> {
    let kind = a
        .get("kind")
        .map_or(Some("k"), Value::as_str)
        .ok_or("Expected kind")?;
    if !matches!(kind, "k" | "K" | "kf" | "ko") {
        return Err("Invalid karaoke kind".into());
    }
    let mode = a
        .get("mode")
        .map_or(Some("marker"), Value::as_str)
        .ok_or("Expected mode")?;
    if !matches!(mode, "marker" | "char" | "word") {
        return Err("Invalid mode".into());
    }
    let marker = a
        .get("marker")
        .map_or(Some("|"), Value::as_str)
        .ok_or("Invalid marker")?;
    let mut edits = vec![];
    let mut result = vec![];
    let mut tsv = String::from("id\tstart_ms\tend_ms\tkind\ttext\n");
    let read_only = matches!(
        name,
        "karaoke_split" | "karaoke_auto_timings" | "karaoke_get" | "karaoke_export"
    );
    if !read_only && a.get("ids").is_none() {
        return Err("Specify ids for karaoke edits".into());
    }
    for r in rows {
        let id = &r["id"];
        let (start, end) = bounds(r);
        let raw = text(r);
        let parsed = tags(raw)?;
        let mut replacement = String::new();
        if matches!(
            name,
            "karaoke_generate" | "karaoke_split" | "karaoke_auto_timings"
        ) {
            if !parsed.is_empty() {
                return Err(format!("Event {id} already contains karaoke tags"));
            }
            if end <= start {
                return Err(format!("Invalid duration for event {id}"));
            }
            let parts = syllables(raw, mode, marker)?;
            let weights = parts
                .iter()
                .map(|p| {
                    if a["weights"] == "equal" {
                        1
                    } else {
                        plain(p, false)
                            .chars()
                            .filter(|c| !c.is_whitespace())
                            .count()
                            .max(1) as i64
                    }
                })
                .collect::<Vec<_>>();
            let durations = distribute(&weights, (end - start) / 10);
            for (part, cs) in parts.iter().zip(&durations) {
                replacement.push_str(&format!(r"{{\{kind}{cs}}}{part}"))
            }
            result.push(json!({"id":id,"parts":parts,"durations_cs":durations,"text":replacement}));
        } else if matches!(name, "karaoke_get" | "karaoke_export") {
            let mut syllables = vec![];
            let mut pos = start;
            for (i, t) in parsed.iter().enumerate() {
                let next = parsed.get(i + 1);
                if t.kind == "kt" {
                    pos = start + t.cs * 10;
                }
                let body = plain(&raw[t.end..next.map_or(raw.len(), |t| t.start)], true);
                let until = if t.kind == "kt" {
                    if body.is_empty() {
                        continue;
                    }
                    next.filter(|n| n.kind == "kt")
                        .map_or(end, |n| start + n.cs * 10)
                } else {
                    pos + t.cs * 10
                };
                syllables.push(json!({"text":body,"kind":t.kind,"start_ms":pos,"end_ms":until,"duration_cs":(until-pos)/10}));
                if name == "karaoke_export" {
                    tsv.push_str(&format!(
                        "{id}\t{pos}\t{until}\t{}\t{}\n",
                        t.kind,
                        body.replace('\t', " ")
                    ))
                }
                pos = until;
            }
            result.push(
                json!({"id":id,"syllables":syllables,"line_end_ms":end,"karaoke_end_ms":pos}),
            );
        } else {
            if parsed.is_empty() {
                if name == "karaoke_remove" {
                    continue;
                }
                return Err(format!("Event {id} has no karaoke tags"));
            }
            if parsed.iter().any(|t| t.kind == "kt")
                && !matches!(name, "karaoke_remove" | "karaoke_set_kind")
            {
                return Err("Absolute kt positions cannot be retimed as durations".into());
            }
            let old: Vec<i64> = parsed.iter().map(|t| t.cs).collect();
            let durations = match name {
                "karaoke_retime" => {
                    if end <= start {
                        return Err("Invalid duration".into());
                    }
                    distribute(&old, (end - start) / 10)
                }
                "karaoke_shift" => {
                    let delta = (offset(a)? as f64 / 10.).round() as i64;
                    old.iter().map(|n| (n + delta).max(0)).collect()
                }
                "karaoke_scale" => {
                    let f = positive(&a["factor"])?;
                    old.iter().map(|n| (*n as f64 * f).round() as i64).collect()
                }
                "karaoke_set_timings" => array(&a["durations_ms"])?
                    .iter()
                    .map(|v| number(v).map(|d| (d + 5) / 10))
                    .collect::<Res<_>>()?,
                "karaoke_remove" | "karaoke_set_kind" => old,
                _ => return Err(format!("Unknown karaoke tool {name}")),
            };
            if durations.len() != parsed.len() {
                return Err(format!("Event {id} requires {} durations", parsed.len()));
            }
            let mut cursor = 0;
            for (tag, cs) in parsed.iter().zip(durations) {
                if cs > MAX / 10 {
                    return Err("Duration overflow".into());
                }
                replacement.push_str(&raw[cursor..tag.start]);
                if name != "karaoke_remove" {
                    let tag_kind = if name == "karaoke_set_kind" && tag.kind != "kt" {
                        kind
                    } else {
                        tag.kind.as_str()
                    };
                    replacement.push_str(&format!(r"\{tag_kind}{cs}"));
                }
                cursor = tag.end;
            }
            replacement.push_str(&raw[cursor..]);
            if name == "karaoke_remove" {
                replacement = replacement.replace("{}", "")
            }
        }
        if !read_only && replacement != raw {
            edits.push(json!({"id":id,"text":replacement,"raw":true}))
        }
    }
    if read_only {
        let mut value = json!({"lines":result});
        if name == "karaoke_export" {
            value["tsv"] = json!(tsv)
        }
        Ok(value)
    } else {
        apply(doc, edits)
    }
}
pub fn run(name: &str, a: &Value, doc: &mut String) -> Res<Value> {
    if name == "karaoke_styles" {
        return styles(a, doc);
    }
    if name == "timing_read_silence" {
        return parse_silence(a);
    }
    match name {
        "timing_frame_from_ms" => {
            return Ok(json!({"frame":Clock::new(a)?.frame(number(&a["ms"])?)?}))
        }
        "timing_ms_from_frame" => {
            return Ok(json!({"ms":Clock::new(a)?.ms(number(&a["frame"])?)?}))
        }
        "timing_read_timecodes" => return Ok(json!({"timecodes_ms":timecodes(a)?})),
        "timing_write_timecodes" => {
            let starts = match Clock::new(a)? {
                Clock::Vfr(t) => t,
                clock => (0..count(a, 0)?)
                    .map(|i| clock.ms(i as i64))
                    .collect::<Res<Vec<_>>>()?,
            };
            let mut text = String::from("# timecode format v2\n");
            for n in sorted(starts)? {
                text.push_str(&format!("{n}\n"))
            }
            return Ok(json!({"text":text}));
        }
        "timing_read_keyframes" => {
            let mut values = vec![];
            for line in a["text"]
                .as_str()
                .ok_or("Expected text")?
                .trim_start_matches('\u{feff}')
                .lines()
                .map(str::trim)
            {
                if line.is_empty() || line.starts_with('#') || line.starts_with("fps ") {
                    continue;
                }
                values.push(valid(line.parse().map_err(|_| "Invalid keyframe index")?)?)
            }
            return Ok(json!({"keyframes":sorted(values)?}));
        }
        _ => {}
    }
    let mut rows = rows(doc, a)?;
    if name == "karaoke_template" {
        return template(a, &rows, doc);
    }
    if name == "timing_align_lines_to_silence" {
        return silence(a, &rows, doc);
    }
    if name.starts_with("qc_") {
        qc(name, a, &mut rows, doc)
    } else if name.starts_with("karaoke_") {
        karaoke(name, a, &rows, doc)
    } else {
        change(name, a, &mut rows, doc)
    }
}

fn styles(a: &Value, doc: &mut String) -> Res<Value> {
    let prefix = a
        .get("prefix")
        .map_or(Some("Karaoke"), Value::as_str)
        .filter(|s| !s.trim().is_empty() && s.trim() == *s)
        .ok_or("Invalid style prefix")?;
    let existing = ass::run("ass_read", &json!({"limit":1}), doc)?;
    let names: HashSet<_> = existing["styles"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s["Name"].as_str())
        .collect();
    let mut draft = doc.clone();
    let mut list = vec![];
    for (suffix, align, size) in [("", 8, 40), (" Translation", 2, 36), (" Furigana", 8, 22)] {
        let name = format!("{prefix}{suffix}");
        let exists = names.contains(name.as_str());
        let create = !exists && a["create"] == true;
        if create {
            ass::run(
                "ass_style",
                &json!({"name":name,"fields":{"Alignment":align,"Fontsize":size,"PrimaryColour":"&H00FFFFFF","SecondaryColour":"&H0000BFFF"}}),
                &mut draft,
            )?;
        }
        list.push(json!({"name":name,"exists":exists||create,"created":create}));
    }
    *doc = draft;
    Ok(json!({"styles":list}))
}

fn template(a: &Value, rows: &[Value], doc: &mut String) -> Res<Value> {
    if a.get("ids").is_none() {
        return Err("Specify ids for template".into());
    }
    let template = a["template"]
        .as_str()
        .filter(|s| s.contains("$syl") && !s.contains(['\n', '\r', '\0']))
        .ok_or("Expected a single-line template containing $syl")?;
    let layout = karaoke("karaoke_get", a, rows, doc)?;
    let mut draft = doc.clone();
    let mut events = vec![];
    for (r, parsed) in rows.iter().zip(layout["lines"].as_array().unwrap()) {
        let syllables = parsed["syllables"].as_array().unwrap();
        if syllables.is_empty() {
            return Err(format!("Event {} has no timed syllables", r["id"]));
        }
        for syl in syllables {
            if events.len() >= 500 {
                return Err("Select fewer than 501 syllables per template batch".into());
            }
            let (start, end) = bounds(syl);
            if end <= start {
                continue;
            }
            let duration = (end - start) / 10;
            let body = template
                .replace("$sdur", &duration.to_string())
                .replace("$syl", text(syl));
            let style = a.get("style").unwrap_or(&r["style"]);
            let event = json!({"start_ms":start,"end_ms":end,"text":body,"style":style,"layer":r["layer"],"actor":r["actor"],"effect":"Kadr karaoke"});
            if a["apply"] == true {
                ass::run("ass_add", &event, &mut draft)?;
            }
            events.push(event);
        }
    }
    *doc = draft;
    Ok(json!({"events":events,"added":if a["apply"]==true{events.len()}else{0}}))
}

fn silence(a: &Value, rows: &[Value], doc: &mut String) -> Res<Value> {
    let tolerance = arg(a, "max_shift_ms", MAX)?;
    let mut spans = vec![];
    for span in array(&a["silences"])? {
        if array(span)?.len() != 2 {
            return Err("Invalid silence pair".into());
        }
        let start = number(&span[0])?;
        let end = number(&span[1])?;
        if end <= start || spans.last().is_some_and(|&(_, e)| start < e) {
            return Err("Expected sorted non-overlapping intervals".into());
        }
        spans.push((start, end));
    }
    let mut edits = vec![];
    for r in rows {
        let (s, e) = bounds(r);
        let idx = spans.partition_point(|&(_, end)| end <= s);
        if let Some(&(start, end)) = spans.get(idx) {
            if start <= s {
                let next = ((end + 9) / 10) * 10;
                let shift = next - s;
                if shift <= tolerance {
                    let until = if a["keep_end"] == true {
                        e
                    } else {
                        valid(e + shift)?
                    };
                    if next >= until {
                        return Err(format!("Event {} would collapse", r["id"]));
                    }
                    edits.push(json!({"id":r["id"],"start_ms":next,"end_ms":until}));
                }
            }
        }
    }
    if a["apply"] == true {
        apply(doc, edits)
    } else {
        Ok(json!({"edits":edits,"updated":0}))
    }
}

// Parse a supplied silencedetect report; never spawn an external audio process.
fn parse_silence(a: &Value) -> Res<Value> {
    let mut spans = vec![];
    let mut pending = None;
    for line in a["text"].as_str().ok_or("Expected text")?.lines() {
        for (token, start) in [("silence_start:", true), ("silence_end:", false)] {
            if let Some((_, tail)) = line.split_once(token) {
                let t = tail
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| v.is_finite() && *v >= 0.)
                    .ok_or("Invalid silence timestamp")?;
                let ms = valid((t * 1000.).round() as i64)?;
                if start {
                    if pending.is_some() {
                        return Err("Overlapping silence starts".into());
                    }
                    pending = Some(ms);
                } else {
                    let from = pending.take().ok_or("Missing silence start")?;
                    if from >= ms {
                        return Err("Empty silence interval".into());
                    }
                    spans.push([from, ms])
                }
            }
        }
    }
    if pending.is_some() {
        return Err("Missing silence end".into());
    }
    Ok(json!({"silences":spans}))
}
#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> String {
        String::from("[Script Info]\r\nScriptType: v4.00+\r\n[Events]\r\nComment: 0,0:00:00.00,0:00:00.00,Default,,0,0,0,,x\r\nDialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,{\\i1}あ|い|う{\\i0}\r\nDialogue: 0,0:00:01.90,0:00:03.00,Default,,0,0,0,,Bye\r\n")
    }
    #[test]
    fn shifts_are_atomic() {
        let mut d = sample();
        assert!(run("timing_shift", &json!({"offset_ms":-1200}), &mut d).is_err());
        assert_eq!(d, sample());
        assert!(run("timing_scale", &json!({"ids":[2,2],"factor":2}), &mut d).is_err());
        assert_eq!(
            run("timing_shift", &json!({"ids":[2],"offset_ms":100}), &mut d).unwrap()["updated"],
            1
        );
        assert!(d.contains("0:00:01.10,0:00:02.10"));
        run(
            "timing_scale",
            &json!({"anchor_ms":1000,"factor":2}),
            &mut d,
        )
        .unwrap();
        assert!(d.contains("0:00:01.20,0:00:03.20"));
        assert!(d.contains("Comment: 0,0:00:00.00,0:00:00.00"));
    }
    #[test]
    fn variable_rate_roundtrip() {
        let mut d = sample();
        let t = run(
            "timing_read_timecodes",
            &json!({"text":"# timecode format v1\nAssume 25\n1,2,50\n","frame_count":4}),
            &mut d,
        )
        .unwrap();
        assert_eq!(t["timecodes_ms"], json!([0, 40, 60, 80]));
        let v2 = run("timing_write_timecodes", &t, &mut d).unwrap();
        assert_eq!(run("timing_read_timecodes", &v2, &mut d).unwrap(), t);
        assert_eq!(
            run(
                "timing_frame_from_ms",
                &json!({"ms":59,"timecodes_ms":t["timecodes_ms"]}),
                &mut d
            )
            .unwrap()["frame"],
            1
        );
        assert_eq!(
            run(
                "timing_ms_from_frame",
                &json!({"frame":15,"fps":25}),
                &mut d
            )
            .unwrap()["ms"],
            600
        );
        assert!(run(
            "timing_read_timecodes",
            &json!({"text":"0\n45\n10"}),
            &mut d
        )
        .is_err());
    }
    #[test]
    fn qc_and_fix() {
        let mut d = sample();
        let report = run("qc_check", &json!({}), &mut d).unwrap();
        assert_eq!(report["overlaps"][0]["overlap_ms"], 100);
        assert_eq!(report["checked"], 2);
        run("timing_fix", &json!({"gap_ms":30}), &mut d).unwrap();
        assert!(d.contains("0:00:01.87"));
        assert_eq!(
            run("qc_overlaps", &json!({}), &mut d).unwrap()["overlaps"],
            json!([])
        );
        assert_eq!(
            run("qc_cps", &json!({}), &mut d).unwrap()["lines"][1]["characters"],
            3
        );
    }
    #[test]
    fn snapping() {
        let mut d = sample();
        run(
            "timing_snap_to_keyframes",
            &json!({"ids":[2],"fps":25,"keyframes":[26,49]}),
            &mut d,
        )
        .unwrap();
        assert!(d.contains("0:00:01.04,0:00:01.96"));
        run(
            "timing_align_to_silence",
            &json!({"ids":[2],"silences":[[960,1010],[2010,2300]]}),
            &mut d,
        )
        .unwrap();
        assert!(d.contains("0:00:01.01,0:00:02.01"));
    }
    #[test]
    fn karaoke_roundtrip() {
        let mut d = sample();
        run("karaoke_generate", &json!({"ids":[2]}), &mut d).unwrap();
        assert!(d.contains(r"{\k33}{\i1}あ{\k34}い{\k33}う{\i0}"));
        let report = run("karaoke_get", &json!({"ids":[2]}), &mut d).unwrap();
        assert_eq!(report["lines"][0]["karaoke_end_ms"], 2000);
        assert_eq!(report["lines"][0]["syllables"][1]["text"], "い");
        run("karaoke_set_kind", &json!({"ids":[2],"kind":"kf"}), &mut d).unwrap();
        run("karaoke_scale", &json!({"ids":[2],"factor":2}), &mut d).unwrap();
        assert!(d.contains(r"{\kf66}"));
        run("karaoke_retime", &json!({"ids":[2]}), &mut d).unwrap();
        assert!(d.contains(r"{\kf33}"));
        run("karaoke_remove", &json!({"ids":[2]}), &mut d).unwrap();
        assert_eq!(d, sample().replace('|', ""));
    }
    #[test]
    fn mixed_overrides() {
        let mut d = sample().replace(r"{\i1}あ|い|う", r"{\i1\k44\bord2}猫{\K56}だ");
        let original = d.clone();
        assert!(run(
            "karaoke_set_timings",
            &json!({"ids":[2],"durations_ms":[100]}),
            &mut d
        )
        .is_err());
        assert_eq!(d, original);
        run("karaoke_remove", &json!({"ids":[2]}), &mut d).unwrap();
        assert!(d.contains(r"{\i1\bord2}猫だ{\i0}"));
    }
    #[test]
    fn safe_preview_and_template() {
        let mut d = sample().replace("[Events]", "[V4+ Styles]\r\n[Events]");
        let s = run("karaoke_styles", &json!({"create":true}), &mut d).unwrap();
        assert_eq!(s["styles"].as_array().unwrap().len(), 3);
        let s = run("karaoke_styles", &json!({"create":true}), &mut d).unwrap();
        assert_eq!(s["styles"][0]["created"], false);
        run("karaoke_generate", &json!({"ids":[2]}), &mut d).unwrap();
        let original = d.clone();
        let mut args = json!({"ids":[2],"template":r"{\kf$sdur}$syl","style":"Karaoke"});
        let preview = run("karaoke_template", &args, &mut d).unwrap();
        assert_eq!(preview["events"][0]["text"], r"{\kf33}あ");
        assert_eq!(d, original);
        args["apply"] = json!(true);
        let result = run("karaoke_template", &args, &mut d).unwrap();
        assert_eq!(result["added"], 3);
        assert_eq!(d.matches(",Kadr karaoke,").count(), 3)
    }
    #[test]
    fn supplied_silence() {
        let mut d = sample();
        let mut a=run("timing_read_silence",&json!({"text":"[silencedetect] silence_start: 0.912\n[silencedetect] silence_end: 1.098 | silence_duration: 0.186"}),&mut d).unwrap();
        let preview = run("timing_align_lines_to_silence", &a, &mut d).unwrap();
        assert_eq!(preview["edits"][0]["start_ms"], 1100);
        assert_eq!(preview["edits"][0]["end_ms"], 2100);
        assert_eq!(d, sample());
        a["apply"] = json!(true);
        run("timing_align_lines_to_silence", &a, &mut d).unwrap();
        assert!(d.contains("0:00:01.10,0:00:02.10"));
    }
    #[test]
    fn descriptors() {
        let tools = tools();
        let names: HashSet<_> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names.len(), tools.len());
        assert!(names.iter().all(|n| ["timing_", "qc_", "karaoke_"]
            .iter()
            .any(|p| n.starts_with(p))));
        println!("{} timing tools", tools.len());
    }
}
