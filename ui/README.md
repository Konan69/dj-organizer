# Native dj-organizer UI
Each tab exposes `view(&State, &Kit) -> El` in `src/views/`.
Read the current library snapshot and player from `State`.
Use `State::request` in a Rune handler to run an `Api` call on the worker.
The completion receives `&mut State` on the UI thread. Use `reload()` to refresh the library.
