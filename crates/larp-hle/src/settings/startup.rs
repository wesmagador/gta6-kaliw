//! Options a launcher gives at the start (a `LARP_*` variable or an argument),
//! offered in the menu and in `settings.ini` as well.
//!
//! `default` follows the launcher. A choice of the player's wins over it: the
//! options' `Setting::env` is therefore `None`, because a launcher sets most
//! of these variables at every start and would otherwise lock their rows.
//!
//! The code that reads the variables does so once, at different points of the
//! start. [`apply`] settles them first, so none of it has to know this file.
//! The set of options is the one of America's launcher and VODKA Continued.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

use super::{Setting, Target, When, file, parse, read_settings};
use larp_game::settings::{Choice, Page};

const SWITCH: &[Choice] = &[Choice { text: "off", value: 0.0 }, Choice { text: "on", value: 1.0 }];

macro_rules! megabytes {
    ($($n:literal),+) => {
        &[Choice { text: "auto", value: 0.0 }, $(Choice { text: stringify!($n), value: $n as f64 }),+]
    };
}

const fn option(key: &'static str, label: &'static str, about: &'static str, choices: &'static [Choice]) -> Setting {
    Setting {
        key,
        page: Page::Picture,
        label,
        about,
        target: Target::Startup,
        choices,
        when: When::Start("read once when the program starts"),
        env: None,
    }
}

pub(super) const EXTRA: &[Setting] = &[
    option("native_renderer", "Native PC renderer",
        "Experimental. Draws with a separate PC renderer. The first start prepares shaders for minutes.", SWITCH),
    option("ray_tracing", "Hardware ray tracing",
        "Off traces rays against an empty scene: less GPU work, no ray-traced shadows, reflections or light.", SWITCH),
    option("async_compute", "Async compute queue", "Runs the game's compute work beside its graphics work on the GPU.", SWITCH),
    option("ultrawide", "Ultrawide", "Patches the picture and interface for screens wider than 16:9.", SWITCH),
    option("vsync", "VSync", "Waits for the screen before each frame is shown.", SWITCH),
    option("allow_tearing", "Allow tearing", "Shows a frame as soon as it is ready. VSync wins over it.", SWITCH),
    option("weather_fix", "Weather fix", "Installs the fixes for the game's weather tables.", SWITCH),
    option("fix_road_loading", "Fix road loading", "Reads the world with six storage workers.", SWITCH),
    option("skip_intro", "Skip intro", "Goes past the opening videos to the start screen.", SWITCH),
    option("stream_budget", "Stream budget (MB)",
        "Target for streamed textures and geometry. auto goes by the card's memory.",
        megabytes!(1024, 1536, 2048, 2560, 3072, 3400, 4096, 5120, 6144, 8192)),
];

/// The title's own argument for [`EXTRA`]'s `skip_intro`. It reads `argv[1]` alone.
pub const SKIP_INTRO: &str = "-skipToIIS";

/// One option a variable carries: how a value reads, and what to set for on and for off (`None`: remove it).
struct Variable {
    key: &'static str,
    name: &'static str,
    is_on: fn(&str) -> bool,
    on: Option<&'static str>,
    off: Option<&'static str>,
}

fn yes(text: &str) -> bool {
    matches!(text, "1" | "on" | "true")
}

// `is_on` agrees with the one place that reads each variable. An unset one reads as "".
const VARIABLES: &[Variable] = &[
    // larp_gpu::rt
    Variable { key: "ray_tracing", name: "LARP_RT", is_on: |v| v != "off", on: Some("hardware"), off: Some("off") },
    // larp_gpu::queues
    Variable {
        key: "async_compute",
        name: "LARP_ASYNC_COMPUTE",
        is_on: |v| !matches!(v, "0" | "off" | "false" | "no"),
        on: None,
        off: Some("0"),
    },
    // apps/larp mods.rs
    Variable { key: "ultrawide", name: "LARP_ULTRAWIDE", is_on: |v| v == "1", on: Some("1"), off: None },
    // larp_gpu::host
    Variable { key: "vsync", name: "LARP_VSYNC", is_on: yes, on: Some("1"), off: None },
    Variable { key: "allow_tearing", name: "LARP_NO_TEARING", is_on: |v| !yes(v), on: None, off: Some("1") },
    // apps/larp weather.rs
    Variable { key: "weather_fix", name: "LARP_WEATHER_FIX", is_on: |v| v == "1", on: Some("1"), off: None },
    // modules::dstorage
    Variable {
        key: "fix_road_loading",
        name: "LARP_DSTORAGE_WORKERS",
        is_on: |v| v.parse::<usize>().is_ok(),
        on: Some("6"),
        off: None,
    },
];

/// What the launcher gave, by key: the options' default values.
static LAUNCHED: OnceLock<BTreeMap<&'static str, f64>> = OnceLock::new();

/// The launcher's variables as they were, for a process that replaces this one
/// (`modules::lifecycle::relaunch`): it inherits what [`apply`] made of them.
/// Not a `LARP_` name: those take part in the pipeline manifest's identity.
const KEPT: &str = "KALIW_LAUNCH_VARIABLES";

/// The start's arguments that options stand for.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Arguments {
    /// `--stream-budget`, in MB.
    pub stream_budget: Option<u64>,
    /// The title's own arguments.
    pub title: Vec<String>,
}

/// What of the options is decided here and not through a variable.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Started {
    pub arguments: Arguments,
    pub native_renderer: bool,
    /// What the player's choices changed, for the log.
    pub changed: Vec<String>,
}

/// The player's choices in the file, by key; an option at `default` is not among them.
fn chosen(text: &str) -> BTreeMap<&'static str, f64> {
    let mut all = BTreeMap::new();
    for entry in file::File::parse(text).entries() {
        let Some(def) = EXTRA.iter().find(|def| def.key == entry.key) else { continue };
        match parse(def, entry.value) {
            Some(Some(i)) => {
                all.insert(def.key, def.choices[i].value);
            }
            Some(None) => {
                all.remove(def.key);
            }
            // `options` reports it, once there is a log.
            None => {}
        }
    }
    all
}

/// The variables to set (`Some`) or remove so that the choices count.
fn differences<'a>(
    chosen: &'a BTreeMap<&'static str, f64>,
    var: impl Fn(&str) -> String + 'a,
) -> impl Iterator<Item = (&'static str, Option<&'static str>)> + 'a {
    VARIABLES.iter().filter_map(move |v| {
        let want = *chosen.get(v.key)? != 0.0;
        // One that already says it stays as written: another spelling of
        // LARP_RT is another identity of the pipeline manifest.
        ((v.is_on)(&var(v.name)) != want).then_some((v.name, if want { v.on } else { v.off }))
    })
}

/// The arguments with the choices in them. `again`: the title started itself
/// again, so an argument of its own is not the launcher's to take away.
fn arguments(chosen: &BTreeMap<&'static str, f64>, mut given: Arguments, again: bool) -> Arguments {
    match chosen.get("skip_intro") {
        Some(&on) if on != 0.0 => {
            if given.title.is_empty() {
                given.title.push(SKIP_INTRO.into());
            }
        }
        Some(_) if !again => given.title.retain(|arg| arg != SKIP_INTRO),
        _ => {}
    }
    if let Some(&mb) = chosen.get("stream_budget") {
        given.stream_budget = (mb > 0.0).then_some(mb as u64);
    }
    given
}

fn launched(var: impl Fn(&str) -> String, given: &Arguments) -> BTreeMap<&'static str, f64> {
    let mut all: BTreeMap<_, _> =
        VARIABLES.iter().map(|v| (v.key, f64::from(u8::from((v.is_on)(&var(v.name)))))).collect();
    all.insert("skip_intro", f64::from(u8::from(given.title.iter().any(|arg| arg == SKIP_INTRO))));
    all.insert("stream_budget", given.stream_budget.unwrap_or(0) as f64);
    all.insert("native_renderer", 0.0);
    all
}

/// `NAME=value` a line, or `NAME` for one that was not set.
fn keep(var: impl Fn(&str) -> Option<String>) -> String {
    let line = |v: &Variable| match var(v.name) {
        Some(value) => format!("{}={value}", v.name),
        None => v.name.to_owned(),
    };
    VARIABLES.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// What [`keep`] wrote, only of our variables.
fn kept(text: &str) -> impl Iterator<Item = (&'static str, Option<&str>)> {
    text.lines().filter_map(|line| {
        let (name, value) = match line.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (line, None),
        };
        VARIABLES.iter().find(|v| v.name == name).map(|v| (v.name, value))
    })
}

fn variable(name: &str) -> String {
    std::env::var(name).unwrap_or_default().trim().to_ascii_lowercase()
}

/// Settles the options of the start from the settings file at `path`.
///
/// # Safety
/// Call it before the log and anything else that reads the environment: no
/// other thread may read or write it meanwhile.
pub unsafe fn apply(path: &Path, given: Arguments) -> Started {
    let set = |name: &str, value: Option<&str>| match value {
        // SAFETY: the caller's promise; names of ours and values without NUL.
        Some(value) => unsafe { std::env::set_var(name, value) },
        // SAFETY: as above.
        None => unsafe { std::env::remove_var(name) },
    };
    if let Ok(text) = std::env::var(KEPT) {
        for (name, value) in kept(&text) {
            set(name, value);
        }
    }
    let _ = LAUNCHED.set(launched(variable, &given));
    // A file that cannot be read is reported by `load`; the launcher counts.
    let text = read_settings(path).ok().flatten().unwrap_or_default();
    let chosen = chosen(&text);
    set(KEPT, Some(&keep(|name| std::env::var(name).ok())));
    let mut changed = Vec::new();
    for (name, value) in differences(&chosen, variable).collect::<Vec<_>>() {
        set(name, value);
        changed.push(value.map_or_else(|| format!("{name} removed"), |v| format!("{name}={v}")));
    }
    let arguments = arguments(&chosen, given.clone(), crate::modules::lifecycle::relaunched());
    if arguments.title != given.title {
        changed.push(format!("the game's arguments: {:?}", arguments.title));
    }
    if arguments.stream_budget != given.stream_budget {
        changed.push(arguments.stream_budget.map_or("--stream-budget removed".into(), |mb| format!("--stream-budget {mb}")));
    }
    let native_renderer = chosen.get("native_renderer").is_some_and(|&v| v != 0.0);
    Started { arguments, native_renderer, changed }
}

/// The value of an option at `default`: the launcher's.
pub(super) fn default_value(key: &str) -> Option<f64> {
    LAUNCHED.get_or_init(|| launched(variable, &Arguments::default())).get(key).copied()
}

/// What the settings file at `path` says of `key`, as written.
pub fn written(path: &Path, key: &str) -> Option<String> {
    let text = read_settings(path).ok()??;
    file::File::parse(&text).entries().filter(|e| e.key == key).last().map(|e| e.value.to_owned())
}

/// Writes one of these options into the settings file, for a run that ends
/// before the menu is there.
pub fn choose(path: &Path, key: &str, value: &str) -> std::io::Result<()> {
    let def = EXTRA.iter().find(|def| def.key == key && parse(def, value).is_some());
    let def = def.ok_or_else(|| std::io::Error::other(format!("{key} = {value} is no option of the start")))?;
    let mut file = file::File::parse(&read_settings(path)?.unwrap_or_else(file::default_text));
    super::save_choice(path, &mut file, def, value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn differ(ini: &str, env: &[(&str, &str)]) -> Vec<(&'static str, Option<&'static str>)> {
        let chosen = chosen(ini);
        differences(&chosen, |name| {
            env.iter().find(|(n, _)| *n == name).map_or(String::new(), |(_, v)| v.to_ascii_lowercase())
        })
        .collect()
    }

    #[test]
    fn every_option_has_one_way_to_the_program() {
        for def in EXTRA {
            let variables = VARIABLES.iter().filter(|v| v.key == def.key).count();
            let elsewhere = ["native_renderer", "skip_intro", "stream_budget"].contains(&def.key);
            assert_eq!(variables + usize::from(elsewhere), 1, "{}", def.key);
            assert_eq!((def.target, def.env), (Target::Startup, None));
            assert!(matches!(def.when, When::Start(_)));
        }
        for v in VARIABLES {
            // What is set for on and off reads as such.
            assert!((v.is_on)(v.on.unwrap_or_default()), "{}", v.name);
            assert!(!(v.is_on)(v.off.unwrap_or_default()), "{}", v.name);
        }
    }

    #[test]
    fn default_leaves_the_launchers_variables_alone() {
        let env = [("LARP_RT", "off"), ("LARP_VSYNC", "1"), ("LARP_NO_TEARING", "1")];
        assert!(differ("", &env).is_empty());
        let all: String = EXTRA.iter().map(|def| format!("{} = default\n", def.key)).collect();
        assert!(differ(&all, &env).is_empty());
        let given = Arguments { stream_budget: Some(3400), title: vec!["-skipToIIS".into()] };
        assert_eq!(arguments(&chosen(&all), given.clone(), false), given);
    }

    #[test]
    fn a_choice_wins_over_the_launcher_in_both_directions() {
        let on = "ray_tracing = on\nasync_compute = on\nultrawide = on\nvsync = on\nallow_tearing = on\nweather_fix = on\nfix_road_loading = on";
        let off = on.replace("= on", "= off");
        let against_on = [
            ("LARP_RT", "off"), ("LARP_ASYNC_COMPUTE", "0"), ("LARP_ULTRAWIDE", "0"), ("LARP_NO_TEARING", "1"),
        ];
        assert_eq!(
            differ(on, &against_on),
            [
                ("LARP_RT", Some("hardware")),
                ("LARP_ASYNC_COMPUTE", None),
                ("LARP_ULTRAWIDE", Some("1")),
                ("LARP_VSYNC", Some("1")),
                ("LARP_NO_TEARING", None),
                ("LARP_WEATHER_FIX", Some("1")),
                ("LARP_DSTORAGE_WORKERS", Some("6")),
            ]
        );
        let against_off = [
            ("LARP_RT", "hardware"), ("LARP_ULTRAWIDE", "1"), ("LARP_VSYNC", "1"), ("LARP_WEATHER_FIX", "1"),
            ("LARP_DSTORAGE_WORKERS", "6"),
        ];
        assert_eq!(
            differ(&off, &against_off),
            [
                ("LARP_RT", Some("off")),
                ("LARP_ASYNC_COMPUTE", Some("0")),
                ("LARP_ULTRAWIDE", None),
                ("LARP_VSYNC", None),
                ("LARP_NO_TEARING", Some("1")),
                ("LARP_WEATHER_FIX", None),
                ("LARP_DSTORAGE_WORKERS", None),
            ]
        );
    }

    #[test]
    fn a_variable_that_already_says_it_keeps_its_spelling() {
        assert!(differ("ray_tracing = on\nultrawide = off", &[("LARP_ULTRAWIDE", "0")]).is_empty());
        assert!(differ("fix_road_loading = on", &[("LARP_DSTORAGE_WORKERS", "4")]).is_empty());
        // The last valid value of a key counts.
        assert!(differ("vsync = on\nvsync = nonsense\nvsync = off", &[]).is_empty());
    }

    #[test]
    fn the_arguments_follow_the_choices() {
        let given = |title: &[&str], stream_budget| Arguments {
            stream_budget,
            title: title.iter().map(|s| (*s).to_owned()).collect(),
        };
        let with = |ini: &str, args: Arguments, again| arguments(&chosen(ini), args, again);
        assert_eq!(with("skip_intro = on", given(&[], None), false), given(&["-skipToIIS"], None));
        assert_eq!(with("skip_intro = on", given(&["-skipToIIS"], None), false), given(&["-skipToIIS"], None));
        // The title reads argv[1] alone, so nothing goes in front of its own.
        assert_eq!(with("skip_intro = on", given(&["-other"], None), true), given(&["-other"], None));
        assert_eq!(with("skip_intro = off", given(&["-skipToIIS", "-x"], None), false), given(&["-x"], None));
        assert_eq!(with("skip_intro = off", given(&["-skipToIIS"], None), true), given(&["-skipToIIS"], None));
        assert_eq!(with("stream_budget = 4096", given(&[], Some(3400)), false), given(&[], Some(4096)));
        assert_eq!(with("stream_budget = auto", given(&[], Some(3400)), false), given(&[], None));
    }

    #[test]
    fn a_replaced_process_gets_the_launchers_variables_back() {
        let env = |name: &str| match name {
            "LARP_RT" => Some("hardware".to_owned()),
            "LARP_ULTRAWIDE" => Some(String::new()),
            _ => None,
        };
        let text = keep(env);
        let back: Vec<_> = kept(&text).collect();
        assert_eq!(back.len(), VARIABLES.len());
        for (name, value) in back {
            assert_eq!(value.map(str::to_owned), env(name), "{name}");
        }
        assert_eq!(kept("PATH=x\nLARP_VSYNC=1").collect::<Vec<_>>(), [("LARP_VSYNC", Some("1"))]);
    }

    #[test]
    fn the_menus_default_is_what_the_launcher_gave() {
        let env = |name: &str| if name == "LARP_VSYNC" { "1".to_owned() } else { String::new() };
        let all = launched(env, &Arguments { stream_budget: Some(3400), title: vec!["-skipToIIS".into()] });
        assert_eq!(all.len(), EXTRA.len());
        let on = ["ray_tracing", "async_compute", "vsync", "allow_tearing", "skip_intro"];
        for def in EXTRA.iter().filter(|def| def.key != "stream_budget") {
            assert_eq!(all[def.key], f64::from(u8::from(on.contains(&def.key))), "{}", def.key);
        }
        assert_eq!(all["stream_budget"], 3400.0);
    }

    #[test]
    fn one_option_is_written_without_the_menu() {
        let path = std::env::temp_dir().join(format!("kaliw-startup-{}.ini", std::process::id()));
        std::fs::write(&path, "[picture]\nnative_renderer = on\n; keep\nvsync = on\n").unwrap();
        choose(&path, "native_renderer", "off").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[picture]\nnative_renderer = off\n; keep\nvsync = on\n");
        assert!(choose(&path, "native_renderer", "maybe").is_err() && choose(&path, "gamma", "1").is_err());
        std::fs::remove_file(path).unwrap();
    }
}
