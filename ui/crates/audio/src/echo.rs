pub struct Echo {
    line: Vec<[f32; 2]>,
    cursor: usize,
    filled: usize,
    delay: usize,
    sample_rate: u32,
    hp_coeff: f32,
    smoothing: f32,
    wet: f32,
    previous_tap: [f32; 2],
    high_pass: [f32; 2],
}

impl Echo {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            line: vec![[0.0; 2]; (sample_rate as usize * 4).max(1)],
            cursor: 0,
            filled: 0,
            delay: 1,
            sample_rate,
            hp_coeff: (-std::f32::consts::TAU * 180.0 / sample_rate as f32).exp(),
            smoothing: 1.0 - (-1.0 / (0.005 * sample_rate as f32)).exp(),
            wet: 0.0,
            previous_tap: [0.0; 2],
            high_pass: [0.0; 2],
        }
    }

    pub fn set_beat(&mut self, beat_sec: f64) {
        self.delay = ((0.75 * beat_sec * f64::from(self.sample_rate)).round() as usize)
            .clamp(1, self.line.len());
    }

    pub fn reset(&mut self) {
        self.filled = 0;
        self.wet = 0.0;
        self.previous_tap = [0.0; 2];
        self.high_pass = [0.0; 2];
    }

    pub fn process(&mut self, input: [f32; 2], send: f32) -> [f32; 2] {
        self.wet += self.smoothing * (send.clamp(0.0, 1.0) - self.wet);
        let len = self.line.len();
        let tap = if self.filled >= self.delay {
            self.line[(self.cursor + len - self.delay) % len]
        } else {
            [0.0; 2]
        };
        self.line[self.cursor] = std::array::from_fn(|ch| {
            self.high_pass[ch] =
                self.hp_coeff * (self.high_pass[ch] + tap[ch] - self.previous_tap[ch]);
            input[ch] * self.wet + 0.45 * self.high_pass[ch]
        });
        self.previous_tap = tap;
        self.cursor = (self.cursor + 1) % len;
        self.filled = (self.filled + 1).min(len);
        tap
    }
}
