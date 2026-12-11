use std::path::{Path, PathBuf};
use std::time::SystemTime;

use pengvin_core::config::{Entry, Shape, Source};
use pengvin_gui::slint::{Color, ModelRc, SharedString, VecModel};
use pengvin_gui::{
    CheckAction, CheckItem, Component, LogItem, Mark, Override, Place, ProfileItem, SettingItem, SettingKind, StepItem,
    StepState,
};

use crate::install::{self, Installed};
use crate::revision;
use crate::run::Outcome;
use crate::run::driver::{self, Driver};
use crate::run::failure::Failure;
use crate::run::plan::Plan;
use crate::run::record::{self, Last};
use crate::settings::{self, Resolved};
use crate::setup::{self, State as Kept, Status, Step};

use super::logs;

const PROFILE_COLOURS: [u32; 6] = [0xdc1a43, 0x7d8cff, 0x4cc38a, 0xffb02e, 0xf2413f, 0xb4abae];

pub struct Loaded {
    pub resolved: Resolved,
    pub entries: Vec<Entry>,
    pub plan: Result<Plan, Vec<Failure>>,
    pub driver: Driver,
    pub components: [Status; 2],
    pub last: Option<Last>,
}

pub struct Snapshot {
    pub profile: Option<String>,
    pub loaded: Result<Loaded, Failure>,
    pub installed: Option<Installed>,
    pub runs_installed: bool,
    pub managed: bool,
}

impl Snapshot {
    pub fn read(profile: Option<String>) -> Self {
        Self::read_from(None, profile)
    }

    /// As `read`, from this config file instead of the usual one.
    pub fn read_from(file: Option<&Path>, profile: Option<String>) -> Self {
        let loaded = settings::resolve(file, profile.as_deref(), &[]).map(|resolved| {
            let driver = Driver::choose(&resolved.settings, &driver::gpus());
            Loaded {
                entries: resolved.entries(),
                plan: Plan::new(resolved.settings.clone(), &resolved.file),
                components: setup::status(&resolved.settings, &driver),
                last: record::last(&resolved.settings.paths.logs),
                driver,
                resolved,
            }
        });
        Self {
            profile,
            loaded,
            installed: install::installed(),
            runs_installed: install::runs_installed(),
            managed: install::managed(),
        }
    }

    pub fn file(&self) -> PathBuf {
        match &self.loaded {
            Ok(loaded) => loaded.resolved.file.clone(),
            Err(_) => pengvin_core::paths::config_file(),
        }
    }

    pub fn own(&self) -> Source {
        self.profile.clone().map_or(Source::File, Source::Profile)
    }

    pub fn profiles(&self) -> Vec<String> {
        let mut names = match &self.loaded {
            Ok(loaded) => loaded.resolved.profiles.clone(),
            Err(_) => self.profile.clone().into_iter().collect(),
        };
        names.sort();
        names
    }

    pub fn entry(&self, key: &str) -> Option<&Entry> {
        self.loaded.as_ref().ok()?.entries.iter().find(|entry| entry.key == key)
    }

    pub fn groups(&self, diagnostics: bool) -> Vec<&'static str> {
        let mut groups = Vec::new();
        for entry in self.loaded.iter().flat_map(|loaded| &loaded.entries) {
            if (diagnostics || !entry.diagnostic) && !groups.contains(&entry.group) {
                groups.push(entry.group);
            }
        }
        groups
    }
}

pub fn s(text: impl AsRef<str>) -> SharedString {
    SharedString::from(text.as_ref())
}

pub fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

pub fn strings(items: impl IntoIterator<Item = impl AsRef<str>>) -> ModelRc<SharedString> {
    model(items.into_iter().map(s).collect())
}

pub fn short(path: &Path) -> String {
    match path.strip_prefix(pengvin_core::paths::home()) {
        Ok(rest) if !rest.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

/// A check's text with every path in it made short: the home folder as `~` and the middle of a long path left
/// out, so the sentence wraps between words instead of inside a path.
pub fn readable(text: &str, home: &Path) -> String {
    text.split(' ').map(|word| readable_word(word, home)).collect::<Vec<_>>().join(" ")
}

fn readable_word(word: &str, home: &Path) -> String {
    let end = word.trim_end_matches([':', ',', ';', '.', ')']).len();
    let (path, tail) = word.split_at(end);
    if !path.starts_with('/') {
        return word.to_owned();
    }
    let path = match Path::new(path).strip_prefix(home) {
        Ok(rest) if home != Path::new("/") && !rest.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => path.to_owned(),
    };
    let parts: Vec<&str> = path.split('/').collect();
    if path.chars().count() <= 32 || parts.len() <= 4 {
        return format!("{path}{tail}");
    }
    // Its first part (`~` or the root's empty name) and its last two.
    format!("{}/…/{}{tail}", parts[0], parts[parts.len() - 2..].join("/"))
}

fn plain(value: &toml::Value) -> String {
    match value {
        toml::Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn label(entry: &Entry) -> String {
    let Some(value) = &entry.value else {
        return "Unset".to_owned();
    };
    if let Shape::Choice { options, .. } = &entry.shape
        && let Some(option) = options.iter().find(|option| option.value == *value)
    {
        return option.label.to_owned();
    }
    plain(value)
}

pub(super) fn bytes(count: u64) -> String {
    match count {
        0 => "empty".to_owned(),
        1..1024 => format!("{count} B"),
        1024..1_048_576 => format!("{} KB", count / 1024),
        _ => format!("{:.1} MB", count as f64 / 1_048_576.0),
    }
}

pub(super) fn ago(when: SystemTime) -> String {
    let seconds = when.elapsed().map(|passed| passed.as_secs()).unwrap_or(0);
    match seconds {
        0..=89 => "just now".to_owned(),
        90..=5399 => format!("{} minutes ago", (seconds + 30) / 60),
        5400..=129_599 => format!("{} hours ago", (seconds + 1800) / 3600),
        _ => format!("{} days ago", (seconds + 43_200) / 86_400),
    }
}

pub fn profiles(snapshot: &Snapshot) -> Vec<ProfileItem> {
    let colour = |index: usize| {
        let rgb = PROFILE_COLOURS[index % PROFILE_COLOURS.len()];
        Color::from_rgb_u8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
    };
    let explicit = |name: Option<&str>| {
        let counts = snapshot.loaded.as_ref().ok().map(|loaded| &loaded.resolved.explicit);
        counts.and_then(|counts| counts.get(&name.map(str::to_owned))).map_or(0, |count| *count as i32)
    };
    let default = ProfileItem {
        name: s("default"),
        colour: colour(0),
        active: snapshot.profile.is_none(),
        overrides: explicit(None),
    };
    let named = snapshot.profiles().into_iter().enumerate().map(|(index, name)| ProfileItem {
        colour: colour(index + 1),
        active: snapshot.profile.as_deref() == Some(&name),
        overrides: explicit(Some(&name)),
        name: s(name),
    });
    std::iter::once(default).chain(named).collect()
}

/// The Settings group that shows a key, and whether it is a diagnostic one.
pub fn group_of<'a>(entries: &'a [Entry], key: &str) -> Option<(&'a str, bool)> {
    entries.iter().find(|entry| entry.key == key).map(|entry| (entry.group, entry.diagnostic))
}

pub fn checks(snapshot: &Snapshot) -> Vec<CheckItem> {
    let check = |title: &str, detail: String, mark: Mark, action: CheckAction| CheckItem {
        title: s(title),
        detail: s(detail),
        mark,
        action,
    };
    let loaded = match &snapshot.loaded {
        Ok(loaded) => loaded,
        Err(failure) => {
            return vec![check("The config was refused", failure.message().to_owned(), Mark::Problem, CheckAction::None)];
        }
    };
    let problems: &[Failure] = loaded.plan.as_ref().err().map_or(&[], Vec::as_slice);
    let mut checks: Vec<CheckItem> = problems
        .iter()
        .map(|problem| {
            let (title, action) = match problem {
                Failure::Game(_) => ("Title", CheckAction::ChooseGame),
                Failure::Driver(_) => ("Driver", CheckAction::None),
                _ => ("This program", CheckAction::None),
            };
            check(title, readable(problem.message(), &pengvin_core::paths::home()), Mark::Problem, action)
        })
        .collect();
    for note in loaded.plan.iter().flat_map(|plan| &plan.notes) {
        checks.push(check("Note", readable(note, &pengvin_core::paths::home()), Mark::Note, CheckAction::None));
    }
    if !problems.iter().any(|problem| matches!(problem, Failure::Game(_)))
        && let Some(game) = &loaded.resolved.settings.game
    {
        checks.push(check("Title", short(game), Mark::Ok, CheckAction::None));
    }
    if !problems.iter().any(|problem| matches!(problem, Failure::Driver(_))) {
        let detail = format!("{}: {}", pengvin_core::config::name(&loaded.driver.family), loaded.driver.reason);
        checks.push(check("Driver", detail, Mark::Ok, CheckAction::None));
    }
    checks
}

pub fn headline(snapshot: &Snapshot) -> &'static str {
    let Ok(loaded) = &snapshot.loaded else {
        return "Something failed";
    };
    match &loaded.plan {
        Ok(_) => "Ready to play",
        Err(problems) if problems.iter().any(|problem| matches!(problem, Failure::Game(_))) => "Where is the title?",
        Err(problems) if problems.iter().any(|problem| matches!(problem, Failure::Driver(_))) => "No driver yet",
        Err(_) => "Not ready",
    }
}

/// Home's caption: the profile, the console and the output size Play will use.
pub fn caption(snapshot: &Snapshot) -> String {
    if snapshot.loaded.is_err() {
        return String::new();
    }
    let profile = format!("Profile {}", snapshot.profile.as_deref().unwrap_or("default"));
    let console = snapshot.entry("title.console").map(label);
    let output = snapshot.entry("display.output").map(|entry| match entry.value {
        None => "Match monitor".to_owned(),
        Some(_) => label(entry),
    });
    std::iter::once(profile).chain(console).chain(output).collect::<Vec<_>>().join(" · ")
}

pub struct LastRun {
    pub title: String,
    pub detail: String,
    pub bad: bool,
}

pub fn last(last: &Last) -> LastRun {
    let outcome = match last.outcome {
        Outcome::Exited => "Ended normally".to_owned(),
        Outcome::DeviceLost => "Lost the GPU".to_owned(),
        Outcome::Killed => "Stopped".to_owned(),
        Outcome::Interrupted => "Interrupted".to_owned(),
        Outcome::Failed => format!("Failed (exit {})", last.exit_code),
    };
    let started: String = last.started.replace('T', " ").chars().take(16).collect();
    let mut detail = vec![outcome];
    if let Some(profile) = &last.profile {
        detail.push(format!("profile {profile}"));
    }
    LastRun {
        title: format!("Last played {started}"),
        detail: detail.join(" · "),
        bad: last.outcome != Outcome::Exited,
    }
}

/// The folders a run uses. A folder that is not there yet has no path to open.
pub fn places(snapshot: &Snapshot) -> Vec<Place> {
    let place = |label: &str, icon: &str, path: &Path| Place {
        label: s(label),
        icon: s(icon),
        shown: s(short(path)),
        path: s(if path.is_dir() { path.to_string_lossy() } else { "".into() }),
    };
    let mut places = Vec::new();
    if let Ok(loaded) = &snapshot.loaded {
        let settings = &loaded.resolved.settings;
        if let Some(game) = &settings.game {
            places.push(place("Title", "folder", game));
        }
        places.push(place("Saves", "save", &settings.paths.saves));
        places.push(place("Logs", "file", &settings.paths.logs));
        places.push(place("Shader cache", "layers", &settings.paths.cache));
    }
    places
}

pub fn overrides(snapshot: &Snapshot) -> Vec<Override> {
    let own = snapshot.own();
    snapshot
        .loaded
        .iter()
        .flat_map(|loaded| &loaded.entries)
        .filter(|entry| entry.source == own)
        .map(|entry| Override {
            key: s(&entry.key),
            value: s(entry.value.as_ref().map(plain).unwrap_or_default()),
        })
        .collect()
}

/// Sub-sections of the larger groups on the Settings page; presentation only. A key of these groups missing here
/// shows under Other, and the other groups show as one section with the group's name.
const SECTIONS: [(&str, &str, &[&str]); 6] = [
    ("Display", "Window", &["display.output", "display.fullscreen", "display.monitor", "display.vsync"]),
    (
        "Display",
        "Performance",
        &["display.frame_interval", "display.render_scale", "display.upscaler", "display.upscaler_quality", "display.frame_generation"],
    ),
    ("Display", "HUD", &["display.hud", "display.hud_config", "display.perf_hud", "display.perf_hud_alpha", "display.perf_hud_scale"]),
    ("Display", "HDR", &["display.hdr", "display.hdr_peak", "display.hdr_paper_white", "display.hdr_ui_white"]),
    ("Input", "Keyboard and mouse", &["input.keyboard_mouse", "input.style", "input.key_binds"]),
    ("Input", "Mouse", &["input.mouse_tune", "input.mouse_sensitivity", "input.mouse_aim_sensitivity"]),
];

/// The section a key shows under on the Settings page, and that section's place in its group.
pub fn section(entry: &Entry) -> (usize, &'static str) {
    if let Some(at) = SECTIONS.iter().position(|(_, _, keys)| keys.contains(&entry.key.as_str())) {
        return (at, SECTIONS[at].1);
    }
    if SECTIONS.iter().any(|(group, _, _)| *group == entry.group) {
        return (SECTIONS.len(), "Other");
    }
    (0, entry.group)
}

pub fn setting(entry: &Entry, own: &Source) -> SettingItem {
    let text = entry.value.as_ref().map(plain).unwrap_or_default();
    let (kind, choices, chosen, open) = match &entry.shape {
        Shape::Switch => (SettingKind::Toggle, Vec::new(), -1, false),
        Shape::Text => (SettingKind::Text, Vec::new(), -1, false),
        Shape::Path => (SettingKind::Path, Vec::new(), -1, false),
        Shape::Choice { options, open } => {
            let chosen = options.iter().position(|option| Some(&option.value) == entry.value.as_ref());
            let labels = options.iter().map(|option| option.label).collect();
            (SettingKind::Choice, labels, chosen.map_or(-1, |index| index as i32), *open)
        }
    };
    let origin = match &entry.source {
        Source::Default => "default".to_owned(),
        other => format!("from {other}"),
    };
    SettingItem {
        key: s(&entry.key),
        section: s(section(entry).1),
        title: s(&entry.title),
        help: s(entry.help),
        kind,
        on: entry.value == Some(toml::Value::Boolean(true)),
        text: s(text),
        placeholder: s("Unset"),
        choices: strings(choices),
        chosen,
        shown: s(label(entry)),
        open,
        here: entry.source == *own,
        origin: s(origin),
    }
}

pub fn settings_place(snapshot: &Snapshot) -> String {
    let file = short(&snapshot.file());
    match &snapshot.profile {
        Some(profile) => format!("{file} [profile.{profile}]"),
        None => file,
    }
}

pub fn component(step: Step) -> Component {
    match step {
        Step::Mesa => Component::Mesa,
        Step::Fsr4 => Component::Fsr4,
    }
}

pub fn step(status: &Status) -> StepItem {
    let place = short(&status.place);
    let (title, command) = match status.step {
        Step::Mesa => ("Patched RADV", "pengvin setup mesa"),
        Step::Fsr4 => ("FSR 4", "pengvin setup fsr4"),
    };
    let (state, meta) = match (status.step, &status.state) {
        (_, Kept::Current) => (StepState::Done, format!("installed in {place}")),
        (_, Kept::Stale) => (StepState::Needed, "not the driver this pengvin builds: set it up again".to_owned()),
        (Step::Mesa, Kept::Missing) => (StepState::Needed, "this profile's driver, and it is not built yet".to_owned()),
        (Step::Mesa, Kept::Unused) => (StepState::Skipped, "this profile runs on the system's driver".to_owned()),
        (Step::Fsr4, Kept::Missing) => (StepState::Needed, "on in this profile, and AMD's files are not fetched yet".to_owned()),
        (Step::Fsr4, Kept::Unused) => (StepState::Optional, "off in this profile".to_owned()),
    };
    StepItem {
        component: component(status.step),
        title: s(title),
        command: s(command),
        state,
        meta: s(meta),
        progress: 0.0,
    }
}

pub fn installed(snapshot: &Snapshot) -> String {
    match &snapshot.installed {
        Some(installed) => format!("Commit {}, in {}", installed.commit, short(&install::current())),
        None => "Nothing is installed yet.".to_owned(),
    }
}

pub fn unmanaged() -> String {
    format!(
        "Updates are built from the source in {}, which install.sh sets up. A build made elsewhere updates where it was made.",
        short(&install::source())
    )
}

pub fn running() -> String {
    let exe = std::env::current_exe().map(|exe| short(&exe)).unwrap_or_default();
    format!("This window runs {exe}: commit {} of {}.", revision::SHORT, revision::DATE)
}

pub fn log_item(file: &logs::File) -> LogItem {
    LogItem {
        name: s(file.path.file_name().unwrap_or_default().to_string_lossy()),
        path: s(file.path.to_string_lossy()),
        when: s(format!("{} · {}", ago(file.modified), bytes(file.size))),
        live: false,
    }
}

pub fn live_item() -> LogItem {
    LogItem {
        name: s("Live output"),
        path: s(""),
        when: s("running"),
        live: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_text_paths_are_short() {
        let home = Path::new("/home/player");
        assert_eq!(
            readable("mesa: the RADV in /home/player/.local/share/PengVIn/deps/mesa-inst was built with other options", home),
            "mesa: the RADV in ~/…/deps/mesa-inst was built with other options"
        );
        assert_eq!(readable("no folder at /home/player/games/title.", home), "no folder at ~/games/title.");
        assert_eq!(readable("see /usr/lib/x86_64-linux-gnu/dri/radeonsi_drv.so: missing", home), "see /…/dri/radeonsi_drv.so: missing");
        assert_eq!(readable("plain words, no paths", home), "plain words, no paths");
    }

    #[test]
    fn edit_setting_opens_its_group() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("config.toml");
        std::fs::write(&file, "[display]\nvsync = true\n").unwrap();
        let entries = settings::resolve(Some(&file), None, &[]).unwrap().entries();
        assert_eq!(group_of(&entries, "display.vsync"), Some(("Display", false)));
        assert_eq!(group_of(&entries, "display.nothing"), None);
    }

    #[test]
    fn every_sectioned_key_is_a_setting() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("config.toml");
        std::fs::write(&file, "").unwrap();
        let entries = settings::resolve(Some(&file), None, &[]).unwrap().entries();
        for (_, _, keys) in SECTIONS {
            for key in keys {
                assert!(entries.iter().any(|entry| entry.key == *key), "{key} is not a setting");
            }
        }
    }
}
