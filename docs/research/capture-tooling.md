# Capture tooling for README screenshots and GIFs

Resolves #59 (parent map #55). Researched 2026-12-06 on macOS 27.2.1 (dark mode on). Nothing was installed and no capture was run; everything marked **unverified** has to be tried when the assets are actually captured.

## Answer

Use OS tools that already exist for capture, drive the app by hand, and encode with `ffmpeg` + `gifski`:

1. **Stills:** `screencapture -l <windowid> -o -x out.png` on a release build. Retina gives 2x pixels.
2. **GIF source video:** `screencapture -v -V <seconds>` (or QuickTime Player's selection recording), then `ffmpeg` to trim/scale into a Y4M stream.
3. **Encode:** `gifski` at about 1000 px wide, 12-15 fps, tuning quality until the file is under 5 MB. Optional `gifsicle` for a final squeeze.
4. **Install (document only, not done here):** `brew install ffmpeg gifski` (optionally `gifsicle`).

## What is on this machine

Checked locally:

* Present: `screencapture`, `osascript`, `swift`/`xcrun`, `node` 24, `cargo`, Homebrew.
* Absent: `ffmpeg`, `gifski`, `gifsicle`, ImageMagick, `tauri-driver`. Python has no `Quartz` module (no PyObjC route to window ids).
* No release build exists in this worktree yet.

Homebrew formulae (formulae.brew.sh API, 2026-12-06): `ffmpeg` 9.1 (GPL-3.0-or-later), `gifski` 1.34.0 (AGPL-3.0-only), `gifsicle` 1.99 (GPL-2.0-only). They only produce assets and are not linked into the repo, so their licences do not affect KpDbPlanner.

## App facts that shape capture (from the repo)

* Window is 1280x800 logical, min 640x400 (`crates/kpdb-app/tauri.conf.json`); 2560x1600 px on Retina. The existing stills in `docs/preview/` are 1400x830, so they did not come from this route; regenerate for consistency.
* Opening a Project: the first command-line argument is the Project path (`startup_path` in `crates/kpdb-app/src/shell.rs`), e.g. `target/release/kpdb-app docs/preview/shop-project`.
* Theme: a toolbar `theme` button cycles a stored preference; the default follows the OS `prefers-color-scheme` (`darkQuery`, `effectiveTheme` in `frontend/src/main.ts`). Dark/light is therefore the toolbar button or the macOS appearance setting. The preference is persisted, so set it once per run.
* Capture a **release** build (`npm run tauri -- build --no-bundle`, per `docs/perf-results.md`); the debug Rust side is 5-10x slower, which shows in drag GIFs.
* `KPDB_SMOKE` prints the drawn node count and theme at startup (`shell.rs`); usable to assert state in a scripted still, not to drive interaction.

## Capture options

### Stills: `screencapture` (built in)

Local `man screencapture` (macOS 27.2.1) documents: `-l <windowid>` capture a window by id, `-o` omit the window shadow, `-x` no sound, `-R x,y,w,h` rectangle, `-T <seconds>` delay, `-t <format>`, `-C` include cursor, `-S` capture the screen instead of the window. The page itself says the utility "is not very well documented".

* It gives no way to look up a window id. Options: a small Swift script using `CGWindowListCopyWindowInfo` (swift is installed; **unverified**), or `-R` with a rectangle after positioning the window with `osascript` (needs Accessibility permission).
* Screen Recording permission for the terminal is expected on first use (**unverified**, nothing was run).
* Retina: expect native-scale pixels from `-l`; downscale or commit 2x depending on README layout (#61).

### GIF source: screen video

* `screencapture -v` records video, `-V <seconds>` fixes the duration, `-k` shows clicks, `-C` captures the cursor, `-J video` starts interactive capture in video style (man page). The man page does not say whether `-l` combines with `-v` (**unverified**). If not, record a fixed `-R` rectangle or use QuickTime Player's "New Screen Recording" selection.
* `ffmpeg -f avfoundation`: the documented options are `-list_devices true`, `-framerate` (default `30000/1001`), `-pixel_format` and `-capture_cursor` (default 0), with examples `ffmpeg -f avfoundation -list_devices true -i ""` and `ffmpeg -f avfoundation -i "0:0" out.avi` (ffmpeg-devices, avfoundation). The doc does not describe screen capture specifically, so how screens appear in the device list is not confirmed by the source. Prefer `screencapture -v` for recording and use ffmpeg only for processing.

### Driving the app

* Baseline: the author drives the app by hand, one take per GIF, with `-k` and `-C` for visible clicks.
* Automation: the Tauri v2 WebDriver page says `tauri-driver` used directly supports "only Windows and Linux" on desktop, that macOS goes through an embedded WebDriver service (`@wdio/tauri-service`, which "supports macOS"), and that a CrabNebula fork needs a paid API key on macOS (https://v2.tauri.app/develop/tests/webdriver/ and the webdriverio example page). That is more setup than 4-6 GIFs justify and is **unverified** on this app. Not recommended.
* Determinism instead comes from a fixed Project path argument, the default window size, an explicitly set theme and a written storyboard (#61).

## Encoding to a GIF under about 5 MB

### gifski (recommended)

From the gifski README and CLI source (https://github.com/ImageOptim/gifski):

* Install: `brew install gifski`, `cargo install gifski`, or binaries from GitHub releases.
* Input: PNG frames, a Y4M stream (`ffmpeg -i video.mp4 -f yuv4mpegpipe - | gifski -o anim.gif -`), or video only if built with the optional `video` feature (not default).
* Options (defaults per `gifski.rs`): `-r/--fps` (videos default to 20), `-W/--width` and `-H/--height` (maximums; default limit about 800x600), `-Q/--quality` (default 90), `--motion-quality`, `--lossy-quality`, `--fast`, `--extra`, `--repeat` (0 loops forever, the default), `--fast-forward`, `--bounce`.
* Size levers per the README: reducing dimensions has the biggest effect; lower `--quality`; lower `--lossy-quality` makes output grainy but smaller; lower `--motion-quality` can smear. "GIF compresses poorly." gifski may downsize high-resolution input on its own, so pass `--width` explicitly.
* Licence AGPL-3.0-or-later; irrelevant for generating assets.

### ffmpeg palette route (fallback)

`ffmpeg` has `palettegen`/`paletteuse` filters plus `fps` and `scale` (they appear in the ffmpeg-filters table of contents). The fetched page was truncated before those sections, so options and examples were **not read from the primary source**; read https://ffmpeg.org/ffmpeg-filters.html#palettegen before use. Expect gifski to look better at the same size.

### gifsicle (optional last pass)

Homebrew lists `gifsicle` 1.99. Its flags (`--optimize`, `--lossy`) were not checked against its manual (**unverified**); only needed if gifski misses the budget.

### Size budget (unverified)

No sizes were measured. Starting point: 8-12 s at 12-15 fps and about 900-1000 px wide (flat-colour boxes and lines palette well). Reduce width first, then fps, then `--quality`/`--lossy-quality`. If a GIF cannot reach 5 MB without visible damage, shorten the storyboard.

## Recommended pipeline

Prerequisites (for the capture hand-off, not run now): `brew install ffmpeg gifski`; grant Screen Recording (and Accessibility if `osascript` positions windows) to the terminal; choose the theme with the toolbar button.

```sh
# 0. release build, once (see docs/perf-results.md)
cd crates/kpdb-app && npm ci && npm run tauri -- build --no-bundle && cd ../..

# 1. launch on the public demo Project
target/release/kpdb-app docs/preview/shop-project &

# 2. still, by window id (id via a small Swift CGWindowList helper; unverified)
screencapture -l "$WID" -o -x docs/media/overview-dark.png

# 3. GIF: record, then encode
screencapture -v -V 12 -k /tmp/take.mov
ffmpeg -i /tmp/take.mov -vf "fps=15,scale=1000:-1" -f yuv4mpegpipe - \
  | gifski --fps 15 --width 1000 --quality 85 -o docs/media/overview.gif -
ls -l docs/media/overview.gif    # target < 5 MB
```

Repeat per theme if the README ships both (`<picture>` vs one theme is an open question on the map).

## Open points to settle at capture time

1. Does `screencapture -v` accept `-l` for one window? If not, fixed `-R` rectangle with the window placed by `osascript`.
2. Does the Swift window-id helper work under Screen Recording permission?
3. Real GIF sizes at the chosen width and fps, per storyboard.
4. Commit 2x stills or downscale (README layout, #61).
5. ffmpeg palette and gifsicle flags if gifski is rejected.

## Sources

* `man screencapture`, macOS 27.2.1 (local).
* gifski README: https://raw.githubusercontent.com/ImageOptim/gifski/main/README.md
* gifski CLI definition: https://raw.githubusercontent.com/ImageOptim/gifski/main/src/bin/gifski.rs
* ffmpeg avfoundation: https://ffmpeg.org/ffmpeg-devices.html#avfoundation
* ffmpeg filters (truncated in fetch): https://ffmpeg.org/ffmpeg-filters.html
* Tauri v2 WebDriver: https://v2.tauri.app/develop/tests/webdriver/ and https://v2.tauri.app/develop/tests/webdriver/example/webdriverio/
* Homebrew formula API: https://formulae.brew.sh/api/formula/ffmpeg.json (and gifski, gifsicle)
* Repo: `crates/kpdb-app/tauri.conf.json`, `crates/kpdb-app/src/shell.rs`, `crates/kpdb-app/frontend/src/main.ts`, `docs/perf-results.md`.
