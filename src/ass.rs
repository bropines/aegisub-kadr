//! UTF-8 ASS v4+ edits. Keep original line endings, metadata and untouched lines.
use serde_json::{json, Value};
use std::collections::HashSet;

const STYLE: &str = "Name,Fontname,Fontsize,PrimaryColour,SecondaryColour,OutlineColour,BackColour,Bold,Italic,Underline,StrikeOut,ScaleX,ScaleY,Spacing,Angle,BorderStyle,Outline,Shadow,Alignment,MarginL,MarginR,MarginV,Encoding";
const EVENT: &str = "Layer,Start,End,Style,Name,MarginL,MarginR,MarginV,Effect,Text";
const DEFAULT: &str = "Default,Arial,40,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,2,20,20,20,1";

type Res<T> = Result<T, String>;

pub fn tools() -> Vec<Value> {
    let positive = json!({"type":"integer","minimum":0});
    let string = json!({"type":"string"});
    let add = json!({
        "text":string, "start_ms":positive, "end_ms":positive,
        "layer":positive, "actor":string, "style":string,"comment":{"type":"boolean"},"effect":string,"margin_l":positive,"margin_r":positive,"margin_v":positive
    });
    let mut edit = add.clone();
    edit["id"] = json!({"type":"integer","minimum":1});
    edit["raw"] = json!({"type":"boolean"});
    edit["segments"] = json!({"type":"array","items":string});
    let mut fields = json!({});
    for key in STYLE.split(',').skip(1) {
        fields[key] = if key == "Fontname" || key.ends_with("Colour") {
            string.clone()
        } else {
            json!({"type":"number"})
        };
    }
    vec![
        json!({"name":"ass_read","description":"Read ASS v4+ styles, resolution and events. Zero-based offset, max 500 rows. IDs are 1-based Dialogue + Comment order. Segments exclude override blocks, vector drawings and hard breaks.",
            "inputSchema":{"type":"object","properties":{"offset":positive,"limit":{"type":"integer","minimum":1,"maximum":500}},"additionalProperties":false}}),
        json!({"name":"ass_edit","description":"Batch-edit events. Supply either segments (same count, plain translated runs) or text with original ASS blocks and breaks intact. Use raw:true with text for intentional ASS overrides, e.g. {\\an8\\pos(320,80)}Title. Times use milliseconds rounded to 10 ms.",
            "inputSchema":{"type":"object","properties":{"edits":{"type":"array","minItems":1,"items":{"type":"object","properties":edit,"required":["id"],"additionalProperties":false}}},"required":["edits"],"additionalProperties":false}}),
        json!({"name":"ass_style","description":"Update a style or create one by copying base (default Default). Field names follow ASS. Colours &HAABBGGRR, alpha 00 opaque. Bold/Italic/Underline/StrikeOut use -1 for on, 0 off. Alignment 1..9 like a numpad. Assign using ass_edit.",
            "inputSchema":{"type":"object","properties":{"name":string,"base":string,"fields":{"type":"object","properties":fields,"additionalProperties":false}},"required":["name","fields"],"additionalProperties":false}}),
        json!({"name":"ass_add","description":"Append dialogue or a sign. Accepts raw ASS tags in text, e.g. {\\an5\\pos(500,120)\\frz8}Shop. Coordinates use PlayRes. Defaults to style Default and layer 0. Times rounded to 10 ms.",
            "inputSchema":{"type":"object","properties":add,"required":["text","start_ms","end_ms"],"additionalProperties":false}})
    ]
}

fn clean(s: &str) -> Res<&str> {
    if s.contains(['\r','\n','\0']) { return Err("Use ASS \\N instead of a literal newline".into()); }
    Ok(s)
}

fn field(s:&str) -> Res<&str> {
    if s.contains(',') { return Err("Commas permitted only in event text".into()); }
    clean(s)
}

fn string<'a>(a:&'a Value,k:&str)->Res<&'a str>{
    a[k].as_str().ok_or_else(|| format!("Expected string: {k}"))
}

fn uint(a:&Value,k:&str,default:u64)->Res<u64>{
    match a.get(k) {
        None => Ok(default),
        Some(v) => v.as_u64().ok_or_else(||format!("Expected nonnegative integer: {k}"))
    }
}

fn ms(s:&str) -> Res<u64> {
    let bad = || format!("Invalid ASS time {s}");
    let mut p = s.trim().split([':', '.']);
    let mut number = || p.next().and_then(|v| v.parse::<u64>().ok()).ok_or_else(bad);
    let (h,m,sec,cs)=(number()?,number()?,number()?,number()?);
    if h>999 || m>=60 || sec>=60 || cs>=100 || p.next().is_some() {return Err(bad());}
    Ok(((h*60+m)*60+sec)*1000+cs*10)
}

fn timestamp(t:u64)->Res<String>{
    if t >= 3_600_000_000-5 {return Err("Time out of range".into());}
    let c=(t+5)/10;
    Ok(format!("{}:{:02}:{:02}.{:02}",c/360_000,c/6000%60,c/100%60,c%100))
}

// Each run is either locked ASS markup or editable text.
fn runs(mut s:&str)->Vec<(bool,&str)> {
    let mut out=vec![];
    let mut i=0;
    let mut drawing=false;
    while i<s.len(){
        let len=match s.as_bytes()[i]{
            b'{' => s[i..].find('}').map(|n|n+1).unwrap_or(0),
            b'\\' if matches!(s.as_bytes().get(i+1), Some(b'N'|b'n'|b'h')) => 2,
            _ => 0
        };
        if len==0 { i+=1; continue; }
        if i>0 { out.push((drawing,&s[..i])); }
        let part=&s[i..i+len];
        if part.starts_with('{'){
            for tag in part[1..part.len()-1].split('\\').skip(1){
                if tag.starts_with('r'){drawing=false;}
                if let Some(scale)=tag.strip_prefix('p'){
                    if let Ok(n)=scale.trim().parse::<i32>(){drawing=n>0;}
                }
            }
        }
        out.push((true,part));
        s=&s[i+len..]; i=0;
    }
    if !s.is_empty(){out.push((drawing,s));}
    out
}

fn replace_text(old:&str,a:&Value)->Res<String>{
    let raw=match a.get("raw"){
        None=>false,
        Some(v)=>v.as_bool().ok_or("Expected boolean raw")?
    };
    let orig=runs(old);
    let text=if let Some(v)=a.get("segments"){
        if a.get("text").is_some() || raw {return Err("Use segments alone or text with optional raw".into());}
        let mut segments=v.as_array().ok_or("Expected segments array")?.iter();
        let mut result=String::new();
        for &(locked,part) in &orig {
            result.push_str(if locked {part} else {
                segments.next().and_then(Value::as_str).ok_or("Missing translated segment")?
            });
        }
        if segments.next().is_some(){return Err("Too many translated segments".into());}
        result
    }else{
        string(a,"text")?.to_owned()
    };
    clean(&text)?;
    if !raw && orig.iter().filter(|x|x.0).ne(runs(&text).iter().filter(|x|x.0)){
        return Err("ASS tags or breaks changed. Use segments, or raw:true for intentional formatting".into());
    }
    Ok(text)
}

struct Row {
    idx:usize,
    prefix:String,
    data:Vec<String>,
}

impl Row{
    fn write(&self,lines:&mut [String]){
        let line=&mut lines[self.idx];
        let eol=&line[line.trim_end_matches(['\r','\n']).len()..];
        *line=format!("{}{}{}",self.prefix,self.data.join(","),eol);
    }
    fn style(&self)->Value {
        Value::Object(STYLE.split(',').zip(self.data.iter()).map(|(k,v)|(k.to_owned(),json!(v))).collect())
    }
    fn event(&self,id:usize)->Res<Value>{
        let d=&self.data;
        let segments:Vec<_>=runs(&d[9]).into_iter().filter_map(|(locked,s)| (!locked).then_some(s)).collect();
        Ok(json!({"id":id,"layer":d[0].trim().parse::<i64>().unwrap_or(0),
            "start_ms":ms(&d[1])?,"end_ms":ms(&d[2])?,"style":d[3],"actor":d[4],
            "comment":self.prefix.trim_start().to_ascii_lowercase().starts_with("comment:"),
            "margin_l":d[5],"margin_r":d[6],"margin_v":d[7],"effect":d[8],"text":d[9],"segments":segments}))
    }
    fn edit(&mut self,a:&Value,styles:&[Row])->Res<()>{
        let d=&mut self.data;
        if let Some(k)=a.as_object().ok_or("Expected edit object")?.keys().find(|k|!matches!(k.as_str(),"layer"|"actor"|"style"|"start_ms"|"end_ms"|"text"|"segments"|"raw"|"id"|"effect"|"comment"|"margin_l"|"margin_r"|"margin_v")){
            return Err(format!("Unknown event field {k}"));
        }
        if a.get("style").is_some(){
            let style=field(string(a,"style")?)?;
            if !styles.iter().any(|r| r.data[0]==style){return Err(format!("Unknown style {style}"));}
            d[3]=style.into();
        }
        if a.get("actor").is_some(){d[4]=field(string(a,"actor")?)?.into();}
        if a.get("effect").is_some(){d[8]=field(string(a,"effect")?)?.into();}
        if let Some(v)=a.get("comment"){self.prefix=if v.as_bool().ok_or("Expected boolean comment")?{"Comment: ".into()}else{"Dialogue: ".into()};}
        for (i,key) in [(5,"margin_l"),(6,"margin_r"),(7,"margin_v")]{if a.get(key).is_some(){let n=uint(a,key,0)?;if n>9999{return Err("Margin out of range".into())}d[i]=n.to_string();}}
        if a.get("layer").is_some(){
            let layer=uint(a,"layer",0)?;
            if layer>i32::MAX as u64{return Err("Layer out of range".into());}
            d[0]=layer.to_string();
        }
        if a.get("start_ms").is_some() || a.get("end_ms").is_some(){
            for (i,key) in [(1,"start_ms"),(2,"end_ms")]{
                if a.get(key).is_some(){d[i]=timestamp(uint(a,key,0)?)?;}
            }
            if ms(&d[1])?>=ms(&d[2])?{return Err("end_ms must follow start_ms after rounding".into());}
        }
        if a.get("text").is_some() || a.get("segments").is_some(){d[9]=replace_text(&d[9],a)?;}
        Ok(())
    }
}

fn set_style(row:&mut Row,fields:&Value)->Res<()>{
    for (key,val) in fields.as_object().ok_or("Expected fields object")? {
        let i=STYLE.split(',').position(|s|s==key).ok_or_else(||format!("Unknown ASS field {key}"))?;
        let value=match i{
            0=>return Err("Use name to select a style".into()),
            1=>field(val.as_str().ok_or("Expected Fontname string")?)?.trim().to_owned(),
            3..=6=>{
                let c=val.as_str().unwrap_or("").trim();
                if c.len()!=10 || !c.starts_with("&H") || !c[2..].bytes().all(|b|b.is_ascii_hexdigit()){
                    return Err(format!("{key} must be &HAABBGGRR"));
                }
                c.to_ascii_uppercase()
            }
            _=>{
                let n=val.as_f64().ok_or_else(||format!("Expected number: {key}"))?;
                let valid=match i{
                    2|11|12=>n>0.0,
                    7..=10=>n==0.0 || n== -1.0,
                    15=>n==1.0 || n==3.0,
                    16|17=>n>=0.0,
                    18=>n.fract()==0.0 && (1.0..=9.0).contains(&n),
                    19..=22=>n.fract()==0.0 && n>=0.0,
                    _=>true,
                };
                if !valid || n.abs()>1_000_000.0{return Err(format!("Invalid {key} value"));}
                n.to_string()
            }
        };
        if value.is_empty(){return Err(format!("Empty {key}"));}
        row.data[i]=value;
    }
    Ok(())
}

fn append(lines:&mut Vec<String>,end:Option<usize>,row:&Row,eol:&str)->Res<()>{
    let i=end.ok_or("Required ASS section missing")?;
    let last=i==lines.len() && i>0 && !lines[i-1].ends_with('\n');
    let text=format!("{}{}",row.prefix,row.data.join(","));
    lines.insert(i,if last {format!("{eol}{text}")} else {format!("{text}{eol}")});
    Ok(())
}

pub fn run(name:&str,args:&Value,doc:&mut String)->Res<Value>{
    let eol=if doc.contains("\r\n"){"\r\n"}else{"\n"};
    let mut lines:Vec<String>=doc.split_inclusive('\n').map(str::to_owned).collect();
    let mut section=String::new();
    let (mut events,mut styles)=(vec![],vec![]);
    let (mut event_end,mut style_end)=(None,None);
    let (mut x,mut y)=(None::<u32>,None::<u32>);
    for (i,line) in lines.iter().enumerate(){
        let s=line.trim_end_matches(['\r','\n']);
        let t=s.trim_start_matches('\u{feff}').trim();
        if t.starts_with('[') && t.ends_with(']'){section=t.to_ascii_lowercase();}
        match section.as_str(){
            "[events]"=>event_end=Some(i+1),
            "[v4+ styles]"=>style_end=Some(i+1),
            "[script info]"=>{},
            _=>continue
        }
        let Some((key,value))=s.split_once(':') else{continue};
        let key=key.trim().to_ascii_lowercase();
        let value=value.trim_start();
        if section=="[script info]"{
            match key.as_str(){
                "playresx"=>x=value.trim().parse().ok(),
                "playresy"=>y=value.trim().parse().ok(),
                _=>{}
            }
            continue;
        }
        let is_event=section=="[events]";
        let format=if is_event{EVENT}else{STYLE};
        if key=="format"{
            let actual=value.split(',').map(str::trim).collect::<Vec<_>>().join(",");
            if !actual.eq_ignore_ascii_case(format) && !(is_event && actual.eq_ignore_ascii_case(&EVENT.replace("Name","Actor"))){
                return Err(format!("Unsupported format in {section}. Save as standard ASS v4+ in Aegisub first"));
            }
            continue;
        }
        if !(if is_event{key=="dialogue"||key=="comment"}else{key=="style"}){continue;}
        let n=format.split(',').count();
        let data:Vec<_>=value.splitn(n,',').map(str::to_owned).collect();
        if data.len()!=n{return Err(format!("Malformed {key} on line {}",i+1));}
        let row=Row{idx:i,prefix:s[..s.len()-value.len()].into(),data};
        if is_event {events.push(row);} else {styles.push(row);}
    }
    let result=match name{
        "ass_read"=>{
            let start=uint(args,"offset",0)? as usize;
            let limit=uint(args,"limit",100)?;
            if !(1..=500).contains(&limit){return Err("limit must be 1..500".into());}
            let page:Res<Vec<_>>=events.iter().enumerate().skip(start).take(limit as usize).map(|(i,r)|r.event(i+1)).collect();
            return Ok(json!({"lines":page?,"total":events.len(),"styles":styles.iter().map(Row::style).collect::<Vec<_>>(),
                "script_info":crate::structure::info(doc),"play_res_x":x,"play_res_y":y,"offset":start}));
        }
        "ass_edit"=>{
            let edits=args["edits"].as_array().filter(|x|!x.is_empty()).ok_or("Expected nonempty edits")?;
            let mut seen=HashSet::new();
            for a in edits{
                let id=uint(a,"id",0)? as usize;
                if id==0 || id>events.len(){return Err(format!("Unknown event {id}"));}
                if !seen.insert(id){return Err(format!("Duplicate event {id}"));}
                let row=&mut events[id-1];
                row.edit(a,&styles).map_err(|e|format!("Event {id}: {e}"))?;
                row.write(&mut lines);
            }
            json!({"updated":edits.len()})
        }
        "ass_add"=>{
            let mut a=args.clone();
            if a.get("start_ms").is_none() || a.get("end_ms").is_none(){return Err("Required: start_ms and end_ms".into());}
            string(&a,"text")?;
            a["raw"]=json!(true);
            if a.get("style").is_none(){a["style"]=json!("Default");}
            let mut row=Row{idx:0,prefix:"Dialogue: ".into(),data:"0,0:00:00.00,0:00:00.00,Default,,0,0,0,,".split(',').map(str::to_owned).collect()};
            row.edit(&a,&styles)?;
            append(&mut lines,event_end,&row,eol)?;
            row.event(events.len()+1)?
        }
        "ass_style"=>{
            let name=field(string(args,"name")?)?.trim();
            if name.is_empty(){return Err("Empty style name".into());}
            if let Some(row)=styles.iter_mut().find(|r|r.data[0]==name){
                set_style(row,&args["fields"])?;
                row.write(&mut lines);
                row.style()
            }else{
                let base=args["base"].as_str().unwrap_or("Default");
                let data=match styles.iter().find(|r|r.data[0]==base){
                    Some(r)=>r.data.clone(),
                    None if base=="Default"=>DEFAULT.split(',').map(str::to_owned).collect(),
                    None=>return Err(format!("Unknown base style {base}"))
                };
                let mut row=Row{idx:0,prefix:"Style: ".into(),data};
                row.data[0]=name.into();
                set_style(&mut row,&args["fields"])?;
                append(&mut lines,style_end,&row,eol)?;
                row.style()
            }
        }
        _=>return Err(format!("Unknown ASS tool {name}"))
    };
    *doc=lines.concat();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample()->String{
        format!("\u{feff}[Script Info]\r\nPlayResX: 1280\r\nPlayResY: 720\r\n[V4+ Styles]\r\nFormat: {STYLE}\r\nStyle: {DEFAULT}\r\n[Events]\r\nFormat: {EVENT}\r\nComment: 0,0:00:00.00,0:00:00.00,Default,Note,0,0,0,,notes\r\nDialogue: 1,0:00:00.20,0:00:01.50,Default,Aki,0,0,0,,{{\\i1}}ねえ, 君\\N海{{\\i0}}")
    }

    #[test]
    fn translate_runs_losslessly(){
        let mut doc=sample();
        let page=run("ass_read",&json!({"offset":1,"limit":1}),&mut doc).unwrap();
        assert_eq!(page["play_res_x"],1280);
        assert_eq!(page["lines"][0]["id"],2);
        assert_eq!(page["lines"][0]["segments"],json!(["ねえ, 君","海"]));
        run("ass_edit",&json!({"edits":[{"id":2,"segments":["Смотри, там","море"]}]}),&mut doc).unwrap();
        assert_eq!(doc,sample().replace("ねえ, 君","Смотри, там").replace("海","море"));
    }

    #[test]
    fn drawings_are_not_translation_runs(){
        let old=r"{\p1}m 0 0 l 1 1{\p0}Shop";
        assert_eq!(replace_text(old,&json!({"segments":["店"]})).unwrap(),r"{\p1}m 0 0 l 1 1{\p0}店");
        assert!(replace_text(old,&json!({"text":r"{\p1}X{\p0}Shop"})).is_err());
    }

    #[test]
    fn failed_batch_changes_nothing(){
        let mut doc=sample();
        for edit in [
            json!({"id":2,"text":"oops"}),
            json!({"id":2,"segments":["a","b{\\k1}"]}),
            json!({"id":2,"text":"oops\nDialogue: injected","raw":true}),
            json!({"id":2,"style":"missing"}),
            json!({"id":2,"start_ms":1499}),
        ]{
            assert!(run("ass_edit",&json!({"edits":[{"id":1,"actor":"B"},edit]}),&mut doc).is_err());
            assert_eq!(doc,sample());
        }
    }

    #[test]
    fn add_sign_and_change_style(){
        let mut doc=sample();
        run("ass_style",&json!({"name":"Sign","fields":{"Fontname":"Noto Sans","Alignment":8,"PrimaryColour":"&H0000FFFF"}}),&mut doc).unwrap();
        run("ass_style",&json!({"name":"Sign","fields":{"Bold":-1}}),&mut doc).unwrap();
        run("ass_add",&json!({"style":"Sign","text":"{\\pos(30,40)}A,B","start_ms":115,"end_ms":2560}),&mut doc).unwrap();
        run("ass_edit",&json!({"edits":[{"id":2,"style":"Sign","raw":true,"text":"{\\an8}New"}]}),&mut doc).unwrap();
        assert!(doc.contains("Style: Sign,Noto Sans,40,&H0000FFFF,"));
        assert!(doc.ends_with("\r\nDialogue: 0,0:00:00.12,0:00:02.56,Sign,,0,0,0,,{\\pos(30,40)}A,B"));
        let page=run("ass_read",&json!({}),&mut doc).unwrap();
        assert_eq!(page["lines"][1]["style"],"Sign");
        assert_eq!(page["lines"][2]["start_ms"],120);
        assert_eq!(page["styles"][1]["Bold"],"-1");
    }
}
