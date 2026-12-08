const THRESHOLD: f32 = 0.891_250_9;

pub struct Limiter;

impl Limiter {
    pub fn process(frame: [f32; 2]) -> [f32; 2] {
        frame.map(|x| {
            if !x.is_finite() {
                return 0.0;
            }
            let room = 1.0 - THRESHOLD;
            let magnitude = x.abs();
            let limited = if magnitude > THRESHOLD {
                THRESHOLD + room * ((magnitude - THRESHOLD) / room).tanh()
            } else {
                magnitude
            };
            limited.copysign(x).clamp(-1.0, 1.0)
        })
    }
}
