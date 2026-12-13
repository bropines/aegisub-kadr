use serde_json::{json, Value};
use std::collections::HashSet;
type Result<T> = std::result::Result<T, String>;

pub fn tools() -> Vec<Value> {
    let mut tools = vec![];
    for (name,description) in [
 ("ass_delete","Remove the specified current event IDs. Keep at least one event. Read again for new IDs."),
 ("ass_reorder","Supply all current event IDs in desired order, including comments. IDs are renumbered afterwards.") ] {
 tools.push(json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":{"ids":{"type":"array","items":{"type":"integer","minimum":1},"uniqueItems":true,"minItems":1}},"required":["ids"],"additionalProperties":false}}));
 }
    tools.push(json!({"name":"ass_info","description":"Update Script Info fields. Set a value to null to remove it. Read via ass_read.script_info.","inputSchema":{"type":"object","properties":{"fields":{"type":"object","minProperties":1,"additionalProperties":{"type":["string","integer","null"]}}},"required":["fields"],"additionalProperties":false}}));
    tools
}

fn rows<'a>(doc: &'a str, section: &'a str) -> impl Iterator<Item = (usize, &'a str)> {
    let mut inside = false;
    doc.lines().enumerate().filter(move |(_, line)| {
        let line = line.trim_start_matches('\u{feff}').trim();
        if line.starts_with('[') && line.ends_with(']') {
            inside = line.eq_ignore_ascii_case(section);
            return false;
        }
        inside && !line.starts_with(';') && line.contains(':')
    })
}
pub fn events(doc: &str) -> Vec<usize> {
    rows(doc, "[Events]")
        .filter_map(|(i, line)| {
            let key = line.split_once(':')?.0.trim();
            (key.eq_ignore_ascii_case("dialogue") || key.eq_ignore_ascii_case("comment"))
                .then_some(i)
        })
        .collect()
}
pub fn info(doc: &str) -> Value {
    rows(doc, "[Script Info]")
        .filter_map(|(_, line)| line.split_once(':'))
        .map(|(k, v)| (k.trim().to_owned(), json!(v.trim())))
        .collect()
}
fn update(doc: &mut String, fields: &Value) -> Result<()> {
    let fields = fields
        .as_object()
        .filter(|f| !f.is_empty())
        .ok_or("Expected fields")?;
    let mut seen = HashSet::new();
    for (key, v) in fields {
        let k = key.to_ascii_lowercase();
        if key.trim() != key
            || key.is_empty()
            || key.contains([':', '[', ']', ';'])
            || key.chars().any(char::is_control)
            || !seen.insert(k.clone())
        {
            return Err(format!("Invalid or duplicate key {key}"));
        }
        let value = match v {
            Value::Null => None,
            Value::String(s) if !s.chars().any(char::is_control) => Some(s.trim().to_owned()),
            Value::Number(n) if n.is_i64() => Some(n.to_string()),
            _ => return Err(format!("Invalid value for {key}")),
        };
        let text = value.as_deref().unwrap_or("");
        match k.as_str() {
            "scripttype" if !text.eq_ignore_ascii_case("v4.00+") => {
                return Err("Only v4.00+ is supported".into())
            }
            "playresx" | "playresy" | "layoutresx" | "layoutresy"
                if value.is_some() && !matches!(text.parse::<u32>(), Ok(1..=65535)) =>
            {
                return Err("Invalid resolution".into())
            }
            "wrapstyle" if value.is_some() && !matches!(text, "0" | "1" | "2" | "3") => {
                return Err("Invalid WrapStyle".into())
            }
            _ => {}
        }
        let mut lines: Vec<_> = doc.lines().map(str::to_owned).collect();
        let header = lines
            .iter()
            .position(|l| {
                l.trim_start_matches('\u{feff}')
                    .trim()
                    .eq_ignore_ascii_case("[Script Info]")
            })
            .ok_or("Missing Script Info")?;
        let index = rows(doc, "[Script Info]")
            .find(|(_, l)| {
                l.split_once(':')
                    .unwrap()
                    .0
                    .trim()
                    .eq_ignore_ascii_case(key)
            })
            .map(|r| r.0);
        let entry = format!("{key}: {text}");
        match (index, value) {
            (Some(i), Some(_)) => lines[i] = entry,
            (Some(i), None) => {
                lines.remove(i);
            }
            (None, Some(_)) => lines.insert(header + 1, entry),
            _ => continue,
        }
        *doc = join(doc, lines);
    }
    Ok(())
}
fn join(doc: &str, mut lines: Vec<String>) -> String {
    if doc.ends_with('\n') {
        lines.push(String::new())
    }
    lines.join(if doc.contains("\r\n") { "\r\n" } else { "\n" })
}
pub fn run(name: &str, args: &Value, doc: &mut String, origin: &mut Vec<usize>) -> Result<Value> {
    if name == "ass_info" {
        update(doc, &args["fields"])?;
        return Ok(info(doc));
    }
    let slots = events(doc);
    let mut seen = HashSet::new();
    let mut order = vec![];
    for id in args["ids"]
        .as_array()
        .filter(|v| !v.is_empty())
        .ok_or("Expected ids")?
    {
        let n = id.as_u64().ok_or("Expected integer ID")? as usize;
        if n == 0 || n > slots.len() || !seen.insert(n) {
            return Err(format!("Invalid or duplicate ID {id}"));
        }
        order.push(n - 1);
    }
    if name == "ass_delete" {
        order = (0..slots.len())
            .filter(|i| !seen.contains(&(i + 1)))
            .collect();
    } else if order.len() != slots.len() {
        return Err("Include every event exactly once".into());
    }
    if order.is_empty() {
        return Err("Keep at least one event".into());
    }
    let mut lines: Vec<_> = doc.lines().map(str::to_owned).collect();
    let moved: Vec<_> = order.iter().map(|&i| lines[slots[i]].clone()).collect();
    for (&slot, row) in slots.iter().zip(moved) {
        lines[slot] = row
    }
    for &slot in slots[order.len()..].iter().rev() {
        lines.remove(slot);
    }
    *origin = order.iter().map(|&i| origin[i]).collect();
    *doc = join(doc, lines);
    Ok(json!({"total":order.len(),"original_ids":origin}))
}
