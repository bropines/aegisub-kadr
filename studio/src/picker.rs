//! Synchronous native dialogs. The caller must still create output files exclusively.
#[cfg(not(windows))]
pub fn pick(_: &str) -> Option<String> {
    None
}

#[cfg(windows)]
pub fn pick(kind: &str) -> Option<String> {
    use std::{fs, io::ErrorKind, path::Path};
    use windows_sys::Win32::UI::{
        Controls::Dialogs::{
            CommDlgExtendedError, GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER,
            OFN_FILEMUSTEXIST, OFN_HIDEREADONLY, OFN_NOCHANGEDIR, OFN_NOTESTFILECREATE,
            OFN_PATHMUSTEXIST, OPENFILENAMEW,
        },
        WindowsAndMessaging::{
            GetForegroundWindow, GetWindowThreadProcessId, MessageBoxW, MB_ICONWARNING, MB_OK,
        },
    };
    let (caption,filter,ext) = match kind {
        "keyframe/open" => ("Открыть ключевые кадры","Ключевые кадры\0*.txt;*.log;*.keyframes;*.qpfile\0Все файлы\0*.*",None),
        "timecode/open" => ("Открыть таймкоды","Таймкоды VFR\0*.txt;*.timecodes;*.tc\0Все файлы\0*.*",None),
        "keyframe/save" => ("Сохранить ключевые кадры","Ключевые кадры Aegisub v1\0*.txt",Some("txt")),
        "timecode/save" => ("Сохранить таймкоды","Таймкоды VFR v2\0*.txt",Some("txt")),
        "subtitle/open/charset" => ("Выбрать субтитры и кодировку","Субтитры\0*.ass;*.ssa;*.srt;*.ttxt\0Advanced SubStation Alpha\0*.ass\0SubRip\0*.srt",None),
        "subtitle/open/autosave" => ("Выбрать резервную копию","Субтитры Aegisub\0*.ass;*.ssa;*.srt",None),
        "attachment" => ("Добавить вложение","Шрифты и изображения\0*.ttf;*.ttc;*.otf;*.pfb;*.png;*.jpg;*.jpeg;*.bmp;*.gif",None),
        "extract" => ("Сохранить вложение с расширением","Все файлы\0*.*",None),
        "save_ssa" => ("Экспортировать SSA","SubStation Alpha\0*.ssa",Some("ssa")),
        "save_txt" => ("Экспортировать TXT","Текст\0*.txt",Some("txt")),
        "save_ttxt" => ("Экспортировать TTXT","MPEG-4 Timed Text\0*.ttxt",Some("ttxt")),
        "project_open" => ("Открыть субтитры","Субтитры UTF-8\0*.ass;*.ssa;*.srt;*.ttxt\0Advanced SubStation Alpha\0*.ass\0SubRip\0*.srt",None),
        "video_open" => ("Открыть видео","Видео\0*.mkv;*.mp4;*.avi;*.webm;*.mov;*.m4v;*.mpg;*.mpeg;*.wmv;*.ts;*.m2ts;*.flv;*.ogv\0Все файлы\0*.*",None),
        "audio_open" => ("Открыть аудиодорожку","Аудио и видео\0*.wav;*.flac;*.mp3;*.m4a;*.ogg;*.opus;*.aac;*.wma;*.ac3;*.mka;*.mkv;*.mp4;*.avi;*.webm;*.mov\0Все файлы\0*.*",None),
        "project_save_as" => ("Сохранить новую копию ASS","Субтитры ASS\0*.ass",Some("ass")),
        "model" => ("Выбрать модель Whisper","Модель whisper.cpp (GGML)\0*.bin",None),
        "wav" => ("Экспортировать звук в новый файл","Звук WAV\0*.wav",Some("wav")),
        "srt" => ("Открыть субтитры SRT","Субтитры SubRip\0*.srt",None),
        "save_srt" => ("Сохранить новый файл SRT","Субтитры SubRip\0*.srt",Some("srt")),
        _ => return None,
    };
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }
    let title = wide(caption);
    let mut filter = wide(filter);
    filter.push(0); // Win32 expects a double-NUL-terminated list of pairs.
    let extension = ext.map(wide);
    let mut path = vec![0u16; 32768];
    // Do not accidentally make another application's window modal.
    let owner = unsafe {
        let w = GetForegroundWindow();
        let mut pid = 0;
        GetWindowThreadProcessId(w, &mut pid);
        if pid == std::process::id() {
            w
        } else {
            std::ptr::null_mut()
        }
    };
    let warn = |s: &str| unsafe {
        MessageBoxW(
            owner,
            wide(s).as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONWARNING,
        )
    };
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: filter.as_ptr(),
        nFilterIndex: 1,
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as u32,
        lpstrTitle: title.as_ptr(),
        lpstrDefExt: extension.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
        Flags: OFN_HIDEREADONLY
            | OFN_NOCHANGEDIR
            | OFN_EXPLORER
            | OFN_PATHMUSTEXIST
            | if ext.is_some() || kind == "extract" {
                OFN_NOTESTFILECREATE
            } else {
                OFN_FILEMUSTEXIST
            },
        ..Default::default()
    };
    loop {
        // All pointers refer to buffers owned by this stack frame. Both APIs
        // are synchronous and nMaxFile is measured in UTF-16 code units.
        let ok = unsafe {
            if ext.is_some() || kind == "extract" {
                GetSaveFileNameW(&mut dialog)
            } else {
                GetOpenFileNameW(&mut dialog)
            }
        };
        if ok == 0 {
            let code = unsafe { CommDlgExtendedError() };
            if code != 0 {
                warn(&format!(
                    "Не удалось открыть диалог выбора файла (0x{code:X})."
                ));
            }
            return None;
        }
        let end = path.iter().position(|&n| n == 0)?;
        let Ok(name) = String::from_utf16(&path[..end]) else {
            warn("В имени файла есть недопустимые символы Unicode.");
            return None;
        };
        if let Some(ext) = ext {
            let file = Path::new(&name);
            if !file
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case(ext))
            {
                warn(&format!("Выберите имя с расширением .{ext}."));
                continue;
            }
            match fs::symlink_metadata(file) {
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Ok(_) => {
                    warn("Файл уже существует. Выберите новое имя.");
                    continue;
                }
                Err(e) => {
                    warn(&format!("Не удалось проверить путь. {e}"));
                    continue;
                }
            }
        }
        return Some(name);
    }
}
