//! Where sound goes. `write` takes as long as there is no space, which sets the pace.

#[cfg(not(target_os = "linux"))]
pub use elsewhere::Speaker;
#[cfg(target_os = "linux")]
pub use linux::Speaker;

/// How much sound waits to be heard, in microseconds.
const WAITING: u32 = 80_000;

#[cfg(target_os = "linux")]
mod linux {
    use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void};

    use libloading::Library;

    use super::WAITING;

    type Handle = *mut c_void;

    /// ALSA, which every Linux desktop has and which leads to PipeWire or PulseAudio. It is loaded here
    /// instead of being linked, so that videos play without it too, and building does not need it.
    pub struct Speaker {
        handle: Handle,
        write: unsafe extern "C" fn(Handle, *const c_void, c_ulong) -> c_long,
        delay: unsafe extern "C" fn(Handle, *mut c_long) -> c_int,
        recover: unsafe extern "C" fn(Handle, c_int, c_int) -> c_int,
        close: unsafe extern "C" fn(Handle) -> c_int,
        _library: Library,
    }

    impl Speaker {
        /// Takes samples for two channels, so many a second.
        pub fn open(rate: u32) -> Option<Speaker> {
            type Open = unsafe extern "C" fn(*mut Handle, *const c_char, c_int, c_int) -> c_int;
            type Set = unsafe extern "C" fn(Handle, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int;
            const PLAYBACK: c_int = 0;
            const FLOAT: c_int = if cfg!(target_endian = "little") { 14 } else { 15 };
            const INTERLEAVED: c_int = 3;
            // SAFETY: These are the types in ALSA's header, which have been the same for decades. The handle
            // is only used by this, on one thread at a time, and not after it was closed.
            unsafe {
                let library = Library::new("libasound.so.2").ok()?;
                let open: Open = *library.get(b"snd_pcm_open\0").ok()?;
                let set: Set = *library.get(b"snd_pcm_set_params\0").ok()?;
                let mut speaker = Speaker {
                    handle: std::ptr::null_mut(),
                    write: *library.get(b"snd_pcm_writei\0").ok()?,
                    delay: *library.get(b"snd_pcm_delay\0").ok()?,
                    recover: *library.get(b"snd_pcm_recover\0").ok()?,
                    close: *library.get(b"snd_pcm_close\0").ok()?,
                    _library: library,
                };
                if open(&mut speaker.handle, c"default".as_ptr(), PLAYBACK, 0) < 0 {
                    speaker.handle = std::ptr::null_mut();
                    return None;
                }
                (set(speaker.handle, FLOAT, INTERLEAVED, 2, rate, 1, WAITING) >= 0).then_some(speaker)
            }
        }

        /// False if the speaker does not work any more.
        pub fn write(&mut self, mut samples: &[f32]) -> bool {
            while samples.len() >= 2 {
                // SAFETY: There are two samples for each of the frames.
                let done = unsafe {
                    (self.write)(self.handle, samples.as_ptr().cast(), (samples.len() / 2) as c_ulong)
                };
                if done < 0 {
                    // SAFETY: The handle is open.
                    if unsafe { (self.recover)(self.handle, done as c_int, 1) } < 0 {
                        return false;
                    }
                } else {
                    samples = &samples[(done as usize * 2).min(samples.len())..];
                }
            }
            true
        }

        /// How many samples of each channel were written but not heard yet.
        pub fn waiting(&self) -> usize {
            let mut frames = 0;
            // SAFETY: The handle is open.
            let result = unsafe { (self.delay)(self.handle, &mut frames) };
            if result < 0 { 0 } else { frames.max(0) as usize }
        }
    }

    impl Drop for Speaker {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                // SAFETY: Nothing uses the handle afterwards. What was not heard yet is left out.
                unsafe { (self.close)(self.handle) };
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod elsewhere {
    use std::{
        collections::VecDeque,
        sync::{Arc, Condvar, Mutex},
        time::Duration,
    };

    use cpal::{
        Stream, StreamConfig,
        traits::{DeviceTrait, HostTrait, StreamTrait},
    };

    use super::WAITING;

    type Queue = Arc<(Mutex<VecDeque<f32>>, Condvar)>;

    pub struct Speaker {
        _stream: Stream,
        queue: Queue,
        /// Samples per second that come and that the device wants.
        rates: (u32, u32),
        /// The place between two samples where the next one for the device is, and the last sample.
        between: (f64, [f32; 2]),
    }

    impl Speaker {
        /// Takes samples for two channels, so many a second.
        pub fn open(rate: u32) -> Option<Speaker> {
            let device = cpal::default_host().default_output_device()?;
            let config: StreamConfig = device.default_output_config().ok()?.into();
            let (channels, wanted) = (config.channels as usize, config.sample_rate);
            let queue = Queue::default();
            let from = queue.clone();
            let fill = move |out: &mut [f32], _: &cpal::OutputCallbackInfo| {
                let mut waiting = from.0.lock().expect("not poisoned");
                for frame in out.chunks_mut(channels.max(1)) {
                    let sample = [waiting.pop_front().unwrap_or(0.), waiting.pop_front().unwrap_or(0.)];
                    frame.fill(0.);
                    match frame {
                        [only] => *only = (sample[0] + sample[1]) / 2.,
                        frame => frame[..2].copy_from_slice(&sample),
                    }
                }
                from.1.notify_all();
            };
            let stream = device.build_output_stream(config, fill, |_| {}, None).ok()?;
            stream.play().ok()?;
            Some(Speaker { _stream: stream, queue, rates: (rate, wanted), between: (0., [0.; 2]) })
        }

        /// False if the speaker does not work any more.
        pub fn write(&mut self, samples: &[f32]) -> bool {
            let step = self.rates.0 as f64 / self.rates.1.max(1) as f64;
            let (at, last) = &mut self.between;
            let mut changed = vec![];
            for sample in samples.chunks_exact(2) {
                while *at < 1. {
                    let mix = |i: usize| last[i] + (sample[i] - last[i]) * *at as f32;
                    changed.extend([mix(0), mix(1)]);
                    *at += step;
                }
                *at -= 1.;
                *last = [sample[0], sample[1]];
            }
            let most = (self.rates.1 as u64 * WAITING as u64 / 1_000_000) as usize * 2;
            let mut waiting = self.queue.0.lock().expect("not poisoned");
            while waiting.len() > most {
                let result = self.queue.1.wait_timeout(waiting, Duration::from_secs(1));
                let (guard, late) = result.expect("not poisoned");
                waiting = guard;
                if late.timed_out() {
                    return false;
                }
            }
            waiting.extend(changed);
            true
        }

        /// How many samples of each channel were written but not heard yet.
        pub fn waiting(&self) -> usize {
            let waiting = self.queue.0.lock().expect("not poisoned").len() / 2;
            (waiting as u64 * self.rates.0 as u64 / self.rates.1.max(1) as u64) as usize
        }
    }
}
