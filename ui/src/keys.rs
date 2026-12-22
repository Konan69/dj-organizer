use rune::{Color, oklch};

#[derive(Clone, Copy)]
pub struct Camelot {
    number: u8,
    major: bool,
}

impl Camelot {
    pub fn number(self) -> u8 {
        self.number
    }

    pub fn is_major(self) -> bool {
        self.major
    }

    pub fn rank(self) -> i64 {
        i64::from(self.number) * 2 + i64::from(self.major)
    }

    pub fn label(self) -> String {
        format!("{}{}", self.number, if self.major { "B" } else { "A" })
    }

    pub fn musical_label(self) -> &'static str {
        const MINOR: [&str; 12] = [
            "Abm", "Ebm", "Bbm", "Fm", "Cm", "Gm", "Dm", "Am", "Em", "Bm", "F#m", "C#m",
        ];
        const MAJOR: [&str; 12] = [
            "B", "F#", "Db", "Ab", "Eb", "Bb", "F", "C", "G", "D", "A", "E",
        ];
        let idx = usize::from(self.number - 1);
        if self.major { MAJOR[idx] } else { MINOR[idx] }
    }

    pub fn shift(self, semitones: i32) -> Self {
        let hour = ((i32::from(self.number) - 1 + semitones * 7).rem_euclid(12) + 1) as u8;
        Self {
            number: hour,
            major: self.major,
        }
    }

    pub fn compatible(self, other: Self) -> bool {
        let diff = (i32::from(self.number) - i32::from(other.number)).rem_euclid(12);
        let dist = diff.min(12 - diff);
        (self.major == other.major && dist <= 1) || (self.major != other.major && dist == 0)
    }

    pub fn color(self) -> Color {
        const HUE: [f32; 12] = [
            185., 155., 125., 95., 60., 30., 355., 325., 295., 265., 235., 210.,
        ];
        let hue = HUE[usize::from(self.number - 1)];
        if self.major {
            oklch(0.89, 0.11, hue)
        } else {
            oklch(0.84, 0.13, hue)
        }
    }
}

pub fn parse(raw: Option<&str>) -> Option<Camelot> {
    let raw = raw?;
    let mut key = raw.split_whitespace().collect::<String>();
    if let Some((n, suffix)) = key.split_at_checked(key.len().checked_sub(1)?) {
        let number = n.parse::<u8>().ok();
        if let Some(number @ 1..=12) = number {
            match suffix {
                "A" | "a" => {
                    return Some(Camelot {
                        number,
                        major: false,
                    });
                }
                "B" | "b" => {
                    return Some(Camelot {
                        number,
                        major: true,
                    });
                }
                _ => {}
            }
        }
    }
    key = key.replace('♭', "b").replace('♯', "#");
    key.make_ascii_lowercase();
    for (suffix, replacement) in [("major", ""), ("maj", ""), ("minor", "m"), ("min", "m")] {
        if let Some(base) = key.strip_suffix(suffix) {
            key = format!("{base}{replacement}");
            break;
        }
    }
    let (number, major) = match key.as_str() {
        "abm" | "g#m" => (1, false),
        "b" | "cb" => (1, true),
        "ebm" | "d#m" => (2, false),
        "f#" | "gb" => (2, true),
        "bbm" | "a#m" => (3, false),
        "db" | "c#" => (3, true),
        "fm" => (4, false),
        "ab" | "g#" => (4, true),
        "cm" => (5, false),
        "eb" | "d#" => (5, true),
        "gm" => (6, false),
        "bb" | "a#" => (6, true),
        "dm" => (7, false),
        "f" => (7, true),
        "am" => (8, false),
        "c" => (8, true),
        "em" => (9, false),
        "g" => (9, true),
        "bm" => (10, false),
        "d" => (10, true),
        "f#m" | "gbm" => (11, false),
        "a" => (11, true),
        "dbm" | "c#m" => (12, false),
        "e" => (12, true),
        _ => return None,
    };
    Some(Camelot { number, major })
}

pub fn bpm(value: Option<f64>) -> String {
    match value {
        Some(value) if value > 0.0 && (value - value.round()).abs() < 0.05 => format!("{value:.0}"),
        Some(value) if value > 0.0 => format!("{value:.1}"),
        _ => "—".into(),
    }
}
