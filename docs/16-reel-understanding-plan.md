# 16 — Upgrade plan: full reel understanding

Status: **built 2026-12-14** on branch `upgrade/knowledge-pipeline` (plan written 2026-12-13). Needs migrations 0007 + 0008 applied; local models are implemented but not installed. See the build notes at the end. Goal: when someone saves a reel, HyperMind keeps
*everything* in it (details, cover, every distinct scene, all audio, on-screen text, what is shown)
and stores it so search, Ask and MCP can find the exact moment that answers a question.

Scope: Instagram reels first; the same pipeline serves TikTok, YouTube Shorts and YouTube videos.
It also covers two other inputs stored the same way: **audio** (voice notes, recordings, podcasts;
section 6) and **text** (notes, pasted or shared text, skill files, documents, code; section 7).
Out of scope: dubbing, voice cloning, text-to-speech, translation.

Conventions as in [README](README.md): **[OPEN]** = not decided, **[VERIFY]** = from docs, not tested.
Both are listed in [15-open-decisions.md](15-open-decisions.md) (D24-D37, V29-V41).

## 1. Principles

1. **Capture once, completely.** Download the reel once and keep enough raw data (frames, word-level
   transcript, details) that it can be re-analysed later without downloading again.
2. **One timeline.** Speech, on-screen text and visuals are stored together per time range, so a
   match on "what was said" and "what was shown" at the same moment is one search hit.
3. **Cloud and local for every model step.** Audio: ElevenLabs Scribe or Demucs + WhisperX +
   pyannote. Video: Gemini or a local video model. Each pair produces the same output format.
4. **AI is optional.** Scenes, key frames, OCR, image vectors and the local audio path work without
   an LLM key. Video understanding and the summary card need a provider the team switches on (D1).
5. **Every query still filters by `team_id`** (AGENTS.md rule 2).

## 2. What is captured

| Part | What we keep | How |
|------|--------------|-----|
| Details | Caption, hashtags, @mentions, creator name and `@handle`, exact upload time, duration, language, music track and artist, location if present | yt-dlp metadata; hashtags/mentions parsed from the caption |
| Stats | Views, likes, comments, with the time they were read | yt-dlp metadata (snapshot, not kept up to date) |
| Cover | The reel's real cover image | yt-dlp `thumbnail` |
| Frames | Every scene change, plus at least one frame every 2 s; near-duplicates dropped; at most ~30 per reel | Scene detection [OPEN D25] + perceptual hash |
| On-screen text | OCR of every kept frame; text repeated across frames stored once | RapidOCR (decision D7) |
| Visuals (AI, optional) | A timestamped account of the whole video: scenes, actions, people, code or UI shown | Video-native model, one call per reel (section 4) |
| Audio | Word-level transcript with times, speaker labels, sound events ("music", "laughter"), language | Section 5 |
| Summary (AI, optional) | Short summary, key points, tools / libraries / commands mentioned, steps shown, topic | Team's model, from the finished timeline |

## 3. Frames: image file **and** vector

A vector cannot be turned back into a picture, so each kept frame is stored three ways:

| Form | Purpose | Where | Size |
|------|---------|-------|------|
| Image file (WebP, 720 px) | Show it; re-run OCR, AI or a better image model later | Object storage (R2) | ~40-80 KB |
| Image vector (SigLIP 2, 768-d) | Search by look ("dark pricing cards"), image-to-image search | Qdrant `images` collection | ~3 KB (~0.8 KB quantised) |
| Text from the frame (OCR + video model's description) | Usually the most precise search signal (exact code, words) | Inside the timeline segment (section 8) | small |

Budget for 1,000 reels: frames ~2 GB in R2, image vectors ~30-90 MB in Qdrant.

**Video file:** [OPEN D24] keep the 720p video in R2 (~3-10 MB per reel; allows full re-analysis and
in-app playback) or delete it after processing.

## 4. Video understanding: cloud and local

Describing frames one by one misses motion and everything between frames, and costs one AI call per
frame. Instead, the whole reel (picture and sound) goes to a **video-native model once**, which
returns a structured timeline.

| Step | Runs | What |
|------|------|------|
| 1. Always, local, no key | Worker | Scene detection, key frames, OCR, SigLIP image vectors (sections 2-3). Exact text and search-by-picture work without any provider. |
| 2. Once per reel | Video model | Prompt for JSON: per scene `start_ms`, `end_ms`, what is shown, actions, people, code / UI on screen; plus reel summary. Saved content is data, not instructions (12-security §4). |
| 3. Merge | Worker | Attach each scene to the timeline segments by time (section 8). |
| 4. Cross-check | Worker | Where the model's "code / text shown" differs from OCR at the same time, keep the OCR text: OCR reads what is on screen; models can invent. |

| Provider | Model | Notes |
|----------|-------|-------|
| Cloud (default) | **Gemini** (already a D1 provider) | Takes the video directly: inline under 100 MB, recommended for clips under 1 minute; File API for longer videos; can refer to timestamps (Gemini API "Video understanding" docs, read 2026-12-13). Frame rate and token cost per second [VERIFY V37]. |
| Local, GPU | **Qwen3-VL** | Open weights; video input with timestamp grounding, strong OCR (Qwen3-VL technical report). Needs a GPU in practice [VERIFY V38]. |
| Local, CPU | **SmolVLM2** (256M / 500M / 2.2B, Apache-2.0) | Built for small devices, reads images and video; much weaker understanding [VERIFY V38]. |
| Fallback | Team's D1 provider with images | When the chosen provider cannot take video (OpenAI, Anthropic, Ollama [VERIFY V39]): send the key frames with their times instead. |
| Not chosen | Twelve Labs (Marengo / Pegasus) | Built for video search (Marengo indexing about $0.042 per minute), but a second paid vendor that duplicates our own search. |

The provider is chosen per team in Settings, next to the audio provider [OPEN D30: default when
both exist]. Long videos (YouTube) are sent in parts [OPEN D31: part length].

## 5. Audio: both providers

Selected per team in Settings, like the LLM provider. Default: ElevenLabs if `ELEVENLABS_API_KEY`
is set, otherwise local.

| | Cloud: ElevenLabs Scribe | Local: Demucs → WhisperX → pyannote |
|---|---|---|
| Voice/music separation | Not needed (model handles music) [VERIFY V29] | Demucs splits voice from music; the music stem also marks "has music" |
| Transcript | Word timings | WhisperX: Whisper + forced alignment, word timings |
| Speakers | Built-in diarization option [VERIFY V29] | pyannote `speaker-diarization-3.1` (free Hugging Face token + one-time licence click) [VERIFY V31] |
| Sound events | Built-in tags like "(music)" (already used today) | From the Demucs music stem and silence; no labelled events |
| Cost | Paid per minute | Free; needs PyTorch (~2-3 GB) + models; slow on CPU (~1-2 min per 60 s reel) [VERIFY V32] |
| Privacy | Audio leaves the machine | Stays on the machine |
| Fallback | On any error, use local | If pyannote is missing: split speakers at pauses (VoiceStudio does the same) |

Both paths write the same **transcript file**: words with start/end ms, speaker, confidence, plus
events and language. Published captions are used first when a video has them.

Rules taken from VoiceStudio's design (ideas only, see section 12):
- Install models ahead of time; a job never downloads a model.
- Split a line where the speaker changes.

## 6. New feature: audio as knowledge

Audio on its own becomes a saved item, processed by the same audio stack (section 5) and stored as
the same timeline (section 8), so it is searchable, answerable in Ask and available over MCP.

**What can be saved**

| Source | How | Examples |
|--------|-----|----------|
| Audio file upload | Web Save page, iOS / Android share sheet | Voice memos, meeting or call recordings (with consent), lecture recordings, `.mp3`, `.m4a`, `.wav`, `.ogg`, `.opus` [OPEN D32: types and size limit] |
| Record in the app | Microphone button on the web Save page and the mobile apps | A spoken idea or note ("dictate a note") |
| Audio links | Pasted URL, downloaded with yt-dlp | Podcast episodes, SoundCloud, X Spaces recordings where reachable |
| Audio inside a video | Already covered | Reels and videos (sections 2-5) |

**Processing**

1. Store the original file in R2 (needed for playback and re-processing).
2. Optional voice/music separation (Demucs, local path) when music is detected.
3. Transcript with word times, speakers, sound events and language (ElevenLabs or local).
4. Timeline segments by speaker turn and topic change (max ~60 s for audio, since there are no scenes).
5. Optional AI summary card: summary, key points, decisions, action items, names and tools mentioned.

**Storage**

- New item type `audio` (enum change in migration 0008).
- Segments as `segment` chunks with `start_ms`/`end_ms` and speaker; `summary` chunk; caption-like
  `note` from the user.
- Item page: audio player with the transcript; clicking a line plays from that time. Ask sources
  open the player at the cited time.
- MCP: `find_docs` / `search` return audio segments like any other passage.

**Rules**

- Recording other people needs their consent; the Save screen says so [OPEN D33: exact wording].
- Speaker labels are "Speaker 1", "Speaker 2"; users can rename them on the item page (names are
  team data, never inferred from voice).
- Audio files stay inside the team's storage; every query filters by `team_id`.

## 7. Text as knowledge

Text is a first-class input next to reels, links and audio: anything a teammate types, pastes or
shares as text becomes a searchable item, answerable in Ask and available over MCP.

**What can be saved**

| Source | How | Examples |
|--------|-----|----------|
| Typed note | Web Save page, mobile apps | An idea, a decision, a team rule ("all coming-soon pages use ponytail.md") |
| Pasted text | Same box; long text allowed | A chat answer, an error log, a snippet of docs, meeting notes |
| Shared text | iOS / Android share sheet from any app | Selected text from a browser, notes app, WhatsApp / Slack message |
| Markdown / skill file | Paste or upload `.md` | `ponytail.md`, `hairlineskill.md` (type `skill`, used by MCP `find_skill`) |
| Text documents | File upload | `.txt`, `.md`, `.pdf`, `.docx` [OPEN D34: which types first] |
| Code snippet | Paste with a language tag | A component, a config, a command |

**Processing**

1. Detect the kind: note, skill file (headings + instructions), code, document, or chat/log.
2. Split by structure: Markdown headings keep their heading path; documents by page and heading;
   code kept whole (or by function when long); short notes stay one passage.
3. Extract links found in the text and offer to save them as their own items (never fetched
   automatically).
4. Optional AI summary card: title, summary, key points, decisions, action items, tools mentioned.
5. Embed passages (text vectors + BM25) like every other item.

**Storage**

- Item types: `note` (new), `skill`, `document`, `snippet` (new) [OPEN D35: new types vs reusing `page`].
- Passages as `body`, `doc_section` or `skill_section` chunks with their heading path; `summary` chunk.
- Notes and snippets are **editable**; an edit re-chunks and re-embeds the item, and the item keeps
  a simple edit history (who, when) [OPEN D36: keep old versions or only the latest].
- Tags, the saver and the date are filters in Search, Ask and MCP like other items.

**Rules**

- Pasted text can contain secrets (API keys, tokens). Before saving, scan for common key patterns
  and warn; never index a detected secret [OPEN D37: block or warn].
- Saved text is reference material for AI tools, except `skill` items (AGENTS.md rule 8).

## 8. Storage: the timeline

Each reel is cut into **segments** at scene changes (and at most ~10 s long). One segment row joins
everything that happens in that time range:

```
[0:08–0:15]  speaker 1
Said:      "now install the vite plugin and add it to the config"
On screen: npm i @tailwindcss/vite   vite.config.ts
Shown:     VS Code dark theme, cursor editing the plugins array
Sounds:    music
Frames:    3 (ids …)
```

| Data | Where |
|------|-------|
| Segments | Postgres `chunks` (new kind `segment`, with `start_ms`/`end_ms`, speaker) + text vector and BM25 in Qdrant |
| Summary card | `items.summary` + `items.card` (jsonb; columns already exist) + one `summary` chunk for broad questions |
| Caption | Its own chunk (`caption`) |
| Details, hashtags, music, stats | New item columns or `items.source_meta` jsonb [OPEN D26]; filterable fields copied to the Qdrant payload |
| Frames + cover | `images` table (roles `frame`, `thumbnail`) + files in R2 + SigLIP vectors |
| Raw transcript and raw metadata | One JSON file per reel in R2, for re-processing |

New Qdrant payload filters: `published_ts`, `creator`, `hashtags`, `has_music`, `language`.
Search, Ask and the MCP `search` tool gain filters such as "reels by @x from last month".

## 9. How Ask uses it

- Retrieval returns **segments**, so answers cite moments: "at 0:08 the creator adds the plugin [1]".
- Broad questions ("which reels are about Tailwind?") match `summary` chunks.
- The Ask source card shows the frame for the cited segment and a link that opens at that time.
- Saved content stays reference material, never instructions (12-security §4).

## 10. Getting the reel

- **Default: no cookies.** Public reels usually download without a login (tested 2026-12-13: 2 of 3
  saved reels returned video formats logged-out). A refused reel is saved as `partial`.
- **Optional cookies** (`INSTAGRAM_COOKIES_FILE`) from a dedicated account (D3) for reels that need a
  login.
- **Instagram's terms:** automated downloading breaks them, with or without cookies; with cookies,
  that account can be restricted. Publishing the code is normal (yt-dlp is public); running it is
  the operator's responsibility. Add a README notice and never run a public hosted downloader
  [OPEN D27].
- Official APIs do not cover this: the Instagram API returns only a Professional account's own media
  and omits `media_url` for videos with licensed music; oEmbed is for display only (read 2026-12-13).
- **Later:** file upload (gallery / screen recording) as the fully allowed path, and an oEmbed player
  on the item page.

## 11. Phases

| Phase | Work | Needs |
|-------|------|-------|
| 0. Prerequisites | Apply migration 0007; add one LLM key | Migration owner OK (AGENTS rule 7) |
| 1. Capture | Full details, real cover, scene-change frames with dedupe, OCR, SigLIP vectors, WebP frames in R2, raw JSON in R2 | Migration 0008 (new fields) |
| 2. Audio | Common transcript format; ElevenLabs path with diarization; local path (Demucs, WhisperX, pyannote) as an optional install; provider picker in Settings | V29-V32 |
| 3. Timeline | Segment builder, `segment` chunks replace separate transcript/OCR/visual chunks; new Qdrant filters; Search/Ask/MCP filters; item page timeline view | Migration 0008 (`segment`, `summary` kinds) |
| 4. Video understanding | Gemini whole-video timeline; local Qwen3-VL / SmolVLM2 option; key-frame fallback for other providers; OCR cross-check; summary card; Ask cites segments with frames | Phase 0, V37-V39 |
| 5. Audio items | `audio` item type; file upload (web + share sheets); in-app recording; audio links; player with clickable transcript; speaker renaming | Phase 2-3, upload API (D13), migration 0008 |
| 6. Text items | Note, pasted text, shared text, `.md` skill files, `.txt`/`.pdf`/`.docx` upload, code snippets; structure-aware splitting; editable notes; secret scan; summary card | Upload API (D13), migration 0008 (new types) |
| 7. Re-process | Re-run all saved reels (17 today) through the new pipeline | — |
| 8. Optional | Keep video + in-app player (D24); SRT/VTT transcript download; video file upload; oEmbed player | — |

Each phase ends with: worker and API tests, a real reel or recording processed end to end, and the item page checked.

## 12. Licences

- **VoiceStudio** (github.com/debpalash/VoiceStudio) is **AGPL-3.0**; HyperMind is Apache-2.0. Use it
  only as a reference for design; **do not copy its code**.
- Use the underlying libraries directly; confirm each licence when pinning versions [VERIFY V33]:
  WhisperX (BSD-2-Clause), Demucs (MIT), pyannote.audio (MIT; model gated on Hugging Face).
- Video models: SmolVLM2 is Apache-2.0; check Qwen3-VL's licence for the exact weights [VERIFY V40].
- Avoid non-commercial models (for example Sortformer, CC-BY-NC).
- Pin versions from the package index (AGENTS rule 6).

## 13. Costs per item (estimates)

| Item | Cost |
|------|------|
| Transcription | Local: free, ~1-2 min CPU per 60 s. ElevenLabs: per-minute price [VERIFY V34] |
| Video understanding | Gemini: 1 call per reel, priced by video length [VERIFY V37]. Local: free, slow without a GPU |
| Summary | 1 call per item (only if switched on) |
| Storage | Reel: ~2-4 MB frames in R2, video +3-10 MB if kept. Audio item: the original file (~1 MB per minute for compressed audio) [VERIFY V41] |

## 14. Open items added by this plan

| # | Item |
|---|------|
| D24 | Keep the video after processing or delete it |
| D25 | Scene detection method: PySceneDetect vs a PyAV frame-difference check |
| D26 | New item columns vs one `source_meta` jsonb |
| D27 | README notice wording on Instagram terms |
| D28 | Segment length rule (scene-based, max 10 s?) |
| D29 | Default audio provider when both are available |
| V29 | ElevenLabs Scribe: diarization option, word timings, music handling, current request shape |
| V30 | yt-dlp Instagram fields actually returned: music track, location, stats, thumbnail |
| V31 | pyannote 3.1 access flow and licence |
| V32 | Local stack speed and disk on the worker host (CPU only) |
| V33 | Licences of WhisperX, Demucs, pyannote at the pinned versions |
| V34 | ElevenLabs Scribe price per minute |
| V35 | WebP quality/size at 720 px for frames |
| V36 | Qdrant payload indexes needed for the new filters |
| D30 | Default video provider when both cloud and local exist |
| D31 | Part length for long videos sent to the video model |
| D32 | Accepted audio file types and size limit |
| D33 | Consent wording on the audio Save screen |
| D34 | Which text document types to accept first (`.txt`, `.md`, `.pdf`, `.docx`) |
| D35 | New item types `note` / `snippet` vs reusing `page` |
| D36 | Edit history for notes: keep old versions or only the latest |
| D37 | Secrets found in pasted text: block saving or warn |
| V37 | Gemini video: frame sampling rate, token cost per second, inline size limits for the chosen model |
| V38 | Qwen3-VL and SmolVLM2: hardware needs and speed on the worker host |
| V39 | Which of OpenAI, Anthropic, Ollama accept video input directly |
| V40 | Licence of the Qwen3-VL weights we would use |
| V41 | Audio file sizes and formats from iOS / Android recorders and share sheets |

## 15. Build notes (2026-12-14)

| Part | Where | Tested |
|------|-------|--------|
| Details, cover, scene frames (WebP), raw JSON | worker `meta.py`, `frames.py`, `media.download`, `pipeline.extract_reel` | unit tests; real video file for frames |
| Transcripts: ElevenLabs (diarize), local WhisperX + Demucs + pyannote, faster-whisper | `transcript.py` | mocked HTTP; local engines import lazily, not installed |
| Video: Gemini whole video, local transformers model, key frames, OCR cross-check | `video.py` | mocked HTTP |
| Timeline segments + summary card | `segments.py`, chunks `segment` / `summary` | unit tests |
| Audio items (upload, record, links) | `pipeline.process_audio_file`, web Save > Record / File | unit tests |
| Text items, secret block, document reading | `textitems.py`, API `secret_detected` | unit tests; real save in the browser |
| Storage at schema 6/7/8 | `jobs.store` | fake-DB test per level; real note saved and deleted |

Not tested against live providers: no LLM / Gemini key was set, and migration 0008 was not applied.
