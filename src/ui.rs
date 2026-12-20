use crate::{
    agent::{self, Event},
    input,
    model::*,
    paint::{logical, scale, Art},
    platform::*,
    settings,
    voice::{self, Speech},
};
use crossbeam_channel::{bounded, unbounded, Sender};
use std::{
    mem::zeroed,
    ptr::{null, null_mut},
    sync::{atomic::Ordering::SeqCst, OnceLock},
};
use windows_sys::Win32::UI::Shell::*;
type Msg = (isize, u32, usize, isize);
static QUEUE: OnceLock<Sender<Msg>> = OnceLock::new();
const TRAY: u32 = WM_APP + 10;
const ENTER: u32 = WM_APP + 11;
const CLOSE: u32 = WM_APP + 12;

unsafe extern "system" fn proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    match m {
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_ERASEBKGND => {
            static BR: OnceLock<isize> = OnceLock::new();
            static ED: OnceLock<isize> = OnceLock::new();
            let edit = m == WM_CTLCOLOREDIT || GetDlgCtrlID(l as HWND) == 11;
            let col = if edit { 0x383434 } else { 0x211e1d };
            let brush =
                *(if edit { &ED } else { &BR }).get_or_init(|| CreateSolidBrush(col) as isize);
            if m == WM_ERASEBKGND {
                let mut rect = zeroed();
                GetClientRect(h, &mut rect);
                FillRect(w as _, &rect, brush as _);
                return 1;
            }
            SetTextColor(w as _, 0xf5f2ef);
            SetBkColor(w as _, col);
            return brush;
        }
        WM_MOUSEACTIVATE if h as isize == PILL.load(SeqCst) => return MA_NOACTIVATE as isize,
        WM_CLOSE | WM_HOTKEY | WM_COMMAND | WM_LBUTTONDOWN | WM_RBUTTONUP | WM_LBUTTONUP
        | WM_MOUSEMOVE | TRAY | WM_KILLFOCUS => {
            if let Some(q) = QUEUE.get() {
                let _ = q.send((h as isize, m, w, l));
            }
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(h, m, w, l)
}
unsafe fn window(class: &[u16], title: &str, ex: u32, style: u32, w: i32, h: i32) -> HWND {
    CreateWindowExW(
        ex,
        class.as_ptr(),
        wide(title).as_ptr(),
        style,
        0,
        0,
        w,
        h,
        null_mut(),
        null_mut(),
        GetModuleHandleW(null()),
        null(),
    )
}
unsafe fn render(hwnd: HWND, x: i32, y: i32, art: &Art) {
    let pix = &art.0;
    let w = pix.width() as i32;
    let h = pix.height() as i32;
    let dc = CreateCompatibleDC(null_mut());
    let mut bits = null_mut();
    let bmp = CreateDIBSection(dc, &dib(w, h), DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if !bits.is_null() {
        let old = SelectObject(dc, bmp);
        let bytes = std::slice::from_raw_parts_mut(bits as *mut u8, pix.data().len());
        bytes.copy_from_slice(pix.data());
        for p in bytes.chunks_exact_mut(4) {
            p.swap(0, 2)
        }
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        UpdateLayeredWindow(
            hwnd,
            null_mut(),
            &POINT { x, y },
            &SIZE { cx: w, cy: h },
            dc,
            &POINT { x: 0, y: 0 },
            0,
            &blend,
            ULW_ALPHA,
        );
        SelectObject(dc, old);
    }
    DeleteObject(bmp);
    DeleteDC(dc);
}
unsafe fn tray(h: HWND, op: u32) {
    let mut d: NOTIFYICONDATAW = zeroed();
    d.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    d.hWnd = h;
    d.uID = 1;
    d.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE;
    d.uCallbackMessage = TRAY;
    let icon = if op == NIM_ADD {
        let art = Art::pill("Ready", true, false, 0., 1.4, "", false, false);
        let mut data = vec![0u8; 32 * 32 * 4];
        let mask = [0u8; 128];
        for y in 0..32 {
            for x in 0..32 {
                let u = x as f32 - 15.5;
                let v = y as f32 - 15.5;
                let r = u.hypot(v);
                if r > 15.5 {
                    continue;
                }
                let i = 4 * ((81. + v * 2.65) as usize * 632 + (91. + u * 2.65) as usize);
                let j = 4 * (y * 32 + x);
                let d = art.0.data();
                data[j..j + 4].copy_from_slice(&[d[i + 2], d[i + 1], d[i], 255])
            }
        }
        CreateIcon(
            GetModuleHandleW(null()),
            32,
            32,
            1,
            32,
            mask.as_ptr(),
            data.as_ptr(),
        )
    } else {
        null_mut()
    };
    d.hIcon = icon;
    let s = wide("Amber • Ctrl + Space");
    d.szTip[..s.len()].copy_from_slice(&s);
    Shell_NotifyIconW(op, &d);
    if !icon.is_null() {
        DestroyIcon(icon);
    }
}
unsafe fn menu(h: HWND) -> i32 {
    let m = CreatePopupMenu();
    for (i, s) in [
        "Команда     Ctrl + Space",
        "Микрофон     F8",
        "Приватная пауза",
        "Настройки",
        "Выйти из Amber",
    ]
    .iter()
    .enumerate()
    {
        AppendMenuW(m, MF_STRING, i + 1, wide(s).as_ptr());
    }
    let mut p = zeroed();
    GetCursorPos(&mut p);
    SetForegroundWindow(h);
    let a = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, 0, h, null());
    DestroyMenu(m);
    a
}
struct State {
    guide: bool,
    paused: bool,
    expanded: bool,
    had_focus: bool,
    ptt: bool,
    dictation: bool,
    dictation_target: isize,
    ready: bool,
    job: u64,
    log: String,
    until: u64,
    ask: Option<Sender<()>>,
    mark: Option<Action>,
    trail: Vec<(i32, i32)>,
    click: u64,
    opened: String,
    cfg: Config,
    tx: agent::Bus,
    voice: voice::Mail,
    host: HWND,
    edit: HWND,
    options: HWND,
    screen: Screen,
    x: i32,
    y: i32,
    custom: bool,
}
impl State {
    fn note(&mut self, s: &str) {
        self.log = s.into();
        self.until = ms() + 5500 + s.chars().count().min(250) as u64 * 25
    }
    fn clear(&mut self) {
        cancel();
        self.ask = None;
        self.mark = None;
        self.trail.clear();
        self.job = 0;
        self.opened.clear()
    }
    fn pause(&mut self) {
        self.clear();
        voice::stop();
        self.paused = true;
        self.ptt = false;
        self.log.clear();
        self.hide()
    }
    fn resume(&mut self) {
        self.paused = false;
        STOP.store(false, SeqCst)
    }
    fn back(&self) {
        unsafe {
            let h = TARGET.load(SeqCst) as HWND;
            if IsWindow(h) != 0 && own(GetForegroundWindow()) {
                SetForegroundWindow(h);
            }
        }
    }
    fn hide(&mut self) {
        self.expanded = false;
        unsafe {
            self.back();
            ShowWindow(self.host, SW_HIDE);
        }
    }
    fn expand(&mut self) {
        unsafe {
            if self.expanded {
                self.hide();
                return;
            }
            self.clear();
            self.resume();
            self.expanded = true;
            self.y = self.y.min(self.screen.y + self.screen.h - scale(266));
            self.note(if self.guide {
                "Guide   ·   «Покажи центр»    /    Enter — выполнить"
            } else {
                "Do   ·   F8 команды   /   F9 диктовка"
            });
            SetWindowPos(
                self.host,
                HWND_TOPMOST,
                self.x + scale(73),
                self.y + scale(175),
                scale(462),
                scale(28),
                SWP_SHOWWINDOW,
            );
            SetForegroundWindow(self.host);
            SetFocus(self.edit);
            self.had_focus = GetForegroundWindow() == self.host;
            if !self.had_focus {
                self.note("Щёлкните в строке, чтобы начать ввод")
            }
        }
    }
    fn listen(&mut self, ptt: bool) {
        self.begin_voice(ptt, false)
    }
    fn begin_voice(&mut self, ptt: bool, dictation: bool) {
        if MIC.load(SeqCst) {
            voice::stop();
            self.ptt = false;
            self.opened.clear();
            self.note("Микрофон выключен");
            if !dictation {
                return;
            }
        }
        if private() {
            self.pause();
            return;
        }
        self.resume();
        self.hide();
        self.clear();
        self.ready = false;
        self.ptt = ptt;
        self.dictation = dictation;
        self.dictation_target = unsafe { GetForegroundWindow() } as isize;
        if dictation && self.guide {
            self.note("Для диктовки включите Do");
            self.ptt = false;
            return;
        }
        self.note(if self.cfg.voice == 0 {
            "Загружаю GigaAM v4…"
        } else {
            "Подключаю микрофон…"
        });
        let mut c = self.cfg.clone();
        if dictation {
            c.voice = 0
        }
        voice::start(c, self.voice.clone(), ptt)
    }
    fn start(&mut self, s: &str, external: bool) {
        if s.trim().is_empty() {
            return;
        }
        self.clear();
        self.hide();
        if matches!(
            s.trim().to_lowercase().as_str(),
            "стоп" | "остановись" | "пауза" | "stop"
        ) {
            self.pause();
            return;
        }
        self.resume();
        self.note(s.strip_prefix("/dictate ").unwrap_or(s));
        self.job = agent::start(
            self.tx.clone(),
            self.cfg.clone(),
            s.trim().into(),
            self.guide,
            external,
        );
    }
    fn speech(&mut self, e: Speech) {
        match e {
            Speech::Error(e) => self.note(&e),
            Speech::Ready => {
                self.ready = true;
                if self.dictation {
                    self.note("Диктовка  ·  Отпустите F9 для ввода");
                    return;
                }
                self.note(match self.cfg.voice {
                    0 => "GigaAM v4  ·  Слушаю",
                    1 => "OpenAI Realtime  ·  Слушаю",
                    2 => "Gemini Live  ·  Слушаю",
                    3 => "Whisper  ·  Слушаю",
                    5 => "GPT Transcribe  ·  Слушаю",
                    _ => "Vosk  ·  Слушаю",
                })
            }
            Speech::Start => {
                self.clear();
                self.note("Слушаю…")
            }
            Speech::Words(recognized, done) => {
                if self.dictation {
                    if done {
                        if unsafe { GetForegroundWindow() } as isize != self.dictation_target {
                            self.note("Сменилось окно • диктовка отменена")
                        } else {
                            self.start(&format!("/dictate {recognized}"), false)
                        }
                    } else {
                        self.note(&recognized)
                    }
                    return;
                }
                let s = spoken(&recognized);
                if s.is_empty() {
                    return;
                }
                if self.ask.is_none() {
                    self.note(&recognized);
                }
                if matches!(
                    s.to_lowercase().as_str(),
                    "стоп" | "пауза" | "остановись" | "stop"
                ) {
                    self.pause();
                    return;
                }
                let lower = s.to_lowercase();
                if !self.guide && self.opened.is_empty() && !done {
                    if let Some(name) = opening(split_open(&lower).map(|p| p.0).unwrap_or(&lower)) {
                        if matches!(name, "notepad" | "calc" | "chrome" | "explorer" | "edge") {
                            let prefix = split_open(&lower)
                                .map(|p| p.0)
                                .unwrap_or(&lower)
                                .to_string();
                            self.start(&prefix, false);
                            self.opened = prefix;
                        }
                    }
                }
                if done {
                    let prior = std::mem::take(&mut self.opened);
                    if !prior.is_empty() && lower.starts_with(&prior) {
                        let rest = s.chars().skip(prior.chars().count()).collect::<String>();
                        let task = rest
                            .trim_start_matches([',', ' '])
                            .trim_start_matches("и ")
                            .trim();
                        if !task.is_empty() {
                            self.start(task, false)
                        }
                    } else {
                        self.start(&s, false)
                    }
                }
            }
        }
    }
    fn event(&mut self, e: Event) {
        match e {
            Event::Step(s) => {
                self.mark = None;
                self.note(&s)
            }
            Event::Guide(a) => self.mark = Some(a),
            Event::Point(x, y, b) => {
                if b {
                    self.click = ms()
                }
                self.trail.push((x, y));
                if self.trail.len() > 16 {
                    self.trail.remove(0);
                }
            }
            Event::Confirm(s, tx) => {
                HUMAN.store(0, SeqCst);
                self.note(&s);
                let bottom = self.screen.y + self.screen.h;
                if self.y + scale(310 + Art::extra(&s)) > bottom {
                    self.y = (bottom - scale(310 + Art::extra(&s))).max(self.screen.y)
                }
                self.ask = Some(tx)
            }
            Event::End(r) => {
                self.ask = None;
                self.job = 0;
                RUNNING.store(false, SeqCst);
                match r {
                    Ok(s) => self.note(&s),
                    Err(s) => {
                        self.mark = None;
                        self.note(&s)
                    }
                }
            }
        }
    }
    fn option(&mut self) {
        unsafe {
            self.pause();
            let h = self.options;
            let s = self.screen;
            SetWindowPos(
                h,
                HWND_TOPMOST,
                s.x + (s.w - 505) / 2,
                s.y + (s.h - 700).max(0) / 2,
                505,
                696,
                SWP_SHOWWINDOW,
            );
            SetForegroundWindow(h);
        }
    }
    fn action(&mut self, n: i32) -> bool {
        match n {
            1 => self.expand(),
            2 => self.listen(false),
            3 => self.pause(),
            4 => self.option(),
            5 => return false,
            _ => {}
        }
        true
    }
    fn status(&self) -> &'static str {
        if self.paused {
            "Paused"
        } else if self.ask.is_some() {
            "Confirm"
        } else if self.job != 0 {
            if self.guide {
                "Guiding"
            } else {
                "Working"
            }
        } else if MIC.load(SeqCst) {
            if self.ready {
                "Listening"
            } else {
                "Starting"
            }
        } else if self.mark.is_some() {
            "Guiding"
        } else {
            "Ready"
        }
    }
}
pub unsafe fn run(mcp: bool, smoke: bool) -> R<()> {
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let inst = GetModuleHandleW(null());
    let name = wide("AmberPilotWindow");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: inst,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        lpszClassName: name.as_ptr(),
        ..zeroed()
    };
    RegisterClassW(&wc);
    let flags = WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
    let layer = flags | WS_EX_LAYERED | WS_EX_NOACTIVATE;
    let overlay = window(
        &name,
        "Amber • Canvas",
        layer | WS_EX_TRANSPARENT,
        WS_POPUP,
        1,
        1,
    );
    let pill = window(&name, "Amber", layer, WS_POPUP, 1, 1);
    let host = window(
        &name,
        "Amber • Команда",
        flags,
        WS_POPUP,
        scale(462),
        scale(28),
    );
    let edit = settings::child(
        host,
        settings::font(16),
        "Edit",
        "",
        1,
        0,
        0,
        scale(462),
        scale(28),
        ES_AUTOHSCROLL as u32,
    );
    let options = window(
        &name,
        "Amber • Настройки",
        flags,
        WS_CAPTION | WS_SYSMENU,
        505,
        696,
    );
    if [pill, overlay, host, options, edit]
        .iter()
        .any(|h| h.is_null())
    {
        return Err("Не удалось создать окна".into());
    }
    PILL.store(pill as isize, SeqCst);
    SETTINGS.store(options as isize, SeqCst);
    let mut excluded = true;
    for h in [pill, overlay, host, options] {
        excluded &= SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE) != 0
    }
    VISIBLE.store(excluded, SeqCst);
    let (send, q) = unbounded();
    QUEUE.set(send.clone()).unwrap();
    let (tx, rx) = unbounded();
    let (vt, vr) = unbounded();
    let (mt, mr) = bounded(1);
    if mcp {
        agent::mcp(mt.clone())
    }
    let cfg = if smoke {
        Config::default()
    } else {
        load().unwrap_or_default()
    };
    if cfg.voice == 0 && !smoke && !mcp {
        std::thread::spawn(|| {
            let _ = crate::recognition::engine();
        });
    }
    settings::init(options, &cfg);
    TARGET.store(GetForegroundWindow() as isize, SeqCst);
    let screen = Screen::active();
    let mut st = State {
        cfg,
        guide: smoke || mcp,
        paused: false,
        expanded: false,
        had_focus: false,
        ptt: false,
        dictation: false,
        dictation_target: 0,
        ready: false,
        job: 0,
        log: String::new(),
        until: 0,
        ask: None,
        mark: None,
        trail: vec![],
        click: 0,
        opened: String::new(),
        tx,
        voice: vt,
        host,
        edit,
        options,
        screen,
        x: screen.x + (screen.w - scale(632)) / 2,
        y: screen.y + 6,
        custom: false,
    };
    input::monitor();
    tray(pill, NIM_ADD);
    if RegisterHotKey(pill, 1, MOD_CONTROL | MOD_NOREPEAT, 32) == 0 {
        st.note("Ctrl + Space занято • нажмите на шар")
    }
    if RegisterHotKey(pill, 2, MOD_NOREPEAT, 119) == 0 {
        st.note("F8 занята • нажмите на микрофон")
    }
    if RegisterHotKey(pill, 3, MOD_NOREPEAT, 120) == 0 {
        st.note("F9 занята • доступна диктовка «Напиши…»")
    }
    if !excluded {
        st.note("Windows заблокировала исключение окон • зрение отключено")
    }
    let mut drag = None;
    let mut moved = false;
    let mut level = 0f32;
    let mut visible = false;
    let mut last = 0;
    let mut checked = 0;
    let mut smoke_result = Ok(());
    let mut expand_at = 0;
    let mut was_open = false;
    let mut stage = 0;
    let mut modes = false;
    let mut edit_ok = false;
    let mut focus = false;
    let mut msg: MSG = zeroed();
    let begin = ms();
    'main: loop {
        while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
            if msg.message == WM_QUIT {
                break 'main;
            }
            if msg.hwnd == edit
                && st.expanded
                && msg.message == WM_KEYDOWN
                && matches!(msg.wParam, 13 | 27)
            {
                let _ = send.send((0, if msg.wParam == 13 { ENTER } else { CLOSE }, 0, 0));
                continue;
            }

            if IsWindowVisible(options) != 0 && IsDialogMessageW(options, &msg) != 0 {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let fg = GetForegroundWindow();
        if !fg.is_null() && !own(fg) {
            TARGET.store(fg as isize, SeqCst);
        }
        if ms() - checked >= 70 {
            checked = ms();
            if !st.paused && (st.job != 0 || MIC.load(SeqCst) || st.mark.is_some()) && private() {
                halt()
            }
        }
        if STOP.swap(false, SeqCst) {
            st.pause()
        }
        if st.ptt && GetAsyncKeyState(if st.dictation { 120 } else { 119 }) >= 0 {
            voice::RELEASE.store(true, SeqCst);
            st.ptt = false
        }
        if let Ok(task) = mr.try_recv() {
            if task.is_empty() {
                break;
            }
            if !st.paused && st.job == 0 && !st.expanded {
                st.start(&task, true)
            }
        }
        while let Ok((id, e)) = vr.try_recv() {
            if id == voice::SESSION.load(SeqCst) && !st.paused {
                st.speech(e)
            }
        }
        while let Ok((id, e)) = rx.try_recv() {
            if id == st.job && id == GENERATION.load(SeqCst) {
                st.event(e)
            }
        }
        while let Ok((hh, m, w, l)) = q.try_recv() {
            let h = hh as HWND;
            if h == options {
                match m {
                    WM_CLOSE => {
                        settings::restore(options, &st.cfg);
                        ShowWindow(options, SW_HIDE);
                        st.resume();
                        st.back()
                    }
                    WM_COMMAND => match w & 65535 {
                        10 if w >> 16 == CBN_SELCHANGE as usize => settings::preset(options),
                        16 => match settings::read(options) {
                            Ok(c) => {
                                st.cfg = c;
                                ShowWindow(options, SW_HIDE);
                                st.resume();
                                st.back();
                                st.note("Настройки сохранены")
                            }
                            Err(e) => {
                                MessageBoxW(
                                    options,
                                    wide(&e).as_ptr(),
                                    wide("Amber").as_ptr(),
                                    MB_ICONWARNING,
                                );
                            }
                        },
                        17 | 2 => {
                            settings::restore(options, &st.cfg);
                            ShowWindow(options, SW_HIDE);
                            st.resume();
                            st.back()
                        }
                        _ => {}
                    },
                    _ => {}
                }
                continue;
            }
            if IsWindowVisible(options) != 0 {
                continue;
            }
            let x = logical(l as i16 as i32);
            let y = logical((l >> 16) as i16 as i32);
            match m {
                WM_LBUTTONDOWN if h == host => {
                    SetFocus(edit);
                }
                WM_CLOSE => break 'main,
                WM_HOTKEY if w == 1 => st.expand(),
                WM_HOTKEY if w == 2 => st.listen(true),
                WM_HOTKEY if w == 3 => st.begin_voice(true, true),
                ENTER => {
                    let mut b = vec![0u16; 65536];
                    let n = GetWindowTextW(edit, b.as_mut_ptr(), 65536);
                    let s = String::from_utf16_lossy(&b[..n.max(0) as usize]);
                    SetWindowTextW(edit, wide("").as_ptr());
                    st.start(&s, false)
                }
                CLOSE => st.hide(),
                TRAY if l as u32 == WM_LBUTTONUP => st.expand(),
                TRAY if l as u32 == WM_RBUTTONUP => {
                    if !st.action(menu(pill)) {
                        break 'main;
                    }
                }
                WM_RBUTTONUP if h == pill => {
                    if !st.action(menu(pill)) {
                        break 'main;
                    }
                }
                WM_LBUTTONDOWN if h == pill => {
                    if st.ask.is_some() {
                        if (232..=278).contains(&(y - Art::extra(&st.log))) {
                            if (65..=308).contains(&x) {
                                for _ in 0..6 {
                                    if HUMAN.load(SeqCst) != 0 {
                                        break;
                                    }
                                    std::thread::sleep(std::time::Duration::from_millis(1))
                                }
                                let ts = HUMAN.swap(0, SeqCst);
                                if ts > 0 && ms().saturating_sub(ts) < 260 {
                                    if let Some(tx) = st.ask.take() {
                                        let _ = tx.send(());
                                    }
                                }
                            } else if (323..=566).contains(&x) {
                                st.clear();
                                st.note("Отменено")
                            }
                        } else if x >= 520 && y < 145 {
                            st.pause()
                        }
                    } else if (17..=146).contains(&y) {
                        match x {
                            365..=405 => st.listen(false),
                            406..=520 => {
                                st.clear();
                                st.guide = x < 472;
                                st.resume();
                                st.note(if st.guide {
                                    "Guide   ·   Только подсказки"
                                } else {
                                    "Do   ·   Управление компьютером"
                                })
                            }
                            521..=556 => {
                                if st.paused {
                                    st.resume()
                                } else {
                                    st.pause()
                                }
                            }
                            557..=595 => st.option(),
                            _ => {
                                SetCapture(pill);
                                drag = Some((x, y));
                                moved = false
                            }
                        }
                    }
                }
                WM_MOUSEMOVE if drag.is_some() => {
                    let (a, b) = drag.unwrap();
                    if (x - a).abs() + (y - b).abs() > 4 || moved {
                        moved = true;
                        let mut pt = zeroed();
                        GetCursorPos(&mut pt);
                        st.x = pt.x - scale(a);
                        st.y = pt.y - scale(b);
                        st.custom = true;
                        if st.expanded {
                            SetWindowPos(
                                host,
                                HWND_TOPMOST,
                                st.x + scale(73),
                                st.y + scale(175),
                                scale(462),
                                scale(28),
                                SWP_NOACTIVATE,
                            );
                        }
                    }
                }
                WM_LBUTTONUP if drag.is_some() => {
                    drag = None;
                    ReleaseCapture();
                    if !moved {
                        st.expand()
                    }
                }
                _ => {}
            }
        }
        let now = ms();
        if st.expanded && !was_open {
            expand_at = now
        }
        was_open = st.expanded;
        if now - last
            >= if st.job != 0 || drag.is_some() {
                20
            } else {
                38
            }
        {
            last = now;
            let t = now as f32 / 1000.;
            let current = Screen::active();
            if current != st.screen && !st.expanded && !st.custom {
                st.x = current.x + (current.w - scale(632)) / 2;
                st.y = current.y + 6;
            }
            st.screen = current;
            if st.expanded && GetForegroundWindow() == host {
                st.had_focus = true
            }
            if st.expanded
                && st.had_focus
                && fg != host
                && fg != edit
                && fg != pill
                && !fg.is_null()
                && GetForegroundWindow() != host
            {
                st.hide()
            }
            if st.job == 0 && now > st.until {
                st.mark = None;
                st.log.clear();
                st.trail.clear()
            }
            level = level * 0.52 + LEVEL.load(SeqCst) as f32 * 0.0048;
            let active = st.job != 0 && !st.guide;
            let show = active || st.mark.is_some() || !st.trail.is_empty();
            if show {
                let art = Art::overlay(
                    current.w as u32,
                    current.h as u32,
                    st.mark.as_ref(),
                    &st.trail,
                    t,
                    if st.click == 0 {
                        9.
                    } else {
                        now.saturating_sub(st.click) as f32 / 1000.
                    },
                    active,
                );
                render(overlay, current.x, current.y, &art);
                if !visible {
                    ShowWindow(overlay, SW_SHOWNOACTIVATE);
                    SetWindowPos(
                        pill,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                    visible = true
                }
            } else if visible {
                ShowWindow(overlay, SW_HIDE);
                visible = false
            }
            let line = if st.expanded && st.log.is_empty() {
                "Enter   ·   Выполнить                     Esc   ·   Свернуть"
            } else {
                &st.log
            };
            let mut a = Art::pill(
                st.status(),
                st.guide,
                MIC.load(SeqCst),
                level,
                t,
                line,
                st.expanded,
                st.ask.is_some(),
            );
            let elapsed = now.saturating_sub(begin);
            let intro = (1. - (elapsed as f32 / 320.).min(1.)).powi(3);
            if st.expanded && now < expand_at + 140 {
                let fade = (now.saturating_sub(expand_at) as f32 / 140.).min(1.);
                for val in a.0.data_mut()[632 * 155 * 4..].iter_mut() {
                    *val = (*val as f32 * fade) as u8
                }
            }
            render(pill, st.x, st.y - (intro * 40.) as i32, &a.compact());
            if IsWindowVisible(pill) == 0 {
                ShowWindow(pill, SW_SHOWNOACTIVATE);
            }
        }
        if smoke && now - begin > 120 && stage == 0 {
            stage = 10;
            PostMessageW(
                pill,
                WM_LBUTTONDOWN,
                0,
                ((scale(81) << 16) | scale(491)) as isize,
            );
        } else if smoke && stage == 10 {
            modes = !st.guide;
            stage = 11;
            PostMessageW(
                pill,
                WM_LBUTTONDOWN,
                0,
                ((scale(81) << 16) | scale(443)) as isize,
            );
        }
        if smoke && now - begin > 280 && stage == 11 {
            modes &= st.guide;
            stage = 1;
            PostMessageW(pill, WM_HOTKEY, 1, 0);
        }
        if smoke && now - begin > 530 && stage == 1 {
            stage = 2;
            focus = GetForegroundWindow() == host && GetFocus() == edit;
            edit_ok = st.expanded && IsWindowVisible(edit) != 0;
            SetWindowTextW(edit, wide("покажи центр").as_ptr());
            edit_ok &= title(edit) == "покажи центр";
            PostMessageW(edit, WM_KEYDOWN, 13, 0);
        }
        if smoke && now - begin > 1450 {
            smoke_result = (|| -> R<()> {
                let s = Screen::active();
                let start = ms();
                let f = s.capture()?;
                let dt = ms() - start;
                let n = f.jpeg()?.len();
                let raw = HOOKS.load(SeqCst);
                let protected = input::blocked(st.x + 100, st.y + 81);
                let clickthrough =
                    GetWindowLongW(overlay, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT != 0;
                let count = tree(s).len();
                let guide_ok = st.mark.is_some() && IsWindowVisible(overlay) != 0;
                let mut bounds = zeroed();
                GetWindowRect(pill, &mut bounds);
                let width = bounds.right - bounds.left;
                let stats=format!("width={width} modes={modes} edit={edit_ok} foreground={focus} guide={guide_ok} screen={s:?} capture={dt}ms jpeg_bytes={n} UIA={count} raw={raw} excluded={excluded} protected={protected} clickthrough={clickthrough}");
                std::fs::write("smoke.log", &stats).map_err(|e| e.to_string())?;
                if !modes
                    || width != scale(632)
                    || !edit_ok
                    || !guide_ok
                    || !raw
                    || !protected
                    || !clickthrough
                {
                    return Err(stats);
                }
                Ok(())
            })();
            break;
        }
        MsgWaitForMultipleObjects(0, null(), 0, 9, QS_ALLINPUT);
    }
    st.pause();
    tray(pill, NIM_DELETE);
    UnregisterHotKey(pill, 1);
    UnregisterHotKey(pill, 2);
    UnregisterHotKey(pill, 3);
    for h in [host, pill, overlay, options] {
        DestroyWindow(h);
    }
    smoke_result
}

#[test]
#[ignore]
fn voice_commands() {
    input::monitor();
    let (tx, rx) = unbounded();
    let (vt, _) = unbounded();
    let mut st = State {
        cfg: Config::default(),
        guide: true,
        paused: false,
        expanded: false,
        had_focus: false,
        ptt: false,
        dictation: false,
        dictation_target: 0,
        ready: false,
        job: 0,
        log: String::new(),
        until: 0,
        ask: None,
        mark: None,
        trail: vec![],
        click: 0,
        opened: String::new(),
        tx,
        voice: vt,
        host: null_mut(),
        edit: null_mut(),
        options: null_mut(),
        screen: Screen::active(),
        x: 0,
        y: 0,
        custom: false,
    };
    for (n, test) in [(2, "guide"), (1, "calc")] {
        st.guide = test == "guide";
        let e = voice::fixture(&format!("t{n}.raw"), true);
        println!("{test} {e:?}");
        for m in e {
            if let Speech::Words(s, done) = &m {
                let a = spoken(s);
                if !done && opening(&a).is_some() {
                    assert!(test == "calc" && opening(&a) == Some("calc"))
                }
                if *done {
                    match test {
                        "calc" => assert_eq!(opening(&a), Some("calc")),

                        _ => assert_eq!(direct(&a).unwrap().action, "annotate"),
                    }
                }
            }
            st.speech(m);
            if st.job != 0 {
                while st.job != 0 && st.ask.is_none() {
                    let (id, e) = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
                    if st.job == id {
                        if let Event::End(Err(msg)) = &e {
                            panic!("{msg}")
                        };
                        st.event(e)
                    }
                }
            }
        }
        match test {
            "guide" => assert_eq!(st.mark.as_ref().and_then(Action::point), Some((500, 500))),

            _ => {
                assert!(st.log.to_lowercase().contains("калькулятор") || st.log.contains("calc"))
            }
        }
    }
}
