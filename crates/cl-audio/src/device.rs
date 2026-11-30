//! cpal output device (feature `output`, needs `alsa-lib-devel` to build).
//!
//! cpal streams are not `Send`, so the stream lives on a dedicated thread that
//! builds it, starts it and parks until the device is dropped. The data
//! callback only calls [`RingConsumer::fill`] (ADR-0011: no allocation, locks
//! or syscalls); channel/format adaptation uses a scratch buffer allocated once
//! up front.

use crate::output::{AudioClock, OutputDevice, RingProducer, ring};
use crate::{CHANNELS, RATE};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

/// Largest device period we prepare scratch space for (frames).
const MAX_PERIOD: usize = 16_384;

#[derive(Debug, thiserror::Error)]
pub enum DeviceError {
    #[error("no output device{}", .0.as_deref().map_or_default(|n| format!(" named {n:?}")))]
    NotFound(Option<String>),
    #[error("audio device error: {0}")]
    Cpal(String),
    #[error("audio thread failed to start")]
    Thread,
}

/// A running cpal output stream.
#[derive(Debug)]
pub struct CpalDevice {
    name: String,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl OutputDevice for CpalDevice {
    fn name(&self) -> String {
        self.name.clone()
    }
}

fn find_device(host: &cpal::Host, name: Option<&str>) -> Option<cpal::Device> {
    match name {
        Some(n) => host
            .output_devices()
            .ok()?
            .find(|d| d.description().is_ok_and(|desc| desc.name() == n))
            .or_else(|| host.default_output_device()),
        None => host.default_output_device(),
    }
}

/// Names of the available output devices.
pub fn output_device_names() -> Vec<String> {
    let host = cpal::default_host();
    host.output_devices()
        .map_or_default(|it| it.filter_map(|d| d.description().ok().map(|desc| desc.name().to_owned())).collect())
}

/// Names of the available input devices.
pub fn input_device_names() -> Vec<String> {
    let host = cpal::default_host();
    host.input_devices()
        .map_or_default(|it| it.filter_map(|d| d.description().ok().map(|desc| desc.name().to_owned())).collect())
}

/// Opens an input stream on a dedicated thread, appending stereo f32 samples
/// into `out` and updating `peak_bits` until `stop` is raised.
pub fn start_input(
    name: Option<&str>,
    out: Arc<std::sync::Mutex<Vec<f32>>>,
    peak_bits: Arc<std::sync::atomic::AtomicU32>,
    stop: Arc<AtomicBool>,
) -> Result<(u32, std::thread::JoinHandle<()>), DeviceError> {
    let (tx, rx) = mpsc::channel::<Result<u32, DeviceError>>();
    let name = name.map(str::to_owned);
    let handle = std::thread::Builder::new()
        .name("audio-in".into())
        .spawn(move || {
            let host = cpal::default_host();
            let device = match name.as_deref() {
                Some(n) => host
                    .input_devices()
                    .ok()
                    .and_then(|mut it| it.find(|d| d.description().is_ok_and(|desc| desc.name() == n)))
                    .or_else(|| host.default_input_device()),
                None => host.default_input_device(),
            };
            let Some(device) = device else {
                let _ = tx.send(Err(DeviceError::NotFound(name)));
                return;
            };
            let Ok(def) = device.default_input_config() else {
                let _ = tx.send(Err(DeviceError::Cpal("no default input config".into())));
                return;
            };
            let rate = def.sample_rate();
            let ch = usize::from(def.channels()).max(1);
            let config = cpal::StreamConfig {
                channels: def.channels(),
                sample_rate: rate,
                buffer_size: cpal::BufferSize::Default,
            };
            let out2 = out.clone();
            let peak2 = peak_bits.clone();
            let data = move |input: &[f32], _: &cpal::InputCallbackInfo| {
                let mut peak = 0.0f32;
                if let Ok(mut buf) = out2.lock() {
                    for frame in input.chunks(ch) {
                        let l = frame[0];
                        let r = if ch >= 2 { frame[1] } else { l };
                        peak = peak.max(l.abs()).max(r.abs());
                        buf.push(l);
                        buf.push(r);
                    }
                }
                peak2.store(peak.to_bits(), Ordering::Relaxed);
            };
            let err = |e: cpal::Error| tracing::warn!(%e, "audio input error");
            let stream = match device.build_input_stream::<f32, _, _>(config, data, err, Some(Duration::from_secs(2))) {
                Ok(s) => s,
                Err(e) => {
                    let _ = tx.send(Err(DeviceError::Cpal(e.to_string())));
                    return;
                }
            };
            if let Err(e) = stream.play() {
                let _ = tx.send(Err(DeviceError::Cpal(e.to_string())));
                return;
            }
            let _ = tx.send(Ok(rate));
            while !stop.load(Ordering::Relaxed) {
                std::thread::park_timeout(Duration::from_millis(100));
            }
            drop(stream);
        })
        .map_err(|_| DeviceError::Thread)?;
    match rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(rate)) => Ok((rate, handle)),
        Ok(Err(e)) => {
            let _ = handle.join();
            Err(e)
        }
        Err(_) => Err(DeviceError::Thread),
    }
}

/// Builds the stream on the current thread, creating its ring.
fn build(
    ring_ms: u32,
    name: Option<&str>,
) -> Result<(cpal::Stream, String, RingProducer, Arc<AudioClock>), DeviceError> {
    let host = cpal::default_host();
    let device = find_device(&host, name).ok_or_else(|| DeviceError::NotFound(name.map(str::to_owned)))?;
    let dev_name = device.description().map_or_else(|_| "Default output".into(), |d| d.name().to_owned());
    let channels = device.default_output_config().map_or(CHANNELS as u16, |c| c.channels()).max(1);
    let config = cpal::StreamConfig { channels, sample_rate: RATE, buffer_size: cpal::BufferSize::Default };
    let (producer, mut consumer, clock) = ring(ring_ms);
    let cb_clock = clock.clone();
    let mut scratch = vec![0.0f32; MAX_PERIOD * CHANNELS];
    let dev_ch = usize::from(channels);
    let data = move |out: &mut [f32], info: &cpal::OutputCallbackInfo| {
        let ts = info.timestamp();
        if let Some(lat) = ts.playback.checked_duration_since(ts.callback) {
            cb_clock.set_latency_us(lat.as_micros().min(u128::from(u64::MAX)) as u64);
        }
        if dev_ch == CHANNELS {
            consumer.fill(out);
            return;
        }
        // Adapt stereo to the device layout without allocating.
        let frames = (out.len() / dev_ch).min(MAX_PERIOD);
        let buf = &mut scratch[..frames * CHANNELS];
        consumer.fill(buf);
        for (f, frame) in out.chunks_mut(dev_ch).take(frames).enumerate() {
            let (l, r) = (buf[f * 2], buf[f * 2 + 1]);
            if let [only] = frame {
                *only = f32::midpoint(l, r);
            } else {
                frame[0] = l;
                frame[1] = r;
                frame[2..].fill(0.0);
            }
        }
    };
    let err = |e: cpal::Error| tracing::warn!(%e, "audio stream error");
    let stream = device
        .build_output_stream::<f32, _, _>(config, data, err, Some(Duration::from_secs(2)))
        .map_err(|e| DeviceError::Cpal(e.to_string()))?;
    Ok((stream, dev_name, producer, clock))
}

type Started = (String, RingProducer, Arc<AudioClock>);

impl CpalDevice {
    /// Opens the device on a dedicated thread (cpal streams are not `Send`).
    pub fn start(ring_ms: u32, name: Option<&str>) -> Result<(Self, RingProducer, Arc<AudioClock>), DeviceError> {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel::<Result<Started, DeviceError>>();
        let name = name.map(str::to_owned);
        let s2 = stop.clone();
        let handle = std::thread::Builder::new()
            .name("audio-out".into())
            .spawn(move || {
                let stream = match build(ring_ms, name.as_deref()) {
                    Ok((stream, n, producer, clock)) => match stream.play() {
                        Ok(()) => {
                            let _ = tx.send(Ok((n, producer, clock)));
                            stream
                        }
                        Err(e) => {
                            let _ = tx.send(Err(DeviceError::Cpal(e.to_string())));
                            return;
                        }
                    },
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        return;
                    }
                };
                while !s2.load(Ordering::Relaxed) {
                    std::thread::park_timeout(Duration::from_millis(250));
                }
                drop(stream);
            })
            .map_err(|_| DeviceError::Thread)?;
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok((name, producer, clock))) => Ok((Self { name, stop, handle: Some(handle) }, producer, clock)),
            Ok(Err(e)) => {
                let _ = handle.join();
                Err(e)
            }
            Err(_) => {
                stop.store(true, Ordering::Relaxed);
                Err(DeviceError::Thread)
            }
        }
    }
}

impl Drop for CpalDevice {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            h.thread().unpark();
            let _ = h.join();
        }
    }
}
