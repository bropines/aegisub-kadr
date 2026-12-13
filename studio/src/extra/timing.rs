use super::*;
use std::io::{BufWriter, Write};

pub(crate) fn save_timing(
    a: &Value,
    call: &mut impl FnMut(&str, Value) -> Result<Value, String>,
) -> Result<Value, String> {
    let keys = match a["action"].as_str() {
        Some("keyframe/save") => true,
        Some("timecode/save") => false,
        _ => return Err("Неизвестный тип данных".into()),
    };
    let path = Path::new(a["path"].as_str().ok_or("Не указан путь")?);
    if !path.is_absolute()
        || !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("txt"))
    {
        return Err("Выберите новый файл TXT".into());
    }
    let mut output = BufWriter::new(
        fs::File::create_new(path).map_err(|e| format!("Не удалось создать файл: {e}"))?,
    );
    let result = write_timing(keys, &mut output, call);
    drop(output);
    if let Err(e) = result {
        let _ = fs::remove_file(path);
        return Err(e);
    }
    Ok(a.clone())
}
fn write_timing(
    keys: bool,
    out: &mut impl Write,
    call: &mut impl FnMut(&str, Value) -> Result<Value, String>,
) -> Result<(), String> {
    let mut offset = 0;
    let mut count = None;
    let mut previous = None;
    let header = if keys {
        "# keyframe format v1\nfps 0\n"
    } else {
        "# timecode format v2\n"
    };
    out.write_all(header.as_bytes())
        .map_err(|e| e.to_string())?;
    loop {
        let v = call("video_timeline", json!({"offset":offset,"limit":10000}))?;
        let total = v["frame_count"].as_u64().ok_or("Нет информации о кадрах")?;
        if total == 0
            || v["offset"].as_u64() != Some(offset)
            || *count.get_or_insert(total) != total
        {
            return Err("Видеодорожка изменилась во время экспорта".into());
        }
        let times = v["timecodes_ms"].as_array().ok_or("Нет данных таймкодов")?;
        let end = offset + times.len() as u64;
        if times.is_empty() || end > total {
            return Err("Неполная последовательность кадров".into());
        }
        let values = if keys {
            v["keyframes"]
                .as_array()
                .ok_or("Нет данных о ключевых кадрах")?
        } else {
            times
        };
        for value in values {
            let n = value.as_u64().ok_or("Некорректный тайминг")?;
            if (keys && !(offset..end).contains(&n)) || previous.is_some_and(|p| p >= n) {
                return Err("Нарушена последовательность кадров".into());
            }
            writeln!(out, "{n}").map_err(|e| e.to_string())?;
            previous = Some(n);
        }
        offset = end;
        if offset == total {
            break;
        }
    }
    if previous.is_none() {
        return Err("Нет ключевых кадров для экспорта".into());
    }
    out.flush().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vfr_and_keyframe_exports_use_absolute_offsets() {
        for (keys, expected) in [
            (true, "# keyframe format v1\nfps 0\n0\n3\n"),
            (false, "# timecode format v2\n0\n37\n80\n123\n"),
        ] {
            let mut out = Vec::new();
            write_timing(keys, &mut out, &mut |name, args| {
                assert_eq!(name, "video_timeline");
                Ok(if args["offset"] == 0 {
                    json!({"frame_count":4,"offset":0,"timecodes_ms":[0,37],"keyframes":[0]})
                } else {
                    json!({"frame_count":4,"offset":2,"timecodes_ms":[80,123],"keyframes":[3]})
                })
            })
            .unwrap();
            assert_eq!(String::from_utf8(out).unwrap(), expected);
        }
    }
    #[test]
    fn failed_exports_remove_partial_files_and_preserve_existing_files() {
        let path =
            std::env::temp_dir().join(format!("kadr-timing-test-{}.txt", std::process::id()));
        let args = json!({"action":"keyframe/save","path":path});
        assert!(save_timing(&args, &mut |_, _| Err("disconnected".into())).is_err());
        assert!(!path.exists());
        fs::File::create_new(&path)
            .unwrap()
            .write_all(b"previous")
            .unwrap();
        assert!(save_timing(&args, &mut |_, _| unreachable!()).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"previous");
        fs::remove_file(path).unwrap();
    }
}
