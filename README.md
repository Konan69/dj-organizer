# Headroom

Headroom (repo name: dj-organizer) is a native app for organizing a music library, preparing DJ sets, and syncing playlists with rekordbox.

For product and agent design decisions, read [why Headroom exists](docs/why.md).
Agents can keep private project context in `.agent-notes/`, a local directory ignored by Git.

## Quick start

For Windows release builds, install Strawberry Perl and add `C:\Strawberry\perl\bin` to PATH. rbox builds SQLCipher with vendored OpenSSL. On Linux, install the `libxkbcommon` development package.

```sh
cargo build --release --manifest-path ui/Cargo.toml
cargo run --release --manifest-path ui/Cargo.toml -- --import-legacy "/path/to/legacy/library.db"
cargo run --release --manifest-path ui/Cargo.toml
```

Skip the import if you are starting a new library. Set `DJ_LIBRARY_DIR` if your music is outside the default `Music/tracks` folder.
