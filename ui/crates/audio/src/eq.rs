#[derive(Clone, Copy)]
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    state: [[f32; 2]; 2],
}

impl Biquad {
    fn crossover(sample_rate: u32, hz: f32) -> [Self; 3] {
        let k = (std::f32::consts::PI * hz / sample_rate as f32).tan();
        let norm = (1.0 + std::f32::consts::SQRT_2 * k + k * k).recip();
        let a = [
            2.0 * (k * k - 1.0) * norm,
            (1.0 - std::f32::consts::SQRT_2 * k + k * k) * norm,
        ];
        let low = k * k * norm;
        [
            [low, 2.0 * low, low],
            [norm, -2.0 * norm, norm],
            [a[1], a[0], 1.0],
        ]
        .map(|b| Self {
            b,
            a,
            state: [[0.0; 2]; 2],
        })
    }

    fn process(&mut self, input: [f32; 2]) -> [f32; 2] {
        std::array::from_fn(|channel| {
            let x = input[channel];
            let [s1, s2] = &mut self.state[channel];
            let y = self.b[0] * x + *s1;
            *s1 = self.b[1] * x - self.a[0] * y + *s2;
            *s2 = self.b[2] * x - self.a[1] * y;
            y
        })
    }
}

pub struct Isolator {
    low: [Biquad; 2],
    upper: [Biquad; 2],
    mid: [Biquad; 2],
    high: [Biquad; 2],
    phase: Biquad,
    gain: [f32; 3],
    smoothing: f32,
}

impl Isolator {
    pub fn new(sample_rate: u32) -> Self {
        let [low, upper, _] = Biquad::crossover(sample_rate, 250.0);
        let [mid, high, phase] = Biquad::crossover(sample_rate, 2_500.0);
        Self {
            low: [low; 2],
            upper: [upper; 2],
            mid: [mid; 2],
            high: [high; 2],
            phase,
            gain: [1.0; 3],
            smoothing: 1.0 - (-1.0 / (0.005 * sample_rate as f32)).exp(),
        }
    }

    pub fn reset(&mut self) {
        self.reset_to([1.0; 3]);
    }

    pub(crate) fn reset_to(&mut self, gain: [f32; 3]) {
        for filter in self
            .low
            .iter_mut()
            .chain(&mut self.upper)
            .chain(&mut self.mid)
            .chain(&mut self.high)
            .chain(std::iter::once(&mut self.phase))
        {
            filter.state = [[0.0; 2]; 2];
        }
        self.gain = gain;
    }

    pub fn split(&mut self, input: [f32; 2]) -> [[f32; 2]; 3] {
        fn cascade([first, second]: &mut [Biquad; 2], input: [f32; 2]) -> [f32; 2] {
            second.process(first.process(input))
        }
        let low = self.phase.process(cascade(&mut self.low, input));
        let upper = cascade(&mut self.upper, input);
        let mid = cascade(&mut self.mid, upper);
        let high = cascade(&mut self.high, upper);
        [low, mid, high]
    }

    pub fn process(&mut self, input: [f32; 2], gains: [f32; 3]) -> [f32; 2] {
        let [low, mid, high] = self.split(input);
        for (gain, target) in self.gain.iter_mut().zip(gains) {
            *gain += self.smoothing * (target - *gain);
        }
        std::array::from_fn(|ch| {
            self.gain[0] * low[ch] + self.gain[1] * mid[ch] + self.gain[2] * high[ch]
        })
    }
}
