use crate::{ass, Project};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
type Result<T> = std::result::Result<T, String>;

pub fn tools() -> Vec<Value> {
    let int = json!({"type":"integer"});
    let size = json!({"type":"integer","minimum":1,"maximum":65535});
    let mut area = json!({"x":int,"y":int,"width":size,"height":size});
    let mut block = area.clone();
    for name in ["start_ms", "end_ms", "id", "layer", "alpha"] {
        block[name] = int.clone()
    }
    block["angle"] = json!({"type":"number"});
    block["color"] = json!({"type":"string","pattern":"^#[0-9a-fA-F]{6}$"});
    block["style"] = json!({"type":"string"});
    area["time_ms"] = int.clone();
    area["zoom"] = json!({"type":"integer","minimum":1,"maximum":8});
    area["mode"] = json!({"type":"string","enum":["raw","ass"]});
    let required = json!(["x", "y", "width", "height"]);
    vec![
        json!({"name":"ass_layout","description":"Position and scale a text event. Replaces an earlier Kadr layout. Coordinates in PlayRes, scales in percent, angle in degrees. Inline formatting preserved.","inputSchema":{"type":"object","properties":{"id":int,"x":int,"y":int,"align":int,"scale_x":size,"scale_y":size,"angle":{"type":"number"},"layer":int},"required":["id","x","y"],"additionalProperties":false}}),
        json!({"name":"ass_block","description":"Create a filled vector rectangle or replace a Kadr block by id. Use PlayRes units, top-left x,y. Supply start_ms/end_ms for creation. RGB #RRGGBB, ASS alpha 0 opaque to 255 invisible, angle in degrees. On update resupply appearance (default black, opaque, angle 0).","inputSchema":{"type":"object","properties":block,"required":required,"additionalProperties":false}}),
        json!({"name":"image_region","description":"Inspect a region in video_frames JPEG pixel coordinates. Returns a zoomed crop, center pixel and average RGB. Default raw. For ass use live or external mode.","inputSchema":{"type":"object","properties":area,"required":required,"additionalProperties":false}}),
    ]
}
fn num(a: &Value, key: &str, min: i64, max: i64) -> Result<i64> {
    a[key]
        .as_i64()
        .filter(|v| (min..=max).contains(v))
        .ok_or_else(|| format!("{key} must be {min}..{max}"))
}
pub fn block(a: &Value, doc: &mut String) -> Result<Value> {
    let x = num(a, "x", -65535, 65535)?;
    let y = num(a, "y", -65535, 65535)?;
    let w = num(a, "width", 1, 65535)?;
    let h = num(a, "height", 1, 65535)?;
    let rgb = a
        .get("color")
        .map_or(Some("#000000"), Value::as_str)
        .and_then(|v| v.strip_prefix('#'))
        .filter(|v| v.len() == 6 && v.bytes().all(|c| c.is_ascii_hexdigit()))
        .ok_or("Expected #RRGGBB")?;
    let bgr = format!("{}{}{}", &rgb[4..], &rgb[2..4], &rgb[..2]);
    let alpha = if a.get("alpha").is_some() {
        num(a, "alpha", 0, 255)?
    } else {
        0
    };
    let angle = a
        .get("angle")
        .map_or(Some(0.), Value::as_f64)
        .filter(|v| v.abs() <= 3600.)
        .ok_or("Invalid angle")?;
    let mut row = json!({"text":format!(r"{{KadrBlock}}{{\an7\pos({x},{y})\bord0\shad0\fscx100\fscy100\frz{angle}\1c&H{bgr}&\alpha&H{alpha:02X}&\p1}}m 0 0 l {w} 0 {w} {h} 0 {h}{{\p0}}"),"raw":true});
    for k in ["start_ms", "end_ms", "style", "layer"] {
        if let Some(v) = a.get(k) {
            row[k] = v.clone()
        }
    }
    if a.get("id").is_none() {
        return ass::run("ass_add", &row, doc);
    }
    let id = num(a, "id", 1, i32::MAX.into())?;
    let page = ass::run("ass_read", &json!({"offset":id-1,"limit":1}), doc)?;
    if !page["lines"][0]["text"]
        .as_str()
        .is_some_and(|s| s.starts_with("{KadrBlock}"))
    {
        return Err("Expected Kadr block ID".into());
    }
    row["id"] = json!(id);
    ass::run("ass_edit", &json!({"edits":[row]}), doc)
}
pub fn region(p: &mut Project, a: &Value) -> Result<Vec<Value>> {
    let mut args = json!({});
    if let Some(t) = a.get("time_ms") {
        args["times_ms"] = json!([t]);
    }
    if p.live || p.external {
        args["mode"] = a.get("mode").cloned().unwrap_or(json!("raw"));
    } else if a["mode"] == "ass" {
        return Err("No draft renderer".into());
    }
    let frames = p.call("video_frames", &args)?;
    let data = frames
        .iter()
        .find(|f| f["type"] == "image")
        .and_then(|f| f["data"].as_str())
        .ok_or("No frame")?;
    let img = image::load_from_memory(&STANDARD.decode(data).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let x = num(a, "x", 0, 65535)? as u32;
    let y = num(a, "y", 0, 65535)? as u32;
    let w = num(a, "width", 1, 65535)? as u32;
    let h = num(a, "height", 1, 65535)? as u32;
    let z = if a.get("zoom").is_some() {
        num(a, "zoom", 1, 8)? as u32
    } else {
        1
    };
    if x + w > img.width() || y + h > img.height() || w * z > 4096 || h * z > 4096 {
        return Err(format!(
            "Outside {}x{} frame or zoomed edge >4096",
            img.width(),
            img.height()
        ));
    }
    let crop = img.crop_imm(x, y, w, h).to_rgb8();
    let mut sum = [0u64; 3];
    for px in crop.pixels() {
        for c in 0..3 {
            sum[c] += px[c] as u64
        }
    }
    let avg = sum.map(|c| c / u64::from(w * h));
    let center = crop[(w / 2, h / 2)].0;
    let scaled = image::imageops::resize(&crop, w * z, h * z, image::imageops::FilterType::Nearest);
    let mut bytes = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 96)
        .encode_image(&scaled)
        .map_err(|e| e.to_string())?;
    let mut content = crate::content(
        json!({"frame_size":[img.width(),img.height()],"center_rgb":center,"mean_rgb":avg}),
    );
    content.push(json!({"type":"image","mimeType":"image/jpeg","data":STANDARD.encode(bytes)}));
    Ok(content)
}

pub fn layout(a: &Value, doc: &mut String) -> Result<Value> {
    let id = num(a, "id", 1, i32::MAX.into())?;
    let x = num(a, "x", -65535, 65535)?;
    let y = num(a, "y", -65535, 65535)?;
    let opt = |k: &str, default, max| {
        if a.get(k).is_some() {
            num(a, k, 1, max)
        } else {
            Ok(default)
        }
    };
    let align = opt("align", 5, 9)?;
    let sx = opt("scale_x", 100, 65535)?;
    let sy = opt("scale_y", 100, 65535)?;
    let angle = a
        .get("angle")
        .map_or(Some(0.), Value::as_f64)
        .filter(|v| v.abs() <= 3600.)
        .ok_or("Invalid angle")?;
    let page = ass::run("ass_read", &json!({"offset":id-1,"limit":1}), doc)?;
    let raw = page["lines"][0]["text"].as_str().ok_or("Missing event")?;
    let body = if let Some(tag) = raw.strip_prefix("{KadrLayout}{") {
        tag.split_once('}').ok_or("Bad layout tag")?.1
    } else {
        raw
    };
    if body.contains(r"\pos(") || body.contains(r"\move(") || body.starts_with("{KadrBlock}") {
        return Err("Existing position or motion: use raw ass_edit to resolve explicitly".into());
    }
    let mut edit = json!({"id":id,"raw":true,"text":format!(r"{{KadrLayout}}{{\an{align}\pos({x},{y})\fscx{sx}\fscy{sy}\frz{angle}}}{body}")});
    if let Some(layer) = a.get("layer") {
        edit["layer"] = layer.clone()
    }
    ass::run("ass_edit", &json!({"edits":[edit]}), doc)
}
