# Optional native Windows runtime

This path runs the title's x86-64 program with Hustler's Windows services, input, audio and direct D3D12 renderer. Both paths already execute x86-64 on the CPU. Native rendering records from engine state and uses an offline shader pack. The native game has no dependency on the old GPU replay or shader translator crates. Shader preparation still needs those crates. See [credits and changes](NOTICE.md), [system](docs/PC_SYSTEM.md) and [renderer](docs/PC_RENDER.md). The latter two describe upstream internals. Use the instructions below for VODKA.

## Build and install

Use a separate test installation. Windows 11 24H2, a supported copy of the title (build 1.0.2.1), current drivers, shader model 6.6, binding tier 3, tiled resources tier 2, mesh shaders, enhanced barriers and DXR 1.1 are required. Hustler targets RTX 30 or RX 7000 and newer. The default renderer remains available for other configurations. HDR, ray reconstruction and AMD/Intel upscaling and generation need further work. No performance gain or visual parity has been established.

Use an x64 Visual Studio C++ developer shell with the Windows SDK, Rust 1.98.1, Python 3 and a current DirectX Shader Compiler. Put dxc.exe on PATH or set DXC to its absolute path. In the native source directory, run the following commands. The first command populates the local Cargo cache if needed.

```powershell
cargo fetch --locked --target x86_64-pc-windows-msvc
cargo test --locked --offline -p vodka-native -p hustler-packtool
cargo test --locked --offline -p larp-gpu --features packmaker --lib packmake::tests
cargo test --locked --offline -p hustler-pc --lib render::pack::tests
python package.py
```

Copy the resulting dist/native directory beside the launcher and command line binaries from the same checkout. The normal release remains unchanged. Only the five built binaries and their documentation and notices go into the optional folder. Do not copy player files or the local SDK cache into a package. Keep the corresponding source as described in [NOTICE.md](NOTICE.md).

## Test package

`test-package` has two command files for a standalone test folder: the programs and notices from `dist/native` with `1 Prepare.cmd` and `2 Play.cmd` beside them. They ask for the game folder once, say what is downloaded before it happens and start `vodka-native.exe` with the options below.

## Prepare and play

Run these commands from the test installation. Replace the example directory with your own game folder. The launcher accepts the same explicit --native arguments. The standalone native/vodka-native.exe accepts them without --native. All normal launch, preparation and F10 settings remain independent.

```powershell
.\vodka-continued.exe --native plan "D:\My game"
.\vodka-continued.exe --native prepare "D:\My game" --fetch
.\vodka-continued.exe --native play "D:\My game" --resolution auto
```

Plan prints a preview and writes nothing. Only prepare with --fetch requests external files. It downloads the pinned Direct3D runtime from Microsoft. Add --nvidia to both prepare and play for the optional NVIDIA files and features. Review the vendors' terms before downloading. To work offline, put the exact files listed in apps/shadermaker/src/fetch.rs under the native sdk folder with their licenses and omit --fetch. No network access is needed for ordinary launches.

Shader preparation and play check the same GPU capabilities and use the same adapter for the session. A different GPU or a changed shader configuration may require a fresh preparation. The maker logs unsupported scan candidates in render.pack.log. A failed worker, malformed pack, or missing program required by a recorded draw stops the launch. After a missing program, prepare again to include the newly recorded data. The drawn list uses complete records, including the quad variant. The larger list of all created pipelines is discovery data only.

The launcher does not change NVIDIA driver profiles by default. Adding --allow-nvidia-profile to play with --nvidia allows a persistent change to the NVIDIA shader memory setting for gtakaliw.exe, which may affect other installations using that profile. The setting can outlast uninstall. Record the previous profile first. Preparation never requests this change.

Add --warmup-learned to native play to check locally discovered pipelines before play. Use the same flag with plan to preview the command. The launcher leaves this off by default. The first opted-in launch with a local list, and later changes to that list, can extend startup. The normal preparation window still lets you continue early. Unchanged lists can reuse their own readiness record. The normal background work and on-demand compilation remain available. Missing shader programs still require another prepare. This option does not wait for every resident pipeline or guarantee hitch-free play.

On AMD, the first play after this change can prepare pipelines again. The compiler gets the first device on the selected adapter. Later starts check the driver's primary archives in %LOCALAPPDATA%\AMD\DxcCache. A missing or changed cache can trigger another preparation. If the driver files cannot be identified the next start checks again. The game can still compile missing pipelines on demand. Keep driver caches intact.

The launcher stores its own data, cache, sdk, logs and generated directories under %LOCALAPPDATA%\VodkaContinued\Native. The source program is checked against the supported build. Preparation makes a new local program and render.pack, verifies the pack, tests the real device and reads the bindings before switching the current file. A new preparation leaves the previous directory in place. Allow free disk space for both. Retry prepare after interruption or after an input, tool or graphics settings change. A failed attempt leaves the previous selection unchanged. Never share these directories. The first play collects pipelines and can restart as the world loads. Later starts reuse compatible per-driver blobs. Use the native F10 menu for its own settings. Resolution accepts auto, 1280x720, 1664x936, 1920x1080, 2560x1440 or 3840x2160.

To roll back, close the game and launch VODKA without --native. No automatic restart into the default renderer occurs on failure. The old renderer, settings, saves and shader caches are independent. Remove only the optional native folder from the test installation when finished. Keep the player data folder if you want to retain native saves.

## Contributor verification

Use isolated files. Check missing inputs, rejected builds, device capability errors, interrupted preparation, duplicate starts and return to the default renderer. Verify F10, controller prompts and actions, mouse input, audio, storage, clean shutdown and warm restart. Compare cold preparation and warm play separately. Run the two-minute city-cpu-night smoke on pinned main, repeat main for noise, then run the native build with matched settings and work. Check CPU and GPU time, FPS, lows and hitches on both vendors. Capture matched stills and motion separately. Missing passes, geometry or other visible differences invalidate a speed result. Include the driver, hardware, settings and cache state.
