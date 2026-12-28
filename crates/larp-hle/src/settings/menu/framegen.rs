//! Mensagens de geração de quadros (em PT-BR): disponibilidade na sessão,
//! limite suportado e o que fazer quando algo exige reinício.

use super::*;
use larp_gpu::dlssfg::{Backend, Blocked, Cap, DlssStack, Live};

pub(super) const MULTIPLIER: &str = "frame_generation";
pub(super) const GENERATOR: &str = "frame_generator";

#[derive(Clone, Copy, Debug)]
struct Choice {
    /// 1 é desativado.
    rate: u32,
    /// `None` é Automático.
    saved: Option<Backend>,
    /// O gerador que esta sessão recebeu na inicialização.
    run: Option<Backend>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Report {
    /// Etiqueta curta ao lado do rótulo.
    pub tag: Option<String>,
    /// Aviso exibido no painel direito, acima da descrição.
    pub notice: Option<String>,
    /// Texto de aplicação no lugar do padrão "Passa a valer imediatamente."
    pub applies: Option<&'static str>,
    /// A opção não pode rodar nesta sessão.
    pub blocked: bool,
}

impl Report {
    fn blocked(tag: &str, applies: &'static str, notice: String) -> Self {
        Report { tag: Some(tag.into()), notice: Some(notice), applies: Some(applies), blocked: true }
    }
}

pub(super) fn report(s: &State, key: &str) -> Report {
    let Some(choice) = choice(s) else { return Report::default() };
    match key {
        MULTIPLIER => multiplier(&s.menu.frame_gen, choice),
        GENERATOR => generator(&s.menu.frame_gen, choice),
        _ => Report::default(),
    }
}

pub(super) fn facts(s: &State, key: &str) -> Vec<(String, String)> {
    if !matches!(key, MULTIPLIER | GENERATOR) {
        return Vec::new();
    }
    let live = &s.menu.frame_gen;
    let running = live.running.map_or_else(|| "desativado".into(), |(b, rate)| format!("{} {rate}×", b.name()));
    let mut ready = live.ready().map(Backend::name).collect::<Vec<_>>().join(", ");
    if ready.is_empty() {
        ready = "Nenhum".into();
    }
    vec![("Gerando agora".into(), running), ("Prontos agora".into(), ready)]
}

pub(super) fn auto_label(live: &Live) -> String {
    format!("Automático ({})", live.auto.map_or("nenhum", Backend::name))
}

pub(super) fn is_auto(s: &State, opt: &Opt) -> bool {
    opt.def.key == GENERATOR && saved(s, opt).is_none()
}

fn saved(s: &State, opt: &Opt) -> Option<f64> {
    let pick = s.menu.shown_index(Item::Option(opt.def.key)).or(opt.wanted);
    opt.env.as_ref().map(|e| e.1).or_else(|| pick.map(|i| opt.def.choices[i].value))
}

fn choice(s: &State) -> Option<Choice> {
    let generator = option(s, GENERATOR)?;
    let generated = saved(s, option(s, MULTIPLIER)?).unwrap_or(0.0);
    Some(Choice {
        rate: generated as u32 + 1,
        saved: saved(s, generator).and_then(Backend::from_setting),
        run: generator.written().and_then(Backend::from_setting),
    })
}

fn in_session(live: &Live, c: Choice) -> Option<Backend> {
    if live.xess_presents() {
        return Some(Backend::Xess);
    }
    match c.saved {
        Some(Backend::Xess) => c.run.or(live.auto),
        saved => saved.or(live.auto),
    }
}

fn generator(live: &Live, c: Choice) -> Report {
    let Some(backend) = c.saved else {
        if live.xess_presents() && c.run.is_some() {
            let text = "XeSS continua ativo até reiniciar o jogo. Depois, Automático escolhe DLSS ou FSR.";
            return Report::blocked("Reinício necessário", "Passa a valer ao reiniciar o jogo.", text.into());
        }
        return if live.auto.is_none() { none(live) } else { loaded(live, c) };
    };
    match live.of(backend) {
        Ok(_) => loaded(live, c),
        Err(why) => blocked(live, backend, why),
    }
}

fn loaded(live: &Live, c: Choice) -> Report {
    if live.upscaling {
        return limit(live, c);
    }
    Report::blocked(
        "Sem upscaling",
        "Requer upscaling DLSS, FSR ou XeSS.",
        "Ative o upscaling DLSS, FSR ou XeSS. A geração de quadros depende dele.".into(),
    )
}

fn multiplier(live: &Live, c: Choice) -> Report {
    if c.rate < 2 {
        return Report::default();
    }
    let Some(backend) = in_session(live, c) else { return none(live) };
    if let Err(why) = live.of(backend) {
        return blocked(live, backend, why);
    }
    let mut report = loaded(live, c);
    if let Some(next) = c.saved.filter(|&saved| saved != backend)
        && report.notice.is_none()
    {
        let then = match live.of(next) {
            Err(why) if !why.restart() => reason(next, why),
            _ => format!("{} assume ao reiniciar.", next.name()),
        };
        report.notice = Some(format!("{} será usado até reiniciar o jogo. {then}", backend.name()));
    }
    report
}

fn limit(live: &Live, c: Choice) -> Report {
    let Some(backend) = in_session(live, c) else { return Report::default() };
    let Ok(Cap { most, known: true }) = live.of(backend) else { return Report::default() };
    if c.rate <= most {
        return Report::default();
    }
    // The unlocker loads at the next start, which then gives the rate chosen.
    if matches!((backend, live.dlss_stack), (Backend::Dlss, DlssStack::Native)) && most == 2 {
        return Report {
            tag: Some("Reinício necessário".into()),
            notice: Some(format!("{}× entra ao fechar e abrir o jogo. Até lá, roda em 2×.", c.rate)),
            applies: Some("Passa a valer ao reiniciar o jogo."),
            ..Report::default()
        };
    }
    let why = match (backend, live.dlss_stack) {
        (Backend::Fsr, _) => format!("FSR suporta até {most}×."),
        (Backend::Xess, _) => format!("XeSS suporta até {most}× nesta GPU."),
        (Backend::Dlss, DlssStack::Int8) => format!("DLSS INT8 suporta até {most}× nesta GPU."),
        (Backend::Dlss, _) => format!("DLSS suporta até {most}× nesta GPU e driver."),
    };
    let runs = if live.running == Some((backend, most)) { "Ativo" } else { "Roda" };
    Report {
        tag: Some(format!("Máx. {most}×")),
        notice: Some(format!("{runs} em {most}×. {why}")),
        ..Report::default()
    }
}

fn none(live: &Live) -> Report {
    let first = match live.of(Backend::Dlss) {
        Err(Blocked::RequiresNvidia) => Backend::Fsr,
        _ => Backend::Dlss,
    };
    live.of(first).err().map_or_else(Report::default, |why| blocked(live, first, why))
}

fn reason(backend: Backend, why: Blocked) -> String {
    let name = backend.name();
    match why {
        Blocked::Startup => format!("{name} carrega apenas ao iniciar o jogo. Reinicie para usar."),
        Blocked::XessChosen => format!("XeSS foi selecionado ao iniciar. Reinicie o jogo para usar {name}."),
        Blocked::NeedsUnlock => format!(
            "{name} não foi carregado ao iniciar. Em RTX 20 e 30, ative Desbloquear geração de quadros ou DLSS INT8 \
             no launcher e reinicie o jogo."
        ),
        Blocked::NotInstalled => {
            format!("Geração de quadros {name} não está instalada. Instale pelo launcher e reinicie o jogo.")
        }
        Blocked::RequiresNvidia => format!("{name} requer uma GPU NVIDIA RTX."),
        Blocked::Stopped => format!("{name} parou após erros repetidos. Reinicie o jogo para tentar novamente."),
        Blocked::NoUpscaler => "Ative DLSS, FSR ou XeSS e reinicie o jogo.".into(),
        Blocked::GameBuild => "A geração de quadros não suporta esta versão do jogo.".into(),
        Blocked::Unsupported(advice) => advice.into(),
    }
}

fn blocked(live: &Live, backend: Backend, why: Blocked) -> Report {
    let tag = match why {
        Blocked::NotInstalled => "Não instalado",
        Blocked::RequiresNvidia => "Somente NVIDIA",
        _ if why.restart() => "Reinício necessário",
        _ => "Indisponível",
    };
    let applies = if why.restart() {
        "Passa a valer ao reiniciar o jogo."
    } else {
        "Indisponível nesta sessão."
    };
    let instead = match live.running {
        Some((running, _)) if running != backend && [running, backend].contains(&Backend::Xess) => {
            format!(" Até lá, {} segue ativo.", running.name())
        }
        _ => live
            .ready()
            .find(|&b| b != backend)
            .map_or_else(String::new, |b| format!(" Para usar agora, escolha {b_name}.", b_name = b.name())),
    };
    Report::blocked(tag, applies, reason(backend, why) + &instead)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO: Cap = Cap { most: 2, known: true };
    const FOUR: Cap = Cap { most: 4, known: true };

    fn session(dlss: Result<Cap, Blocked>, fsr: Result<Cap, Blocked>, xess: Result<Cap, Blocked>) -> Live {
        let generators = [dlss, fsr, xess];
        let auto = [Backend::Xess, Backend::Dlss, Backend::Fsr].into_iter()
            .find(|&b| generators[b as usize].is_ok());
        Live { generators, auto, upscaling: true, ..Live::default() }
    }

    fn pick(rate: u32, saved: Option<Backend>) -> Choice {
        Choice { rate, saved, run: saved }
    }

    #[test]
    fn dlss_that_was_not_loaded_never_looks_active() {
        let live = session(Err(Blocked::NeedsUnlock), Ok(TWO), Err(Blocked::Startup));
        for rate in 2..=4 {
            for report in [multiplier(&live, pick(rate, Some(Backend::Dlss))), generator(&live, pick(rate, Some(Backend::Dlss)))] {
                assert!(report.blocked);
                assert_eq!(report.tag.as_deref(), Some("Reinício necessário"));
                assert_eq!(report.applies, Some("Passa a valer ao reiniciar o jogo."));
                let notice = report.notice.unwrap();
                for part in ["Desbloquear geração de quadros", "DLSS INT8", "reinicie", "escolha FSR"] {
                    assert!(notice.contains(part), "{notice}");
                }
            }
        }
        assert_eq!(multiplier(&live, pick(1, Some(Backend::Dlss))), Report::default());
        assert_eq!(auto_label(&live), "Automático (FSR)");
        assert_eq!(multiplier(&live, pick(2, None)), Report::default());
        assert_eq!(generator(&live, pick(2, None)), Report::default());
    }

    #[test]
    fn every_reason_names_a_remedy_and_never_applies_now() {
        for (why, tag, part) in [
            (Blocked::Startup, "Reinício necessário", "Reinicie"),
            (Blocked::XessChosen, "Reinício necessário", "XeSS foi selecionado"),
            (Blocked::NeedsUnlock, "Reinício necessário", "no launcher"),
            (Blocked::Stopped, "Reinício necessário", "erros"),
            (Blocked::NotInstalled, "Não instalado", "Instale"),
            (Blocked::RequiresNvidia, "Somente NVIDIA", "NVIDIA RTX"),
            (Blocked::NoUpscaler, "Indisponível", "DLSS, FSR ou XeSS"),
            (Blocked::GameBuild, "Indisponível", "versão do jogo"),
            (Blocked::Unsupported("Atualize o driver."), "Indisponível", "Atualize o driver."),
        ] {
            let live = session(Err(why), Err(Blocked::NotInstalled), Err(Blocked::NotInstalled));
            for report in [multiplier(&live, pick(2, Some(Backend::Dlss))), generator(&live, pick(2, Some(Backend::Dlss)))] {
                assert!(report.blocked);
                assert_eq!(report.tag.as_deref(), Some(tag));
                let notice = report.notice.unwrap();
                assert!(notice.contains(part) && !notice.contains("escolha"), "{notice}");
                assert_ne!(report.applies, None);
                assert_eq!(report.applies == Some("Passa a valer ao reiniciar o jogo."), why.restart());
            }
        }
    }

    #[test]
    fn auto_without_a_generator_explains_the_one_this_gpu_would_use() {
        let amd = session(Err(Blocked::RequiresNvidia), Err(Blocked::NotInstalled), Err(Blocked::NotInstalled));
        let rtx = session(Err(Blocked::NeedsUnlock), Err(Blocked::NotInstalled), Err(Blocked::NotInstalled));
        for (live, tag, name) in [(amd, "Não instalado", "FSR"), (rtx, "Reinício necessário", "DLSS")] {
            assert_eq!(auto_label(&live), "Automático (nenhum)");
            for report in [multiplier(&live, pick(2, None)), generator(&live, pick(2, None))] {
                assert_eq!(report.tag.as_deref(), Some(tag));
                assert!(report.notice.unwrap().contains(name));
            }
        }
    }

    #[test]
    fn a_rate_above_the_cap_says_what_really_runs() {
        let unlocked = session(Ok(FOUR), Ok(TWO), Err(Blocked::Startup));
        let native = session(Ok(TWO), Ok(TWO), Err(Blocked::Startup));
        for stack in [DlssStack::Native, DlssStack::Int8, DlssStack::Unlocker] {
            let live = Live { dlss_stack: stack, ..unlocked.clone() };
            assert_eq!(auto_label(&live), "Automático (DLSS)");
            assert_eq!(multiplier(&live, pick(4, None)), Report::default());
        }
        for (live, stack, backend, part) in [
            (&unlocked, DlssStack::Unlocker, Backend::Fsr, "FSR suporta até 2×"),
            (&native, DlssStack::Int8, Backend::Dlss, "DLSS INT8 suporta até 2×"),
            (&native, DlssStack::Unlocker, Backend::Dlss, "GPU e driver"),
        ] {
            for rate in 2..=4 {
                for (running, says) in [(None, "Roda em 2×."), (Some((backend, 2)), "Ativo em 2×.")] {
                    let live = Live { dlss_stack: stack, running, ..live.clone() };
                    let report = multiplier(&live, pick(rate, Some(backend)));
                    assert_eq!(report.tag.as_deref(), (rate > 2).then_some("Máx. 2×"));
                    assert_eq!((report.blocked, report.applies), (false, None));
                    if let Some(notice) = &report.notice {
                        assert!(notice.starts_with(says) && notice.contains(part), "{notice}");
                    }
                    assert_eq!(generator(&live, pick(rate, Some(backend))), report);
                }
            }
        }
        for rate in 3..=6 {
            let report = multiplier(&native, pick(rate, None));
            assert_eq!(report.tag.as_deref(), Some("Reinício necessário"));
            assert_eq!((report.blocked, report.applies), (false, Some("Passa a valer ao reiniciar o jogo.")));
            assert!(report.notice.unwrap().starts_with(&format!("{rate}× entra")));
        }
        let early = session(Ok(Cap { most: 2, known: false }), Ok(TWO), Err(Blocked::Startup));
        assert_eq!(multiplier(&early, pick(4, None)), Report::default());
    }

    #[test]
    fn xess_waits_for_a_start_while_the_generator_before_goes_on() {
        let live = Live { running: Some((Backend::Fsr, 2)), ..session(Err(Blocked::NeedsUnlock), Ok(TWO), Err(Blocked::Startup)) };
        let c = Choice { rate: 2, saved: Some(Backend::Xess), run: Some(Backend::Fsr) };
        let row = generator(&live, c);
        assert_eq!(row.tag.as_deref(), Some("Reinício necessário"));
        assert!(row.notice.unwrap().ends_with("Até lá, FSR segue ativo."));
        let rate = multiplier(&live, c);
        assert_eq!((rate.tag, rate.blocked), (None, false));
        assert_eq!(rate.notice.unwrap(), "FSR será usado até reiniciar o jogo. XeSS assume ao reiniciar.");

        let xess = Err(Blocked::XessChosen);
        let live = session(xess, xess, Ok(TWO));
        assert_eq!(auto_label(&live), "Automático (XeSS)");
        for saved in [Some(Backend::Fsr), Some(Backend::Dlss), None] {
            let c = Choice { rate: 2, saved, run: Some(Backend::Xess) };
            assert_eq!(generator(&live, c).tag.as_deref(), Some("Reinício necessário"));
            assert!(!multiplier(&live, c).blocked);
        }
        assert_eq!(generator(&live, pick(2, Some(Backend::Xess))), Report::default());
    }

    #[test]
    fn xess_that_is_not_installed_is_never_promised_for_the_next_start() {
        for (why, part) in [
            (Blocked::NotInstalled, "Geração de quadros XeSS não está instalada."),
            (Blocked::Unsupported("XeSS não pôde iniciar."), "XeSS não pôde iniciar."),
        ] {
            let live = session(Err(Blocked::NeedsUnlock), Ok(TWO), Err(why));
            let c = Choice { rate: 2, saved: Some(Backend::Xess), run: Some(Backend::Fsr) };
            let notice = multiplier(&live, c).notice.unwrap();
            assert!(notice.starts_with("FSR será usado até reiniciar o jogo.") && notice.contains(part), "{notice}");
            assert!(!notice.contains("assume ao reiniciar"), "{notice}");
        }
        let live = session(Err(Blocked::RequiresNvidia), Err(Blocked::XessChosen), Ok(TWO));
        for (saved, part) in [(Backend::Dlss, "requer uma GPU NVIDIA RTX"), (Backend::Fsr, "FSR assume ao reiniciar")] {
            let c = Choice { rate: 2, saved: Some(saved), run: Some(Backend::Xess) };
            assert!(multiplier(&live, c).notice.unwrap().contains(part));
        }
    }

    #[test]
    fn xess_started_at_2x_shows_its_maximum_when_a_higher_rate_is_picked() {
        let live = session(Err(Blocked::XessChosen), Err(Blocked::XessChosen), Ok(TWO));
        for rate in 2..=4 {
            let report = multiplier(&live, pick(rate, Some(Backend::Xess)));
            assert_eq!(report.tag.as_deref(), (rate > 2).then_some("Máx. 2×"));
        }
    }

    #[test]
    fn no_row_applies_now_without_an_upscaler() {
        let live = Live { upscaling: false, ..session(Ok(FOUR), Ok(TWO), Err(Blocked::Startup)) };
        for saved in [None, Some(Backend::Dlss), Some(Backend::Fsr)] {
            for report in [multiplier(&live, pick(2, saved)), generator(&live, pick(2, saved))] {
                assert!(report.blocked && report.notice.unwrap().contains("upscaling"));
                assert_eq!((report.tag.as_deref(), report.applies), (Some("Sem upscaling"), Some("Requer upscaling DLSS, FSR ou XeSS.")));
            }
        }
        assert_eq!(live.ready().count(), 0);
        let xess = generator(&live, Choice { rate: 2, saved: Some(Backend::Xess), run: Some(Backend::Fsr) });
        assert_eq!(xess.applies, Some("Passa a valer ao reiniciar o jogo."));
        assert!(!xess.notice.unwrap().contains("escolha"));
        assert_eq!(multiplier(&live, pick(1, None)), Report::default());
    }
}
