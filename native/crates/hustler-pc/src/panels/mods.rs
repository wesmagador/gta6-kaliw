//! Kaliw's mods on the menu: which of them there are, whether each is on, the key that opens its own menu, and a combination of a pad for that key.
//!
//! What finds them and changes them is Kaliw's own (`crates/larp-hle/src/settings/menu/mods`), the same files: a mod switched off here is off there.
#[path = "../../../../../crates/larp-hle/src/settings/menu/mods/bindings.rs"]
mod bindings;
#[path = "../../../../../crates/larp-hle/src/settings/menu/mods/list.rs"]
mod list;

use std::path::{Path, PathBuf};

use hustler_input::pad::PadState;

use super::kept;
use super::menu::{Is, Item, Leaf};
pub(super) use bindings::{modify, value};
use list::{Entry, Kind, inventory};
pub(super) use list::native_roots;

/// What the shared files ask of this program.
mod host {
    use std::path::{Path, PathBuf};

    /// Kaliw's own folder: `kaliw-mods.ini` is there.
    pub(super) fn home() -> Option<PathBuf> {
        super::super::kaliw().and_then(|exe| exe.parent().map(Path::to_path_buf)).or_else(|| Some(std::env::current_exe().ok()?.parent()?.to_path_buf()))
    }

    pub(super) fn save(path: &Path, previous: Option<&str>, text: &str) -> std::io::Result<()> {
        crate::settings::write(path, previous, text)
    }

    pub(super) fn vk_name(vk: u8) -> String {
        hustler_input::mnk::vk_name(vk)
    }

    pub(super) fn in_a_menu() -> bool {
        hustler_input::in_a_menu()
    }
}

/// The folders of this run; the combinations of a pad count from now on.
pub(super) fn begin() {
    let vise = std::env::var_os("KALIW_VISE").map(PathBuf::from).and_then(|proxy| Some(proxy.parent()?.to_path_buf()));
    list::configure(crate::mods::mod_dirs(), vise.filter(|dir| !dir.as_os_str().is_empty()));
}

const LEFT_TRIGGER: u32 = 1 << 14;
const RIGHT_TRIGGER: u32 = 1 << 15;
/// From here on a trigger is a button.
const PULLED: f32 = 0.55;

/// The buttons of a pad as a combination has them: the triggers are two of them.
pub(super) fn buttons(pad: &PadState) -> u32 {
    let one = |pulled: f32, bit| if pulled >= PULLED { bit } else { 0 };
    pad.buttons | one(pad.left_trigger, LEFT_TRIGGER) | one(pad.right_trigger, RIGHT_TRIGGER)
}

/// The pad of a frame on its way to the game: a combination for a mod presses that mod's key and stays from the game.
pub(crate) fn shortcuts(pad: &mut PadState, focused: bool) {
    let mut left = buttons(pad);
    bindings::poll_shortcuts(&mut left, focused, super::open());
    pad.buttons &= left;
    for (trigger, bit) in [(&mut pad.left_trigger, LEFT_TRIGGER), (&mut pad.right_trigger, RIGHT_TRIGGER)] {
        if *trigger >= PULLED && left & bit == 0 {
            *trigger = 0.0;
        }
    }
}

/// The names of a combination's buttons.
pub(super) fn named(bits: u32) -> String {
    const NAMES: [&str; 16] = ["Menu", "View", "A", "B", "X", "Y", "\u{2191}", "\u{2193}", "\u{2190}", "\u{2192}", "LB", "RB", "LS", "RS", "LT", "RT"];
    if bits == 0 {
        return "sem atalho".into();
    }
    let held = NAMES.iter().enumerate().filter(|(bit, _)| bits & 1 << bit != 0);
    held.map(|(_, name)| *name).collect::<Vec<_>>().join(" + ")
}

const ON: &str = "mod:on:";
const KEY: &str = "mod:key:";
const PAD: &str = "mod:pad:";
const NOTHING: &str = "mod:none";
const NEXT_START: &str = "Vale ao reiniciar o jogo.";

/// The mods as they are on disk since the menu was opened.
pub(super) struct Mods {
    all: Vec<Entry>,
    /// Hot CofVIe is a plugin and a script: the script goes with the plugin.
    script: Option<Entry>,
}

impl Mods {
    pub(super) fn open() -> Mods {
        Mods::of(inventory())
    }

    fn of(mut all: Vec<Entry>) -> Mods {
        let is = |e: &Entry, kind, name: &str| e.kind == kind && e.name.eq_ignore_ascii_case(name) && !e.conflict;
        let both = all.iter().any(|e| is(e, Kind::Plugin, "hotcofvie.asi"));
        let script = all.iter().position(|e| both && is(e, Kind::Script, "hotcofvie.luau")).map(|i| all.remove(i));
        Mods { all, script }
    }

    pub(super) fn leaf(&self) -> Leaf {
        let mut items = Vec::new();
        for e in &self.all {
            let id = e.id();
            let key = |of: &str| kept(&format!("{of}{id}"));
            let stem = Path::new(&e.name).file_stem().unwrap_or_default().to_string_lossy().replace(['_', '-'], " ");
            let kind = match e.kind {
                Kind::Native => "nativo",
                Kind::Plugin => "plugin do VISE",
                Kind::Script => "script Luau",
            };
            let about = if e.conflict {
                format!("H\u{e1} mais de uma c\u{f3}pia de {} em {}. Resolva isso na pasta antes de alterar.", e.name, e.root.display())
            } else {
                format!("Liga ou desliga este mod ({}, {kind}). As op\u{e7}\u{f5}es dele ficam guardadas. Pasta: {}", e.source, e.root.display())
            };
            let is = Is::One { of: vec!["ativado".into(), "desativado".into()], at: usize::from(!e.active) };
            items.push(Item { key: key(ON), label: kept(&stem), about, when: Some(NEXT_START), is });
            if let (Some(hotkey), false) = (&e.key, e.conflict) {
                let about = "A tecla que abre o menu deste mod. Ela \u{e9} salva no arquivo de configura\u{e7}\u{e3}o do pr\u{f3}prio mod.".into();
                items.push(Item { key: key(KEY), label: "      tecla do menu", about, when: Some(NEXT_START), is: Is::Key(bindings::label(hotkey.vk)) });
                let about = "Segure at\u{e9} tr\u{ea}s bot\u{f5}es do controle juntos e solte: durante a partida eles apertam a tecla do mod. Delete remove.".into();
                items.push(Item { key: key(PAD), label: "      atalho no controle", about, when: None, is: Is::Combo(named(e.combo)) });
            }
        }
        if items.is_empty() {
            let about = "Coloque os mods na pasta mods do Kaliw, ou nas pastas de plugins e scripts do VISE, e procure de novo.".into();
            items.push(Item { key: NOTHING, label: "Nenhum mod encontrado", about, when: None, is: Is::Press("procurar".into()) });
        }
        Leaf { name: "Mods", items }
    }

    fn at(&self, id: &str) -> Result<usize, String> {
        self.all.iter().position(|e| e.id() == id).ok_or_else(|| "O mod n\u{e3}o est\u{e1} mais na pasta.".into())
    }

    /// A mod is switched on (the first of its values) or off. None: the key is none of these.
    pub(super) fn set(&mut self, key: &str, to: usize) -> Option<Result<String, String>> {
        Some(self.switch(key.strip_prefix(ON)?, to == 0))
    }

    fn switch(&mut self, id: &str, on: bool) -> Result<String, String> {
        let at = self.at(id)?;
        let e = &mut self.all[at];
        let before = e.active;
        e.stage(on)?;
        if e.kind == Kind::Plugin
            && e.name.eq_ignore_ascii_case("hotcofvie.asi")
            && let Some(script) = &mut self.script
            && let Err(why) = script.stage(on)
        {
            e.stage(before)?;
            return Err(why);
        }
        bindings::refresh_shortcuts(&self.all);
        Ok("Salvo. Reinicie o jogo para aplicar.".into())
    }

    /// A mod's menu gets another key.
    pub(super) fn bind(&mut self, key: &str, to: Option<u8>) -> Option<Result<String, String>> {
        let id = key.strip_prefix(KEY)?;
        Some(self.at(id).and_then(|at| {
            let vk = to.ok_or("O mod precisa de uma tecla.")?;
            bindings::assign(&mut self.all, at, true, vk.into())?;
            Ok("Tecla salva. Reinicie o jogo para aplicar.".into())
        }))
    }

    /// ... or a combination of a pad; no buttons: none any more.
    pub(super) fn combine(&mut self, key: &str, bits: u32) -> Option<Result<String, String>> {
        let id = key.strip_prefix(PAD)?;
        Some(self.at(id).and_then(|at| {
            bindings::assign(&mut self.all, at, false, bits)?;
            Ok(if bits == 0 { "Atalho removido.".into() } else { "Atalho do controle salvo.".into() })
        }))
    }

    pub(super) fn told(&mut self, key: &str) -> Option<Result<String, String>> {
        (key == NOTHING).then(|| {
            *self = Mods::open();
            Ok(if self.all.is_empty() { "Nenhum mod nas pastas.".into() } else { "Lista atualizada.".into() })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mod_is_switched_and_its_key_changed_on_the_menu() {
        let root = std::env::temp_dir().join(format!("pc-mods-menu-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("some_mod.dll"), "fixture").unwrap();
        std::fs::write(root.join("some_mod.ini"), "menu_key = F1\r\nkeep = yes\r\n").unwrap();
        std::fs::write(root.join("plain.dll"), "fixture").unwrap();
        let mut all = Vec::new();
        list::folder(&root, Kind::Native, "Kaliw", &mut all);
        let mut mods = Mods::of(all);
        let leaf = mods.leaf();
        let of = |start: &str| leaf.items.iter().filter(|i| i.key.starts_with(start)).map(|i| i.key).collect::<Vec<_>>();
        assert_eq!((of(ON).len(), of(KEY).len(), of(PAD).len()), (2, 1, 1), "only a mod with a key has one to change");
        assert!(leaf.items.iter().any(|i| i.label == "some mod" && i.is == Is::One { of: vec!["ativado".into(), "desativado".into()], at: 0 }));
        let on = of(ON).into_iter().find(|k| k.ends_with("some_mod.dll")).unwrap();
        assert!(mods.set(on, 1).unwrap().is_ok());
        assert!(!root.join("some_mod.dll").exists() && root.join("some_mod.dll.disabled").is_file());
        assert!(mods.set(on, 0).unwrap().is_ok());
        assert!(root.join("some_mod.dll").is_file());
        assert!(mods.bind(of(KEY)[0], Some(0x72)).unwrap().is_ok());
        assert_eq!(std::fs::read_to_string(root.join("some_mod.ini")).unwrap(), "menu_key = F3\r\nkeep = yes\r\n");
        assert!(mods.bind(of(KEY)[0], None).unwrap().is_err());
        assert!(mods.combine(of(PAD)[0], 0x3).unwrap().is_err(), "Menu and View are the game's");
        assert!(mods.set("resolution", 1).is_none() && mods.told("resolution").is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_trigger_is_a_button_of_a_combination() {
        let pad = PadState { buttons: 0x400, right_trigger: 0.6, left_trigger: 0.5, ..Default::default() };
        assert_eq!(buttons(&pad), 0x400 | RIGHT_TRIGGER);
        assert_eq!((named(0x400 | RIGHT_TRIGGER), named(0)), ("LB + RT".into(), "sem atalho".into()));
    }
}
