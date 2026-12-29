//! Opções de mouse, teclado e atalhos salvas em bindings.ini.
//! O menu do renderizador nativo compila este mesmo arquivo (`native/crates/hustler-pc/src/panels`).

use std::path::PathBuf;

use larp_overlay::settings::Control;

use super::host::{AutoCenterMode, auto_center_hook_active, mnk};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Id {
    AimSensitivity,
    StickSensitivity,
    InvertY,
    SprintMode,
    KeyboardDriving,
    VehicleAutoCenter,
    NativeActions,
    WheelWeaponSwitch,
    AutoPadLayout,
    PromptStyle,
    Bind(usize),
    ResetDefaults,
}

pub(super) const AIM_SENS_STEPS: &[f32] = &[
    0.0004, 0.0006, 0.0008, 0.0010, 0.0012, 0.0015, 0.0018, 0.0022, 0.0026, 0.0030, 0.0040, 0.0050, 0.0060,
];
pub(super) const STICK_SENS_STEPS: &[f32] = &[0.045, 0.075, 0.100, 0.135, 0.175, 0.220, 0.280, 0.350];

type Save = Result<PathBuf, String>;

enum Field {
    Slider {
        steps: &'static [f32],
        decimals: usize,
        default: f32,
        get: fn() -> f32,
        set: fn(f32) -> Save,
    },
    Switch {
        default: bool,
        get: fn() -> bool,
        set: fn(bool) -> Save,
    },
    Stepper {
        names: &'static [&'static str],
        default: usize,
        get: fn() -> usize,
        set: fn(usize) -> Save,
    },
    Key(Option<&'static mnk::ControlMeta>),
    Reset,
}

fn entry(id: Id) -> (&'static str, &'static str, Field) {
    use Field::*;
    match id {
        Id::AimSensitivity => (
            "Sensibilidade da mira",
            "As teclas [ e ] também ajustam esta sensibilidade durante o jogo.",
            Slider {
                steps: AIM_SENS_STEPS, decimals: 4, default: 0.0015,
                get: mnk::aim_sensitivity, set: mnk::set_aim_sensitivity,
            },
        ),
        Id::StickSensitivity => (
            "Sensibilidade da roda de armas",
            "Velocidade do mouse na roda de armas e quando ele emula o analógico direito.",
            Slider {
                steps: STICK_SENS_STEPS, decimals: 3, default: 0.135,
                get: mnk::stick_sensitivity, set: mnk::set_stick_sensitivity,
            },
        ),
        Id::InvertY => (
            "Inverter eixo Y",
            "Mover o mouse para cima olha para baixo.",
            Switch { default: false, get: mnk::invert_y, set: mnk::set_invert_y },
        ),
        Id::WheelWeaponSwitch => (
            "Scroll troca de arma",
            "Também navega pelos itens na roda de armas. Requer Teclas extras de PC.",
            Switch { default: true, get: mnk::wheel_weapon_switch_enabled, set: mnk::set_wheel_weapon_switch_enabled },
        ),
        Id::SprintMode => (
            "Modo de corrida",
            "Define como a tecla opcional de corrida automática funciona ao se mover.",
            Stepper {
                names: &["Toque", "Segurar A", "Clique", "Segurar"],
                default: mnk::SprintMode::default() as usize,
                get: || mnk::sprint_mode() as usize,
                set: |i| mnk::set_sprint_mode(mnk::SprintMode::ALL[i]),
            },
        ),
        Id::NativeActions => (
            "Teclas extras de PC",
            "Teclas separadas para ações que dividem botão no controle (faróis, mergulho, arremesso rápido).",
            Switch { default: true, get: mnk::native_actions_enabled, set: mnk::set_native_actions_enabled },
        ),
        Id::AutoPadLayout => (
            "Sincronizar layout do controle",
            "Mantém os controles a pé alinhados com o layout de controle escolhido no jogo.",
            Switch { default: true, get: mnk::auto_pad_layout_enabled, set: mnk::set_auto_pad_layout },
        ),
        Id::PromptStyle => (
            "Ícones dos botões",
            "Qual conjunto de ícones o jogo exibe na tela.",
            Stepper {
                names: &["Automático", "Teclas", "Xbox", "PlayStation"],
                default: mnk::PromptMode::default() as usize,
                get: || mnk::prompt_mode() as usize,
                set: |i| mnk::set_prompt_mode(mnk::PromptMode::ALL[i]),
            },
        ),
        Id::KeyboardDriving => (
            "Direção no teclado",
            "Controles estilo PC para carros e aeronaves. Pressione F5 para alternar temporariamente.",
            Switch { default: true, get: mnk::keyboard_driving_setting, set: mnk::set_keyboard_driving },
        ),
        Id::VehicleAutoCenter => (
            "Centralizar câmera do veículo",
            "Quando a câmera volta para trás do carro. Automático aguarda 1,5 s após mover o mouse. F8 alterna.",
            Stepper {
                names: &["desativado", "Automático", "Original"],
                default: AutoCenterMode::default() as usize,
                get: || mnk::vehicle_auto_center_mode() as usize,
                set: |i| mnk::set_vehicle_auto_center_mode(AutoCenterMode::from_u8(i as u8)),
            },
        ),
        Id::Bind(i) => {
            let meta = mnk::CONTROLS.get(i);
            let (label, about) = meta.map_or(("Atalho", "Esta ação não está disponível."), binding_words);
            (label, about, Key(meta))
        }
        Id::ResetDefaults => (
            "Restaurar mouse e teclado",
            "Restaura todas as opções de mouse, teclado e todos os atalhos.",
            Reset,
        ),
    }
}

fn binding_words(meta: &mnk::ControlMeta) -> (&'static str, &'static str) {
    macro_rules! help {
        ($($about:literal)?) => { concat!($($about, " ",)? "Clique na tecla e pressione a nova. Esc cancela.") };
    }
    match meta.key {
        "MoveUp" => ("Mover para frente", help!("Também acelera com direção no teclado.")),
        "MoveDown" => ("Mover para trás", help!("Também freia e dá ré com direção no teclado.")),
        "MoveLeft" => ("Mover para esquerda", help!("Também esterça à esquerda.")),
        "MoveRight" => ("Mover para direita", help!("Também esterça à direita.")),
        "Sprint" => ("Corrida automática", help!("Segure ao se mover para usar o modo de corrida escolhido.")),
        "A" => ("Correr / Confirmar", help!()),
        "X" => ("Pular / Escalar", help!()),
        "LS" => ("Agachar", help!()),
        "RS" => ("Olhar para trás", help!()),
        "Dive" => ("Mergulhar", help!("Requer Teclas extras de PC.")),
        "RT" => ("Atirar", help!()),
        "LT" => ("Mirar", help!()),
        "B" => ("Recarregar / Cancelar", help!()),
        "LB" => ("Roda de armas", help!("Segure e escolha com o mouse.")),
        "RB" => ("Cobertura", help!("Também atira de dentro do carro.")),
        "QuickThrow" => ("Arremesso rápido / Detonar", help!("Requer Teclas extras de PC.")),
        "SwitchShoulder" => ("Trocar ombro", help!("Ao mirar a pé. Requer Teclas extras de PC.")),
        "Focus" => ("Habilidade especial", help!("Pressiona os dois analógicos com uma única tecla.")),
        "Y" => ("Entrar / Sair do veículo", help!()),
        "Handbrake" => ("Freio de mão", help!("Para veículos terrestres com direção no teclado.")),
        "Horn" => ("Buzina", help!()),
        "Headlights" => ("Faróis", help!("Requer Teclas extras de PC.")),
        "VehicleAim" => ("Mirar do veículo", help!("Requer Teclas extras de PC.")),
        "AircraftYawLeft" => ("Girar esquerda (aéreo)", help!()),
        "AircraftYawRight" => ("Girar direita (aéreo)", help!()),
        "AircraftPitchForward" => ("Inclinar para frente", help!("Baixa o nariz da aeronave.")),
        "AircraftPitchBack" => ("Inclinar para trás", help!("Ergue o nariz da aeronave.")),
        "AircraftGear" => ("Trem de pouso", help!("Tem prioridade sobre arremesso rápido ao voar.")),
        "DpadRight" => ("Interagir", help!()),
        "DpadUp" => ("Celular", help!()),
        "DpadLeft" => ("Direcional esquerda", help!("Também navega para a esquerda nos menus.")),
        "View" => ("Mapa", help!()),
        "Menu" => ("Menu de pausa", help!()),
        "DpadDown" => ("Navegação rápida", help!("Segure e pressione Pular para alternar a câmera.")),
        "RightStickMouse" => ("Mouse como analógico direito", help!("Segure para mover o analógico direito com o mouse.")),
        "LookUp" => ("Analógico direito cima", help!()),
        "LookDown" => ("Analógico direito baixo", help!()),
        "LookLeft" => ("Analógico direito esquerda", help!()),
        "LookRight" => ("Analógico direito direita", help!()),
        _ => (meta.label, meta.about),
    }
}

pub(super) fn words(id: Id) -> (&'static str, &'static str) {
    let (label, about, _) = entry(id);
    (label, about)
}

pub(super) fn fixed(id: Id) -> Option<(&'static str, &'static str)> {
    if id != Id::PromptStyle {
        return None;
    }
    let mode = mnk::PromptMode::from_env()?;
    let Field::Stepper { names, .. } = entry(id).2 else { return None };
    Some(("LARP_PROMPTS", names[mode as usize]))
}

pub(super) fn option_names(id: Id) -> Option<(&'static [&'static str], usize)> {
    match entry(id).2 {
        Field::Stepper { names, get, .. } => Some((names, get())),
        _ => None,
    }
}

fn nearest(steps: &[f32], value: f32) -> usize {
    steps.iter().enumerate()
        .min_by(|(_, a), (_, b)| (*a - value).abs().total_cmp(&(*b - value).abs()))
        .map_or(0, |(i, _)| i)
}

pub(super) fn index(id: Id) -> usize {
    match entry(id).2 {
        Field::Slider { steps, get, .. } => nearest(steps, get()),
        Field::Switch { get, .. } => usize::from(get()),
        Field::Stepper { get, .. } => get(),
        Field::Key(_) | Field::Reset => 0,
    }
}

pub(super) fn count(id: Id) -> usize {
    match entry(id).2 {
        Field::Slider { steps, .. } => steps.len(),
        Field::Switch { .. } => 2,
        Field::Stepper { names, .. } => names.len(),
        Field::Key(_) | Field::Reset => 0,
    }
}

pub(super) fn control(id: Id, shown: Option<usize>, listening: bool) -> Control {
    match entry(id).2 {
        Field::Slider { steps, decimals, get, .. } => {
            let value = shown.and_then(|i| steps.get(i).copied()).unwrap_or_else(get);
            let i = nearest(steps, value);
            let fraction = i as f32 / (steps.len() - 1) as f32;
            let value = if value == steps[i] {
                format!("{value:.decimals$}")
            } else {
                format!("{value:.6}").trim_end_matches('0').trim_end_matches('.').to_owned()
            };
            Control::Slider { value, fraction }
        }
        Field::Switch { get, .. } => Control::Switch(shown.map_or_else(get, |i| i != 0)),
        Field::Stepper { names, get, .. } => {
            let index = shown.unwrap_or_else(get).min(names.len() - 1);
            Control::Stepper { value: names[index].to_owned(), index, count: names.len() }
        }
        Field::Key(meta) => {
            let text = if listening {
                "Pressione uma tecla".to_owned()
            } else {
                meta.map_or_else(String::new, |m| mnk::format_binding(m.key))
            };
            Control::Key { text, listening }
        }
        Field::Reset => Control::Button("Restaurar".to_owned()),
    }
}

fn default_key(meta: &mnk::ControlMeta) -> &'static str {
    if meta.default_text == "none" { "(unbound)" } else { meta.default_text }
}

pub(super) fn default_text(id: Id) -> String {
    match entry(id).2 {
        Field::Slider { default, decimals, .. } => format!("{default:.decimals$}"),
        Field::Switch { default, .. } => if default { "ativado" } else { "desativado" }.to_owned(),
        Field::Stepper { default, names, .. } => names[default].to_owned(),
        Field::Key(Some(meta)) => default_key(meta).to_owned(),
        Field::Key(None) | Field::Reset => String::new(),
    }
}

pub(super) fn is_default(id: Id) -> bool {
    if !mnk::enabled() {
        return true;
    }
    match entry(id).2 {
        Field::Slider { default, get, .. } => get() == default,
        Field::Switch { default, get, .. } => get() == default,
        Field::Stepper { default, get, .. } => get() == default,
        Field::Key(Some(meta)) => mnk::format_binding(meta.key) == default_key(meta),
        Field::Key(None) | Field::Reset => true,
    }
}

pub(super) fn next_start(id: Id) -> bool {
    id == Id::PromptStyle || (id == Id::VehicleAutoCenter && !auto_center_hook_active())
}

pub(super) fn waits_for_start(id: Id, shown: Option<usize>) -> bool {
    let Some((prompts, auto_center)) = mnk::started_with() else { return false };
    let started = if id == Id::PromptStyle { prompts as usize } else { auto_center as usize };
    next_start(id) && shown.unwrap_or_else(|| index(id)) != started
}

pub(super) fn active() -> Result<(), &'static str> {
    mnk::enabled().then_some(()).ok_or("Controles de mouse e teclado estão desativados.")
}

fn save(id: Id, edit: impl FnOnce() -> Save) -> Result<(), String> {
    if fixed(id).is_some() {
        return Err("Uma variável de ambiente fixa este valor.".into());
    }
    if let Err(reason) = active() {
        tracing::warn!(?id, reason, "mouse and keyboard controls unavailable");
        return Err(reason.to_owned());
    }
    edit().map(|_| ()).map_err(|error| {
        tracing::warn!(?id, %error, file = ?mnk::bindings_path(), "could not save mouse and keyboard controls");
        "Não foi possível salvar em bindings.ini.".to_owned()
    })
}

pub(super) fn apply(id: Id, index: usize) -> Result<(), String> {
    save(id, || match entry(id).2 {
        Field::Slider { steps, set, .. } if index < steps.len() => set(steps[index]),
        Field::Switch { set, .. } if index < 2 => set(index != 0),
        Field::Stepper { names, set, .. } if index < names.len() => set(index),
        _ => Err(format!("invalid step {index}")),
    })
}

pub(super) fn reset(id: Id) -> Result<(), String> {
    save(id, || match entry(id).2 {
        Field::Slider { default, set, .. } => set(default),
        Field::Switch { default, set, .. } => set(default),
        Field::Stepper { default, set, .. } => set(default),
        Field::Key(Some(meta)) => mnk::reset_binding(meta),
        Field::Key(None) => Err("unknown key binding".to_owned()),
        Field::Reset => mnk::reset_defaults(),
    })
}

pub(super) fn bind(id: usize, vk: Option<u8>) -> Result<(), String> {
    save(Id::Bind(id), || {
        let meta = mnk::CONTROLS.get(id).ok_or("unknown key binding")?;
        mnk::set_binding(meta.key, vk)
    })
}
