use anyhow::{Result, anyhow, bail, ensure};
use cpal::{
    DeviceId, SampleFormat,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use crossbeam_channel::{Receiver, bounded};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

pub struct Output {
    pub name: String,
    pub id: DeviceId,
    pub default: bool,
    pub channels: u16,
    pub rate: u32,
}

pub fn outputs() -> Result<Vec<Output>> {
    let host = cpal::default_host();
    let current = host
        .default_output_device()
        .and_then(|d| d.description().ok());
    let mut devices = Vec::new();
    for d in host.output_devices()? {
        if let (Ok(id), Ok(desc)) = (d.id(), d.description()) {
            let default = current.as_ref().is_some_and(|c| c.name() == desc.name());
            let cfg = d.default_output_config().ok();
            devices.push(Output {
                channels: cfg.as_ref().map_or(0, |c| c.channels()),
                rate: cfg.as_ref().map_or(0, |c| c.sample_rate()),
                name: desc.name().to_owned(),
                id,
                default,
            });
        }
    }
    devices.sort_by_key(|d| !d.default);
    Ok(devices)
}

pub struct Block {
    pub created: Instant,
    pub bytes: Vec<u8>,
}

pub struct Feed {
    pub rate: u32,
    pub packets: Receiver<Block>,
    pub failed: Arc<AtomicBool>,
    pub _stream: Option<cpal::Stream>,
}

#[derive(Clone, Copy, Debug)]
pub enum Routing {
    Pair(usize),
    Mix,
}

pub fn choices(channels: u16) -> Vec<(Routing, String)> {
    let mut items = Vec::new();
    if channels > 2 {
        if matches!(channels, 6 | 8) {
            items.push((Routing::Mix, "Surround downmix".into()));
        }
        for n in (0..usize::from(channels) - 1).step_by(2) {
            items.push((Routing::Pair(n), format!("Channels {} + {}", n + 1, n + 2)));
        }
        if !matches!(channels, 6 | 8) {
            items.push((Routing::Mix, "Average all channel pairs".into()));
        }
    }
    items
}

fn stereo<T: cpal::Sample>(frame: &[T], routing: Routing) -> [f32; 2]
where
    f32: cpal::FromSample<T>,
{
    let sample = |i: usize| {
        let x = frame[i].to_sample::<f32>();
        if x.is_finite() { x } else { 0. }
    };
    if frame.len() == 1 {
        return [sample(0); 2];
    }
    if let Routing::Pair(n) = routing {
        return [sample(n), sample(n + 1)];
    }
    if matches!(frame.len(), 6 | 8) {
        // Standard 5.1/7.1 layout. Omit LFE and reserve headroom for correlated peaks.
        let k = std::f32::consts::FRAC_1_SQRT_2;
        let scale = 1. / (1. + k * (frame.len() / 2 - 1) as f32);
        return std::array::from_fn(|side| {
            let mut surround = sample(2) + sample(4 + side);
            if frame.len() == 8 {
                surround += sample(6 + side);
            }
            (sample(side) + surround * k) * scale
        });
    }
    let mut result = [0., 0.];
    for (side, out) in result.iter_mut().enumerate() {
        let mut count = 0;
        for n in (side..frame.len()).step_by(2) {
            *out += sample(n);
            count += 1
        }
        *out /= count as f32;
    }
    result
}

fn encode<T: cpal::Sample>(
    data: &[T],
    channels: usize,
    routing: Routing,
    stamp: u32,
    position: u32,
) -> Vec<u8>
where
    f32: cpal::FromSample<T>,
{
    let mut bytes = Vec::with_capacity(8 + data.len() / channels * 8);
    bytes.extend(stamp.to_le_bytes());
    bytes.extend(position.to_le_bytes());
    for f in data.chunks_exact(channels) {
        for x in stereo(f, routing) {
            bytes.extend(x.to_le_bytes());
        }
    }
    bytes
}

pub fn capture(id: &DeviceId, routing: Routing, expected: u16) -> Result<Feed> {
    let device = cpal::default_host()
        .output_devices()?
        .find(|d| d.id().is_ok_and(|v| v == *id))
        .ok_or_else(|| anyhow!("Output unavailable"))?;
    let cfg = device.default_output_config()?;
    ensure!(
        cfg.channels() > 0
            && (expected == 0 || expected == cfg.channels())
            && (8000..=192000).contains(&cfg.sample_rate()),
        "Output format changed or unavailable"
    );
    if let Routing::Pair(n) = routing {
        ensure!(
            n == 0 || n + 1 < usize::from(cfg.channels()),
            "Refresh the output list"
        );
    }
    match cfg.sample_format() {
        SampleFormat::F32 => open::<f32>(device, cfg, routing),
        SampleFormat::I16 => open::<i16>(device, cfg, routing),
        SampleFormat::I24 => open::<cpal::I24>(device, cfg, routing),
        SampleFormat::I32 => open::<i32>(device, cfg, routing),
        _ => bail!("Unsupported audio format"),
    }
}

fn open<T: cpal::SizedSample>(
    device: cpal::Device,
    cfg: cpal::SupportedStreamConfig,
    routing: Routing,
) -> Result<Feed>
where
    f32: cpal::FromSample<T>,
{
    let (tx, packets) = bounded(3);
    let discard = packets.clone();
    let failed = Arc::new(AtomicBool::new(false));
    let flag = failed.clone();
    let gap = Arc::new(AtomicBool::new(false));
    let xrun = gap.clone();
    let channels = cfg.channels() as usize;
    let rate = cfg.sample_rate();
    let start = Instant::now();
    let mut position = 0u32;
    // On WASAPI an input stream on a render endpoint sets AUDCLNT_STREAMFLAGS_LOOPBACK.
    let stream = device.build_input_stream(
        cfg.config(),
        move |data: &[T], info| {
            if gap.swap(false, Ordering::AcqRel) {
                position = position.wrapping_add(1);
            }
            let now = Instant::now();
            let ts = info.timestamp();
            let age = ts.callback.duration_since(ts.capture);
            if age > Duration::from_millis(60) && age < Duration::from_secs(10) {
                position = position.wrapping_add((data.len() / channels) as u32);
                return;
            }
            let stride = (rate / 100) as usize * channels;
            for part in data.chunks(stride) {
                let block = Block {
                    created: now,
                    bytes: encode(
                        part,
                        channels,
                        routing,
                        start.elapsed().as_millis() as u32,
                        position,
                    ),
                };
                position = position.wrapping_add((part.len() / channels) as u32);
                if let Err(crossbeam_channel::TrySendError::Full(old)) = tx.try_send(block) {
                    let _ = discard.try_recv();
                    let _ = tx.try_send(old);
                }
            }
        },
        move |err| match err.kind() {
            cpal::ErrorKind::Xrun => xrun.store(true, Ordering::Release),
            cpal::ErrorKind::RealtimeDenied => (),
            _ => flag.store(true, Ordering::Release),
        },
        None,
    )?;
    stream.play()?;
    Ok(Feed {
        rate,
        packets,
        failed,
        _stream: Some(stream),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stereo_conversion() {
        let p = Routing::Pair(0);
        assert_eq!(stereo(&[16384i16], p), [0.5, 0.5]);
        assert_eq!(stereo(&[f32::NAN, f32::INFINITY], p), [0., 0.]);
        let src = [-1f32, 1.125, 0.000001, -0.000002, 0.28, 0.99];
        let data = encode(&src, 2, p, 123, 456);
        assert_eq!(&data[..4], &123u32.to_le_bytes());
        assert_eq!(&data[4..8], &456u32.to_le_bytes());
        for (b, sample) in data[8..].as_chunks::<4>().0.iter().zip(src) {
            assert_eq!(*b, sample.to_le_bytes());
        }
    }
    #[test]
    fn routing() {
        let mut ch = [0f32; 16];
        ch[0] = 0.4;
        ch[1] = -0.3;
        ch[2] = 0.6;
        ch[15] = 0.8;
        let choices = choices(16);
        assert_eq!(stereo(&ch, choices[0].0), [0.4, -0.3]);
        assert_eq!(stereo(&ch, choices[7].0), [0., 0.8]);
        assert_eq!(stereo(&ch, Routing::Mix), [0.125, 0.0625]);
        for n in [6usize, 8, 16] {
            for x in stereo(&[1f32; 16][..n], Routing::Mix) {
                assert!((x - 1.).abs() < 0.000001)
            }
        }
        let center = stereo(&[0f32, 0., 1., 0., 0., 0.], Routing::Mix);
        assert!(center[0] > 0.29 && center[0] == center[1]);
    }
    #[test]
    fn fidelity() {
        for amp in [0.9, 1e-5] {
            let src: Vec<f32> = (0..9600).map(|n| amp * (n as f32 * 0.13).sin()).collect();
            let bytes = encode(&src, 2, Routing::Pair(0), 0, 0);
            assert_eq!(bytes.len(), 8 + src.len() * 4);
            for (&x, &b) in src.iter().zip(bytes[8..].as_chunks::<4>().0) {
                assert_eq!(x.to_bits(), f32::from_le_bytes(b).to_bits());
            }
        }
    }
}
