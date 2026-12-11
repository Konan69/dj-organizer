mod gpu;
mod show;

use std::path::{Path, PathBuf};

use analyze::visual::{Moment, Score};
use anyhow::{Context, Result, ensure};
use gpu::Renderer;

type Frame = [[f32; 4]; 23];

fn place(frame: &mut Frame, index: usize, m: Moment, gain: f32, eq: [f32; 3], filter: f32) {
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
    let cue = 17 + 3 * index;
    frame[cue..cue + 3].copy_from_slice(&[m.from, m.to, m.motion]);
}

pub fn run(args: impl Iterator<Item = std::ffi::OsString>) -> Result<()> {
    let mut args = pico_args::Arguments::from_vec(args.collect());
    let world: Option<PathBuf> = args.opt_value_from_os_str("--world", path)?;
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
        return show::run(show::Source::live()?, program);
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
            let mut frame = Frame::default();
            frame[0] = [1280., 720., yaw.to_radians(), 0.];
            let moment = score.at(start + f64::from(i) / 30.);
            frame[0][3] = moment.clock[3];
            place(&mut frame, 0, moment, 1., [1.; 3], 0.);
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
