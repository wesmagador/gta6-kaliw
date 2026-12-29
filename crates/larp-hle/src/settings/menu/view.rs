//! Constrói a visão do menu e o mapa linha->item em sincronia.

use super::*;
use catalog::Kind;
use change::{Steps, default_value, effective};
use larp_game::settings::{Target as OptionTarget, When};
use larp_overlay::{
    KeyHint,
    settings::{Control, Info, InputPrompt, ResetPrompt, Row, Screen, Setting, Tag},
};

pub(super) fn refresh(s: &mut State, now: Instant, mut dirty: bool) {
    let generation = overlay::advisor::generation();
    if s.menu.sampled.is_none_or(|t| now.duration_since(t) >= Duration::from_millis(500)) {
        let stats = overlay::settings_stats();
        dirty |= stats != s.menu.stats;
        s.menu.stats = stats;
        let frame_gen = larp_gpu::dlssfg::live();
        dirty |= frame_gen != s.menu.frame_gen;
        s.menu.frame_gen = frame_gen;
        s.menu.sampled = Some(now);
    }
    if let Some(panel) = &mut s.menu.online {
        dirty |= panel.poll(now);
    }
    if !dirty && generation == s.menu.limiter_seen {
        return;
    }
    s.menu.limiter_seen = generation;
    let view = build(s);
    if s.menu.shown.as_ref() != Some(&view) {
        overlay::show_settings(view.clone());
        s.menu.shown = Some(view);
    }
}

fn input_prompt() -> InputPrompt {
    use crate::modules::gameinput::{self, LastInput};
    match gameinput::last_input() {
        Some(LastInput::PlayStationPad) => InputPrompt::PlayStation,
        Some(LastInput::Pad) => InputPrompt::Xbox,
        Some(LastInput::KeyboardMouse) => InputPrompt::KeyboardMouse,
        None if gameinput::playstation::connected() => InputPrompt::PlayStation,
        None if gameinput::xinput_connected() => InputPrompt::Xbox,
        None => InputPrompt::KeyboardMouse,
    }
}

fn visible(s: &State, item: Item) -> bool {
    let Item::Option(key) = item else { return true };
    option(s, key).is_some()
        && catalog::relevant(key, &|k| {
            option(s, k).and_then(|opt| effective(s, opt)).unwrap_or_default()
        })
}

pub(super) fn build(s: &mut State) -> SettingsView {
    if let Some(panel) = &mut s.menu.online {
        let (rows, info) = panel.content();
        let mut view = SettingsView {
            from_pause: true,
            screen: Screen::Online,
            version: overlay::version().into(),
            tabs: online::TABS.map(String::from).into(),
            tab: panel.page,
            limiter: None,
            fps: s.menu.stats.0,
            vram: None,
            rows,
            selected: panel.selected(),
            scroll: panel.scroll(),
            info,
            status: s.menu.status.clone().or_else(|| panel.status()),
            hints: hints(false),
            hover: s.menu.hover,
            prompt: input_prompt(),
            ask_reset: None,
        };
        view.scroll = view.scroll.min(view.scroll_most());
        if std::mem::take(&mut s.menu.reveal) && panel.count() != 0 {
            view.scroll = view.scroll_to(view.selected);
        }
        panel.set_scroll(view.scroll);
        return view;
    }
    if let Some(panel) = &mut s.menu.mods {
        let prompt = input_prompt();
        let (rows, info) = panel.content(prompt == InputPrompt::PlayStation);
        let mut view = SettingsView {
            from_pause: true,
            screen: Screen::Mods,
            version: overlay::version().into(),
            tabs: mods::TABS.map(String::from).into(),
            tab: panel.page,
            limiter: None,
            fps: s.menu.stats.0,
            vram: None,
            rows,
            selected: panel.selected,
            scroll: panel.scroll,
            info,
            status: s.menu.status.clone(),
            hints: hints(panel.listening),
            hover: s.menu.hover,
            prompt,
            ask_reset: None,
        };
        view.scroll = view.scroll.min(view.scroll_most());
        if std::mem::take(&mut s.menu.reveal) && panel.count() != 0 {
            view.scroll = view.scroll_to(view.selected);
        }
        panel.scroll = view.scroll;
        return view;
    }
    let page = s.menu.page;
    let mut rows = Vec::new();
    let mut items = Vec::new();
    for group in catalog::groups(Tab::ALL[page]) {
        let mut entries = group.items.iter().copied().filter(|&item| visible(s, item)).peekable();
        if entries.peek().is_none() && !group.major {
            continue;
        }
        if !group.title.is_empty() {
            rows.push(Row::Heading {
                title: group.title.into(),
                note: group.note.map(str::to_owned),
                major: group.major,
            });
            items.push(None);
        }
        for item in entries {
            rows.push(Row::Setting(setting(s, item)));
            items.push(Some(item));
        }
    }

    let selected = s
        .menu
        .selected()
        .and_then(|item| items.iter().position(|&i| i == Some(item)))
        .or_else(|| items.iter().position(Option::is_some))
        .unwrap_or_default();
    let item = items.get(selected).copied().flatten();
    s.menu.positions[page].item = item;
    s.menu.items = items;

    let ask_reset = s.menu.ask_reset.then(|| if s.menu.exit { catalog::exit_prompt() } else { ResetPrompt {
        title: format!("REDEFINIR {}?", Tab::ALL[page].name()),
        body: "Todos os ajustes alterados nesta aba voltarão para os valores padrão. Suas escolhas em outras abas permanecem intactas.".into(),
        yes: "SIM".into(),
        no: "NÃO".into(),
    } });

    let mut view = SettingsView {
        from_pause: s.menu.from_pause,
        screen: Screen::Settings,
        version: overlay::version().into(),
        tabs: Tab::ALL.map(|t| t.name().into()).into(),
        tab: page,
        limiter: overlay::advisor::latest().and_then(|d| d.limiter()),
        fps: s.menu.stats.0,
        vram: s.menu.stats.1.clone(),
        rows,
        selected,
        scroll: s.menu.positions[page].scroll,
        info: item.map(|i| info(s, i)).unwrap_or_default(),
        status: s.menu.status.clone().or_else(|| item.and_then(|i| status(s, i))),
        hints: hints(s.menu.rebind.is_some()),
        hover: s.menu.hover,
        prompt: input_prompt(),
        ask_reset,
    };
    view.scroll = view.scroll.min(view.scroll_most());
    if std::mem::take(&mut s.menu.reveal) && item.is_some() {
        view.scroll = view.scroll_to(selected);
    }
    s.menu.positions[page].scroll = view.scroll;
    view
}

fn hints(listening: bool) -> Vec<KeyHint> {
    let hint = |keys: &[&str], action: &str| KeyHint {
        keys: keys.iter().map(|k| (*k).into()).collect(),
        action: action.into(),
    };
    if listening {
        return vec![hint(&["Esc"], "Cancelar"), hint(&["Delete"], "Limpar"), hint(&["F10"], "Fechar")];
    }
    vec![
        hint(&["↑", "↓"], "Mover"),
        hint(&["←", "→"], "Alterar"),
        hint(&["Q/E"], "Aba"),
        hint(&["Esc"], "Voltar"),
    ]
}

fn value(opt: &Opt, number: Option<f64>) -> String {
    let Some(v) = number else { return "Jogo".into() };
    if let Some(c) = opt.def.choices.iter().find(|c| (c.value - v).abs() < 1e-4) {
        return catalog::choice(opt.def.key, c.text).into_owned();
    }
    if opt.def.target == OptionTarget::PanelScale {
        return format!("{:.0}%", v * 100.0);
    }
    opt.number(v).replace('x', "×")
}

fn shown_value(s: &State, opt: &Opt, number: Option<f64>) -> String {
    if framegen::is_auto(s, opt) {
        framegen::auto_label(&s.menu.frame_gen)
    } else {
        value(opt, number)
    }
}

fn setting(s: &State, item: Item) -> Setting {
    let pending = s.menu.shown_index(item);
    match item {
        Item::Option(key) => {
            let opt = option(s, key).unwrap();
            let def = opt.def;
            let current = effective(s, opt);
            let control = if opt.env.is_some() {
                Control::Fixed(shown_value(s, opt, current))
            } else {
                let steps = Steps::option(s, opt);
                let index = steps.at.unwrap_or_default();
                let count = steps.order.len();
                match catalog::kind(def) {
                    Kind::Fixed => Control::Fixed(value(opt, current)),
                    Kind::Switch => Control::Switch(current.is_some_and(|v| v != 0.0)),
                    Kind::Slider => Control::Slider {
                        value: value(opt, current),
                        fraction: index as f32 / count.saturating_sub(1).max(1) as f32,
                    },
                    Kind::Stepper => Control::Stepper {
                        value: shown_value(s, opt, current),
                        index,
                        count,
                    },
                }
            };
            let saved = pending.or(opt.wanted);
            let tag = if let Some(text) = framegen::report(s, key).tag {
                Some(Tag { text, warn: true })
            } else if opt.env.is_some() && !def.at_launch() {
                Some("Ambiente".into())
            } else if matches!(opt.when(s.live), When::Start(_)) && saved != opt.running {
                Some("Reiniciar".into())
            } else {
                None
            };
            let changed = opt.env.is_none()
                && saved.is_some_and(|i| {
                    default_value(s, opt).is_none_or(|v| (def.choices[i].value - v).abs() >= 1e-4)
                });
            Setting {
                label: catalog::words(key).label.into(),
                control,
                tag,
                changed,
            }
        }
        Item::Control(id) => {
            if let Some((_, value)) = controls::fixed(id) {
                return Setting {
                    label: controls::words(id).0.into(),
                    control: Control::Fixed(value.into()),
                    tag: Some("Ambiente".into()),
                    changed: false,
                };
            }
            let listening = s.menu.rebind.as_ref().is_some_and(|rb| id == Id::Bind(rb.control_idx));
            let control = if id == Id::ResetDefaults && s.menu.armed {
                Control::Button("Pressione novamente".into())
            } else {
                controls::control(id, pending, listening)
            };
            let changed = !controls::is_default(id);
            let tag = controls::waits_for_start(id, pending).then(|| "Reiniciar".into());
            Setting {
                label: controls::words(id).0.into(),
                control,
                tag,
                changed,
            }
        }
    }
}

fn fixed_info(title: &str, about: &str, var: &str) -> Info {
    Info {
        title: title.into(),
        about: format!("{about} A variável de ambiente {var} fixa este valor."),
        apply_note: Some("Definido pelo ambiente.".into()),
        ..Info::default()
    }
}

fn info(s: &State, item: Item) -> Info {
    let report = match item {
        Item::Option(key) => framegen::report(s, key),
        Item::Control(_) => Default::default(),
    };
    let footnote = Some("Padrão: o valor que a camada escolhe (entre parênteses).".to_owned());
    match item {
        Item::Option(key) => {
            let opt = option(s, key).unwrap();
            let words = catalog::words(key);
            if opt.def.at_launch() {
                return Info {
                    title: words.label.into(),
                    about: words.about.into(),
                    apply_note: Some("Passa a valer ao reiniciar o jogo.".into()),
                    ..Info::default()
                };
            }
            if opt.env.is_some() && let Some(var) = opt.def.env {
                let facts = framegen::facts(s, key);
                return Info {
                    notice: report.notice,
                    facts,
                    ..fixed_info(words.label, words.about, var)
                };
            }
            let applies = match opt.when(s.live) {
                When::Now => "Passa a valer imediatamente.",
                When::Reset => "Passa a valer imediatamente (reinicia o quadro uma vez).",
                When::Start(_) => "Passa a valer ao reiniciar o jogo.",
            };
            let mut facts = framegen::facts(s, key);
            let default = if key == framegen::GENERATOR {
                framegen::auto_label(&s.menu.frame_gen)
            } else {
                value(opt, default_value(s, opt))
            };
            let steps = Steps::option(s, opt);
            let options = match catalog::kind(opt.def) {
                Kind::Stepper => steps
                    .order
                    .iter()
                    .enumerate()
                    .map(|(pos, &idx)| {
                        let label = catalog::choice(opt.def.key, opt.def.choices[idx].text).into_owned();
                        (label, steps.at == Some(pos))
                    })
                    .collect(),
                Kind::Switch => {
                    let on = effective(s, opt).is_some_and(|v| v != 0.0);
                    vec![("desativado".into(), !on), ("ativado".into(), on)]
                }
                _ => Vec::new(),
            };
            let reset = s.menu.shown_index(item).or(opt.wanted).is_some();
            let applies_text = report.applies.unwrap_or(applies);
            facts.insert(0, ("Aplica".into(), applies_text.into()));
            facts.push(("Padrão".into(), default.clone()));
            Info {
                title: words.label.into(),
                notice: report.notice,
                about: words.about.into(),
                facts,
                default_label: Some(format!("Padrão (Camada): {default}")),
                options,
                apply_note: Some(applies_text.into()),
                footnote,
                reset,
            }
        }
        Item::Control(id) => {
            let (label, about) = controls::words(id);
            if let Some((var, _)) = controls::fixed(id) {
                return fixed_info(label, about, var);
            }
            if id == Id::ResetDefaults {
                return Info {
                    title: label.into(),
                    about: about.into(),
                    apply_note: Some("Passa a valer imediatamente.".into()),
                    ..Info::default()
                };
            }
            let applies = if controls::next_start(id) {
                "Passa a valer ao reiniciar o jogo."
            } else {
                "Passa a valer imediatamente."
            };
            let default = controls::default_text(id);
            let options = controls::option_names(id)
                .map(|(names, cur)| {
                    let shown = s.menu.shown_index(item).unwrap_or(cur);
                    names
                        .iter()
                        .enumerate()
                        .map(|(i, &n)| (n.to_owned(), i == shown))
                        .collect()
                })
                .unwrap_or_default();
            let reset = s.menu.shown_index(item).is_some() || !controls::is_default(id);
            Info {
                title: label.into(),
                notice: None,
                about: about.into(),
                facts: vec![("Aplica".into(), applies.into()), ("Padrão".into(), default.clone())],
                default_label: (!default.is_empty()).then(|| format!("Padrão: {default}")),
                options,
                apply_note: Some(applies.into()),
                footnote: (!default.is_empty()).then_some(footnote).flatten(),
                reset,
            }
        }
    }
}

fn status(s: &State, item: Item) -> Option<Status> {
    let text = match item {
        Item::Control(_) if s.menu.rebind.is_some() => "Pressione uma tecla ou Mouse1 a Mouse5.".into(),
        Item::Control(_) => controls::active().err()?.to_owned(),
        Item::Option(key) => {
            let opt = option(s, key)?;
            if s.manager.is_none() && opt.def.target.in_block() && !opt.def.at_launch() {
                return Some(Status {
                    text: "Esta build do jogo não permite aplicar esta opção.".into(),
                    problem: true,
                });
            }
            if framegen::report(s, key).blocked && s.menu.frame_gen.running.is_none() {
                return Some(Status {
                    text: "Geração de quadros não está ativa.".into(),
                    problem: true,
                });
            }
            if matches!(opt.when(s.live), When::Start(_)) && opt.running != opt.wanted {
                let running = opt
                    .running
                    .map(|i| opt.def.choices[i].value)
                    .or_else(|| default_value(s, opt));
                format!("Nesta execução: {}", value(opt, running))
            } else {
                crate::settings::ours_status(opt.def)
            }
        }
    };
    (!text.is_empty()).then_some(Status { text, problem: false })
}
