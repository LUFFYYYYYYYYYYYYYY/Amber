use crate::model::*;
use std::{
    path::PathBuf,
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering::SeqCst},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::Security::Cryptography::*;
pub use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
pub static GENERATION: AtomicU64 = AtomicU64::new(1);
pub static RUNNING: AtomicBool = AtomicBool::new(false);
pub static STOP: AtomicBool = AtomicBool::new(false);
pub static MIC: AtomicBool = AtomicBool::new(false);
pub static PILL: AtomicIsize = AtomicIsize::new(0);
pub static SETTINGS: AtomicIsize = AtomicIsize::new(0);
pub static LEVEL: AtomicU32 = AtomicU32::new(0);
pub static HUMAN: AtomicU64 = AtomicU64::new(0);
pub static TARGET: AtomicIsize = AtomicIsize::new(0);
pub static HOOKS: AtomicBool = AtomicBool::new(false);
pub static VISIBLE: AtomicBool = AtomicBool::new(false);
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
pub fn ms() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}
pub fn cancel() -> u64 {
    RUNNING.store(false, SeqCst);
    GENERATION.fetch_add(1, SeqCst) + 1
}
pub fn halt() {
    cancel();
    MIC.store(false, SeqCst);
    STOP.store(true, SeqCst)
}
pub fn check(id: u64) -> R<()> {
    if GENERATION.load(SeqCst) != id || STOP.load(SeqCst) {
        Err("Остановлено".into())
    } else {
        Ok(())
    }
}
pub unsafe fn title(h: HWND) -> String {
    let mut b = [0; 512];
    let n = GetWindowTextW(h, b.as_mut_ptr(), 512);
    String::from_utf16_lossy(&b[..n as usize])
}
pub fn private() -> bool {
    unsafe {
        let s = title(GetForegroundWindow()).to_lowercase();
        [
            "1password",
            "bitwarden",
            "keepass",
            "keeper password",
            "менеджер паролей",
            "password manager",
        ]
        .iter()
        .any(|k| s.contains(k))
    }
}
pub fn own(h: HWND) -> bool {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(h, &mut pid);
        pid == std::process::id()
    }
}
pub fn safe(id: u64) -> R<()> {
    check(id)?;
    if private() {
        halt();
        return Err("Приватное окно".into());
    }
    if !HOOKS.load(SeqCst) {
        return Err("Перехват ввода недоступен".into());
    }
    if own(unsafe { GetForegroundWindow() }) {
        return Err("Переключитесь в нужное окно".into());
    }
    Ok(())
}
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Screen {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Screen {
    pub fn active() -> Self {
        unsafe {
            let hwnd = TARGET.load(SeqCst) as HWND;
            let m = MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY);
            let mut info: MONITORINFO = std::mem::zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            GetMonitorInfoW(m, &mut info);
            let r = info.rcMonitor;
            Self {
                x: r.left,
                y: r.top,
                w: r.right - r.left,
                h: r.bottom - r.top,
            }
        }
    }
    pub fn pt(self, x: i32, y: i32) -> R<(i32, i32)> {
        if !(0..=1000).contains(&x) || !(0..=1000).contains(&y) {
            return Err("Точка вне экрана".into());
        }
        Ok((
            self.x + ((self.w - 1) * x + 500) / 1000,
            self.y + ((self.h - 1) * y + 500) / 1000,
        ))
    }
    pub fn capture(self) -> R<Frame> {
        unsafe {
            if private() || !VISIBLE.load(SeqCst) {
                return Err("Захват заблокирован".into());
            }
            let w = self.w.min(1280);
            let h = self.h * w / self.w;
            let d = GetDC(null_mut());
            let dc = CreateCompatibleDC(d);
            let mut bits = null_mut();
            let bmp = CreateDIBSection(d, &dib(w, h), DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            let old = SelectObject(dc, bmp);
            SetStretchBltMode(dc, HALFTONE);
            SetBrushOrgEx(dc, 0, 0, null_mut());
            let ok = StretchBlt(dc, 0, 0, w, h, d, self.x, self.y, self.w, self.h, SRCCOPY);
            GdiFlush();
            let mut rgb = Vec::with_capacity((w * h * 3) as usize);
            if ok != 0 && !bits.is_null() {
                for p in std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize)
                    .chunks_exact(4)
                {
                    rgb.extend_from_slice(&[p[2], p[1], p[0]])
                }
            }
            SelectObject(dc, old);
            DeleteObject(bmp);
            DeleteDC(dc);
            ReleaseDC(null_mut(), d);
            if rgb.is_empty() || private() {
                return Err("Кадр недоступен".into());
            }
            Ok(Frame {
                rgb,
                w: w as u32,
                h: h as u32,
            })
        }
    }
}
pub fn dib(w: i32, h: i32) -> BITMAPINFO {
    unsafe {
        let mut i: BITMAPINFO = std::mem::zeroed();
        i.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        i.bmiHeader.biWidth = w;
        i.bmiHeader.biHeight = -h;
        i.bmiHeader.biPlanes = 1;
        i.bmiHeader.biBitCount = 32;
        i
    }
}
pub struct Frame {
    pub rgb: Vec<u8>,
    pub w: u32,
    pub h: u32,
}
impl Frame {
    pub fn jpeg(&self) -> R<Vec<u8>> {
        let mut out = vec![];
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 73)
            .encode(&self.rgb, self.w, self.h, image::ExtendedColorType::Rgb8)
            .map_err(|e| e.to_string())?;
        Ok(out)
    }
    pub fn changed(&self, other: &Self) -> bool {
        self.rgb
            .iter()
            .zip(other.rgb.iter())
            .step_by(15)
            .filter(|(x, y)| x.abs_diff(**y) > 22)
            .take(25)
            .count()
            >= 25
    }
}
pub fn tree(s: Screen) -> Vec<(String, i32, i32)> {
    use windows::Win32::{System::Com::*, UI::Accessibility::*};
    unsafe fn scan(s: Screen) -> windows::core::Result<Vec<(String, i32, i32)>> {
        let a: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let root =
            a.ElementFromHandle(windows::Win32::Foundation::HWND(TARGET.load(SeqCst) as _))?;
        let nodes = root.FindAll(TreeScope_Descendants, &a.CreateTrueCondition()?)?;
        let mut list = vec![];
        for i in 0..nodes.Length()?.min(1600) {
            let Ok(e) = nodes.GetElement(i) else { continue };
            if e.CurrentIsOffscreen().unwrap_or_default().as_bool()
                || e.CurrentIsPassword().unwrap_or_default().as_bool()
            {
                continue;
            }
            if !matches!(
                e.CurrentControlType()?.0,
                50000
                    | 50002
                    | 50003
                    | 50004
                    | 50005
                    | 50007
                    | 50011
                    | 50013
                    | 50019
                    | 50024
                    | 50029
                    | 50031
                    | 50035
            ) {
                continue;
            }
            let r = e.CurrentBoundingRectangle()?;
            let x = (r.left + r.right) / 2 - s.x;
            let y = (r.top + r.bottom) / 2 - s.y;
            if r.right <= r.left || !(0..s.w).contains(&x) || !(0..s.h).contains(&y) {
                continue;
            }
            let name = e.CurrentName()?.to_string();
            if !name.is_empty() {
                list.push((
                    name.chars().take(64).collect(),
                    x * 1000 / s.w,
                    y * 1000 / s.h,
                ))
            }
            if list.len() >= 100 {
                break;
            }
        }
        Ok(list)
    }
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, SeqCst) {
        return vec![];
    }
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = tx.send(scan(s).unwrap_or_default());
        CoUninitialize();
        BUSY.store(false, SeqCst)
    });
    rx.recv_timeout(Duration::from_millis(240))
        .unwrap_or_default()
}
pub fn config_path() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default())
        .join("AmberPilot")
        .join("profile.bin")
}
pub fn crypt(data: &mut [u8], store: bool) -> R<Vec<u8>> {
    unsafe {
        let b = CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_mut_ptr(),
        };
        let mut o = std::mem::zeroed();
        let ok = if store {
            CryptProtectData(
                &b,
                null(),
                null(),
                null_mut(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut o,
            )
        } else {
            CryptUnprotectData(
                &b,
                null_mut(),
                null(),
                null_mut(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut o,
            )
        };
        if ok == 0 {
            return Err("Ошибка Windows DPAPI".into());
        }
        let v = std::slice::from_raw_parts(o.pbData, o.cbData as usize).to_vec();
        LocalFree(o.pbData as _);
        Ok(v)
    }
}
pub fn load() -> Option<Config> {
    let mut b = std::fs::read(config_path()).ok()?;
    let c: Config = serde_json::from_slice(&crypt(&mut b, false).ok()?).ok()?;
    c.check().ok()?;
    Some(c)
}
pub fn save(c: &Config) -> R<()> {
    c.check()?;
    let p = config_path();
    std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(p, crypt(&mut serde_json::to_vec(c).unwrap(), true)?).map_err(|e| e.to_string())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scaled() {
        for dpi in [96, 120, 144, 192] {
            let w = 1920 * dpi / 96;
            let s = Screen {
                x: -w,
                y: -80,
                w,
                h: 1080 * dpi / 96,
            };
            assert_eq!(s.pt(1000, 0).unwrap(), (-1, -80));
            assert_eq!(s.pt(500, 500).unwrap().0, -w / 2);
            assert!(s.pt(1001, 0).is_err())
        }
    }
    #[test]
    fn dpapi() {
        let mut b = crypt(&mut *b"1234".to_vec(), true).unwrap();
        assert_eq!(crypt(&mut b, false).unwrap(), b"1234")
    }
}
