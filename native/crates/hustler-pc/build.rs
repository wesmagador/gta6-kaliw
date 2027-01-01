// SPDX-License-Identifier: GPL-3.0-or-later
// Rebuild Hustler's helper shaders from the recipes in shaders/*.hlsl.
// These are independent of the player's offline render.pack.
use std::env;
use std::path::PathBuf;
use std::process::Command;

const SHADERS: &[(&str, &str, &str)] = &[
    ("quad_mask.hlsl", "quad_mask.dxil", "-T ps_6_0 -E main"),
    ("rays.hlsl", "rays_triangles.dxil", "-T cs_6_6 -E triangles"),
    ("rays.hlsl", "rays_corners.dxil", "-T cs_6_6 -E corners"),
    ("rays.hlsl", "rays_positions.dxil", "-T cs_6_6 -E positions"),
    ("rays.hlsl", "rays_instances.dxil", "-T cs_6_6 -E instances"),
    ("rectangles.hlsl", "rectangles.dxil", "-T gs_6_0 -E main"),
    (
        "rectangles.hlsl",
        "rectangles_c4_t2.dxil",
        "-T gs_6_0 -E main -D COLOUR=float4 -D FIRST=float2",
    ),
    (
        "rectangles.hlsl",
        "rectangles_t2.dxil",
        "-T gs_6_0 -E main -D FIRST=float2",
    ),
    (
        "rectangles.hlsl",
        "rectangles_t4.dxil",
        "-T gs_6_0 -E main -D FIRST=float4",
    ),
    (
        "rectangles.hlsl",
        "rectangles_t4_t4.dxil",
        "-T gs_6_0 -E main -D FIRST=float4 -D SECOND=float4",
    ),
    (
        "sampler_places.hlsl",
        "sampler_places.dxil",
        "-T cs_6_0 -E main",
    ),
    ("screen.hlsl", "screen_corner.dxil", "-T vs_6_6 -E corner"),
    ("screen.hlsl", "screen_texel.dxil", "-T ps_6_6 -E texel"),
    ("screen.hlsl", "screen_pair.dxil", "-T ps_6_6 -E pair"),
    ("screen.hlsl", "screen_pane.dxil", "-T ps_6_6 -E pane"),
    ("sheet.hlsl", "sheet_range.dxil", "-T cs_6_6 -E range"),
    ("sheet.hlsl", "sheet_tile.dxil", "-T cs_6_6 -E tile"),
    ("wake.hlsl", "wake.dxil", "-T cs_6_0 -E main"),
];

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let dxc = env::var_os("DXC").unwrap_or_else(|| "dxc".into());
    println!("cargo:rerun-if-env-changed=DXC");
    println!("cargo:rerun-if-changed=shaders");
    // A different compiler can change DXIL even when the recipe is identical.
    if std::path::Path::new(&dxc).is_absolute() {
        println!("cargo:rerun-if-changed={}", dxc.to_string_lossy());
    } else {
        println!("cargo:rerun-if-env-changed=PATH");
    }
    for &(input, output, options) in SHADERS {
        let status = Command::new(&dxc)
            .args(options.split_ascii_whitespace())
            .arg("-Fo")
            .arg(out.join(output))
            .arg(PathBuf::from("shaders").join(input))
            .status()
            .expect("Install the DirectX Shader Compiler or set DXC to its executable");
        assert!(
            status.success(),
            "DXC failed to compile {output} from {input}"
        );
    }
}
