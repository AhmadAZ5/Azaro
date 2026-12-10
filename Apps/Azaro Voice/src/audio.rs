//! Microphone capture. The stream only exists while recording, so the mic is closed otherwise.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};

use crate::stt::{RATE, rms};

/// Longer recordings are cut, so a stuck key cannot eat the RAM
pub const MAX_SECONDS: usize = 600;

/// The mic runs on its own thread: opening it takes a quarter of a second, and blocking the
/// window for that long made a quick tap of the talk key look like a hold
pub struct Recorder {
    stop: Sender<()>,
    thread: JoinHandle<()>,
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    samples: Arc<Mutex<Vec<f32>>>,
    /// Zero until the mic is open
    rate: AtomicU32,
    error: Mutex<Option<String>>,
}

pub fn mic_names() -> Vec<String> {
    cpal::default_host()
        .input_devices()
        .into_iter()
        .flatten()
        .filter_map(|d| Some(d.description().ok()?.name().to_string()))
        .collect()
}

impl Recorder {
    /// Returns at once, a mic that cannot be opened shows up in `error`
    pub fn start(mic: &str) -> Recorder {
        Recorder::open_on_thread(mic, false)
    }

    /// Records what the computer is playing, which on a call is everyone else
    pub fn loopback() -> Recorder {
        Recorder::open_on_thread("", true)
    }

    fn open_on_thread(mic: &str, playback: bool) -> Recorder {
        let shared = Arc::new(Shared::default());
        let (stop, stopped) = channel();
        let (mic, out) = (mic.to_string(), shared.clone());
        let thread = std::thread::spawn(move || match open(&mic, playback, out.samples.clone()) {
            Ok((stream, rate)) => {
                out.rate.store(rate, Ordering::Release);
                // The stream records for as long as it is alive
                let _ = stopped.recv();
                drop(stream);
            }
            Err(e) => *out.error.lock().unwrap_or_else(|e| e.into_inner()) = Some(e),
        });
        Recorder { stop, thread, shared }
    }

    pub fn error(&self) -> Option<String> {
        self.shared.error.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Loudness of the last 50 ms, for the bar animation
    pub fn level(&self) -> f32 {
        let window = self.shared.rate.load(Ordering::Acquire) as usize / 20;
        let s = self.shared.samples.lock().unwrap_or_else(|e| e.into_inner());
        rms(&s[s.len().saturating_sub(window)..])
    }

    /// Takes what was recorded since the last call, as 16 kHz mono
    pub fn drain(&self) -> Vec<f32> {
        let rate = self.shared.rate.load(Ordering::Acquire);
        let s = std::mem::take(&mut *self.shared.samples.lock().unwrap_or_else(|e| e.into_inner()));
        resample(&s, rate, RATE)
    }

    /// Closes the mic and returns 16 kHz mono
    pub fn stop(self) -> Vec<f32> {
        let _ = self.stop.send(());
        let _ = self.thread.join();
        let rate = self.shared.rate.load(Ordering::Acquire);
        let s = std::mem::take(&mut *self.shared.samples.lock().unwrap_or_else(|e| e.into_inner()));
        resample(&s, rate, RATE)
    }
}

/// An empty or unplugged `mic` falls back to the system default
fn open(mic: &str, playback: bool, samples: Arc<Mutex<Vec<f32>>>) -> Result<(cpal::Stream, u32), String> {
    let host = cpal::default_host();
    let chosen = if playback {
        // WASAPI records an output device when asked for an input stream on it
        Some(host.default_output_device().ok_or("No speakers found")?)
    } else if mic.is_empty() {
        None
    } else {
        host.input_devices().ok().and_then(|mut all| all.find(|d| d.description().is_ok_and(|i| i.name() == mic)))
    };
    let device = chosen.or_else(|| host.default_input_device()).ok_or("No microphone found")?;
    let config = if playback { device.default_output_config() } else { device.default_input_config() };
    let config = config.map_err(|e| format!("Sound device: {e}"))?;
    let rate = config.sample_rate();
    let channels = config.channels() as usize;
    let format = config.sample_format();
    let config = config.config();
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, config, channels, rate, samples),
        SampleFormat::I16 => build::<i16>(&device, config, channels, rate, samples),
        SampleFormat::I32 => build::<i32>(&device, config, channels, rate, samples),
        SampleFormat::U16 => build::<u16>(&device, config, channels, rate, samples),
        other => Err(format!("Unsupported microphone format: {other}")),
    }?;
    stream.play().map_err(|e| format!("Microphone: {e}"))?;
    Ok((stream, rate))
}

fn build<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    channels: usize,
    rate: u32,
    out: Arc<Mutex<Vec<f32>>>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let max = rate as usize * MAX_SECONDS;
    device
        .build_input_stream(
            config,
            move |data: &[T], _: &_| {
                let mut buf = out.lock().unwrap_or_else(|e| e.into_inner());
                for frame in data.chunks(channels.max(1)) {
                    if buf.len() >= max {
                        break;
                    }
                    let sum: f32 = frame.iter().map(|s| f32::from_sample(*s)).sum();
                    buf.push(sum / frame.len() as f32);
                }
            },
            |e| eprintln!("Microphone: {e}"),
            None,
        )
        .map_err(|e| format!("Cannot open the microphone: {e}"))
}

/// Averages each output window when going down (a cheap low pass), interpolates when going up
pub fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() || from == 0 {
        return input.to_vec();
    }
    let step = from as f64 / to as f64;
    let len = (input.len() as f64 / step) as usize;
    (0..len)
        .map(|i| {
            let pos = i as f64 * step;
            let a = pos as usize;
            if step > 1.0 {
                let b = ((pos + step) as usize).clamp(a + 1, input.len());
                input[a..b].iter().sum::<f32>() / (b - a) as f32
            } else {
                let t = (pos - a as f64) as f32;
                let next = input[(a + 1).min(input.len() - 1)];
                input[a] + (next - input[a]) * t
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resample_keeps_length_ratio_and_level() {
        let one_second = vec![0.5f32; 48_000];
        let out = resample(&one_second, 48_000, 16_000);
        assert_eq!(out.len(), 16_000);
        assert!(out.iter().all(|s| (s - 0.5).abs() < 1e-6));
        assert_eq!(resample(&vec![0.1; 44_100], 44_100, 16_000).len(), 16_000);
        assert_eq!(resample(&vec![0.1; 8_000], 8_000, 16_000).len(), 16_000);
    }
}

#[cfg(test)]
mod start_tests {
    /// Opens the real microphone: `cargo test --release start_does_not_block -- --ignored`
    #[test]
    #[ignore]
    fn start_does_not_block() {
        let t = std::time::Instant::now();
        let r = super::Recorder::start("");
        assert!(t.elapsed() < std::time::Duration::from_millis(50), "{:?}", t.elapsed());
        std::thread::sleep(std::time::Duration::from_secs(1));
        assert_eq!(r.error(), None);
        assert!(r.stop().len() > 8_000);
    }
}

#[cfg(test)]
mod loopback_tests {
    /// Opens the speakers for recording: `cargo test --release loopback_opens -- --ignored`
    #[test]
    #[ignore]
    fn loopback_opens() {
        let r = super::Recorder::loopback();
        std::thread::sleep(std::time::Duration::from_secs(1));
        assert_eq!(r.error(), None);
        println!("loopback samples {}", r.stop().len());
    }
}
