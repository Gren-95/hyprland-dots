# dots-player: the dots' own media player, replacing mpv

> The player has since moved from `apps/player` to its own repo and is called unreel now: <https://github.com/Gren-95/unreel>.

Date: 2026-12-30 · Status: approved by the owner (2026-12-30)

"Owner" marks what the owner asked for or agreed to. "Call" marks a choice made in this document that they can overrule.

## Intent

The owner wants a media player of their own to replace mpv, written in Rust, made the way the other dots apps are, and
working with the media keys. They have not named a specific complaint about mpv, so the target is: everything the
current mpv setup is used for, with proper on-screen controls in the look of the dots.

## Goals

- Opens video and audio files, from the file manager and the command line.
- Media keys, the day panel's media card, the lock screen and the idle hold work with it, with no change to them.
- Takes over background music (`Super+Shift+M`, `Super+Shift+K`, the `music` fish function).
- Hardware decoding on the Intel iGPU, with software decoding when the hardware cannot do a format.

## Not in the first version

- yt-dlp and other web links (a later version; until then mpv does it).
- Avoiding the copy of each frame through memory (later; see Performance).
- HDR output (HDR files are still shown, converted), video filters, scripting, a media library, network streams, picture-in-picture.

## What would make it a failure

- Stutter or audio drifting from the picture on ordinary 1080p files.
- Removing mpv, or changing file associations, before the owner says the new player is good enough.

## Constraints

- `apps/player`, crate and binary `dots-player`, edition 2024, iced 0.14, `dots-icons`, MIT, `publish = false`,
  the same release profile and `rustfmt.toml` as `apps/annotate`.
- Owner-approved Rust dependencies: the `gstreamer` family (`gstreamer`, `-app`, `-video`, `-pbutils`, `-tag` as
  needed) and `mpris-server`. Crates already in the other apps' trees may be named directly. Others need asking.
- Owner-approved Fedora packages: `gstreamer1-devel` and `gstreamer1-plugins-base-devel` (build),
  `gstreamer1-plugin-libav` (more formats, and software decoding).
- Colours, accent and font follow `apps/annotate/src/style.rs`; the accent comes from the shell's settings store.

## Approaches

| Way | Trade-off |
|---|---|
| **GStreamer under an iced app (picked, owner)** | mpv is really gone; hardware decoders are already installed. Styled subtitles, links and frame timing need care |
| mpv's library under an iced app | Same playback as today, but still mpv underneath |
| FFmpeg directly | Most control; sync, audio output, seeking and subtitles all written by hand |

There is no pure Rust route: no mature H.264/H.265 decoder was found.

### What the throwaway test showed (2026-12-30, single runs)

iced plus GStreamer with `playbin3` and an `appsink`, hardware decoding in every case, no long gaps between frames.

| Clip | Test player | mpv |
|---|---|---|
| 2720x1530, 30 fps, H.264 | 17% of one core | about 8% |
| 4K 60 fps, H.264 | 41% | about 11% |
| 4K 24 fps, H.265 10-bit | 20% | about 10% |

Not tested: audio sync, subtitles, seek speed.

`iced_video_player` was used for the test but is not a dependency of the app (call): it needs a video track, refuses
files with an unknown frame rate, panics on some state errors and shows 10-bit video as 8-bit. The app gets its own
widget; that crate (MIT or Apache-2.0) is the reference for the shader, with credit where code is taken.

## Parts

| Part | Does | Depends on |
|---|---|---|
| Playback | One GStreamer pipeline: open, play, pause, seek, speed, volume, tracks; sends events (position, tracks, tags, end, error) | GStreamer only, no iced |
| Video widget | Draws the newest frame, keeps aspect ratio, black around it | iced/wgpu |
| Playlist | Order, shuffle, repeat, next and previous | nothing |
| MPRIS | Shows state on the session bus, turns its calls into the same commands the keys use | mpris-server |
| Resume | Remembers positions | files |
| Window | Controls, keys, drag and drop, on-screen messages | all of the above |
| Background music | The same playback, playlist and MPRIS without a window | no iced window |

Keys, buttons and MPRIS all produce one command type, handled in one place, so they cannot behave differently.

## The window

```
┌──────────────────────────────────────┐
│                video                 │
│  Holiday.mkv                         │
│  ━━━━━━━━━●──────────  12:04 / 48:10 │
│  ⏮  ⏯  ⏭   🔊 ━━●─    CC  ♪  1x  ⛶   │
└──────────────────────────────────────┘
```

- No title bar. The controls lie over the bottom of the video and fade out, with the pointer, 2 seconds after the mouse
  stops (call). They stay while paused, while a menu is open and for audio files.
- CC and ♪ list the subtitle and audio tracks; 1x lists speeds. Each hides when there is nothing to choose.
- Click plays or pauses, double click is fullscreen, the wheel changes the volume (call).
- Audio files show the cover art (a note symbol without one), title, artist, album and the playlist.
- A video opens at its own size, at most 90% of the screen, as mpv does now. Audio opens in a small floating window.
- Files dropped on the window replace the playlist and play (call).
- Opened with nothing: an empty window that says to drop a file, with an Open button (zenity, as the settings app does).
- Buttons are labelled in tooltips with their key, and reachable by keyboard.

### Keys (mpv's, so habits carry over)

| Key | Does |
|---|---|
| `Space`, `P` | play or pause |
| `←` `→` / `↓` `↑` | seek 5 seconds / 1 minute |
| `9` `0`, `M` | volume, mute |
| `[` `]`, `Backspace` | speed down or up by 10%, back to normal |
| `,` `.` | one frame back or forward while paused |
| `J`, `V`, `#` | next subtitle track, show or hide subtitles, next audio track |
| `Z` `Shift+Z` | subtitle delay |
| `<` `>` | previous, next in the playlist |
| `F`, `Esc` | fullscreen, leave fullscreen |
| `S` | screenshot |
| `Q` | quit (the position is kept) |

`Tab`, `Enter` and arrows on a focused control act on that control.

## Behaviour

- **Command line:** `dots-player [FILE|FOLDER]...`, `--shuffle`, `--no-window`, `--version`. Bad options print usage and
  exit 2. A folder means every media file under it. One file means only that file (call).
- **Each launch is its own window** (call), as with mpv.
- **Resume:** for videos, saved on quit, on close and every 30 seconds; restored on open; forgotten at the end or in the
  last 5%. Kept in `$XDG_STATE_HOME/dots-player/`, by full path, newest 500. Audio is never resumed.
  mpv's saved positions are not imported.
- **Volume** goes up to 130%, as in mpv, for quiet films (call). It is remembered between launches, but never above 100%.
  The background player keeps its own.
- **At the end** of the last file the window closes, as mpv does now (call). It stays open when paused there or when the
  file failed, so the message can be read.
- **HDR files** (HDR10, HLG) are converted to normal colours for the screen, as mpv does now (call), so they do not look
  washed out.
- **Tracks:** English audio and subtitles are preferred (as `mpv.conf`). A subtitle file whose name starts with the video's
  name, in the same folder, is loaded: `.srt`, `.ass`, `.ssa`, `.vtt`.
- **Subtitles** are drawn from the pipeline onto the picture: styled ones through `assrender`, plain ones in Noto Sans,
  `#fafaf9` with a `#0c0a09` outline.
- **Sound** goes to PipeWire and is not resampled to the display's refresh. Speed changes keep the pitch.
- **Music** plays without gaps between tracks.
- **Screenshots** are PNG of the picture at the video's own size, with subtitles, in the settings app's `shot-dir`, else
  `~/Pictures/Screenshots`, named `<video name>-<HH.MM.SS>.png` (`-2`, `-3` when taken).
- **Errors:** a file that cannot play shows a plain message in the window, and names the missing format when that is the
  cause. In a playlist it is skipped after the message; when nothing in the list plays, playback stops. The background
  player logs to stderr and skips. Never a panic on a bad file.

## Media keys and MPRIS

- Bus name `org.mpris.MediaPlayer2.dots_player.instance<PID>` for windows and
  `org.mpris.MediaPlayer2.dots_player.music` for background music.
- `PlayPause`, `Play`, `Pause`, `Stop`, `Next`, `Previous`, `Seek`, `SetPosition`, `Raise`, `Quit`, `OpenUri` (local
  files only); volume, rate, shuffle, loop.
- Metadata: title (file name without tags), artist, album, length, track id, `mpris:artUrl`. Embedded art is written to
  `$XDG_RUNTIME_DIR/dots-player/` as a file and removed on exit. A `cover` or `folder` picture beside the file is used
  when there is no embedded art.
- `CanControl` is true; `CanGoNext` and `CanGoPrevious` follow the playlist. `PlaybackStatus` is right at all times: the
  idle hold depends on it.
- Without a session bus the player still works, without media keys.
- `Stop` stops and goes to the start; the window stays open. In background music it quits.

## Background music

`music.sh start|stop|toggle` keeps its interface and calls `dots-player --no-window --shuffle ~/Music`. The bus name
`….dots_player.music` is what makes it the only one: a second start sees the name taken and exits 0. `stop` calls `Quit`
on that name, so windows keep playing. No socket, playlist file or `pgrep` is left.

## Fitting into the dots

- `dots.sh setup`: a `setup_player` step like `setup_annotate`, linking `dots-player.desktop`; packages in
  `config/scripts/lib/deps.sh` and `docs/INSTALL.md`.
- Hyprland: a rule in `config/hypr/modules/rules.lua` so windows float, centred, at the size they ask for.
- Docs: `apps/player/README.md` in the style of annotate's, plus ARCHITECTURE, INSTALL, SERVICES, KEYBINDS (and
  `gen-keybinds.sh`), `config/scripts/README.md`.
- New icons go through `apps/icons/vendor.sh`.

### Switching over, in two steps

1. The player is installed next to mpv and offered under "Open with". `music.sh` moves to it once background music is
   verified.
2. Only when the owner says so: video and audio types in `~/.config/mimeapps.list` that point to `mpv.desktop` move to
   `dots-player.desktop` (after a backup of the file), and mpv, `config/mpv` and its mentions leave `dots`.

## Performance

Targets on the owner's laptop (i7 Raptor Lake, Iris Xe, 1920x1200 at 60 Hz): no visible stutter at 1080p and 4K60; CPU no
worse than in the test above; no redraws while paused with the controls hidden. 10-bit video is kept at 10 bits until the
shader (SDR output). Lower CPU use by passing frames to the GPU without a copy is a later version.

## Testing

- Unit tests: playlist, resume rules, time text, command line, key to command, subtitle file matching, MPRIS metadata,
  screenshot names.
- Pipeline tests with clips made by the test itself (GStreamer test sources): open, seek, end, audio only, no frame rate,
  corrupt file, missing file. No sound is played.
- HDR conversion: unit tests of the maths, and an HDR10 and an HLG clip compared with mpv by eye.
- MPRIS tests on a private bus (`dbus-run-session`).
- By hand on the real desktop: sync, seeking, subtitles, the media keys, day panel, lock screen, idle hold, `music.sh`.

## Left to the builder

File layout inside the crate, the pipeline's exact elements, how frames reach the shader, icon choice, spacing, animation
timing, the state file format.
