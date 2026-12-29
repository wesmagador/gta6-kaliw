use super::{bindings, inventory, Entry, Kind};
use super::super::Action;
use larp_overlay::settings::{Control, Info, Row, Setting, Status, Tag};

pub(in super::super) const TABS: [&str; 3] = ["INSTALADOS", "TECLADO", "CONTROLE"];

#[derive(Default)]
pub(in super::super::super) struct Panel {
    entries: Vec<Entry>,
    companion: Option<Entry>,
    pub page: usize,
    pub selected: usize,
    pub scroll: f32,
    pub listening: bool,
    neutral: bool,
    chord: u32,
    pub buttons: u32,
}

const BUTTONS: [&str; 16] = ["Menu", "View", "A", "B", "X", "Y", "↑", "↓", "←", "→", "LB", "RB", "LS", "RS", "LT", "RT"];
const PS: [&str; 16] = ["Options", "Share", "X", "O", "Quadrado", "Triângulo", "↑", "↓", "←", "→", "L1", "R1", "L3", "R3", "L2", "R2"];

fn combo(bits: u32, ps: bool) -> String {
    if bits == 0 { return "Sem atalho".into() }
    let names = if ps { PS } else { BUTTONS };
    names.iter().enumerate().filter_map(|(bit, name)| (bits & (1 << bit) != 0).then_some(*name))
        .collect::<Vec<_>>().join(" + ")
}

impl Panel {
    pub(in super::super) fn open() -> Self {
        let mut entries = inventory();
        let companion = if entries.iter().any(|e| e.kind == Kind::Plugin && e.name.eq_ignore_ascii_case("hotcofvie.asi") && !e.conflict) {
            entries.iter().position(|e| e.kind == Kind::Script && e.name.eq_ignore_ascii_case("hotcofvie.luau") && !e.conflict)
                .map(|index| entries.remove(index))
        } else { None };
        Self { entries, companion, ..Default::default() }
    }

    pub(in super::super) fn count(&self) -> usize { self.entries.len() }

    #[cfg(test)]
    #[allow(dead_code)] // (The native renderer compiles this file too, without the tests that use it.)
    pub(in super::super) fn sample() -> Self {
        let mut entries = Vec::new();
        for name in ["One.asi", "Two.asi", "Three.asi"] {
            entries.push(Entry {
                name: name.into(), kind: Kind::Plugin, root: Default::default(),
                active: true, parked: Default::default(), source: "VISE".into(),
                conflict: false, key: None, combo: 0,
            });
        }
        Self { entries, ..Default::default() }
    }

    fn message(&self, msg: impl Into<String>, problem: bool) -> Status {
        Status { text: msg.into(), problem }
    }

    pub(in super::super) fn capture(&mut self, keys: &[u8], back: bool, mouse_down: bool) -> Option<Status> {
        let buttons = self.buttons;
        let choice = if back {
            self.listening = false;
            return Some(self.message("Atribuição cancelada.", false));
        } else if !self.neutral {
            self.neutral = keys.is_empty() && buttons == 0 && !mouse_down;
            return None;
        } else if self.page == 1 {
            u32::from(*keys.iter().find(|&&vk| !matches!(vk, 0x10..=0x12 | 0xA0..=0xA5))?)
        } else if keys.contains(&0x2E) {
            0
        } else if buttons != 0 {
            let previous = self.chord;
            self.chord |= buttons;
            return (self.chord != previous).then(|| self.message("Solte para confirmar.", false));
        } else if self.chord != 0 {
            self.chord
        } else { return None };
        self.listening = false;
        let result = bindings::assign(&mut self.entries, self.selected, self.page == 1, choice);
        Some(match result {
            Err(why) => self.message(why, true),
            Ok(()) if self.page == 1 => self.message("Tecla salva. Reinicie o jogo para aplicar.", false),
            Ok(()) if choice == 0 => self.message("Atalho removido.", false),
            Ok(()) => self.message("Atalho do controle salvo.", false),
        })
    }

    pub(in super::super) fn action(&mut self, action: Action) -> Result<Option<&'static str>, String> {
        match action {
            Action::Tab(page) if page < TABS.len() => {
                self.page = page;
                self.scroll = 0.0;
            }
            Action::ModRow(row) if row < self.entries.len() => self.selected = row,
            Action::Scroll(to) => self.scroll = to.max(0.0),
            Action::Press | Action::Step(_) | Action::Reset => {
                let Some(entry) = self.entries.get_mut(self.selected) else { return Ok(None) };
                if self.page == 0 {
                    let active = match action {
                        Action::Step(n) => n > 0,
                        Action::Press => !entry.active,
                        _ => return Ok(None),
                    };
                    let before = entry.active;
                    entry.stage(active)?;
                    if entry.kind == Kind::Plugin && entry.name.eq_ignore_ascii_case("hotcofvie.asi")
                        && let Some(script) = &mut self.companion && let Err(why) = script.stage(active)
                    {
                        entry.stage(before)?;
                        return Err(why);
                    }
                    bindings::refresh_shortcuts(&self.entries);
                    return Ok(Some("Salvo. Reinicie o jogo para aplicar."));
                }
                if entry.conflict {
                    return Err("Há mais de uma cópia do mod na pasta.".into());
                }
                if entry.key.is_none() {
                    return Err("O mod não oferece um atalho de menu reconhecido.".into());
                }
                if self.page == 2 && action == Action::Reset {
                    bindings::assign(&mut self.entries, self.selected, false, 0)?;
                    return Ok(Some("Atalho removido."));
                }
                if action != Action::Press { return Ok(None) }
                self.listening = true;
                self.neutral = false;
                self.chord = 0;
            }
            _ => {}
        }
        Ok(None)
    }

    pub(in super::super) fn content(&self, ps: bool) -> (Vec<Row>, Info) {
        let current = self.entries.get(self.selected);
        let mut rows = Vec::new();
        let total = self.entries.len();
        let active = self.entries.iter().filter(|e| e.active).count();
        let mut info = Info {
            title: "NENHUM MOD ENCONTRADO".into(),
            about: "Instale mods na pasta mods do executável ou nas pastas de plugins e scripts do VISE. Depois, reabra esta tela.".into(),
            ..Default::default()
        };
        if total == 0 {
            rows.push(Row::Heading { title: "NENHUM MOD INSTALADO".into(), note: None, major: true });
        }
        for (i, e) in self.entries.iter().enumerate() {
            let listening = self.listening && self.selected == i;
            let control = match (self.page, &e.key) {
                (0, _) => Control::Switch(e.active),
                (_, None) => Control::Fixed("Indisponível".into()),
                (_, Some(key)) => Control::Key {
                    text: match (self.page, listening) {
                        (1, true) => "Digite a tecla".into(),
                        (_, true) => if self.chord != 0 { combo(self.chord, ps) } else { "Pressione…".into() },
                        (1, false) => bindings::label(key.vk),
                        _ => combo(e.combo, ps),
                    },
                    listening,
                },
            };
            rows.push(Row::Setting(Setting {
                label: shown(&e.name).rsplit_once('.').map_or(shown(&e.name).as_str(), |(stem, _)| stem).replace(['_', '-'], " "),
                control,
                changed: false,
                tag: Some(Tag { text: e.source.clone(), warn: e.conflict }),
            }));
        }
        if let Some(e) = current {
            let key = e.key.as_ref().map(|k| bindings::label(k.vk)).unwrap_or_else(|| "Indisponível".into());
            let pad = if e.key.is_some() { combo(e.combo, ps) } else { "Indisponível".into() };
            let guide = match self.page {
                0 => "Ative ou desative este mod para a próxima inicialização. As opções salvas do mod são preservadas.",
                1 => "Selecione o mod e pressione a tecla que abrirá seu menu. A alteração é salva no arquivo de configuração do próprio mod.",
                _ => "Selecione o mod, segure até três botões juntos e solte. O controle aciona a tecla do mod durante a partida. Prefira uma combinação para evitar ações acidentais.",
            };
            let notice = if e.conflict {
                Some("Existem cópias ativas e desativadas na mesma pasta.".into())
            } else if self.listening {
                Some(if self.page == 1 { "Pressione uma tecla. Esc cancela." } else { "Pressione e solte a combinação. Esc ou Voltar cancela." }.into())
            } else if self.page == 0 && e.name.eq_ignore_ascii_case("hotcofvie.asi") && self.companion.is_some() {
                Some("O plugin e o script do Hot CofVIe são ativados ou desativados juntos.".into())
            } else if self.page != 0 && e.key.is_none() {
                Some("Este mod gerencia seus próprios comandos e não expõe uma tecla de menu compatível.".into())
            } else { None };
            let fmt = match e.kind { Kind::Native => "Nativo", Kind::Plugin => "Plugin VISE", Kind::Script => "Script Luau" };
            info = Info {
                title: shown(&e.name), about: guide.into(), notice,
                facts: vec![
                    ("Origem".into(), format!("{} · {fmt}", e.source)),
                    ("Teclado".into(), key),
                    ("Controle".into(), pad),
                    ("Ativos".into(), format!("{active} de {total}")),
                ],
                apply_note: Some(if self.page == 2 { "O controle usa a tecla carregada pelo mod nesta sessão.".into() } else { "Aplicado ao reiniciar o jogo.".into() }),
                footnote: Some(e.root.display().to_string()), ..Default::default()
            };
        }
        (rows, info)
    }
}

/// A file's name for the player: mods that begin with this program's old name have its new one.
fn shown(name: &str) -> String {
    match name.get(..5) {
        Some(old) if old.eq_ignore_ascii_case("larp_") => format!("gta6_{}", &name[5..]),
        _ => name.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_capture_waits_for_the_opening_key_and_preserves_other_actions() {
        let root = std::env::temp_dir().join(format!("kaliw-menu-hotkey-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let ini = root.join("example.ini");
        std::fs::write(&ini, "menu_key = F1\r\nkeep = yes\r\n").unwrap();
        std::fs::write(root.join("example.dll"), "fixture").unwrap();
        let mut panel = Panel::default();
        super::super::list::folder(&root, Kind::Native, "Kaliw", &mut panel.entries);
        panel.action(Action::Tab(1)).unwrap();
        panel.action(Action::Press).unwrap();
        assert!(panel.listening);
        assert!(panel.capture(&[13], false, false).is_none());
        assert!(panel.capture(&[], false, false).is_none());
        assert!(!panel.capture(&[0x72], false, false).unwrap().problem);
        assert!(!panel.listening);
        assert_eq!(std::fs::read_to_string(&ini).unwrap(), "menu_key = F3\r\nkeep = yes\r\n");
        panel.action(Action::Press).unwrap();
        assert!(panel.capture(&[], true, false).is_some());
        assert!(!panel.listening);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cancellation_and_neutral_wait_do_not_change_pad_binding() {
        let mut panel = Panel { listening: true, page: 2, buttons: 4, ..Default::default() };
        assert!(panel.capture(&[], false, false).is_none());
        panel.buttons = 0;
        assert!(panel.capture(&[], false, false).is_none());
        panel.buttons = 0x400;
        panel.capture(&[], false, false);
        panel.buttons |= 0x100;
        panel.capture(&[], false, false);
        assert_eq!(panel.chord, 0x500);
        assert!(panel.capture(&[], true, false).is_some());
        assert!(!panel.listening);
    }

    #[test]
    fn installed_mod_profiles_are_detected_without_writing_player_files() {
        let Ok(path) = std::env::var("KALIW_MODS_TEST_ROOT") else { return };
        let mut entries = Vec::new();
        for (dir, kind) in [("plugins", Kind::Plugin), ("scripts", Kind::Script), ("mods", Kind::Native)] {
            super::super::list::folder(&std::path::Path::new(&path).join(dir), kind, "GTA6", &mut entries);
        }
        let available: Vec<_> = entries.iter().filter(|e| e.key.is_some()).map(|e| e.name.as_str()).collect();
        println!("Detected {} mods. Editable: {available:?}", entries.len());
        assert!(available.iter().any(|n| n.eq_ignore_ascii_case("hotcofvie.asi")));
        assert!(available.len() >= 4);
    }
}
