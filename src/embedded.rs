use base64::{engine::general_purpose::STANDARD, Engine};
use image::{codecs::jpeg::JpegEncoder, ImageFormat};
use serde_json::{json, Value};
use std::path::Path;

pub fn descriptor()->Value {
    json!({
        "name":"video_frames",
        "description":"Inspect actual frame snapshots supplied by Aegisub. Returns the playhead image and/or selected line midpoints. No external decoder. These are exported frames, not a render of unpublished edits. Use project_status to see available times. To refresh, export again in Aegisub and pull.",
        "inputSchema":{"type":"object","properties":{
            "times_ms":{"type":"array","minItems":1,"maxItems":7,"items":{"type":"integer","minimum":0},"description":"Exact time_ms from snapshot or snapshot.frames. Omit for all captured images."}
        },"additionalProperties":false},
        "annotations":{"readOnlyHint":true}
    })
}

pub fn read(dir:&Path,ctx:&Value,args:&Value)->Result<Vec<Value>,String> {
    let mut files=Vec::new();
    if ctx["frame_file"]=="kadr-frame.bmp" {
        files.push((ctx["time_ms"].as_u64(),"kadr-frame.bmp".to_string()));
    }
    if let Some(items)=ctx["frames"].as_array(){
        for item in items.iter().take(6) {
            let f=item["file"].as_str().ok_or("Missing frame filename")?;
            if !(1..=6).any(|n|f==format!("kadr-frame-{n}.bmp")){return Err("Invalid frame filename".into())}
            files.push((item["time_ms"].as_u64(),f.to_owned()));
        }
    }
    if files.is_empty(){
        return Err(format!("No Aegisub frame. {}",
            ctx["frame_error"].as_str().unwrap_or("Open video and export from a build with aegisub.get_frame.")));
    }
    if args.get("mode").is_some() || args.get("width").is_some() {
        return Err("Embedded mode returns captured frames only. Omit mode and width.".into())
    }
    if let Some(times)=args.get("times_ms") {
        let wanted=times.as_array().filter(|v|(1..=7).contains(&v.len())).ok_or("Invalid times_ms")?;
        if wanted.iter().any(|t|!t.is_u64()||!files.iter().any(|(ms,_)|*ms==t.as_u64())){
            return Err("Only exported timestamps are available. See project_status.".into())
        }
        files.retain(|(ms,_)|wanted.iter().any(|t|t.as_u64()==*ms));
    }
    let mut items=Vec::new();
    for (time,name) in files {
        let path=dir.join(name);
        let meta=path.symlink_metadata().map_err(|e|e.to_string())?;
        if !meta.is_file() || meta.len()>8_000_000 { return Err("Invalid BMP file".into()) }
        let bytes=std::fs::read(path).map_err(|e|e.to_string())?;
        if bytes.len()<54 || !bytes.starts_with(b"BM") {return Err("Bad BMP header".into())}
        let dim=|i:usize| i32::from_le_bytes(bytes[i..i+4].try_into().unwrap()).unsigned_abs();
        if dim(18)>1920 || dim(22)>1080 {return Err("Frame too large".into())}
        let rgb=image::load_from_memory_with_format(&bytes,ImageFormat::Bmp).map_err(|e|e.to_string())?.into_rgb8();
        let mut data=Vec::new();
        JpegEncoder::new_with_quality(&mut data,91).encode_image(&rgb).map_err(|e|e.to_string())?;
        items.push(json!({"type":"text","text":format!("Aegisub snapshot | {} | {}x{}", time.map(|v|format!("{v} ms")).unwrap_or_else(||"playhead".into()),rgb.width(),rgb.height())}));
        items.push(json!({"type":"image","mimeType":"image/jpeg","data":STANDARD.encode(data)}));
    }
    Ok(items)
}

#[test]
fn rejects_paths_outside_bridge(){
    let ctx=json!({"frames":[{"file":"../other.bmp","time_ms":0}]});
    assert!(read(Path::new("."),&ctx,&json!({})).is_err());
}
