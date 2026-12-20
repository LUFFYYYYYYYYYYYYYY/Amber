use crate::model::R;
use sherpa_onnx::{
    OfflineRecognizer, OfflineRecognizerConfig, OfflineTransducerModelConfig, VadModelConfig,
    VoiceActivityDetector,
};
use std::sync::OnceLock;
fn asset(s: &str) -> R<String> {
    #[cfg(test)]
    {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("gigaam")
            .join(s);
        if path.exists() {
            return Ok(path.to_string_lossy().to_string());
        }
    }
    let path = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .parent()
        .unwrap()
        .join("gigaam")
        .join(s);
    if !path.is_file() {
        return Err(format!("Нет файла gigaam\\{s}"));
    }
    Ok(path.to_string_lossy().to_string())
}
pub fn engine() -> R<&'static OfflineRecognizer> {
    static ENGINE: OnceLock<R<OfflineRecognizer>> = OnceLock::new();
    ENGINE
        .get_or_init(|| {
            let mut c = OfflineRecognizerConfig::default();
            c.feat_config.feature_dim = 64;
            c.model_config.transducer = OfflineTransducerModelConfig {
                encoder: Some(asset("encoder.int8.onnx")?),
                decoder: Some(asset("decoder.onnx")?),
                joiner: Some(asset("joiner.onnx")?),
            };
            c.model_config.tokens = Some(asset("tokens.txt")?);
            c.model_config.model_type = Some("nemo_transducer".into());
            c.model_config.num_threads = 4;
            c.model_config.provider = Some("cpu".into());
            c.decoding_method = Some("greedy_search".into());
            OfflineRecognizer::create(&c).ok_or("Не удалось загрузить GigaAM v4".into())
        })
        .as_ref()
        .map_err(Clone::clone)
}
pub fn detector() -> R<VoiceActivityDetector> {
    let mut c = VadModelConfig::default();
    c.silero_vad.model = Some(asset("silero_vad.onnx")?);
    c.silero_vad.window_size = 512;
    c.silero_vad.min_speech_duration = 0.105;
    c.silero_vad.min_silence_duration = 0.52;
    c.silero_vad.max_speech_duration = 19.;
    c.silero_vad.threshold = 0.44;
    c.sample_rate = 16000;
    c.num_threads = 1;
    c.provider = Some("cpu".into());
    VoiceActivityDetector::create(&c, 30.).ok_or("Ошибка Silero VAD".into())
}
pub fn decode(samples: &[f32]) -> R<String> {
    if samples.len() < 2000 {
        return Ok(String::new());
    }
    let model = engine()?;
    let stream = model.create_stream();
    let peak = samples.iter().fold(0.0f32, |p, s| p.max(s.abs()));
    let gain = (0.8 / peak.max(0.01)).clamp(0.85, 10.);
    let mut audio = Vec::with_capacity(samples.len() + 4000);
    audio.extend(samples.iter().map(|x| x * gain));
    audio.resize(samples.len() + 2400, 0.);
    stream.accept_waveform(16000, &audio);
    model.decode(&stream);
    let t = stream.get_result().ok_or("GigaAM не вернул текст")?.text;
    Ok(t.trim().to_owned())
}
pub fn probe(path: &str) -> R<String> {
    let file = std::fs::read(path).map_err(|e| e.to_string())?;
    let start = std::time::Instant::now();
    engine()?;
    let vad = detector()?;
    let cold = start.elapsed().as_millis();
    let samples: Vec<_> = file
        .chunks_exact(2)
        .map(|p| i16::from_le_bytes([p[0], p[1]]) as f32 / 32768.)
        .collect();
    let mut log = format!("load {cold}ms\n");
    for block in samples.chunks(512) {
        vad.accept_waveform(block)
    }
    vad.flush();
    while let Some(clip) = vad.front() {
        let t = std::time::Instant::now();
        let s = decode(clip.samples())?;
        log += &format!("{}ms -> {}ms {s}\n", clip.n() / 16, t.elapsed().as_millis());
        vad.pop()
    }
    Ok(log)
}
