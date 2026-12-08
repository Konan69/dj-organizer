use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use crate::live::LiveMixer;
use crate::mixer::Mixer;

#[derive(Default)]
pub(crate) struct Output {
    worker: Option<JoinHandle<()>>,
    stop: Arc<AtomicBool>,
}

impl Output {
    pub fn start(mixer: Mixer) -> Self {
        Self::spawn(move |stop| platform::run(mixer, stop))
    }

    pub fn start_live(mixer: LiveMixer, split: Arc<AtomicBool>) -> Self {
        Self::spawn(move |stop| platform::run_live(mixer, stop, &split))
    }

    fn spawn(run: impl FnOnce(&AtomicBool) + Send + 'static) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let worker = thread::spawn(move || run(&worker_stop));
        Self {
            worker: Some(worker),
            stop,
        }
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use std::ffi::{CStr, c_char, c_int, c_void};
    use std::ptr::{self, NonNull};
    use std::time::{Duration, Instant};

    use super::*;
    use crate::DEFAULT_SAMPLE_RATE;

    const BLOCK: usize = 256;
    const PA_SAMPLE_FLOAT32_NATIVE: c_int = if cfg!(target_endian = "little") { 5 } else { 6 };

    #[repr(C)]
    struct SampleSpec {
        format: c_int,
        rate: u32,
        channels: u8,
    }

    #[repr(C)]
    struct BufferAttr {
        maxlength: u32,
        tlength: u32,
        prebuf: u32,
        minreq: u32,
        fragsize: u32,
    }

    type SimpleNew = unsafe extern "C" fn(
        *const c_char,
        *const c_char,
        c_int,
        *const c_char,
        *const c_char,
        *const SampleSpec,
        *const c_void,
        *const BufferAttr,
        *mut c_int,
    ) -> *mut c_void;
    type SimpleWrite = unsafe extern "C" fn(*mut c_void, *const c_void, usize, *mut c_int) -> c_int;
    type SimpleFree = unsafe extern "C" fn(*mut c_void);

    struct Library(NonNull<c_void>);

    impl Library {
        fn symbol(&self, name: &CStr) -> Option<NonNull<c_void>> {
            NonNull::new(unsafe { libc::dlsym(self.0.as_ptr(), name.as_ptr()) })
        }
    }

    impl Drop for Library {
        fn drop(&mut self) {
            unsafe { libc::dlclose(self.0.as_ptr()) };
        }
    }

    struct Pulse {
        stream: NonNull<c_void>,
        write: SimpleWrite,
        free: SimpleFree,
        _library: Library,
    }

    impl Pulse {
        fn open() -> Option<Self> {
            let library = Library(NonNull::new(unsafe {
                libc::dlopen(c"libpulse-simple.so.0".as_ptr(), libc::RTLD_LAZY)
            })?);
            let (new, write, free) = unsafe {
                (
                    std::mem::transmute::<*mut c_void, SimpleNew>(
                        library.symbol(c"pa_simple_new")?.as_ptr(),
                    ),
                    std::mem::transmute::<*mut c_void, SimpleWrite>(
                        library.symbol(c"pa_simple_write")?.as_ptr(),
                    ),
                    std::mem::transmute::<*mut c_void, SimpleFree>(
                        library.symbol(c"pa_simple_free")?.as_ptr(),
                    ),
                )
            };
            let spec = SampleSpec {
                format: PA_SAMPLE_FLOAT32_NATIVE,
                rate: DEFAULT_SAMPLE_RATE,
                channels: 2,
            };
            let attr = BufferAttr {
                maxlength: u32::MAX,
                tlength: (4 * BLOCK * size_of::<[f32; 2]>()) as u32,
                prebuf: u32::MAX,
                minreq: (BLOCK * size_of::<[f32; 2]>()) as u32,
                fragsize: u32::MAX,
            };
            let stream = NonNull::new(unsafe {
                new(
                    ptr::null(),
                    c"Headroom".as_ptr(),
                    1,
                    ptr::null(),
                    c"Studio".as_ptr(),
                    &spec,
                    ptr::null(),
                    &attr,
                    ptr::null_mut(),
                )
            })?;
            Some(Self {
                stream,
                write,
                free,
                _library: library,
            })
        }

        fn write(&self, samples: &[f32]) -> bool {
            unsafe {
                (self.write)(
                    self.stream.as_ptr(),
                    samples.as_ptr().cast(),
                    size_of_val(samples),
                    ptr::null_mut(),
                ) >= 0
            }
        }
    }

    impl Drop for Pulse {
        fn drop(&mut self) {
            unsafe { (self.free)(self.stream.as_ptr()) };
        }
    }

    pub fn run(mut mixer: Mixer, stop: &AtomicBool) {
        run_stereo(|block| mixer.render_block(block), stop);
    }

    pub fn run_live(mut mixer: LiveMixer, stop: &AtomicBool, _split: &AtomicBool) {
        run_stereo(|block| mixer.render_stereo(block), stop);
    }

    fn run_stereo(mut render: impl FnMut(&mut [f32]), stop: &AtomicBool) {
        let mut sink = Pulse::open();
        let period = Duration::from_secs_f64(BLOCK as f64 / f64::from(DEFAULT_SAMPLE_RATE));
        let mut deadline = Instant::now();
        let mut block = [0.0; BLOCK * 2];
        while !stop.load(Ordering::Acquire) {
            render(&mut block);
            if sink.as_ref().is_some_and(|pulse| pulse.write(&block)) {
                deadline = Instant::now();
                continue;
            }
            sink = None;
            let now = Instant::now();
            deadline = (deadline + period).max(now);
            while !stop.load(Ordering::Acquire) && Instant::now() < deadline {
                thread::park_timeout(deadline.saturating_duration_since(Instant::now()));
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod platform {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{Device, FromSample, SampleFormat, SizedSample, Stream, StreamConfig};

    use super::*;
    use crate::DEFAULT_SAMPLE_RATE;

    pub fn run(mut mixer: Mixer, stop: &AtomicBool) {
        let Some(device) = cpal::default_host().default_output_device() else {
            return;
        };
        let preferred = device.supported_output_configs().ok().and_then(|configs| {
            configs
                .filter(|config| config.channels() == 2)
                .filter_map(|config| config.try_with_sample_rate(DEFAULT_SAMPLE_RATE))
                .find(|config| config.sample_format() == SampleFormat::F32)
        });
        let Some(supported) = preferred.or_else(|| device.default_output_config().ok()) else {
            return;
        };
        let config = supported.config();
        let stream = match supported.sample_format() {
            SampleFormat::F32 => {
                stream::<f32>(&device, config, 2, move |block| mixer.render_block(block))
            }
            SampleFormat::I16 => {
                stream::<i16>(&device, config, 2, move |block| mixer.render_block(block))
            }
            _ => return,
        };
        if let Ok(stream) = stream
            && stream.play().is_ok()
        {
            while !stop.load(Ordering::Acquire) {
                thread::park();
            }
        }
    }

    pub fn run_live(mixer: LiveMixer, stop: &AtomicBool, split: &AtomicBool) {
        let host = cpal::default_host();
        let mut devices: Vec<_> = host.default_output_device().into_iter().collect();
        if let Ok(outputs) = host.output_devices() {
            devices.extend(outputs);
        }
        devices.sort_by_key(|device| {
            !device
                .description()
                .is_ok_and(|description| description.name().to_ascii_lowercase().contains("flx4"))
        });
        for channels in [4, 2] {
            for device in &devices {
                let Ok(configs) = device.supported_output_configs() else {
                    continue;
                };
                let mut configs: Vec<_> = configs
                    .filter(|config| config.channels() == channels)
                    .filter(|config| {
                        matches!(
                            config.sample_format(),
                            SampleFormat::F32
                                | SampleFormat::I16
                                | SampleFormat::I32
                                | SampleFormat::U16
                        )
                    })
                    .map(|config| {
                        let rate = DEFAULT_SAMPLE_RATE
                            .clamp(config.min_sample_rate(), config.max_sample_rate());
                        config.with_sample_rate(rate)
                    })
                    .collect();
                configs.sort_by_key(|config| {
                    (
                        config.sample_rate().abs_diff(DEFAULT_SAMPLE_RATE),
                        config.sample_format() != SampleFormat::F32,
                    )
                });
                for supported in configs {
                    let (mut handoff, mut receive) = rtrb::RingBuffer::new(1);
                    let mut received = None::<LiveMixer>;
                    let render = move |block: &mut [f32]| {
                        if received.is_none() {
                            received = receive.pop().ok();
                        }
                        match (&mut received, channels) {
                            (Some(mixer), 4) => mixer.render_4ch(block),
                            (Some(mixer), _) => mixer.render_stereo(block),
                            (None, _) => block.fill(0.0),
                        }
                    };
                    let width = usize::from(channels);
                    let config = supported.config();
                    let stream = match supported.sample_format() {
                        SampleFormat::F32 => stream::<f32>(device, config, width, render),
                        SampleFormat::I16 => stream::<i16>(device, config, width, render),
                        SampleFormat::I32 => stream::<i32>(device, config, width, render),
                        SampleFormat::U16 => stream::<u16>(device, config, width, render),
                        _ => continue,
                    };
                    if let Ok(stream) = stream
                        && stream.play().is_ok()
                    {
                        let _ = handoff.push(mixer);
                        split.store(channels == 4, Ordering::Release);
                        while !stop.load(Ordering::Acquire) {
                            thread::park();
                        }
                        return;
                    }
                }
            }
        }
    }

    fn stream<T: SizedSample + FromSample<f32>>(
        device: &Device,
        config: StreamConfig,
        width: usize,
        mut render: impl FnMut(&mut [f32]) + Send + 'static,
    ) -> Result<Stream, cpal::Error> {
        let channels = usize::from(config.channels);
        let step = f64::from(DEFAULT_SAMPLE_RATE) / f64::from(config.sample_rate);
        let mut samples = [0.0; 128 * 4];
        let block_len = 128 * width;
        let mut cursor = block_len;
        let mut previous = [0.0; 4];
        let mut next = [0.0; 4];
        let mut phase = 1.0;
        device.build_output_stream::<T, _, _>(
            config,
            move |out, _| {
                let mut frames = out.chunks_exact_mut(channels);
                for frame in &mut frames {
                    while phase >= 1.0 {
                        if cursor == block_len {
                            render(&mut samples[..block_len]);
                            cursor = 0;
                        }
                        previous = next;
                        next[..width].copy_from_slice(&samples[cursor..cursor + width]);
                        cursor += width;
                        phase -= 1.0;
                    }
                    let sample: [f32; 4] = std::array::from_fn(|ch| {
                        if step == 1.0 {
                            next[ch]
                        } else {
                            previous[ch] + phase as f32 * (next[ch] - previous[ch])
                        }
                    });
                    phase += step;
                    frame.fill(T::from_sample_(0.0));
                    if channels == 1 {
                        frame[0] = T::from_sample_((sample[0] + sample[1]) * 0.5);
                    } else {
                        for (out, value) in frame.iter_mut().zip(&sample[..width]) {
                            *out = T::from_sample_(*value);
                        }
                    }
                }
                frames.into_remainder().fill(T::from_sample_(0.0));
            },
            |_| {},
            None,
        )
    }
}
