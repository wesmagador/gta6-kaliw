//! Pause-menu "Online" screen: VI:MP's servers, HUD switches and settings.
//!
//! VI:MP watches `vimp.ini` beside its client and applies a change within a
//! second, so this screen edits that file and never the running client. The
//! server list and the switch to another server go through `vimp.exe`.
use std::path::PathBuf;
use std::time::{Duration, Instant};

use larp_overlay::settings::{Control, Info, Row, Setting, Status, Tag};

use super::Action;
use super::mods::{modify, value};
/// What this screen asks of the program around it: the native renderer's menu compiles it as well.
use super::online_host as host;

#[path = "online/client.rs"]
mod client;
#[path = "online/fields.rs"]
mod fields;
#[path = "online/servers.rs"]
mod servers;

use fields::{Field, Kind};
use servers::Server;

pub(super) const TABS: [&str; 3] = ["SERVIDORES", "HUD", "CONFIGURAÇÕES"];

/// A second confirmation of the same server within this time joins it.
const ARMED_FOR: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(in super::super) struct Panel {
    pub page: usize,
    selected: [usize; TABS.len()],
    scroll: [f32; TABS.len()],
    /// VI:MP's client came with the game or is among the mods. Without it the whole screen is locked.
    found: bool,
    ini: Option<PathBuf>,
    /// The text of `ini` at the last read, shown by the rows.
    text: String,
    /// The loaded client has our own HUD switches.
    hud: bool,
    link: client::Link,
    servers: Vec<Server>,
    seen: u64,
    armed: Option<(String, Instant)>,
    /// How far the game is on its way to a server or back, when last looked at.
    phase: i32,
}

impl Panel {
    pub(super) fn open() -> Self {
        let mut panel = Self { phase: host::phase(), ..Self::default() };
        panel.detect(client::installed());
        panel
    }

    /// Unlocks the screen for the client at `asi`, or locks it.
    fn detect(&mut self, asi: Option<PathBuf>) {
        self.found = asi.is_some();
        self.hud = asi.as_deref().is_some_and(client::has_hud_switches);
        self.ini = asi.as_deref().and_then(client::settings);
        self.armed = None;
        self.reload();
        if self.found {
            self.link.refresh(&self.text);
        } else {
            self.servers.clear();
        }
    }

    fn reload(&mut self) {
        self.text = self.ini.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        // (Shown as if they stood in the same file.)
        for field in fields::HUD.iter().filter(|f| f.of_game) {
            if let Some(corner) = host::corner(field.key) {
                self.text += &format!("\n{}={corner}", field.key);
            }
        }
    }

    fn fields(&self) -> &'static [Field] {
        match (&self.ini, self.page) {
            (Some(_), 1) => fields::HUD,
            (Some(_), 2) => fields::SETTINGS,
            _ => &[],
        }
    }

    pub(super) fn count(&self) -> usize {
        if !self.found {
            0
        } else if self.page == 0 {
            self.servers.len()
        } else {
            self.fields().len()
        }
    }

    pub(super) fn selected(&self) -> usize {
        self.selected[self.page]
    }

    pub(super) fn scroll(&self) -> f32 {
        self.scroll[self.page]
    }

    pub(super) fn set_scroll(&mut self, to: f32) {
        self.scroll[self.page] = to.max(0.0);
    }

    /// Takes what the worker found. True when the picture must change.
    pub(super) fn poll(&mut self, now: Instant) -> bool {
        let expired = self.armed.as_ref().is_some_and(|(_, at)| now.saturating_duration_since(*at) >= ARMED_FOR);
        if expired {
            self.armed = None;
        }
        let phase = host::phase();
        let moved = std::mem::replace(&mut self.phase, phase) != phase;
        if moved && self.found {
            self.link.refresh(&self.text);
        }
        let generation = self.link.generation();
        if generation == self.seen {
            return expired || moved;
        }
        self.seen = generation;
        // A list still being read when the client went away is not shown.
        if let Some(list) = self.link.take().filter(|_| self.found) {
            // The list is sorted again on every read. Stay on the same server.
            let addr = self.servers.get(self.selected[0]).map(|s| s.addr.clone());
            self.servers = list;
            self.selected[0] = addr.and_then(|a| self.servers.iter().position(|s| s.addr == a)).unwrap_or(0);
        }
        true
    }

    /// What the worker is doing, or why it could not.
    pub(super) fn status(&self) -> Option<Status> {
        self.link.status().or_else(|| {
            let (text, problem) = under_way(self.phase)?;
            Some(Status { text: text.into(), problem })
        })
    }

    pub(super) fn action(&mut self, action: Action, now: Instant) -> Result<Option<&'static str>, String> {
        match action {
            Action::Tab(page) if page < TABS.len() => {
                self.page = page;
                self.armed = None;
                self.reload();
            }
            Action::ModRow(row) if row < self.count() => {
                self.selected[self.page] = row;
                self.armed = None;
                self.link.clear_error();
            }
            Action::Scroll(to) => self.set_scroll(to),
            // Looks again: VI:MP may have been put there since.
            Action::Reset if self.count() == 0 => self.detect(client::installed()),
            _ if self.page == 0 => return self.server_action(action, now),
            Action::Press | Action::Step(_) | Action::Reset | Action::PickChoice(_) => return self.field_action(action),
            _ => {}
        }
        Ok(None)
    }

    fn server_action(&mut self, action: Action, now: Instant) -> Result<Option<&'static str>, String> {
        match action {
            Action::Reset => {
                self.armed = None;
                self.reload();
                self.link.refresh(&self.text);
            }
            Action::Press => {
                let Some(server) = self.servers.get(self.selected[0]) else { return Ok(None) };
                if self.link.joining() {
                    return Ok(None);
                }
                let leaves = server.here && host::in_place();
                if let Some(why) = server.blocked().filter(|_| !leaves) {
                    return Err(why.into());
                }
                if self.armed.take().is_none_or(|(addr, at)| addr != server.addr || now.saturating_duration_since(at) >= ARMED_FOR) {
                    self.armed = Some((server.addr.clone(), now));
                    return Ok(Some(if leaves {
                        "Confirme para sair do servidor e voltar ao modo história."
                    } else if host::in_place() {
                        "Confirme para entrar neste servidor."
                    } else {
                        "Confirme para fechar o jogo e entrar neste servidor."
                    }));
                }
                if leaves {
                    self.link.leave();
                    return Ok(None);
                }
                self.link.join(&server.addr, server.title(), &self.text);
            }
            _ => {}
        }
        Ok(None)
    }

    fn field_action(&mut self, action: Action) -> Result<Option<&'static str>, String> {
        let Some(field) = self.fields().get(self.selected()) else { return Ok(None) };
        if field.own_hud && !self.hud {
            return Err("Instale o HUD Kaliw do VI:MP para usar esta opção.".into());
        }
        // Another program may have written the file since it was shown.
        self.reload();
        let count = field.choices().len();
        let at = field.index(&self.text);
        let to = match action {
            Action::Press => at.map_or(0, |i| (i + 1) % count),
            Action::Step(n) if n < 0 => at.unwrap_or(1).saturating_sub(1),
            Action::Step(_) => at.map_or(0, |i| (i + 1).min(count - 1)),
            Action::PickChoice(i) if i < count => i,
            Action::Reset => field.default_index(),
            _ => return Ok(None),
        };
        if at == Some(to) {
            return Ok(None);
        }
        let new = field.choices()[to].0;
        if field.is_key() && let Some(other) = fields::SETTINGS.iter()
            .find(|f| f.is_key() && f.key != field.key && f.current(&self.text).eq_ignore_ascii_case(new))
        {
            return Err(format!("Tecla já usada em \"{}\".", other.label));
        }
        if field.of_game {
            let result = host::set_corner(field.key, new);
            self.reload();
            return result.map(|()| Some("Salvo."));
        }
        let path = self.ini.as_ref().ok_or("O VI:MP não está instalado.")?;
        let result = modify(path, field.key, value(&self.text, field.key), Some(new));
        self.reload();
        result?;
        Ok(Some(if field.restart { "Salvo. Reinicie o jogo para aplicar." } else { "Salvo." }))
    }

    pub(super) fn content(&self) -> (Vec<Row>, Info) {
        if !self.found {
            return missing(client::folders());
        }
        if self.page == 0 { self.server_content() } else { self.field_content() }
    }

    fn server_content(&self) -> (Vec<Row>, Info) {
        let Some(current) = self.servers.get(self.selected[0]) else {
            let (title, about) = if self.link.loading() {
                ("BUSCANDO SERVIDORES", "Consultando os servidores salvos e a lista pública do VI:MP.")
            } else if self.link.launcher_missing() {
                ("VIMP.EXE NÃO ENCONTRADO", "O programa que lista os servidores não veio com esta compilação. Compile de novo com internet para baixá-lo.")
            } else {
                ("NENHUM SERVIDOR", "Nenhum servidor respondeu. Verifique sua conexão e atualize a lista.")
            };
            let info = Info { title: title.into(), about: about.into(), ..Default::default() };
            return (vec![heading(title)], info);
        };
        let armed = |s: &Server| self.armed.as_ref().is_some_and(|(addr, _)| *addr == s.addr);
        let rows = self.servers.iter().map(|s| {
            let control = match s.state() {
                Some(_) if s.here && host::in_place() => Control::Button(if armed(s) { "Confirmar" } else { "Sair" }.into()),
                Some(state) => Control::Fixed(state.into()),
                None => Control::Button(if armed(s) { "Confirmar" } else { "Entrar" }.into()),
            };
            Row::Setting(Setting {
                label: s.title().into(),
                control,
                changed: false,
                tag: s.online.then(|| Tag { text: format!("{}/{} · {} ms", s.players, s.max, s.ping), warn: !s.same }),
            })
        }).collect();
        let or_dash = |text: String| if current.online { text } else { "Sem resposta".into() };
        let yes = |on: bool| if on { "Sim" } else { "Não" };
        let info = Info {
            title: current.title().into(),
            notice: (current.online && !current.same)
                .then(|| "Este servidor usa outra versão do VI:MP e pode recusar a entrada.".into()),
            about: if current.here && host::in_place() {
                "Você está jogando neste servidor. Sair volta ao modo história, no último salvamento, sem fechar o jogo."
            } else if current.here {
                "Você está jogando neste servidor."
            } else if current.locked {
                "Este servidor pede senha. Entre nele pela janela do VI:MP."
            } else if !current.online {
                "O servidor não respondeu. Atualize a lista para tentar novamente."
            } else if host::in_place() && host::with_mods() {
                "Salve a história antes de entrar. Se algum mod continuar ativo, o Kaliw reabre o jogo sem mods e entra no servidor. Nesse caso, os mods voltam na próxima abertura normal."
            } else if host::in_place() {
                "Entrar não fecha o jogo. O que você faz no servidor não altera o save da história, que continua do último salvamento quando você voltar."
            } else {
                "Entrar fecha esta partida e reabre o jogo no servidor. O progresso do modo história é salvo antes de fechar."
            }.into(),
            facts: vec![
                ("Endereço".into(), current.addr.clone()),
                ("Jogadores".into(), or_dash(format!("{} de {}", current.players, current.max))),
                ("Ping".into(), or_dash(format!("{} ms", current.ping))),
                ("Versão".into(), or_dash(if current.same { "Compatível" } else { "Diferente" }.into())),
                ("Senha".into(), or_dash(yes(current.locked).into())),
            ].into_iter().chain(self.link.story_saved().map(|ago| ("História salva".into(), how_long(ago)))).collect(),
            ..Default::default()
        };
        (rows, info)
    }

    fn field_content(&self) -> (Vec<Row>, Info) {
        let Some(current) = self.fields().get(self.selected()) else {
            let title = "VIMP.INI NÃO ENCONTRADO";
            let about = "Estas opções ficam no arquivo vimp.ini, criado ao abrir o jogo. Reinicie o jogo para criá-lo de novo.";
            return (vec![heading(title)], Info { title: title.into(), about: about.into(), ..Default::default() });
        };
        let missing = |f: &Field| f.own_hud && !self.hud;
        let rows = self.fields().iter().map(|f| {
            let at = f.index(&self.text);
            let control = if missing(f) {
                Control::Fixed("Requer HUD Kaliw".into())
            } else if f.kind == Kind::Switch {
                Control::Switch(at == Some(1))
            } else {
                Control::Stepper { value: f.shown(&self.text), index: at.unwrap_or_default(), count: f.choices().len() }
            };
            Row::Setting(Setting {
                label: f.label.into(),
                control,
                changed: !missing(f) && at != Some(f.default_index()),
                tag: f.restart.then(|| "Reiniciar".into()),
            })
        }).collect();
        let at = current.index(&self.text);
        let locked = missing(current);
        let info = Info {
            title: current.label.into(),
            notice: locked.then(|| "O VI:MP instalado é o oficial, que não oferece este controle.".into()),
            about: current.about.into(),
            options: if locked { Vec::new() } else {
                current.choices().iter().enumerate().map(|(i, (_, name))| ((*name).into(), at == Some(i))).collect()
            },
            default_label: (!locked).then(|| format!("Padrão: {}", current.choices()[current.default_index()].1)),
            apply_note: (!locked).then(|| {
                if current.restart { "Passa a valer ao reiniciar o jogo." } else { "Passa a valer em um segundo." }.into()
            }),
            ..Default::default()
        };
        (rows, info)
    }

    #[cfg(test)]
    pub(super) fn sample() -> Self {
        Self { found: true, servers: servers::parse(servers::SAMPLE), ..Default::default() }
    }
}

/// What the client says it is doing (`gta6_online_state` in `client/session.h` of the `gta6-mp` repository), and whether it is trouble.
fn under_way(phase: i32) -> Option<(&'static str, bool)> {
    match phase {
        1 => Some(("Entrando no servidor…", false)),
        3 => Some(("Voltando ao modo história…", false)),
        4 => Some(("A história ainda não carregou. Escolha Carregar jogo no menu de pausa.", true)),
        5 => Some(("A troca de sessão falhou. Reinicie o jogo antes de continuar a história.", true)),
        _ => None,
    }
}

fn how_long(ago: Duration) -> String {
    match ago.as_secs() / 60 {
        0 => "agora há pouco".into(),
        minutes @ 1..60 => format!("há {minutes} min"),
        minutes @ 60..1440 => format!("há {} h", minutes / 60),
        minutes if minutes < 2880 => "há 1 dia".into(),
        minutes => format!("há {} dias", minutes / 1440),
    }
}

/// The locked screen: there is no VI:MP.
fn missing(folders: Vec<String>) -> (Vec<Row>, Info) {
    let title = "VI:MP NÃO ENCONTRADO";
    let info = Info {
        title: title.into(),
        notice: Some("O modo online está bloqueado.".into()),
        about: "O VI:MP não veio com esta compilação. Compile de novo com internet para baixá-lo.".into(),
        footnote: (!folders.is_empty()).then(|| format!("Pastas verificadas: {}", folders.join(" · "))),
        ..Default::default()
    };
    (vec![heading(title)], info)
}

fn heading(title: &str) -> Row {
    Row::Heading { title: title.into(), note: None, major: true }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_ini(name: &str, text: &str) -> (PathBuf, Panel) {
        let dir = std::env::temp_dir().join(format!("kaliw-online-{name}-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let ini = dir.join("vimp.ini");
        std::fs::write(&ini, text).unwrap();
        let mut panel = Panel { ini: Some(ini), hud: true, ..Panel::sample() };
        panel.reload();
        (dir, panel)
    }

    #[test]
    fn hud_switches_change_only_their_own_line() {
        let (dir, mut panel) = with_ini("hud", "; VI:MP\r\n[vimp]\r\nname=Alex\r\ntag_range=150 ; metres\r\n");
        let now = Instant::now();
        panel.action(Action::Tab(1), now).unwrap();
        assert_eq!(panel.action(Action::Press, now), Ok(Some("Salvo.")));
        let tags = fields::HUD.iter().position(|f| f.key == "tag_range").unwrap();
        panel.action(Action::ModRow(tags), now).unwrap();
        panel.action(Action::PickChoice(0), now).unwrap();
        let saved = std::fs::read_to_string(dir.join("vimp.ini")).unwrap();
        assert_eq!(saved, "; VI:MP\r\n[vimp]\r\nname=Alex\r\ntag_range=0 ; metres\r\nhud_badge=0\n");
        panel.action(Action::Reset, now).unwrap();
        assert_eq!(value(&panel.text, "tag_range"), Some("150"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn official_client_keeps_the_file_untouched_by_our_switches() {
        let (dir, mut panel) = with_ini("official", "[vimp]\n");
        panel.hud = false;
        let now = Instant::now();
        panel.action(Action::Tab(1), now).unwrap();
        assert!(panel.action(Action::Press, now).is_err());
        assert_eq!(std::fs::read_to_string(dir.join("vimp.ini")).unwrap(), "[vimp]\n");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_last_save_is_told_in_words() {
        let told = [30, 90, 7300, 90_000, 200_000].map(|s| how_long(Duration::from_secs(s)));
        assert_eq!(told, ["agora há pouco", "há 1 min", "há 2 h", "há 1 dia", "há 2 dias"]);
        assert!(under_way(0).is_none() && under_way(2).is_none() && under_way(4).unwrap().1);
    }

    #[test]
    fn two_actions_never_share_a_key() {
        let (dir, mut panel) = with_ini("keys", "[vimp]\nchat_key=B\n");
        let now = Instant::now();
        panel.action(Action::Tab(2), now).unwrap();
        let row = fields::SETTINGS.iter().position(|f| f.key == "voice_key").unwrap();
        panel.action(Action::ModRow(row), now).unwrap();
        let same = fields::SETTINGS[row].choices().iter().position(|c| c.0 == "B").unwrap();
        assert!(panel.action(Action::PickChoice(same), now).is_err());
        assert_eq!(value(&panel.text, "voice_key"), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn without_the_client_every_tab_is_locked_until_it_is_found() {
        let mut panel = Panel::sample();
        let now = Instant::now();
        panel.detect(None);
        for page in 0..TABS.len() {
            panel.action(Action::Tab(page), now).unwrap();
            assert_eq!(panel.count(), 0);
            let (rows, info) = panel.content();
            assert!(matches!(&rows[..], [Row::Heading { title, .. }] if title == "VI:MP NÃO ENCONTRADO"));
            assert!(info.notice.is_some());
            assert_eq!(panel.action(Action::Press, now), Ok(None));
        }
        assert!(!panel.link.loading() && !panel.link.joining());
        let (dir, mut panel) = with_ini("found", "[vimp]\n");
        std::fs::write(dir.join("vimp.asi"), "hud_badge hud_players").unwrap();
        panel.detect(Some(dir.join("vimp.asi")));
        panel.action(Action::Tab(1), now).unwrap();
        assert!(panel.found && panel.hud && panel.count() > 0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_server_needs_two_confirmations_and_moving_away_cancels() {
        let mut panel = Panel::sample();
        let now = Instant::now();
        let open = panel.servers.iter().position(|s| s.blocked().is_none()).unwrap();
        let locked = panel.servers.iter().position(|s| s.locked).unwrap();
        panel.action(Action::ModRow(open), now).unwrap();
        assert!(panel.action(Action::Press, now).unwrap().is_some());
        assert!(panel.armed.is_some());
        assert!(!panel.poll(now));
        assert!(panel.poll(now + ARMED_FOR));
        assert!(panel.armed.is_none());
        panel.action(Action::Press, now).unwrap();
        panel.action(Action::ModRow(locked), now).unwrap();
        assert!(panel.armed.is_none());
        assert!(panel.action(Action::Press, now).is_err());
        assert!(!panel.link.joining());
    }
}
