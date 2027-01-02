# Loom audio

Sound effects, music and positional sound for Loom documents and games: the `.sound` and `.audio` modifiers and `audio.*` actions, the engine behind them, trust limits, the payload format and how plugin sounds are decoded.
Read it when a document plays sound, when you tune voices or spatial audio, or when a host supplies sounds. The syntax summary is the [audio](../Sources/LoomCompiler/Docs/audio.md) topic (`loomc docs audio`).

Related pages: [Game core](game-core.md) (game loop and pause), [Loom3D](loom3d.md) (the camera as listener), [Security model](security.md) (trust levels).

`LoomAudio` is a SwiftPM target in this package. The sound of a page lives in Rust, once for all systems: `rust/bridge/src/page/audio.rs` reads the modifiers and actions of a page, `rust/bridge/src/sounds.rs` loads and keeps the clips, and the crate `rust/audio-mixer` holds the sessions, voices, music and the mix. The system gives only the [sound card](#sound-card). The Swift target says which sounds a program has and whether its page may be heard, and on macOS it pulls the mix. `LoomAudioPayload` is the PCM payload format that untrusted audio is decoded into; its container decoders run in the dependency-free Rust crate `rust/audio-payload`, with the Swift target keeping only the public payload value and bridge adapter. The host installs `LoomAudio` once with `LoomAudio.install()`, next to `Loom2D.install()` and `Loom3D.install()`.

## Syntax

```swift
import audio
state level = 1
state paused = false
state speed = 0
state jumps = 0

Physics {
    Circle().fill(.accent).frame(width: 24, height: 24).body(.dynamic).id("hero")
        .sound("builtin:engine", loop: true, volume: 0.6, pitch: 0.8 + speed / 20)
    Rect().fill("orange").frame(width: 40, height: 40).id("coin").sound("builtin:coin", trigger: level)
}
.audio(music: level == 1 ? "builtin:music1" : "builtin:music2", crossfade: 2, paused: paused, listener: "hero")

on collide(a, b, speed) { audio.playOn(a, "builtin:hit", min(1, speed / 400)) }
on key(code, down) { if code == "space" && down { jumps += 1; audio.play("builtin:jump", 0.8, 0, 1 + random(jumps) * 0.1) } }
```

- `.sound(name, loop:, volume:, pitch:, pan:, playing:, trigger:, spatial:, range:, voices:, fade:)` on any view or 3D node is an emitter. With `loop: true` it plays while `playing` is true and stops with a `fade` when it turns false or the view goes away; `volume` and `pitch` follow state every frame. Without `loop` it is a one-shot played when the view appears and every time `trigger` changes. `spatial: true` (the default) places it at the view or node relative to the listener; `voices` caps how many copies of this sound play at once (4 by default, the oldest is stolen).
- `.audio(music:, musicVolume:, loopMusic:, crossfade:, volume:, effectsVolume:, paused:, listener:, range:, rolloff:, spatial: .panning | .hrtf, voices:)` once per document configures it: the music track (changing the name crossfades over `crossfade` seconds, `""` fades it out), master, music and effects bus volumes, pause, the listener element or 3D node id, the distance at which positional sound is silent, the attenuation curve and the voice limit (clamped to the trust limit).
- `import audio` actions: `audio.play(name, volume?, pan?, pitch?)`, `audio.playAt(name, [x, y] | [x, y, z], volume?, pitch?)`, `audio.playOn(id, name, volume?, pitch?)`, `audio.start(key, name, volume?, pitch?, id?)` (a keyed loop, restarted by the same key), `audio.stop(key, fade?)`, `audio.set(key, volume, pitch?)`, `audio.music(name, fade?, volume?, loop?)`, `audio.stopMusic(fade?)`, `audio.volume("master" | "music" | "effects", value)`, `audio.pause()`, `audio.resume()`, `audio.stopAll()`, `audio.preload([names])`. Queries: `audio.duration(name)` (seconds or `nil` until loaded), `audio.playing(key)`, `audio.voices()`.
- Sound names: `builtin:blip`, `builtin:coin`, `builtin:jump`, `builtin:hit`, `builtin:laser`, `builtin:explosion`, `builtin:powerup`, `builtin:step`, `builtin:engine`, `builtin:hum` (effects, synthesised once and cached) and `builtin:music1`, `builtin:music2` (8 s loops) work everywhere. User documents and plugins also use the sounds of their package (`LoomView.sounds`, see [Plugin audio](#plugin-audio)); app-trusted documents of a view without `sounds` also use the host's `LoomAudio.soundLoader`.

## Engine

- One `Engine` serves all pages. A page with `.sound`, `.audio` or `audio.*` gets a `Session` with its voices, two music decks, volumes, limits and fades. After every step and every presented frame the page tells its session which sounds it declares, where they are seen and where the listener is. The session ends with its page, so a page that is closed or replaced is silent at once.
- Clips keep their samples as Float32 at their own rate and channel count. `sounds.rs` keeps at most 24 MiB of them, oldest out first; a clip that plays stays until it ends. The sounds of a host belong to its scope (`LoomAudioAssetSource.audioAssetScope`) and leave with the last page of that scope, the others leave with the last page that has sound. Payloads up to 384 KiB are read at once, larger ones in the background; a one-shot that arrives more than 350 ms late is dropped instead of playing out of time.
- When a session is at its voice limit the oldest voice of the same sound, then the oldest voice overall, is stolen; per-sound limits (`voices:`) are applied first. A stereo clip is mixed down when it plays at a place.
- Music: two decks alternate; a new track starts on the idle deck and both ramp over the crossfade. The built-in tracks resolve their notes per eighth-note block at 120 BPM. Each block contains 12,000 frames at 48 kHz, and the oscillators and envelopes use the original sample clock.
- Positional sound: in 2D views (`Physics`, ordinary views) the listener is the `listener:` element or the view's centre; a voice is panned by its horizontal offset and attenuated with a smoothstep curve to `range` (the view's larger side by default). A body, a view that a camera or a scroll moves and a node of the first `Scene3D` are heard where they are seen. In `Scene3D` the listener is the camera (its eye, forward and up), or the `listener:` node, and voices get quieter with inverse-distance rolloff; with a `range:` (of the sound or of `.audio`) they fade to silence at that distance. `spatial: .hrtf` renders the voices of a `Scene3D` for headphones: through Apple's node on macOS, through [a filter of our own](#binaural-sound-on-linux-and-windows) elsewhere. Everything else keeps the panning.
- Pause: `.audio(paused: true)`, `audio.pause()`, a paused `Physics` / `Scene3D`, and the view being hidden or off screen all pause the session; one-shot end times and fades are shifted so they resume where they were. The card rests 4 s after no session needs it (idle, paused and closed sessions do not) and starts again on demand. Loops and music that can't start yet, because the card doesn't render, stay wanted; one-shots are dropped after 2 s. `audio.stop`, `audio.stopAll`, `audio.set` and a newer `audio.start` of the same key also apply to a sound that is still loading.

### What Rust asks the program

A page asks one question, the function `audio.source`: may this page be heard, what is the scope of its sounds and, when Rust doesn't have a sound yet, what are its bytes. `LoomAudio.install()` answers it from the view's `sounds`, or from `LoomAudio.soundLoader` for app-trusted documents. The bytes are a TGA1 payload and go to `loom_mixer_clip`, at once or later. While a page sounds, the Swift side also says four times a second whether the view is visible and still allowed (`loom_page_audio`).

A sound that isn't there is asked for once. Rust remembers it and asks nothing more, however many frames are drawn, until the name or the source changes. What the program answered (may this page be heard, which scope) is remembered in the same way, so an `audio.duration` or `audio.set` in every frame asks nothing. Before a step of a page that has asked, Swift compares the view's `sounds`, its `audioAllowed` and `LoomAudio.muted` with what it said last. Only when one of them is another does it tell Rust, with the same `loom_page_audio`. Then loops and declared music that were missing, and everything that still loads, are asked for once more from the new source; what the old one answers after that is thrown away. A source has to be a new object when it gets new files. `LoomAudio.muted = true` silences every page, with and without a source; loops go on after it is taken back, music doesn't.

### Sound card

The engine needs three things from a system: start, pause, and whether it renders (`Card` in `rust/audio-mixer/src/engine.rs`). The mix is interleaved 48 kHz stereo Float32. A render call allocates nothing and doesn't wait for the page: what the page asks for lies ready in a mailbox, and when the page is just putting something in, the buffer plays without it and the next one takes it.

- LoomDesktop plays through `cpal` (`Devkit/gpui/src/desktop/audio.rs`). A lost device is opened again; loops and music go on where they were.
- On macOS `SoundCard` pulls. `loom_mixer_sources` says how much is needed: nothing, the mix, or the mix and some lanes. The default output unit fills its buffers with `loom_mixer_render`. With `spatial: .hrtf` each voice of a `Scene3D` gets its own lane, up to 32: Rust renders it in mono with its volume and distance, and an `AVAudioEnvironmentNode` turns it with `.HRTFHQ`. macOS 10.13 and 10.14 can't pull lanes, so there the filter of Rust turns them.

### Mixer

- It mixes every session into interleaved 48 kHz stereo Float32 and ramps gains over 256 frames so that changes don't click.
- A clip that isn't at 48 kHz, or that plays at another pitch, goes through a windowed sinc filter (`resampler.rs`) of 16 samples. At normal pitch, tones up to a third of the clip's rate (15 kHz at 44.1 kHz) keep their level within 0.05 dB, and false tones stay below −80 dB. Closer to half the rate it gets worse: at 17 kHz a tone in a 44.1 kHz clip comes with false tones at −37 dB.
- When a clip has more than 48,000 samples for a second of output (a higher rate or pitch), the filter gets longer, with 20 samples times that ratio. What would fold back below 20 kHz stays below −80 dB. What folds back between 20 and 24 kHz is only weakened, and tones from 15 kHz up get quieter (up to 0.8 dB at 17 kHz and 7 dB at 20 kHz). There is a filter for every eighth of an octave, never wider than the ratio needs. A rising pitch uses the narrower filter from its first frame, and a falling one fades to the wider filter over 256 frames. Up to 1.0027 (4.7 cents) the ratio keeps the filter for normal pitch: high tones stay as loud, and tones from 17 kHz up come with a false tone up to 130 Hz below them (−43 dB at 18 kHz, −24 dB at 20 kHz). Each is built on the calling thread when a clip or pitch first needs it, and takes 16 to 40 KB. The ratio ends at 16 (192 kHz at pitch 4), and beyond that the pitch stops rising. A clip at 48 kHz and normal pitch is copied unchanged.
- A voice that is paused, stopped or given another clip plays on for 256 frames (5.3 ms) while it fades out, or for as many as its clip has left. The player is free at once, and `audio.playing` and the end of a sound don't wait for the fade. A resumed voice fades in from the frame where it was paused. A new clip begins at full level. The memory of an ended voice is freed about a quarter of a second later. The number of ending voices has no limit of its own: a player adds at most one for each block rendered during a fade. Closing a page or losing the card cuts the sound off.

### Binaural sound on Linux and Windows

`binaural.rs` in `rust/audio-mixer` gives each ear its own delay and filter from the angle between the source and that ear. It contains no measured data.

- Delay and head shadow are equations 2 to 5 of C. P. Brown and R. O. Duda, "A Structural Model for Binaural Sound Synthesis", IEEE Transactions on Speech and Audio Processing 6(5), 1998, with the values given there: a sphere of 8.75 cm radius, 343 m/s, αmin 0.1 and θmin 150°. The ears sit at ±90°. The pinna echoes of the paper are left out.
- A sphere sounds the same in front and behind. So a sound behind the ears loses high frequencies on both sides: a first-order shelf at 4 kHz, from 0 dB beside the head to −6 dB straight behind. These two numbers are our own choice, not a measurement.
- Every voice is heard 14 frames (0.3 ms) later than with panning, so that the nearer ear can be early. Direction changes glide over 2048 frames (43 ms), a change between `.panning` and `.hrtf` fades over 256 frames. Distance, rolloff and volumes work as with panning, and a sound in front is about as loud.
- What it can't do: above, below and in front sound alike, nothing is fitted to the ears of the listener, and there is no room. It is meant for headphones. On loudspeakers both ears hear both sides, so use `.panning` there.
- High sounds are up to 6 dB louder at the ear that faces the source, as around a real head. A loud sound beside the head can so peak 3 dB above panning and reach the ±1 limit of the output.
- The delay is interpolated between frames, which costs up to 0.3 dB at 8 kHz, 1.1 dB at 12 kHz and 3.3 dB at 16 kHz.

## Limits

| | untrusted | user | app |
|---|---|---|---|
| Voices per view | 4 | 16 | 32 |
| Maximum volume | 0.5 | 1 | 1 |
| Emitters (`.sound`) | 8 | 64 | 256 |
| Music | no | yes | yes |
| Sources | builtins | builtins, package sounds | builtins, package sounds, registered, loader |

Decoded payload limits (`Limits` in `rust/audio-payload`): `STANDARD` 32 MiB file, 600 s, 240 MiB PCM; `PLUGIN` 2 MiB file, 60 s, 24 MiB PCM; `UNTRUSTED` 512 KiB, 8 s, 4 MiB. Names are 1–200 bytes without `/`, `\` or a leading dot; names that failed to load are remembered so a missing sound costs one lookup.

## Payload format

A TGA1 payload is the only audio data the engine accepts from outside the app: a 16-byte little-endian header (magic `TGA1`, version 1, 1 or 2 channels, a zero byte, sample rate 8000–48000, frame count) followed by planar Float32 samples. `Pcm::parse` in `rust/audio-payload` rejects bad magic, versions, formats, truncated or trailing bytes, payloads over the limits and any sample that is not finite or exceeds ±4. The container helpers (`Container::sniff`, `matches_extension`, `looks_executable`) recognise WAV, CAF, M4A (`ftyp` with an audio brand) and ADTS AAC by their bytes.

## Importing WAVE in a host or decode service

`decode_wave` of `rust/audio-payload` converts one complete little-endian RIFF/WAVE file to planar Float32 without AVFoundation. `Payload::encode` writes the TGA1 bytes. A host calls it from its own Rust library; Swift only passes the bytes on.

Import accepts mono or stereo unsigned 8-bit PCM, signed 16/24/32-bit PCM and IEEE Float32/64. WAVE_FORMAT_EXTENSIBLE accepts PCM or IEEE subtypes with unspecified or standard center / left-right speaker masks. Reduced-precision PCM must be left-aligned with zero low bits. Integer negative full scale maps to −1; float samples retain headroom up to ±4. There is no resampling, downmixing or clipping.

The file must have one `fmt ` chunk before a single nonempty, frame-aligned `data` chunk. Other chunks are skipped with RIFF word padding; frame counts come from the audio bytes, not metadata. The decoder checks file size, rate, channels, duration and expanded payload size (including the TGA1 header) before allocating samples. It rejects incomplete chunks, trailing bytes, unsupported formats and invalid samples.

This is an explicit import API, not fallback detection in `Pcm::parse`. Keep plugin file decoding in the sandbox; only validated TGA1 crosses into playback.

## Importing M4A, AAC, CAF, FLAC, MP3, Ogg Vorbis and AIFF

`decode_file` recognises the container by its bytes and decodes a complete file to planar Float32 in Rust, on every platform. WAVE files go through `decode_wave`.

| Container | Contents |
|---|---|
| M4A | AAC-LC, Apple Lossless; the first sound track of the file |
| ADTS (`.aac`) | AAC-LC, one block per frame |
| CAF | AAC-LC, Apple Lossless (mono or stereo), signed 8/16/24/32-bit PCM and Float32/64 in either byte order with up to 8 channels, as the caller's limits allow |
| FLAC (`.flac`) | 4 to 24 bits per sample, with an ID3v2 tag in front of it or without |
| Ogg (`.ogg`, `.oga`) | Vorbis I: both kinds of floor, all three kinds of residue, coupled channels, blocks of 64 to 8192 samples |
| MP3 | Layer III of MPEG-1, MPEG-2 and MPEG-2.5 at 8 to 48 kHz, with a constant, variable or free bit rate and every stereo mode |
| AIFF and AIFF-C (`.aiff`, `.aif`, `.aifc`) | signed PCM of 1 to 32 bits in either byte order, unsigned 8-bit PCM, Float32/64, A-law and µ-law |

- Mono and stereo only, at the rate of the file. There is no resampling or downmixing, so a rate or channel count outside the limits is refused.
- The silence that an encoder adds before and after the sound is cut as the edit list, `iTunSMPB`, the CAF packet table or the `Info`/`Xing` frame of an MP3 says. ADTS and an MP3 without that frame keep it.
- HE-AAC and HE-AAC v2, marked in the setup or only carried in the packets, are refused with `badFormat`, so that a host can hand them to a decoder that plays them whole. Limits with `high_efficiency_core` set play their AAC-LC core at the core rate instead, without the upper half of the spectrum and without parametric stereo, as the limits of add-on sounds do. AAC and Apple Lossless with more than two channels are refused.
- Refused with `badFormat`: AAC Main, SSR and LTP, frames of 960 samples, coupling channels, fragmented and encrypted files, several edits and packets that overlap.
- FLAC: the checksums of every frame header and every frame are compared, and the number of samples if the file names it. Frames have to follow each other without a gap in their numbers. The MD5 sum of the whole sound isn't compared. All other metadata, the seek table included, is skipped. Refused with `badFormat`: 32-bit samples, a format that changes inside the file, Ogg FLAC.
- A FLAC file that doesn't name its number of samples ends with its last frame. Only an ID3v1 tag, an APE tag or zeros may follow. In a file that names it, nothing after the last sample is read.
- Ogg: the first Vorbis stream plays and other streams beside it are skipped. The checksum and the number of every page of the stream are compared, and a chain of several sounds is refused with `badFormat`. The positions in the pages cut the start and the end, as libvorbis does it. A file cut between two pages plays up to there. An Ogg file without Vorbis, such as Opus or FLAC, is refused with `badMagic`. A Vorbis packet that ends early is valid: what is missing is silent. Codebooks may hold 1,048,576 entries and 4,194,304 values together, and a block may join channels up to 8 times, so that a small file can't take the processor for long.
- One damaged packet refuses the whole file, unless it comes after the end of the sound. AAC, MP3 and Vorbis samples past ±4 are cut there.
- An MP3 begins with an ID3v2 tag or a frame, zero bytes before it are skipped. One valid frame at the start is enough, so other data that begins with the same bytes can give a short noise. Layers I and II are refused, with `badMagic` or, behind an ID3 tag, with `badFormat`. ID3 and APE tags are skipped, checksums are not compared.
- Damage does not refuse an MP3: bytes between frames are skipped, the part of a frame that needs data from before a gap or before the start is silent, and a damaged frame plays what its bits say. A file cut out of a longer one therefore starts with silence. When mono and stereo frames follow each other, the mono ones play on both sides.
- AIFF: a rate that isn't a whole number, such as the 22254.5 Hz of old Mac sounds, is rounded. If the file ends early, the whole frames that are there are kept, and a damaged chunk behind the sound is ignored. Refused with `badFormat`: IMA 4:1, MACE, QDesign and other compressed types.

Decoding stops at the end that the container names. The limits also apply to the silence before the sound, so at most twice the allowed length is decoded and only the sound is kept. This is still a parser of foreign bytes: decode the files of plugins in the sandbox, as below.

## Plugin audio

A plugin package may contain `.wav`, `.caf`, `.m4a` and `.aac` files under `assets/`. Each file must be at most 2 MiB, sniff as its extension's container and not look executable; a package carries at most 32 sounds and 6 MiB of audio (48 MiB decoded), or 64 sounds and 12 MiB (96 MiB decoded) when it declares plugin engine 1.8.0. Using sounds needs the `audio` permission in the manifest.

The files are never decoded in the process that plays them. At import the host sends each one to a sandboxed decode service with no network and no file access. The reference host's service decodes it with this crate and its own WAVE reader, takes 8 to 192 kHz, resamples what is above 48 kHz, mixes more than two PCM channels to stereo, refuses AAC and Apple Lossless with more than two channels, plays only the core of HE-AAC and replies with a TGA1 payload; it decodes one file at a time (at most 4 queued), with a 10 s watchdog that exits the process. The host validates the reply again with `Pcm::parse` and the `PLUGIN` limits before storing it, so a compromised service can only produce a valid, bounded PCM buffer. The reference host writes each validated payload once to a per-plugin cache file named by the source file's SHA-256 and hands the engine the file mapped read-only, and the engine copies the sounds that play; a later launch maps the cached file (validated again) instead of decoding, and removing the plugin deletes its cache.

At runtime the package's payloads are the view's `sounds` (`LoomAudioAssetSource`); a plugin without the `audio` grant gets no sound source, and its `audio.*` calls and `.sound` / `.audio` modifiers are rejected at validation.

## Tests

- `cargo test --manifest-path rust/Cargo.toml -p loom-audio-payload`: portable import of WAVE, M4A, AAC, CAF, FLAC, MP3, Ogg Vorbis and AIFF, format and sample validation, damaged files, mutated payloads, and budget boundaries.
- `cargo test -p loom-audio-mixer` in `rust/`: sessions (limits, stealing, fades, music, pause, a card that starts late or is lost), the mix of up to 11 voices, the filter and both ears against their formulas, bit by bit, the ends of paused and stopped voices, loops, pitches and rates, and binaural voices against the exact solution for a plane wave around a rigid sphere.
- `cargo test -p loom-bridge --lib -- audio:: sounds::` in `rust/`: the sound of a page (actions, emitters, triggers, trust, places and listeners), files that arrive late, and pages that are hidden, replaced or closed.
- `swift test --filter LoomAudioTests` at the repository root on macOS: the compiler, the mix that the card pulls, binaural voices through Apple's node, and a page that is replaced or closed.
- Demo gallery ([tools/demo.md](tools/demo.md)), Audio section: **Sound effects**, **Music and crossfades**, **Positional sound in 2D**, **Positional sound in 3D**, **Pause with the game**.

## Rules and pitfalls

- The host must call `LoomAudio.install()`; without it `.sound`, `.audio` and `audio.*` do nothing.
- Use `.audio(...)` once to configure the whole document. Attach it to the outermost view.
- A one-shot `.sound` plays when the view appears and whenever `trigger` changes; it does not replay on re-render. A looping `.sound` plays while `playing` is true.
- Trust limits clamp silently: untrusted documents get 4 voices, volume at most 0.5, 8 emitters, built-in sounds only and no music; voices past the limit steal the oldest voice of the same sound, then the oldest overall. `.audio(voices:)` can only lower the limit.
- Package sounds need the `audio` permission; without it a plugin's audio calls and modifiers fail validation.
- Sound names are 1–200 bytes without `/`, `\` or a leading dot. A name that failed to load is remembered and stays silent; `audio.duration(name)` loads the clip like a sound that plays and returns `nil` until that is done, and a one-shot that arrives more than 350 ms late is dropped.
- Sound pauses with the view: hidden or off-screen views, a paused `Physics` or `Scene3D`, `.audio(paused: true)` and `audio.pause()` all pause it and resume where it was.
- 2D spatial sound pans by horizontal offset from the listener and fades out at `range` (default the view's larger side); in `Scene3D` the listener defaults to the camera.
