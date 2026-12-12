"""Run with python3 playlist_e2e.py <headroom built with --features tooling>."""

import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import wave


binary = Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory(dir=binary.parent) as tmp:
    root = Path(tmp)
    env = dict(os.environ, DJ_DATA_DIR=".")
    env["WSLENV"] = "DJ_DATA_DIR:" + env.get("WSLENV", "")

    def run(*steps):
        script = [dict(step, t=i, wait_s=60) for i, step in enumerate(steps, 1)]
        (root / "input.json").write_text(json.dumps(script))
        subprocess.run([binary, "--size", "1440x900", "--scale", "1", "--fps", "12",
                        "--script", "input.json", "--settle", "--tree", "tree.json", "--snap", "view.png"],
                       cwd=root, env=env, check=True, timeout=60)
        return [el.get("key", "") for el in json.loads((root / "tree.json").read_text())["elements"]]

    run({"focus_key": "unfiled"})
    with wave.open(str(root / "Bravo.wav"), "wb") as clip:
        clip.setparams((2, 2, 48000, 0, "NONE", "not compressed"))
        clip.writeframes(bytes(48000 * 4 * 10))
    con = sqlite3.connect(root / "library.db")
    con.executemany("INSERT INTO tracks(id,path,filename,title) VALUES(?,?,?,?)",
                    [(i, name + ".wav", name + ".wav", name) for i, name in enumerate(["Zulu", "Bravo", "Alpha"], 1)])
    con.execute("INSERT INTO playlists(id,name,sort) VALUES(1,'Source',1),(2,'Destination',2)")
    con.execute("INSERT INTO memberships(playlist_id,track_id,sort) VALUES(1,1,1),(1,2,2),(1,3,3)")
    con.commit()
    con.close()
    source = {"key": "playlist-1"}
    save = {"focus_key": "undo-membership"}
    run(source, {"type": "drag", "x": 480, "y": 250, "dy": 150}, save)
    keys = run(source, {"key": "playlist-decks"}, {"focus_key": "crate-search"})
    assert [k for k in keys if k.startswith("crate-load1-")] == ["crate-load1-2", "crate-load1-3", "crate-load1-1"]
    run(source, {"key": "library-mode-Grid"}, {"hold": "ctrl"}, {"key": "play-2"}, {"hold": ""},
        {"key": "more-track-actions"}, {"type": "key", "name": "Escape"},
        {"key": "queue-selected"}, {"key": "preview-toggle"})
    labels = {el.get("key"): el.get("label") for el in json.loads((root / "tree.json").read_text())["elements"]}
    assert labels.get("play-2") == "Pause Bravo", labels.get("play-2")
    drag = {"type": "drag", "x": 480, "y": 250, "to": "playlist-2"}
    run(source, drag, save)
    run(source, {"hold": "shift"}, drag, {"hold": ""}, save, {"key": "undo-membership"})
    con = sqlite3.connect(root / "library.db")
    rows = con.execute("SELECT playlist_id,track_id FROM memberships ORDER BY playlist_id,sort").fetchall()
    assert rows == [(1, 2), (1, 3), (1, 1), (2, 2)], rows
    con.execute("INSERT INTO playlists(id,name,kind) VALUES(3,'Last night','history')")
    con.execute("INSERT INTO tracks(id,path,filename,title) VALUES(4,'Delta.wav','Delta.wav','Delta')")
    con.execute("INSERT INTO memberships(playlist_id,track_id) VALUES(3,4)")
    con.commit()
    con.close()
    keys = run({"key": "unfiled"})
    assert [k for k in keys if k.startswith("play-")] == ["play-4"], keys
    print("Playlist order, Decks, Grid queue playback, copy, move, undo and No playlist passed.")
