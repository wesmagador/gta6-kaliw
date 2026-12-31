# The native PC renderer in GTAKaliw

This folder is `native/` of [VODKA Continued](https://git.gtahub.st/ClemEsBot1/vodka-continued/src/commit/599c8d522b3e6c1ac5bab5a761d90dee6c2c8bda/native) at `599c8d522b3e`, GPL-3.0-or-later. It comes from [Hustler by CoinTosser and contributors](https://git.gtahub.st/skodar/CoinTosser). [NOTICE.md](NOTICE.md), [CREDITS.md](CREDITS.md) and [CHANGELOG.md](CHANGELOG.md) name everybody whose work is in it. It was committed unchanged first, so `git log -p native` shows every change made here.

## Changes for GTAKaliw, 2026-12-28

* `hustler-pc/src/render/framepace.rs` is VODKA Continued's `crates/larp-gpu/src/frame/framepace.rs` of the same commit, adapted there from @MiB119's VODKA PR #2566. It lived outside this folder.
* Mods load. Upstream starts the title with `LARP_NO_MODS=1`. Kaliw names its mods folders in `KALIW_MODS_DIRS` and VISE's proxy in `KALIW_VISE`, and `hustler-pc/src/mods.rs` loads the same files in the same order as the normal renderer. The check after a preparation still runs without mods. Without `KALIW_MODS_DIRS` nothing changes.
* `apps/launcher` is a module of Kaliw's `GTA6.exe`, which starts itself anew as `GTA6.exe native-start` (`apps/larp/src/native.rs`); alone it is still built as `gta6-native.exe`. It takes `GTA6_NATIVE_ROOT` before `VODKA_NATIVE_ROOT`. The package keeps upstream's name.
* Keys only Kaliw has in `settings.ini` are known, so they bring no warnings.
* `hustler-pc/src/system/replaced.rs`: files of the `vicerpf_mods` folder are opened by the engine's own reader. The mod's DLL, which counts on the console layer, is not loaded.
* `hustler-pc/src/render/hdr.rs`: HDR10 output. The values and the way through the engine are those of VODKA's HDR (Darner, bandaid and contributors).
* `hustler-pc/src/render/fsr.rs`: AMD's FSR upscaler in the place where DLSS stands, for any card. It takes `amd_fidelityfx_loader_dx12.dll` from the folder beside `GTA6.exe`.
* `hustler-pc/src/wide.rs`: resolutions the title does not have, with [VI-Ultrawide v0.1.9 by outcome](https://github.com/outcome/VI-Ultrawide) (`crates/larp-ultrawide` of the workspace around this one).
* `hustler-pc/src/panels/menu.rs`: the F10 menu is Kaliw's, in Portuguese and in the look of the game's own settings: `crates/larp-overlay/src/settings.rs` paints it, and `catalog.rs`, `controls.rs`, `mods` and `online.rs` of `crates/larp-hle/src/settings/menu` say what is on it. It takes the mouse, too. Without `KALIW_EXE` there are no Mods and Online. `KALIW_EXE`, `KALIW_PID` and `KALIW_ENV` tell this program who started it and how. The job objects let VI:MP out, which starts the game again on another server.
* `hustler-pc/src/render/framegen.rs`: after a frame of a quarter of a second or more, frame generation rests for four frames.
* `hustler-pc/src/render/frozen.rs`: when the screen takes no picture of the window in front for three seconds although presents go on, the window gets new buffers, then a new swap chain. `LARP_SCREEN_WATCH=0` leaves it out.
* `frame_generation` goes to 6x (`hustler-pc/src/render/streamline.rs`). `KALIW_FG_HELPER` names the MFG Unlocker beside `GTA6.exe`, loaded before Streamline in every start on an RTX 40, so that 3x to 6x count at once, and on another NVIDIA card when 3x or more was chosen before the start. A refused count steps down.
* `hustler-pc/src/panels/waiting.rs`: the window before the game's own covers the screen, in Portuguese and in the look of Kaliw's menu (`crates/larp-overlay/src/loading.rs` of the workspace around this one).
* `apps/launcher`: more threads while the player waits for the first preparation.
* `apps/launcher`: a new generation takes the folder of the last one, so what Windows and the driver compiled for that path stays.
* `hustler-pc/src/system/icon.rs` and `program.rs`: the program and its windows have Kaliw's icon. Before mods load, the headers and Windows' list of modules say the original's size and name its import table, by which some mods look for the game. `larp-loader` calls the title's small libraries `larp-title-*.dll`, as mods take a `larp-image-*.dll` for the game.
* `hustler-pc/src/system/achievements.rs`, `achievements/` and `panels/achievements.rs`: what the player achieved is kept, said and listed here (docs/PC_SYSTEM.md, "Achievements"). From SumoNoir's Achievements (MIT, `achievements/LICENSE.txt`).
* `larp-hle/src/skip_start` and `larp-hle/src/built_in.rs` of the main workspace: the start screen passes by itself, and mods that are a part of the game stay out.
* `gta6_figures_bottom` of `apps/game`: how far down the figures go, for the list of players on a server.
* `hustler-pc/src/render/prepare.rs`: pipelines are prepared before mods load on every card, as upstream does for AMD's.
* `hustler-pc/src/pause.rs`: Kaliw's entries in the pause menu, from `crates/larp-hle/src/pause_sidebar.rs`. `hustler-input` tells it what the player presses.
* `crates/larp-hle/src/vimp.rs`: without a server VI:MP's client is not loaded, neither here nor by ViceHook.
* `KALIW_SKIP_INTRO=0` has the starter play the opening videos. Upstream always leaves them out. The program it makes is `GTA6.exe`.
* `apps/launcher` (`inherit`) and `apps/shadermaker`: a new version takes the last `render.pack` over when its note names the same programs, card and translator. What was drawn has a line of its own in the note, and only the joined halves are made again for it. Raise `vodka-native-v2` when `packmake.rs` makes other packs; a test there reminds of it.
* `hustler-pc/src/system/wide.rs`: small reads take what lies around them along on a slow drive.
* `hustler-input/src/playstation.rs`: motors are set only while they run, player 1's light, the microphone's button.
* `hustler-pc/src/worlds.rs`: the engine's request for another world, let go of before the next one.
* `hustler-pc/src/render/reflex.rs`: `LARP_SL_REFLEX_SLEEP=0` leaves Reflex's wait out.

## Taken from newer versions, 2026-12-31

`git log --grep "From VODKA Continued"` lists the commits taken from after `599c8d5` (memory of the card, pipelines during play, reads, sound), with their authors. Left out: what belongs to parts Kaliw does not have (Ray Reconstruction, Frame Warp, XeSS, raw reflections, telemetry) and the draw records' guard (`89908145`).

## How it is built and started

`apps/larp/build.rs` builds this workspace on Windows release builds and puts its programs into `native\` beside `GTA6.exe`. `GTAKALIW_SKIP_NATIVE=1` leaves it out. `apps/larp/src/native.rs` starts it for every run of the title, and says in a window why it cannot. It takes Direct3D, DLSS and Streamline from the folders beside `GTA6.exe`.

What it prepares from the player's own game goes into `native` in the cache folder. The normal renderer's shader cache is not touched.

## Taking a newer version

Replace this folder with the newer one in a commit of its own, copy `framepace.rs` again, then apply the changes above. The files are kept byte for byte (`.gitattributes`): their bytes are part of the shader cache keys.
