use crate::{model::*, platform::*};
use std::{
    ptr::{null, null_mut},
    sync::atomic::Ordering::SeqCst,
    thread,
    time::Duration,
};
use windows_sys::Win32::UI::Input::*;
unsafe extern "system" fn raw(h: HWND, msg: u32, w: usize, l: isize) -> isize {
    if msg == WM_INPUT {
        let mut b: RAWINPUT = std::mem::zeroed();
        let mut size = size_of::<RAWINPUT>() as u32;
        if GetRawInputData(
            l as _,
            RID_INPUT,
            &mut b as *mut _ as _,
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        ) != u32::MAX
            && b.header.dwType == RIM_TYPEMOUSE
            && !b.header.hDevice.is_null()
        {
            let m = b.data.mouse;
            if m.Anonymous.Anonymous.usButtonFlags & 1 != 0 {
                let mut p: POINT = std::mem::zeroed();
                GetCursorPos(&mut p);
                let mut r: RECT = std::mem::zeroed();
                let h = PILL.load(SeqCst) as HWND;
                let inside = GetWindowRect(h, &mut r) != 0
                    && (65..=308).contains(&crate::paint::logical(p.x - r.left))
                    && (32..=78).contains(&crate::paint::logical(r.bottom - p.y))
                    && WindowFromPoint(p) == h;
                HUMAN.store(if inside { ms() } else { 0 }, SeqCst)
            }
            thread_local! {static DIST:std::cell::Cell<(u64,f64)>=const{std::cell::Cell::new((0,0.))};}
            if RUNNING.load(SeqCst) {
                DIST.with(|c| {
                    let id = GENERATION.load(SeqCst);
                    let (g, d) = c.get();
                    let dist =
                        if g == id { d } else { 0. } + (m.lLastX as f64).hypot(m.lLastY as f64);
                    c.set((id, dist));
                    if dist > 25. {
                        halt()
                    }
                })
            }
        }
    }
    DefWindowProcW(h, msg, w, l)
}
pub fn monitor() {
    thread::spawn(|| unsafe {
        let name = wide("AmberSafety");
        let inst = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(raw),
            hInstance: inst,
            lpszClassName: name.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc);
        let h = CreateWindowExW(
            0,
            name.as_ptr(),
            null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            inst,
            null(),
        );
        let dev = RAWINPUTDEVICE {
            usUsagePage: 1,
            usUsage: 2,
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: h,
        };
        HOOKS.store(
            !h.is_null()
                && RegisterRawInputDevices(&dev, 1, size_of::<RAWINPUTDEVICE>() as u32) != 0,
            SeqCst,
        );
        let mut msg = std::mem::zeroed();
        let mut t = 0;
        let mut down = false;
        loop {
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&msg);
            }
            let pressed = GetAsyncKeyState(27) < 0;
            if pressed && !down {
                let now = ms();
                if t > 0 && now - t < 650 {
                    halt()
                }
                t = now
            }
            down = pressed;
            MsgWaitForMultipleObjects(0, null(), 0, 4, QS_ALLINPUT);
        }
    });
}
pub fn blocked(x: i32, y: i32) -> bool {
    unsafe {
        for h in [&PILL, &SETTINGS] {
            let h = h.load(SeqCst) as HWND;
            let mut r = std::mem::zeroed();
            if IsWindowVisible(h) != 0
                && GetWindowRect(h, &mut r) != 0
                && x >= r.left
                && x < r.right
                && y >= r.top
                && y < r.bottom
            {
                return true;
            }
        }
        own(WindowFromPoint(POINT { x, y }))
    }
}
fn mouse(f: u32, data: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: f,
                mouseData: data as u32,
                ..unsafe { std::mem::zeroed() }
            },
        },
    }
}
fn key(k: u16, ch: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: k,
                wScan: ch,
                dwFlags: if k == 0 { KEYEVENTF_UNICODE } else { 0 }
                    | if up { KEYEVENTF_KEYUP } else { 0 },
                ..unsafe { std::mem::zeroed() }
            },
        },
    }
}
fn send(b: &[INPUT]) -> R<()> {
    unsafe {
        if SendInput(b.len() as u32, b.as_ptr(), size_of::<INPUT>() as i32) != b.len() as u32 {
            Err("Windows заблокировала ввод".into())
        } else {
            Ok(())
        }
    }
}
fn vk(s: &str) -> R<u16> {
    Ok(match s.to_lowercase().as_str() {
        "ctrl" | "control" => 17,
        "shift" => 16,
        "alt" => 18,
        "tab" => 9,
        "enter" => 13,
        "esc" | "escape" => 27,
        "space" => 32,
        "backspace" => 8,
        "delete" => 46,
        "left" => 37,
        "right" => 39,
        "up" => 38,
        "down" => 40,
        "home" => 36,
        "end" => 35,
        _ if s.len() == 1 && s.as_bytes()[0].is_ascii_alphanumeric() => {
            s.as_bytes()[0].to_ascii_uppercase() as u16
        }
        _ => return Err("Клавиша не поддерживается".into()),
    })
}
pub fn launch(s: &str) -> R<()> {
    let file = match app(s).ok_or("Приложение вне разрешённого списка")?
    {
        "calc" => r"C:\Windows\System32\calc.exe",
        "notepad" => r"C:\Windows\System32\notepad.exe",
        "explorer" => r"C:\Windows\explorer.exe",
        "browser" => "https://www.google.com/",
        "youtube" => "https://www.youtube.com/",
        "edge" => r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        _ => r"C:\Program Files\Google\Chrome\Application\chrome.exe",
    };
    open_allowed(file)
}
fn open_allowed(file: &str) -> R<()> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let n = unsafe {
        ShellExecuteW(
            null_mut(),
            wide("open").as_ptr(),
            wide(file).as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    if n <= 32 {
        Err("Приложение не найдено".into())
    } else {
        Ok(())
    }
}
pub fn execute(
    id: u64,
    s: Screen,
    a: &Action,
    target: isize,
    mut cursor: impl FnMut(i32, i32, bool),
) -> R<()> {
    let guard = || -> R<()> {
        safe(id)?;
        if unsafe { GetForegroundWindow() } as isize != target || Screen::active() != s {
            return Err("Активное окно изменилось".into());
        }
        Ok(())
    };
    guard()?;
    let goto = |end: (i32, i32), dragging: bool, cursor: &mut dyn FnMut(i32, i32, bool)| -> R<()> {
        let mut p: POINT = unsafe { std::mem::zeroed() };
        unsafe { GetCursorPos(&mut p) };
        if blocked(end.0, end.1) {
            return Err("Зона Amber защищена".into());
        }
        for i in 1..=9 {
            guard()?;
            let t = i as f64 / 9.;
            let ease = t * t * (3. - 2. * t);
            let x = p.x + ((end.0 - p.x) as f64 * ease).round() as i32;
            let y = p.y + ((end.1 - p.y) as f64 * ease).round() as i32;
            if dragging && blocked(x, y) {
                return Err("Перетаскивание пересекает Amber".into());
            }
            let (lx, ly, w, h) = unsafe {
                (
                    GetSystemMetrics(SM_XVIRTUALSCREEN),
                    GetSystemMetrics(SM_YVIRTUALSCREEN),
                    GetSystemMetrics(SM_CXVIRTUALSCREEN),
                    GetSystemMetrics(SM_CYVIRTUALSCREEN),
                )
            };
            let mut b = mouse(
                MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                0,
            );
            b.Anonymous.mi.dx = (((x - lx) as i64 * 65536 + 32768) / w as i64) as i32;
            b.Anonymous.mi.dy = (((y - ly) as i64 * 65536 + 32768) / h as i64) as i32;
            check(id)?;
            send(&[b])?;
            cursor(x - s.x, y - s.y, false);
            thread::sleep(Duration::from_millis(3));
        }
        Ok(())
    };
    match a.action.as_str() {
        "open_app" => launch(&a.name),
        "youtube_search" => {
            let mut uri = url::Url::parse("https://www.youtube.com/results").unwrap();
            uri.query_pairs_mut().append_pair("search_query", &a.text);
            open_allowed(uri.as_str())
        }
        "type_text" => {
            if a.text.trim().is_empty() {
                return Err("Не расслышал текст для ввода".into());
            }
            if a.text.len() > 65536 {
                return Err("Слишком длинная диктовка".into());
            }
            if crate::writing::replace_selection(id, target, &a.text)? {
                return Ok(());
            }
            let mut keys = Vec::with_capacity(66);
            for c in a.text.chars() {
                let mut buf = [0; 2];
                let c = if c.is_control() { ' ' } else { c };
                for &v in c.encode_utf16(&mut buf).iter() {
                    keys.extend([key(0, v, false), key(0, v, true)])
                }
                if keys.len() >= 64 {
                    guard()?;
                    send(&keys)?;
                    keys.clear();
                }
            }
            if !keys.is_empty() {
                guard()?;
                send(&keys)?;
            }
            Ok(())
        }
        "hotkey" => {
            let keys = a.keys.iter().map(|k| vk(k)).collect::<R<Vec<_>>>()?;
            if keys.is_empty() || keys.len() > 4 {
                return Err("Неверное сочетание".into());
            }
            let seq = keys
                .iter()
                .map(|k| key(*k, 0, false))
                .chain(keys.iter().rev().map(|k| key(*k, 0, true)))
                .collect::<Vec<_>>();
            guard()?;
            send(&seq)
        }
        "move" | "drag" | "click" | "double_click" | "scroll" => {
            let (x, y) = a.point().ok_or("Нет координат")?;
            let pt = s.pt(x, y)?;
            goto(pt, false, &mut cursor)?;
            guard()?;
            let mut r = unsafe { std::mem::zeroed::<POINT>() };
            unsafe { GetCursorPos(&mut r) };
            if (r.x - pt.0).abs() > 1 || (r.y - pt.1).abs() > 1 || blocked(r.x, r.y) {
                return Err("Цель недоступна".into());
            }
            let (down, up) = if a.button == "right" {
                (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP)
            } else {
                (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)
            };
            match a.action.as_str() {
                "move" => Ok(()),
                "drag" => {
                    let end = s.pt(a.x2.ok_or("Нет x2")?, a.y2.ok_or("Нет y2")?)?;
                    check(id)?;
                    send(&[mouse(down, 0)])?;
                    let res = goto(end, true, &mut cursor);
                    send(&[mouse(up, 0)])?;
                    res
                }
                "scroll" => {
                    for (d, f) in [(a.dx, MOUSEEVENTF_HWHEEL), (a.dy, MOUSEEVENTF_WHEEL)] {
                        if d != 0 {
                            check(id)?;
                            send(&[mouse(f, d.clamp(-20, 20) * 120)])?
                        }
                    }
                    Ok(())
                }
                _ => {
                    let mut seq = vec![mouse(down, 0), mouse(up, 0)];
                    if a.action == "double_click" {
                        seq.extend_from_within(..)
                    }
                    check(id)?;
                    send(&seq)?;
                    cursor(pt.0 - s.x, pt.1 - s.y, true);
                    Ok(())
                }
            }
        }
        _ => Err("Недопустимое действие".into()),
    }
}
