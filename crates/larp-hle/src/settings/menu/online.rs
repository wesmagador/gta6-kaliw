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

mod client;
mod fields;
mod servers;

use fields::{Field, Kind};
use servers::Server;

pub(in crate::settings::menu) const TABS: [&str; 3] = ["SERVIDORES", "HUD", "CONFIGURAÇÕES"];

/// A second confirmation of the same server within this time joins it.
const ARMED_FOR: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(in crate::settings) struct Panel {
    pub page: usize,
    selected: [usize; TABS.len()],
    scroll: [f32; TABS.len()],
    ini: Option<PathBuf>,
    /// The text of `ini` at the last read, shown by the rows.
    text: String,
    /// The loaded client has our own HUD switches.
    hud: bool,
    link: client::Link,
    servers: Vec<Server>,
    seen: u64,
    armed: Option<(String, Instant)>,
}

impl Panel {
    pub(in crate::settings::menu) fn open() -> Self {
        let asi = client::installed();
        let mut panel = Self {
            hud: asi.as_deref().is_some_and(client::has_hud_switches),
            ini: asi.map(|p| p.with_file_name("vimp.ini")).filter(|p| p.is_file()),
            ..Default::default()
        };
        panel.reload();
        panel.link.refresh(&panel.text);
        panel
    }

    fn reload(&mut self) {
        self.text = self.ini.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    }

    fn fields(&self) -> &'static [Field] {
        match (&self.ini, self.page) {
            (Some(_), 1) => fields::HUD,
            (Some(_), 2) => fields::SETTINGS,
            _ => &[],
        }
    }

    pub(in crate::settings::menu) fn count(&self) -> usize {
        if self.page == 0 { self.servers.len() } else { self.fields().len() }
    }

    pub(in crate::settings::menu) fn selected(&self) -> usize {
        self.selected[self.page]
    }

    pub(in crate::settings::menu) fn scroll(&self) -> f32 {
        self.scroll[self.page]
    }

    pub(in crate::settings::menu) fn set_scroll(&mut self, to: f32) {
        self.scroll[self.page] = to.max(0.0);
    }

    /// Takes what the worker found. True when the picture must change.
    pub(in crate::settings::menu) fn poll(&mut self, now: Instant) -> bool {
        let expired = self.armed.as_ref().is_some_and(|(_, at)| now.saturating_duration_since(*at) >= ARMED_FOR);
        if expired {
            self.armed = None;
        }
        let generation = self.link.generation();
        if generation == self.seen {
            return expired;
        }
        self.seen = generation;
        if let Some(list) = self.link.take() {
            // The list is sorted again on every read. Stay on the same server.
            let addr = self.servers.get(self.selected[0]).map(|s| s.addr.clone());
            self.servers = list;
            self.selected[0] = addr.and_then(|a| self.servers.iter().position(|s| s.addr == a)).unwrap_or(0);
        }
        true
    }

    /// What the worker is doing, or why it could not.
    pub(in crate::settings::menu) fn status(&self) -> Option<Status> {
        self.link.status()
    }

    pub(in crate::settings::menu) fn action(&mut self, action: Action, now: Instant) -> Result<Option<&'static str>, String> {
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
                if let Some(why) = server.blocked() {
                    return Err(why.into());
                }
                if self.armed.take().is_none_or(|(addr, at)| addr != server.addr || now.saturating_duration_since(at) >= ARMED_FOR) {
                    self.armed = Some((server.addr.clone(), now));
                    return Ok(Some("Confirme para fechar o jogo e entrar neste servidor."));
                }
                self.link.join(&server.addr, &self.text);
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
        let path = self.ini.as_ref().ok_or("O VI:MP não está instalado.")?;
        let result = modify(path, field.key, value(&self.text, field.key), Some(new));
        self.reload();
        result?;
        Ok(Some(if field.restart { "Salvo. Reinicie o jogo para aplicar." } else { "Salvo." }))
    }

    pub(in crate::settings::menu) fn content(&self) -> (Vec<Row>, Info) {
        if self.page == 0 { self.server_content() } else { self.field_content() }
    }

    fn server_content(&self) -> (Vec<Row>, Info) {
        let Some(current) = self.servers.get(self.selected[0]) else {
            let (title, about) = if self.link.loading() {
                ("BUSCANDO SERVIDORES", "Consultando os servidores salvos e a lista pública do VI:MP.")
            } else if self.link.launcher_missing() {
                ("VI:MP NÃO ENCONTRADO", "Instale o VI:MP pelo launcher para jogar online. Depois, reabra esta tela.")
            } else {
                ("NENHUM SERVIDOR", "Nenhum servidor respondeu. Verifique sua conexão e atualize a lista.")
            };
            let info = Info { title: title.into(), about: about.into(), ..Default::default() };
            return (vec![heading(title)], info);
        };
        let armed = |s: &Server| self.armed.as_ref().is_some_and(|(addr, _)| *addr == s.addr);
        let rows = self.servers.iter().map(|s| {
            let control = match s.state() {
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
            about: if current.here {
                "Você está jogando neste servidor."
            } else if current.locked {
                "Este servidor pede senha. Entre nele pela janela do VI:MP."
            } else if !current.online {
                "O servidor não respondeu. Atualize a lista para tentar novamente."
            } else {
                "Entrar fecha esta partida e reabre o jogo no servidor. O progresso do modo história é salvo antes de fechar."
            }.into(),
            facts: vec![
                ("Endereço".into(), current.addr.clone()),
                ("Jogadores".into(), or_dash(format!("{} de {}", current.players, current.max))),
                ("Ping".into(), or_dash(format!("{} ms", current.ping))),
                ("Versão".into(), or_dash(if current.same { "Compatível" } else { "Diferente" }.into())),
                ("Senha".into(), or_dash(yes(current.locked).into())),
            ],
            ..Default::default()
        };
        (rows, info)
    }

    fn field_content(&self) -> (Vec<Row>, Info) {
        let Some(current) = self.fields().get(self.selected()) else {
            let title = "VI:MP NÃO ENCONTRADO";
            let about = "Estas opções ficam no arquivo de configuração do VI:MP. Instale o VI:MP pelo launcher e reabra esta tela.";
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
    pub(in crate::settings::menu) fn sample() -> Self {
        Self { servers: servers::parse(servers::SAMPLE), ..Default::default() }
    }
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
    fn two_actions_never_share_a_key() {
        let (dir, mut panel) = with_ini("keys", "[vimp]\nmenu_key=F1\n");
        let now = Instant::now();
        panel.action(Action::Tab(2), now).unwrap();
        let row = fields::SETTINGS.iter().position(|f| f.key == "players_key").unwrap();
        panel.action(Action::ModRow(row), now).unwrap();
        let f1 = fields::SETTINGS[row].choices().iter().position(|c| c.0 == "F1").unwrap();
        assert!(panel.action(Action::PickChoice(f1), now).is_err());
        assert_eq!(value(&panel.text, "players_key"), None);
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
