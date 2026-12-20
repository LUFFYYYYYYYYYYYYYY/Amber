use crate::{model::*, platform::*};
use std::ptr::null;
pub unsafe fn font(size: i32) -> HFONT {
    CreateFontW(
        -size,
        0,
        0,
        0,
        400,
        0,
        0,
        0,
        DEFAULT_CHARSET as u32,
        0,
        0,
        5,
        0,
        wide("Segoe UI").as_ptr(),
    )
}
pub unsafe fn child(
    h: HWND,
    f: HFONT,
    class: &str,
    name: &str,
    id: usize,
    x: i32,
    y: i32,
    w: i32,
    height: i32,
    style: u32,
) -> HWND {
    let edit = CreateWindowExW(
        0,
        wide(class).as_ptr(),
        wide(name).as_ptr(),
        WS_CHILD | WS_VISIBLE | style,
        x,
        y,
        w,
        height,
        h,
        id as _,
        GetModuleHandleW(null()),
        null(),
    );
    SendMessageW(edit, WM_SETFONT, f as usize, 1);
    edit
}
unsafe fn text(h: HWND, id: i32, s: &str) {
    SetWindowTextW(GetDlgItem(h, id), wide(s).as_ptr());
}
unsafe fn combo(h: HWND, f: HFONT, id: usize, y: i32, values: &[&str], n: usize) {
    let b = child(
        h,
        f,
        "ComboBox",
        "",
        id,
        28,
        y,
        430,
        260,
        CBS_DROPDOWNLIST as u32 | WS_VSCROLL | WS_TABSTOP,
    );
    for s in values {
        SendMessageW(b, CB_ADDSTRING, 0, wide(s).as_ptr() as isize);
    }
    SendMessageW(b, CB_SETCURSEL, n, 0);
}
unsafe fn sel(h: HWND, id: i32) -> usize {
    SendMessageW(GetDlgItem(h, id), CB_GETCURSEL, 0, 0) as usize
}
pub unsafe fn init(h: HWND, c: &Config) {
    let f = font(17);
    let big = font(25);
    child(
        h,
        big,
        "Static",
        "Amber   /   Настройки",
        0,
        28,
        21,
        422,
        39,
        0,
    );
    for (y, s) in [
        (78, "Модель зрения"),
        (153, "Адрес API  ·  base URL"),
        (229, "Модель  ·  точный идентификатор"),
        (304, "API-ключ  ·  защита Windows DPAPI"),
        (382, "Распознавание голоса"),
        (455, "Отправлять модели список элементов окна"),
    ] {
        child(h, f, "Static", s, 0, 28, y, 434, 25, 0);
    }
    combo(h, f, 10, 106, &PRESETS.map(|p| p.0), c.provider);
    for (i, s) in [&c.url, &c.model, &c.key].iter().enumerate() {
        child(
            h,
            f,
            "Edit",
            s,
            11 + i,
            28,
            181 + 76 * i as i32,
            430,
            29,
            WS_BORDER
                | WS_TABSTOP
                | ES_AUTOHSCROLL as u32
                | if i == 2 { ES_PASSWORD as u32 } else { 0 },
        );
    }
    EnableWindow(GetDlgItem(h, 11), (c.provider == 6) as i32);
    combo(
        h,
        f,
        14,
        410,
        &[
            "GigaAM v4  ·  русский и английский, на ПК",
            "OpenAI Realtime  ·  облако",
            "Gemini Live  ·  облако",
            "Whisper  ·  API OpenAI / совместимый",
            "Vosk  ·  прежняя локальная модель",
            "OpenAI GPT Transcribe  ·  облако",
        ],
        c.voice,
    );
    combo(
        h,
        f,
        15,
        483,
        &["Нет", "Да, кроме полей паролей"],
        c.uia as usize,
    );
    child(h,font(15),"Static","Облачная модель получает задачу и снимок монитора.\nОблачное распознавание передаёт звук с микрофона.",0,28,532,435,51,0);
    child(
        h,
        f,
        "Button",
        "Сохранить",
        16,
        28,
        595,
        265,
        40,
        WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
    );
    child(h, f, "Button", "Закрыть", 17, 305, 595, 153, 40, WS_TABSTOP);
}
pub unsafe fn restore(h: HWND, c: &Config) {
    for (id, n) in [(10, c.provider), (14, c.voice), (15, c.uia as usize)] {
        SendMessageW(GetDlgItem(h, id), CB_SETCURSEL, n, 0);
    }
    for (i, s) in [&c.url, &c.model, &c.key].iter().enumerate() {
        text(h, 11 + i as i32, s);
    }
    EnableWindow(GetDlgItem(h, 11), (c.provider == 6) as i32);
}
pub unsafe fn preset(h: HWND) {
    let n = sel(h, 10);
    let Some(p) = PRESETS.get(n) else { return };
    text(h, 11, p.1);
    text(h, 12, p.2);
    text(h, 13, "");
    EnableWindow(GetDlgItem(h, 11), (n == 6) as i32);
    SendMessageW(GetDlgItem(h, 14), CB_SETCURSEL, 0, 0);
}
pub unsafe fn read(h: HWND) -> R<Config> {
    let get = |id| title(GetDlgItem(h, id)).trim().to_string();
    let c = Config {
        provider: sel(h, 10),
        url: get(11),
        model: get(12),
        key: get(13),
        voice: sel(h, 14),
        uia: sel(h, 15) == 1,
    };
    save(&c)?;
    Ok(c)
}
