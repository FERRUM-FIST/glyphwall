<img src="assets/logo.png" width="128" alt="GlyphWall logo">

# GlyphWall

Turns pictures, GIFs and videos into live wallpapers made of letters, and costs as close to nothing as
possible while doing it.

The daemon has no video decoder. Pictures and videos are converted ahead of time into small `.gwall`
files that hold glyph numbers instead of pixels, and one GPU pass turns those numbers into a picture.
When nobody can see the desktop, nothing is drawn at all.

[![Buy me a coffee](https://img.shields.io/badge/Donate-Buy%20me%20a%20coffee-ffdd00?logo=buymeacoffee&logoColor=black)](https://buymeacoffee.com/ferrumfist)

![Turning a picture into a letter wallpaper](assets/screenshot.png)

## Download

**[Get the latest release](https://github.com/FERRUM-FIST/glyphwall/releases/latest)** for Windows 11 (64-bit) and run
`GlyphWall-Setup-<version>.exe`. It installs for your account only, so it needs no administrator rights, and
GlyphWall can be removed again under **Installed apps**. If you would rather not install, take the zip, unzip it
and run `glyphwalld.exe`. Neither is code-signed, so if Windows SmartScreen warns you, choose **More info**, then
**Run anyway**.

From 1.1.0 on, a downloaded copy keeps itself up to date: once a day it asks GitHub for a newer release, checks
the download against its SHA-256 and swaps the programs, restarting the wallpaper. Untick **Update
automatically** in the tray menu to stop that, or run `glyphwall update` by hand. Copies built from source are
never replaced.

To publish a release: raise `version` in `Cargo.toml` and push a tag `v<version>`. GitHub builds the installer, the
zip and `latest.txt` from that commit, records where they came from and leaves a draft release to publish. A
download made this way can be checked with `gh attestation verify <file> --repo FERRUM-FIST/glyphwall`.
`powershell -File tools\release.ps1` makes the same three files on your own machine.

## Build

For Windows 11. Needs Rust 1.95 or newer with the MSVC toolchain, and nothing else: shaders are compiled
by the compiler that ships with Windows.

```powershell
cargo build --release
```

The optimisation flags live in `Cargo.toml` (fat LTO, one codegen unit, `panic = "abort"`, stripped symbols;
speed for the code that runs per pixel or per frame, small size for the rest), so no extra flags or environment
variables are needed. The result is

| File | Purpose |
|---|---|
| `target\release\glyphwall-ui.exe` | the window |
| `target\release\glyphwalld.exe` | the wallpaper daemon with tray icon |
| `target\release\glyphwall-player.exe` | shows pictures and videos as they are; started by the daemon |
| `target\release\glyphwall.exe` | command line: converter and remote control |

Keep the four in the same folder; that folder is all you need, the rest of `target` can be deleted with
`cargo clean` after copying them elsewhere.

Checks:

```powershell
cargo check --workspace --all-targets
```

```powershell
cargo test --workspace
```

The render tests need a DirectX 12 GPU and the video test uses the H.264 encoder and decoder of Windows.

## Use

Start `glyphwall-ui.exe`. A bar across the top leads to four pages, and shows what is on the desktop with its pause, next and
off buttons. The **Library** shows the wallpaper you point at large and live, with **Set on desktop**,
**Edit** and **Convert to ASCII**, beside a sheet of all of them:

- **Create**: open or drop a picture, GIF or video, pick a look, adjust characters, size, colours, glow and
  outlines while the preview moves, then press **Set as wallpaper**.
- **Library**: the built-in wallpapers and your own, one click from the desktop. The window opens here.
- **Settings**: six sections for starting and frame rate, wallpapers, mouse effects, break apart, pausing and
  shortcuts.

### Built-in wallpapers

| Name | What it shows |
|---|---|
| `starfield`, `rain`, `ripple`, `synthwave` | flying through stars, falling code, a liquid field, a neon road |
| `aurora` | northern lights over a dark ridge |
| `sea` | a full moon and its path on the waves |
| `fire` | a wide campfire with sparks |
| `donut` | the turning donut of terminal fame |
| `galaxy` | a spiral galaxy, seen at a slant |
| `city` | neon signs and lit windows in the rain, mirrored in the street |
| `wormhole` | falling through a tunnel of text |
| `planet` | a turning planet with clouds, and cities on its night side |
| `blackhole` | a black hole and its turning disk, light bent over the top |
| `sakura` | cherry blossom under the moon, petals drifting |
| `peaks` | mountain ranges at sunset with birds crossing |
| `raindrops` | rain running down a window, town lights behind |
| `jellyfish` | jellyfish pulsing up through dark water |
| `storm` | a thunderstorm with slanting rain and lightning |

All of them are worked out on the graphics card while they run, take no space on disk and react to the mouse.

### Pictures and videos as they are

Open a picture, GIF or video on the Create page and press **Use as it is, no letters**. A copy goes
into the library. The wallpaper program itself holds no decoder: each screen that shows one gets
`glyphwall-player.exe`, which decodes video on the graphics card, rests while the screen is covered
and ends with the wallpaper program. Videos play silently unless given a volume. A 1080p video takes about 130 MB of
memory while it plays, a 4K one about 360 MB; larger than 4K has to be decoded without the graphics
card and can take more than 1 GB.

### Speed, mirroring and sound

Under **Playback** on the Library page, each picture or video can be mirrored, and videos and GIFs slowed or sped
up. Videos are silent unless you give them a volume; the sound stops with the picture whenever the wallpaper rests.
From the command line: `glyphwall tune clip.mp4 --speed 150 --flip on --volume 40`.

### Wallpaper Engine

With Wallpaper Engine in your Steam library, subscribe to wallpapers in its Workshop, then open
**Wallpaper Engine** on the Library page and press **Install**.

| Kind in the Workshop | What GlyphWall can do |
|---|---|
| Video | plays it as it is |
| Scene | only its preview picture: scenes need Wallpaper Engine's own renderer |
| Web, application | nothing; they are never run |

Wallpapers you downloaded some other way: drop their folder onto the window, or use **Add a folder**
in the same list. It may be one wallpaper (with its `project.json`), a folder of many, or just videos
and pictures. The folder is remembered; **Install** copies a wallpaper into the library.

Wallpapers that come as a zip file can be dropped onto the window as they are. The video or picture
inside is taken out and set. A web wallpaper (a page of scripts around a photo) becomes an editor scene: the
photo with GlyphWall's own effects, mouse reactions and clock in place of its scripts, which are not run.

### Editor

The **Editor** page turns a picture or video into a wallpaper of your own. Start from a ready-made
look (showroom, rainy night, snowfall, fireflies, retro film, daydream), then change colour, zoom and
framing, moving light and sun rays, dust, snow, rain, fireflies, film grain, what the mouse does (depth,
spotlight, click ripples, smoothness), a clock and a line of your own words. Undo and redo work. The preview is drawn by
the same code as the desktop. **Save** keeps it in the library as a `.gscene` file with its own copy of
the picture.

Every picture and video set **as it is** also answers to the mouse, following the choice under
Settings (or `mouse = off`). A wallpaper that reacts or moves is redrawn at the frame rate chosen under Settings, up to 60 a second; a
still one with no effects is drawn once.

### Search online

**Search** in the Library looks for pictures on [Wallhaven](https://wallhaven.cc) (safe-for-work only) and NASA's
image library, and **Use it** brings one into the library and onto the desktop. Nothing is requested until you
search, and only your search words are sent. Wallhaven pictures belong to their authors.

### MoeWalls and DesktopHut

**Get more** in the Library opens either site in your browser. Videos and wallpaper zips you download
appear in the same window, each with **Install**. GlyphWall only looks in your Downloads folder; it
does not scrape the sites or download anything itself.

### A wallpaper for each screen

With more than one screen, **Create** and **Library** show **Wallpaper for: All, Screen 1, Screen 2**, and the
**Wallpaper** menu of the tray icon has a submenu for each. Screens are counted from left to right. Choosing for
one screen leaves the others alone; choosing for all of them makes them the same again. When screens differ,
"next wallpaper" changes the one with the mouse pointer on it.

```powershell
.\target\release\glyphwall.exe set fire --screen 2
```

`config.ini` remembers this per monitor (`wallpaper@ID = ...`), so it survives unplugging. Every different
wallpaper costs its own share of memory and drawing; the same one on several screens is kept once.

The wallpaper keeps running when the window is closed. Click the tray icon to get the window back; right-click it
for the menu.

### Break apart and rebuild

From time to time the wallpaper breaks into its characters and puts itself together again:

| Name | What happens |
|---|---|
| `scramble` | a sweep turns the screen into churning text, and the picture settles out of it |
| `fall` | the picture tears into streaks that rain down, and rains back in |
| `slide` | it drains away through the middle, then snaps together from sliced rows |
| `burn` | a line of flames runs down the screen and leaves the new picture behind |
| `mixed` | a different one each time (the default) |

Every 30 seconds by default; choose another pause, or only when the wallpaper changes, or `off`.

### Mouse effects

Pick what happens at the pointer under **Settings > Mouse effects**, in the tray menu under **Mouse effect**, or with
`glyphwall mouse KIND`:

| Name | What happens |
|---|---|
| `all` | each wallpaper's own mix of glow, waves and a slight shift (the default) |
| `spotlight` | a light follows the pointer |
| `ripples` | quick movements send rings across the screen |
| `trail` | a comet tail follows where the pointer has just been |
| `scatter` | letters under the pointer break loose and churn |
| `depth` | the scene only shifts a little |
| `off` | nothing |

### Effect colours

The mouse effects and the break-apart effects each have a colour of their own: **Automatic** or any colour. Set it
in the window or the tray menu, or with `glyphwall mouse --color #ff4fa8` and `glyphwall effect --color #40e0ff`
(`auto` goes back). `depth` moves the scene and draws nothing, so it has no colour.

### Command line

```powershell
.\target\release\glyphwall.exe run
```

| Command | Effect |
|---|---|
| `glyphwall open [FILE]` | open the window, optionally with a picture or video |
| `glyphwall run [--wallpaper X] [--fps N] [--no-tray]` | start the daemon |
| `glyphwall set rain [--screen N]` | a built-in wallpaper or a `.gwall` file, everywhere or on one screen |
| `glyphwall next` | next wallpaper in menu order |
| `glyphwall pause`, `resume`, `toggle` | freeze and continue |
| `glyphwall fps 24` | cap: 10, 15, 24, 30 or 60 |
| `glyphwall cell-size 20` | cell height of the built-in wallpapers, 8 to 64 pixels |
| `glyphwall effect [KIND] [--every SECS] [--color C]` | choose the effect above; with nothing, play it now |
| `glyphwall mouse [KIND] [--color C]` | choose the mouse effect and its colour |
| `glyphwall autostart [on\|off]` | start with Windows; `on --no-tray` starts without the icon |
| `glyphwall status [--watch]` | state, frame rate, memory |
| `glyphwall list`, `info FILE`, `verify FILE` | look at wallpapers |
| `glyphwall cache list`, `cache prune`, `cache clear` | conversion cache |
| `glyphwall reload` | re-read `config.ini` after editing it |
| `glyphwall stop` | quit and give the desktop back |
| `glyphwall restore` | repaint the desktop, should anything ever be left behind |

`--no-tray` skips the icon, its menu and its telemetry timer; control the daemon with `glyphwall`.

### Add wallpapers without the window

Right-click the tray icon, open **Add picture or video** and choose a look:

- **As letters**: ASCII art with a soft glow
- **As Braille dots**: the sharpest
- **As solid blocks**: the brightest and closest to the original

Then pick a PNG, JPG, WEBP, GIF, BMP or video file. Animated GIF, WEBP and PNG files and videos become
animated wallpapers. The conversion runs in a separate low-priority process, and the result
appears by itself when it is ready. It also stays in the **Wallpaper** menu. An
existing wallpaper is never replaced: a second `cat.gif` becomes `cat (2)`. To remove one, switch to another
wallpaper, choose **Show library folder** and delete the file.

### Rest for other things

Beside full-screen apps, covered desktops, battery saver and remote desktop, the wallpaper can rest **while something
else plays sound** and **while a program you name is in front**, under **Settings > Pausing** or with
`glyphwall rest game.exe --sound on`. Both are off until you turn them on.

### Try it first

**Try** on the Library page puts a wallpaper on the desktop for a minute. **Keep it** makes it yours; otherwise the
previous one comes back by itself, also after a restart. The tray menu offers the same, and so do
`glyphwall set NAME --try`, `glyphwall keep` and `glyphwall revert`.

### Icons and several screens

**Settings > General** can hide the desktop icons after 1, 5 or 15 minutes without the keyboard or mouse; they are
back as soon as you are. With more than one screen it can also stretch a picture or video across all of them
(`hide_icons_minutes` and `stretch` in `config.ini`).

### Playlist

**Settings > Playlist** changes the wallpaper by itself every 5, 15, 30 or 60 minutes or once a day, in order or
shuffled, from all wallpapers or only the ones left switched on. The tray menu has it under **Change wallpaper by
itself**, and a covered desktop waits its turn.

```powershell
.\target\release\glyphwall.exe playlist rain fire sea --every 15 --shuffle on
```

### Hotkeys

| Keys | Effect |
|---|---|
| `Ctrl+Alt+Shift+P` | pause or resume |
| `Ctrl+Alt+Shift+N` | next wallpaper |

Change them with `hotkey_pause` and `hotkey_next` in `config.ini` (for example `ctrl+alt+f9`, or `none`), then
run `glyphwall reload`. **Global hotkeys** in the tray menu switches both off. If another program already owns a
combination, the menu and `glyphwall status` say so.

### Start with Windows and cell size

**Start with Windows** in the tray menu adds GlyphWall to your own startup apps, without administrator rights.
Turn it on again after moving the folder. **Cell size** makes the glyphs of the built-in wallpapers smaller or
larger; converted files keep the grid they were made with (`--cell`).

### Convert from the command line

```powershell
.\target\release\glyphwall.exe convert photo.jpg --charset braille --apply
```

```powershell
.\target\release\glyphwall.exe convert clip.mp4 --cell 10x20 --color tinted --tint "#36f28a" --fps 24
```

- `--charset`: `typeset` (the default), `letters`, `full`, `symbols`, `ascii`, `dense`, `blocks` or `braille`
- `--letters "GLYPHWALL"` uses only these characters; `--ramp " .:-=+*#%@"` sets a scale from dark to bright
- `--edges 0..1`: how closely letters follow outlines; `--glow 0..1`: light around the characters
- `--color`: `mono` (one ink on true black, best for OLED), `tinted` (one hue, 256 levels), `full`
- `--cell`, `--canvas`, `--fit`, `--gamma`, `--contrast`, `--invert`, `--start`, `--duration`, `--once`
- `--stability` ignores tiny changes between frames. Higher means smaller files and fewer redraws.

PNG, JPG, WEBP, GIF and BMP are decoded in-process. Video uses `ffmpeg.exe` if it is on `PATH` (or named
by `GLYPHWALL_FFMPEG`), otherwise the codecs built into Windows, which run on the graphics card where they can and on the
processor where not (`--decoder software` insists on the processor). Results go to the library, where the tray
menu lists them. Repeating a conversion is served from the cache, whose least recently used files are
evicted beyond `cache_max_mb`.

### Settings

Everything lives in `%LOCALAPPDATA%\GlyphWall`: `config.ini`, `library\`, `cache\` and `glyphwalld.log`.
Set `GLYPHWALL_HOME` to use another folder. `config.ini` also has `letters` (built-ins in ASCII letters, or dots and
katakana), `effect` and `effect_secs`.

### Storage

Wallpapers added from the window or the tray are stored once, in the library. Command-line conversions also stay in
the cache, which shares its data with the library on the same drive and is trimmed to 128 MB (`cache_max_mb`),
though the newest entry is always kept. Letters and
colours that barely change between frames are left as they were, and frames are compressed. `glyphwall cache clear`
empties the cache at any time; wallpapers in the library are not affected.

## Verify an installation

1. `glyphwall run`, then minimise all windows: the wallpaper is behind the icons, which still work.
2. `glyphwall status`: `state: Active`, and `fps` at the cap.
3. Right-click the tray icon (it may be in the `^` overflow). Switch wallpaper, change the FPS cap, pause and
   resume. Hover over it for live RAM, VRAM, FPS and state.
4. Maximise a window: after about a second `glyphwall status` says `Paused-Occluded`. Start a fullscreen
   game or video: `Paused-Fullscreen`. Task Manager shows 0% GPU for `glyphwalld`.
5. Press Win+L, sign back in: the wallpaper continues.
6. `glyphwall set some-picture.gwall`: once the mouse rests the state becomes `Idle`,
   because a still picture is drawn once. Mouse effects redraw it while the mouse moves; `mouse = off` in
   `config.ini` turns them off.
7. End the `glyphwalld` process that uses more memory in Task Manager: the other one, its crash guard,
   repaints the desktop and leaves.
8. Press `Ctrl+Alt+Shift+N`: the next wallpaper appears. Add a GIF of your own from the tray menu.
9. Turn on **Start with Windows**: GlyphWall shows up under Startup apps in Task Manager.
10. `glyphwall stop`: your normal wallpaper is back.

## How it works

| Crate | Contents |
|---|---|
| `glyphwall-core` | `.gwall` codec, player, cache, settings, pause rules. No Windows or GPU code. |
| `glyphwall-convert` | offline conversion. The only crate with decoders; the daemon does not link it. |
| `glyphwall-render` | `wgpu` on DirectX 12, glyph atlas, WGSL scenes |
| `glyphwall-win` | desktop embedding, monitors, tray, window probe, messages |
| `glyphwall-player` | pictures, videos and scenes shown as they are. A separate process per screen. |
| `glyphwalld` | the daemon |
| `glyphwall-ui` | the window (`egui`). A separate program; the daemon links none of it. |
| `glyphwall` | the command line |

**Drawing.** One `R8` atlas holds ASCII, blocks, Braille and kana. Each cell is a quad whose glyph and colour
are computed once in the vertex stage; blank cells collapse to nothing; a pixel costs one texture read. The glow is worked out at the corners of each
cell and blended by the rasteriser, so it needs no blur pass. The break-apart effects only change which cell a
quad takes its glyph from.

**`.gwall`.** An 80-byte header, glyph table, frames and index, each with a CRC. Frames are XORed with the
previous one, run-length encoded and compressed, with a full keyframe at regular intervals. Files from before the
compression still play. Identical frames only
lengthen the one before, so the daemon sleeps until something really changes. Files up to 32 MB are
memory-mapped, larger ones are streamed. The exact layout is documented in
[format.rs](crates/glyphwall-core/src/format.rs).

**Pausing.** Fullscreen apps, covered desktops, locking, remote sessions, display off, sleep and battery saver
stop all drawing. After 20 seconds behind a fullscreen app, a lock screen or a dark display the GPU device
is closed as well. The rules are in [policy.rs](crates/glyphwall-core/src/policy.rs) and tested there.

**Leaving cleanly.** Normal exit destroys the windows and repaints the desktop, a panic hook does the same, and
a second, tiny process waits for the daemon and repaints if it was killed.

## Measured

Release build, Radeon RX 6600, one 1920x1080 monitor, rain at 30 FPS unless noted.

| State | CPU (one core) | GPU 3D | VRAM | Private memory | Working set |
|---|---|---|---|---|---|
| Active, built-ins | 0-3% | about 1% | 24-26 MB | 53-67 MB | 10-84 MB |
| Own animation, 240x78 letters, 24 FPS | 1-4% | not measured | 24 MB | 65 MB | 83 MB |
| Still picture, `Idle` | 0% | 0% | 26 MB | 63 MB | 84 MB |
| Paused | 0% | 0% | 26 MB | 54-63 MB | 1-3 MB |
| Paused over 20 s behind a fullscreen app | 0% | 0% | 0 MB | 28 MB | 1 MB |

Importing a video, from file to finished wallpaper:

| Video | Processor only | With the graphics card |
|---|---|---|
| 1920x1080, 300 frames | 6.9 s | 2.9 s |
| 3840x2160, 240 frames | 14.7 s | 2.2 s |


The working set shrinks after the first pause, because Windows then takes back memory only needed at start.
About half of the private memory goes away together with the GPU device. The crash guard adds 1.5 MB.
The window is a program of its own and uses about 270 MB while it is open, and nothing once it is closed.

On disk the four programs take 16 MB together. A 12-second animation takes about 1 to 2 MB.

## Uninstall

Run `glyphwall autostart off` and `glyphwall stop`, then delete the program folder. Your wallpapers and
settings are in `%LOCALAPPDATA%\GlyphWall`; delete that too if you do not want them.

## Licence

MIT, see [LICENSE](LICENSE).

## Known limits

- GlyphWall allocates nothing per frame, but `wgpu` itself makes a few small allocations per submission.
- "VRAM about" counts swap chains and GPU heaps. The driver adds its own overhead on top.
- Two live wallpaper programs at once cover each other. Quit the other one first.
