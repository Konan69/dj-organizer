# Why Headroom exists

Headroom is for DJs who want to follow a musical idea while they can still hear it. A DJ might happily spend a whole session trying to land one transition. If finding the right edit, setting cues and looking up the technique take the whole session, they never get to find out whether their idea works. The software can take on that preparation and give the DJ more time to develop the judgment and physical skill that performing requires.

The examples below illustrate the intended experience. The final section describes the December 2026 prototype.

## Listening is already part of preparation

The project began with YouTube Music. Adding a song to a playlist on a phone is already a decision about what to play. The downloader and sync carry that choice to the DJ library. A proper rekordbox import serves the same purpose for someone arriving with years of playlists, cues, beatgrids, phrases, ratings and comments. Each piece of work they can bring with them is one less thing to reconstruct.

A listening note might be a sequence of three records, a timestamp where a vocal could loop, or a screenshot of a bootleg with a few syllables describing the rhythm that should follow it. Each is a different stage of the creative process. A DJ can have a precise idea about what comes next while the choice of record is still open. Asking for a title, tag or bar count before saving the idea interrupts the listening that produced it.

Days later, the DJ might remember the rhythm and forget the title. Or they might hear a new record and realize it answers an old note. Keeping the original wording, the version and the point in the audio gives them a way back from either direction. At the decks, they need to hear a few bars leading into that moment and try their idea against it.

Preparation and performance often happen in the same minute. Suppose a DJ thinks of another record while one deck is playing. If the next record has no cues, pausing to count its phrases makes them hold the connection in memory while the music is silent. An agent could find the right edit and cue a passage in the headphones. The DJ chooses when to bring it in, including letting the moment pass.

## The point of sequencing is to perform

A playlist settles which records belong in the crate. It leaves open some of the most interesting decisions. When should the room hear a familiar chorus? How long should an unfamiliar groove develop? If the floor responds to a drop, where can the DJ take it next? The answer can change while people are dancing.

Consider a dance record with a singalong chorus and an instrumental break. The DJ can rehearse two exits from the same record. One gives the room another chorus and follows it with a familiar vocal. The other carries the instrumental into a longer run of dance tracks. Starting a few bars before the decision lets the DJ hear the difference and practice the move. Starting two songs earlier reveals whether the change still feels right after the room has heard several big hooks in a row.

Open-format practice is one way to discover gaps in experience. A carefully prepared set in one style deserves the same support. A DJ booked to play music they know less well needs exposure to how people play those records. An agent could locate the same hook in several sets and cue up the surrounding passages. Hearing what different DJs do before and after it gives the listener choices they can try. Drawing only from the DJ's listening history would keep a whole part of the repertoire out of reach.

## An agent needs evidence and room to experiment

Both the agent inside Headroom and the DJ's external agents should be able to act on the music. They can do substantial work between sessions or quietly while a deck plays. A half-formed musical idea shouldn't require the DJ to supervise each search, identify each version or read a progress feed.

A recorded mix illustrates the research involved. One passage might combine a familiar vocal, another record's instrumental and a particular edit. Tracklists, credits and timestamped comments offer leads. Comparing candidate recordings can establish where the vocal enters. Reconstructing the entrance and moving it a phrase earlier lets the DJ hear how much of the effect comes from timing. If the exact bootleg is still unidentified, the agent can say what the credits establish, play the reconstruction and keep digging. The DJ can already use what they have learned.

An agent can also bring an idea of its own. A DJ who saved a passage for its unusual lead might enjoy a new vocal that answers it. The agent could try the handoff, adjust the gain so the louder track has no unfair advantage, and leave a short audition ready. Replaying a passage, changing an entry point and choosing one version over another all tell the agent something about taste. Context matters. Skipping a record during a warm-up is weak evidence about whether the DJ would want it later in the night.

## Learning happens on the decks

Headroom should help a DJ hear a habit that gets in the way of the performance they intended. Suppose the incoming vocal lands on the downbeat but cuts off the outgoing singer's last word. Play back the attempt with the preceding phrase and let the DJ move the entry. They might hear why an extra bar helps. They might prefer the cut and decide to make the wordplay deliberate. Either outcome gives them something they can recognize and perform again.

DJs also describe a mix in terms of space. A vocal can sit clearly over the first bars of a buildup and become hard to hear as the arrangement fills out. Frequency content, stereo placement, changes in level, rhythmic gaps and decaying reverb can all matter. Waveforms, phrase boundaries and separated parts give an agent evidence about where to listen. A DJ learns what the evidence means by hearing the overlap, changing one thing and trying again.

Generative audiovisuals belong to that same ambition. Imagine a vocal loop leaving a visible trace at each repetition. Holding the loop lets the traces accumulate. Releasing it a bar late changes the visual payoff along with the musical one. A view that helps a DJ understand the space in a mix could also become something they choose to perform with. The prototype work deferred building a visualizer while the foundation was being ported.

## What carries into the next performance

The same mistake calls for different responses during practice and a run-through. When the DJ is working on a double, return to the phrase that slipped and let them try again. During a run-through, keep the moment for later playback and let the DJ find another exit. Recovery is a performance skill. Interrupting every mistake takes away the chance to practice it.

A practice session can end with one transition the DJ can land by ear, one unfamiliar record they feel comfortable playing, and an experiment they want to revisit. Next time, a recording of their attempt can restore a decision that a saved track order alone would lose. When judging a feature, ask what the DJ can now hear or perform, what the agent can prepare in the background, and which musical choice the DJ gets to practice making.

## Where the prototype stands

At commit `6d9cf65`, the Windows prototype has a native Rune UI and an in-process Rust backend. Library, Set, Studio and Learn carry forward playlist membership, saved set order, transition notes, rehearsal state and reference videos. Studio reads waveform, cue, beatgrid and phrase data from rekordbox. Its audition code changes deck volumes. The player can draw EQ curves that it does not yet apply to the audio. [Set preparation](../ui/crates/backend/src/prep.rs) · [Studio playback](../ui/src/views/studio/playback.rs) · [Prototype limitations](../HACKS.md)

The port addressed an import bug that could replace saved sets with a blank draft. The Windows verification used a copy of a library, while the existing YouTube Music sync continued to serve the earlier install. Local-first means DJs can start with their files and existing analysis. Remote research, compute and sync also have a place. Whether the DJ eventually performs inside Headroom is open. The planned OpenCode 2 integration and external agent access are further work at this revision.

The reference products illustrate different decisions. DJ.Studio showed tempo and key warnings between neighbouring tracks. DaJent grouped tracks by phases of a set, such as opening or closing. The djay Pro research showed phrase alignment across decks and a separate library sort by sound. A musical phrase is a span of bars inside a track. A set phase can cover many tracks. Browsing passages and matching the phrase shapes of two tracks are two possible ways to support phrase-aware prep. The choice remains open.

Full rekordbox import, phrase-aware prep, pair badges and dB leveling are near-term product interests. Track energy ratings have lower priority, and automatic vibe tagging can wait. Competitor feature maps help explain what has been tried. The reason to take an idea further is what it lets a DJ do with the music.
