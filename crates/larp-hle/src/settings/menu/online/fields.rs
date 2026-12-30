//! The rows of the HUD and settings tabs, each one a key of `vimp.ini`.
//! Values, names and defaults are those VI:MP itself reads and writes.
use super::value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Switch,
    List,
    Key,
}

pub(super) struct Field {
    pub key: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    pub kind: Kind,
    /// What the file says, and what the player reads.
    choices: &'static [(&'static str, &'static str)],
    default: &'static str,
    /// Read by the client only when the game starts.
    pub restart: bool,
    /// Only our build of the client reads it.
    pub own_hud: bool,
    /// An option of the game's own, in its settings file and in the advanced settings too.
    pub of_game: bool,
}

const OFF_ON: &[(&str, &str)] = &[("0", "Desativado"), ("1", "Ativado")];

const fn switch(key: &'static str, label: &'static str, about: &'static str) -> Field {
    Field { key, label, about, kind: Kind::Switch, choices: OFF_ON, default: "1", restart: false, own_hud: false, of_game: false }
}

const fn list(
    key: &'static str, label: &'static str, about: &'static str, default: &'static str,
    choices: &'static [(&'static str, &'static str)],
) -> Field {
    Field { key, label, about, kind: Kind::List, choices, default, restart: false, own_hud: false, of_game: false }
}

const fn key(
    key: &'static str, label: &'static str, about: &'static str, default: &'static str,
    choices: &'static [(&'static str, &'static str)],
) -> Field {
    Field { key, label, about, kind: Kind::Key, choices, default, restart: false, own_hud: false, of_game: false }
}

const fn corner(
    key: &'static str, label: &'static str, about: &'static str, default: &'static str,
    choices: &'static [(&'static str, &'static str)],
) -> Field {
    Field { of_game: true, ..list(key, label, about, default, choices) }
}

const CORNERS: &[(&str, &str)] = &[
    ("top left", "Superior esquerdo"), ("top right", "Superior direito"),
    ("bottom left", "Inferior esquerdo"), ("bottom right", "Inferior direito"),
];

pub(super) const HUD: &[Field] = &[
    Field {
        own_hud: true,
        ..switch("hud_badge", "Painel do servidor", "O nome do servidor e o ping. Aparece por alguns segundos ao apertar a seta para baixo, junto com o minimapa e a vida.")
    },
    corner("server_corner", "Canto do painel do servidor", "Em qual canto da tela o painel do servidor aparece, com o nível e os eventos. No mesmo canto que outro painel, um fica abaixo do outro.", "top left", CORNERS),
    Field {
        own_hud: true,
        ..switch("hud_players", "Lista de jogadores", "Aparece por alguns segundos ao apertar a seta para baixo, junto com o minimapa e a vida. A tecla da lista a mantém na tela até ser apertada de novo.")
    },
    corner("players_corner", "Canto da lista de jogadores", "Em qual canto da tela a lista de jogadores aparece. No mesmo canto que outro painel, um fica abaixo do outro.", "top right", CORNERS),
    corner("panel_side", "Canto do painel de FPS", "Em qual canto da tela o painel de FPS aparece. É a mesma opção das Configurações Avançadas.", "right",
        &[("left", "Superior esquerdo"), ("right", "Superior direito"), ("bottom left", "Inferior esquerdo"), ("bottom right", "Inferior direito")]),
    list("tag_range", "Nomes sobre os jogadores", "Até que distância o nome aparece sobre cada jogador. Desativado oculta todos os nomes.", "150",
        &[("0", "Desativado"), ("50", "50 m"), ("100", "100 m"), ("150", "150 m"), ("250", "250 m"), ("500", "500 m")]),
    list("ui_scale", "Tamanho da interface", "Aumenta ou diminui tudo o que o VI:MP desenha na tela.", "1",
        &[("0.75", "75%"), ("0.9", "90%"), ("1", "100%"), ("1.1", "110%"), ("1.25", "125%"), ("1.5", "150%")]),
    list("chat_lines", "Linhas do chat", "Quantas mensagens ficam visíveis enquanto você não está digitando.", "7",
        &[("3", "3"), ("5", "5"), ("7", "7"), ("10", "10"), ("15", "15")]),
    list("chat_lines_typing", "Linhas do chat ao digitar", "Quantas mensagens ficam visíveis com o chat aberto.", "12",
        &[("8", "8"), ("12", "12"), ("16", "16"), ("20", "20"), ("30", "30")]),
    Field {
        restart: true,
        ..switch("pause_hide_hud", "Ocultar HUD no menu de pausa", "Esconde o painel do servidor, o chat, a lista e os nomes enquanto o menu de pausa está aberto.")
    },
];

pub(super) const SETTINGS: &[Field] = &[
    switch("voice", "Chat de voz", "Desativado, você não ouve nem é ouvido. Depende de o servidor oferecer voz."),
    list("voice_mode", "Modo de voz", "Apertar para falar usa a tecla escolhida abaixo. Microfone aberto transmite quando você fala. Somente ouvir nunca abre o microfone.", "ptt",
        &[("ptt", "Apertar para falar"), ("open", "Microfone aberto"), ("listen", "Somente ouvir")]),
    list("voice_volume", "Volume das vozes", "O volume dos outros jogadores.", "1",
        &[("0", "0%"), ("0.25", "25%"), ("0.5", "50%"), ("0.75", "75%"), ("1", "100%"), ("1.25", "125%"), ("1.5", "150%"), ("2", "200%")]),
    list("mic_gain", "Ganho do microfone", "O volume da sua voz para os outros jogadores.", "1",
        &[("0.5", "50%"), ("0.75", "75%"), ("1", "100%"), ("1.5", "150%"), ("2", "200%"), ("3", "300%")]),
    key("voice_key", "Tecla para falar", "Segure para falar no modo Apertar para falar.", "N",
        &[("N", "N"), ("CAPSLOCK", "Caps Lock"), ("LALT", "Alt esquerdo"), ("B", "B"), ("Z", "Z")]),
    key("chat_key", "Tecla do chat", "Abre o chat de texto.", "Enter",
        &[("Enter", "Enter"), ("T", "T"), ("Y", "Y"), ("U", "U")]),
    key("players_key", "Tecla da lista de jogadores", "Mostra ou oculta a lista de jogadores durante a partida.", "F3",
        &[("F3", "F3"), ("F1", "F1"), ("F12", "F12"), ("P", "P")]),
    switch("disable_phone", "Desativar o celular do jogo", "Impede que o celular do modo história abra durante a partida online."),
    switch("world_sync", "Hora e clima do servidor", "Usa a mesma hora e o mesmo clima para todos os jogadores do servidor."),
];

impl Field {
    pub(super) fn choices(&self) -> &'static [(&'static str, &'static str)] {
        self.choices
    }

    pub(super) fn is_key(&self) -> bool {
        self.kind == Kind::Key
    }

    pub(super) fn default_index(&self) -> usize {
        self.choices.iter().position(|c| c.0 == self.default).unwrap_or_default()
    }

    /// The file's value, or the default for a missing or empty one.
    pub(super) fn current<'a>(&self, text: &'a str) -> &'a str
    where
        'static: 'a,
    {
        value(text, self.key).filter(|v| !v.is_empty()).unwrap_or(self.default)
    }

    /// The choice the file has. None for a value written by hand that is not
    /// one of ours: it is shown as it is.
    pub(super) fn index(&self, text: &str) -> Option<usize> {
        let now = self.current(text);
        // Any number but 0 is on (`disable_phone=2`).
        if self.kind == Kind::Switch {
            return Some(usize::from(now.parse::<f64>().is_ok_and(|v| v != 0.0)));
        }
        self.choices.iter().position(|(v, _)| {
            v.eq_ignore_ascii_case(now)
                || matches!((v.parse::<f64>(), now.parse::<f64>()), (Ok(a), Ok(b)) if (a - b).abs() < 1e-4)
        })
    }

    pub(super) fn shown(&self, text: &str) -> String {
        self.index(text).map_or_else(|| self.current(text).into(), |i| self.choices[i].1.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_default_is_a_choice_and_every_key_is_unique() {
        let all: Vec<_> = HUD.iter().chain(SETTINGS).collect();
        for (i, f) in all.iter().enumerate() {
            assert!(f.choices.iter().any(|c| c.0 == f.default), "{}", f.key);
            assert!(!all[..i].iter().any(|o| o.key == f.key), "{}", f.key);
            assert_eq!(f.index(""), Some(f.default_index()), "{}", f.key);
        }
    }

    #[test]
    fn values_written_by_vimp_or_by_hand_are_shown() {
        let find = |key| HUD.iter().chain(SETTINGS).find(|f| f.key == key).unwrap();
        assert_eq!(find("ui_scale").shown("ui_scale=1.10"), "110%");
        assert_eq!(find("ui_scale").shown("ui_scale=2.5"), "2.5");
        assert_eq!(find("chat_key").shown("chat_key=enter"), "Enter");
        assert_eq!(find("disable_phone").index("disable_phone=2"), Some(1));
        assert_eq!(find("voice").index("voice=0"), Some(0));
    }
}
