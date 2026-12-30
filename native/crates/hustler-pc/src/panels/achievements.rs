// Kaliw, 2026-12-30: GPL-3.0-or-later.
//! "Conquistas" in the advanced settings: what the player achieved and what is left, the game's own list for the 100 %, and how a new achievement is
//! said ([`crate::achievements`]). What is on it is that of SumoNoir's Achievements (MIT), in the look of this menu.
use std::collections::HashMap;
use std::time::{Duration, Instant};

use larp_overlay::settings::{Control, Info, Row, Setting};

use super::menu::Action;
use crate::achievements::{self, Choices, Named, PLACES, completion, progress::Progress};
use completion::Goal;

pub(super) const TAB: &str = "CONQUISTAS";
/// How often it looks at what there is.
const LOOKS: Duration = Duration::from_secs(1);
/// The steps of the volume, in percent.
const STEP: u8 = 10;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Choice {
    Sound,
    Volume,
    Place,
}

enum Line {
    Heading { title: String, note: Option<String>, major: bool },
    Choice(Choice),
    One(&'static Named),
    Goal(Goal),
}

pub(super) struct Panel {
    kept: bool,
    choices: Choices,
    progress: Progress,
    /// The game's own figures, once they were read, and how much of the game is done.
    live: HashMap<u32, f32>,
    whole: Option<f32>,
    lines: Vec<Line>,
    pub(super) selected: usize,
    looked: Option<Instant>,
}

impl Panel {
    pub(super) fn open() -> Panel {
        #[cfg(windows)]
        crate::achievements::stats::live::request(&completion::QUALIFIERS);
        Panel::of(achievements::kept_here(), achievements::progress(), achievements::choices(), achievements::in_newest_save())
    }

    fn of(kept: bool, progress: Progress, choices: Choices, whole: Option<f32>) -> Panel {
        let mut panel = Panel { kept, choices, progress, live: HashMap::new(), whole, lines: Vec::new(), selected: 1, looked: None };
        panel.list();
        panel
    }

    fn list(&mut self) {
        let heading = |title: &str, note: Option<String>, major| Line::Heading { title: title.into(), note, major };
        let (done, left): (Vec<_>, Vec<_>) = achievements::all().iter().partition(|one| self.progress.get(one.id).unlocked());
        let (got, of) = (done.len(), achievements::all().len());
        let mut lines = Vec::new();
        if self.kept {
            lines.push(heading("AVISO DE CONQUISTA NOVA", None, false));
            lines.extend([Choice::Sound, Choice::Volume, Choice::Place].map(Line::Choice));
        } else {
            lines.push(heading("CONQUISTAS DESLIGADAS", Some("O jogo não está guardando as conquistas nesta sessão.".into()), false));
        }
        for (title, ones, count) in [("FALTAM", left, of - got), ("DESBLOQUEADAS", done, got)] {
            if !ones.is_empty() {
                lines.push(heading(&format!("{title}: {count} DE {of}"), None, true));
                lines.extend(ones.into_iter().map(Line::One));
            }
        }
        let goals = completion::list(&self.progress, &self.live);
        for (group, title) in (0..).zip(completion::GROUPS) {
            let whole = self.whole.filter(|_| group == 0).map(|percent| format!("Jogo concluído: {}%", format!("{percent:.1}").replace('.', ",")));
            lines.push(heading(&format!("100%: {}", title.to_uppercase()), whole, group == 0));
            lines.extend(goals.iter().filter(|goal| goal.group == group).cloned().map(Line::Goal));
        }
        self.lines = lines;
        if matches!(self.lines.get(self.selected), None | Some(Line::Heading { .. })) {
            self.selected = self.lines.iter().position(|line| !matches!(line, Line::Heading { .. })).unwrap_or(0);
        }
    }

    pub(super) fn count(&self) -> usize {
        self.lines.len()
    }

    /// Looks at what there is now, while it is shown.
    pub(super) fn poll(&mut self, now: Instant) {
        if self.looked.is_some_and(|last| now.saturating_duration_since(last) < LOOKS) {
            return;
        }
        self.looked = Some(now);
        let progress = achievements::progress();
        let mut changed = progress != self.progress && self.kept;
        if changed {
            self.progress = progress;
        }
        #[cfg(windows)]
        if let Some(read) = crate::achievements::stats::live::take().filter(|read| !read.shares.is_empty()) {
            // (The row without a name is the whole. The newest save need not be the one that is played.)
            self.whole = read.shares.get(&0).copied().or(self.whole);
            self.live = read.shares;
            changed = true;
        }
        if changed {
            self.list();
        }
    }

    pub(super) fn action(&mut self, action: Action) -> Result<Option<&'static str>, String> {
        if let Action::ModRow(row) = action {
            let count = self.count();
            // (A heading is passed on the way.)
            let back = (row + 1) % count.max(1) == self.selected;
            let next = |row: usize| (row + if back { count - 1 } else { 1 }) % count;
            let mut at = row;
            for _ in 0..count {
                match self.lines.get(at) {
                    Some(Line::Heading { .. }) => at = next(at),
                    Some(_) => {
                        self.selected = at;
                        break;
                    }
                    None => break,
                }
            }
            return Ok(None);
        }
        let Some(&Line::Choice(choice)) = self.lines.get(self.selected) else { return Ok(None) };
        let usual = Choices::default();
        let steps = usize::from(100 / STEP);
        let now = &self.choices;
        let mut new = now.clone();
        match (choice, action) {
            (Choice::Sound, Action::Reset) => new.sound = usual.sound,
            (Choice::Volume, Action::Reset) => new.volume = usual.volume,
            (Choice::Place, Action::Reset) => new.place = usual.place,
            (Choice::Sound, Action::Press) => new.sound = !now.sound,
            (Choice::Sound, Action::Step(by)) => new.sound = by > 0,
            (Choice::Sound, Action::PickChoice(at)) => new.sound = at == 1,
            (Choice::Volume, Action::Step(by)) => new.volume = (i32::from(now.volume / STEP * STEP) + by * i32::from(STEP)).clamp(0, 100) as u8,
            (Choice::Volume, Action::Fraction(at)) => new.volume = (at.clamp(0.0, 1.0) * steps as f32).round() as u8 * STEP,
            (Choice::Place, Action::Press) => new.place = (now.place + 1) % PLACES.len(),
            (Choice::Place, Action::Step(by)) => new.place = now.place.saturating_add_signed(by as isize).min(PLACES.len() - 1),
            (Choice::Place, Action::PickChoice(at)) if at < PLACES.len() => new.place = at,
            _ => return Ok(None),
        }
        if new == *now {
            return Ok(None);
        }
        match choice {
            Choice::Sound => achievements::choose("sound", if new.sound { "on" } else { "off" })?,
            Choice::Volume => achievements::choose("volume", &new.volume.to_string())?,
            Choice::Place => achievements::choose("place", PLACES[new.place].0)?,
        }
        self.choices = new;
        if choice != Choice::Place {
            achievements::ring(&self.choices);
        }
        Ok(Some("Salvo."))
    }

    pub(super) fn content(&self) -> (Vec<Row>, Info) {
        (self.lines.iter().map(|line| self.row(line)).collect(), self.lines.get(self.selected).map(|line| self.info(line)).unwrap_or_default())
    }

    fn row(&self, line: &Line) -> Row {
        let setting = |label: &str, control, changed| Row::Setting(Setting { label: label.into(), control, changed, tag: None });
        let usual = Choices::default();
        match line {
            Line::Heading { title, note, major } => Row::Heading { title: title.clone(), note: note.clone(), major: *major },
            Line::Choice(Choice::Sound) => setting("Som", Control::Switch(self.choices.sound), self.choices.sound != usual.sound),
            Line::Choice(Choice::Volume) => {
                let volume = self.choices.volume;
                setting("Volume do som", Control::Slider { value: format!("{volume}%"), fraction: f32::from(volume) / 100.0 }, volume != usual.volume)
            }
            Line::Choice(Choice::Place) => {
                let index = self.choices.place;
                setting("Lugar na tela", Control::Stepper { value: PLACES[index].1.into(), index, count: PLACES.len() }, index != usual.place)
            }
            Line::One(one) => setting(one.name, Control::Fixed(self.stands(one.id)), false),
            Line::Goal(goal) => setting(goal.name, Control::Fixed(so_far(goal)), false),
        }
    }

    /// How far an achievement is, in few words.
    fn stands(&self, id: u32) -> String {
        let entry = self.progress.get(id);
        match (entry.unlocked(), completion::count(id, entry.pct), entry.pct) {
            (true, ..) => "desbloqueada".into(),
            (_, Some((have, need, money)), _) => format!("{} / {}", completion::number(have, money), completion::number(need, money)),
            (_, _, 0) => "bloqueada".into(),
            (.., percent) => format!("{percent}%"),
        }
    }

    fn info(&self, line: &Line) -> Info {
        let info = |title: &str, about: &str| Info { title: title.into(), about: about.into(), ..Info::default() };
        let usual = Choices::default();
        match line {
            Line::Heading { .. } => Info::default(),
            Line::Choice(Choice::Sound) => Info {
                options: vec![("desativado".into(), !self.choices.sound), ("ativado".into(), self.choices.sound)],
                reset: self.choices.sound != usual.sound,
                ..info("Som", "Toca um som quando você desbloqueia uma conquista.")
            },
            Line::Choice(Choice::Volume) => {
                Info { reset: self.choices.volume != usual.volume, ..info("Volume do som", "O volume do som da conquista. Ele toca uma vez a cada mudança.") }
            }
            Line::Choice(Choice::Place) => Info {
                options: PLACES.iter().enumerate().map(|(i, place)| (place.1.to_owned(), i == self.choices.place)).collect(),
                reset: self.choices.place != usual.place,
                ..info("Lugar na tela", "Onde o aviso da conquista aparece durante o jogo.")
            },
            Line::One(one) => {
                let entry = self.progress.get(one.id);
                let when = Some(entry.unlocked_at).filter(|_| entry.unlocked()).and_then(achievements::when);
                let notice = when.map_or_else(|| format!("Situação: {}", self.stands(one.id)), |when| format!("Desbloqueada em {when}"));
                Info { notice: Some(notice), ..info(one.name, one.about) }
            }
            Line::Goal(goal) => {
                let (about, note) = match goal.have {
                    None => ("O jogo ainda não informou esta contagem. Ela aparece depois que uma história é carregada.", None),
                    Some(_) if goal.at_least => ("Conta para os 100% do jogo.", Some("Pode haver mais: a conquista só conta até a própria meta.")),
                    Some(_) => ("Conta para os 100% do jogo.", None),
                };
                Info {
                    notice: Some(format!("Progresso: {} (vale {}% do jogo)", so_far(goal), goal.weight.to_string().replace('.', ","))),
                    footnote: note.map(str::to_owned),
                    ..info(goal.name, about)
                }
            }
        }
    }
}

fn so_far(goal: &Goal) -> String {
    let number = |n| completion::number(n, goal.money);
    match goal.have {
        Some(have) => format!("{}{} / {}", number(have), if goal.at_least { "+" } else { "" }, number(goal.need)),
        None => format!("? / {}", number(goal.need)),
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A page as a player has it who is some way into the game.
    pub(in super::super) fn sample() -> Panel {
        let mut progress = Progress::new();
        for (id, percent) in [(1, 100), (2, 100), (14, 36), (34, 41), (52, 18), (1000, 100)] {
            progress.apply(id, percent, 1_797_168_769);
        }
        Panel::of(true, progress, Choices::default(), Some(23.46))
    }

    fn titles(panel: &Panel) -> Vec<String> {
        let title = |line: &Line| if let Line::Heading { title, .. } = line { Some(title.clone()) } else { None };
        panel.lines.iter().filter_map(title).collect()
    }

    #[test]
    fn what_is_left_comes_before_what_is_done() {
        let panel = sample();
        assert_eq!(titles(&panel)[..3], ["AVISO DE CONQUISTA NOVA", "FALTAM: 52 DE 54", "DESBLOQUEADAS: 2 DE 54"]);
        assert_eq!(panel.count(), 6 + 3 + 54 + 35);
        assert_eq!([1, 14, 20, 52].map(|id| panel.stands(id)), ["desbloqueada", "90 / 250", "bloqueada", "US$ 18.000 / US$ 100.000"]);
        let mut all = Progress::new();
        achievements::all().iter().for_each(|one| _ = all.apply(one.id, 100, 9));
        assert_eq!(titles(&Panel::of(true, all, Choices::default(), None))[1], "DESBLOQUEADAS: 54 DE 54");
    }

    #[test]
    fn the_way_goes_past_headings_in_both_directions() {
        let mut panel = sample();
        assert_eq!(panel.selected, 1);
        panel.action(Action::ModRow(0)).unwrap();
        assert_eq!(panel.selected, panel.count() - 1, "from the first row back to the last");
        panel.action(Action::ModRow(0)).unwrap();
        assert_eq!(panel.selected, 1);
        panel.action(Action::ModRow(4)).unwrap();
        assert_eq!(panel.selected, 5);
        panel.action(Action::ModRow(4)).unwrap();
        assert_eq!(panel.selected, 3);
    }
}
