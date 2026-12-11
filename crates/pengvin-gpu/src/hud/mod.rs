//! The sampled performance HUD and the benchmark curtain and report. Drawn on the CPU and composed as a plane.
//! With frame generation it is copied onto each frame AMD shows, after generation (`Hud::record_held`), so it is
//! never generated.

mod encode;
mod font;
mod layout;
mod model;
mod paint;
mod results;
mod stats;
mod theme;

pub use pengvin_core::bench_stats::SegmentWindow;
pub use results::{
    Results, ResultsAction, ResultsExport, ResultsExportState, ResultsHandle, ResultsSettings,
    ResultsVerdict, SystemInfo, benchmark_results_visible, results_input, show_benchmark_results,
    update_benchmark_results_export,
};

use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::Instant;

pub(crate) use layout::BenchmarkLayer;

use pengvin_core::hud::Level;
use pengvin_loader::script_hook::BenchmarkAvailability;

use crate::vk::context::{VkBufferAlloc, VkContext};
use crate::vk::compose::Plane;
use crate::vk::ffi::*;
use crate::vk::image::{NativeImage, NativeImageDesc};

/// How often the numbers change: a digit that changes every frame cannot be read.
const REFRESH_NS: u64 = 250_000_000;

#[derive(Clone, Copy)]
struct Appearance {
    alpha: Option<f32>,
    scale: f32,
    upscaler: &'static str,
}

static APPEARANCE: OnceLock<Appearance> = OnceLock::new();

fn appearance() -> Appearance {
    APPEARANCE.get().copied().unwrap_or(Appearance {
        alpha: None, scale: 1.0, upscaler: "-",
    })
}

pub(crate) fn enabled(level: Level) -> bool {
    level != Level::Off && appearance().opacity(level) != 0
}

pub fn configure(alpha: Option<f32>, scale: f32, upscaler: &'static str) {
    let _ = APPEARANCE.set(Appearance {
        alpha: alpha.filter(|value| value.is_finite()).map(|value| value.clamp(0.0, 1.0)),
        scale: if scale.is_finite() { scale.clamp(0.5, 2.0) } else { 1.0 },
        upscaler,
    });
}

impl Appearance {
    fn opacity(self, level: Level) -> u8 {
        let alpha = self.alpha.unwrap_or(if level == Level::Ultra { 0.9 } else { 1.0 });
        (alpha * 255.0).round() as u8
    }

    fn placement(self, canvas: &paint::Canvas, layout_scale: f32, output: (u32, u32)) -> [f32; 4] {
        let (w, h) = (output.0 as f32, output.1 as f32);
        let (width, height) = (canvas.width as f32, canvas.height as f32);
        let margin = 24.0 * layout_scale;
        let scale = self.scale.min(w / (width + margin)).min(h / (height + margin));
        let offset = (margin * scale).floor();
        let width = (width * scale).floor().clamp(1.0, w - offset);
        let height = (height * scale).floor().clamp(1.0, h - offset);
        [offset / w, offset / h, (offset + width) / w, (offset + height) / h]
    }
}

#[derive(Clone, Copy)]
struct Request {
    level: Level,
    output: (u32, u32),
    title: (u32, u32),
    pq: bool,
}

impl Request {
    fn same_surface(self, other: Self) -> bool {
        self.level == other.level && self.output == other.output && self.pq == other.pq
    }
}

struct SampledPanel {
    request: Request,
    pixels: Vec<[u8; 4]>,
    size: (u32, u32),
    placement: [f32; 4],
}

struct Worker {
    frames: mpsc::SyncSender<(u64, Request)>,
    panel: Arc<Mutex<Option<Arc<SampledPanel>>>>,
}

impl Worker {
    fn spawn(ctx: &'static VkContext) -> Option<Self> {
        let (frames, input) = mpsc::sync_channel::<(u64, Request)>(1024);
        let panel = Arc::new(Mutex::new(None));
        let publish = Arc::clone(&panel);
        std::thread::Builder::new().name("performance-hud".into()).spawn(move || {
            let mut stats = stats::Sampler::default();
            let mut frames = model::Frames::default();
            let mut frame = 0;
            let mut last: Option<std::time::Instant> = None;
            while let Ok((now, request)) = input.recv() {
                frames.frame(now, None);
                frame += 1;
                if !enabled(request.level) {
                    if last.take().is_some() {
                        *publish.lock().unwrap_or_else(|error| error.into_inner()) = None;
                        stats = stats::Sampler::default();
                    }
                    frames = model::Frames::default();
                    continue;
                }
                if last.is_some_and(|built| built.elapsed().as_nanos() < u128::from(REFRESH_NS)) {
                    continue;
                }
                last = Some(std::time::Instant::now());
                let measurement = crate::frame::begin_hud_sample();
                let times = frames.times();
                let figures = stats.gather(ctx, request.output, request.title, request.pq, request.level);
                let atlas = font::atlas_for_rows(request.output.1);
                let mut layout = layout::lay_out(request.level, atlas, &times, &figures);
                if let Some(graph) = &layout.graph {
                    graph.draw(&mut layout.canvas, &frames.columns(graph.columns()), &times, layout.scale);
                }
                if let Some(at) = layout.frame_at {
                    layout::frame_number(&mut layout.canvas, at, layout.tracking_64, frame);
                }
                let options = appearance();
                let picture = Arc::new(SampledPanel {
                    request,
                    pixels: encode::plane_pixels(&layout.canvas, options.opacity(request.level)),
                    placement: options.placement(&layout.canvas, layout.scale, request.output),
                    size: (layout.canvas.width as u32, layout.canvas.height as u32),
                });
                *publish.lock().unwrap_or_else(|error| error.into_inner()) = Some(picture);
                crate::frame::finish_hud_sample(measurement);
            }
        }).inspect_err(|error| tracing::warn!(%error, "performance HUD sampler unavailable")).ok()?;
        Some(Self { frames, panel })
    }
}

/// The panel painted inline, for the frames AMD shows and for a present AMD generates from.
struct Panel {
    level: Level,
    output: (u32, u32),
    layout: layout::Layout,
    times: model::Times,
    built_ns: u64,
}

struct BenchmarkPanel {
    output: (u32, u32),
    layer: BenchmarkLayer,
    canvas: paint::Canvas,
}

static LANDING_HINT: Mutex<Option<Arc<BenchmarkAvailability>>> = Mutex::new(None);

pub fn set_landing_hint(availability: Option<BenchmarkAvailability>) {
    let mut hint = LANDING_HINT.lock().unwrap_or_else(|error| error.into_inner());
    if hint.as_deref() != availability.as_ref() {
        *hint = availability.map(Arc::new);
    }
}

impl BenchmarkLayer {
    pub(crate) fn for_present() -> Self {
        let benchmark = Self::choose(
            pengvin_loader::script_hook::benchmark_curtain_active(),
            results::snapshot,
        );
        if matches!(benchmark, Self::None)
            && let Some(reason) = pengvin_loader::script_hook::benchmark_preparation_error()
        {
            return Self::PreparationError(reason);
        }
        if matches!(benchmark, Self::None)
            && pengvin_loader::keyboard_events::IN_MENU.load(std::sync::atomic::Ordering::Acquire)
            && let Some(hint) = LANDING_HINT.lock().unwrap_or_else(|error| error.into_inner()).clone()
        {
            return Self::Landing(hint);
        }
        benchmark
    }

    fn same_picture(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Curtain, Self::Curtain) => true,
            (Self::Landing(a), Self::Landing(b)) => Arc::ptr_eq(a, b),
            (Self::PreparationError(a), Self::PreparationError(b)) => Arc::ptr_eq(a, b),
            (Self::Results(a, a_export, a_focus), Self::Results(b, b_export, b_focus)) => {
                Arc::ptr_eq(a, b) && Arc::ptr_eq(a_export, b_export) && a_focus == b_focus
            }
            _ => false,
        }
    }
}

pub(crate) struct Hud {
    worker: Option<Worker>,
    worker_refused: bool,
    worker_on: bool,
    uploaded: Option<(Arc<SampledPanel>, Arc<NativeImage>)>,
    held: Vec<Option<Arc<NativeImage>>>,
    benchmark_panel: Option<BenchmarkPanel>,
    benchmark_uploaded: Vec<Option<(VkFormat, bool)>>,
    /// One staging buffer a frame in flight: the present's fence says its copy is done.
    staging: Vec<Option<VkBufferAlloc>>,
    /// The benchmark layers' own staging, so their upload never rewrites or destroys the perf HUD's source.
    benchmark_staging: Vec<Option<VkBufferAlloc>>,
    /// The inline painter's clock, frames and panel for the frames AMD shows.
    started: Instant,
    frames: model::Frames,
    frame: u64,
    panel: Option<Panel>,
    sampler: stats::Sampler,
    /// The panel on the card for the frames AMD shows of one present. Its commands run on the queue after the
    /// present's, so the next present's copy into it waits for them with a barrier.
    shown: Option<VkBufferAlloc>,
}

/// The panel `Hud::record_held` left on the card, for `copy` onto each frame shown.
pub(crate) struct Held {
    pub buffer: VkBuffer,
    pub margin: u32,
    pub size: VkExtent2D,
}

/// What the present knows of the picture.
pub(crate) struct Picture {
    pub image: VkImage,
    pub extent: VkExtent2D,
    /// The size of the picture the title presents, before it is fitted to the window.
    pub title: (u32, u32),
    pub format: VkFormat,
    /// The image is HDR10 (ST 2084).
    pub pq: bool,
    /// With frame generation, the running count of frames it has shown.
    pub shown: Option<u64>,
}

impl Hud {
    pub(crate) fn new(frames_in_flight: usize) -> Hud {
        Hud {
            worker: None,
            worker_refused: false,
            worker_on: false,
            uploaded: None,
            held: vec![None; frames_in_flight],
            benchmark_panel: None,
            benchmark_uploaded: vec![None; frames_in_flight],
            staging: (0..frames_in_flight).map(|_| None).collect(),
            benchmark_staging: (0..frames_in_flight).map(|_| None).collect(),
            started: Instant::now(),
            frames: model::Frames::default(),
            frame: 0,
            panel: None,
            sampler: stats::Sampler::default(),
            shown: None,
        }
    }

    /// One presented frame: samples the panel on the worker, uploads it and hands it to the composer as a plane.
    pub(crate) fn prepare(
        &mut self,
        ctx: &'static VkContext,
        cmd: VkCommandBuffer,
        slot: usize,
        picture: &Picture,
        layer: &BenchmarkLayer,
        level: Level,
    ) -> Option<Plane<'_>> {
        self.held[slot] = None;
        let request = Request {
            level,
            output: (picture.extent.width, picture.extent.height),
            title: picture.title,
            pq: picture.pq,
        };
        let enabled = enabled(level);
        if enabled && self.worker.is_none() && !self.worker_refused {
            self.worker = Worker::spawn(ctx);
            self.worker_refused = self.worker.is_none();
        }
        // Off costs nothing per present: the worker hears only the frame that turns it off.
        let was_on = std::mem::replace(&mut self.worker_on, enabled);
        let worker = self.worker.as_ref()?;
        if (enabled || was_on)
            && worker.frames.try_send((crate::frame::monotonic_ns(), request)).is_err()
            && !enabled
        {
            // The worker missed the frame that turns it off: send it again next present.
            self.worker_on = true;
        }
        if !enabled || !matches!(layer, BenchmarkLayer::None) {
            return None;
        }
        let ready = worker.panel.lock().unwrap_or_else(|error| error.into_inner())
            .as_ref().filter(|panel| panel.request.same_surface(request)).cloned()?;
        self.benchmark_panel = None;
        if self.uploaded.as_ref().is_none_or(|(panel, _)| !Arc::ptr_eq(panel, &ready)) {
            let image = self.upload_sample(ctx, cmd, slot, &ready)?;
            self.uploaded = Some((ready, image));
        }
        let (panel, image) = self.uploaded.as_ref()?;
        self.held[slot] = Some(Arc::clone(image));
        Some(Plane { image, color_space: 0, source: None, placement: Some(panel.placement), key: None })
    }

    fn upload_sample(
        &mut self,
        ctx: &'static VkContext,
        cmd: VkCommandBuffer,
        slot: usize,
        panel: &SampledPanel,
    ) -> Option<Arc<NativeImage>> {
        self.benchmark_uploaded[slot] = None;
        let buffer = Self::buffer(ctx, &mut self.staging[slot], panel.pixels.len() as u64 * 4)?;
        unsafe {
            std::ptr::copy_nonoverlapping(panel.pixels.as_ptr().cast::<u8>(), buffer.mapped, panel.pixels.len() * 4);
        }
        let (width, height) = panel.size;
        let (image, previous) = if let Some((_, image)) = &self.uploaded
            && (image.desc.width, image.desc.height) == panel.size
        {
            (Arc::clone(image), VK_IMAGE_LAYOUT_GENERAL)
        } else {
            let made = NativeImage::create(ctx, NativeImageDesc::tex2d(28, width, height, 1))
                .inspect_err(|error| tracing::warn!(%error, "performance HUD image unavailable")).ok()?;
            (Arc::new(made), VK_IMAGE_LAYOUT_UNDEFINED)
        };
        let to_transfer = |old, new, src_stage, src_access, dst_stage, dst_access| {
            crate::vk::retile::cmd_transition_image(ctx, cmd, image.image, VK_IMAGE_ASPECT_COLOR_BIT,
                old, new, src_stage, src_access, dst_stage, dst_access);
        };
        to_transfer(previous, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
            VK_PIPELINE_STAGE_2_FRAGMENT_SHADER_BIT, VK_ACCESS_2_SHADER_SAMPLED_READ_BIT,
            VK_PIPELINE_STAGE_2_ALL_TRANSFER_BIT, VK_ACCESS_2_TRANSFER_WRITE_BIT);
        record_copy(ctx, cmd, buffer.buffer, image.image, (0, 0), VkExtent2D { width, height });
        to_transfer(VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, VK_IMAGE_LAYOUT_GENERAL,
            VK_PIPELINE_STAGE_2_ALL_TRANSFER_BIT, VK_ACCESS_2_TRANSFER_WRITE_BIT,
            VK_PIPELINE_STAGE_2_FRAGMENT_SHADER_BIT, VK_ACCESS_2_SHADER_SAMPLED_READ_BIT);
        Some(image)
    }

    /// One presented frame: records the HUD's copy into `cmd`, which the caller has left with the
    /// image ready to present. The slot's fence must have been waited for.
    pub(crate) fn record(&mut self, ctx: &VkContext, cmd: VkCommandBuffer, slot: usize, picture: &Picture) {
        if let Some((buffer, margin, size)) = self.paint(ctx, slot, picture) {
            copy(ctx, cmd, buffer, picture.image, VK_IMAGE_LAYOUT_PRESENT_SRC_KHR, (margin, margin), size);
        }
    }

    /// One presented frame whose shown frames AMD draws later on the same queue: records the panel's copy into
    /// `shown` into `cmd`, for `copy` onto each of them. The slot's fence must have been waited for.
    pub(crate) fn record_held(&mut self, ctx: &VkContext, cmd: VkCommandBuffer, slot: usize, picture: &Picture) -> Option<Held> {
        let (staging, margin, size) = self.paint(ctx, slot, picture)?;
        let bytes = u64::from(size.width) * u64::from(size.height) * 4;
        if self.shown.as_ref().is_none_or(|b| b.size < bytes) {
            if let Some(small) = self.shown.take() {
                // AMD's frames of earlier presents may still read it; a bigger panel is rare (a new level or size).
                let _ = ctx.graphics_queue().wait_idle(ctx);
                ctx.destroy_buffer_alloc(small);
            }
            let made = ctx.create_buffer(
                bytes,
                VK_BUFFER_USAGE_TRANSFER_SRC_BIT | VK_BUFFER_USAGE_TRANSFER_DST_BIT,
                VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT,
                false,
            );
            match made {
                Ok(buffer) => self.shown = Some(buffer),
                Err(e) => {
                    tracing::warn!("performance HUD: no buffer for the frames shown: {e}");
                    return None;
                }
            }
        }
        let held = self.shown.as_ref()?.buffer;
        let barrier = |src_stage, src_access, dst_stage, dst_access| {
            let memory = VkMemoryBarrier2 {
                sType: VK_STRUCTURE_TYPE_MEMORY_BARRIER_2,
                pNext: std::ptr::null(),
                srcStageMask: src_stage,
                srcAccessMask: src_access,
                dstStageMask: dst_stage,
                dstAccessMask: dst_access,
            };
            let info = VkDependencyInfo {
                sType: VK_STRUCTURE_TYPE_DEPENDENCY_INFO,
                pNext: std::ptr::null(),
                dependencyFlags: 0,
                memoryBarrierCount: 1,
                pMemoryBarriers: &memory,
                bufferMemoryBarrierCount: 0,
                pBufferMemoryBarriers: std::ptr::null(),
                imageMemoryBarrierCount: 0,
                pImageMemoryBarriers: std::ptr::null(),
            };
            // SAFETY: a barrier in a command buffer being recorded.
            unsafe { (ctx.dev.cmd_pipeline_barrier2)(cmd, &info) };
        };
        // The frames AMD showed of the last present read it after that present's commands, on this queue.
        barrier(VK_PIPELINE_STAGE_2_ALL_COMMANDS_BIT, VK_ACCESS_2_NONE, VK_PIPELINE_STAGE_2_COPY_BIT, VK_ACCESS_2_TRANSFER_WRITE_BIT);
        let region = VkBufferCopy { srcOffset: 0, dstOffset: 0, size: bytes };
        // SAFETY: both buffers hold `bytes`; outside a render pass.
        unsafe { (ctx.dev.cmd_copy_buffer)(cmd, staging, held, 1, &region) };
        barrier(VK_PIPELINE_STAGE_2_COPY_BIT, VK_ACCESS_2_TRANSFER_WRITE_BIT, VK_PIPELINE_STAGE_2_ALL_COMMANDS_BIT, VK_ACCESS_2_MEMORY_READ_BIT);
        Some(Held { buffer: held, margin, size })
    }

    /// Counts the frame and paints the panel into the slot's staging buffer: the buffer, the margin and the size.
    fn paint(&mut self, ctx: &VkContext, slot: usize, picture: &Picture) -> Option<(VkBuffer, u32, VkExtent2D)> {
        let now = self.started.elapsed().as_nanos() as u64;
        self.frames.frame(now, picture.shown);
        self.frame += 1;
        let level = pengvin_core::hud::level();
        if level == Level::Off {
            self.panel = None;
            return None;
        }
        let encode = encode::encoder(picture.format, picture.pq)?;
        let output = (picture.extent.width, picture.extent.height);
        if self.panel.as_ref().is_none_or(|p| p.level != level || p.output != output || now - p.built_ns >= REFRESH_NS) {
            let times = self.frames.times();
            let stats = self.sampler.gather(ctx, output, picture.title, picture.pq, level);
            let layout = layout::lay_out(level, font::atlas_for_rows(output.1), &times, &stats);
            self.panel = Some(Panel { level, output, layout, times, built_ns: now });
        }
        let panel = self.panel.as_ref()?;

        let still = &panel.layout.canvas;
        let margin = (24.0 * panel.layout.scale).round() as u32;
        let (width, height) = (still.width as u32, still.height as u32);
        if margin + width > output.0 || margin + height > output.1 {
            return None; // the picture cannot hold this level
        }
        let mut canvas = paint::Canvas {
            width: still.width,
            height: still.height,
            pixels: still.pixels.clone(),
            atlas: still.atlas,
        };
        if let Some(graph) = &panel.layout.graph {
            graph.draw(&mut canvas, &self.frames.columns(graph.columns()), &panel.times, panel.layout.scale);
        }
        if let Some(at) = panel.layout.frame_at {
            layout::frame_number(&mut canvas, at, panel.layout.tracking_64, self.frame);
        }

        let bytes = u64::from(width) * u64::from(height) * 4;
        let store = Self::upload_store(&mut self.staging, &mut self.benchmark_staging, slot, &BenchmarkLayer::None)?;
        let buffer = Self::buffer(ctx, store, bytes)?;
        // SAFETY: the buffer is mapped, host coherent and at least `bytes` long, and the card is
        // done with it: its slot's fence was waited for.
        let texels = unsafe { std::slice::from_raw_parts_mut(buffer.mapped.cast::<u32>(), canvas.pixels.len()) };
        // Most neighbours share a colour, and an HDR10 encode is not free.
        let mut last = ([0u8; 3], encode([0; 3]));
        for (texel, &pixel) in texels.iter_mut().zip(&canvas.pixels) {
            if pixel != last.0 {
                last = (pixel, encode(pixel));
            }
            *texel = last.1;
        }
        Some((buffer.buffer, margin, VkExtent2D { width, height }))
    }

    pub(crate) fn record_benchmark(
        &mut self,
        ctx: &VkContext,
        cmd: VkCommandBuffer,
        slot: usize,
        picture: &Picture,
        layer: BenchmarkLayer,
    ) -> bool {
        if matches!(layer, BenchmarkLayer::None) {
            return false;
        }
        let Some(encode) = encode::encoder(picture.format, picture.pq) else {
            return false;
        };
        let output = (picture.extent.width, picture.extent.height);
        if self
            .benchmark_panel
            .as_ref()
            .is_none_or(|panel| panel.output != output || !panel.layer.same_picture(&layer))
        {
            let canvas = match &layer {
                BenchmarkLayer::Curtain => results::curtain(output),
                BenchmarkLayer::Landing(availability) => layout::landing_hint(output, availability),
                BenchmarkLayer::PreparationError(reason) => {
                    layout::benchmark_hint(output, "Benchmark could not start", Some(reason))
                }

                BenchmarkLayer::Results(report, export, focus) => {
                    results::paint(report, export, *focus, output)
                }
                BenchmarkLayer::None => unreachable!(),
            };
            self.benchmark_panel = Some(BenchmarkPanel {
                output,
                layer,
                canvas,
            });
            self.benchmark_uploaded.fill(None);
        }
        let panel = self.benchmark_panel.as_ref().unwrap();
        let canvas = &panel.canvas;
        let bytes = canvas.pixels.len() as u64 * 4;
        let store = Self::upload_store(&mut self.staging, &mut self.benchmark_staging, slot, &panel.layer);
        let Some(store) = store else {
            return false;
        };
        let Some(buffer) = Self::buffer(ctx, store, bytes) else {
            return false;
        };
        let encoding = (picture.format, picture.pq);
        if self.benchmark_uploaded[slot] != Some(encoding) {
            upload(buffer, canvas, encode);
            self.benchmark_uploaded[slot] = Some(encoding);
        }
        let (width, height) = (canvas.width as u32, canvas.height as u32);
        let offset = if matches!(panel.layer, BenchmarkLayer::Landing(_) | BenchmarkLayer::PreparationError(_)) {
            let margin = output.1 / 24;
            (margin.min(output.0 - width), (output.1 - height).saturating_sub(margin))
        } else {
            ((output.0 - width) / 2, (output.1 - height) / 2)
        };
        copy(
            ctx,
            cmd,
            buffer.buffer,
            picture.image,
            VK_IMAGE_LAYOUT_PRESENT_SRC_KHR,
            offset,
            VkExtent2D { width, height },
        );
        matches!(panel.layer, BenchmarkLayer::Curtain)
    }

    /// The staging slot a picture painted through this layer uploads from. A benchmark layer has its own
    /// buffers: its canvas may be bigger than the perf HUD's, and its upload runs in the same command buffer.
    fn upload_store<'a>(
        staging: &'a mut [Option<VkBufferAlloc>],
        benchmark_staging: &'a mut [Option<VkBufferAlloc>],
        slot: usize,
        layer: &BenchmarkLayer,
    ) -> Option<&'a mut Option<VkBufferAlloc>> {
        let buffers = if matches!(layer, BenchmarkLayer::None) { staging } else { benchmark_staging };
        buffers.get_mut(slot)
    }

    fn buffer<'a>(
        ctx: &VkContext,
        held: &'a mut Option<VkBufferAlloc>,
        bytes: u64,
    ) -> Option<&'a VkBufferAlloc> {
        if held.as_ref().is_none_or(|b| b.size < bytes) {
            if let Some(small) = held.take() {
                ctx.destroy_buffer_alloc(small);
            }
            let made = ctx.create_buffer(
                bytes,
                VK_BUFFER_USAGE_TRANSFER_SRC_BIT,
                VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT,
                false,
            );
            match made {
                Ok(buffer) => *held = Some(buffer),
                Err(e) => {
                    tracing::warn!("performance HUD: no staging buffer: {e}");
                    return None;
                }
            }
        }
        held.as_ref().filter(|b| !b.mapped.is_null())
    }

    /// The card must be idle.
    pub(crate) fn destroy(&mut self, ctx: &VkContext) {
        self.held.fill(None);
        self.uploaded = None;
        for held in self.staging.iter_mut().chain(self.benchmark_staging.iter_mut()) {
            if let Some(buffer) = held.take() {
                ctx.destroy_buffer_alloc(buffer);
            }
        }
        if let Some(buffer) = self.shown.take() {
            ctx.destroy_buffer_alloc(buffer);
        }
    }

    pub(crate) fn invalidate_upload(&mut self) {
        self.uploaded = None;
    }
}

fn upload(buffer: &VkBufferAlloc, canvas: &paint::Canvas, encode: impl Fn([u8; 3]) -> u32) {
    // SAFETY: the mapped, coherent buffer holds the canvas and its slot fence has completed.
    let texels =
        unsafe { std::slice::from_raw_parts_mut(buffer.mapped.cast::<u32>(), canvas.pixels.len()) };
    let mut last = ([0; 3], encode([0; 3]));
    for (texel, &pixel) in texels.iter_mut().zip(&canvas.pixels) {
        if pixel != last.0 {
            last = (pixel, encode(pixel));
        }
        *texel = last.1;
    }
}

/// Copies the panel in `buffer` onto `image` at `offset`, leaving the image in `layout`.
pub(crate) fn copy(
    ctx: &VkContext,
    cmd: VkCommandBuffer,
    buffer: VkBuffer,
    image: VkImage,
    layout: VkImageLayout,
    offset: (u32, u32),
    size: VkExtent2D,
) {
    let transition = |old, new, src_access, dst_access| {
        crate::vk::retile::cmd_transition_image(
            ctx,
            cmd,
            image,
            VK_IMAGE_ASPECT_COLOR_BIT,
            old,
            new,
            VK_PIPELINE_STAGE_2_ALL_COMMANDS_BIT,
            src_access,
            VK_PIPELINE_STAGE_2_ALL_COMMANDS_BIT,
            dst_access,
        );
    };
    transition(
        layout,
        VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
        VK_ACCESS_2_MEMORY_WRITE_BIT,
        VK_ACCESS_2_TRANSFER_WRITE_BIT,
    );
    record_copy(ctx, cmd, buffer, image, offset, size);
    transition(
        VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
        layout,
        VK_ACCESS_2_TRANSFER_WRITE_BIT,
        VK_ACCESS_2_MEMORY_READ_BIT,
    );
}

fn record_copy(
    ctx: &VkContext,
    cmd: VkCommandBuffer,
    buffer: VkBuffer,
    image: VkImage,
    offset: (u32, u32),
    size: VkExtent2D,
) {
    let region = VkBufferImageCopy2 {
        sType: VK_STRUCTURE_TYPE_BUFFER_IMAGE_COPY_2,
        pNext: std::ptr::null(),
        bufferOffset: 0,
        bufferRowLength: 0,
        bufferImageHeight: 0,
        imageSubresource: VkImageSubresourceLayers {
            aspectMask: VK_IMAGE_ASPECT_COLOR_BIT,
            mipLevel: 0,
            baseArrayLayer: 0,
            layerCount: 1,
        },
        imageOffset: VkOffset3D {
            x: offset.0 as i32,
            y: offset.1 as i32,
            z: 0,
        },
        imageExtent: VkExtent3D {
            width: size.width,
            height: size.height,
            depth: 1,
        },
    };
    let info = VkCopyBufferToImageInfo2 {
        sType: VK_STRUCTURE_TYPE_COPY_BUFFER_TO_IMAGE_INFO_2,
        pNext: std::ptr::null(),
        srcBuffer: buffer,
        dstImage: image,
        dstImageLayout: VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
        regionCount: 1,
        pRegions: &region,
    };
    // SAFETY: outside a render pass, the buffer holds the region and the region is inside the image.
    unsafe { (ctx.dev.cmd_copy_buffer_to_image2)(cmd, &info) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn benchmark_layer_stages_its_pixels_apart_from_the_performance_hud_slot() {
        // Arrange: the two stores a single present slot uses.
        let mut hud = Hud::new(2);
        // Act: ask for the same slot as the perf HUD and as a benchmark layer.
        let performance = std::ptr::from_mut(
            Hud::upload_store(&mut hud.staging, &mut hud.benchmark_staging, 0, &BenchmarkLayer::None).unwrap(),
        );
        let benchmark = std::ptr::from_mut(
            Hud::upload_store(&mut hud.staging, &mut hud.benchmark_staging, 0, &BenchmarkLayer::Curtain).unwrap(),
        );
        // Assert: distinct buffers, so the benchmark upload cannot destroy or rewrite the perf HUD's copy source.
        assert_ne!(
            performance, benchmark,
            "the benchmark layer shares the performance HUD's staging slot"
        );
    }

    #[test]
    fn alpha_premultiplies_the_panel_and_scale_changes_its_footprint() {
        let atlas = font::atlas_for_rows(1080);
        let canvas = paint::Canvas::new(100, 200, paint::Colour(200, 80, 40, 255), atlas);
        let appearance = Appearance {
            alpha: Some(0.5), scale: 1.5, upscaler: "-",
        };
        for level in [Level::Fps, Level::Frame, Level::Full, Level::Ultra] {
            let pixels = encode::plane_pixels(&canvas, appearance.opacity(level));
            assert_eq!(pixels[0], [100, 40, 20, 128]);
        }
        let [left, top, right, bottom] = appearance.placement(&canvas, 1.0, (800, 600));
        assert_eq!(((right - left) * 800.0).round(), 150.0);
        assert_eq!(((bottom - top) * 600.0).round(), 300.0);
        let [_, _, right, bottom] = appearance.placement(&canvas, 1.0, (130, 170));
        assert!(right <= 1.0 && bottom <= 1.0);
    }
}
