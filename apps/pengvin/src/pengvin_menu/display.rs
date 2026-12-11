#![allow(unsafe_code, non_snake_case)]

pub const MODE_WINDOWED: i32 = 1;

pub fn mode_name(mode: i32) -> &'static str {
    match mode {
        MODE_WINDOWED => "Windowed",
        _ => "Fullscreen",
    }
}

pub fn install() {}

pub fn apply_live(mode: i32, res_preset: i32) {
    let want_fullscreen = mode != MODE_WINDOWED;
    pengvin_win32::window::set_fullscreen(want_fullscreen);
    pengvin_gpu::vk::swapchain::request_live_resize();
    super::log(&format!(
        "display: applied native {} (fullscreen={want_fullscreen}, res={})",
        mode_name(mode),
        super::config::output_res_name(res_preset)
    ));
}
