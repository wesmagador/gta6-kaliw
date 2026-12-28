//! VI:MP on the menu: its servers, what it draws over the game and its other settings (Kaliw's "Online" screen).
//!
//! The list of servers, the change to another one and the keys of `vimp.ini` are Kaliw's own files (`crates/larp-hle/src/settings/menu/online`). VI:MP
//! reads its file again by itself, and starts Kaliw anew on another server once this game has ended.
#[path = "../../../../../crates/larp-hle/src/settings/menu/online/client.rs"]
mod client;
#[path = "../../../../../crates/larp-hle/src/settings/menu/online/fields.rs"]
mod fields;
#[path = "../../../../../crates/larp-hle/src/settings/menu/online/servers.rs"]
mod servers;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::kept;
use super::menu::{Is, Item, Leaf};
use super::mods::{modify, value};
use fields::Field;
use servers::Server;

/// What the worker has to say.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Status {
    text: String,
    problem: bool,
}

/// What the shared files ask of this program. It is one of three: Kaliw's, which the player started, its starter's, and the game's, which this is.
mod host {
    use std::ffi::OsString;
    use std::path::PathBuf;
    use std::process::Command;

    pub(super) fn roots() -> Vec<PathBuf> {
        super::super::mods::native_roots().to_vec()
    }

    pub(super) fn layer() -> Option<PathBuf> {
        super::super::kaliw()
    }

    pub(super) fn game() -> Option<PathBuf> {
        let folder = std::env::var_os("LARP_GAME_DIR").filter(|dir| !dir.is_empty())?;
        Some(PathBuf::from(folder).join(crate::title::PROGRAM))
    }

    /// Kaliw's process: it is the last to end.
    pub(super) fn pid() -> u32 {
        std::env::var("KALIW_PID").ok().and_then(|pid| pid.trim().parse().ok()).unwrap_or_else(std::process::id)
    }

    /// A variable as Kaliw was started with it.
    pub(super) fn var(name: &str) -> Option<OsString> {
        super::first(name).filter(|v| !v.is_empty()).map(OsString::from)
    }

    /// What it starts is Kaliw anew, as the player started it: without what Kaliw and its starter told this program.
    pub(super) fn prepare(command: &mut Command) {
        for (name, _) in std::env::vars_os() {
            if super::told_us(&name.to_string_lossy()) {
                command.env_remove(name);
            }
        }
        if let Some(folder) = layer().and_then(|exe| Some(exe.parent()?.to_path_buf())) {
            command.current_dir(folder);
        }
        for (name, value) in super::began_with(&std::env::var("KALIW_ENV").unwrap_or_default()) {
            command.env(name, value);
        }
    }

    pub(super) fn end() {
        crate::system::end("another server");
    }
}

/// Variables that Kaliw or its starter may have set.
fn told_us(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    ["LARP_", "HUSTLER_", "VODKA_", "KALIW_"].iter().any(|of| name.starts_with(of))
}

/// Those that Kaliw had itself: one a line (`apps/larp/src/native.rs`).
fn began_with(told: &str) -> impl Iterator<Item = (&str, &str)> {
    told.lines().filter_map(|line| line.split_once('=')).filter(|(name, _)| told_us(name))
}

fn first(name: &str) -> Option<String> {
    let all = std::env::var("KALIW_ENV").ok()?;
    began_with(&all).find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, value)| value.to_owned())
}

/// Entering a server ends the game: it is asked for twice, within this time.
const ARMED_FOR: Duration = Duration::from_secs(6);
const LOOK: &str = "online:look";
const REFRESH: &str = "online:refresh";
const SERVER: &str = "online:server:";
const FIELD: &str = "online:field:";

#[derive(Default)]
pub(super) struct Online {
    /// A folder of mods has VI:MP's client. Without it everything here is locked.
    found: bool,
    ini: Option<PathBuf>,
    /// What stood in `ini` when it was read last.
    text: String,
    /// The client is Kaliw's own build, with switches for what it draws.
    hud: bool,
    link: client::Link,
    /// The servers were asked for since the menu was opened.
    asked: bool,
    servers: Vec<Server>,
    seen: u64,
    armed: Option<(String, Instant)>,
}

impl Online {
    pub(super) fn open() -> Online {
        let mut online = Online::default();
        online.look(client::installed());
        online
    }

    /// Everything is there for the client at `asi`, or locked without one.
    fn look(&mut self, asi: Option<PathBuf>) {
        self.found = asi.is_some();
        self.hud = asi.as_deref().is_some_and(client::has_hud_switches);
        self.ini = asi.map(|p| p.with_file_name("vimp.ini")).filter(|p| p.is_file());
        self.armed = None;
        self.reload();
    }

    fn reload(&mut self) {
        self.text = self.ini.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    }

    /// The player is at the page of the servers: the list is asked for, once.
    pub(super) fn seen(&mut self) {
        if self.found && !std::mem::replace(&mut self.asked, true) {
            self.link.refresh(&self.text);
        }
    }

    /// Something of it has changed by itself since the last question.
    pub(super) fn changed(&mut self, now: Instant) -> bool {
        let over = self.armed.as_ref().is_some_and(|(_, at)| now.saturating_duration_since(*at) >= ARMED_FOR);
        if over {
            self.armed = None;
        }
        let made = self.link.generation();
        if made == self.seen {
            return over;
        }
        self.seen = made;
        if let Some(list) = self.link.take().filter(|_| self.found) {
            self.servers = list;
        }
        true
    }

    /// What the worker does, or why it could not, and whether that is a problem.
    pub(super) fn says(&self) -> Option<(String, bool)> {
        self.link.status().map(|said| (said.text, said.problem))
    }

    pub(super) fn leaves(&self) -> Vec<Leaf> {
        if !self.found {
            let folders = client::folders().join(" \u{b7} ");
            let about = format!("O modo online est\u{e1} bloqueado: o vimp.asi n\u{e3}o est\u{e1} na pasta mods. Instale o VI:MP nela e procure de novo. Pastas verificadas: {folders}");
            let locked = Item { key: LOOK, label: "VI:MP N\u{c3}O ENCONTRADO", about, when: None, is: Is::Press("procurar".into()) };
            return vec![Leaf { name: "Online", items: vec![locked] }];
        }
        let mut all = vec![Leaf { name: "Online", items: self.servers() }];
        if self.ini.is_some() {
            all.push(Leaf { name: "VI:MP", items: fields::HUD.iter().chain(fields::SETTINGS).map(|f| self.item(f)).collect() });
        }
        all
    }

    fn servers(&self) -> Vec<Item> {
        let about = if self.link.launcher_missing() {
            "O mod est\u{e1} na pasta mods, mas o vimp.exe, que lista os servidores, n\u{e3}o foi encontrado. Instale o VI:MP e atualize."
        } else {
            "L\u{ea} de novo os servidores salvos e a lista p\u{fa}blica do VI:MP."
        };
        let busy = if self.link.loading() { "buscando\u{2026}" } else { "atualizar" };
        let mut items = vec![Item { key: REFRESH, label: "Lista de servidores", about: about.into(), when: None, is: Is::Press(busy.into()) }];
        items.extend(self.servers.iter().map(|s| {
            let armed = self.armed.as_ref().is_some_and(|(addr, _)| *addr == s.addr);
            let value = match s.state() {
                Some(state) => state.to_owned(),
                None if armed => "Enter de novo para entrar".into(),
                None => format!("{}/{} \u{b7} {} ms", s.players, s.max, s.ping),
            };
            let about = if let Some(why) = s.blocked() {
                format!("{} {why}", s.addr)
            } else {
                let other = if s.same { "" } else { " Este servidor usa outra vers\u{e3}o do VI:MP e pode recusar a entrada." };
                format!("{} Entrar fecha esta partida e reabre o jogo no servidor.{other}", s.addr)
            };
            Item { key: kept(&format!("{SERVER}{}", s.addr)), label: kept(s.title()), about, when: None, is: Is::Press(value) }
        }));
        items
    }

    fn item(&self, f: &'static Field) -> Item {
        let key = kept(&format!("{FIELD}{}", f.key));
        let when = Some(if f.restart { "Vale ao reiniciar o jogo." } else { "Vale em um segundo." });
        if f.own_hud && !self.hud {
            let about = format!("{} O VI:MP instalado \u{e9} o oficial, que n\u{e3}o oferece este controle.", f.about);
            return Item { key, label: f.label, about, when: None, is: Is::Press("requer o HUD Kaliw".into()) };
        }
        let mut of: Vec<String> = f.choices().iter().map(|(_, name)| (*name).to_owned()).collect();
        let at = f.index(&self.text).unwrap_or_else(|| {
            // (Written by hand: it stays until another is chosen.)
            of.push(f.shown(&self.text));
            of.len() - 1
        });
        let about = format!("{} Padr\u{e3}o: {}.", f.about, f.choices()[f.default_index()].1);
        Item { key, label: f.label, about, when, is: Is::One { of, at } }
    }

    pub(super) fn set(&mut self, key: &str, to: usize) -> Option<Result<String, String>> {
        let key = key.strip_prefix(FIELD)?;
        let field = fields::HUD.iter().chain(fields::SETTINGS).find(|f| f.key == key)?;
        Some(self.write(field, to))
    }

    fn write(&mut self, field: &Field, to: usize) -> Result<String, String> {
        // (Another program may have written the file meanwhile.)
        self.reload();
        let Some(&(new, _)) = field.choices().get(to).filter(|_| field.index(&self.text) != Some(to)) else { return Ok(String::new()) };
        let same = |f: &&Field| f.is_key() && f.key != field.key && f.current(&self.text).eq_ignore_ascii_case(new);
        if field.is_key() && let Some(other) = fields::SETTINGS.iter().find(same) {
            return Err(format!("Tecla j\u{e1} usada em \"{}\".", other.label));
        }
        let path = self.ini.as_ref().ok_or("O VI:MP n\u{e3}o est\u{e1} instalado.")?;
        let result = modify(path, field.key, value(&self.text, field.key), Some(new));
        self.reload();
        result?;
        Ok(if field.restart { "Salvo. Reinicie o jogo para aplicar.".into() } else { "Salvo.".into() })
    }

    pub(super) fn told(&mut self, key: &str, now: Instant) -> Option<Result<String, String>> {
        if key == LOOK {
            self.look(client::installed());
            return Some(if self.found { Ok("VI:MP encontrado. Reinicie o jogo se ele foi instalado agora.".into()) } else { Err("O vimp.asi ainda n\u{e3}o est\u{e1} na pasta mods.".into()) });
        }
        if key == REFRESH {
            self.armed = None;
            self.reload();
            self.link.refresh(&self.text);
            return Some(Ok(String::new()));
        }
        if key.starts_with(FIELD) {
            return Some(Err("Instale o HUD Kaliw do VI:MP para usar esta op\u{e7}\u{e3}o.".into()));
        }
        Some(self.enter(key.strip_prefix(SERVER)?, now))
    }

    fn enter(&mut self, addr: &str, now: Instant) -> Result<String, String> {
        let server = self.servers.iter().find(|s| s.addr == addr).ok_or("O servidor n\u{e3}o est\u{e1} mais na lista.")?;
        if self.link.joining() {
            return Ok(String::new());
        }
        if let Some(why) = server.blocked() {
            return Err(why.into());
        }
        let again = self.armed.take().is_some_and(|(armed, at)| armed == addr && now.saturating_duration_since(at) < ARMED_FOR);
        if !again {
            self.armed = Some((addr.to_owned(), now));
            return Ok("Confirme para fechar o jogo e entrar neste servidor.".into());
        }
        self.link.clear_error();
        self.link.join(addr, &self.text);
        Ok(String::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(name: &str, ini: &str, asi: &str) -> (PathBuf, Online) {
        let dir = std::env::temp_dir().join(format!("pc-online-{name}-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("vimp.ini"), ini).unwrap();
        std::fs::write(dir.join("vimp.asi"), asi).unwrap();
        let mut online = Online::default();
        online.look(Some(dir.join("vimp.asi")));
        online.servers = servers::parse(servers::SAMPLE);
        (dir, online)
    }

    #[test]
    fn it_is_locked_until_the_client_is_there() {
        let mut online = Online::default();
        online.look(None);
        online.seen();
        let leaves = online.leaves();
        assert_eq!((leaves.len(), leaves[0].items.len()), (1, 1));
        assert_eq!(leaves[0].items[0].label, "VI:MP N\u{c3}O ENCONTRADO");
        assert!(!online.link.loading() && online.told(&format!("{SERVER}203.0.113.2:7788"), Instant::now()).unwrap().is_err());
    }

    #[test]
    fn a_server_is_entered_after_the_second_yes_only() {
        let (dir, mut online) = with("servers", "[vimp]\n", "hud_badge hud_players");
        let now = Instant::now();
        let big = format!("{SERVER}203.0.113.2:7788");
        assert!(online.leaves()[0].items.iter().any(|i| i.key == big && i.label == "Big one"));
        assert!(online.told(&big, now).unwrap().is_ok() && online.armed.is_some());
        assert!(!online.changed(now) && online.changed(now + ARMED_FOR) && online.armed.is_none());
        assert!(online.told(&big, now).unwrap().is_ok());
        assert!(online.told(&format!("{SERVER}203.0.113.3:7788"), now).unwrap().is_err(), "it asks for a password");
        assert!(!online.link.joining());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_setting_changes_its_own_line() {
        let (dir, mut online) = with("fields", "; VI:MP\r\n[vimp]\r\nname=Alex\r\ntag_range=150 ; metres\r\nmenu_key=F1\r\n", "official");
        let now = Instant::now();
        assert!(online.set(&format!("{FIELD}tag_range"), 0).unwrap().is_ok());
        let there = || std::fs::read_to_string(dir.join("vimp.ini")).unwrap();
        assert_eq!(there(), "; VI:MP\r\n[vimp]\r\nname=Alex\r\ntag_range=0 ; metres\r\nmenu_key=F1\r\n");
        let players = fields::SETTINGS.iter().find(|f| f.key == "players_key").unwrap();
        let f1 = players.choices().iter().position(|c| c.0 == "F1").unwrap();
        assert!(online.set(&format!("{FIELD}players_key"), f1).unwrap().is_err(), "another has that key");
        // The official client has no switches for what it draws.
        let badge = online.item(&fields::HUD[0]);
        assert!(matches!(badge.is, Is::Press(_)) && online.told(badge.key, now).unwrap().is_err());
        assert!(online.set("resolution", 0).is_none() && online.told("resolution", now).is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn another_start_gets_what_the_player_started_kaliw_with() {
        let all: Vec<_> = began_with("LARP_RESOLUTION=3440x1440\nPATH=x\nLARP_MODS_DIR=C:\\a=b\nnothing\n").collect();
        assert_eq!(all, [("LARP_RESOLUTION", "3440x1440"), ("LARP_MODS_DIR", "C:\\a=b")]);
        assert!(told_us("KALIW_EXE") && told_us("Vodka_Native_Root") && !told_us("VIMP_SERVER"));
    }
}
