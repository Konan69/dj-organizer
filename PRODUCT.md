# Product

<!-- impeccable:product-schema 1 -->

## Platform

desktop (native Windows first, a single Rust binary on the Rune UI framework; not web, not mobile)

## Users

The primary user is the owner: a self-taught DJ on a Pioneer DDJ-FLX4 controller with rekordbox 7, playing open format and EDM (dubstep, drum & bass, trap, future bass, pop, Afrobeats for specific gigs). He has about an hour a week at the controller, at home, at night, headphones on, the laptop beside the decks. He works through agents in his day job and wants the same here. Other DJs who already have a rekordbox library come later. The design serves the owner first and makes no compromises for them yet (confirmed 2026-12-06).

## Product Purpose

Headroom lets a DJ follow a musical idea while they can still hear it. An agent with a DJ's knowledge does the preparation in the background: finding the right edit, cueing passages, analysing the audio, researching how other DJs play a record, and auditioning ideas against the DJ's own music. The DJ's limited time goes into hearing, choosing and performing. Success means a practice session where the DJ never leaves the decks to dig, ends the hour having landed something new by ear, and carries ideas forward to the next session. Full rationale: `docs/why.md`.

## Positioning

The DJ plays and an agent works alongside, with full control of the app: everything the UI can do, the in-app agent (OpenCode 2) and external agents (MCP) can do too. DJ.Studio, djay Pro and DaJent are tools a DJ operates; Headroom is a standalone DJ app with integrations (including rekordbox import/sync where the DJ's existing cues, grids, phrases and playlists live) and a partner that prepares, pushes back and remembers; whether the DJ ever performs inside Headroom is left open.

## Operating Context

- Practice is often open format: the next record occurs to the DJ *because of* what is playing. Preparing and playing happen in the same minute.
- Ideas start away from the decks: listening notes on a phone (a sequence of three records, a timestamp, a few syllables describing a rhythm), saves in YouTube Music, mixes the DJ loves.
- Gig prep: a crate for a specific event (e.g. a friend's party mixing Afrobeats, nostalgic pop and EDM), where sequencing and unfamiliar genres are the hard part.
- rekordbox stays installed and in use; the YouTube Music downloader and sync bring new tracks in and must keep working.
- Rooms are dim. The screen is read at arm's length while hands are on the controller.

## Capabilities and Constraints

- Built on branch `poc/rune-ui`:
  - YouTube Music discovery, downloads, and sync
  - in-process rekordbox import and Headroom-owned SQLite analysis store covering playlists, folders, smart lists, history, My Tags, cues, beatgrids, phrases, waveforms, and 3-band EQ curves
  - local audio analysis engine covering beatgrid, downbeats, phrases, key, loudness, and RGB waveform curves, with automatic dB loudness leveling, plus v3 neural analysis: energy on a 1–10 scale, 7-axis vibes, 14-class song sections, vocal and kick activity curves, and mix-in and mix-out cues
  - saved sets with ordering, pair notes, rehearsal state, gap checks, and next-track suggestions
  - Studio two-deck audition with real-time 3-band EQ, beat-synced echo DSP, and loudness auto-gain
  - Decks two-deck FLX4 booth with Pioneer DDJ-FLX4 MIDI input and LED feedback, real-time two-deck audio playback, configurable djay-style layout (Vinyl, CDJ, Compact, or None jogs; Top, Middle, Bottom, or Vertical waveforms), 4-stem separation, live key lock, ±12 semitone key shift and Key Match, EQ and Stems mixer, Cue, Loop, Jump and Stems pads, phrase bars, bar countdown, take WAV recording, transition diagnostics, a bottom crate browser with Key, BPM and Vibes filters, and an AV generative 3D stage with 11 worlds and GPU lyrics
  - Learn two-column mix and take study view with saved YouTube mixes and tutorials, timestamped mix decomposition cross-referenced against the local library (plus audio fingerprint matching through the `decompose_mix` action), send-to-set creation, direct FLX4 deck loading, and recorded take review
  - typed `Action` dispatcher, in-app command bar with OpenCode integration, and local HTTP and stdio MCP server with live deck state
  - current tabs: Library, Set, Studio, Decks (Practice / Perform), and Learn, with a consolidated 56px Decks top bar
- Not built yet:
  - hardware-tested 4-channel split WASAPI routing on Windows
- rekordbox writes and destructive library file changes go through staged plans the DJ applies, with backups and Recycle Bin recovery.
- Terms: a *phrase* is a span of bars inside a track (intro, up, chorus, down, outro). A *phase* is a stretch of a set. They are different things.
- Undecided: how phrase-aware prep should work (browsing passages, matching phrase shapes, or timing mixes to phrase changes); the home screen and how present the agent is. The owner left both to design research.
- Out: timers and "do X tonight" scheduling, CDJ USB export, a beat-grid editor, a panel inside rekordbox (rekordbox has no plugin API).

## Brand Commitments

- Name: **Headroom** (the repo, binary and data folder are still named dj-organizer).
- Speak DJ, not database: "1A → 2A · +4%", "bass swap · 16 bars". Never raw seconds with decimals, coverage counts or internal names.
- Minimal text: no helper sentences under controls; labels are one or two words.
- Anti-references: the previous version of this app (a wall of form fields, 11–13px grey text on black, shouted uppercase labels, debug output used as UI copy, empty panels); admin dashboards; generic AI SaaS. Never present an agent as a chat bubble bolted onto an admin panel.
- Domain references the owner knows and judges against: rekordbox (3-band waveform colours, phrase colours), DJ.Studio (timeline, pair badges), Mixed In Key (Camelot wheel colours), djay Pro.

## Evidence on Hand

- The owner's rekordbox 7.2.14 library (~940 tracks) and YouTube Music library; real playlists, including a 38-track party crate.
- Competitor captures: `~/ref/djstudio-desktop/`, `~/ref/djay-pro-6/`, `~/ref/dajent-mined/` (local only, not in the repo).
- No users besides the owner, no testimonials, no metrics. Don't invent any.

## Product Principles

1. **Flow beats completeness.** Anything that makes the DJ stop the music, leave the decks or hold an idea in memory is the enemy. Prefer one action that keeps the music playing over a screen of options.
2. **The agent does the digging, the DJ makes the musical call.** Suggestions, never transitions forced on the DJ. Every agent finding points at audio the DJ can hear.
3. **Learning by doing.** Help arrives attached to the transition the DJ is trying, as something to hear and try, not a tutorial.
4. **Bring existing work along.** The DJ's rekordbox library and listening notes are the starting point, never something to recreate.
5. **Music is the content.** Waveforms, keys, tempos and cover art carry the interface. Controls recede until needed.

## Accessibility & Inclusion

The owner is slightly autistic: predictable layouts, no surprise motion, low noise, little demand on working memory. WCAG 2.2 AA contrast, full keyboard reach (space to preview, arrows between transitions), and key colour is never the only carrier of meaning (the Camelot code is always printed). Respect reduced motion.
