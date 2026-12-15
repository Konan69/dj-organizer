pub struct Stretch {
    engine: Option<signalsmith_stretch::Stretch>,
    rate: f64,
}

impl Stretch {
    pub fn new(sample_rate: u32, rate: f64) -> Self {
        if (rate - 1.0).abs() >= 1e-4 {
            Self::active(sample_rate, rate)
        } else {
            Self { engine: None, rate }
        }
    }

    pub(crate) fn active(sample_rate: u32, rate: f64) -> Self {
        Self {
            engine: Some(signalsmith_stretch::Stretch::preset_default(2, sample_rate)),
            rate,
        }
    }

    pub fn reset(&mut self) {
        if let Some(engine) = &mut self.engine {
            engine.reset();
        }
    }

    pub fn set_transpose_semitones(&mut self, semitones: f32) {
        if let Some(engine) = &mut self.engine {
            engine.set_transpose_factor_semitones(semitones, None);
        }
    }

    pub fn process<'a>(&mut self, input: &'a [f32], output: &'a mut [f32]) -> &'a [f32] {
        if let Some(engine) = &mut self.engine {
            engine.process(input, &mut *output);
            output
        } else {
            input
        }
    }

    pub(crate) fn latency(&self) -> (usize, usize) {
        self.engine.as_ref().map_or((0, 0), |engine| {
            (engine.input_latency(), engine.output_latency())
        })
    }

    pub(crate) fn prime(&mut self, input: &[f32]) {
        self.prime_at_rate(input, self.rate);
    }

    pub(crate) fn prime_at_rate(&mut self, input: &[f32], rate: f64) {
        if let Some(engine) = &mut self.engine {
            engine.seek(input, rate);
        }
    }
}
