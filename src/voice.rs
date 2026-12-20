use crate::{
    model::*,
    platform::{LEVEL, MIC, STOP},
};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use crossbeam_channel::{bounded, Receiver, Sender};
use libloading::Library;
use serde_json::{json, Value};
use std::{
    ffi::{c_char, c_void, CStr, CString},
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering::SeqCst},
    thread,
    time::Duration,
};
use tungstenite::{client::IntoClientRequest, stream::MaybeTlsStream, Message};
pub static SESSION: AtomicU64 = AtomicU64::new(0);
#[derive(Debug)]
pub enum Speech {
    Ready,
    Start,
    Words(String, bool),
    Error(String),
}
pub type Mail = Sender<(u64, Speech)>;
type P = *mut c_void;
struct Vosk {
    lib: Library,
    m: P,
    r: P,
}
impl Drop for Vosk {
    fn drop(&mut self) {
        unsafe {
            if let Ok(f) = self
                .lib
                .get::<unsafe extern "C" fn(P)>(b"vosk_recognizer_free")
            {
                f(self.r)
            }
            if let Ok(f) = self.lib.get::<unsafe extern "C" fn(P)>(b"vosk_model_free") {
                f(self.m)
            }
        }
    }
}
impl Vosk {
    fn load(dir: PathBuf) -> R<Self> {
        unsafe {
            let l = libloading::os::windows::Library::load_with_flags(
                dir.join("vosk").join("libvosk.dll"),
                0x1100,
            )
            .map_err(|e| format!("Ошибка Vosk {e}"))?;
            let lib = Library::from(l);
            let path = CString::new(
                dir.join("vosk-model-small-ru-0.22")
                    .to_string_lossy()
                    .as_bytes(),
            )
            .unwrap();
            let err = |_| "Неверная версия Vosk";
            lib.get::<unsafe extern "C" fn(i32)>(b"vosk_set_log_level")
                .map_err(err)?(-1);
            let m = lib
                .get::<unsafe extern "C" fn(*const c_char) -> P>(b"vosk_model_new")
                .map_err(err)?(path.as_ptr());
            if m.is_null() {
                return Err("Нет русской модели Vosk".into());
            }
            let r = lib
                .get::<unsafe extern "C" fn(P, f32) -> P>(b"vosk_recognizer_new")
                .map_err(err)?(m, 16000.);
            if r.is_null() {
                return Err("Ошибка Vosk".into());
            }
            Ok(Self { lib, m, r })
        }
    }
    fn read(&self, data: &[i16], end: bool) -> (String, bool) {
        unsafe {
            let done = !data.is_empty()
                && self
                    .lib
                    .get::<unsafe extern "C" fn(P, *const i16, i32) -> i32>(
                        b"vosk_recognizer_accept_waveform_s",
                    )
                    .unwrap()(self.r, data.as_ptr(), data.len() as i32)
                    > 0;
            let (f, k): (&[u8], &str) = if done {
                (b"vosk_recognizer_result", "text")
            } else if end {
                (b"vosk_recognizer_final_result", "text")
            } else {
                (b"vosk_recognizer_partial_result", "partial")
            };
            let result = self
                .lib
                .get::<unsafe extern "C" fn(P) -> *const c_char>(f)
                .unwrap()(self.r);
            let v: Value =
                serde_json::from_slice(CStr::from_ptr(result).to_bytes()).unwrap_or_default();
            (v[k].as_str().unwrap_or("").to_string(), done || end)
        }
    }
}
fn current(id: u64) -> bool {
    SESSION.load(SeqCst) == id && MIC.load(SeqCst) && !STOP.load(SeqCst)
}
// Mix only after comparing channels. Some USB devices expose an empty or inverted second channel.
#[derive(Default)]
struct Downsample {
    pos: u32,
    acc: f32,
    n: u32,
    last: f32,
    dc: f32,
}
impl Downsample {
    fn push(&mut self, v: f32, rate: u32, samples: &mut Vec<i16>) {
        let high = v - self.last + 0.994 * self.dc;
        self.last = v;
        self.dc = high;
        self.acc += high;
        self.n += 1;
        self.pos += 16000;
        if self.pos >= rate {
            let avg = self.acc / self.n as f32;
            self.acc = 0.;
            self.n = 0;
            while self.pos >= rate {
                self.pos -= rate;
                samples.push((avg * 32767.) as i16);
            }
        }
    }
}
fn downmix<T: Copy>(
    s: &[T],
    channels: usize,
    convert: impl Fn(T) -> f32,
    mut feed: impl FnMut(f32),
) {
    let mut energy = [0f32; 2];
    let mut cross = 0.;
    if channels > 1 {
        for frame in s.chunks_exact(channels) {
            let a = convert(frame[0]);
            let b = convert(frame[1]);
            energy[0] += a * a;
            energy[1] += b * b;
            cross += a * b;
        }
    }
    let strongest = usize::from(energy[1] > energy[0]);
    let mix = channels > 1
        && cross > 0.15 * (energy[0] * energy[1]).sqrt()
        && energy[1 - strongest] > energy[strongest] * 0.25;
    for f in s.chunks_exact(channels) {
        feed(if mix {
            0.5 * (convert(f[0]) + convert(f[1]))
        } else {
            convert(f[strongest])
        });
    }
}
fn audio(id: u64, tx: Sender<Vec<i16>>) -> R<cpal::Stream> {
    let d = cpal::default_host()
        .default_input_device()
        .ok_or("Микрофон не найден")?;
    let sc = d
        .default_input_config()
        .map_err(|_| "Проверьте доступ к микрофону")?;
    let c: cpal::StreamConfig = sc.clone().into();
    let channels = c.channels as usize;
    let mut dsp = Downsample::default();
    let mut samples = Vec::with_capacity(640);
    let rate = c.sample_rate.0;
    let mut push = move |v: f32| {
        if !current(id) {
            return;
        }
        dsp.push(v, rate, &mut samples);
        if samples.len() >= 512 {
            let _ = tx.try_send(std::mem::replace(&mut samples, Vec::with_capacity(512)));
        }
    };
    macro_rules! stream {
        ($ty:ty,$f:expr) => {
            d.build_input_stream(
                &c,
                move |s: &[$ty], _| {
                    downmix(s, channels, $f, &mut push);
                },
                move |_| {
                    if SESSION.load(SeqCst) == id {
                        MIC.store(false, SeqCst)
                    }
                },
                None,
            )
        };
    }
    let st = match sc.sample_format() {
        cpal::SampleFormat::F32 => stream!(f32, |s| s),
        cpal::SampleFormat::I16 => stream!(i16, |s| s as f32 / 32768.),
        cpal::SampleFormat::U16 => stream!(u16, |s| s as f32 / 32768. - 1.),
        _ => return Err("Неподдерживаемый микрофон".into()),
    }
    .map_err(|_| "Ошибка устройства записи")?;
    st.play().map_err(|_| "Микрофон недоступен")?;
    Ok(st)
}
fn pcm(data: &[i16]) -> Vec<u8> {
    data.iter().flat_map(|x| x.to_le_bytes()).collect()
}
fn whisper(c: &Config, data: &[i16]) -> R<String> {
    let b = pcm(data);
    let n = b.len() as u32;
    let model = if c.voice == 5 {
        "gpt-transcribe"
    } else {
        "whisper-1"
    };
    let mut body=format!("--AmberForm\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\n{model}\r\n--AmberForm\r\nContent-Disposition: form-data; name=\"language\"\r\n\r\nru\r\n--AmberForm\r\nContent-Disposition: form-data; name=\"file\"; filename=\"input.wav\"\r\nContent-Type: audio/wav\r\n\r\nRIFF").into_bytes();
    body.extend((n + 36).to_le_bytes());
    body.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\0\x7d\0\0\x02\0\x10\0data");
    body.extend(n.to_le_bytes());
    body.extend(b);
    body.extend(b"\r\n--AmberForm--\r\n");
    let v: Value = http()
        .post(&format!(
            "{}/audio/transcriptions",
            c.url.trim_end_matches('/')
        ))
        .set("Authorization", &format!("Bearer {}", c.key))
        .set("Content-Type", "multipart/form-data; boundary=AmberForm")
        .send_bytes(&body)
        .map_err(err)?
        .into_json()
        .map_err(|_| "Ошибка Whisper")?;
    Ok(v["text"].as_str().unwrap_or("").into())
}
type Socket = tungstenite::WebSocket<MaybeTlsStream<std::net::TcpStream>>;
fn live(c: &Config) -> R<Socket> {
    let google = c.voice == 2;
    let mut req=if google{"wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent"}else{"wss://api.openai.com/v1/realtime?intent=transcription"}.into_client_request().map_err(|_|"WebSocket")?;
    let (hdr, val) = if google {
        ("x-goog-api-key", c.key.clone())
    } else {
        ("Authorization", format!("Bearer {}", c.key))
    };
    req.headers_mut()
        .insert(hdr, val.parse().map_err(|_| "Ключ")?);
    let (mut ws, _) = tungstenite::connect(req).map_err(|_| "Нет соединения с Live API")?;
    if let MaybeTlsStream::NativeTls(t) = ws.get_mut() {
        let _ = t.get_ref().set_read_timeout(Some(Duration::from_secs(8)));
        let _ = t.get_ref().set_write_timeout(Some(Duration::from_secs(3)));
    }
    let setup = if google {
        json!({"setup":{"model":"models/gemini-live-1","generationConfig":{"responseModalities":["AUDIO"]},"inputAudioTranscription":{},"systemInstruction":{"parts":[{"text":"Listen for transcription only. Do not speak."}]}}})
    } else {
        json!({"type":"session.update","session":{"type":"transcription","audio":{"input":{"format":{"type":"audio/pcm","rate":24000},"transcription":{"model":"gpt-live-transcribe"},"turn_detection":null}}}})
    };
    send_ws(&mut ws, setup)?;
    loop {
        let m = ws.read().map_err(|_| "Live API не ответил")?;
        let v: Value = serde_json::from_slice(&m.into_data()).unwrap_or_default();
        if v.get("error").is_some() {
            return Err("Live API отклонил сессию".into());
        }
        if v.get("setupComplete").is_some() || v["type"] == "session.updated" {
            break;
        }
    }
    if let MaybeTlsStream::NativeTls(t) = ws.get_mut() {
        let _ = t.get_ref().set_read_timeout(Some(Duration::from_millis(2)));
    }
    Ok(ws)
}
fn send_ws(ws: &mut Socket, v: Value) -> R<()> {
    ws.send(Message::Text(v.to_string().into()))
        .map_err(|_| "Соединение Live потеряно".into())
}
fn dispatch(id: u64, tx: &Mail, t: String, done: bool) {
    if !t.trim().is_empty() {
        let _ = tx.send((id, Speech::Words(t.trim().into(), done)));
    }
}
fn recognize(
    held: bool,
    id: u64,
    c: &Config,
    tx: &Mail,
    rx: Receiver<Vec<i16>>,
    release: &std::sync::atomic::AtomicBool,
) -> R<()> {
    use crate::recognition::{decode, detector, engine};
    let vad = detector()?;
    if c.voice == 0 {
        engine()?;
    }
    if !current(id) {
        return Ok(());
    }
    let _ = tx.send((id, Speech::Ready));
    let mut active = false;
    let mut recorded = Vec::new();
    let mut next = 17_000;
    let mut any = false;
    let mut buffered = String::new();
    let mut previous = String::new();
    let mut total_samples = 0usize;
    while current(id) {
        let frame = rx
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| "Микрофон не передаёт звук")?;
        let b: Vec<_> = frame.iter().map(|&s| s as f32 / 32768.).collect();
        let rms = (b.iter().map(|s| s * s).sum::<f32>() / b.len() as f32).sqrt();
        LEVEL.store((rms * 1600.).min(100.) as u32, SeqCst);
        recorded.extend_from_slice(&b);
        total_samples += b.len();
        vad.accept_waveform(&b);
        if vad.detected() && !active {
            active = true;
            if current(id) && buffered.is_empty() {
                crate::platform::cancel();
                let _ = tx.send((id, Speech::Start));
            }
        }
        if !active && recorded.len() > 6656 {
            recorded.drain(..recorded.len() - 6656);
        }
        let end = release.load(SeqCst) && rx.is_empty();
        if end {
            vad.flush()
        }
        if !end
            && active
            && c.voice == 0
            && vad.is_empty()
            && buffered.is_empty()
            && recorded.len() >= next
            && recorded.len() < 128_000
            && rx.len() < 5
        {
            next = recorded.len() + if recorded.len() > 64000 { 22528 } else { 11776 };
            let partial = decode(&recorded)?;
            if previous != partial && current(id) {
                dispatch(id, tx, partial.clone(), false);
                previous = partial;
            }
        }
        while let Some(clip) = vad.front() {
            if !current(id) {
                return Ok(());
            }
            // Keep the soft initial consonants that precede the VAD start.
            let origin = total_samples.saturating_sub(recorded.len());
            let start = (clip.start().max(0) as usize).saturating_sub(origin + 4000);
            let stop = (clip.start().max(0) as usize + clip.n() as usize + 800)
                .saturating_sub(origin)
                .min(recorded.len());
            let speech = if stop.saturating_sub(start) >= clip.n() as usize {
                &recorded[start..stop]
            } else {
                clip.samples()
            };
            let result = if c.voice == 0 {
                decode(speech)?
            } else {
                let pcm: Vec<_> = speech.iter().map(|s| (s * 32767.) as i16).collect();
                whisper(c, &pcm)?
            };
            if !result.trim().is_empty() && current(id) {
                if held {
                    if !buffered.is_empty() {
                        buffered.push(' ')
                    }
                    buffered.push_str(&result);
                    if !end {
                        dispatch(id, tx, buffered.clone(), false)
                    }
                } else {
                    dispatch(id, tx, result, true);
                }
                any = true
            }
            vad.pop();
            active = false;
            previous.clear();
            next = 17000;
            recorded.clear();
        }
        if end {
            if held && !buffered.is_empty() && current(id) {
                dispatch(id, tx, buffered, true)
            }
            if !any {
                return Err("Не расслышал. Удерживайте F8 до конца фразы".into());
            }
            break;
        }
    }
    Ok(())
}

fn run(
    held: bool,
    id: u64,
    c: Config,
    tx: &Mail,
    rx: Receiver<Vec<i16>>,
    release: &std::sync::atomic::AtomicBool,
) -> R<()> {
    if c.voice == 0 || c.voice == 5 {
        return recognize(held, id, &c, tx, rx, release);
    }
    let local = if c.voice == 4 {
        Some(Vosk::load(
            std::env::current_exe().unwrap().parent().unwrap().into(),
        )?)
    } else {
        None
    };
    let mut ws = if matches!(c.voice, 1 | 2) {
        Some(live(&c)?)
    } else {
        None
    };
    if !current(id) {
        return Ok(());
    }
    let _ = tx.send((id, Speech::Ready));
    let mut buf = vec![];
    let mut text = String::new();
    let mut quiet = 0;
    let mut active = false;
    let mut loud = 0;
    let mut count = 0;
    let mut finish = 0;
    let mut silence = 0usize;
    while current(id) {
        let b = match rx.recv_timeout(Duration::from_millis(120)) {
            Ok(b) => b,
            Err(_) => {
                silence += 1;
                if silence > 20 {
                    return Err("Нет данных микрофона".into());
                }
                continue;
            }
        };
        silence = 0;
        let rms =
            (b.iter().map(|&v| (v as f32 / 32768.).powi(2)).sum::<f32>() / b.len() as f32).sqrt();
        LEVEL.store((rms * 1200.).min(100.) as u32, SeqCst);
        if rms > 0.009 {
            loud += 1;
            quiet = 0
        } else {
            quiet += 1;
            loud = 0
        }
        if loud >= 2 && !active {
            active = true;
            count = 0;
            if current(id) {
                crate::platform::cancel();
                let _ = tx.send((id, Speech::Start));
            }
        }
        count += 1;
        // Drain the backlog recorded during model loading before finalizing a short push-to-talk.
        let up = release.load(SeqCst) && rx.is_empty();
        let end = (active && (quiet >= 16 || count >= 750)) || up;
        if let Some(v) = &local {
            let (s, done) = v.read(&b, end);
            if done || s != text {
                dispatch(id, tx, s.clone(), done);
                text = if done { String::new() } else { s }
            }
        } else if let Some(sock) = &mut ws {
            let g = c.voice == 2;
            if finish == 0 && current(id) {
                let msg = if g {
                    json!({"realtimeInput":{"audio":{"mimeType":"audio/pcm;rate=16000","data":B64.encode(pcm(&b))}}})
                } else {
                    let mut hi = Vec::new();
                    for pair in b.chunks_exact(2) {
                        hi.extend([
                            pair[0],
                            ((pair[0] as i32 + pair[1] as i32) / 2) as i16,
                            pair[1],
                        ])
                    }
                    json!({"type":"input_audio_buffer.append","audio":B64.encode(pcm(&hi))})
                };
                send_ws(sock, msg)?;
                if end {
                    send_ws(
                        sock,
                        if g {
                            json!({"realtimeInput":{"audioStreamEnd":true}})
                        } else {
                            json!({"type":"input_audio_buffer.commit"})
                        },
                    )?;
                    if up {
                        finish = 1
                    }
                }
            }
            for _ in 0..15 {
                let m = match sock.read() {
                    Ok(m) => m,
                    Err(tungstenite::Error::Io(e))
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) =>
                    {
                        break
                    }
                    _ => return Err("Live API отключён".into()),
                };
                let v: Value = serde_json::from_slice(&m.into_data()).unwrap_or_default();
                if v.get("error").is_some() {
                    return Err("Ошибка распознавания Live".into());
                }
                let sv = &v["serverContent"];
                let kind = v["type"].as_str().unwrap_or("");
                let delta = if g {
                    sv["inputTranscription"]["text"].as_str()
                } else if kind.ends_with("input_audio_transcription.delta") {
                    v["delta"].as_str()
                } else {
                    None
                };
                if let Some(d) = delta {
                    text.push_str(d);
                    dispatch(id, tx, text.clone(), false)
                }
                if sv["turnComplete"] == true
                    || sv["inputTranscription"]["finished"] == true
                    || kind.ends_with("input_audio_transcription.completed")
                {
                    let s = v["transcript"].as_str().unwrap_or(&text).to_owned();
                    dispatch(id, tx, s, true);
                    text.clear();
                    if up {
                        return Ok(());
                    }
                }
            }
            if finish > 0 {
                finish += 1;
                if finish >= 125 {
                    dispatch(id, tx, text, true);
                    return Ok(());
                }
            }
        } else {
            buf.extend_from_slice(&b);
            if !active && buf.len() > 4800 {
                buf.drain(..640);
            }
            if end && active {
                let clip = std::mem::take(&mut buf);
                if current(id) {
                    dispatch(id, tx, whisper(&c, &clip)?, true)
                }
            }
        }
        if end {
            active = false;
            count = 0;
            if up && ws.is_none() {
                break;
            }
        }
    }
    Ok(())
}
pub static RELEASE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn start(c: Config, tx: Mail, held: bool) {
    let id = SESSION.fetch_add(1, SeqCst) + 1;
    MIC.store(true, SeqCst);
    RELEASE.store(false, SeqCst);
    thread::spawn(move || {
        let (send, recv) = bounded(400);
        let (ready, wait) = bounded(1);
        thread::spawn(move || match audio(id, send) {
            Ok(_stream) => {
                let _ = ready.send(Ok(()));
                while current(id) {
                    thread::sleep(Duration::from_millis(10));
                }
            }
            Err(e) => {
                let _ = ready.send(Err(e));
            }
        });
        let result = wait
            .recv()
            .unwrap_or_else(|_| Err("Устройство записи недоступно".into()))
            .and_then(|_| run(held, id, c, &tx, recv, &RELEASE));
        if SESSION.load(SeqCst) == id {
            if let Err(e) = result {
                let _ = tx.send((id, Speech::Error(e)));
            }
            MIC.store(false, SeqCst);
            LEVEL.store(0, SeqCst)
        }
    });
}
pub fn stop() {
    SESSION.fetch_add(1, SeqCst);
    MIC.store(false, SeqCst);
    LEVEL.store(0, SeqCst)
}
pub fn probe(path: &str) -> R<String> {
    let v = Vosk::load(std::env::current_exe().unwrap().parent().unwrap().into())?;
    let b = std::fs::read(path).map_err(|e| e.to_string())?;
    let data = b
        .chunks_exact(2)
        .map(|p| i16::from_le_bytes([p[0], p[1]]))
        .collect::<Vec<_>>();
    let mut out = String::new();
    let mut prev = String::new();
    for (i, b) in data.chunks(640).enumerate() {
        let (s, done) = v.read(b, false);
        if s != prev && !s.is_empty() {
            out += &format!("{}ms {s} final={done}\n", 40 * i);
            prev = s
        }
    }
    Ok(out + &v.read(&[], true).0)
}

#[cfg(test)]
pub fn fixture(name: &str, stream: bool) -> Vec<Speech> {
    let input = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/audio")
            .join(name),
    )
    .unwrap();
    let mut samples = Vec::new();
    let mut dsp = Downsample::default();
    let frames: Vec<_> = input
        .chunks_exact(2)
        .flat_map(|b| {
            let x = i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.;
            [0., x, 0., x, 0., x]
        })
        .collect();
    downmix(&frames, 2, |x| x, |v| dsp.push(v, 48000, &mut samples));
    samples.extend(vec![0; 12800]);
    let (tx, rx) = bounded(2048);
    let (mail, events) = crossbeam_channel::unbounded();
    let id = SESSION.fetch_add(1, SeqCst) + 1;
    MIC.store(true, SeqCst);
    let release = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let sent = release.clone();
    let batch = move || {
        let n = samples.len().div_ceil(512);
        for (i, b) in samples.chunks(512).enumerate() {
            if i + 1 == n {
                sent.store(true, SeqCst)
            }
            tx.send(b.to_vec()).unwrap();
            if stream {
                thread::sleep(Duration::from_millis(32))
            }
        }
    };
    if stream {
        thread::spawn(batch);
    } else {
        batch();
    }
    recognize(true, id, &Config::default(), &mail, rx, &release).unwrap();
    MIC.store(false, SeqCst);
    events.try_iter().map(|(_, e)| e).collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stereo() {
        for b in [[0., 0.4], [0.4, 0.], [0.4, -0.4], [0.4, 0.4]] {
            let mut value = 0.;
            downmix(&b, 2, |x| x, |x| value = x);
            assert_eq!(value, 0.4);
        }
    }
    #[test]
    #[ignore]
    fn mic_frames() {
        let id = SESSION.fetch_add(1, SeqCst) + 1;
        MIC.store(true, SeqCst);
        let (tx, rx) = bounded(24);
        let stream = audio(id, tx).unwrap();
        for _ in 0..10 {
            assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap().len(), 512);
        }
        drop(stream);
        stop()
    }
    #[test]
    #[ignore]
    fn multi_sentence() {
        let events = fixture("task.raw", false);
        println!("{events:?}");
        let mut final_text = events.iter().filter_map(|e| {
            if let Speech::Words(s, true) = e {
                Some(s)
            } else {
                None
            }
        });
        let full = final_text.next().unwrap();
        assert!(final_text.next().is_none());
        let a = direct(&spoken(full)).unwrap();
        println!("Payload {}", a.text);
        assert!(a.text.to_lowercase().starts_with("переделай"));
        assert!(a.text.to_lowercase().contains("сразу"))
    }
    #[test]
    #[ignore]
    fn sentence_suite() {
        let expected = [
            "open_app",
            "annotate",
            "chain",
            "type_text",
            "scroll",
            "open_app",
            "youtube_search",
            "стоп",
            "open_app",
            "chain",
        ];
        for (i, want) in expected.iter().enumerate() {
            let events = fixture(&format!("t{}.raw", i + 1), false);
            let transcript = events
                .iter()
                .find_map(|e| {
                    if let Speech::Words(s, true) = e {
                        Some(s)
                    } else {
                        None
                    }
                })
                .unwrap();
            let sentence = spoken(transcript);
            let action = if split_open(&sentence).is_some() {
                "chain".to_owned()
            } else if let Some(a) = direct(&sentence) {
                a.action
            } else {
                sentence.clone()
            };
            println!("{transcript} => {action}");
            assert_eq!(&action, want)
        }
    }
}
