use crate::{input, model::*, platform::*};
use crossbeam_channel::{bounded, Sender};
use std::{sync::atomic::Ordering::SeqCst, thread, time::Duration};
pub enum Event {
    Step(String),
    Guide(Action),
    Point(i32, i32, bool),
    Confirm(String, Sender<()>),
    End(R<String>),
}
pub type Bus = Sender<(u64, Event)>;
pub fn start(bus: Bus, c: Config, task: String, guide: bool, external: bool) -> u64 {
    let id = cancel();
    RUNNING.store(true, SeqCst);
    thread::spawn(move || {
        let emit = |e| {
            let _ = bus.send((id, e));
        };
        let confirm = |s: String| -> R<()> {
            if s.chars().count() > 256 || s.chars().any(|c| c.is_control()) {
                return Err("Слишком длинное действие. Разбейте его на части".into());
            }
            check(id)?;
            RUNNING.store(false, SeqCst);
            let (tx, rx) = bounded(1);
            emit(Event::Confirm(s, tx));
            rx.recv_timeout(Duration::from_secs(60))
                .map_err(|_| "Отменено")?;
            check(id)?;
            for _ in 0..200 {
                if unsafe { GetAsyncKeyState(1) } >= 0 {
                    break;
                }
                check(id)?;
                thread::sleep(Duration::from_millis(5))
            }
            if unsafe { GetAsyncKeyState(1) } < 0 {
                return Err("Отпустите кнопку мыши".into());
            }
            check(id)?;
            RUNNING.store(true, SeqCst);
            Ok(())
        };
        let run = || -> R<String> {
            let started = std::time::Instant::now();
            let original_target = unsafe { GetForegroundWindow() } as isize;
            safe(id)?;
            if external {
                confirm(format!("MCP • {task}"))?
            }
            let mut task = task;
            if !guide && !external {
                for _ in 0..2 {
                    let Some((head, tail)) = split_open(&task) else {
                        break;
                    };
                    let name = opening(head).unwrap();
                    safe(id)?;
                    if name == "youtube" && tail.starts_with("найди ") {
                        task = format!("найди на ютубе {}", tail.trim_start_matches("найди "));
                        break;
                    }
                    let previous = unsafe { GetForegroundWindow() };
                    input::launch(name)?;
                    task = tail.to_owned();
                    for _ in 0..60 {
                        thread::sleep(Duration::from_millis(25));
                        safe(id)?;
                        if unsafe { GetForegroundWindow() } != previous {
                            thread::sleep(Duration::from_millis(90));
                            break;
                        }
                    }
                    if unsafe { GetForegroundWindow() } == previous
                        && crate::writing::parse(&task).is_some()
                    {
                        return Err("Новое окно не получило фокус. Повторите диктовку".into());
                    }
                }
            }
            let mut history = vec![];
            let mut local = direct(&task);
            if !guide {
                if let Some(a) = local
                    .as_mut()
                    .filter(|a| matches!(a.action.as_str(), "type_text" | "compose"))
                {
                    if a.text.is_empty() {
                        return Err("Удерживайте F9 и продиктуйте текст".into());
                    }
                    if a.action == "compose" {
                        emit(Event::Step("Gemini  ·  Составляю задачу".into()));
                        a.text = draft(&c, &a.text)?;
                        a.action = "type_text".into();
                        safe(id)?;
                        if unsafe { GetForegroundWindow() } as isize != original_target {
                            return Err("Окно изменилось • ввод отменён".into());
                        }
                    }
                    crate::writing::select(id, &a.name)?;
                }
            }
            let low = task.to_lowercase();
            if local.is_none() {
                if let Some(q) = low
                    .strip_prefix("покажи ")
                    .or_else(|| low.strip_prefix("нажми "))
                {
                    let active = unsafe { GetForegroundWindow() };
                    let nodes = tree(Screen::active());
                    if unsafe { GetForegroundWindow() } != active {
                        return Err("Окно изменилось".into());
                    }
                    if let Some((name, x, y)) = nodes
                        .iter()
                        .find(|(t, _, _)| t.to_lowercase() == q)
                        .or_else(|| nodes.iter().find(|(t, _, _)| t.to_lowercase().contains(q)))
                    {
                        local = Some(Action {
                            x: Some(*x),
                            y: Some(*y),
                            label: name.clone(),
                            ..Action::new(if low.starts_with("покажи ") {
                                "annotate"
                            } else {
                                "click"
                            })
                        })
                    }
                }
            }
            let simple = local.is_some();
            if !simple && c.provider == 0 {
                return Err("Нужна модель зрения • выберите провайдера в настройках".into());
            }
            let mut next_frame: Option<(isize, Screen, Frame)> = None;
            for i in 1..=12 {
                safe(id)?;
                let target = unsafe { GetForegroundWindow() } as isize;
                TARGET.store(target, SeqCst);
                let s = Screen::active();
                let mut before = if local.as_ref().is_some_and(|a| a.action == "click") {
                    Some(s.capture()?)
                } else {
                    None
                };
                let mut a = if let Some(action) = local.take() {
                    action
                } else {
                    emit(Event::Step(format!(
                        "Шаг {i}  ·  Изучаю экран  /  {}",
                        PRESETS[c.provider].0
                    )));
                    let nodes = if c.uia {
                        Some(thread::spawn(move || tree(s)))
                    } else {
                        None
                    };
                    let frame = match next_frame.take() {
                        Some((h, monitor, f)) if h == target && monitor == s => f,
                        _ => s.capture()?,
                    };
                    let jpeg = frame.jpeg()?;
                    let elements = nodes
                        .and_then(|t| t.join().ok())
                        .map(|nodes| serde_json::to_string(&nodes).unwrap())
                        .unwrap_or_default();
                    before = Some(frame);
                    safe(id)?;
                    if unsafe { GetForegroundWindow() } as isize != target {
                        return Err("Окно изменилось".into());
                    }
                    plan(&c, &task, guide, &jpeg, &elements, &history)?
                };
                safe(id)?;
                if unsafe { GetForegroundWindow() } as isize != target || Screen::active() != s {
                    return Err("Окно изменилось, повторите запрос".into());
                }
                if a.action == "done" {
                    return Ok(a.summary);
                }
                if a.action == "wait" {
                    thread::sleep(Duration::from_millis(a.ms.clamp(80, 1800)));
                    history.push("wait".to_string());
                    continue;
                }
                if guide && simple && a.action != "annotate" {
                    if a.point().is_some() {
                        let mut hint = a.clone();
                        hint.label = "Подсказка • переключитесь в Do".into();
                        emit(Event::Guide(hint))
                    }
                    return Ok("Выбран Guide. Нажмите Do и повторите команду.".into());
                }
                if guide || a.action == "annotate" {
                    if a.label.is_empty() {
                        a.label = if a.action == "annotate" {
                            "Нажмите здесь".into()
                        } else {
                            a.desc()
                        }
                    }
                    let label = a.label.clone();
                    if a.point().is_some() || !a.boxes.is_empty() || !a.arrows.is_empty() {
                        emit(Event::Guide(a))
                    }
                    return Ok(label);
                }
                if !matches!(
                    a.action.as_str(),
                    "move"
                        | "open_app"
                        | "youtube_search"
                        | "scroll"
                        | "click"
                        | "double_click"
                        | "drag"
                        | "type_text"
                        | "hotkey"
                ) {
                    return Err("Действие отклонено".into());
                }
                let desc = Action {
                    label: String::new(),
                    ..a.clone()
                }
                .desc();
                // The user chose autonomous Do for local commands. External tools keep their own gate.
                if external && a.action != "move" {
                    confirm(desc.clone())?;
                }
                if !simple {
                    let label = a.label.to_lowercase();
                    let explicit = |terms: &[&str]| terms.iter().any(|k| low.contains(k));
                    let key = a.keys.join("+").to_lowercase();
                    if ((key == "enter"
                        || [
                            "отправить",
                            "send message",
                            "submit",
                            "publish",
                            "опубликовать",
                        ]
                        .iter()
                        .any(|k| label.contains(k)))
                        && !explicit(&[
                            "отправ",
                            "опублику",
                            "нажми ввод",
                            "нажми enter",
                            "найди",
                            "поиск",
                            "перейди",
                            "открой",
                            "submit",
                            "send",
                            "search",
                            "enter",
                        ]))
                        || ((key.contains("delete")
                            || ["удалить", "delete", "очистить корзину"]
                                .iter()
                                .any(|k| label.contains(k)))
                            && !explicit(&["удали", "удалить", "очисти", "delete"]))
                        || (["оплатить", "купить", "pay now", "purchase"]
                            .iter()
                            .any(|k| label.contains(k))
                            && !explicit(&["оплати", "купи", "pay now", "purchase"]))
                    {
                        return Err("Действие выходит за рамки команды".into());
                    }
                }
                if a.action == "type_text" {
                    let chat = simple
                        && !low.starts_with("/dictate ")
                        && (!a.name.is_empty()
                            || ["чат", "ему ", "задачу ", "сообщение "]
                                .iter()
                                .any(|s| low.contains(s)));
                    crate::writing::prepare(id, target, chat)?;
                }
                safe(id)?;
                if let (Some(b), Some((x, y))) = (&before, a.point()) {
                    let now = s.capture()?;
                    let (xx, yy) = s.pt(x, y)?;
                    let (px, py) = (
                        (xx - s.x) * now.w as i32 / s.w,
                        (yy - s.y) * now.h as i32 / s.h,
                    );
                    let mut diff = 0;
                    for v in (py - 10).max(0)..(py + 11).min(now.h as i32) {
                        for u in (px - 10).max(0)..(px + 11).min(now.w as i32) {
                            let j = (v * now.w as i32 + u) as usize * 3;
                            if (0..3).any(|k| b.rgb[j + k].abs_diff(now.rgb[j + k]) > 38) {
                                diff += 1
                            }
                        }
                    }
                    if diff > 100 {
                        return Err("Цель изменилась • повторите запрос".into());
                    }
                }
                emit(Event::Step(format!("Шаг {i}  ·  {desc}")));
                input::execute(id, s, &a, target, |x, y, b| emit(Event::Point(x, y, b)))?;
                if a.action == "type_text"
                    && (simple
                        || ![
                            "отправ",
                            "нажми enter",
                            "нажми ввод",
                            "и затем",
                            "после этого",
                            "найди",
                            "поиск",
                            "search",
                            "send",
                        ]
                        .iter()
                        .any(|k| low.contains(k)))
                {
                    return Ok(format!(
                        "Введено {} знаков  ·  {} мс",
                        a.text.chars().count(),
                        started.elapsed().as_millis()
                    ));
                }
                if simple {
                    return Ok(desc);
                }
                thread::sleep(Duration::from_millis(85));
                safe(id)?;
                let latest = unsafe { GetForegroundWindow() } as isize;
                TARGET.store(latest, SeqCst);
                let current = Screen::active();
                let after = current.capture()?;
                let changed = latest != target
                    || current != s
                    || before.as_ref().is_some_and(|b| b.changed(&after));
                if changed {
                    next_frame = Some((latest, current, after))
                } else {
                    thread::sleep(Duration::from_millis(120))
                }
                history.push(format!("{desc}, changed={changed}"));
                if history.len() >= 3
                    && history
                        .iter()
                        .rev()
                        .take(3)
                        .all(|s| s == history.last().unwrap())
                {
                    return Err("Нет прогресса • остановлено".into());
                }
            }
            Err("Выполнено 12 шагов • уточните задачу".into())
        };
        let result = run();
        emit(Event::End(result))
    });
    id
}
pub fn mcp(tx: Sender<String>) {
    use serde_json::{json, Value};
    use std::io::{BufRead, Write};
    thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let Some(id) = v.get("id") else { continue };
            let result = match v["method"].as_str().unwrap_or("") {
                "initialize" => {
                    json!({"protocolVersion":"2025-03-26","capabilities":{"tools":{}},"serverInfo":{"name":"amber","version":env!("CARGO_PKG_VERSION")}})
                }
                "ping" => json!({}),
                "tools/list" => {
                    json!({"tools":[{"name":"desktop_task","description":"Submit an Amber desktop task for local human approval","inputSchema":{"type":"object","properties":{"task":{"type":"string","maxLength":42}},"required":["task"]}}]})
                }
                "tools/call" if v["params"]["name"] == "desktop_task" => {
                    let s = v["params"]["arguments"]["task"]
                        .as_str()
                        .unwrap_or("")
                        .trim();
                    let ok =
                        !s.is_empty() && s.chars().count() <= 42 && tx.try_send(s.into()).is_ok();
                    json!({"content":[{"type":"text","text":if ok{"Queued for local review"}else{"Rejected"}}],"isError":!ok})
                }
                _ => {
                    let _ = writeln!(
                        std::io::stdout(),
                        "{}",
                        json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Unknown method"}})
                    );
                    continue;
                }
            };
            let _ = writeln!(
                std::io::stdout(),
                "{}",
                json!({"jsonrpc":"2.0","id":id,"result":result})
            );
        }
        let _ = tx.send(String::new());
    });
}
