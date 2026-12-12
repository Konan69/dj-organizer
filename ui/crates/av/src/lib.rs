mod gpu;
mod show;
mod studio;

pub use studio::studio;

use std::path::{Path, PathBuf};

use analyze::visual::{Moment, Score};
use anyhow::{Context, Result, ensure};
use gpu::Renderer;

const MUSIC: usize = 33 + 513 + 64;
const SPECTRUM: usize = MUSIC + 2 * 59;
const ACTIVITY: usize = SPECTRUM + 2 * 128;
const SIZE: usize = ACTIVITY + 2;
type Frame = [[f32; 4]; SIZE];
const EMPTY: Frame = [[0.; 4]; SIZE];

fn place(
    frame: &mut Frame,
    index: usize,
    score: &Score,
    m: Moment,
    gain: f32,
    eq: [f32; 3],
    filter: f32,
) {
    let offset = 1 + index * 8;
    let [bass, mid, high, attack] = m.levels;
    let [lo, body, hi] = eq;
    frame[offset..offset + 8].copy_from_slice(&[
        m.clock,
        [bass * lo, mid * body, high * hi, attack],
        m.shape,
        m.change,
        m.pitch[0..4].try_into().unwrap(),
        m.pitch[4..8].try_into().unwrap(),
        m.pitch[8..12].try_into().unwrap(),
        [gain, filter, lo, hi],
    ]);
    for (point, sample) in frame[33..].iter_mut().zip(score.trace(m.clock[0])) {
        for (dst, src) in point.iter_mut().zip(sample) {
            *dst += gain * src;
        }
    }
    for (tap, power) in frame[33 + 513..].iter_mut().zip(score.attacks(m.clock[0])) {
        for ((dst, src), knob) in tap.iter_mut().zip(power).zip([lo, body, hi, 1.]) {
            *dst += gain * knob * src;
        }
    }
    let cue = 17 + 3 * index;
    frame[cue..cue + 3].copy_from_slice(&[m.from, m.to, m.motion]);
    let part = 23 + 5 * index;
    let [kick, snap, tick, exposure] = m.drums;
    let [bass, lead, bed, accent] = m.voices;
    frame[part..part + 5].copy_from_slice(&[
        [
            kick * lo,
            snap * body,
            tick * hi,
            exposure * lo.max(body).max(hi).min(1.),
        ],
        [bass * lo, lead * body, bed * body, accent * hi],
        m.arc,
        m.focus,
        score.identity,
    ]);
    let start = MUSIC + 59 * index;
    let gains = [lo, body, body, hi];
    frame[ACTIVITY + index] = m.activity;
    frame[start] = std::array::from_fn(|k| m.power[k] * gains[k]);
    for (i, mut note) in score.notes(m.clock[0]).into_iter().enumerate() {
        note[1] *= gains[i / 8];
        frame[start + i + 1] = note;
    }
    frame[start + 33] = score.character;
    frame[start + 34..start + 50].copy_from_slice(&score.pattern);
    if let Some(refrain) = score.refrain(m.clock[0]) {
        frame[start + 50] = refrain;
        let lead = score.notes(refrain[2]);
        for (out, n) in frame[start + 51..start + 59].iter_mut().zip(&lead[16..24]) {
            *out = *n;
            out[1] *= body;
        }
    }
    let start = SPECTRUM + 128 * index;
    for (row, levels) in frame[start..start + 128]
        .chunks_exact_mut(4)
        .zip(score.spectrum(m.clock[0]))
    {
        for (i, (out, value)) in row.iter_mut().flatten().zip(levels).enumerate() {
            *out = value
                * match i {
                    0..3 => lo,
                    3..13 => body,
                    _ => hi,
                };
        }
    }
}

pub fn run(args: impl Iterator<Item = std::ffi::OsString>) -> Result<()> {
    let mut args = pico_args::Arguments::from_vec(args.collect());
    let world: Option<PathBuf> = args.opt_value_from_os_str("--world", path)?;
    let custom = world.is_some();
    let program = match world {
        Some(file) => {
            std::fs::read_to_string(&file).with_context(|| format!("open {}", file.display()))?
        }
        None => include_str!("resonance.wgsl").to_owned(),
    };
    let usage = "headroom-av [--world file.wgsl] live | play <audio> | score <audio> | render <audio> <seconds> <image.png> [--yaw degrees] [--frames count]";
    let mode = args.subcommand()?.unwrap_or_else(|| "live".into());
    if mode == "live" {
        ensure!(args.finish().is_empty(), "{usage}");
        let backend = backend::Backend::open()?;
        let program = if custom {
            program
        } else {
            studio::active(&backend)?
        };
        return show::run(show::Source::live(backend)?, program);
    }
    let input = match mode.as_str() {
        "play" | "score" | "render" => args.free_from_os_str(path).context(usage)?,
        file if Path::new(file).is_file() => PathBuf::from(file),
        _ => anyhow::bail!("{usage}"),
    };
    let score = Score::read(&input, &backend::data_dir().join("models"), &[])?;
    if mode == "render" {
        let yaw: f32 = args.opt_value_from_str("--yaw")?.unwrap_or(0.);
        let count: u32 = args.opt_value_from_str("--frames")?.unwrap_or(1);
        let start: f64 = args.free_from_str().context(usage)?;
        let output = args.free_from_os_str(path).context(usage)?;
        ensure!(
            output
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("png")),
            "expected a PNG output path"
        );
        ensure!(
            args.finish().is_empty() && yaw.is_finite() && count > 0,
            "{usage}"
        );
        ensure!(
            start >= 0. && start + f64::from(count - 1) / 30. < score.duration,
            "render outside the recording"
        );
        let mut renderer = Renderer::new(None, &program)?;
        for i in 0..count {
            let mut frame = EMPTY;
            frame[0] = [1280., 720., yaw.to_radians(), 0.];
            let moment = score.at(start + f64::from(i) / 30.);
            frame[0][3] = moment.clock[3];
            place(&mut frame, 0, &score, moment, 1., [1.; 3], 0.);
            let dest = if count == 1 {
                output.clone()
            } else {
                let stem = output
                    .file_stem()
                    .context("expected a PNG path")?
                    .to_string_lossy();
                output.with_file_name(format!("{stem}-{i:05}.png"))
            };
            renderer.save(&frame, &dest)?;
        }
        return Ok(());
    }
    ensure!(args.finish().is_empty(), "{usage}");
    if mode == "score" {
        println!("{}", serde_json::to_string(&score)?);
        return Ok(());
    }
    show::run(show::Source::play(&input, score)?, program)
}

fn path(value: &std::ffi::OsStr) -> Result<PathBuf> {
    Ok(Path::new(value).to_owned())
}
