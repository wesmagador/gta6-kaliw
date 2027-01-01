//! Beside the file, which the native renderer's menu compiles as well with settings of its own.
use super::catalog::*;
use super::controls::{self, Id};
use super::host::{definitions, mnk};

/// Linhas de opções que só o renderizador nativo tem.
const NATIVE_ONLY: [&str; 7] = [
    "frame_pacing", "live_vsync", "panel_side", "players_corner", "server_corner", "sidebar_mods", "sidebar_online",
];

#[test]
fn every_setting_and_control_appears_once_with_short_distinct_copy() {
    let mut expected: Vec<_> = definitions()
        .filter(|s| (!s.at_launch() && !s.ini_only()) || s.key == "resolution")
        .map(|s| Item::Option(s.key))
        .collect();
    expected.extend([
        Id::AimSensitivity, Id::StickSensitivity, Id::InvertY, Id::SprintMode, Id::KeyboardDriving,
        Id::VehicleAutoCenter, Id::NativeActions, Id::WheelWeaponSwitch, Id::AutoPadLayout,
        Id::PromptStyle, Id::ResetDefaults,
    ].map(Item::Control));
    expected.extend((0..mnk::CONTROLS.len()).map(|i| Item::Control(Id::Bind(i))));

    for tab in Tab::ALL {
        let mut labels = std::collections::HashSet::new();
        for &item in groups(tab).iter().flat_map(|g| g.items) {
            if matches!(item, Item::Option(key) if NATIVE_ONLY.contains(&key)) {
                continue;
            }
            let at = expected.iter().position(|&i| i == item)
                .unwrap_or_else(|| panic!("unknown or repeated row {item:?} in {tab:?}"));
            expected.swap_remove(at);
            let (label, about) = match item {
                Item::Option(key) => {
                    let w = words(key);
                    (w.label, w.about)
                }
                Item::Control(id) => controls::words(id),
            };
            assert!((1..=44).contains(&label.chars().count()), "{tab:?}: {label}");
            assert!((1..=240).contains(&about.chars().count()), "{label}: {about}");
            assert!(labels.insert(label), "duplicate {label} in {tab:?}");
        }
    }
    assert!(expected.is_empty(), "missing rows: {expected:?}");
}

#[test]
fn controls_match_the_actual_ranges() {
    for def in definitions() {
        if let [off, on] = def.choices && (off.text, on.text) == ("off", "on") {
            assert_eq!(kind(def), Kind::Switch, "{}", def.key);
        } else if def.choices.iter().all(|c| c.text.ends_with('%')) {
            assert_eq!(kind(def), Kind::Slider, "{}", def.key);
        }
    }
    let control = |key: &str| kind(definitions().find(|s| s.key == key).unwrap());
    assert_eq!(control("resolution"), Kind::Stepper);
    assert_eq!(control("rt_directional_shadows"), Kind::Stepper);
    assert_eq!(control("first_person_fov"), Kind::Slider);
    assert_eq!(choice("upscaler", "off"), "TAAU");
    assert_eq!(choice("hdr_paper_white", "150"), "150 nits");
    assert_eq!(choice("first_person_fov", "90"), "90°");
}

#[test]
fn all_choices_are_reachable_and_right_increases_detail() {
    for def in definitions() {
        let mut indices = order(def);
        indices.sort_unstable();
        assert_eq!(indices, (0..def.choices.len()).collect::<Vec<_>>(), "{}", def.key);
    }
    let steps = |key: &str| {
        let def = definitions().find(|s| s.key == key).unwrap();
        order(def).into_iter().map(|i| choice(key, def.choices[i].text)).collect::<Vec<_>>()
    };
    assert_eq!(steps("perf_overlay"), ["desativado", "Simples", "Completo"]);
    assert_eq!(steps("texture_detail"), ["Um quarto", "Metade", "Completa"]);
    assert_eq!(steps("upscaler_mode"), [
        "Ultra desempenho", "Desempenho", "Equilibrado", "Qualidade", "Ultra qualidade", "Nativo",
    ]);
    assert_eq!(steps("neural_rendering_scale"), ["25%", "50%", "75%", "100%"]);
    assert_eq!(steps("perf_alerts"), ["desativado", "Automático", "Sempre"]);
    assert_eq!(steps("display_mode"), ["Janela", "Sem bordas"]);
    let scales = steps("scaling_mode");
    assert_eq!(scales[0], "1/2");
    assert_eq!(scales.last().unwrap(), "1/1");
}

#[test]
fn visibility_follows_effective_values() {
    for (key, parent, shown_when_on) in [
        ("upscaler_mode", "upscaler", true),
        ("upscaler_sharpening", "upscaler", true),
        ("scaling_mode", "upscaler", false),
        ("frame_generator", "frame_generation", true),
        ("neural_rendering_scale", "neural_rendering", true),
        ("gamma", "hdr", false),
        ("hdr_peak_brightness", "hdr", true),
        ("hdr_brightness", "hdr", true),
        ("hdr_black_level", "hdr", true),
        ("hdr_paper_white", "hdr", true),
        ("first_person_fov", "first_person", true),
        ("motion_blur_limit", "motion_blur", true),
        ("motion_blur_scale", "motion_blur", true),
        ("frame_warp_reach", "frame_warp", true),
    ] {
        for value in [0.0, 1.0] {
            let shown = relevant(key, &|read| {
                assert_eq!(read, parent, "{key}");
                value
            });
            assert_eq!(shown, (value > 0.0) == shown_when_on, "{key} with {parent} = {value}");
        }
    }
    for upscaler in [0.0, 1.0, 2.0, 3.0] {
        for strength in [0.0, 0.1] {
            let shown = relevant("upscaler_sharpener", &|key| match key {
                "upscaler" => upscaler,
                "upscaler_sharpening" => strength,
                _ => panic!("unexpected dependency {key}"),
            });
            assert_eq!(shown, upscaler > 0.0 && strength > 0.0);
        }
    }
}
