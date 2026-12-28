// Kaliw, 2026-12-28. Ported from Kaliw's `larp-gpu/src/{ffx,fsr}.rs`, GPL-3.0-or-later.
//! AMD's FSR in the place of the engine's own upscaler: the second answer of [`super::dlss`], for `upscaler = fsr` and for cards without DLSS.
//!
//! What the engine calls for is AMD's library, by its public interface (`ffx_api.h`, `ffx_upscale.h`). So its own descriptions go on to AMD's
//! library for Windows, with a device, a list and textures of ours in the place of the console's. The library takes the newest version the card has
//! (FSR 4 on those that have it, else FSR 3.1). It is loaded from the folder `LARP_FSR_PATH` names, or `fsr` beside the program; nothing of AMD's is
//! part of this one.
use std::ffi::{CStr, c_void};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use super::dlss::Given;

const LOADER: &str = "amd_fidelityfx_loader_dx12.dll";

const OK: u32 = 0;
const QUERY_GET_VERSIONS: u64 = 4;
const QUERY_GET_PROVIDER_VERSION: u64 = 6;
const CREATE_BACKEND_DX12: u64 = 2;
const CREATE_UPSCALE: u64 = 0x0001_0000;
const CREATE_UPSCALE_VERSION: u64 = 0x0001_000B;
/// `FfxApiResourceState`: written by a shader, read by one that computes.
const WRITTEN: u32 = 1 << 1;
const READ: u32 = 1 << 2;

/// How every description begins.
#[repr(C)]
#[derive(Clone, Copy)]
struct Header {
    kind: u64,
    next: *mut Header,
}

impl Header {
    const fn new(kind: u64) -> Header {
        Header { kind, next: std::ptr::null_mut() }
    }
}

/// `FfxApiResource`, with its `FfxApiResourceDescription`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Resource {
    resource: *mut c_void,
    kind: u32,
    format: u32,
    width: u32,
    height: u32,
    depth: u32,
    mips: u32,
    flags: u32,
    usage: u32,
    state: u32,
}

const NONE: Resource =
    Resource { resource: std::ptr::null_mut(), kind: 0, format: 0, width: 0, height: 0, depth: 0, mips: 0, flags: 0, usage: 0, state: 0 };

/// `ffxCreateContextDescUpscale`.
#[repr(C)]
struct Create {
    header: Header,
    flags: u32,
    render: [u32; 2],
    output: [u32; 2],
    message: Option<unsafe extern "C" fn(u32, *const u16)>,
}

/// `ffxCreateContextDescUpscaleVersion`: of which version the engine's descriptions are.
#[repr(C)]
struct Version {
    header: Header,
    version: u32,
}

/// `ffxCreateBackendDX12Desc`.
#[repr(C)]
struct Backend {
    header: Header,
    device: *mut c_void,
}

/// `ffxDispatchDescUpscale`: colour, depth, motion, exposure, two masks, output. What stands behind them stays as the engine wrote it.
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Dispatch {
    header: Header,
    list: *mut c_void,
    resources: [Resource; 7],
    jitter: [f32; 2],
    motion_scale: [f32; 2],
    render: [u32; 2],
    output: [u32; 2],
    sharpen: u8,
    sharpness: f32,
    milliseconds: f32,
    before_exposure: f32,
    reset: u8,
    planes: [f32; 2],
    fov: f32,
    metres: f32,
    flags: u32,
}

const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<Resource>() == 0x30 && size_of::<Create>() == 0x30 && size_of::<Dispatch>() == 0x1B0);
    assert!(offset_of!(Dispatch, jitter) == 0x168 && offset_of!(Dispatch, output) == 0x180);
    assert!(offset_of!(Dispatch, sharpness) == 0x18C && offset_of!(Dispatch, reset) == 0x198 && offset_of!(Dispatch, flags) == 0x1AC);
};

#[repr(C)]
struct Versions {
    header: Header,
    of: u64,
    device: *mut c_void,
    count: *mut u64,
    ids: *mut u64,
    names: *mut *const std::ffi::c_char,
}

#[repr(C)]
struct Provider {
    header: Header,
    id: u64,
    name: *const std::ffi::c_char,
}

type Handle = *mut c_void;

/// The library's functions.
struct Api {
    create: unsafe extern "C" fn(*mut Handle, *mut Header, *const c_void) -> u32,
    destroy: unsafe extern "C" fn(*mut Handle, *const c_void) -> u32,
    query: unsafe extern "C" fn(*mut Handle, *mut Header) -> u32,
    dispatch: unsafe extern "C" fn(*mut Handle, *const Header) -> u32,
    device: ID3D12Device,
}

static API: OnceLock<Api> = OnceLock::new();

/// FSR can be used.
pub(super) fn ready() -> bool {
    API.get().is_some()
}

/// Where the library is; nothing: nowhere.
fn library() -> Option<PathBuf> {
    let named = std::env::var_os("LARP_FSR_PATH").filter(|p| !p.is_empty()).map(PathBuf::from);
    let beside = || Some(std::env::current_exe().ok()?.parent()?.join("fsr"));
    Some(named.or_else(beside)?.join(LOADER)).filter(|path| path.is_file())
}

/// Whether there is something to make ready.
pub(super) fn wanted() -> bool {
    library().is_some()
}

/// Loads the library and asks it what it has for this card. What there is to say.
pub(super) fn prepare(device: &ID3D12Device) -> Result<String, String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};
    let path = library().ok_or_else(|| format!("no {LOADER}"))?;
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: a path with its end. (That way of looking finds what the library loads in turn beside it.)
    let module = unsafe { LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
    if module.is_null() {
        return Err(format!("{} does not load ({})", path.display(), std::io::Error::last_os_error()));
    }
    let function = |name: &CStr| {
        // SAFETY: a loaded library and a text with its end.
        unsafe { GetProcAddress(module, name.as_ptr().cast()) }.map(|f| f as usize).ok_or_else(|| format!("{LOADER} has no {}", name.to_string_lossy()))
    };
    // SAFETY: the library's functions, as `ffx_api.h` has them.
    let api = unsafe {
        Api {
            create: std::mem::transmute::<usize, unsafe extern "C" fn(*mut Handle, *mut Header, *const c_void) -> u32>(function(c"ffxCreateContext")?),
            destroy: std::mem::transmute::<usize, unsafe extern "C" fn(*mut Handle, *const c_void) -> u32>(function(c"ffxDestroyContext")?),
            query: std::mem::transmute::<usize, unsafe extern "C" fn(*mut Handle, *mut Header) -> u32>(function(c"ffxQuery")?),
            dispatch: std::mem::transmute::<usize, unsafe extern "C" fn(*mut Handle, *const Header) -> u32>(function(c"ffxDispatch")?),
            device: device.clone(),
        }
    };
    let versions = versions(&api);
    if versions.is_empty() {
        return Err(format!("{} has no upscaler for this card", path.display()));
    }
    let said = format!("ready ({}; versions {})", path.display(), versions.join(", "));
    let _ = API.set(api);
    Ok(said)
}

/// What the library has for this card, the newest first.
fn versions(api: &Api) -> Vec<String> {
    let mut count = 0;
    let mut asked = Versions {
        header: Header::new(QUERY_GET_VERSIONS),
        of: CREATE_UPSCALE,
        device: api.device.as_raw(),
        count: &mut count,
        ids: std::ptr::null_mut(),
        names: std::ptr::null_mut(),
    };
    // SAFETY: a question without a context, whose answer is a number.
    if unsafe { (api.query)(std::ptr::null_mut(), &mut asked.header) } != OK || count == 0 {
        return Vec::new();
    }
    let room = count as usize;
    let (mut ids, mut names) = (vec![0u64; room], vec![std::ptr::null(); room]);
    (asked.ids, asked.names) = (ids.as_mut_ptr(), names.as_mut_ptr());
    // SAFETY: as above, with room for as many as it said.
    if unsafe { (api.query)(std::ptr::null_mut(), &mut asked.header) } != OK {
        return Vec::new();
    }
    // SAFETY: texts with an end that the library keeps.
    names.iter().take(count as usize).map(|&name| unsafe { said(name) }.unwrap_or_else(|| "?".into())).collect()
}

/// # Safety
/// Nothing, or a text with an end.
unsafe fn said(text: *const std::ffi::c_char) -> Option<String> {
    // SAFETY: the caller's.
    (!text.is_null()).then(|| unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned())
}

/// What the library itself has to say, the first times.
unsafe extern "C" fn message(kind: u32, text: *const u16) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if text.is_null() || SAID.fetch_add(1, Relaxed) >= 50 {
        return;
    }
    // SAFETY: the library's text, with an end.
    let text = unsafe { std::slice::from_raw_parts(text, (0..).take_while(|&i| *text.add(i) != 0).count()) };
    tracing::warn!("FSR: the library says ({}): {}", if kind == 0 { "error" } else { "warning" }, String::from_utf16_lossy(text).trim_end());
}

/// The version in the chain behind the engine's description of what it wants made.
///
/// # Safety
/// A description as `ffx_api.h` has them.
pub(super) unsafe fn version(desc: *const u8) -> Option<u32> {
    // SAFETY: the caller's.
    unsafe {
        let mut next = desc.cast::<Header>().read_unaligned().next;
        // (The engine has two behind it: what its console is, and this.)
        for _ in 0..8 {
            if next.is_null() {
                return None;
            }
            if (&raw const (*next).kind).read_unaligned() == CREATE_UPSCALE_VERSION {
                return Some((&raw const (*next.cast::<Version>()).version).read_unaligned());
            }
            next = (&raw const (*next).next).read_unaligned();
        }
    }
    None
}

/// FSR for one pair of sizes. (One caller at a time.)
pub(super) struct Upscaler {
    handle: Mutex<Within>,
    pub(super) render: [u32; 2],
    pub(super) output: [u32; 2],
    /// As [`super::dlss`] has it: what was chosen when it was made.
    pub(super) of: u64,
}

struct Within {
    handle: Handle,
    /// The last picture was not made: what it knows of those before is of no use.
    gap: bool,
}

// SAFETY: the library's own, used under its lock.
unsafe impl Send for Within {}

impl Upscaler {
    pub(super) fn new(flags: u32, version: Option<u32>, render: [u32; 2], output: [u32; 2], of: u64) -> Result<Upscaler, String> {
        let api = API.get().ok_or("the library is not there")?;
        alive(api)?;
        let mut behind = Version { header: Header::new(CREATE_UPSCALE_VERSION), version: version.unwrap_or_default() };
        let mut backend = Backend { header: Header::new(CREATE_BACKEND_DX12), device: api.device.as_raw() };
        if version.is_some() {
            backend.header.next = &mut behind.header;
        }
        let mut create = Create { header: Header { kind: CREATE_UPSCALE, next: &mut backend.header }, flags, render, output, message: Some(message) };
        let mut handle = std::ptr::null_mut();
        // SAFETY: descriptions that live for the call.
        let result = unsafe { (api.create)(&mut handle, &mut create.header, std::ptr::null()) };
        if result != OK || handle.is_null() {
            return Err(format!("the library makes no upscaler ({result})"));
        }
        let mut asked = Provider { header: Header::new(QUERY_GET_PROVIDER_VERSION), id: 0, name: std::ptr::null() };
        // SAFETY: what was made above; the answer is a text the library keeps.
        let is = unsafe { if (api.query)(&mut handle, &mut asked.header) == OK { said(asked.name) } else { None } };
        tracing::info!("FSR: {}x{} becomes {}x{}, version {}, flags {flags:#x}", render[0], render[1], output[0], output[1], is.as_deref().unwrap_or("?"));
        Ok(Upscaler { handle: Mutex::new(Within { handle, gap: false }), render, output, of })
    }

    /// Records a picture. The textures are where shaders read them, and the output where they write.
    ///
    /// # Safety
    /// `desc` is the engine's description of it; the list is open, and what it uses, this too, lives until it has run.
    pub(super) unsafe fn picture(&self, desc: *const u8, list: &ID3D12GraphicsCommandList7, given: &Given) -> Result<(), String> {
        let api = API.get().ok_or("the library is not there")?;
        let mut within = self.handle.lock().unwrap_or_else(PoisonError::into_inner);
        let reset = std::mem::replace(&mut within.gap, true);
        // (It uses a device that is gone as if it were there.)
        alive(api)?;
        // SAFETY: the caller's.
        let theirs = unsafe { desc.cast::<Dispatch>().read_unaligned() };
        let ours = ours(&theirs, list.as_raw(), given, reset);
        // SAFETY: the caller's; the description lives for the call.
        match unsafe { (api.dispatch)(&mut within.handle, &ours.header) } {
            OK => {
                within.gap = false;
                Ok(())
            }
            result => Err(format!("the library refuses ({result})")),
        }
    }
}

impl Drop for Upscaler {
    fn drop(&mut self) {
        let Some(api) = API.get() else { return };
        let within = self.handle.get_mut().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: the library's own, which no list uses any more.
        let result = unsafe { (api.destroy)(&mut within.handle, std::ptr::null()) };
        if result != OK {
            tracing::warn!("FSR: an upscaler could not be given back ({result})");
        }
    }
}

fn alive(api: &Api) -> Result<(), String> {
    // SAFETY: a plain question.
    unsafe { api.device.GetDeviceRemovedReason() }.map_err(|e| format!("the card stopped: {e}"))
}

/// The engine's description with a list and textures of ours. (The two masks are left out: they are no more than hints, and nobody says how they lie.)
fn ours(theirs: &Dispatch, list: *mut c_void, given: &Given, reset: bool) -> Dispatch {
    let read = |texture: &ID3D12Resource| resource(texture, READ);
    Dispatch {
        header: Header { next: std::ptr::null_mut(), ..theirs.header },
        list,
        resources: [read(given.color), read(given.depth), read(given.motion), given.exposure.map_or(NONE, read), NONE, NONE, resource(given.output, WRITTEN)],
        sharpen: 0,
        sharpness: 0.0,
        reset: u8::from(reset || theirs.reset != 0),
        ..*theirs
    }
}

/// `ffxApiGetResourceDX12`.
fn resource(texture: &ID3D12Resource, state: u32) -> Resource {
    const DEPTH: u32 = 1 << 2;
    const STENCIL: u32 = 1 << 5;
    const WRITABLE: u32 = 1 << 1;
    // SAFETY: a plain question to a live texture.
    let desc = unsafe { texture.GetDesc() };
    let mut usage = match desc.Format {
        DXGI_FORMAT_D16_UNORM | DXGI_FORMAT_D32_FLOAT => DEPTH,
        DXGI_FORMAT_D24_UNORM_S8_UINT | DXGI_FORMAT_D32_FLOAT_S8X24_UINT => DEPTH | STENCIL,
        _ => 0,
    };
    if desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS) {
        usage |= WRITABLE;
    }
    let kind = match (desc.Dimension, desc.DepthOrArraySize) {
        (D3D12_RESOURCE_DIMENSION_TEXTURE1D, _) => 1,
        (D3D12_RESOURCE_DIMENSION_TEXTURE2D, 6) => 3,
        (D3D12_RESOURCE_DIMENSION_TEXTURE2D, _) => 2,
        (D3D12_RESOURCE_DIMENSION_TEXTURE3D, _) => 4,
        _ => 0,
    };
    Resource {
        resource: texture.as_raw(),
        kind,
        format: format(desc.Format),
        width: desc.Width as u32,
        height: desc.Height,
        depth: desc.DepthOrArraySize.into(),
        mips: desc.MipLevels.into(),
        flags: 0,
        usage,
        state,
    }
}

/// `ffxApiGetSurfaceFormatDX12`; 0: it has none for it.
fn format(format: DXGI_FORMAT) -> u32 {
    match format {
        DXGI_FORMAT_R32G32B32A32_TYPELESS => 1,
        DXGI_FORMAT_R32G32B32A32_UINT => 2,
        DXGI_FORMAT_R32G32B32A32_FLOAT => 3,
        DXGI_FORMAT_R16G16B16A16_FLOAT => 4,
        DXGI_FORMAT_R32G32_FLOAT => 6,
        DXGI_FORMAT_X32_TYPELESS_G8X24_UINT | DXGI_FORMAT_X24_TYPELESS_G8_UINT | DXGI_FORMAT_R8_UINT => 7,
        DXGI_FORMAT_R24G8_TYPELESS | DXGI_FORMAT_D24_UNORM_S8_UINT | DXGI_FORMAT_R24_UNORM_X8_TYPELESS | DXGI_FORMAT_R32_UINT => 8,
        DXGI_FORMAT_R8G8B8A8_TYPELESS => 9,
        DXGI_FORMAT_R8G8B8A8_UNORM => 10,
        DXGI_FORMAT_R8G8B8A8_SNORM => 11,
        DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => 12,
        DXGI_FORMAT_B8G8R8A8_TYPELESS => 13,
        DXGI_FORMAT_B8G8R8A8_UNORM => 14,
        DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => 15,
        DXGI_FORMAT_R11G11B10_FLOAT => 16,
        DXGI_FORMAT_R10G10B10A2_UNORM => 17,
        DXGI_FORMAT_R16G16_FLOAT => 18,
        DXGI_FORMAT_R16G16_UINT => 19,
        DXGI_FORMAT_R16_FLOAT => 21,
        DXGI_FORMAT_R16_UINT => 22,
        DXGI_FORMAT_D16_UNORM | DXGI_FORMAT_R16_UNORM => 23,
        DXGI_FORMAT_R16_SNORM => 24,
        DXGI_FORMAT_R8_UNORM | DXGI_FORMAT_A8_UNORM => 25,
        DXGI_FORMAT_R8G8_UNORM => 26,
        DXGI_FORMAT_R8G8_UINT => 27,
        DXGI_FORMAT_R32G8X24_TYPELESS
        | DXGI_FORMAT_D32_FLOAT_S8X24_UINT
        | DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS
        | DXGI_FORMAT_D32_FLOAT
        | DXGI_FORMAT_R32_FLOAT => 28,
        DXGI_FORMAT_R9G9B9E5_SHAREDEXP => 29,
        DXGI_FORMAT_R16G16B16A16_TYPELESS => 30,
        DXGI_FORMAT_R32G32_TYPELESS => 31,
        DXGI_FORMAT_R10G10B10A2_TYPELESS => 32,
        DXGI_FORMAT_R16G16_TYPELESS => 33,
        DXGI_FORMAT_R16_TYPELESS => 34,
        DXGI_FORMAT_R8_TYPELESS => 35,
        DXGI_FORMAT_R8G8_TYPELESS => 36,
        DXGI_FORMAT_R32_TYPELESS => 37,
        DXGI_FORMAT_R8_SNORM => 39,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_is_found_behind_what_the_console_is() {
        let mut version_ = Version { header: Header::new(CREATE_UPSCALE_VERSION), version: 0x0100_2003 };
        let mut console = Header { kind: 0x77, next: &mut version_.header };
        let mut create = Header { kind: CREATE_UPSCALE, next: &mut console };
        // SAFETY: descriptions of this test's.
        unsafe {
            assert_eq!(version((&raw const create).cast()), Some(0x0100_2003));
            create.next = std::ptr::null_mut();
            assert_eq!(version((&raw const create).cast()), None);
            // (One that leads back to itself ends all the same.)
            let mut round = Header::new(0x77);
            round.next = &raw mut round;
            assert_eq!(version((&raw const round).cast()), None);
        }
    }

    #[test]
    fn formats_have_the_library_s_numbers() {
        assert_eq!([DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R11G11B10_FLOAT, DXGI_FORMAT_R16G16_FLOAT].map(format), [4, 16, 18]);
        assert_eq!([DXGI_FORMAT_R32G8X24_TYPELESS, DXGI_FORMAT_D32_FLOAT, DXGI_FORMAT_BC7_UNORM].map(format), [28, 28, 0]);
    }
}
