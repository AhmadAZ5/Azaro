//! Speech to text: Whisper (whisper.cpp) on the GPU through Vulkan.

use std::path::Path;

use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState};

pub const RATE: u32 = 16_000;

/// Whisper copies the style of its prompt, so this shows Jordanian speech with English words left in English
const JORDANIAN: &str = "هلأ بدي أعمل build للـ app، وبعدين بشوف شو صار. مش هيك؟ إشي منيح كتير.";

pub struct Engine {
    state: WhisperState,
}

impl Engine {
    pub fn load(model: &Path) -> Result<Engine, String> {
        if !model.is_file() {
            return Err(format!("Model not found: {}", model.display()));
        }
        let mut cp = WhisperContextParameters::default();
        cp.gpu_device(best_gpu()).flash_attn(true);
        let ctx = WhisperContext::new_with_params(model, cp)
            .map_err(|e| format!("Cannot load the model: {e}"))?;
        // The state keeps the context alive
        let state = ctx.create_state().map_err(|e| format!("Cannot start Whisper: {e}"))?;
        Ok(Engine { state })
    }

    /// Runs one second of silence, so the shaders are ready before the first real sentence
    pub fn warm_up(&mut self) {
        let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        p.set_print_progress(false);
        p.set_print_timestamps(false);
        // A failure here shows up again, with a message, on the real run
        let _ = self.state.full(p, &vec![0.0; RATE as usize * 11 / 10]);
    }

    /// `audio` is 16 kHz mono. `lang` is "auto", "en" or "ar". `prompt` lists words to expect.
    pub fn transcribe(&mut self, audio: &[f32], lang: &str, prompt: &str) -> Result<String, String> {
        // Whisper invents words when given silence or a tap on the key
        if audio.len() < RATE as usize * 3 / 10 || rms(audio) < 0.002 {
            return Ok(String::new());
        }
        // Whisper wants at least one second
        let mut padded = audio.to_vec();
        padded.resize(padded.len().max(RATE as usize * 11 / 10), 0.0);

        let lang = if lang == "auto" { self.arabic_or_english(&padded)? } else { lang };
        let prompt = if lang == "ar" { format!("{JORDANIAN} {prompt}") } else { prompt.to_string() };

        let mut p = FullParams::new(SamplingStrategy::BeamSearch { beam_size: 5, patience: -1.0 });
        p.set_language(Some(lang));
        if !prompt.is_empty() {
            p.set_initial_prompt(&prompt);
        }
        p.set_translate(false);
        p.set_no_context(true);
        p.set_suppress_blank(true);
        p.set_suppress_nst(true);
        p.set_print_special(false);
        p.set_print_progress(false);
        p.set_print_realtime(false);
        p.set_print_timestamps(false);
        self.state.full(p, &padded).map_err(|e| format!("Transcription failed: {e}"))?;

        let mut text = String::new();
        for segment in self.state.as_iter() {
            text.push_str(&segment.to_str_lossy().map_err(|e| e.to_string())?);
        }
        Ok(text.trim().to_string())
    }

    /// Left to itself Whisper can hear Jordanian as Persian, Urdu or Hebrew. Only these two are spoken here
    fn arabic_or_english(&mut self, audio: &[f32]) -> Result<&'static str, String> {
        let fail = |e| format!("Cannot tell the language: {e}");
        self.state.pcm_to_mel(audio, 4).map_err(fail)?;
        let (_, odds) = self.state.lang_detect(0, 4).map_err(fail)?;
        Ok(likelier(&odds))
    }
}

/// Whisper takes the first GPU by default, which on a laptop is often the slow built in one
fn best_gpu() -> i32 {
    let gpus = whisper_rs::vulkan::list_devices();
    ["NVIDIA", "Radeon RX", "Arc"]
        .iter()
        .find_map(|n| gpus.iter().find(|g| g.name.contains(n)))
        .map_or(0, |g| g.id)
}

fn likelier(odds: &[f32]) -> &'static str {
    let of = |lang: &str| whisper_rs::get_lang_id(lang).and_then(|id| odds.get(id as usize)).copied().unwrap_or(0.0);
    if of("ar") > of("en") { "ar" } else { "en" }
}

pub fn rms(audio: &[f32]) -> f32 {
    if audio.is_empty() {
        return 0.0;
    }
    (audio.iter().map(|s| s * s).sum::<f32>() / audio.len() as f32).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_only_ever_means_arabic_or_english() {
        let mut odds = vec![0.0; 120];
        let id = |l| whisper_rs::get_lang_id(l).unwrap() as usize;
        odds[id("fa")] = 0.9;
        odds[id("ar")] = 0.06;
        odds[id("en")] = 0.01;
        assert_eq!(likelier(&odds), "ar");
        odds[id("en")] = 0.5;
        assert_eq!(likelier(&odds), "en");
    }

    /// Needs a model and a 16 kHz mono 16 bit wav: set VOICE_MODEL and VOICE_WAV
    #[test]
    #[ignore]
    fn a_real_model_writes_what_it_hears() {
        let mut e = Engine::load(Path::new(&std::env::var("VOICE_MODEL").unwrap())).unwrap();
        e.warm_up();
        let wav = std::fs::read(std::env::var("VOICE_WAV").unwrap()).unwrap();
        let audio: Vec<f32> = wav[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
        let at = std::time::Instant::now();
        let said = e.transcribe(&audio, "auto", "").unwrap();
        println!("{:.1}s of audio in {:.1}s: {said}", audio.len() as f32 / RATE as f32, at.elapsed().as_secs_f32());
        assert!(!said.is_empty());
    }

    #[test]
    fn silence_has_no_loudness() {
        assert_eq!(rms(&[]), 0.0);
        assert_eq!(rms(&[0.0; 100]), 0.0);
    }

    /// Needs the model and a 16 kHz mono 16 bit wav:
    /// `VOICE_MODEL=... VOICE_WAV=... cargo test --release -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn transcribes_a_wav() {
        let model = std::env::var("VOICE_MODEL").expect("VOICE_MODEL");
        let bytes = std::fs::read(std::env::var("VOICE_WAV").expect("VOICE_WAV")).unwrap();
        let audio: Vec<f32> = bytes[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
        let t = std::time::Instant::now();
        let mut engine = Engine::load(model.as_ref()).unwrap();
        engine.warm_up();
        println!("load and warm up {:?}", t.elapsed());
        let t = std::time::Instant::now();
        let text = engine.transcribe(&audio, "auto", "Azaro, Zwake, TripleA").unwrap();
        println!("{:?} {text}", t.elapsed());
        assert!(!text.is_empty());
        assert_eq!(engine.transcribe(&vec![0.0; RATE as usize], "auto", "").unwrap(), "");
    }
}
