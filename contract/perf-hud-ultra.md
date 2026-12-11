# Ultra performance HUD

F3 cycles through Off, FPS, Frame, Full and Ultra. Ultra retains the timing,
display and memory information in Full and adds CPU, upscaling, frame
generation and VRAM allocation details. Unavailable measurements use `-`.
Every benchmark flight starts in Ultra and restores the previous level after
the report. The result screen compares eligible runs at the same measured
HUD level. See [the benchmark contract](benchmark.md) for export and verdict
rules.

## Appearance and refresh

`display.perf_hud` selects the starting level outside a flight.
`display.perf_hud_alpha` sets opacity from 0 to 1 for every visible level.
Its default is 0.9 in Ultra and 1 in the other visible levels.
`display.perf_hud_scale` sets panel scale from 0.5 to 2 with a default of 1.
The panel shrinks to fit the window when needed.

The HUD worker gathers statistics, paints the panel and prepares premultiplied
RGBA pixels at up to 4 Hz. The frame graph and frame number share that cadence.
The present thread copies a new panel to its sampled image once per published
update and records the overlay draw. The overlay is anchored to the output
window. HDR blends it into the linear grid before encoding the output. The
benchmark curtain and results screen replace the performance panel while shown.

## Sources

| Value | Source |
| --- | --- |
| FSR configured | Resolved fidelity preset from `display.fsr4` |
| FSR active | A successful FidelityFX upscaling dispatch since the previous sample, with the dispatch's provider, model and input/output extents |
| Frame generation configured | The frame generation switch: resolved `display.frame_generation`, then the pause menu's row |
| Frame generation active | The served state and successful generation callbacks since the previous sample. `Paused` while a benchmark samples presents. Preparing a frame does not increment the generated count. |
| VRAM resident | Card-wide kernel VRAM usage from sysfs |
| VRAM allocated | Vulkan device-local heap usage from `VK_EXT_memory_budget`, if available |
| VRAM by use | Tracked resource footprints for acceleration structures, textures, render targets and buffers. Other is the device heap usage minus these footprints, bounded at zero. |
| CPU | Process and thread user/system ticks from procfs, compared across an approximately one-second window and expressed as a percentage of one logical CPU |

Resource footprints are updated when resources are created or released. Placed
and address resources can refer to shared backing, so these footprints need not
sum to the physical device heap usage. Owned acceleration structures contribute
only when their backing is separate from tracked title buffers. The kernel does
not supply the corresponding resident split. FidelityFX DLL memory is not
sampled separately. The CPU list matches threads by TID and start time and shows
the three busiest threads available in both snapshots.
