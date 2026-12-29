//! What `vimp servers --public --tsv` prints: one server a line, its fields
//! split by tabs (group, label, address, online, name, players, most players,
//! ping, same version, password, official).

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Server {
    saved: bool,
    label: String,
    pub addr: String,
    pub online: bool,
    name: String,
    pub players: u32,
    pub max: u32,
    pub ping: u32,
    pub same: bool,
    pub locked: bool,
    official: bool,
    /// The player is on it now.
    pub here: bool,
}

impl Server {
    /// The server's own name once it answered, else the one it is listed under.
    pub(super) fn title(&self) -> &str {
        [(self.online, &self.name), (true, &self.label)]
            .into_iter()
            .find(|(usable, name)| *usable && !name.is_empty())
            .map_or(&self.addr, |(_, name)| name)
    }

    /// Shown in place of the join button. (One the game can leave as it is has a button too: `online.rs`.)
    pub(super) fn state(&self) -> Option<&'static str> {
        if self.here {
            Some("Conectado")
        } else if !self.online {
            Some("Offline")
        } else if self.locked {
            Some("Com senha")
        } else {
            None
        }
    }

    pub(super) fn blocked(&self) -> Option<&'static str> {
        if self.here {
            Some("Você já está neste servidor.")
        } else if !self.online {
            Some("O servidor não respondeu. Atualize a lista e tente novamente.")
        } else if self.locked {
            Some("Este servidor pede senha. Entre nele pela janela do VI:MP.")
        } else {
            None
        }
    }

    fn ours(&self) -> bool {
        self.title().to_ascii_lowercase().contains("kaliw")
    }
}

/// Lines that are not a server are skipped. A public entry that is also saved
/// is listed once.
pub(super) fn parse(text: &str) -> Vec<Server> {
    let mut out: Vec<Server> = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let at = |i: usize| f.get(i).copied().unwrap_or_default().trim();
        if !matches!(at(0), "saved" | "public") || !plain_address(at(2)) || out.iter().any(|s| s.addr.eq_ignore_ascii_case(at(2))) {
            continue;
        }
        // The name comes from a stranger's server.
        let clean = |s: &str| s.chars().filter(|c| !c.is_control()).take(80).collect::<String>();
        let number = |i: usize| at(i).parse().unwrap_or_default();
        out.push(Server {
            saved: at(0) == "saved",
            label: clean(at(1)),
            addr: at(2).into(),
            online: at(3) == "1",
            name: clean(at(4)),
            players: number(5),
            max: number(6),
            ping: number(7),
            same: at(8) == "1",
            locked: at(9) == "1",
            official: at(10) == "1",
            here: false,
        });
    }
    // Kaliw's own first, then saved ones as saved, then the public list:
    // official, those that answer, the fullest.
    out.sort_by_key(|s| {
        let public = !s.saved;
        (!s.ours(), public, public && !s.official, public && !s.online, if public { u32::MAX - s.players } else { 0 })
    });
    out
}

/// A host name or address with a port, so nothing read from the public list
/// can be taken for an option by `vimp.exe`.
fn plain_address(addr: &str) -> bool {
    !addr.is_empty()
        && !addr.starts_with('-')
        && addr.len() <= 255
        && addr.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '[' | ']'))
}

#[cfg(test)]
pub(super) const SAMPLE: &str = "\
VI:MP servers\n\
saved\tMine\t203.0.113.1:7757\t0\t\t0\t0\t0\t0\t0\t0\r\n\
public\tBig\t203.0.113.2:7788\t1\tBig one\t40\t64\t80\t1\t0\t0\r\n\
public\tFew\t203.0.113.3:7788\t1\tFew\t2\t64\t20\t1\t1\t0\r\n\
public\tTest\t203.0.113.4:7788\t1\tOfficial\t1\t64\t20\t0\t0\t1\r\n\
public\tMine\t203.0.113.1:7757\t1\tAgain\t9\t9\t9\t1\t0\t0\r\n\
public\tOption\t--help\t1\tOption\t9\t9\t9\t1\t0\t0\r\n\
public\tFork\tplay.example.org:7757\t1\tKaliw\u{7} RP\t3\t32\t41\t1\t0\t0\r\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_is_read_cleaned_and_ordered() {
        let list = parse(SAMPLE);
        let titles: Vec<_> = list.iter().map(Server::title).collect();
        assert_eq!(titles, ["Kaliw RP", "Mine", "Official", "Big one", "Few"]);
        assert_eq!((list[0].players, list[0].max, list[0].ping), (3, 32, 41));
        assert!(!list[2].same && list[4].locked);
        assert_eq!(list[1].state(), Some("Offline"));
        assert_eq!(list[4].state(), Some("Com senha"));
    }

    #[test]
    fn only_plain_addresses_are_accepted() {
        for good in ["203.0.113.1:7757", "play.example.org:7757", "[2001:db8::1]:7757", "localhost"] {
            assert!(plain_address(good), "{good}");
        }
        for bad in ["", "--larp", "a b", "a\"b", "a&b"] {
            assert!(!plain_address(bad), "{bad}");
        }
    }
}
