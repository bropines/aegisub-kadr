//! Draft operations. Line numbers are always current 1-based event IDs.
//! Never change an existing event's association with the original editor row.
use crate::{ass, structure};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

type Res<T> = Result<T, String>;

pub fn tools() -> Vec<Value> {
    let mut out = vec![];
    let mut add = |name: &str, description: &str, properties: Value, required: &[&str]| {
        out.push(json!({"name":format!("edit_{name}"),"description":description,"inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}}));
    };
    let id = json!({"type":"integer","minimum":1});
    let ids = json!({"type":"array","items":id,"minItems":1,"uniqueItems":true});
    let s = json!({"type":"string"});
    let b = json!({"type":"boolean"});
    let n = json!({"type":"number"});
    let u = json!({"type":"integer","minimum":0});
    let mut select = json!({"ids":ids,"style":s,"actor":s,"comment":b,"contains":s});
    add("select","List matching IDs in document order. Filters combine with AND. Contains searches visible text only. Does not change editor selection.",select.clone(),&[]);
    add(
        "stats",
        "Get counts, styles, actors, start/end and visible character statistics.",
        select.clone(),
        &[],
    );
    add("export_text","Extract visible dialogue, omitting drawings and tags. Hard breaks become newlines. Includes IDs.",select.clone(),&[]);
    select["find"] = json!({"type":"string","minLength":1});
    select["replace"] = s.clone();
    add("find_replace","Literal case-sensitive search within each visible segment. Omit replace for a dry run. Filters apply first. Comments excluded unless comment=true or ids supplied.",select,&["find"]);
    add("sort","Stable sort all events or just selected slots. Numeric timing/layer or lexicographic text/style/actor.",json!({"ids":ids,"key":{"enum":["start_ms","end_ms","layer","text","style","actor"],"type":"string"},"descending":b}),&["key"]);
    add("duplicate","Clone each requested row immediately after its source. Metadata and overrides preserved. Re-read IDs afterwards.",json!({"ids":ids}),&["ids"]);
    add("split","Split one line at its first hard break, or at a raw Unicode character offset between visible characters. Carries earlier formatting to the second line. Optional split time in ms, default midpoint. Timed tags require manual editing.",json!({"id":id,"at":u,"time_ms":u}),&["id"]);
    add("merge","Join adjacent rows of the same style and type in document order, retaining the first row's metadata. Uses combined time span and resets formatting between lines. Default separator is a hard break.",json!({"ids":ids,"separator":s}),&["ids"]);
    add("parse_text","Inspect visible runs, drawing data, break escapes, comments and numbered ASS override blocks including tag parameters.",json!({"id":id}),&["id"]);
    add("strip_tags","Remove inline markup and drawings from selected text rows, preserving ASS break escapes. Rejects drawing-only events.",json!({"ids":ids}),&["ids"]);
    add("set_tag","Set one top-level tag by name (without backslash) and value, e.g. pos and (120,80). By default use the leading override block or insert one. Optional 1-based block from edit_parse_text. Does not edit nested transforms.",json!({"ids":ids,"tag":s,"value":s,"block":id}),&["ids","tag","value"]);
    add("remove_tag","Remove a top-level tag from all override blocks or a specified 1-based block. Leave nested transforms intact.",json!({"ids":ids,"tag":s,"block":id}),&["ids","tag"]);
    add("wrap_range","Wrap visible text in an ASS segment with two override strings, e.g. \\i1 and \\i0. Unicode offsets start inclusive, end exclusive, relative to 1-based segment.",json!({"id":id,"segment":id,"start":u,"end":id,"before":s,"after":s}),&["id","segment","start","end","before","after"]);
    add("clip","Replace or clear a static clip across the line. Supply x1,y1,x2,y2, or a vector path in ASS coordinates. Nested transforms are preserved.",json!({"ids":ids,"x1":{"type":"integer"},"y1":{"type":"integer"},"x2":{"type":"integer"},"y2":{"type":"integer"},"path":s,"inverse":b,"clear":b}),&["ids"]);
    add("drawing","Inspect, scale and translate an ASS path, or convert an absolute SVG path (M L C Z) to ASS. Coordinates in drawing units. Returns ASS, SVG and bounds including Bezier control points. No document change.",json!({"path":s,"svg":b,"scale_x":n,"scale_y":n,"dx":n,"dy":n}),&["path"]);
    add("transform_drawing","Scale then translate ASS drawing runs in selected events. Local path units, not screen coordinates. Preserves positioning and clips.",json!({"ids":ids,"scale_x":n,"scale_y":n,"dx":n,"dy":n}),&["ids"]);
    add(
        "style_usage",
        "List direct style assignments by event ID and undefined styles.",
        json!({}),
        &[],
    );
    add(
        "copy_style",
        "Copy an existing named style to a new name. Never overwrites an existing style.",
        json!({"from":s,"to":s}),
        &["from", "to"],
    );
    add("replace_style","Reassign all direct uses of one style to another existing style, optionally restricted to ids. Leaves named reset tags unchanged.",json!({"from":s,"to":s,"ids":ids}),&["from","to"]);
    out
}

fn text<'a>(a: &'a Value, k: &str) -> Res<&'a str> {
    a[k].as_str()
        .filter(|s| !s.contains(['\r', '\n', '\0']))
        .ok_or_else(|| format!("Invalid string {k}"))
}
fn num(a: &Value, k: &str) -> Res<usize> {
    a[k].as_u64()
        .and_then(|v| usize::try_from(v).ok())
        .ok_or_else(|| format!("Expected nonnegative integer {k}"))
}
fn single(a: &Value, len: usize) -> Res<usize> {
    let id = num(a, "id")?;
    if !(1..=len).contains(&id) {
        return Err("Unknown ID".into());
    }
    Ok(id - 1)
}
fn selected(a: &Value, rows: &[Value], required: bool) -> Res<Vec<usize>> {
    let mut set = BTreeSet::new();
    if let Some(v) = a.get("ids") {
        for x in v
            .as_array()
            .filter(|v| !v.is_empty())
            .ok_or("Expected non-empty ids")?
        {
            let id = x
                .as_u64()
                .filter(|&v| v > 0 && v <= rows.len() as u64)
                .ok_or("Unknown ID")? as usize;
            if !set.insert(id - 1) {
                return Err("Duplicate ID".into());
            }
        }
    } else if required {
        return Err("Missing ids".into());
    } else {
        set.extend(0..rows.len());
    }
    let contains = a.get("contains").map(|_| text(a, "contains")).transpose()?;
    for key in ["actor", "style"] {
        if a.get(key).is_some() {
            text(a, key)?;
        }
    }
    if a.get("comment").is_some() && !a["comment"].is_boolean() {
        return Err("Expected boolean comment".into());
    }
    Ok(set
        .into_iter()
        .filter(|&i| {
            let row = &rows[i];
            ["style", "actor", "comment"]
                .iter()
                .all(|&k| a.get(k).is_none() || a[k] == row[k])
                && contains.is_none_or(|s| plain(raw(row)).contains(s))
        })
        .collect())
}
fn raw(row: &Value) -> &str {
    row["text"].as_str().unwrap()
}
fn read(doc: &mut String) -> Res<(Vec<Value>, Vec<String>)> {
    let mut rows = vec![];
    loop {
        let mut page = ass::run("ass_read", &json!({"limit":500,"offset":rows.len()}), doc)?;
        let events = page["lines"].as_array_mut().ok_or("No events")?;
        let done = events.len() < 500;
        rows.append(events);
        if done {
            return Ok((
                rows,
                page["styles"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|s| s["Name"].as_str().unwrap().to_owned())
                    .collect(),
            ));
        }
    }
}
fn apply(doc: &mut String, edits: Vec<Value>) -> Res<Value> {
    if edits.is_empty() {
        return Ok(json!({"updated":0}));
    }
    ass::run("ass_edit", &json!({"edits":edits}), doc)
}
fn clone_rows(doc: &mut String, origin: &mut Vec<usize>, ids: &[usize]) {
    let slots = structure::events(doc);
    let mut copy = ids.iter().copied().peekable();
    let mut new_origin = vec![];
    let mut lines = vec![];
    let mut event = 0;
    for (i, line) in doc.lines().enumerate() {
        lines.push(line);
        if Some(&i) == slots.get(event) {
            new_origin.push(origin[event]);
            if copy.peek() == Some(&event) {
                copy.next();
                lines.push(line);
                new_origin.push(0);
            }
            event += 1;
        }
    }
    if doc.ends_with('\n') {
        lines.push("")
    }
    *doc = lines.join(if doc.contains("\r\n") { "\r\n" } else { "\n" });
    *origin = new_origin;
}

#[derive(PartialEq, Debug, Clone, Copy)]
enum Kind {
    Text,
    Tags,
    Comment,
    Drawing,
    Break,
}
use Kind::*;
fn parts(mut s: &str) -> Vec<(Kind, &str)> {
    let mut out = vec![];
    let mut draw = false;
    let mut i = 0;
    while i < s.len() {
        let (kind, n) = match s.as_bytes()[i] {
            b'{' if s[i..].contains('}') => {
                let n = s[i..].find('}').unwrap() + 1;
                (
                    if s[i..i + n].contains('\\') {
                        Tags
                    } else {
                        Comment
                    },
                    n,
                )
            }
            b'\\' if matches!(s.as_bytes().get(i + 1), Some(b'N' | b'n' | b'h')) => (Break, 2),
            _ => {
                i += 1;
                continue;
            }
        };
        if i > 0 {
            out.push((if draw { Drawing } else { Text }, &s[..i]))
        }
        let piece = &s[i..i + n];
        if kind == Tags {
            for (key, value) in tags(piece) {
                if key == "r" {
                    draw = false
                }
                if key == "p" {
                    if let Ok(v) = value.trim().parse::<i32>() {
                        draw = v > 0
                    }
                }
            }
        }
        out.push((kind, piece));
        s = &s[i + n..];
        i = 0;
    }
    if !s.is_empty() {
        out.push((if draw { Drawing } else { Text }, s))
    }
    out
}
fn plain(s: &str) -> String {
    parts(s)
        .into_iter()
        .map(|(k, s)| match k {
            Text => s,
            Break if s == r"\h" => "\u{a0}",
            Break => "\n",
            _ => "",
        })
        .collect()
}
// Parse only backslashes outside parentheses so \t(...\bord2) remains a single tag.
fn tags(block: &str) -> Vec<(&str, &str)> {
    let s = &block[1..block.len() - 1];
    let mut depth = 0u32;
    let mut marks = vec![];
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            '\\' if depth == 0 => marks.push(i),
            _ => {}
        }
    }
    marks.push(s.len());
    marks
        .windows(2)
        .map(|w| {
            let tag = &s[w[0] + 1..w[1]];
            let len = if tag.starts_with("fn") {
                2
            } else if tag.starts_with('r') {
                1
            } else {
                tag.char_indices()
                    .find(|&(i, c)| !c.is_ascii_alphabetic() && !(i == 0 && c.is_ascii_digit()))
                    .map(|t| t.0)
                    .unwrap_or(tag.len())
            };
            tag.split_at(len)
        })
        .collect()
}
fn inspect(s: &str) -> Value {
    let (mut segment, mut block) = (0, 0);
    let parts: Vec<_> = parts(s)
        .into_iter()
        .map(|(kind, s)| {
            let mut v = json!({"kind":format!("{kind:?}").to_lowercase(),"raw":s});
            match kind {
                Text => {
                    segment += 1;
                    v["segment"] = json!(segment)
                }
                Tags => {
                    block += 1;
                    v["block"] = json!(block);
                    v["tags"] = tags(s)
                        .into_iter()
                        .map(|(tag, value)| json!({"tag":tag,"value":value}))
                        .collect()
                }
                _ => {}
            }
            v
        })
        .collect();
    json!({"plain":plain(s),"parts":parts})
}
fn override_tag(s: &str, key: &str, value: Option<&str>, block: Option<usize>) -> Res<String> {
    if key.is_empty() || !key.bytes().all(|c| c.is_ascii_alphanumeric()) || key == "p" {
        return Err("Invalid tag name or drawing mode".into());
    }
    if let Some(v) = value {
        if v.contains(['{', '}']) || (v.contains('\\') && key != "t") {
            return Err("Expected one tag argument".into());
        }
    }
    let mut out = String::new();
    let mut count = 0;
    let mut done = false;
    // Keep leading comments (including Aegisub extradata IDs and Kadr markers) at the front.
    let mut leading = 0;
    let code = value.map(|v| format!(r"\{key}{v}")).unwrap_or_default();
    for (kind, part) in parts(s) {
        if kind == Comment && out.len() == leading {
            leading += part.len();
        }
        if kind == Tags {
            count += 1;
        }
        if kind == Tags
            && block.map_or(value.is_none() || (!done && out.len() == leading), |b| {
                b == count
            })
        {
            let mut inside = part[1..part.len() - 1]
                .split('\\')
                .next()
                .unwrap()
                .to_owned();
            for (k, v) in tags(part) {
                if k != key {
                    inside.push('\\');
                    inside.push_str(k);
                    inside.push_str(v);
                }
            }
            inside.push_str(&code);
            if !inside.is_empty() {
                out.push('{');
                out.push_str(&inside);
                out.push('}')
            }
            done = true;
        } else {
            out.push_str(part)
        }
    }
    if block.is_some() && !done {
        return Err("Unknown override block".into());
    }
    if !done && value.is_some() {
        out.insert_str(leading, &format!("{{{code}}}"))
    }
    Ok(out)
}
fn path(input: &str, a: &Value) -> Res<Value> {
    let svg = a["svg"] == true;
    let factor = |k: &str, d: f64| {
        a.get(k)
            .map_or(Some(d), Value::as_f64)
            .filter(|v| v.abs() < 1e9)
            .ok_or("Invalid factor")
    };
    let (sx, sy, dx, dy) = (
        factor("scale_x", 1.)?,
        factor("scale_y", 1.)?,
        factor("dx", 0.)?,
        factor("dy", 0.)?,
    );
    let mut tokens = String::new();
    for c in input.chars() {
        if c.is_ascii_alphabetic() {
            tokens.push(' ');
            tokens.push(c);
            tokens.push(' ')
        } else if c == ',' {
            tokens.push(' ')
        } else if c == '-' {
            tokens.push_str(" -")
        } else {
            tokens.push(c)
        }
    }
    let mut it = tokens.split_whitespace().peekable();
    let (mut ass, mut svgout) = (vec![], vec![]);
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    while let Some(cmd) = it.next() {
        let (ac, sc) = match (svg, cmd) {
            (true, "M") | (false, "m") => ("m", "M"),
            (true, "C") | (false, "b") => ("b", "C"),
            (true, "L") | (false, "l") => ("l", "L"),
            (true, "Z") if !ass.is_empty() => {
                svgout.push("Z".to_owned());
                continue;
            }
            _ => {
                return Err(format!(
                    "Unsupported drawing command {cmd}, expected m/l/b or absolute M/L/C/Z"
                ))
            }
        };
        if ass.is_empty() && ac != "m" {
            return Err("Expected move first".into());
        }
        ass.push(ac.to_owned());
        svgout.push(sc.to_owned());
        let mut count = 0;
        while it
            .peek()
            .is_some_and(|tok| !tok.starts_with(|c: char| c.is_ascii_alphabetic()))
        {
            let mut coord = |scale, shift| -> Res<i64> {
                let n = it
                    .next()
                    .and_then(|s| s.parse::<f64>().ok())
                    .ok_or("Bad coordinate")?;
                let v: f64 = n * scale + shift;
                if !(v.abs() <= i32::MAX as f64) {
                    return Err("Coordinate overflow".into());
                }
                Ok(v.round() as i64)
            };
            let x = coord(sx, dx)?;
            let y = coord(sy, dy)?;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
            if count == 1 && ac == "m" {
                ass.push("l".to_owned())
            }
            let point = format!("{x} {y}");
            ass.push(point.clone());
            svgout.push(point);
            count += 1;
        }
        if count == 0 || ac == "b" && count % 3 != 0 {
            return Err("Missing drawing points".into());
        }
    }
    if ass.is_empty() {
        return Err("Empty drawing".into());
    }
    Ok(
        json!({"path":ass.join(" "),"svg":svgout.join(" "),"control_bounds":[min_x,min_y,max_x,max_y]}),
    )
}
fn rewrite(name: &str, a: &Value, s: &str) -> Res<String> {
    match name {
        "edit_strip_tags" => {
            let result: String = parts(s)
                .into_iter()
                .filter(|(k, _)| matches!(k, Text | Break))
                .map(|(_, s)| s)
                .collect();
            if result.is_empty() {
                return Err("No visible text".into());
            }
            let extra = if s.starts_with("{=") {
                s.find('}').map(|i| &s[..=i]).unwrap_or("")
            } else {
                ""
            };
            Ok(format!("{extra}{result}"))
        }
        "edit_set_tag" | "edit_remove_tag" => override_tag(
            s,
            text(a, "tag")?,
            if name == "edit_set_tag" {
                Some(text(a, "value")?)
            } else {
                None
            },
            a.get("block").map(|_| num(a, "block")).transpose()?,
        ),
        "edit_clip" => {
            let clean = override_tag(&override_tag(s, "clip", None, None)?, "iclip", None, None)?;
            if a["clear"] == true {
                return Ok(clean);
            }
            let mask = if a.get("path").is_some() {
                path(text(a, "path")?, &Value::Null)?["path"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            } else {
                let c = |k: &str| {
                    a[k].as_i64()
                        .filter(|i| i32::try_from(*i).is_ok())
                        .ok_or("Missing or invalid clip coordinate")
                };
                let (x, y, r, b) = (c("x1")?, c("y1")?, c("x2")?, c("y2")?);
                if x >= r || y >= b {
                    return Err("Inverted clip".into());
                }
                format!("{x},{y},{r},{b}")
            };
            override_tag(
                &clean,
                if a["inverse"] == true {
                    "iclip"
                } else {
                    "clip"
                },
                Some(&format!("({mask})")),
                None,
            )
        }
        "edit_transform_drawing" => {
            let mut out = String::new();
            let mut found = false;
            for (k, v) in parts(s) {
                if k == Drawing {
                    found = true;
                    out.push_str(path(v, a)?["path"].as_str().unwrap())
                } else {
                    out.push_str(v)
                }
            }
            if !found {
                return Err("Missing drawing".into());
            }
            Ok(out)
        }
        "edit_wrap_range" => {
            let (target, start, end) = (num(a, "segment")?, num(a, "start")?, num(a, "end")?);
            let (before, after) = (text(a, "before")?, text(a, "after")?);
            if start >= end
                || [before, after]
                    .iter()
                    .any(|t| !t.starts_with('\\') || t.contains(['{', '}']))
            {
                return Err("Invalid offsets or overrides".into());
            }
            let mut out = String::new();
            let mut n = 0;
            for (k, v) in parts(s) {
                if k == Text {
                    n += 1;
                }
                if k == Text && n == target {
                    let idx = |i| {
                        v.char_indices()
                            .map(|(i, _)| i)
                            .chain(std::iter::once(v.len()))
                            .nth(i)
                            .ok_or("Invalid offset")
                    };
                    let (l, r) = (idx(start)?, idx(end)?);
                    out += &format!("{}{{{before}}}{}{{{after}}}{}", &v[..l], &v[l..r], &v[r..]);
                } else {
                    out.push_str(v)
                }
            }
            if target == 0 || target > n {
                return Err("Invalid segment".into());
            }
            Ok(out)
        }
        _ => Err(format!("Unknown edit operation {name}")),
    }
}
fn split(row: &Value, a: &Value) -> Res<(String, String, u64)> {
    let s = raw(row);
    let offset = if a.get("at").is_some() {
        s.char_indices()
            .nth(num(a, "at")?)
            .ok_or("Invalid position")?
            .0
    } else {
        s.find(r"\N").ok_or("No hard break; specify at")?
    };
    let mut carry = String::new();
    let mut pos = 0;
    for (k, v) in parts(s) {
        if k != Text && pos < offset && offset < pos + v.len() {
            return Err("Split inside protected data".into());
        }
        if k == Drawing
            || k == Tags
                && tags(v).iter().any(|(t, _)| {
                    matches!(
                        *t,
                        "t" | "k" | "K" | "kf" | "ko" | "kt" | "move" | "fad" | "fade"
                    )
                })
        {
            return Err("Split timed tags or drawings manually".into());
        }
        if k == Tags && pos + v.len() <= offset {
            carry.push_str(v)
        }
        pos += v.len();
    }
    let (left, right) = s.split_at(offset);
    let right = right.strip_prefix(r"\N").unwrap_or(right);
    if plain(left).trim().is_empty() || plain(right).trim().is_empty() {
        return Err("Empty half".into());
    }
    let at = if a.get("time_ms").is_some() {
        num(a, "time_ms")? as u64
    } else {
        (row["start_ms"].as_u64().unwrap() + row["end_ms"].as_u64().unwrap()) / 2
    };
    Ok((left.into(), carry + right, at))
}
pub fn run(name: &str, a: &Value, doc: &mut String, origin: &mut Vec<usize>) -> Res<Value> {
    let mut draft = doc.clone();
    let mut order = origin.clone();
    let result = execute(name, a, &mut draft, &mut order)?;
    *doc = draft;
    *origin = order;
    Ok(result)
}
fn execute(name: &str, a: &Value, doc: &mut String, origin: &mut Vec<usize>) -> Res<Value> {
    if name == "edit_drawing" {
        return path(text(a, "path")?, a);
    }
    let (rows, styles) = read(doc)?;
    if rows.len() != origin.len() {
        return Err("Event mapping mismatch".into());
    }
    let opt = matches!(
        name,
        "edit_sort"
            | "edit_select"
            | "edit_stats"
            | "edit_export_text"
            | "edit_find_replace"
            | "edit_style_usage"
            | "edit_copy_style"
            | "edit_replace_style"
    );
    let ids = if matches!(name, "edit_split" | "edit_parse_text" | "edit_wrap_range") {
        vec![single(a, rows.len())?]
    } else {
        selected(a, &rows, !opt)?
    };
    match name {
        "edit_select" => Ok(json!({"ids":ids.iter().map(|i|i+1).collect::<Vec<_>>()})),
        "edit_stats" | "edit_style_usage" => {
            let mut actors = BTreeMap::new();
            let mut usage = BTreeMap::<&str, Vec<usize>>::new();
            let mut comments = 0;
            let mut chars = 0;
            for &i in &ids {
                let row = &rows[i];
                usage
                    .entry(row["style"].as_str().unwrap())
                    .or_default()
                    .push(i + 1);
                *actors
                    .entry(row["actor"].as_str().unwrap())
                    .or_insert(0usize) += 1;
                if row["comment"] == true {
                    comments += 1
                } else {
                    chars += plain(raw(row))
                        .chars()
                        .filter(|c| !c.is_whitespace())
                        .count()
                }
            }
            let undefined: Vec<_> = usage
                .keys()
                .filter(|k| !styles.iter().any(|s| s == **k))
                .collect();
            Ok(
                json!({"total":ids.len(),"comments":comments,"characters":chars,"actors":actors,"style_usage":usage,"undefined":undefined,"start_ms":ids.iter().filter_map(|&i|rows[i]["start_ms"].as_u64()).min(),"end_ms":ids.iter().filter_map(|&i|rows[i]["end_ms"].as_u64()).max()}),
            )
        }
        "edit_export_text" => Ok(
            json!({"lines":ids.iter().map(|&i|json!({"id":i+1,"text":plain(raw(&rows[i]))})).collect::<Vec<_>>()}),
        ),
        "edit_find_replace" => {
            let find = text(a, "find")?;
            if find.is_empty() {
                return Err("Empty search".into());
            }
            let replace = a.get("replace").map(|_| text(a, "replace")).transpose()?;
            let mut hits = vec![];
            let mut edits = vec![];
            let mut total = 0;
            for i in ids {
                if rows[i]["comment"] == true
                    && a.get("comment").is_none()
                    && a.get("ids").is_none()
                {
                    continue;
                }
                let segments = rows[i]["segments"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|s| s.as_str().unwrap());
                let count: usize = segments.clone().map(|s| s.matches(find).count()).sum();
                if count > 0 {
                    total += count;
                    hits.push(i + 1);
                    if let Some(r) = replace {
                        if total.saturating_mul(r.len().saturating_sub(find.len()))
                            > 64 * 1024 * 1024
                        {
                            return Err(
                                "Replacement would expand the document by more than 64 MiB".into()
                            );
                        }
                        edits.push(json!({"id":i+1,"segments":segments.map(|s|s.replace(find,r)).collect::<Vec<_>>()}))
                    }
                }
            }
            apply(doc, edits)?;
            Ok(json!({"ids":hits,"matches":total,"applied":replace.is_some()}))
        }
        "edit_copy_style" | "edit_replace_style" => {
            let (from, to) = (text(a, "from")?, text(a, "to")?);
            if !styles.iter().any(|s| s == from) || to.trim() != to {
                return Err("Unknown source or invalid target".into());
            }
            let exists = styles.iter().any(|s| s == to);
            if name == "edit_copy_style" {
                if exists {
                    return Err("Target already exists".into());
                }
                return ass::run(
                    "ass_style",
                    &json!({"name":to,"base":from,"fields":{}}),
                    doc,
                );
            }
            if !exists {
                return Err("Unknown target style".into());
            }
            apply(
                doc,
                ids.into_iter()
                    .filter(|&i| rows[i]["style"] == from)
                    .map(|i| json!({"id":i+1,"style":to}))
                    .collect(),
            )
        }
        "edit_sort" => {
            let k = text(a, "key")?;
            if !matches!(
                k,
                "start_ms" | "end_ms" | "layer" | "actor" | "style" | "text"
            ) {
                return Err("Unsupported sort key".into());
            }
            let mut sorted = ids.clone();
            sorted.sort_by(|&i, &j| {
                let (x, y) = (&rows[i][k], &rows[j][k]);
                let cmp = if x.is_number() {
                    x.as_i64().cmp(&y.as_i64())
                } else {
                    x.as_str().cmp(&y.as_str())
                };
                if a["descending"] == true {
                    cmp.reverse()
                } else {
                    cmp
                }
            });
            let mut order: Vec<_> = (1..=rows.len()).collect();
            for (i, j) in ids.into_iter().zip(sorted) {
                order[i] = j + 1;
            }
            structure::run("ass_reorder", &json!({"ids":order}), doc, origin)
        }
        "edit_duplicate" => {
            clone_rows(doc, origin, &ids);
            Ok(
                json!({"new_ids":ids.iter().enumerate().map(|(offset,i)|i+2+offset).collect::<Vec<_>>()}),
            )
        }
        "edit_split" => {
            let i = ids[0];
            let (left, right, at) = split(&rows[i], a)?;
            clone_rows(doc, origin, &ids);
            apply(
                doc,
                vec![
                    json!({"id":i+1,"end_ms":at,"text":left,"raw":true}),
                    json!({"id":i+2,"start_ms":at,"text":right,"raw":true}),
                ],
            )
        }
        "edit_merge" => {
            if ids.len() < 2 || !ids.windows(2).all(|p| p[1] == p[0] + 1) {
                return Err("Select adjacent lines".into());
            }
            let first = &rows[ids[0]];
            if ids
                .iter()
                .any(|&i| ["style", "comment"].iter().any(|&k| rows[i][k] != first[k]))
            {
                return Err("Mixed styles or comment states".into());
            }
            let sep = if a.get("separator").is_some() {
                text(a, "separator")?
            } else {
                r"\N"
            };
            let merged = ids
                .iter()
                .map(|&i| raw(&rows[i]))
                .collect::<Vec<_>>()
                .join(&format!("{sep}{{\\r}}"));
            let start = ids
                .iter()
                .filter_map(|&i| rows[i]["start_ms"].as_u64())
                .min();
            let end = ids.iter().filter_map(|&i| rows[i]["end_ms"].as_u64()).max();
            apply(
                doc,
                vec![json!({"id":ids[0]+1,"text":merged,"raw":true,"start_ms":start,"end_ms":end})],
            )?;
            structure::run(
                "ass_delete",
                &json!({"ids":ids[1..].iter().map(|i|i+1).collect::<Vec<_>>()}),
                doc,
                origin,
            )
        }
        "edit_parse_text" => Ok(inspect(raw(&rows[ids[0]]))),
        _ => {
            let edits = ids
                .into_iter()
                .map(|i| {
                    let v = rewrite(name, a, raw(&rows[i]))?;
                    Ok(json!({"id":i+1,"text":v,"raw":true}))
                })
                .collect::<Res<_>>()?;
            apply(doc, edits)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const DOC: &str = include_str!("../tests/demo.ass");

    #[test]
    fn filters_and_protected_search() {
        let mut d = DOC.to_owned();
        let mut ids = vec![1];
        let mut call = |name: &str, a| run(name, &a, &mut d, &mut ids).unwrap();
        call("edit_duplicate", json!({"ids":[1]}));
        assert_eq!(
            call("edit_find_replace", json!({"find":"i1"}))["matches"],
            0
        );
        assert_eq!(
            call(
                "edit_find_replace",
                json!({"find":"Hello","ids":[2],"replace":"Привет"})
            )["ids"],
            json!([2])
        );
        assert_eq!(
            call("edit_select", json!({"contains":"Привет","comment":false}))["ids"],
            json!([2])
        );
        assert_eq!(
            call("edit_export_text", json!({"ids":[2]}))["lines"][0]["text"],
            "Привет\nworld"
        );
        assert_eq!(call("edit_stats", json!({}))["total"], 2);
        assert!(d.contains(r"{\i1}Привет\Nworld{\i0}"));
        assert_eq!(ids, vec![1, 0]);
    }
    #[test]
    fn split_merge_sort_preserve_identity() {
        let mut d = DOC.replace('\n', "\r\n");
        let mut ids = vec![7];
        run(
            "edit_split",
            &json!({"id":1,"time_ms":780}),
            &mut d,
            &mut ids,
        )
        .unwrap();
        assert!(d.contains(r"{\i1}world{\i0}"));
        assert!(d.contains("0:00:00.78"));
        assert_eq!(ids, vec![7, 0]);
        run(
            "edit_sort",
            &json!({"key":"start_ms","descending":true}),
            &mut d,
            &mut ids,
        )
        .unwrap();
        assert_eq!(ids, vec![0, 7]);
        run("edit_sort", &json!({"key":"start_ms"}), &mut d, &mut ids).unwrap();
        run("edit_merge", &json!({"ids":[1,2]}), &mut d, &mut ids).unwrap();
        assert_eq!(ids, vec![7]);
        assert!(d.contains("0:00:00.00,0:00:02.00"));
        assert!(d.ends_with("\r\n"));
        assert_eq!(plain(raw(&read(&mut d).unwrap().0[0])), "Hello\nworld");
    }
    #[test]
    fn errors_are_atomic() {
        let mut d = DOC.to_owned();
        let mut ids = vec![1];
        for (name, args) in [
            ("edit_split", json!({"id":1,"time_ms":8000})),
            ("edit_split", json!({"id":1,"at":3})),
            (
                "edit_find_replace",
                json!({"find":"world","replace":"{\\pos(30,40)}"}),
            ),
            (
                "edit_set_tag",
                json!({"ids":[1],"tag":"b","block":5,"value":"1"}),
            ),
            ("edit_duplicate", json!({"ids":[1,1]})),
            ("edit_merge", json!({"ids":[1]})),
            ("edit_copy_style", json!({"from":"Default","to":"Default"})),
            ("edit_strip_tags", json!({})),
        ] {
            assert!(run(name, &args, &mut d, &mut ids).is_err(), "{name}");
            assert_eq!(d, DOC);
            assert_eq!(ids, vec![1]);
        }
    }
    #[test]
    fn tags_preserve_transforms_and_unicode() {
        assert_eq!(
            override_tag(r"{KadrBlock}{\an7\p1}m 0 0", "bord", Some("0"), None).unwrap(),
            r"{KadrBlock}{\an7\p1\bord0}m 0 0"
        );
        assert_eq!(
            rewrite("edit_strip_tags", &json!({}), r"{=4=7}{\i1}x").unwrap(),
            "{=4=7}x"
        );
        let s = r"{\fnFoo Sans\bord3\t(0,100,\bord10\frz20)\i1}Привет{\i0}";
        let s = override_tag(s, "bord", None, None).unwrap();
        assert_eq!(s, r"{\fnFoo Sans\t(0,100,\bord10\frz20)\i1}Привет{\i0}");
        let s = override_tag(&s, "i", Some("1"), Some(2)).unwrap();
        assert!(s.ends_with(r"{\i1}"));
        let s = rewrite(
            "edit_wrap_range",
            &json!({"segment":1,"start":1,"end":4,"before":"\\b1","after":"\\b0"}),
            &s,
        )
        .unwrap();
        assert!(s.contains(r"П{\b1}рив{\b0}ет"));
        assert_eq!(inspect(&s)["plain"], "Привет");
        assert_eq!(
            rewrite("edit_strip_tags", &json!({}), &s).unwrap(),
            "Привет"
        );
    }
    #[test]
    fn vector_and_clip() {
        let path_data = path("M0,0 L10 0 10 5 Z", &json!({"svg":true,"dx":1,"scale_y":3})).unwrap();
        assert_eq!(path_data["path"], "m 1 0 l 11 0 11 15");
        assert_eq!(path_data["control_bounds"], json!([1, 0, 11, 15]));
        let s = r"{\p1\clip(1,2,3,4)}m 1 1 l 2 2{\p0}text";
        let s = rewrite(
            "edit_transform_drawing",
            &json!({"scale_y":2,"scale_x":-3}),
            s,
        )
        .unwrap();
        assert_eq!(s, r"{\p1\clip(1,2,3,4)}m -3 2 l -6 4{\p0}text");
        let s = rewrite(
            "edit_clip",
            &json!({"path":"m 1 2 l 3 4","inverse":true}),
            &s,
        )
        .unwrap();
        assert_eq!(s, r"{\p1\iclip(m 1 2 l 3 4)}m -3 2 l -6 4{\p0}text");
        assert_eq!(plain(&s), "text");
        assert!(path("m 0 0 b 3 2", &json!({})).is_err());
    }
    #[test]
    fn style_copy_and_reassign() {
        let mut d = DOC.to_owned();
        let mut ids = vec![1];
        let args = json!({"from":"Default","to":"Sign"});
        run("edit_copy_style", &args, &mut d, &mut ids).unwrap();
        run("edit_replace_style", &args, &mut d, &mut ids).unwrap();
        let usage = run("edit_style_usage", &json!({}), &mut d, &mut ids).unwrap();
        assert_eq!(usage["style_usage"]["Sign"], json!([1]));
        assert_eq!(usage["undefined"], json!([]));
    }
}
