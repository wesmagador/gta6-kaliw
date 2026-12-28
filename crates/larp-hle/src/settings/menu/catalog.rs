//! As abas e linhas de Configurações Avançadas (Pause / F10).
//! As definições do jogo continuam donas das chaves e valores salvos no `.ini`.
use std::borrow::Cow;

use larp_game::settings::Setting;
use crate::settings::definitions;

use crate::modules::gameinput::mnk;

use super::controls::Id;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    Display,
    Controls,
    KeyBindings,
    Hud,
    Memory,
    Upscaling,
    Frames,
    Quality,
    Startup,
}

impl Tab {
    pub(super) const ALL: [Tab; 9] = [
        Self::Display,
        Self::Controls,
        Self::KeyBindings,
        Self::Hud,
        Self::Memory,
        Self::Upscaling,
        Self::Frames,
        Self::Quality,
        Self::Startup,
    ];

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Display => "TELA",
            Self::Controls => "CONTROLES",
            Self::KeyBindings => "ATALHOS",
            Self::Hud => "HUD E ESTATÍSTICAS",
            Self::Memory => "MEMÓRIA",
            Self::Upscaling => "UPSCALING",
            Self::Frames => "QUADROS",
            Self::Quality => "QUALIDADE",
            Self::Startup => "INÍCIO",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Item {
    Option(&'static str),
    Control(Id),
}

pub(super) struct Group {
    pub title: &'static str,
    pub note: Option<&'static str>,
    pub major: bool,
    pub items: &'static [Item],
}

const fn group(title: &'static str, items: &'static [Item]) -> Group {
    Group { title, items, note: None, major: false }
}

pub(super) fn groups(tab: Tab) -> &'static [Group] {
    match tab {
        Tab::Display => &[SCREEN, BRIGHTNESS, CAMERA],
        Tab::Controls => CONTROLS,
        Tab::KeyBindings => BINDINGS,
        Tab::Hud => &[OVERLAYS],
        Tab::Memory => &[MEMORY],
        Tab::Upscaling => &[IMAGE, EXPERIMENTAL],
        Tab::Frames => &[SMOOTHNESS, PACING],
        Tab::Quality => &[DETAIL, EFFECTS, RENDERING, OVERRIDES, SHADOWS, LIGHTING, WATER, TEXTURES, WORLD],
        Tab::Startup => &[RENDERER, STARTUP_SCREEN, WORLD_FIXES],
    }
}

const OVERRIDES: Group = Group {
    title: "SUBSTITUIÇÕES DA ENGINE",
    note: Some("Opções de console que nunca foram testadas oficialmente no PC. Algumas não fazem efeito e outras podem alterar ou quebrar a imagem."),
    major: true,
    items: &[],
};

const CONTROLS: &[Group] = &[
    group("MOUSE", &[
        Item::Control(Id::AimSensitivity),
        Item::Control(Id::StickSensitivity),
        Item::Control(Id::InvertY),
        Item::Control(Id::WheelWeaponSwitch),
    ]),
    group("TECLADO", &[
        Item::Control(Id::SprintMode),
        Item::Control(Id::NativeActions),
        Item::Control(Id::AutoPadLayout),
        Item::Control(Id::PromptStyle),
    ]),
    group("DIREÇÃO", &[Item::Control(Id::KeyboardDriving), Item::Control(Id::VehicleAutoCenter)]),
    CONTROLLER,
];

// Resolve os nomes em tempo de compilação para evitar desalinhamento com mnk::CONTROLS.
const fn bind(key: &str) -> Item {
    let mut i = 0;
    while i < mnk::CONTROLS.len() {
        let candidate = mnk::CONTROLS[i].key.as_bytes();
        if candidate.len() == key.len() {
            let mut j = 0;
            while j < key.len() && candidate[j] == key.as_bytes()[j] {
                j += 1;
            }
            if j == key.len() {
                return Item::Control(Id::Bind(i));
            }
        }
        i += 1;
    }
    panic!("unknown binding")
}

const BINDINGS: &[Group] = &[
    group("A PÉ", &[
        bind("MoveUp"), bind("MoveDown"), bind("MoveLeft"), bind("MoveRight"),
        bind("A"), bind("X"), bind("LS"), bind("RS"), bind("Dive"), bind("Sprint"),
    ]),
    group("COMBATE", &[
        bind("RT"), bind("LT"), bind("B"), bind("LB"), bind("RB"),
        bind("QuickThrow"), bind("SwitchShoulder"), bind("Focus"),
    ]),
    group("VEÍCULOS", &[
        bind("Y"), bind("Handbrake"), bind("Horn"), bind("Headlights"), bind("VehicleAim"),
    ]),
    group("AERONAVES", &[
        bind("AircraftYawLeft"), bind("AircraftYawRight"), bind("AircraftPitchForward"),
        bind("AircraftPitchBack"), bind("AircraftGear"),
    ]),
    group("CELULAR E MENUS", &[
        bind("DpadRight"), bind("DpadUp"), bind("View"), bind("Menu"), bind("DpadDown"), bind("DpadLeft"),
    ]),
    group("MINIJOGOS", &[
        bind("RightStickMouse"), bind("LookUp"), bind("LookDown"), bind("LookLeft"), bind("LookRight"),
    ]),
    group("PADRÕES", &[Item::Control(Id::ResetDefaults)]),
];

pub(super) struct Words {
    pub label: &'static str,
    pub about: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind { Stepper, Switch, Slider, Fixed }

struct Entry {
    words: Words,
    kind: Kind,
    visible: fn(&dyn Fn(&str) -> f64) -> bool,
    descending: bool,
}

const fn row(label: &'static str, about: &'static str) -> Entry {
    Entry { words: Words { label, about }, kind: Kind::Stepper, visible: |_| true, descending: false }
}

impl Entry {
    const fn when(mut self, visible: fn(&dyn Fn(&str) -> f64) -> bool) -> Self {
        self.visible = visible;
        self
    }

    const fn slider(mut self) -> Self {
        self.kind = Kind::Slider;
        self
    }

    const fn reverse(mut self) -> Self {
        self.descending = true;
        self
    }
}

macro_rules! options {
    ($($group:ident($title:literal) { $($key:literal => $row:expr,)+ })+) => {
        $(const $group: Group = group($title, &[$(Item::Option($key)),+]);)+

        fn entry(key: &str) -> Option<Entry> {
            match key {
                $($($key => Some(const { $row }),)+)+
                _ => None,
            }
        }
    };
}

options! {
    IMAGE("UPSCALER") {
        "upscaler" => row("Upscaling",
            "Reconstrói uma imagem nítida a partir de menos pixels. TAAU é o upscaler nativo do jogo. DLSS requer GPU RTX."),
        "upscaler_mode" => row("Modo de upscaling",
            "Modos mais baixos renderizam menos pixels para mais FPS. Nativo renderiza na resolução total.")
            .when(|v| v("upscaler") > 0.0),
        "upscaler_sharpening" => row("Nitidez",
            "Aumente para detalhes mais definidos. Valores muito altos geram halos claros nas bordas.")
            .slider().when(|v| v("upscaler") > 0.0),
        "upscaler_sharpener" => row("Filtro de nitidez",
            "RCAS e NIS funcionam com DLSS e FSR. CAS requer DLSS.")
            .when(|v| v("upscaler") > 0.0 && v("upscaler_sharpening") > 0.0),
    }
    EXPERIMENTAL("RAY TRACING E IA") {
        "ray_reconstruction" => row("Ray Reconstruction",
            "Usa DLSS para limpar o ruído em reflexos e sombras com ray tracing. Consome mais VRAM."),
        "neural_rendering" => row("Renderização Neural",
            "Iluminação DLSS 5 para GPUs RTX. Requer Windows e um upscaler ativo. Usa bastante GPU e VRAM."),
        "neural_rendering_scale" => row("Resolução Neural",
            "Valores menores reduzem o peso na GPU e suavizam detalhes finos. A resolução da tela não muda.")
            .slider().when(|v| v("neural_rendering") > 0.0),
    }
    SMOOTHNESS("GERAÇÃO DE QUADROS") {
        "frame_generation" => row("Geração de quadros",
            "Quadros gerados entre os quadros do jogo (2× a 6× em RTX 40 e 50; o FSR cria um). De 3× em diante, a RTX 40 precisa reiniciar o jogo uma vez. Multiplicadores altos usam mais VRAM. Requer upscaling DLSS, FSR ou XeSS.") ,
        "frame_generator" => row("Gerador de quadros",
            "DLSS funciona em RTX 40 e 50 (RTX 20/30 requer desbloqueio ou INT8 no launcher). XeSS aplica ao reiniciar.")
            .when(|v| v("frame_generation") > 0.0),
    }
    PACING("LATÊNCIA") {
        "reflex" => row("NVIDIA Reflex",
            "Reduz a latência entre seus comandos e a imagem. Boost mantém o clock da GPU alto."),
        "frame_warp" => row("Reflex Frame Warp",
            "Experimental. Ajusta o quadro para a mira mais recente. Requer GPU RTX e upscaling ativo."),
        "frame_warp_reach" => row("Alcance do Frame Warp",
            "Ângulo máximo de rotação em um único quadro. Acima de 1,9° as bordas podem desfocar.")
            .when(|v| v("frame_warp") > 0.0),
    }
    RENDERER("RENDERIZADOR") {
        "native_renderer" => row("Renderizador nativo de PC",
            "Experimental. Desenha com um renderizador próprio para PC. Tem DLSS, FSR, HDR, ultrawide e as abas Mods e Online. A primeira vez prepara shaders por alguns minutos."),
        "ray_tracing" => row("Ray tracing por hardware",
            "Desligado alivia bastante a GPU, mas remove sombras, reflexos e luz feitos com ray tracing."),
        "async_compute" => row("Fila de compute assíncrona",
            "Executa cálculos junto com os gráficos na GPU. Desligue apenas se tiver travamentos."),
    }
    STARTUP_SCREEN("TELA E ABERTURA") {
        "ultrawide" => row("Ultrawide",
            "Ajusta a imagem e a interface para telas mais largas que 16:9."),
        "vsync" => row("VSync", "Espera a tela antes de mostrar cada quadro. Evita cortes na imagem e aumenta a latência."),
        "allow_tearing" => row("Permitir tearing",
            "Mostra o quadro assim que fica pronto, com menos latência. Não tem efeito com VSync ligado."),
        "skip_intro" => row("Pular introdução", "Pula os vídeos de abertura e vai direto para a tela inicial."),
    }
    WORLD_FIXES("MUNDO E STREAMING") {
        "weather_fix" => row("Correção do clima", "Instala as correções das tabelas de clima do jogo."),
        "fix_road_loading" => row("Corrigir carregamento das ruas",
            "Usa seis leitores de disco para o mapa. Ajuda quando ruas e prédios demoram a aparecer."),
        "stream_budget" => row("Orçamento de streaming",
            "Memória que o jogo tenta usar com texturas e geometria. Automático segue a memória da sua placa."),
    }
    MEMORY("MEMÓRIA DE VÍDEO E STREAMING") {
        "texture_detail" => row("Qualidade de texturas",
            "Reduza primeiro se faltar VRAM. Cada nível abaixo corta pela metade a resolução das texturas.")
            .reverse(),
        "texture_streaming_quality" => row("Streaming de texturas",
            "Qualidade e velocidade do carregamento de texturas ao se mover pelo mapa."),
        "max_tex_upgrades_per_frame" => row("Upgrades de textura por quadro",
            "Quantas texturas podem subir para um nível maior de detalhe em cada quadro."),
        "hair_gpu_memory_budget" => row("Memória GPU para cabelos",
            "Quantidade de VRAM reservada pelo jogo para renderização de cabelos."),
    }
    DETAIL("DETALHES E DENSIDADE") {
        "draw_scale" => row("Distância de desenho",
            "Até onde objetos e grama mantêm detalhes. Abaixo de 100%, objetos pequenos somem mais cedo.")
            .slider(),
        "crowd_density" => row("Densidade de pedestres",
            "Menos pedestres aliviam o uso de CPU em áreas movimentadas.").slider(),
        "traffic_density" => row("Densidade de tráfego",
            "Menos veículos em movimento e estacionados aliviam o uso de CPU.").slider(),
    }
    EFFECTS("EFEITOS DE TELA") {
        "motion_blur" => row("Desfoque de movimento", "Borra movimentos rápidos da câmera."),
        "depth_of_field" => row("Profundidade de campo", "Desfoca o que está fora de foco, principalmente em cutscenes."),
        "vignette" => row("Vinheta", "Escurece os cantos da tela."),
        "aim_vignette" => row("Vinheta de mira e velocidade", "Escurece os cantos ao mirar ou dirigir em alta velocidade."),
        "dark_edges" => row("Bordas escuras da tela",
            "Escurece as extremidades da imagem. Se notar blocos nas bordas com isto desligado, reative."),
        "heat_haze" => row("Distorção de calor", "Efeito de ar quente sobre o asfalto e motores."),
        "rain_fix" => row("Correção da chuva",
            "Restaura a chuva ausente no modo livre. Missões e cutscenes mantêm a chuva original."),
    }
    SCREEN("SAÍDA DE VÍDEO") {
        "perf_overlay" => row("Painel de FPS",
            "Exibe o medidor de FPS na tela: Desativado, Simples (FPS e tempo de quadro) ou Completo (GPU, CPU, VRAM e RAM)."),
        "display_mode" => row("Modo de tela", "Alt+Enter alterna entre janela e sem bordas durante o jogo."),
        "resolution" => row("Resolução",
            "Resolução de saída (padrão 1920×1080). Passa a valer ao reiniciar; LARP_RESOLUTION tem prioridade."),
        "frame_rate" => row("Limite de FPS",
            "Um limite constante mais baixo costuma parecer mais fluido que FPS alto oscilando."),
        "sync_interval" => row("Intervalo de sincronização",
            "Quantas atualizações da tela cada quadro dura quando o limite de FPS do jogo está em zero."),
    }
    BRIGHTNESS("BRILHO E HDR") {
        "gamma" => row("Gama", "Valores maiores deixam a imagem mais escura.").slider().when(|v| v("hdr") == 0.0),
        "hdr" => row("HDR", "Ative o HDR nas configurações de vídeo do Windows primeiro."),
        "hdr_peak_brightness" => row("Brilho máximo HDR",
            "Ajuste para o pico do seu monitor. Valores altos demais podem estourar áreas claras.")
            .slider().when(|v| v("hdr") > 0.0),
        "hdr_brightness" => row("Brilho da imagem HDR", "Brilho geral no modo HDR.").slider().when(|v| v("hdr") > 0.0),
        "hdr_black_level" => row("Nível de preto HDR", "Diminua para pretos mais profundos; aumente se perder detalhe no escuro.")
            .slider().when(|v| v("hdr") > 0.0),
        "hdr_paper_white" => row("Brilho do HUD HDR", "Brilho da interface, menus e sobreposições.")
            .slider().when(|v| v("hdr") > 0.0),
    }
    CAMERA("CÂMERA") {
        "first_person" => row("Primeira pessoa",
            "Mostra a visão do personagem a pé e em veículos. F7 alterna enquanto você joga (build 1.0.2.1)."),
        "first_person_fov" => row("Campo de visão (FOV)",
            "Largura da câmera em primeira pessoa (horizontal em 16:9). O zoom continua funcionando.")
            .slider().when(|v| v("first_person") > 0.0),
    }
    OVERLAYS("HUD E MENU") {
        "panel_scale" => row("Tamanho do painel de FPS",
            "Tamanho do painel de FPS na tela. Reduz automaticamente para caber.").slider(),
        "panel_position" => row("Posição do painel de FPS",
            "Escolhe em qual canto da tela o painel de FPS aparece."),
        "menu_scale" => row("Tamanho do menu",
            "Escala do menu Configurações Avançadas e dos seus textos.").slider(),
        "overlay_opacity" => row("Opacidade das sobreposições",
            "Valores menores mostram mais do jogo atrás do menu e do painel de FPS. Os textos seguem sólidos.").slider(),
        "perf_alerts" => row("Alertas de desempenho",
            "Automático avisa quando VRAM, memória ou shaders limitam o FPS. Sempre mostra no topo."),
    }
    CONTROLLER("CONTROLE") {
        "left_stick_sensitivity" => row("Sensibilidade analógico esquerdo",
            "Abaixo de 100% reduz também a velocidade máxima ao mover ou esterçar.").slider(),
        "left_stick_curve" => row("Resposta analógico esquerdo",
            "Quadrática oferece mais precisão perto do centro."),
        "right_stick_sensitivity" => row("Sensibilidade analógico direito",
            "Abaixo de 100% reduz também a velocidade máxima de giro da câmera.").slider(),
        "right_stick_curve" => row("Resposta analógico direito",
            "Quadrática oferece mais precisão perto do centro."),
    }
    RENDERING("RENDERIZAÇÃO") {
        "scaling_mode" => row("Escala de renderização", "Resolução interna quando o upscaling está em TAAU.")
            .slider().when(|v| v("upscaler") == 0.0),
        "taa" => row("Anti-aliasing temporal (TAA)",
            "Suaviza serrilhados combinando vários quadros. Defina 0 para desligar."),
        "motion_blur_limit" => row("Limite do desfoque", "Maior rastro permitido pelo desfoque de movimento.")
            .when(|v| v("motion_blur") > 0.0),
        "motion_blur_scale" => row("Força do desfoque", "Intensidade do desfoque de movimento.")
            .when(|v| v("motion_blur") > 0.0),
    }
    SHADOWS("SOMBRAS E RAY TRACING") {
        "directional_shadow_quality" => row("Sombras do sol", "Qualidade das sombras direcionais do sol."),
        "local_shadow_quality" => row("Sombras de luzes locais", "Qualidade das sombras de postes e fontes próximas."),
        "rt_directional_shadows" => row("Sombras do sol com RT", "Qualidade das sombras do sol por ray tracing."),
        "rt_local_shadows" => row("Sombras locais com RT", "Qualidade das sombras de luzes próximas por ray tracing."),
        "rt_lod_light_shadows" => row("Luzes distantes com RT",
            "Usa ray tracing para sombras de luzes distantes."),
        "rt_dynamic_shadows" => row("Sombras móveis com RT", "Usa ray tracing para sombras de objetos em movimento."),
        "bvh_quality" => row("Detalhe do ray tracing (BVH)",
            "Qualidade das estruturas de aceleração usadas para traçar raios na cena."),
        "directional_screen_space_shadow_quality" => row("Sombras de tela do sol",
            "Sombras do sol calculadas a partir do que está visível na tela."),
        "world_height_shadow_quality" => row("Sombras do terreno",
            "Sombras calculadas a partir da elevação do terreno."),
        "shadow_alpha_shadow_quality" => row("Sombras translúcidas", "Qualidade de sombras de superfícies transparentes."),
        "shadow_alpha_tinted_shadows" => row("Sombras coloridas", "Permite que superfícies transparentes tinjam a sombra."),
        "shadow_grass_shadows" => row("Sombras da grama", "Qualidade das sombras projetadas pela vegetação baixa."),
        "shadow_long_shadows" => row("Sombras longas", "Permite projeção de sombras longas ao amanhecer e pôr do sol."),
        "shadow_particle_shadows" => row("Sombras de partículas", "Permite que fumaça e partículas projetem sombra."),
        "shadow_soft_shadows" => row("Sombras suaves", "Qualidade da suavização nas bordas das sombras."),
    }
    LIGHTING("ILUMINAÇÃO E NEBLINA") {
        "global_illumination_quality" => row("Iluminação global", "Qualidade da luz rebatida entre superfícies."),
        "volumetrics_quality" => row("Neblina e feixes de luz", "Qualidade de efeitos volumétricos no ar."),
        "lighting_quality" => row("Iluminação", "Qualidade geral da iluminação da cena."),
        "volumetrics_lighting_quality" => row("Iluminação da neblina",
            "Qualidade da luz interagindo com a neblina e atmosfera."),
        "volumetrics_raymarch_resolution_unclamped" => row("Neblina sem limite de resolução",
            "Remove o teto de resolução no cálculo volumétrico."),
        "alpha_transmission" => row("Luz em superfícies finas",
            "Qualidade da luz atravessando folhas, tecidos e materiais finos."),
        "subsurface_scatter_quality" => row("Dispersão sob a pele",
            "Qualidade da luz espalhada sob a pele e materiais translúcidos."),
        "lens_flares_screen_res_div_exponent" => row("Resolução de lens flare",
            "Resolução dos reflexos de lente como fração da tela.").reverse(),
        "timecycle_quality" => row("Ciclo do dia",
            "Qualidade da iluminação e atmosfera conforme o horário."),
    }
    WATER("ÁGUA E REFLEXOS") {
        "water_quality" => row("Água", "Qualidade geral da água na cena."),
        "reflection_quality" => row("Reflexos", "Qualidade dos reflexos em superfícies."),
        "mirror_quality" => row("Espelhos", "Qualidade dos reflexos em espelhos."),
        "water_lighting_quality" => row("Iluminação da água", "Qualidade da iluminação sobre superfícies aquáticas."),
        "water_reflection_res_x" => row("Largura reflexo da água", "Largura do reflexo da água em pixels."),
        "water_reflection_res_y" => row("Altura reflexo da água", "Altura do reflexo da água em pixels."),
        "water_reflection_ssr" => row("Reflexos de tela na água",
            "Usa o que está visível na tela para refletir na água."),
        "water_simulation_quality" => row("Movimento da água", "Qualidade da simulação física da água."),
        "water_surface_wave_sim_quality" => row("Ondas de superfície", "Qualidade das ondas na superfície."),
        "water_tessellation_quality" => row("Tesselação da água",
            "Nível de subdivisão geométrica da superfície da água."),
        "ssro_sample_count" => row("Amostras de reflexo e oclusão",
            "Quantidade de amostras de tela usadas para reflexos e oclusão de luz."),
    }
    TEXTURES("TEXTURAS E DISTÂNCIA") {
        "grass_lod" => row("Distância da grama", "Até onde a grama mantém detalhe.").slider(),
        "lod_scale" => row("Distância de objetos", "Até onde objetos mantêm geometria detalhada.").slider(),
        "tex_lod_scale_global" => row("Distância de texturas", "Até onde as texturas mantêm resolução.").slider(),
        "tex_lod_scale_mat_high" => row("Distância material alto",
            "Distância de detalhe de texturas em materiais altos.").slider(),
        "tex_lod_scale_mat_med" => row("Distância material médio",
            "Distância de detalhe de texturas em materiais médios.").slider(),
        "tex_lod_scale_mat_low" => row("Distância material baixo",
            "Distância de detalhe de texturas em materiais baixos.").slider(),
        "tex_lod_scale_buildings" => row("Distância texturas prédios",
            "Até onde prédios mantêm texturas de alta resolução.").slider(),
        "tex_lod_scale_objects" => row("Distância texturas objetos",
            "Até onde objetos mantêm texturas de alta resolução.").slider(),
        "tex_lod_scale_hd" => row("Distância modelos HD",
            "Até onde modelos de alto detalhe mantêm suas texturas.").slider(),
        "tex_lod_scale_orphan_hd" => row("Distância modelos HD isolados",
            "Distância de textura em modelos HD sem modelo-pai.").slider(),
        "tex_lod_scale_lod" => row("Texturas modelos distantes",
            "Até onde modelos distantes (LOD) mantêm nitidez.").slider(),
        "tex_lod_scale_slod1" => row("Texturas longe nível 1",
            "Distância de textura no primeiro nível distante (SLOD1).").slider(),
        "tex_lod_scale_slod2" => row("Texturas longe nível 2",
            "Distância de textura no segundo nível distante (SLOD2).").slider(),
        "tex_lod_scale_slod3" => row("Texturas longe nível 3",
            "Distância de textura no terceiro nível distante (SLOD3).").slider(),
        "tex_lod_scale_slod4" => row("Texturas longe nível 4",
            "Distância de textura no quarto nível distante (SLOD4).").slider(),
        "texture_quality" => row("Texturas (engine)",
            "Não há confirmação de que o jogo leia esta chave de qualidade de textura."),
        "manual_mip_bias" => row("Viés de mipmap",
            "Valores negativos deixam as texturas mais nítidas; positivos suavizam.").reverse(),
        "decoration_resolution_shift" => row("Resolução de decorações",
            "Resolução das texturas de decoração como fração do tamanho total.").reverse(),
        "small_cull_threshold" => row("Corte de objetos pequenos",
            "Objetos menores que este limite são ocultados. Valores menores mantêm mais itens.").reverse(),
        "imposter_quality" => row("Impostores distantes", "Qualidade das imagens 2D que representam objetos ao longe."),
        "sharpen_intensity" => row("Nitidez (engine)",
            "Não há confirmação de que o jogo leia esta força extra de nitidez.").slider(),
    }
    WORLD("MUNDO, VEÍCULOS E PESSOAS") {
        "particle_quality" => row("Partículas", "Qualidade de fumaça, faíscas e poeira."),
        "tree_quality" => row("Árvores", "Qualidade da vegetação e árvores da cena."),
        "vehicle_hd_count" => row("Veículos em alto detalhe",
            "Quantos veículos podem aparecer em alto detalhe ao mesmo tempo.").slider(),
        "vehicle_lod_bias" => row("Viés de detalhe veículos", "Ajusta a distância de LOD dos veículos."),
        "vehicle_max_texture_quality" => row("Limite textura veículos", "Maior qualidade de textura permitida para carros."),
        "damage_models_enabled" => row("Modelos de dano", "Exibe deformações e danos em veículos e objetos."),
        "ped_max_texture_quality" => row("Limite textura personagens", "Maior qualidade de textura permitida para pedestres."),
        "ped_prop_max_texture_quality" => row("Limite textura acessórios",
            "Maior qualidade de textura permitida para acessórios."),
        "weapon_max_texture_quality" => row("Limite textura armas", "Maior qualidade de textura permitida para armas."),
        "hair_simulation_quality" => row("Movimento de cabelos", "Qualidade da física e simulação de cabelos."),
        "fur_display_quality" => row("Pelos e tecidos felpudos", "Qualidade do efeito de pelos renderizado pelo jogo."),
        "tree_tessellation_enabled" => row("Geometria extra de árvores",
            "Subdivide superfícies de árvores para mais detalhe."),
        "tessellation" => row("Tesselação de superfícies", "Quão finamente o jogo subdivide superfícies."),
        "pom_quality" => row("Profundidade de superfície (POM)", "Efeito de relevo que dá volume a texturas planas."),
        "decal_quality" => row("Decalques", "Qualidade de marcas de tiro, pneus e sujeira."),
        "deepsurface_quality" => row("Neve, lama e areia",
            "Qualidade de superfícies deformáveis como neve, lama e areia."),
        "map_msaa" => row("Anti-aliasing do mapa", "Suaviza serrilhados no minimapa e mapa."),
        "vrs_enabled" => row("Variable-rate shading",
            "Permite sombrear áreas diferentes da tela em resoluções distintas."),
        "async_compute_enabled" => row("Compute assíncrono",
            "Envia cálculos para uma fila separada da GPU."),
        "transfer_queues_enabled" => row("Filas de transferência", "Usa filas dedicadas para transferências de dados."),
        "desired_fps" => row("FPS desejado (engine)",
            "Não há confirmação de que o jogo leia esta segunda opção de FPS."),
        "graphics_quality_preset" => row("Preset gráfico (engine)",
            "Não há confirmação de que o jogo leia este número de preset gráfico."),
    }
}

pub(super) fn words(key: &str) -> Words {
    if let Some(e) = entry(key) {
        return e.words;
    }
    match definitions().find(|s| s.key == key) {
        Some(s) => Words { label: s.label, about: s.about },
        None => Words { label: "", about: "" },
    }
}

pub(super) fn choice(key: &str, text: &'static str) -> Cow<'static, str> {
    Cow::Borrowed(match (key, text) {
        ("perf_overlay", "simple") => "Simples",
        ("perf_overlay", "full") => "Completo",
        ("panel_position", "top-left") => "Superior esquerdo",
        ("panel_position", "top-right") => "Superior direito",
        ("panel_position", "bottom-left") => "Inferior esquerdo",
        ("panel_position", "bottom-right") => "Inferior direito",
        ("upscaler", "off") => "TAAU",
        ("upscaler_sharpening", "1") => "1.0",
        ("texture_detail", "1 level down") => "Metade",
        ("texture_detail", "2 levels down") => "Um quarto",
        ("decoration_resolution_shift" | "lens_flares_screen_res_div_exponent", shift) => match shift {
            "0" => "Completa",
            "1" => "Metade",
            "2" => "Um quarto",
            "3" => "1/8",
            "4" => "1/16",
            _ => shift,
        },
        ("resolution", _) => return text.replace('x', "×").into(),
        ("stream_budget", mb) if mb != "auto" => return format!("{mb} MB").into(),
        ("hdr_peak_brightness" | "hdr_paper_white", _) => return format!("{text} nits").into(),
        ("first_person_fov" | "frame_warp_reach", _) => return format!("{text}°").into(),
        (_, "dlss") => "DLSS",
        (_, "fsr") => "FSR",
        (_, "xess") => "XeSS",
        (_, "rcas") => "RCAS",
        (_, "cas") => "CAS",
        (_, "nis") => "NIS",
        (_, "off") => "desativado",
        (_, "on") => "ativado",
        (_, "boost") => "boost",
        (_, "full") => "Completa",
        (_, "native") => "Nativo",
        (_, "ultra quality") => "Ultra qualidade",
        (_, "quality") => "Qualidade",
        (_, "balanced") => "Equilibrado",
        (_, "performance") => "Desempenho",
        (_, "ultra performance") => "Ultra desempenho",
        (_, "borderless") => "Sem bordas",
        (_, "windowed") => "Janela",
        (_, "linear") => "Linear",
        (_, "quadratic") => "Quadrática",
        (_, "auto") => "Automático",
        (_, "always") => "Sempre",
        (_, "low") => "Baixo",
        (_, "medium") => "Médio",
        (_, "high") => "Alto",
        (_, "ultra") => "Ultra",
        _ => text,
    })
}

pub(super) fn kind(def: &Setting) -> Kind {
    match def.choices {
        [a, b] if (a.text, b.text) == ("off", "on") => Kind::Switch,
        _ => entry(def.key).map_or(Kind::Stepper, |e| e.kind),
    }
}

pub(super) fn order(def: &Setting) -> Vec<usize> {
    let mut indices: Vec<_> = (0..def.choices.len()).collect();
    indices.sort_unstable_by(|&a, &b| def.choices[a].value.total_cmp(&def.choices[b].value));
    if entry(def.key).is_some_and(|e| e.descending) {
        indices.reverse();
    }
    if def.key == "scaling_mode" {
        indices.rotate_left(1);
    }
    indices
}

pub(super) fn relevant(key: &str, value: &dyn Fn(&str) -> f64) -> bool {
    entry(key).is_none_or(|e| (e.visible)(value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::controls;

    #[test]
    fn every_setting_and_control_appears_once_with_short_distinct_copy() {
        let mut expected: Vec<_> = definitions()
            .filter(|s| (!s.at_launch() && !s.ini_only()) || s.key == "resolution")
            .map(|s| Item::Option(s.key))
            .collect();
        expected.extend([
            Id::AimSensitivity, Id::StickSensitivity, Id::InvertY, Id::SprintMode, Id::KeyboardDriving,
            Id::VehicleAutoCenter, Id::NativeActions, Id::WheelWeaponSwitch, Id::AutoPadLayout,
            Id::PromptStyle, Id::ResetDefaults,
        ].map(Item::Control));
        expected.extend((0..mnk::CONTROLS.len()).map(|i| Item::Control(Id::Bind(i))));

        for tab in Tab::ALL {
            let mut labels = std::collections::HashSet::new();
            for &item in groups(tab).iter().flat_map(|g| g.items) {
                let at = expected.iter().position(|&i| i == item)
                    .unwrap_or_else(|| panic!("unknown or repeated row {item:?} in {tab:?}"));
                expected.swap_remove(at);
                let (label, about) = match item {
                    Item::Option(key) => {
                        let w = words(key);
                        (w.label, w.about)
                    }
                    Item::Control(id) => controls::words(id),
                };
                assert!((1..=44).contains(&label.chars().count()), "{tab:?}: {label}");
                assert!((1..=240).contains(&about.chars().count()), "{label}: {about}");
                assert!(labels.insert(label), "duplicate {label} in {tab:?}");
            }
        }
        assert!(expected.is_empty(), "missing rows: {expected:?}");
    }

    #[test]
    fn controls_match_the_actual_ranges() {
        for def in definitions() {
            if let [off, on] = def.choices && (off.text, on.text) == ("off", "on") {
                assert_eq!(kind(def), Kind::Switch, "{}", def.key);
            } else if def.choices.iter().all(|c| c.text.ends_with('%')) {
                assert_eq!(kind(def), Kind::Slider, "{}", def.key);
            }
        }
        let control = |key: &str| kind(definitions().find(|s| s.key == key).unwrap());
        assert_eq!(control("resolution"), Kind::Stepper);
        assert_eq!(control("rt_directional_shadows"), Kind::Stepper);
        assert_eq!(control("first_person_fov"), Kind::Slider);
        assert_eq!(choice("upscaler", "off"), "TAAU");
        assert_eq!(choice("hdr_paper_white", "150"), "150 nits");
        assert_eq!(choice("first_person_fov", "90"), "90°");
    }

    #[test]
    fn all_choices_are_reachable_and_right_increases_detail() {
        for def in definitions() {
            let mut indices = order(def);
            indices.sort_unstable();
            assert_eq!(indices, (0..def.choices.len()).collect::<Vec<_>>(), "{}", def.key);
        }
        let steps = |key: &str| {
            let def = definitions().find(|s| s.key == key).unwrap();
            order(def).into_iter().map(|i| choice(key, def.choices[i].text)).collect::<Vec<_>>()
        };
        assert_eq!(steps("perf_overlay"), ["desativado", "Simples", "Completo"]);
        assert_eq!(steps("texture_detail"), ["Um quarto", "Metade", "Completa"]);
        assert_eq!(steps("upscaler_mode"), [
            "Ultra desempenho", "Desempenho", "Equilibrado", "Qualidade", "Ultra qualidade", "Nativo",
        ]);
        assert_eq!(steps("neural_rendering_scale"), ["25%", "50%", "75%", "100%"]);
        assert_eq!(steps("perf_alerts"), ["desativado", "Automático", "Sempre"]);
        assert_eq!(steps("display_mode"), ["Janela", "Sem bordas"]);
        let scales = steps("scaling_mode");
        assert_eq!(scales[0], "1/2");
        assert_eq!(scales.last().unwrap(), "1/1");
    }

    #[test]
    fn visibility_follows_effective_values() {
        for (key, parent, shown_when_on) in [
            ("upscaler_mode", "upscaler", true),
            ("upscaler_sharpening", "upscaler", true),
            ("scaling_mode", "upscaler", false),
            ("frame_generator", "frame_generation", true),
            ("neural_rendering_scale", "neural_rendering", true),
            ("gamma", "hdr", false),
            ("hdr_peak_brightness", "hdr", true),
            ("hdr_brightness", "hdr", true),
            ("hdr_black_level", "hdr", true),
            ("hdr_paper_white", "hdr", true),
            ("first_person_fov", "first_person", true),
            ("motion_blur_limit", "motion_blur", true),
            ("motion_blur_scale", "motion_blur", true),
            ("frame_warp_reach", "frame_warp", true),
        ] {
            for value in [0.0, 1.0] {
                let shown = relevant(key, &|read| {
                    assert_eq!(read, parent, "{key}");
                    value
                });
                assert_eq!(shown, (value > 0.0) == shown_when_on, "{key} with {parent} = {value}");
            }
        }
        for upscaler in [0.0, 1.0, 2.0, 3.0] {
            for strength in [0.0, 0.1] {
                let shown = relevant("upscaler_sharpener", &|key| match key {
                    "upscaler" => upscaler,
                    "upscaler_sharpening" => strength,
                    _ => panic!("unexpected dependency {key}"),
                });
                assert_eq!(shown, upscaler > 0.0 && strength > 0.0);
            }
        }
    }
}
