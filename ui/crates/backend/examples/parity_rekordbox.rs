use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, ensure};
use dj_backend::Backend;
use dj_backend::rekordbox::{PlanStep, StoreName};
use serde_json::{Value, json};

fn live(path: &str) -> anyhow::Result<Value> {
    Ok(serde_json::from_str(&live_text(path)?)?)
}

fn live_text(path: &str) -> anyhow::Result<String> {
    let out = Command::new("curl")
        .args(["-sf", &format!("http://localhost:8765/api{path}")])
        .output()?;
    ensure!(out.status.success(), "GET {path} failed");
    Ok(String::from_utf8(out.stdout)?)
}

fn verdict(route: &str, ours: &Value, theirs: &Value) -> bool {
    let same = ours == theirs;
    println!("{route}: {}", if same { "match" } else { "DIFFERS" });
    if !same {
        println!("  ours:   {}", truncate(ours));
        println!("  theirs: {}", truncate(theirs));
    }
    same
}

fn truncate(value: &Value) -> String {
    let text = value.to_string();
    if text.len() > 600 {
        format!("{}…", &text[..600])
    } else {
        text
    }
}

fn text_body(text: &str) -> Vec<String> {
    text.lines()
        .filter(|l| !l.starts_with("# generated") && !l.starts_with("# against"))
        .map(str::to_owned)
        .collect()
}

fn main() -> anyhow::Result<()> {
    let legacy = std::env::args_os()
        .nth(1)
        .context("pass a copy of the legacy database")?;
    ensure!(
        std::env::var_os("DJ_DATA_DIR").is_some(),
        "set DJ_DATA_DIR to the scratch directory"
    );
    ensure!(
        std::env::var_os("DJ_RB_MASTER_DB").is_some(),
        "set DJ_RB_MASTER_DB to a copy of master.db"
    );
    let backend = Backend::open()?;
    backend.import_legacy(Path::new(&legacy))?;
    let mut all = true;

    let started = std::time::Instant::now();
    let ours = backend.stores()?;
    println!("stores took {:?}", started.elapsed());
    let theirs = live("/stores")?["comparison"].clone();
    let groups: Vec<_> = ours.groups.iter().map(|g| json!({"name": g.name, "fs": g.fs, "rekordbox": g.rekordbox, "agree": g.agree, "caseMismatch": g.case_mismatch})).collect();
    let ours_json = json!({
        "totals": {"fs": ours.totals.fs, "rekordbox": ours.totals.rekordbox},
        "missing": {"notInRekordbox": ours.missing.not_in_rekordbox, "rekordboxNotOnDisk": ours.missing.rekordbox_not_on_disk},
        "dangling": {"rekordbox": ours.dangling_rekordbox},
        "available": {"fs": ours.available.fs, "rekordbox": ours.available.rekordbox, "rekordboxReason": ours.rekordbox_reason},
        "groups": groups,
    });
    all &= verdict("GET /stores comparison", &ours_json, &theirs);

    for (store, name) in [(StoreName::Rekordbox, "rekordbox"), (StoreName::Fs, "fs")] {
        let plan = backend.plan(store)?;
        let theirs = live(&format!("/plan/{name}"))?;
        let actions = |actions: Vec<Value>| -> Vec<Value> { actions };
        let ours_actions = actions(plan.actions.iter().map(|a| {
            let (action, playlist, path, to) = match &a.step {
                PlanStep::CreatePlaylist { playlist } => ("create_playlist", Some(playlist), None, None),
                PlanStep::DeletePlaylist { playlist } => ("delete_playlist", Some(playlist), None, None),
                PlanStep::RenamePlaylist { playlist, to_playlist } => ("rename_playlist", Some(playlist), None, Some(to_playlist)),
                PlanStep::Add { playlist, path, .. } => ("add", Some(playlist), Some(path), None),
                PlanStep::Remove { playlist, path, .. } => ("remove", Some(playlist), Some(path), None),
                PlanStep::DeleteFile { path, .. } => ("delete_file", None, Some(path), None),
                PlanStep::EditMetadata { .. } => ("edit_metadata", None, None, None),
            };
            json!({"action": action, "playlist": playlist, "path": path, "toPlaylist": to, "satisfied": a.satisfied, "opIds": a.op_ids})
        }).collect());
        let theirs_actions: Vec<Value> = theirs["actions"].as_array().cloned().unwrap_or_default().into_iter().map(|a| {
            json!({"action": a["action"], "playlist": a["playlist"], "path": a["path"], "toPlaylist": a["toPlaylist"], "satisfied": a["satisfied"], "opIds": a["opIds"]})
        }).collect();
        all &= verdict(
            &format!("GET /plan/{name}"),
            &json!({"pending": plan.pending, "satisfied": plan.satisfied, "actions": ours_actions}),
            &json!({"pending": theirs["pending"], "satisfied": theirs["satisfied"], "actions": theirs_actions}),
        );
        let ours_text = text_body(&backend.plan_text(store)?);
        let theirs_text = text_body(&live_text(&format!("/plan/{name}/text"))?);
        all &= verdict(
            &format!("GET /plan/{name}/text"),
            &json!(ours_text),
            &json!(theirs_text),
        );
    }

    let changes = backend.changes()?;
    let theirs = live("/changes")?;
    let ours_changes = serde_json::to_value(&changes)?;
    let shape = |c: &Value| {
        let names = |v: &Value| -> Vec<Value> {
            let mut list: Vec<Value> = v
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(|p| {
                    json!([
                        p["name"],
                        p["tracks"],
                        p["baseline"],
                        p["staged"],
                        p["added"].as_array().map(Vec::len),
                        p["removed"].as_array().map(Vec::len)
                    ])
                })
                .collect();
            list.sort_by_key(Value::to_string);
            list
        };
        let mut renamed: Vec<Value> = c["playlists"]["renamed"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|r| {
                json!([
                    r["from"],
                    r["to"],
                    r["tracks"],
                    r["added"].as_array().map_or(0, Vec::len),
                    r["removed"].as_array().map_or(0, Vec::len)
                ])
            })
            .collect();
        renamed.sort_by_key(Value::to_string);
        json!({
            "created": names(&c["playlists"]["created"]),
            "deleted": names(&c["playlists"]["deleted"]),
            "modified": names(&c["playlists"]["modified"]),
            "renamed": renamed,
            "deletes": c["deletes"].as_array().map(|d| d.iter().map(|x| x["id"].clone()).collect::<Vec<_>>()),
        })
    };
    all &= verdict(
        "GET /changes playlists+deletes",
        &shape(&ours_changes),
        &shape(&theirs),
    );
    let summary = |s: &Value| {
        json!([
            s["created"],
            s["deleted"],
            s["renamed"],
            s["modified"],
            s["tracksAdded"],
            s["tracksRemoved"],
            s["pendingDeletes"],
            s["clean"]
        ])
    };
    all &= verdict(
        "GET /changes summary",
        &summary(&ours_changes["summary"]),
        &summary(&theirs["summary"]),
    );
    let sorted = |mut lines: Vec<String>| {
        lines.sort();
        lines
    };
    all &= verdict(
        "GET /changes.txt (line multiset)",
        &json!(sorted(text_body(&backend.changes_text()?))),
        &json!(sorted(text_body(&live_text("/changes.txt")?))),
    );

    let tracks = backend.state()?.tracks;
    let mut checked = 0;
    let mut matched = 0;
    let mut statuses: BTreeMap<String, usize> = BTreeMap::new();
    let mut ours_time = std::time::Duration::ZERO;
    for track in tracks.iter().step_by((tracks.len() / 60).max(1)) {
        let started = std::time::Instant::now();
        let result = backend.analysis(track.id);
        ours_time += started.elapsed();
        let ours = match result {
            Ok(analysis) => serde_json::to_value(&analysis)?,
            Err(error) => json!({"error": error.to_string()}),
        };
        let Ok(theirs) = live(&format!("/prep/analysis/{}", track.id)) else {
            continue;
        };
        checked += 1;
        *statuses.entry(ours["status"].to_string()).or_default() += 1;
        let pick = |a: &Value| {
            let round = |v: &Value| v.as_f64().map(|f| (f * 1000.0).round() / 1000.0);
            json!({
                "status": a["status"],
                "duration": round(&a["duration"]),
                "beats": a["beats"].as_array().map(|b| b.iter().map(|x| json!([round(&x["time"]), x["beat"], round(&x["bpm"])])).collect::<Vec<_>>()),
                "phrases": a["phrases"].as_array().map(|p| p.iter().map(|x| json!([round(&x["start"]), round(&x["end"]), x["label"], x["kind"], x["mood"]])).collect::<Vec<_>>()),
                "cues": a["cues"].as_array().map(|c| c.iter().map(|x| json!([x["id"], round(&x["time"]), round(&x["endTime"]), x["kind"], x["index"], x["label"]])).collect::<Vec<_>>()),
                "waveform": a["waveform"]["samples"].as_array().map(|s| s.iter().map(|v| v.as_f64()).collect::<Vec<_>>()),
                "bands": [round(&a["bands"]["rate"]), a["bands"]["low"].as_array().map(|s| s.iter().map(|v| v.as_f64()).collect::<Vec<_>>()), a["bands"]["high"].as_array().map(|s| s.iter().map(|v| v.as_f64()).collect::<Vec<_>>())],
                "issues": a["issues"],
            })
        };
        if pick(&ours) == pick(&theirs) {
            matched += 1;
        } else {
            println!("analysis track {} DIFFERS", track.id);
            for field in [
                "status", "duration", "beats", "phrases", "cues", "waveform", "bands", "issues",
            ] {
                if pick(&ours)[field] != pick(&theirs)[field] {
                    println!(
                        "  {field}: ours {} theirs {}",
                        truncate(&pick(&ours)[field]),
                        truncate(&pick(&theirs)[field])
                    );
                }
            }
        }
    }
    println!(
        "GET /prep/analysis/:id: {matched}/{checked} match, statuses {statuses:?}, ours took {ours_time:?} total"
    );
    all &= matched == checked;
    println!(
        "{}",
        if all {
            "ALL MATCH"
        } else {
            "SOME ROUTES DIFFER"
        }
    );
    Ok(())
}
