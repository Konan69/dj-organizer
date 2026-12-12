use actions::Action;
use analyze::visual::Score;
use anyhow::{Context, Result, bail, ensure};
use backend::{Backend, Id};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{EMPTY, Renderer, place};

const BUILTIN: &str = "builtin";
const INTERFACE: &str = include_str!("stage.wgsl");

fn revision(backend: &Backend) -> Result<String> {
    Ok(backend
        .visual_revision("active")?
        .unwrap_or_else(|| BUILTIN.into()))
}

fn read(backend: &Backend, id: &str) -> Result<String> {
    if id == BUILTIN {
        return Ok(include_str!("resonance.wgsl").to_owned());
    }
    ensure!(
        id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()),
        "Expected a rehearsal revision or builtin"
    );
    backend.visual_revision(id)?.context("Unknown AV revision")
}

pub(crate) fn active(backend: &Backend) -> Result<String> {
    read(backend, &revision(backend)?)
}

pub fn studio(backend: &Backend, request: &Action) -> Result<Value> {
    let score = |track: Id| {
        let path = backend.audio_path(track).context("Track is missing")?;
        let beats = backend.analysis(track)?.beats;
        Score::read(&path, &backend.models_dir(), &beats)
    };
    match request {
        Action::VisualScore { track } => {
            let s = score(*track)?;
            let active = revision(backend)?;
            let source = if active == BUILTIN {
                None
            } else {
                Some(read(backend, &active)?)
            };
            Ok(json!({
                "duration":s.duration, "bpm":s.bpm, "separated_stems":s.separated_stems,
                "identity":s.identity, "motifs":s.motifs, "cue_count":s.cues.len(),
                "active":active, "source":source, "host_wgsl":INTERFACE,
                "contract":concat!(
                    "Supply fn scene(point:vec2f,weights:vec2f)->vec3f in WGSL. Host code is already present. ",
                    "Return linear RGB. Point is centered in units of image height, Y up. Weights are deck gains normalized to sum to one. ",
                    "view is width, height, yaw radians, distance integrated from the playing music. ",
                    "Per deck clock is seconds, beat number with fraction, phrase progress, distance. Levels are bass, mids, treble, attack. ",
                    "shape is bass, treble, width, pitch center. change is stereo width, recurrence, anticipation, seconds since original. ",
                    "pitch holds C through B. mixer is gain, bipolar filter, low EQ, high EQ. ",
                    "direction interpolates previous and next form (folds, ratio, contour, twist) by motion.x. motion.y is impact, z is color, w is source time. ",
                    "parts.drums is kick, body, tick, exposure. voices is bass, lead, backing, detail. arc is drive, buildup, release, openness. ",
                    "focus is four normalized staging weights. identity is circle of fifths X/Y and low/high beat coherence. ",
                    "trace has 513 stereo samples with delayed mono and low-pass. attacks has 64 recent impulses at 50 Hz, newest first. ",
                    "Optional strand vertex and light fragment draw 1536 additive line strips of 513 vertices. Read their HDR texture and sampler at group 1 bindings 0 and 1."
                )
            }))
        }
        Action::RehearseVisual {
            track,
            seconds,
            yaw,
            wgsl,
        } => {
            ensure!(
                (1..=6).contains(&seconds.len()),
                "Choose one to six sample times"
            );
            let s = score(*track)?;
            ensure!(
                seconds.iter().all(|&t| t >= 0. && t < s.duration),
                "Sample time outside the track"
            );
            let program = match wgsl {
                Some(source) => source.clone(),
                None => active(backend)?,
            };
            let mut renderer = Renderer::new(None, &program)?;
            let mut samples = Vec::new();
            let mut images = Vec::new();
            for &time in seconds {
                let moment = s.at(time);
                let mut frame = EMPTY;
                frame[0] = [448., 252., yaw.unwrap_or(0.).to_radians(), moment.clock[3]];
                place(&mut frame, 0, &s, moment, 1., [1.; 3], 0.);
                images.push(STANDARD.encode(renderer.png(&frame)?));
                samples.push(moment);
            }
            let id = if program == include_str!("resonance.wgsl") {
                BUILTIN.into()
            } else {
                let hash = Sha256::digest(program.as_bytes());
                let id: String = hash.iter().map(|b| format!("{b:02x}")).collect();
                if wgsl.is_some() {
                    backend.store_visual_revision(&id, &program)?;
                }
                id
            };
            Ok(json!({"revision":id,"samples":samples, "images":images}))
        }
        Action::SelectVisual { revision: id } => {
            read(backend, id)?;
            let previous = revision(backend)?;
            backend.store_visual_revision("active", id)?;
            Ok(json!({"previous":previous, "next_launch":id}))
        }
        _ => bail!("Expected a visual action"),
    }
}
