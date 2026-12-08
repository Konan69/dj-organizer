use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use crate::mixer::Mixer;

#[derive(Default)]
pub(crate) struct Output {
    worker: Option<JoinHandle<()>>,
    stop: Arc<AtomicBool>,
}

impl Output {
    pub fn start(mixer: Mixer) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let worker = thread::spawn(move || platform::run(mixer, &worker_stop));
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
        let mut sink = Pulse::open();
        let period = Duration::from_secs_f64(BLOCK as f64 / f64::from(DEFAULT_SAMPLE_RATE));
        let mut deadline = Instant::now();
        let mut block = [0.0; BLOCK * 2];
        while !stop.load(Ordering::Acquire) {
            mixer.render_block(&mut block);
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

    pub fn run(mixer: Mixer, stop: &AtomicBool) {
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
            SampleFormat::F32 => stream::<f32>(&device, config, mixer),
            SampleFormat::F64 => stream::<f64>(&device, config, mixer),
            SampleFormat::I8 => stream::<i8>(&device, config, mixer),
            SampleFormat::I16 => stream::<i16>(&device, config, mixer),
            SampleFormat::I24 => stream::<cpal::I24>(&device, config, mixer),
            SampleFormat::I32 => stream::<i32>(&device, config, mixer),
            SampleFormat::I64 => stream::<i64>(&device, config, mixer),
            SampleFormat::U8 => stream::<u8>(&device, config, mixer),
            SampleFormat::U16 => stream::<u16>(&device, config, mixer),
            SampleFormat::U24 => stream::<cpal::U24>(&device, config, mixer),
            SampleFormat::U32 => stream::<u32>(&device, config, mixer),
            SampleFormat::U64 => stream::<u64>(&device, config, mixer),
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

    fn stream<T: SizedSample + FromSample<f32>>(
        device: &Device,
        config: StreamConfig,
        mut mixer: Mixer,
    ) -> Result<Stream, cpal::Error> {
        let channels = usize::from(config.channels);
        let step = f64::from(DEFAULT_SAMPLE_RATE) / f64::from(config.sample_rate);
        let mut stereo = [0.0; 256];
        let mut cursor = stereo.len();
        let mut previous = [0.0; 2];
        let mut next = [0.0; 2];
        let mut phase = 1.0;
        device.build_output_stream::<T, _, _>(
            config,
            move |out, _| {
                let mut frames = out.chunks_exact_mut(channels);
                for frame in &mut frames {
                    while phase >= 1.0 {
                        if cursor == stereo.len() {
                            mixer.render_block(&mut stereo);
                            cursor = 0;
                        }
                        previous = next;
                        next = [stereo[cursor], stereo[cursor + 1]];
                        cursor += 2;
                        phase -= 1.0;
                    }
                    let sample: [f32; 2] = std::array::from_fn(|ch| {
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
                        frame[0] = T::from_sample_(sample[0]);
                        frame[1] = T::from_sample_(sample[1]);
                    }
                }
                frames.into_remainder().fill(T::from_sample_(0.0));
            },
            |_| {},
            None,
        )
    }
}
