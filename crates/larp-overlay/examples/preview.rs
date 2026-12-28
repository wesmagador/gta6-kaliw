//! Render every panel to its own PNG, with the same transparent corners the game leaves out.
//! Run `cargo run -p larp-overlay --example preview -- ember 1.25 output`.
//! A theme may also be a full launcher theme string. The same scale applies to every view.

use larp_overlay::loading::{self, Loading};
use larp_overlay::perf::{Cpu, FrameGeneration, FrameWarp, Full, Lows, Pipelines};
use larp_overlay::settings::{Control, Info, InputPrompt, ResetPrompt, Row, Screen, Setting, Status, Tag};
use larp_overlay::{KeyHint, Limiter, Notice, PerfView, Picture, Pool, SettingsView, Theme, Vram};
use std::error::Error;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

const VERSION: &str = "0.8.1";
const TABS: [&str; 8] = [
    "TELA", "CONTROLES", "ATALHOS", "HUD E ESTATÍSTICAS",
    "MEMÓRIA", "UPSCALING", "QUADROS", "QUALIDADE",
];

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [theme, scale, folder] = args.as_slice() else {
        return Err("Usage: preview <theme> <scale> <output-folder>".into());
    };
    let theme = Theme::parse(&theme.to_string_lossy());
    let scale: f32 = scale.to_string_lossy().parse()?;
    if !scale.is_finite() || scale <= 0.0 {
        return Err("Scale must be finite and positive".into());
    }
    let folder = Path::new(folder);
    fs::create_dir_all(folder)?;
    let save = |name: &str, picture: Picture| png(&folder.join(format!("{name}.png")), &picture);

    let warning = Notice::Warning {
        headline: "VRAM nearly full, 7.1 of 7.2 GB".into(),
        detail: "FPS drops, stutters and blurry textures are likely. \
                 Lower the texture quality or upscaling mode.".into(),
        keys: vec![hint(&["F10"], "Settings"), hint(&["F11"], "Dismiss")],
    };
    save("warning", warning.draw(&theme, scale, 1280.0))?;
    save("warning-narrow", warning.draw(&theme, scale, 400.0))?;
    save("limiter", Notice::Limiter(limiter()).draw(&theme, scale, 1280.0))?;
    let progress = Notice::Progress {
        headline: "Preparing shaders".into(),
        detail: None,
        done: Some((5_607, 18_204)),
        warning: None,
    };
    save("progress", progress.draw(&theme, scale, 1280.0))?;
    let checking = Notice::Progress {
        headline: "Checking the shader cache".into(),
        detail: None,
        done: None,
        warning: None,
    };
    save("progress-checking", checking.draw(&theme, scale, 1280.0))?;
    let compiling = Notice::Progress {
        headline: "Loading shaders from the cache".into(),
        detail: Some("Compiling missing shaders".into()),
        done: Some((17_992, 18_204)),
        warning: Some("Low on virtual memory, up to 2 workers".into()),
    };
    save("progress-warning", compiling.draw(&theme, scale, 1280.0))?;

    let mut loading = Loading {
        heading: "PREPARANDO O RENDERIZADOR NATIVO".into(),
        detail: "Isso acontece na primeira vez e depois de atualizações, e pode levar vários minutos. O jogo abre sozinho quando terminar.".into(),
        part: Some(0.37),
        status: "9.614 de 25.905 shaders (37%)".into(),
        right: loading::how_long(Some(341)),
        close: "Cancelar e jogar com o renderizador normal".into(),
        ..Loading::default()
    };
    save("loading", loading.draw([1920, 1080]))?;
    save("loading-wide", loading.draw([2560, 1080]))?;
    loading.button = Some(("JOGAR AGORA".into(), "O jogo pode travar um pouco em lugares novos. O resto é preparado na próxima vez.".into()));
    save("loading-button", loading.draw([1280, 720]))?;

    let mut perf = PerfView {
        version: "0.7.8".into(),
        fps: Some(62.0),
        frames_ms: frames(480, &[
            (68, &[41.7]), (222, &[32.4, 35.1, 38.5, 39.2, 38.0, 35.2, 32.0]), (368, &[36.6]),
        ]),
        frame_ms: Some(16.1),
        render: Some(([1280, 720], [1920, 1080])),
        lows: Some(Lows { one_percent_ms: 38.8, tenth_percent_ms: 41.7, longest_ms: 41.7 }),
        ..Default::default()
    };
    let mut full = full();
    let cluster = PerfView {
        frames_ms: frames(480, &[
            (0, &[37.2]), (138, &[33.2, 35.1, 38.0, 41.7, 41.7, 39.5, 36.5, 36.5, 34.2, 32.0]),
            (165, &[38.3]), (322, &[40.0]), (479, &[35.6]),
        ]),
        full: Some(Box::new(full.clone())),
        ..perf.clone()
    };
    save("f9-cluster", cluster.draw(&theme, scale))?;
    for (count, one_percent_ms) in [(480, 30.0), (960, 18.2)] {
        let dense = PerfView {
            fps: Some(count as f32 / 8.0), frame_ms: Some(8000.0 / count as f32),
            frames_ms: frames(count, &[(count / 24, &[41.7]), (count / 2, &[34.5]), (count * 9 / 10, &[37.2])]),
            lows: Some(Lows { one_percent_ms, tenth_percent_ms: 41.7, longest_ms: 41.7 }),
            full: Some(Box::new(full.clone())),
            ..perf.clone()
        };
        save(&format!("f9-dense-{count}"), dense.draw(&theme, scale))?;
    }
    for (suffix, ratio) in [("", 1.0), ("-2x", 2.0), ("-4x", 4.0)] {
        perf.frame_generation = (ratio > 1.0).then(|| FrameGeneration {
            backend: "DLSS".into(), ratio, fps: 62.0 * ratio,
        });
        perf.full = None;
        perf.limiter = None;
        save(&format!("f9-compact{suffix}"), perf.draw(&theme, scale))?;
        perf.limiter = Some(Limiter { tip: Some("Lower the upscaling mode or draw distance".into()), ..limiter() });
        perf.full = Some(Box::new(full.clone()));
        save(&format!("f9-full{suffix}"), perf.draw(&theme, scale))?;
    }
    perf.full = None;
    let fast = PerfView {
        fps: Some(312.0), frame_ms: Some(3.2), frames_ms: vec![3.2; 2048], lows: None, render: None,
        frame_generation: Some(FrameGeneration { backend: String::new(), ratio: 4.0, fps: 1248.0 }),
        version: perf.version.clone(), ..Default::default()
    };
    save("f9-compact-four-digits", fast.draw(&theme, scale))?;
    perf.limiter = Some(Limiter {
        headline: "VRAM nearly full".into(), figure: Some("7.1 of 7.2 GB".into()),
        tip: Some("Lower the texture quality or upscaling mode".into()), urgent: true,
    });
    save("f9-compact-4x-vram", perf.draw(&theme, scale))?;
    perf.frame_generation = Some(FrameGeneration { backend: "DLSS".into(), ratio: 2.0, fps: 124.0 });
    full.vram = Some(vram());
    perf.limiter = Some(Limiter { tip: Some("Lower the upscaling mode".into()), ..limiter() });
    full.cpu = Some(Cpu { own: 46.0, pc: 93.0, busiest_thread: Some(71.0) });
    full.copied_mb = Some(18.4);
    full.shared = Some((mb(480), mb(16_384)));
    full.frame_warp = Some(FrameWarp::Active { input_age_ms: 4.7, gpu_ms: 0.8, degrees: 1.2 });
    full.pipelines = Pipelines { ready: 18_204, making: 4, queued: 37 };
    perf.full = Some(Box::new(full));
    save("f9-everything", perf.draw(&theme, scale))?;

    for (tab, name) in [(0, "tela"), (5, "upscaling"), (6, "quadros"), (7, "qualidade")] {
        save(&format!("f10-{name}"), settings(tab).draw(&theme, scale))?;
    }
    let mut mods = settings(0);
    mods.screen = Screen::Mods;
    mods.from_pause = true;
    mods.tabs = ["INSTALADOS", "TECLADO", "CONTROLE"].map(String::from).into();
    mods.rows = ["Protagonist Swap", "Hot CofVIe", "Custom Radio", "VicePeds", "Emote Wheel", "Variable Weather"]
        .into_iter().enumerate().map(|(i, label)| Row::Setting(Setting {
            label: label.into(),
            control: Control::Switch(i != 2),
            changed: false,
            tag: Some(Tag::from(["Kaliw", "VISE", "VISE", "VISE", "Luau", "Vodka"][i])),
        })).collect();
    mods.info = Info {
        title: "Hot CofVIe.asi".into(),
        about: "Ative ou desative este mod para a próxima inicialização. As opções salvas do mod são preservadas.".into(),
        facts: vec![("Origem".into(), "VISE · Plugin".into()), ("Teclado".into(), "F12".into()), ("Controle".into(), "LB + ↑".into()), ("Ativos".into(), "5 de 6".into())],
        apply_note: Some("Aplicado ao reiniciar o jogo.".into()),
        ..Default::default()
    };
    mods.status = None;
    mods.limiter = None;
    mods.vram = None;
    save("mods", mods.draw(&theme, scale))?;
    for (tab, name) in [(0, "servidores"), (1, "hud"), (2, "configuracoes")] {
        save(&format!("online-{name}"), online(tab).draw(&theme, scale))?;
    }
    let mut locked = online(0);
    locked.rows = vec![Row::Heading { title: "VI:MP NÃO ENCONTRADO".into(), note: None, major: true }];
    locked.info = Info {
        title: "VI:MP NÃO ENCONTRADO".into(),
        notice: Some("O modo online está bloqueado.".into()),
        about: "O vimp.asi não está na pasta mods. Instale o VI:MP nela e atualize esta tela. Se o jogo já estava aberto, reinicie-o para carregar o mod.".into(),
        footnote: Some("Pastas verificadas: mods".into()),
        ..Default::default()
    };
    save("online-bloqueado", locked.draw(&theme, scale))?;
    let mut ps = settings(1);
    ps.prompt = InputPrompt::PlayStation;
    save("f10-controles-ps", ps.draw(&theme, scale))?;
    let mut modal = settings(6);
    modal.ask_reset = Some(ResetPrompt {
        title: "REDEFINIR ABA?".into(),
        body: "Restaurar todas as opções desta aba para os valores padrão?".into(),
        yes: "SIM".into(),
        no: "NÃO".into(),
    });
    save("f10-reset-modal", modal.draw(&theme, scale))?;
    save("f10-graphics-blocked", blocked_frame_generation().draw(&theme, scale))?;
    Ok(())
}

/// The pause menu's "Online" screen, with made-up servers.
fn online(tab: usize) -> SettingsView {
    let row = |label: &str, control: Control, tag: Option<&str>| Row::Setting(Setting {
        label: label.into(), control, changed: false, tag: tag.map(Tag::from),
    });
    let step = |value: &str, index: usize, count: usize| Control::Stepper { value: value.into(), index, count };
    let facts = |list: &[(&str, &str)]| list.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect();
    let mut view = settings(0);
    view.screen = Screen::Online;
    view.from_pause = true;
    view.tabs = ["SERVIDORES", "HUD", "CONFIGURAÇÕES"].map(String::from).into();
    view.tab = tab;
    view.selected = 0;
    view.limiter = None;
    view.vram = None;
    match tab {
        0 => {
            view.rows = vec![
                row("Servidor de exemplo 1", Control::Fixed("Conectado".into()), Some("3/32 · 41 ms")),
                row("Servidor de exemplo 2", Control::Button("Entrar".into()), Some("18/64 · 87 ms")),
                row("Servidor de exemplo 3", Control::Fixed("Com senha".into()), Some("7/16 · 120 ms")),
                row("Servidor de exemplo 4", Control::Fixed("Offline".into()), None),
            ];
            view.info = Info {
                title: "Servidor de exemplo 1".into(),
                about: "Você está jogando neste servidor.".into(),
                facts: facts(&[("Endereço", "203.0.113.10:7757"), ("Jogadores", "3 de 32"), ("Ping", "41 ms"), ("Versão", "Compatível"), ("Senha", "Não")]),
                apply_note: Some("Entrar em outro servidor fecha e reabre o jogo.".into()),
                ..Default::default()
            };
        }
        1 => {
            view.rows = vec![
                row("HUD do servidor (inferior)", Control::Switch(true), None),
                row("Lista de jogadores (superior)", Control::Switch(false), None),
                row("Nomes sobre os jogadores", step("150 m", 3, 6), None),
                row("Tamanho da interface", step("100%", 2, 6), None),
                row("Linhas do chat", step("7", 2, 5), None),
                row("Linhas do chat ao digitar", step("12", 1, 5), None),
                row("Ocultar HUD no menu de pausa", Control::Switch(true), Some("Reiniciar")),
            ];
            view.info = Info {
                title: "HUD do servidor (inferior)".into(),
                about: "Mostra ou oculta o painel na parte de baixo da tela com o nome do servidor, os jogadores e o ping.".into(),
                options: vec![("Desativado".into(), false), ("Ativado".into(), true)],
                default_label: Some("Padrão: Ativado".into()),
                apply_note: Some("Passa a valer em um segundo.".into()),
                ..Default::default()
            };
        }
        _ => {
            view.rows = vec![
                row("Chat de voz", Control::Switch(true), None),
                row("Modo de voz", step("Apertar para falar", 0, 3), None),
                row("Volume das vozes", step("100%", 4, 8), None),
                row("Ganho do microfone", step("100%", 2, 6), None),
                row("Tecla para falar", step("N", 0, 5), None),
                row("Tecla do chat", step("Enter", 0, 4), None),
                row("Tecla da lista de jogadores", step("F3", 0, 4), None),
                row("Tecla do menu do VI:MP", step("F2", 0, 3), None),
            ];
            view.info = Info {
                title: "Chat de voz".into(),
                about: "Desativado, você não ouve nem é ouvido.".into(),
                options: vec![("Desativado".into(), false), ("Ativado".into(), true)],
                default_label: Some("Padrão: Ativado".into()),
                apply_note: Some("Passa a valer em um segundo.".into()),
                ..Default::default()
            };
        }
    }
    view
}

/// DLSS frame generation picked in a session that did not load it.
fn blocked_frame_generation() -> SettingsView {
    let mut view = settings(6);
    let selected = view.rows.iter()
        .position(|row| matches!(row, Row::Setting(s) if s.label == "Geração de quadros")).unwrap();
    if let Some(pos) = view.rows.iter().position(|row| matches!(row, Row::Setting(s) if s.label == "Gerador de quadros")) {
        view.rows[pos] = step("Gerador de quadros", "DLSS", 1, 4);
        view.selected = pos;
    } else {
        view.rows.insert(selected + 1, step("Gerador de quadros", "DLSS", 1, 4));
        view.selected = selected + 1;
    }
    let gen_row = view.selected;
    for (row, value) in [(selected, "4×"), (gen_row, "DLSS")] {
        let Row::Setting(setting) = &mut view.rows[row] else { unreachable!() };
        setting.control = Control::Stepper { value: value.into(), index: 1, count: 4 };
        setting.changed = true;
        setting.tag = Some(Tag { text: "Reinício necessário".into(), warn: true });
    }
    view.info = Info {
        title: "Gerador de quadros".into(),
        notice: Some("O DLSS não foi carregado ao iniciar o jogo. Em RTX 20 e 30, ative Desbloquear geração de quadros \
                      ou DLSS INT8 no launcher e reinicie o jogo. Para usar agora, escolha FSR.".into()),
        about: "DLSS funciona em RTX 40 e 50. FSR e XeSS geram 2× em GPUs NVIDIA e AMD. XeSS aplica ao reiniciar.".into(),
        facts: [("Aplica", "Após reiniciar"), ("Gerando agora", "Desativado"), ("Prontos agora", "FSR"), ("Padrão", "Automático (FSR)")]
            .map(|(name, value)| (name.into(), value.into())).into(),
        default_label: Some("Padrão (Camada): Automático (FSR)".into()),
        options: vec![("Automático (FSR)".into(), false), ("DLSS".into(), true), ("FSR".into(), false), ("XeSS".into(), false)],
        apply_note: Some("Passa a valer ao reiniciar o jogo.".into()),
        footnote: Some("Padrão: o valor que a camada escolhe (entre parênteses).".into()),
        reset: true,
    };
    view.status = Some(Status { text: "Geração de quadros não está ativa.".into(), problem: true });
    view
}

fn hint(keys: &[&str], action: &str) -> KeyHint {
    KeyHint { keys: keys.iter().map(|key| key.to_string()).collect(), action: action.into() }
}

fn limiter() -> Limiter {
    Limiter {
        headline: "GPU is the limit".into(),
        figure: Some("97% busy".into()),
        tip: Some("Turn on frame generation or lower the upscaling mode".into()),
        urgent: false,
    }
}

fn mb(value: u64) -> u64 {
    value << 20
}

fn vram() -> Vram {
    let pools: Vec<_> = [
        ("Streamed", 2662), ("Textures", 1536), ("Geometry", 922),
        ("Ray tracing", 717), ("Copies", 410), ("Other", 307),
    ].into_iter().map(|(name, size)| Pool { name: name.into(), bytes: mb(size) }).collect();
    Vram { used: pools.iter().map(|p| p.bytes).sum(), target: Some(mb(7373)), budget: mb(8192), pools }
}

// Eight repeatable seconds of frame pacing, including the time spent in hitches.
fn frames(count: usize, spikes: &[(usize, &[f32])]) -> Vec<f32> {
    let mut frames: Vec<_> = (0..count).map(|i| {
        let t = i as f32;
        8000.0 / count as f32 + 0.8 * (t / 9.0).sin() + 1.1 * (t * 2.6).sin()
    }).collect();
    for &(start, values) in spikes {
        frames[start..start + values.len()].copy_from_slice(values);
    }
    let normal = frames.iter().filter(|&&ms| ms < 30.0).count();
    let correction = (8000.0 - frames.iter().sum::<f32>()) / normal as f32;
    for ms in &mut frames {
        if *ms < 30.0 {
            *ms += correction;
        }
    }
    frames
}

fn full() -> Full {
    let pools: Vec<_> = [
        ("Streamed", 2458), ("Textures", 1536), ("Ray tracing", 1126),
        ("Geometry", 717), ("Frame gen", 410), ("Other", 307),
    ].into_iter().map(|(name, size)| Pool { name: name.into(), bytes: mb(size) }).collect();
    Full {
        gpu_percent: Some(97.0),
        cpu: Some(Cpu { own: 46.0, pc: 52.0, busiest_thread: Some(71.0) }),
        ram: mb(11469),
        ram_total: mb(32768),
        vram: Some(Vram { used: pools.iter().map(|p| p.bytes).sum(), target: None, budget: mb(7373), pools }),
        pipelines: Pipelines { ready: 18_204, ..Default::default() },
        ..Default::default()
    }
}

fn group(title: &str) -> Row {
    Row::Heading { title: title.into(), note: None, major: false }
}

fn setting(label: &str, control: Control) -> Row {
    Row::Setting(Setting { label: label.into(), control, changed: false, tag: None })
}

fn step(label: &str, value: &str, index: usize, count: usize) -> Row {
    setting(label, Control::Stepper { value: value.into(), index, count })
}

fn slider(label: &str, value: &str, fraction: f32) -> Row {
    setting(label, Control::Slider { value: value.into(), fraction })
}

fn settings(tab: usize) -> SettingsView {
    use Control::{Fixed, Switch};
    let (rows, title, about, default_label, options, apply_note) = match TABS[tab] {
        "TELA" => (
            vec![
                group("SAÍDA DE VÍDEO"),
                step("Painel de FPS", "Simples", 1, 3),
                step("Modo de tela", "Sem bordas", 1, 2),
                setting("Resolução", Fixed("1920×1080".into())),
                step("Limite de FPS", "60", 3, 5),
                group("BRILHO E HDR"),
                slider("Gama", "15", 0.5),
                setting("HDR", Switch(false)),
                group("CÂMERA"),
                setting("Primeira pessoa", Switch(false)),
            ],
            "Painel de FPS",
            "Exibe o medidor de FPS na tela: Desativado, Simples (FPS e tempo de quadro) ou Completo (GPU, CPU, VRAM e RAM).",
            "Padrão (Camada): desativado",
            vec![("desativado".into(), false), ("Simples".into(), true), ("Completo".into(), false)],
            "Passa a valer imediatamente.",
        ),
        "UPSCALING" => (
            vec![
                group("UPSCALER"),
                step("Upscaling", "DLSS", 1, 4),
                step("Modo de upscaling", "Qualidade", 3, 6),
                Row::Setting(Setting {
                    label: "Nitidez".into(),
                    control: Control::Slider { value: "0.2".into(), fraction: 0.2 },
                    changed: true,
                    tag: None,
                }),
                step("Filtro de nitidez", "RCAS", 0, 3),
                group("RAY TRACING E IA"),
                setting("Ray Reconstruction", Switch(false)),
                setting("Renderização Neural", Switch(false)),
            ],
            "Upscaling",
            "Reconstrói uma imagem nítida a partir de menos pixels. TAAU é o upscaler nativo do jogo. DLSS requer GPU RTX.",
            "Padrão (Camada): DLSS",
            vec![("TAAU".into(), false), ("DLSS".into(), true), ("FSR".into(), false), ("XeSS".into(), false)],
            "Passa a valer imediatamente (reinicia o quadro uma vez).",
        ),
        "QUADROS" => (
            vec![
                group("GERAÇÃO DE QUADROS"),
                step("Geração de quadros", "desativado", 0, 4),
                step("Gerador de quadros", "FSR", 2, 4),
                group("LATÊNCIA"),
                setting("Reflex Frame Warp", Switch(true)),
                step("NVIDIA Reflex", "boost", 2, 3),
            ],
            "Geração de quadros",
            "Quadros gerados entre os quadros do jogo: um, dois ou três para cada quadro (2× a 4×; o FSR cria um). Requer upscaling DLSS, FSR ou XeSS.",
            "Padrão (Camada): desativado",
            vec![("desativado".into(), true), ("2×".into(), false), ("3×".into(), false), ("4×".into(), false)],
            "Passa a valer imediatamente.",
        ),
        _ => (
            vec![
                group("DETALHES E DENSIDADE"),
                step("Qualidade de texturas", "Completa", 2, 3),
                slider("Distância de desenho", "100%", 0.8),
                slider("Densidade de pedestres", "100%", 0.8),
                slider("Densidade de tráfego", "100%", 0.8),
                group("EFEITOS DE TELA"),
                setting("Desfoque de movimento", Switch(false)),
                setting("Profundidade de campo", Switch(true)),
                setting("Correção da chuva", Switch(true)),
            ],
            "Qualidade de texturas",
            "Reduza esta opção primeiro se ficar sem VRAM. Cada nível abaixo reduz pela metade a resolução das texturas transmitidas.",
            "Padrão (Camada): Completa",
            vec![("Um quarto".into(), false), ("Metade".into(), false), ("Completa".into(), true)],
            "Passa a valer ao reiniciar o jogo.",
        ),
    };
    let info = Info {
        title: title.into(),
        notice: None,
        about: about.into(),
        facts: vec![],
        default_label: Some(default_label.into()),
        options,
        apply_note: Some(apply_note.into()),
        footnote: Some("Padrão: o valor que a camada escolhe (entre parênteses).".into()),
        reset: true,
    };
    SettingsView {
        from_pause: false,
        screen: Screen::Settings,
        version: VERSION.into(),
        tabs: TABS.map(String::from).into(),
        tab,
        limiter: Some(limiter()),
        fps: Some(62.0),
        vram: Some(vram()),
        rows,
        selected: 1,
        scroll: 0.0,
        info,
        status: None,
        hints: vec![],
        hover: None,
        prompt: InputPrompt::Xbox,
        ask_reset: None,
    }
}

// PNG with unfiltered RGBA rows and stored DEFLATE blocks, for this example only.
fn png(path: &Path, picture: &Picture) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(b"\x89PNG\r\n\x1a\n")?;
    let mut header = picture.width.to_be_bytes().to_vec();
    header.extend(picture.height.to_be_bytes());
    header.extend([8, 6, 0, 0, 0]);
    chunk(&mut file, b"IHDR", &header)?;

    let mut data = vec![0x78, 0x01]; // zlib, no compression
    let mut row = Vec::with_capacity(1 + picture.width as usize * 4);
    let (mut a, mut b) = (1u32, 0u32);
    let width = picture.width as usize;
    for (y, (pixels, alphas)) in picture.pixels.chunks_exact(width).zip(picture.alpha.chunks_exact(width)).enumerate() {
        row.clear();
        row.push(0);
        let span = picture.span(y as u32);
        for (x, (&rgb, &alpha)) in pixels.iter().zip(alphas).enumerate() {
            let alpha = if span.contains(&(x as u32)) { alpha } else { 0 };
            if alpha == 0 {
                row.extend_from_slice(&[0, 0, 0, 0]);
            } else if alpha == 255 {
                row.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
            } else {
                // Composite over a dark pause-screen backdrop so previews stay legible.
                let inv = u16::from(255 - alpha);
                let bg = [18u16, 16, 22];
                row.extend_from_slice(&[
                    (u16::from(rgb[0]) + (bg[0] * inv + 127) / 255).min(255) as u8,
                    (u16::from(rgb[1]) + (bg[1] * inv + 127) / 255).min(255) as u8,
                    (u16::from(rgb[2]) + (bg[2] * inv + 127) / 255).min(255) as u8,
                    255,
                ]);
            }
        }
        for &byte in &row {
            a = (a + u32::from(byte)) % 65521;
            b = (b + a) % 65521;
        }
        let mut blocks = row.chunks(u16::MAX as usize);
        while let Some(block) = blocks.next() {
            let len = block.len() as u16;
            data.push(u8::from(y + 1 == picture.height as usize && blocks.len() == 0));
            data.extend(len.to_le_bytes());
            data.extend((!len).to_le_bytes());
            data.extend_from_slice(block);
        }
    }
    data.extend(((b << 16) | a).to_be_bytes()); // Adler-32
    chunk(&mut file, b"IDAT", &data)?;
    chunk(&mut file, b"IEND", &[])
}

fn chunk(file: &mut File, kind: &[u8; 4], bytes: &[u8]) -> io::Result<()> {
    let table = std::array::from_fn::<_, 256, _>(|i| {
        let mut c = i as u32;
        for _ in 0..8 {
            c = (c >> 1) ^ if c & 1 == 1 { 0xedb8_8320 } else { 0 };
        }
        c
    });
    let mut crc = !0u32;
    for &byte in kind.iter().chain(bytes) {
        crc = table[usize::from(crc as u8 ^ byte)] ^ (crc >> 8);
    }
    file.write_all(&(bytes.len() as u32).to_be_bytes())?;
    file.write_all(kind)?;
    file.write_all(bytes)?;
    file.write_all(&(!crc).to_be_bytes())
}
