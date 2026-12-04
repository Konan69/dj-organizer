use anyhow::{Context, Result, ensure};
use dj_core::action::SetAction;
use dj_prep::handle;
use dj_store::Store;
use serde_json::{Value, json};
use std::{env, fs, path::Path};

fn main() -> Result<()> {
    let dir = env::args_os()
        .nth(1)
        .context("Pass the directory containing the copied databases")?;
    let dir = Path::new(&dir);
    let legacy = dir.join("legacy/library.db");
    let mut store = Store::open(&dir.join("imported.db"))?;
    store.import_legacy(&legacy)?;

    let sets = handle(&mut store, SetAction::ListSets)?;
    let draft = handle(&mut store, SetAction::GetDraft { set_id: None })?;
    let ids = draft["trackIds"].as_array().context("Missing set order")?;
    let seed = draft["seedTrackId"].as_i64().context("Missing seed")?;
    let model = handle(&mut store, SetAction::SuggestionModel)?;
    ensure!(model["source"] == "rekordbox", "{}", model["reason"]);
    let suggestions = handle(
        &mut store,
        SetAction::SuggestNext {
            seed: Some(seed),
            set_id: None,
            local_playlist_id: None,
            playlist_id: None,
            limit: Some(10),
            priority: None,
            allow_half_double: false,
        },
    )?;
    let rows: Vec<_> = suggestions["candidates"]
        .as_array()
        .context("No suggestions")?
        .iter()
        .map(|row| {
            json!({
                "trackId": row["trackId"], "title": row["title"], "score": row["score"],
                "bpm": row["bpm"], "key": row["key"], "cueCount": row["cueCount"],
            })
        })
        .collect();
    ensure!(
        rows.len() == 10,
        "Expected 10 suggestions, got {}",
        rows.len()
    );
    let gaps = handle(&mut store, SetAction::Gaps { set_id: None })?;
    let sheet = handle(&mut store, SetAction::RunSheet { set_id: None })?;
    let playlist = handle(&mut store, SetAction::ExportM3u8 { set_id: None })?;
    fs::write(
        dir.join("rust-run-sheet.html"),
        sheet.as_str().context("No HTML returned")?,
    )?;
    fs::write(
        dir.join("rust-playlist.m3u8"),
        playlist["content"].as_str().context("No M3U8 returned")?,
    )?;
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "sets": sets, "draft": draft, "coverage": model["coverage"], "seed": suggestions["seed"],
            "rows": rows, "gaps": gaps["gaps"],
        }))?
    );

    let pair = format!("{}:{}", ids[0], ids[1]);
    let copied = handle(
        &mut store,
        SetAction::CreateSet {
            name: "Scratch prep".into(),
            from_current: true,
            set_id: None,
            revision: draft["revision"].as_u64(),
        },
    )?;
    let mut doc = copied["draft"].clone();
    let copy_id = doc["setId"].as_str().context("Copy ID missing")?.to_owned();
    ensure!(
        doc["trackIds"] == draft["trackIds"] && doc["revision"] == 0,
        "Copy mismatch"
    );
    doc["notes"] = json!("Set note <check>");
    doc["trackNotes"][seed.to_string()] = json!("Wait for drums");
    doc["transitions"][&pair] = json!({
        "notes": "Check bass & volume", "practiced": true, "rehearsal": "works",
        "mixOut": {"time": 12.5, "label": "Final phrase", "kind": "phrase"},
        "mixIn": null,
        "bars": 16, "preset": "bass-swap", "fx": null, "offsetBeats": -1.5,
        "eq": {"volume": {"mode": "crossfade", "at": 0.5},
               "mid": {"mode": "none", "at": 0}, "high": {"mode": "none", "at": 0},
               "bass": {"mode": "swap", "at": 0.5}}
    });
    let save = |doc: Value| SetAction::SaveSet {
        name: copy_id.clone(),
        doc,
    };
    let saved = handle(&mut store, save(doc.clone()))?;
    ensure!(
        saved["revision"] == 1 && saved["transitions"] == doc["transitions"],
        "Transition document changed"
    );
    let conflict = handle(&mut store, save(doc))?;
    ensure!(
        conflict["draft"] == saved,
        "No current draft returned on revision conflict"
    );
    let sheet = handle(&mut store, SetAction::RunSheet { set_id: None })?;
    let sheet = sheet.as_str().context("No modified run sheet")?;
    for text in [
        "Set note &lt;check&gt;",
        "Wait for drums",
        "Check bass &amp; volume",
        "Mix out: Final phrase at 12.5s (phrase)",
        "Bass swap · 16 bars",
        "Rehearsal: works",
    ] {
        ensure!(sheet.contains(text), "Run sheet missing {text}");
    }
    handle(
        &mut store,
        SetAction::RenameSet {
            id: copy_id.clone(),
            name: "Renamed scratch".into(),
        },
    )?;
    let original_id = draft["setId"]
        .as_str()
        .context("Original set ID missing")?
        .to_owned();
    let reopened = handle(
        &mut store,
        SetAction::OpenSet {
            id: original_id,
            set_id: Some(copy_id.clone()),
            revision: Some(1),
        },
    )?;
    ensure!(reopened["draft"] == draft, "Original draft changed");
    let deleted = handle(&mut store, SetAction::DeleteSet { id: copy_id })?;
    ensure!(
        deleted["draft"] == draft && deleted["sets"] == sets["sets"],
        "Registry did not restore"
    );
    eprintln!(
        "Copy, revision conflict, transition round trip, run sheet, rename, open and delete verified"
    );
    Ok(())
}
