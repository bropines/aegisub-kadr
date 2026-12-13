use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
#[cfg(windows)]
use windows_sys::Win32::{Foundation::CloseHandle, System::Memory::*, UI::WindowsAndMessaging::*};

#[derive(Clone, Copy, Default)]
pub struct Host(pub usize);

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
impl Host {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let Ok(handle) = cc.window_handle() else {
            return Self(0);
        };
        let RawWindowHandle::Win32(h) = handle.as_raw() else {
            return Self(0);
        };
        let id = h.hwnd.get() as usize;
        #[cfg(windows)]
        unsafe {
            let hwnd = id as _;
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            SetWindowLongPtrW(hwnd, GWL_STYLE, style | WS_CLIPCHILDREN as isize);
        }
        Self(id)
    }
    pub fn get(self, key: &str) -> usize {
        #[cfg(windows)]
        unsafe {
            return GetPropW(self.0 as _, wide(key).as_ptr()) as usize;
        }
        #[cfg(not(windows))]
        {
            let _ = key;
            0
        }
    }
    pub fn set(self, key: &str, value: usize) {
        #[cfg(windows)]
        unsafe {
            let key = wide(key);
            if value == 0 {
                RemovePropW(self.0 as _, key.as_ptr());
            } else {
                SetPropW(self.0 as _, key.as_ptr(), value as _);
            }
        }
        #[cfg(not(windows))]
        let _ = (key, value);
    }
    pub fn editor(self) -> bool {
        #[cfg(windows)]
        unsafe {
            return IsWindow(self.get("Kadr.Editor") as _) != 0;
        }
        #[cfg(not(windows))]
        false
    }
    pub fn view(self, y: usize) {
        if self.get("Kadr.View") != y {
            self.set("Kadr.View", y)
        }
    }
    pub fn menu(self, index: usize, x: usize) {
        self.set("Kadr.MenuX", x);
        self.set("Kadr.Menu", index + 1);
    }
    #[cfg(all(feature = "smoke", windows))]
    pub fn visible(self) -> bool {
        unsafe {
            let window = self.get("Kadr.Editor") as _;
            GetParent(window) == self.0 as _ && IsWindowVisible(window) != 0
        }
    }
}

#[cfg(windows)]
pub fn read(name: &str, w: usize, h: usize) -> Result<egui::ColorImage, String> {
    if !name.starts_with("Local\\KadrPixels-") || name.contains('\0') {
        return Err("Invalid frame mapping".into());
    }
    let bytes = w
        .checked_mul(h)
        .and_then(|n| n.checked_mul(4))
        .filter(|&n| n > 0 && n <= isize::MAX as usize)
        .ok_or("Invalid video dimensions")?;
    // The editor writes on the next player request only. The client issues one
    // request at a time and finishes copying before accepting another frame.
    unsafe {
        let map = OpenFileMappingW(FILE_MAP_READ, 0, wide(name).as_ptr());
        if map.is_null() {
            return Err("Не удалось открыть кадр".into());
        }
        let view = MapViewOfFile(map, FILE_MAP_READ, 0, 0, bytes);
        CloseHandle(map);
        if view.Value.is_null() {
            return Err("Не удалось прочитать кадр".into());
        }
        let source = std::slice::from_raw_parts(view.Value.cast::<u8>(), bytes);
        let pixels = source
            .chunks_exact(4)
            .map(|p| egui::Color32::from_rgb(p[2], p[1], p[0]))
            .collect();
        UnmapViewOfFile(view);
        Ok(egui::ColorImage {
            size: [w, h],
            pixels,
        })
    }
}
