// SPDX-License-Identifier: GPL-3.0-or-later
// VODKA Continued, 2026-12-26. Learned pipeline warmup inspired by Nyutt, Hustler PR 2 (GPL-3.0-or-later).
// https://git.gtahub.st/skodar/CoinTosser/pulls/2 at 5bf114b3874421cdaf37449dabb40c0758f8686b
use super::*;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = env::temp_dir().join(format!(
            "vodka-native-{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn session(&self, action: &str, options: &[&str]) -> Result<Session> {
        let mut args = vec![action.into(), self.0.display().to_string()];
        args.extend(options.iter().map(|s| s.to_string()));
        Session::parse(&args, self.0.clone(), self.0.join("player files"))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(windows)]
#[test]
fn a_stalled_return_reuses_the_starter_for_a_clean_story_process() {
    const FIXTURE: &str = "KALIW_STORY_TEST_DIR";
    let test = std::thread::current().name().unwrap().to_owned();
    if let Some(path) = env::var_os(FIXTURE) {
        let dir = PathBuf::from(path);
        let first = dir.join("first");
        if !first.exists() {
            fs::write(first, std::process::id().to_string()).unwrap();
            std::process::exit(env::var("KALIW_STORY_EXIT").unwrap().parse().unwrap());
        }
        assert_ne!(fs::read_to_string(first).unwrap(), std::process::id().to_string());
        assert!(!dir.join("story").exists());
        assert!(env::vars_os().all(|(name, _)| !name.to_string_lossy().to_ascii_uppercase().starts_with("VIMP_")));
        fs::write(dir.join("story"), b"ready").unwrap();
        return;
    }
    let dir = Folder::new("story-recovery");
    let mut game = Command::new(env::current_exe().unwrap());
    game.args(["--exact", &test]).env(FIXTURE, &dir.0);
    play_session(&mut game, true).unwrap();
    assert_eq!(fs::read(dir.0.join("story")).unwrap(), b"ready");
}

#[test]
fn a_part_of_the_processor_stays_free() {
    assert_eq!([1, 2, 4, 12, 16, 1024].map(threads), [1, 2, 3, 9, 12, 256]);
}

#[test]
fn a_resolution_is_auto_or_a_size() {
    assert!(["auto", "1280x720", "3440x1440", "5120x1440"].iter().all(|text| is_size(text)));
    assert!(!["", "x", "wide", "3440", "3440x", "99999x1440", "3440x1440x2", "--nvidia"].iter().any(|text| is_size(text)));
}

#[test]
fn no_implicit_download_or_launch() {
    let dir = Folder::new("flags");
    assert!(dir.session("default", &[]).is_err());
    assert!(dir.session("plan", &["--fetch"]).is_err());
    assert!(dir.session("play", &["--fetch"]).is_err());
    assert!(
        dir.session("prepare", &["--resolution", "invalid"])
            .is_err()
    );
    assert!(dir.session("prepare", &["--nvidia", "--nvidia"]).is_err());
    let prepare = dir.session("prepare", &["--fetch", "--nvidia"]).unwrap();
    assert!(prepare.fetch);
    assert_eq!(prepare.packages(), ["direct3d", "nvidia"]);
    assert_eq!(dir.session("play", &[]).unwrap().packages(), ["direct3d"]);
}

#[test]
fn warmup_learned_is_explicit_and_only_for_play() {
    let dir = Folder::new("learned");
    let flag = "--warmup-learned";
    let key = OsStr::new("VODKA_NATIVE_WARMUP_LEARNED");
    assert!(isolated(key));
    assert!(dir.session("prepare", &[flag]).is_err());
    assert!(dir.session("play", &[flag, flag]).is_err());
    let enabled = |action, flags: &[&str], check| {
        dir.session(action, flags)
            .unwrap()
            .runtime(&dir.0, check)
            .get_envs()
            .any(|(k, v)| k == key && v == Some(OsStr::new("1")))
    };
    for action in ["plan", "play"] {
        assert!(!enabled(action, &[], false));
        assert!(enabled(action, &[flag], false));
        assert!(enabled(action, &["--nvidia", flag], false));
        assert!(!enabled(action, &[flag], true));
    }
}

#[test]
fn preview_does_not_write_and_uses_the_same_play_arguments() {
    let dir = Folder::new("preview");
    let args = ["--resolution", "1920x1080", "--nvidia"];
    let mut plan = dir.session("plan", &args).unwrap();
    assert!(plan.execute().is_err());
    for file in TOOLS.into_iter().chain([PROGRAM, "shaders.rpf"]) {
        fs::write(dir.0.join(file), b"fixture").unwrap();
    }
    plan.execute().unwrap();
    assert!(!plan.root.exists());
    let play = dir.session("play", &args).unwrap();
    let a = plan.runtime(&dir.0, false);
    let b = play.runtime(&dir.0, false);
    assert_eq!(a.get_program(), b.get_program());
    assert!(a.get_args().eq(b.get_args()));
    assert!(a.get_envs().eq(b.get_envs()));
    assert_eq!(b.get_args().collect::<Vec<_>>(), ["-skipToIIS"]);
    let vars: std::collections::BTreeMap<_, _> = b.get_envs().collect();
    for (key, value) in [
        ("LARP_RESOLUTION", "1920x1080"),
        ("LARP_NO_MODS", "1"),
        ("LARP_PC_DLSS", "1"),
        ("LARP_PC_STREAMLINE", "1"),
    ] {
        assert_eq!(vars[OsStr::new(key)], Some(OsStr::new(value)));
    }
    assert!(
        vars.get(OsStr::new("VODKA_NATIVE_VALIDATE"))
            .copied()
            .flatten()
            .is_none()
    );
    assert!(
        play.runtime(&dir.0, true)
            .get_envs()
            .any(|(key, value)| key == "VODKA_NATIVE_VALIDATE" && value == Some(OsStr::new("1")))
    );
    assert!(isolated(OsStr::new("lArP_PC_render_swap")));
    assert!(isolated(OsStr::new("HUSTLER_AFTER")));
    assert!(!isolated(OsStr::new("PATH")));
}

#[test]
fn interrupted_update_and_stale_or_partial_generations() {
    let dir = Folder::new("selection");
    let id = "0123456789abcdef0123456789abcdef";
    let generation = dir.0.join(id);
    fs::create_dir(&generation).unwrap();
    for name in [NAME, "hustler_game.dll", "render.pack"] {
        fs::write(generation.join(name), b"test").unwrap();
    }
    let digest = output_hash(&generation).unwrap();
    assert!(selected(&dir.0, "a").is_err());
    publish(&dir.0, id, "a", &digest).unwrap();
    fs::write(dir.0.join("current.new"), "interrupted").unwrap();
    assert_eq!(selected(&dir.0, "a").unwrap(), generation);
    assert!(selected(&dir.0, "b").is_err());
    fs::write(generation.join("render.pack"), b"same").unwrap();
    assert!(selected(&dir.0, "a").is_err());
    fs::remove_file(generation.join("render.pack")).unwrap();
    assert!(selected(&dir.0, "a").is_err());
    publish(&dir.0, "../../outside", "a", &digest).unwrap();
    assert!(selected(&dir.0, "a").is_err());
}

#[test]
fn the_opening_videos_play_only_when_kaliw_says_so() {
    assert!(!skips_intro(true, Some("0")));
    assert!(skips_intro(true, Some("1")) && skips_intro(true, None) && skips_intro(false, Some("0")));
}

#[test]
fn a_new_generation_takes_the_place_of_the_last_one() {
    let dir = Folder::new("place");
    let root = &dir.0;
    let id = |n: u32| format!("{n:032x}");
    let make = |n: u32| {
        fs::create_dir(root.join(id(n))).unwrap();
        fs::write(root.join(id(n)).join(NAME), n.to_string()).unwrap();
    };
    let program = |name: &str| fs::read_to_string(root.join(name).join(NAME)).unwrap();
    assert_eq!(last(root), None);
    make(1);
    assert_eq!(settle(root, last(root), id(1)), id(1), "the first one stays where it is");
    publish(root, &id(1), "key", "output").unwrap();
    assert_eq!(last(root), Some(id(1)));
    fs::write(root.join(id(1)).join("bindings.ini"), "the player's").unwrap();
    make(2);
    assert_eq!(settle(root, last(root), id(2)), id(1));
    assert_eq!(program(&id(1)), "2");
    assert_eq!(fs::read_to_string(root.join(id(1)).join("bindings.ini")).unwrap(), "the player's");
    assert!(!root.join(id(2)).exists() && !root.join(format!("{}.old", id(1))).exists());
    // The folder is gone, its name is not.
    fs::remove_dir_all(root.join(id(1))).unwrap();
    make(3);
    assert_eq!(settle(root, last(root), id(3)), id(1));
    assert_eq!(program(&id(1)), "3");
    fs::write(root.join("current"), "../elsewhere\nkey\noutput\n").unwrap();
    assert_eq!(last(root), None);
}

#[test]
fn the_last_pack_is_taken_over_only_if_it_is_whole() {
    let dir = Folder::new("inherit");
    let root = &dir.0;
    let id = |n: u32| format!("{n:032x}");
    let (old, new) = (root.join(id(1)), root.join(id(2)));
    for folder in [&old, &new] {
        fs::create_dir(folder).unwrap();
    }
    assert!(!inherit(root, &new), "there is none yet");
    // (Under the name the program had before.)
    for name in [BEFORE, "hustler_game.dll", "render.pack", "render.pack.txt"] {
        fs::write(old.join(name), name).unwrap();
    }
    publish(root, &id(1), "key", &output_hash(&old).unwrap()).unwrap();
    assert!(inherit(root, &new));
    for name in ["render.pack", "render.pack.txt"] {
        assert_eq!(fs::read_to_string(new.join(name)).unwrap(), name);
        fs::remove_file(new.join(name)).unwrap();
    }
    fs::write(old.join("render.pack"), "damaged").unwrap();
    assert!(!inherit(root, &new) && !new.join("render.pack").exists());
    // One without its note says nothing of what it was made of.
    publish(root, &id(1), "key", &output_hash(&old).unwrap()).unwrap();
    fs::remove_file(old.join("render.pack.txt")).unwrap();
    assert!(!inherit(root, &new) && !new.join("render.pack").exists());
}

#[test]
fn second_writer_is_refused_until_release() {
    let dir = Folder::new("lock");
    let first = lock(&dir.0).unwrap();
    assert!(lock(&dir.0).is_err());
    drop(first);
    assert!(lock(&dir.0).is_ok());
}

#[test]
fn persistent_driver_changes_need_separate_play_consent() {
    let dir = Folder::new("profile");
    let flag = "--allow-nvidia-profile";
    let key = OsStr::new("VODKA_NATIVE_ALLOW_PROFILE");
    assert!(dir.session("prepare", &["--nvidia", flag]).is_err());
    assert!(dir.session("play", &[flag]).is_err());
    let enabled = |options: &[&str], check| {
        let session = dir.session("play", options).unwrap();
        session
            .runtime(&dir.0, check)
            .get_envs()
            .any(|(k, v)| k == key && v == Some(OsStr::new("1")))
    };
    assert!(!enabled(&["--nvidia"], false));
    assert!(!enabled(&["--nvidia", flag], true));
    assert!(enabled(&["--nvidia", flag], false));
}

#[test]
fn the_game_folder_is_named_the_usual_way() {
    let plain = |path: &str| super::plain(PathBuf::from(path));
    assert_eq!(plain(r"\\?\C:\Games\The title"), Path::new(r"C:\Games\The title"));
    assert_eq!(plain(r"\\?\d:\"), Path::new(r"d:\"));
    for other in [r"C:\Games", r"\\server\games", r"\\?\UNC\server\games", r"\\?\Volume{1}\games", "/games", ""] {
        assert_eq!(plain(other), Path::new(other));
    }
}

#[test]
fn the_launcher_keeps_the_players_settings_and_no_switch_of_a_renderer() {
    for kept in ["LARP_RESOLUTION", "larp_console", "LARP_DATA_DIR", "LARP_MNK_BINDINGS", "LARP_OWNED", "LARP_PC_RENDER_TIMES", "larp_pc_idle_targets"] {
        assert!(is_launchers(kept.as_ref()), "{kept}");
    }
    for ours in ["LARP_PC_DLSS", "LARP_D3D12_BG_MODE", "LARP_CACHE_DIR", "LARP_GAME_DIR", "LARP_MODS_DIR", "HUSTLER_COLLECTS", "VODKA_NATIVE_ADAPTER", "PATH"] {
        assert!(!is_launchers(ours.as_ref()), "{ours}");
    }
    let game = Folder::new("hosted");
    let parse = |options: &[&str]| {
        let args: Vec<_> = ["play", game.0.to_str().unwrap()].iter().chain(options).map(|a| a.to_string()).collect();
        Session::parse(&args, env::temp_dir().join("installation").join("native"), env::temp_dir().join("root"))
    };
    let hosted = parse(&["--hosted"]).unwrap();
    assert_eq!(hosted.sdk(), env::temp_dir().join("installation"));
    assert_eq!(parse(&[]).unwrap().sdk(), env::temp_dir().join("root").join("sdk"));
    assert!(parse(&["--hosted", "--hosted"]).is_err());
}

#[test]
fn mods_are_only_kaliws_and_never_in_the_check() {
    let folders = Some(OsStr::new("mods"));
    assert!(with_mods(true, false, folders));
    for (hosted, check, folders) in [(true, true, folders), (false, false, folders), (true, false, None), (true, false, Some(OsStr::new("")))] {
        assert!(!with_mods(hosted, check, folders));
    }
    assert!(!isolated(MODS.as_ref()) && !isolated("KALIW_VISE".as_ref()));
}

#[test]
fn the_full_record_of_the_card_is_kept_only_when_the_launcher_asks() {
    for (hosted, asked, kept) in [
        (true, Some("hw"), "hw"),
        (true, Some("1"), "1"),
        (true, Some("0"), "faults"),
        (true, Some(" "), "faults"),
        (true, None, "faults"),
        (false, Some("1"), "faults"),
    ] {
        assert_eq!(card_record(hosted, asked), kept, "{hosted} {asked:?}");
    }
}
