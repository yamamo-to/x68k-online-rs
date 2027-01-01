# x68k-online-rs

[日本語](README.md) | English

An X68000 emulator built with Rust and WebAssembly that runs in your browser. It is a rewrite of [px68k-libretro](https://github.com/libretro/px68k-libretro). The CPU is emulated by the [`m68k`](https://crates.io/crates/m68k) crate.

**[Try it in your browser](https://yamamo-to.github.io/x68k-online-rs/)**

- Nothing to install. The ROMs and disks you choose stay in your browser and are never uploaded.
- Supports graphics, sprites, FM synthesis, ADPCM, joysticks and the mouse.
- Disk writes are saved automatically, and save states are available.
- The interface is available in English and Japanese.

## Bundled software

On the public site you can start these right away:

- Human68k 3.02
- SX-Window 3.1 (boots from a hard disk assembled from the five disks: system, applications 1 and 2, dictionary and extension)
- NetBSD/x68k 10.2 (X11) (pre-installed minimal X11 root disk running in 68040 mode with 28 MB RAM, offline)
- uClinux (Linux/x68k) (NOMMU Linux running on 68000 at 16 MHz with 12 MB RAM, offline)
- C Compiler PRO-68K 2.1 (XC) (Sharp's C compiler and X-BASIC on a pre-configured hard disk)

IPL ROM 1.0 and these disks were released free of charge by Sharp and other rights holders. `bundle/` holds the unmodified archives distributed by [X68000 LIBRARY](http://retropc.net/x68000/software/sharp/). Read their [terms](http://retropc.net/x68000/software/sharp/license.htm) (Japanese) before use.
Ten replacement fonts made from the Shinonome fonts, the KH Dot Font and others are included. No real CGROM and no commercial games are included. See [bundle/README.md](bundle/README.md).

## Using your own files

On the public site, drop your own disks onto the list to start them, and replace ROMs under **Help**. In builds without the bundle, a guide asks you for these files on first launch:

| File | Where to get it |
| --- | --- |
| IPL ROM (128 KB) | `X68BIOSE.LZH`, released for free at [X68000 LIBRARY](http://retropc.net/x68000/software/sharp/x68bios/) (Japanese) |
| CGROM (font, 768 KB) | `CGROM.DAT` dumped from a real machine, or the replacement font `CGROM_XEiJ.DAT` inside the [XEiJ](https://stdkmd.net/xeij/) ZIP |
| Disk (optional) | `HUMN302I.LZH`, the disk image of [Human68k 3.02](http://retropc.net/x68000/software/sharp/human302/); `SXWN31xI.LZH` for [SX-Window](http://retropc.net/x68000/software/sharp/sxwindow/); or disk images of games you own |

- LZH and ZIP archives work as they are. You can also drop several files onto the page at once.
- The XEiJ ZIP also contains an IPL ROM, so that single file is enough to start.
- `HUMAN302.LZH` holds loose files and no disk image. Use `HUMN302I.LZH`.
- ROMs are remembered by your browser. Use **Help** to replace or forget them.

## Supported browsers

Current desktop versions of Chrome, Edge, Firefox and Safari. A keyboard is recommended. Phones can start the emulator and control the mouse by touch, but there is no on-screen keyboard.

## Controls

| Your key | X68000 key |
| --- | --- |
| Left Alt / Right Alt (Option on a Mac) | OPT.1 / OPT.2 |
| End | UNDO |
| Page Up / Page Down | ROLL UP / ROLL DOWN |
| F11, Pause | BREAK |
| F12 | COPY |
| Muhenkan / Henkan / Kana (Japanese keyboards) | XF1 / XF3 / Kana |

Symbols are sent by the character you type, so both US and JIS layouts work. If keys do not respond, click the screen. XF keys, HELP and others can be assigned under **Controls**.

## Usage

- Supported disk images are XDF (`.xdf`, `.hdm`, `.2hd`), DIM and D88 (`.d88`, `.d68`, `.88d`), plain or inside ZIP and LZH archives. You can drop them onto the page. Choosing several disks for drive 0 fills drives 0 and 1 in name order.
- **Disks** swaps disks and exports them to files. Anything a game writes is saved in your browser and loaded the next time you open that disk. **Start over** erases those saves.
- **New blank disk** in the same panel creates a formatted 2HD disk for saving and inserts it into a free drive. These disks are kept per game (shared among disks you open yourself) and survive **Start over**. Remove them with **Delete**.
- Under **Hard disks** in the same panel, you can attach up to 16 SASI hard disks (`.hdf`, up to 64 MB), in order from HD0. Choosing one with a drive button or dropping it onto the page attaches it too. Human68k uses the extra drives only when the SASI drive count in SRAM (`SWITCH.X`) covers them. Attaching or detaching one while running restarts the machine. With no floppy inserted, it boots from the hard disk.
- Under **SCSI disks** in the same panel, you can attach up to 7 SCSI disks (`.hds`, up to 900 MB), in order from ID 0. Human68k reads one only when it already has a SCSI driver and a partition. Human68k starts from the floppy and then reads the SCSI disk.
- Hard disks and anything written to them are kept in your browser. Each game remembers which one is attached. **Export** saves one to a file, and **Revert** restores the contents it had when opened.
- **New blank hard disk** creates an unformatted 40 MB disk. Run `FORMAT` in Human68k and choose the second item (hard disk). Initialize the drive at 40M with the fourth item, then create a partition with the first.
- **New blank SCSI disk** creates an unformatted 40 MB SCSI disk. Run `FORMAT` in Human68k, choose the SCSI device, initialize it, then create a partition.
- **States** keeps up to five snapshots per game. Snapshots can be exported to and loaded from `.x68state` files. Loading one also restores the disk contents. A state saved with a hard disk loads only while the same hard disk is attached.
- **Controls** changes the keys and gamepad buttons used for the joystick, and assigns X68000 keys to any key.
- Up to two gamepads work. By default the bottom and top buttons are button 1, the right and left buttons are button 2, and Start is Enter.
- **Keys as joystick** turns the arrow keys and Z / X into joystick input.
- With **Mouse: on**, click the screen to capture the mouse and press Esc to release it. On touch screens, drag to move, tap to click and tap with two fingers to right-click.
- **Mouse: keys/gamepad** moves the pointer with the joystick controls. Button 1 is left click and button 2 is right click. The mouse mode is remembered per game, and its speed is set under **Controls**.
- Sound starts when you press **Start**. Use **Mute** and the slider to adjust it.
- Floppy and hard disk loading is sped up automatically. Transfers run faster, and silent loading is fast-forwarded. The machine keeps its normal pace while music plays or a key is held. If a program misbehaves, turn off **Speed up loading automatically** under **Disks**.
- **Fast forward** speeds up execution at any time. Sound is off while it is active.
- Choose the aspect ratio (4:3, native or stretch) or go fullscreen.
- The language follows your browser. Switch it with the button at the bottom, or add `?lang=en` or `?lang=ja` to the URL.
- **Help** shows where to get files, the controls, credits and terms of use.

## What is emulated

CPU, memory, interrupts, MFP, RTC, DMA, floppy drives (XDF, DIM, D88), up to 16 SASI hard disks (HDF), up to 7 SCSI hard disks (HDS), keyboard, two-button joysticks and mouse.
Text, graphics (16, 256 and 65536 colors), sprites and background layers are composed per scanline, including special priority and translucency.
FM synthesis (YM2151, 8 channels) and ADPCM (MSM6258) play at 44.1 kHz in stereo, with the same balance as px68k's defaults.
About 40 disk sets and the hardware tests bundled with XEiJ were compared against px68k, and no differences in behavior were found.
MIDI and the Mercury Unit are not supported. SCSI covers the external board's SPC, IOCS, and hard disks, not MO or CD-ROM. Only the first disk of a multi-disk D88 file is loaded.

Differences from px68k:

- Accesses beyond installed RAM (4 MB) raise a bus error, including long reads. The IPL needs this when it looks for a ROM to boot with no disk inserted.
- The DC offset is removed from ADPCM output. In px68k some games leave the waveform shifted to one side, which can cause clipping.
- Large mouse movements are delivered in steps, and short clicks are not lost.
- With fast loading off, booting takes about 2–4% longer than in px68k. CPU cycles that run past the end of a time slice are counted, so slightly fewer disk transfers happen per frame.
- Even with fast loading off, the hard disk transfers about 300 KB/s, roughly six times the speed of px68k. Format commands erase the affected area.
- Save states include the contents of inserted disks. For a hard disk, they hold only the parts that differ from the original image. The format is custom, and older states stop working when the core's internal layout changes.

## Building

You need Rust 1.93 or later.

```sh
rustup target add wasm32-unknown-unknown   # first time only
./build.sh
cargo build -p x68k-native
./target/debug/x68k --serve                # http://localhost:8068/
```

A port, host, or `host:port` may follow `--serve`. The default is `127.0.0.1:8068`. Disks written after that are inserted into drive 0, drive 1, the SASI hard disks and the SCSI disks when the page opens. `.hdf` files are attached from HD0, and `.hds` files from ID 0, in filename order.

```sh
./target/debug/x68k --serve 127.0.0.1 a.xdf b.xdf
```

Put the usual setup in `x68k.toml` in the current directory. `--config` names another file. Relative paths in the file are resolved from the file's directory. Disks named on the command line replace the disks in the file for that run. A listen address after `--serve` also replaces the one in the file. When `$X68K_MEDIA` is set, it supplies the ROM directory for a native run. For `--serve`, `media` in the settings file is the directory served at `/media/`.

```toml
media = "media"
saves = "saves"

[serve]
host = "127.0.0.1"
port = 8068

floppy = ["media/disk.xdf"]
sasi = ["hd0.hdf"]
scsi = ["boot.hds"]
```

### Loading your own ROMs and disks automatically

If `media/` contains `iplrom.dat`, `cgrom.dat` and `disk.xdf`, they are loaded automatically when the page is opened through `--serve`. `media/` is ignored by Git and left out of published builds.

With `media/catalog.json` (the older `media/games.json` is also accepted), a software list appears at startup. Open the page with `?run=<id>` (the older `?game=<id>` is also accepted) to start an entry directly. Paths are relative to `media/`. `"mouse": "on"` or `"mouse": "pad"` sets the default mouse mode for an entry. `disk` may be a list of files, and `en` holds English text. See `bundle/catalog.json` for an example.

```json
{ "games": [ { "id": "sample", "title": "Sample", "disk": "disks/sample/disk.zip",
               "cover": "disks/sample/cover.png", "genre": "RPG", "note": "Description" } ] }
```

List fonts in CGROM format (768 KB) in `media/fonts/fonts.json`:

```json
{ "fonts": [ { "id": "shinonome", "label": "Shinonome Gothic", "note": "Gothic", "file": "shinonome/cgrom.dat" } ] }
```

**Font** then lets you switch between them. A change made while running applies to text drawn afterwards.

## Publishing

`./dist.sh [source-url]` assembles a static site in `dist/`. It works from a subdirectory. Serve it over HTTPS for reliable audio. `BUNDLE=1 ./dist.sh` includes the software in `bundle/`, which is how GitHub Pages is built.

For GitHub Pages, set Source to "GitHub Actions" under Settings → Pages. Every push to `main` is then tested, built and deployed (`.github/workflows/pages.yml`).

- Private repositories deploy only when the Actions variable `DEPLOY_PAGES` is `true`. The deployed site is then visible to everyone.
- The build fails if ROMs or disk images exist outside `bundle/`, or if `bundle/` differs from `bundle/SHA256SUMS`.

To use `media/` on a private server, build with `MEDIA=1 ./dist.sh` and put `media/` next to the contents of `dist/`. With something like `HOME_URL=/x68k/`, **Games** returns to that page.

## Tests

`cargo test` includes the native frontend, so the SDL2 development files are required.

```sh
cargo test
X68K_FAST_LOAD=1 cargo test --test games   # check the games with fast loading on
node --test tests/*.test.mjs               # frontend tests (Node.js 20 or later)
cargo run --release --example boot -- 900 'dir|' out.ppm   # save the screen as an image (| is Enter)
# Play a two-disk game and save an image (w: frames to wait, k: key, j: joystick, s: save)
cargo run --release --example play -- a.xdf b.xdf w600 k1d j20:10 w300 s:out
# Record audio to WAV (a: start, e: end)
cargo run --release --example play -- a.xdf - w1500 a:out w600 e
# Mouse input (m: x,y movement per frame, buttons, frames) and disk export (o)
cargo run --release --example play -- a.xdf b.xdf w3000 m0,0,1,10 m0,0,0,10 m3,-2,0,30 o1:out.xdf
# Boot from a hard disk and export its contents (h)
X68K_HDD=hdd.hdf cargo run --release --example play -- - - w1200 s:out h:out.hdf
```

- `core/tests/timing.rs`: frame length, MFP, RTC and OPM timers, vertical sync and raster interrupts, keyboard and DMA speed, joystick, mouse and more. No real ROMs needed.
- `core/tests/render.rs`: graphics in every color depth, scrolling, sprites, background layers, priority, special priority and translucency.
- `core/tests/audio.rs`: sample counts, FM pitch, panning, volume, envelopes and agreement with the original fmgen, and ADPCM speed, panning and DC removal.
- `core/tests/disk.rs`: DIM and D88 loading, D88 error flags and formatting, and export of written disks.
- `core/tests/sasi.rs`: SASI hard disk reads and writes, errors and interrupts, transfer speed, and save states.
- `core/tests/scsi.rs`: SCSI board SPC and IOCS, boot, driver installation, a Human68k read, a read from a disk prepared with FORMAT, and save states. The Human68k check is skipped unless the firmware is in `media/`.
- `core/tests/loader.rs`: transfer speed of fast loading and when hurrying is allowed.
- `core/tests/state.rs`: identical execution after loading a state, and rejection of damaged states.
- `core/tests/boot.rs`: Human68k boot, keyboard input, waiting with no disk, reset, writes to blank and D88 disks, and formatting and booting a hard disk. Skipped unless `media/` has `iplrom.dat`, `cgrom.dat` and a Human68k `disk.xdf`.
- `core/tests/games.rs`: checks mouse control in SX-Window (`media/disks/sx-window/disk.xdf`) and plays games following the steps in `media/games/*.txt`. Steps cover waiting, key and joystick input, and checks of colors, sound and disk writes. The format is described at the top of the file. Tests are skipped when their files are missing.
- `tests/`: missing English translations, ZIP and LZH extraction, and that only checked files are bundled.

## Layout

- `core/`: the emulator. Each module names its original source file at the top.
- `wasm/`: exports for the browser.
- `web/`: the frontend. Audio plays through an AudioWorklet, or a ScriptProcessor outside HTTPS and localhost. English strings are in `web/i18n.js`.
- `tests/`: frontend tests.
- `bundle/`: software and fonts included on the public site.
- `licenses/`: terms of the original code and libraries.

## License

x68k-online-rs may be used, modified and redistributed free of charge for non-commercial purposes only. See [LICENSE](LICENSE). The software and fonts in `bundle/` are under their own terms.

It is based on WinX68k (Keropi) by Kenjo, xkeropi by NONAKA Kimihiro, PX68K by hissorii, libretro/px68k-libretro and fmgen by cisc (Copyright (C) by cisc 1998, 2003). Credits and changes are listed in [NOTICE.md](NOTICE.md).

X68000 is a trademark or product name of Sharp Corporation. x68k-online-rs is not affiliated with Sharp Corporation.
