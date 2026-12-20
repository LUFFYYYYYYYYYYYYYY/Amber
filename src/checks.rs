use crate::{
    agent::{self, Event},
    input,
    model::*,
    platform::*,
};
use std::{
    io::{Read, Write},
    sync::atomic::Ordering::SeqCst,
    time::Duration,
};
#[test]
fn byok_round_trip() {
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", server.local_addr().unwrap());
    let mock = std::thread::spawn(move || {
        let (mut c, _) = server.accept().unwrap();
        c.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut v = vec![];
        let mut buf = [0; 4096];
        loop {
            let n = c.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            v.extend_from_slice(&buf[..n]);
            let s = String::from_utf8_lossy(&v);
            if let Some((headers, b)) = s.split_once("\r\n\r\n") {
                let len = headers
                    .lines()
                    .find_map(|s| {
                        s.to_lowercase()
                            .strip_prefix("content-length: ")
                            .map(|n| n.parse::<usize>().unwrap())
                    })
                    .unwrap();
                if b.len() >= len {
                    break;
                }
            }
        }
        let s = String::from_utf8(v).unwrap();
        assert!(s.starts_with("POST /v1/chat/completions"));
        assert!(
            s.contains("data:image/jpeg;base64,") && s.contains("Привет") && s.contains("Guide")
        );
        let b=serde_json::json!({"choices":[{"message":{"content":"{\"action\":\"annotate\",\"x\":100,\"y\":250}"}}]}).to_string();
        write!(c,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}",b.len()).unwrap();
    });
    let cfg = Config {
        url,
        provider: 6,
        model: "local-vision".into(),
        ..Default::default()
    };
    let a = plan(&cfg, "Привет", true, &[0, 1, 2], "", &[]).unwrap();
    assert_eq!(a.point(), Some((100, 250)));
    mock.join().unwrap()
}
// Explicitly invoked only. No desktop data goes into this API check.
#[test]
#[ignore]
fn provider_synthetic_vision() {
    let c = load().expect("No saved profile");
    assert!(matches!(c.provider, 1 | 2));
    println!(
        "preset={} model={} UIA={}",
        c.provider,
        if c.model.len() < 42 && (c.model.starts_with("gemini-") || c.model.starts_with("gpt-")) {
            &c.model
        } else {
            "custom"
        },
        c.uia
    );
    c.check().unwrap();
    let mut scene = crate::paint::Art::new(480, 240);
    scene.0.fill(tiny_skia::Color::from_rgba8(25, 27, 30, 255));
    let mut pen = tiny_skia::Paint::default();
    pen.set_color_rgba8(255, 103, 10, 255);
    scene.0.fill_path(
        &tiny_skia::PathBuilder::from_circle(240., 120., 30.).unwrap(),
        &pen,
        tiny_skia::FillRule::Winding,
        tiny_skia::Transform::identity(),
        None,
    );
    let frame = Frame {
        rgb: scene
            .0
            .data()
            .chunks_exact(4)
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect(),
        w: 480,
        h: 240,
    };
    let start = std::time::Instant::now();
    let a = plan(
        &c,
        "Покажи центр оранжевого круга",
        true,
        &frame.jpeg().unwrap(),
        "",
        &[],
    )
    .unwrap();
    let (x, y) = a.point().expect("No coordinates");
    println!("Synthetic result at {x},{y} in {:?}", start.elapsed());
    assert!((420..580).contains(&x) && (420..580).contains(&y));
}
#[test]
fn pixel_diff() {
    let mut a = Frame {
        rgb: vec![0; 5000],
        w: 50,
        h: 30,
    };
    let b = Frame {
        rgb: vec![8; 5000],
        w: 50,
        h: 30,
    };
    assert!(!a.changed(&b));
    a.rgb.fill(182);
    assert!(a.changed(&b))
}
#[test]
fn cancel_tokens() {
    let id = cancel();
    assert!(check(id).is_ok());
    let stamp = std::time::Instant::now();
    halt();
    assert!(check(id).is_err());
    assert!(stamp.elapsed() < Duration::from_millis(20));
    STOP.store(false, SeqCst)
}
#[test]
fn mcp_stdio() {
    use std::process::{Command, Stdio};
    let exe = std::env::current_exe()
        .unwrap()
        .ancestors()
        .map(|p| p.join("amber.exe"))
        .find(|p| p.is_file())
        .expect("Run cargo build --release first");
    let mut child = Command::new(exe)
        .arg("--mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"tools/list\",\"id\":1}\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("desktop_task"))
}
#[test]
#[ignore]
fn gemini_draft() {
    let c = load().unwrap();
    assert_eq!(c.provider, 1);
    let start = std::time::Instant::now();
    let out=draft(&c,"Переделай программу, потому что она тормозит. Убери повторные подтверждения и ускорь голосовой ввод.").unwrap();
    println!("{} characters / {:?}", out.chars().count(), start.elapsed());
    assert!(out.chars().count() > 25)
}
fn expected_text() -> String {
    "Переделай программу, потому что она тормозит. Убери повторные подтверждения, ускорь распознавание голоса и проверь ввод текста в поле сообщения. ".repeat(3).trim().to_owned()
}
// Only run this test in an interactive session, separately from all other tests.
// The target Edit control belongs to a second instance of this test binary.
#[test]
#[ignore]
fn edit_host() {
    if std::env::var("AMBER_TEST_WINDOW").is_err() {
        return;
    }
    unsafe {
        use std::ptr::{null, null_mut};
        let h = CreateWindowExW(
            0,
            wide("EDIT").as_ptr(),
            null(),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE | ES_MULTILINE as u32 | ES_AUTOVSCROLL as u32,
            70,
            540,
            470,
            130,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        ShowWindow(h, SW_SHOWNORMAL);
        SetActiveWindow(h);
        SetForegroundWindow(h);
        SetFocus(h);
        let start = ms();
        let mut msg = std::mem::zeroed();
        let mut matched_at = None;
        while ms() - start < 42000 {
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if title(h) == expected_text() {
                if ms() - *matched_at.get_or_insert_with(ms) >= 420 {
                    break;
                }
            } else {
                matched_at = None;
            }
            std::thread::sleep(Duration::from_millis(4))
        }
        DestroyWindow(h);
        assert!(matched_at.is_some())
    }
}
#[test]
#[ignore]
fn desktop_input() {
    use std::process::Command;
    let mut child = Command::new(std::env::current_exe().unwrap())
        .env("AMBER_TEST_WINDOW", "1")
        .args(["--ignored", "--exact", "checks::edit_host"])
        .spawn()
        .unwrap();
    input::monitor();
    let mut h = std::ptr::null_mut();
    let start = ms();
    while ms() - start < 38000 {
        unsafe {
            let fg = GetForegroundWindow();
            let mut pid = 0;
            GetWindowThreadProcessId(fg, &mut pid);
            if pid == child.id() {
                h = fg;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(20))
    }
    if h.is_null() {
        let _ = child.wait();
        panic!("Windows did not grant focus to the test window. No input sent.");
    }
    TARGET.store(h as isize, SeqCst);
    let (send, recv) = crossbeam_channel::unbounded();
    let task = "Напиши не должно вводиться";
    agent::start(send.clone(), Config::default(), task.into(), true, false);
    assert!(matches!(
        recv.recv_timeout(Duration::from_secs(2)),
        Ok((_, Event::End(Ok(_))))
    ));
    agent::start(send.clone(), Config::default(), task.into(), false, true);
    let (_, Event::Confirm(_, gate)) = recv.recv_timeout(Duration::from_secs(2)).unwrap() else {
        panic!("no gate")
    };
    drop(gate);
    assert!(matches!(
        recv.recv_timeout(Duration::from_secs(2)),
        Ok((_, Event::End(Err(_))))
    ));
    assert!(unsafe { title(h) }.is_empty());
    assert_eq!(unsafe { GetForegroundWindow() }, h);
    let s = format!("Напиши ему задачу: {}", expected_text());
    let start = std::time::Instant::now();
    agent::start(send, Config::default(), s, false, false);
    loop {
        let (_, e) = recv.recv_timeout(Duration::from_secs(3)).unwrap();
        match e {
            Event::Confirm(_, _) => panic!("Unexpected prompt"),
            Event::End(r) => {
                println!("{} / {:?}", r.unwrap(), start.elapsed());
                break;
            }
            _ => {}
        }
    }
    assert!(child.wait().unwrap().success());
}
