#![windows_subsystem = "windows"]
#[cfg(windows)]
mod agent;
#[cfg(windows)]
mod input;
mod model;
#[cfg(windows)]
mod paint;
#[cfg(windows)]
mod platform;
#[cfg(windows)]
mod recognition;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod ui;
#[cfg(windows)]
mod voice;
#[cfg(windows)]
mod writing;
#[cfg(not(windows))]
fn main() {
    eprintln!("Amber requires a Windows desktop backend");
}
#[cfg(windows)]
fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    let r = match arg.as_str() {
        "--diagnose" => {
            use cpal::traits::{DeviceTrait, HostTrait};
            let cfg = platform::load().ok_or("Ошибка профиля".to_string());
            cfg.and_then(|c| {
                let input = cpal::default_host()
                    .default_input_device()
                    .and_then(|d| d.default_input_config().ok())
                    .map(|d| (d.sample_rate().0, d.channels()));
                let label = [
                    "GigaAM v4",
                    "OpenAI Realtime",
                    "Gemini Live",
                    "Whisper",
                    "Vosk",
                    "GPT Transcribe",
                ][c.voice];
                let info = format!(
                    "Provider {} | voice={} | key present={} | audio (Hz, channels)={input:?}",
                    model::PRESETS[c.provider].0,
                    label,
                    !c.key.trim().is_empty()
                );
                std::fs::write("diagnose.log", info).map_err(|e| e.to_string())
            })
        }
        "--probe" => recognition::probe(&std::env::args().nth(2).unwrap_or_default())
            .and_then(|s| std::fs::write("probe.log", s).map_err(|e| e.to_string())),
        "--probe-vosk" => voice::probe(&std::env::args().nth(2).unwrap_or_default())
            .and_then(|s| std::fs::write("probe.log", s).map_err(|e| e.to_string())),
        "--render" => {
            paint::Art::pill("Listening", false, true, 0.65, 1.3, "", false, false)
                .compact()
                .0
                .save_png("pill.png")
                .unwrap();
            paint::Art::pill(
                "Confirm",
                false,
                false,
                0.,
                1.4,
                "Ввод «Привет, мир!»",
                false,
                true,
            )
            .compact()
            .0
            .save_png("confirm.png")
            .unwrap();
            Ok(())
        }
        _ => unsafe { ui::run(arg == "--mcp", arg == "--smoke") },
    };
    if let Err(e) = r {
        if arg.is_empty() {
            unsafe {
                platform::MessageBoxW(
                    std::ptr::null_mut(),
                    platform::wide(&e).as_ptr(),
                    platform::wide("Amber").as_ptr(),
                    platform::MB_ICONERROR,
                );
            }
        } else {
            let _ = std::fs::write("error.log", e);
        }
        std::process::exit(1)
    }
}
#[cfg(all(test, windows))]
mod checks;
