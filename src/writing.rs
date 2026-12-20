use crate::{model::*, platform::*};
use std::sync::atomic::Ordering::SeqCst;
use std::time::Duration;

// Strip a command prefix while keeping the original punctuation, spelling and case of the body.
fn take<'a>(s: &'a str, words: &[&str]) -> Option<&'a str> {
    for w in words {
        let Some(p) = s.get(..w.len()) else { continue };
        if p.to_lowercase() != *w {
            continue;
        }
        let tail = &s[w.len()..];
        if tail.is_empty()
            || tail.starts_with(|c: char| c.is_whitespace() || ":,–—-«\"“.!?".contains(c))
        {
            return Some(
                tail.trim_start_matches(|c: char| c.is_whitespace() || ":,–—-.!?".contains(c)),
            );
        }
    }
    None
}
fn quotes(s: &str) -> &str {
    for (l, r) in [('«', '»'), ('"', '"'), ('“', '”'), ('„', '“')] {
        if let Some(v) = s
            .strip_prefix(l)
            .and_then(|v| v.trim_end_matches('.').strip_suffix(r))
        {
            return v;
        }
    }
    s
}
pub fn parse(s: &str) -> Option<Action> {
    let mut s = s.trim();
    if let Some(payload) = s.strip_prefix("/dictate ") {
        return Some(Action {
            text: payload.to_owned(),
            ..Action::new("type_text")
        });
    }
    for _ in 0..4 {
        if let Some(t) = take(
            s,
            &[
                "пожалуйста",
                "амбер",
                "amber",
                "можешь",
                "давай",
                "теперь",
                "ну",
                "так",
                "слушай",
            ],
        ) {
            s = t
        } else {
            break;
        }
    }
    let compose = take(s, &["составь", "сформулируй", "подготовь", "сгенерируй"]);
    let mut body = match compose {
        Some(v) => v,
        None => take(
            s,
            &[
                "напиши",
                "написать",
                "напечатай",
                "напечатать",
                "напечати",
                "введи",
                "вставь",
                "набери",
                "запиши",
                "продиктуй",
                "пиши",
                "печатай",
                "type",
            ],
        )?,
    };
    let mut destination = String::new();
    let mut subject = false;
    for _ in 0..7 {
        if let Some(t) = take(
            body,
            &[
                "кодексу",
                "для кодекса",
                "для codex",
                "в кодекс",
                "в codex",
                "в кодексе",
                "в чат кодекса",
                "в чат codex",
                "кодекс",
                "codex",
            ],
        ) {
            destination = "codex".into();
            body = t
        } else if let Some(t) = take(
            body,
            &[
                "в чат gpt",
                "в chatgpt",
                "в чат джипити",
                "в чат жпт",
                "для chatgpt",
                "чат джипити",
                "chatgpt",
            ],
        ) {
            destination = "chatgpt".into();
            body = t
        } else if let Some(t) = take(
            body,
            &[
                "следующую задачу",
                "такую задачу",
                "новую задачу",
                "задачу",
                "сообщение",
                "такой текст",
                "следующий текст",
                "текст",
                "промпт",
                "запрос",
                "задание",
            ],
        ) {
            if subject {
                break;
            }
            subject = true;
            body = t
        } else if let Some(t) = take(
            body,
            &[
                "ему",
                "ей",
                "тебе",
                "мне",
                "туда",
                "сюда",
                "пожалуйста",
                "в этот чат",
                "в чате",
                "в чат",
                "в поле ввода",
                "в это поле",
                "в поле",
            ],
        ) {
            body = t
        } else {
            break;
        }
    }
    if compose.is_some() && !subject && destination.is_empty() {
        return None;
    }
    let body = quotes(body.trim());
    Some(Action {
        action: if compose.is_some() {
            "compose"
        } else {
            "type_text"
        }
        .into(),
        name: destination,
        text: body.to_string(),
        ..Default::default()
    })
}

unsafe fn target_matches(h: HWND, name: &str) -> bool {
    if h.is_null() || own(h) || IsWindowVisible(h) == 0 {
        return false;
    }
    let mut pid = 0;
    GetWindowThreadProcessId(h, &mut pid);
    use windows_sys::Win32::System::Threading::*;
    let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
    if process.is_null() {
        return false;
    }
    let mut path = [0u16; 1024];
    let mut n = path.len() as u32;
    let ok = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut n);
    CloseHandle(process);
    if ok == 0 {
        return false;
    }
    let p = String::from_utf16_lossy(&path[..n as usize]).to_lowercase();
    p.ends_with(&format!("\\{name}.exe"))
        || (name == "chatgpt"
            && ["\\chrome.exe", "\\msedge.exe", "\\firefox.exe"]
                .iter()
                .any(|k| p.ends_with(k))
            && title(h).to_lowercase().contains("chatgpt"))
}
pub fn select(id: u64, name: &str) -> R<()> {
    if name.is_empty() {
        return Ok(());
    }
    if !matches!(name, "codex" | "chatgpt") {
        return Err("Неизвестное приложение".into());
    }
    unsafe {
        if target_matches(GetForegroundWindow(), name) {
            return Ok(());
        }
        struct Find<'a> {
            name: &'a str,
            h: HWND,
        }
        unsafe extern "system" fn each(h: HWND, l: LPARAM) -> i32 {
            let f = &mut *(l as *mut Find);
            if target_matches(h, f.name) && GetWindow(h, GW_OWNER).is_null() {
                f.h = h;
                return 0;
            }
            1
        }
        let mut find = Find {
            name,
            h: std::ptr::null_mut(),
        };
        EnumWindows(Some(each), &mut find as *mut _ as isize);
        let h = find.h;
        if h.is_null() {
            return Err(format!("Откройте нужный чат {name}"));
        }
        safe(id)?;
        if IsIconic(h) != 0 {
            ShowWindow(h, SW_RESTORE);
        }
        SetForegroundWindow(h);
        for _ in 0..15 {
            check(id)?;
            if GetForegroundWindow() == h {
                TARGET.store(h as isize, SeqCst);
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(16))
        }
        Err(format!("Переключитесь в {name}"))
    }
}
fn native_field(h: HWND) -> R<bool> {
    unsafe {
        let mut info: GUITHREADINFO = std::mem::zeroed();
        info.cbSize = size_of::<GUITHREADINFO>() as u32;
        if GetGUIThreadInfo(0, &mut info) == 0 {
            return Ok(false);
        }
        let field = info.hwndFocus;
        if field.is_null() || GetAncestor(field, GA_ROOT) != h {
            return Ok(false);
        }
        let mut buf = [0; 128];
        let n = GetClassNameW(field, buf.as_mut_ptr(), 128) as usize;
        let class = String::from_utf16_lossy(&buf[..n]).to_ascii_lowercase();
        if [
            "consolewindowclass",
            "cascadia_hosting_window_class",
            "pseudoconsolewindow",
        ]
        .contains(&class.as_str())
        {
            return Err("Ввод в терминал отключён".into());
        }
        if class == "edit" || class.starts_with("richedit") || class.contains("richedit") {
            let style = GetWindowLongW(field, GWL_STYLE);
            if style & (ES_PASSWORD | ES_READONLY) != 0 {
                return Err("Защищённое поле или только чтение".into());
            }
            return Ok(true);
        }
        Ok(false)
    }
}
// A native edit can replace the selection in one transaction. Other applications
// receive Unicode keyboard input. Never retry a timed-out insert: it could duplicate the text.
pub fn replace_selection(id: u64, target: isize, text: &str) -> R<bool> {
    use windows_sys::Win32::UI::Controls::{EM_GETSEL, EM_REPLACESEL};
    unsafe {
        let h = target as HWND;
        if !native_field(h)? {
            return Ok(false);
        }
        let mut info: GUITHREADINFO = std::mem::zeroed();
        info.cbSize = size_of::<GUITHREADINFO>() as u32;
        if GetGUIThreadInfo(0, &mut info) == 0
            || info.hwndFocus.is_null()
            || GetAncestor(info.hwndFocus, GA_ROOT) != h
        {
            return Err("Фокус изменился".into());
        }
        let field = info.hwndFocus;
        let mut buf = [0; 64];
        let n = GetClassNameW(field, buf.as_mut_ptr(), 64) as usize;
        if String::from_utf16_lossy(&buf[..n]).to_ascii_lowercase() != "edit" {
            return Ok(false);
        }
        let send = |msg: u32, w: usize, l: isize| -> R<usize> {
            let mut out = 0;
            if SendMessageTimeoutW(
                field,
                msg,
                w,
                l,
                SMTO_ABORTIFHUNG | SMTO_BLOCK,
                250,
                &mut out,
            ) == 0
            {
                return Err("Поле не ответило. Проверьте текст".into());
            }
            Ok(out)
        };
        let old = send(WM_GETTEXTLENGTH, 0, 0)?;
        let selection = send(EM_GETSEL, 0, 0)?;
        let data = wide(
            &text
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect::<String>(),
        );
        safe(id)?;
        if GetForegroundWindow() != h
            || GetWindowLongW(field, GWL_STYLE) & (ES_PASSWORD | ES_READONLY) != 0
        {
            return Err("Поле недоступно".into());
        }
        send(EM_REPLACESEL, 1, data.as_ptr() as isize)?;
        if old < 65535 && selection <= u32::MAX as usize {
            let replaced = (selection >> 16).saturating_sub(selection & 65535);
            if send(WM_GETTEXTLENGTH, 0, 0)? < old.saturating_sub(replaced) + data.len() - 1 {
                return Err("Поле приняло только часть текста".into());
            }
        }
        Ok(true)
    }
}
pub fn prepare(id: u64, h: isize, find_chat: bool) -> R<()> {
    safe(id)?;
    if unsafe { GetForegroundWindow() } as isize != h {
        return Err("Сменилось окно ввода".into());
    }
    if native_field(h as HWND)? {
        return Ok(());
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        use windows::Win32::{System::Com::*, UI::Accessibility::*};
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let inspect = || -> R<bool> {
            let a: IUIAutomation =
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).map_err(|_| "UIA")?;
            if let Ok(e) = a.GetFocusedElement() {
                if e.CurrentIsPassword().is_ok_and(|v| v.as_bool()) {
                    return Err("Поле пароля защищено".into());
                }
                let typ = e.CurrentControlType().map(|t| t.0).unwrap_or_default();
                let label = e
                    .CurrentName()
                    .unwrap_or_default()
                    .to_string()
                    .to_lowercase();
                let address = [
                    "адресная строка",
                    "address and search bar",
                    "address bar",
                    "адрес и поиск",
                ]
                .iter()
                .any(|s| label.contains(s));
                if matches!(typ, 50004 | 50030)
                    && !address
                    && e.CurrentHasKeyboardFocus().is_ok_and(|v| v.as_bool())
                {
                    let read_only = e
                        .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                        .ok()
                        .and_then(|v| v.CurrentIsReadOnly().ok())
                        .is_some_and(|v| v.as_bool());
                    if !read_only
                        && (typ == 50004
                            || e.CurrentIsKeyboardFocusable().is_ok_and(|v| v.as_bool()))
                    {
                        return Ok(true);
                    }
                }
            }
            if !find_chat {
                return Ok(false);
            }
            let root = a
                .ElementFromHandle(windows::Win32::Foundation::HWND(h as _))
                .map_err(|_| "Окно")?;
            let condition = a
                .CreatePropertyCondition(
                    UIA_ControlTypePropertyId,
                    &windows::core::VARIANT::from(50004i32),
                )
                .map_err(|_| "UIA")?;
            let elements = root
                .FindAll(TreeScope_Descendants, &condition)
                .map_err(|_| "UIA")?;
            let mut best = None;
            let mut bottom = i32::MIN;
            for i in 0..elements.Length().unwrap_or(0).min(60) {
                let Ok(e) = elements.GetElement(i) else {
                    continue;
                };
                if e.CurrentIsOffscreen().map_or(true, |v| v.as_bool())
                    || e.CurrentIsPassword().map_or(true, |v| v.as_bool())
                    || !e.CurrentIsEnabled().is_ok_and(|v| v.as_bool())
                {
                    continue;
                }
                let Ok(r) = e.CurrentBoundingRectangle() else {
                    continue;
                };
                let text = e
                    .CurrentName()
                    .unwrap_or_default()
                    .to_string()
                    .to_lowercase();
                if r.right - r.left > 115
                    && r.bottom > bottom
                    && [
                        "сообщен",
                        "спроси",
                        "ответ",
                        "задач",
                        "инструкц",
                        "напишите",
                        "запрос",
                        "message",
                        "ask ",
                        "prompt",
                        "follow-up",
                        "follow up",
                        "describe",
                        "task",
                        "instruct",
                        "chat input",
                    ]
                    .iter()
                    .any(|k| text.contains(k))
                {
                    bottom = r.bottom;
                    best = Some(e)
                }
            }
            if let Some(e) = best {
                if check(id).is_ok() && GetForegroundWindow() as isize == h && e.SetFocus().is_ok()
                {
                    return Ok(e.CurrentHasKeyboardFocus().is_ok_and(|v| v.as_bool()));
                }
            }
            Ok(false)
        };
        let _ = tx.send(inspect());
        CoUninitialize();
    });
    match rx.recv_timeout(Duration::from_millis(if find_chat { 650 } else { 240 })) {
        Ok(Ok(true)) => safe(id),
        Ok(Err(s)) if s.contains("пароля") => Err(s),
        _ => Err("Поставьте курсор в поле и повторите диктовку".into()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn russian() {
        for (s, want, name) in [
            (
                "Напиши ему задачу: переделай её, потому что она тупит.",
                "переделай её, потому что она тупит.",
                "",
            ),
            (
                "Напиши в Codex задачу: Ускорь Gemini.",
                "Ускорь Gemini.",
                "codex",
            ),
            (
                "Напиши задачу кодексу — исправь ввод",
                "исправь ввод",
                "codex",
            ),
            ("Напечатай: «Привет, как дела?»", "Привет, как дела?", ""),
            ("/dictate Открой блокнот", "Открой блокнот", ""),
            (
                "Напиши в чат GPT сообщение: Ускорь ответы",
                "Ускорь ответы",
                "chatgpt",
            ),
        ] {
            let a = parse(s).unwrap();
            assert_eq!((a.text.as_str(), a.name.as_str()), (want, name))
        }
        assert!(parse("не отправляй сообщение").is_none());
        assert_eq!(
            direct("Вставь из буфера обмена.").unwrap().keys,
            ["ctrl", "v"]
        );
        assert_eq!(
            direct("/dictate Вставь из буфера обмена.").unwrap().text,
            "Вставь из буфера обмена."
        );
        assert_eq!(
            parse("Сформулируй задачу для Codex: ускорить ввод")
                .unwrap()
                .action,
            "compose"
        );
    }
}
