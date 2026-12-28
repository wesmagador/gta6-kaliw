//! The settings menu (Pause -> "Configurações Avançadas" / F10):
//! what it shows, how it is drawn in the GTA VI pause-menu visual style,
//! and what lies under the pointer.

use crate::canvas::Picture;
use crate::geometry::{Point, Size};
use crate::theme::Theme;
use crate::{KeyHint, Limiter, Vram};

mod draw;
mod layout;
/// The menu's colours, for [`crate::loading`].
pub(crate) mod look {
    pub(crate) use super::layout::{DIM, INK, IVORY, PINK, PLUM_BL, PLUM_BR, PLUM_TL, PLUM_TR, WHITE};
}
#[cfg(test)]
mod tests;

/// The full-screen 16:9 reference design size, matching GTA VI's pause menu.
pub const SIZE: Size = Size::new(1920.0, 1080.0);

/// Which device glyphs the footer prompts and tab badges display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InputPrompt {
    #[default]
    KeyboardMouse,
    Xbox,
    PlayStation,
}

/// Full-screen confirmation prompt (e.g. resetting all options in a tab).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResetPrompt {
    pub title: String,
    pub body: String,
    pub yes: String,
    pub no: String,
}

/// The full-screen panels that share this layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Screen {
    #[default]
    Settings,
    Mods,
    Online,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SettingsView {
    /// The paused game already has a menu drawn underneath this layer.
    pub from_pause: bool,
    /// Which of the pause-menu entries this screen belongs to.
    pub screen: Screen,
    pub version: String,
    pub tabs: Vec<String>,
    pub tab: usize,
    pub limiter: Option<Limiter>,
    pub fps: Option<f32>,
    pub vram: Option<Vram>,
    pub rows: Vec<Row>,
    /// The index in `rows` of the selected setting.
    pub selected: usize,
    /// How far the list is scrolled, in design units.
    pub scroll: f32,
    pub info: Info,
    /// What just happened: "Modo de upscaling: Equilibrado".
    pub status: Option<Status>,
    pub hints: Vec<KeyHint>,
    /// What the pointer is on, to light it.
    pub hover: Option<Target>,
    /// Active input device for footer/tab glyphs.
    pub prompt: InputPrompt,
    /// When `Some`, shows the full-screen reset confirmation dialog.
    pub ask_reset: Option<ResetPrompt>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    /// `major` starts a part of the page, with a subtle divider above.
    Heading { title: String, note: Option<String>, major: bool },
    Setting(Setting),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Setting {
    pub label: String,
    pub control: Control,
    /// Differs from its default.
    pub changed: bool,
    /// "Reiniciar", "Ambiente", etc.
    pub tag: Option<Tag>,
}

/// A short note beside a setting's label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub text: String,
    /// The choice does not do what it says, shown in the warning colour.
    pub warn: bool,
}

impl From<&str> for Tag {
    fn from(text: &str) -> Self {
        Tag { text: text.into(), warn: false }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Control {
    Stepper { value: String, index: usize, count: usize },
    Switch(bool),
    Slider { value: String, fraction: f32 },
    Key { text: String, listening: bool },
    Button(String),
    /// Shown, not changeable here.
    Fixed(String),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Info {
    pub title: String,
    /// What to do about a choice that does not work, above the description.
    pub notice: Option<String>,
    pub about: String,
    /// "Aplica" "Agora", "Padrão" "Ativado".
    pub facts: Vec<(String, String)>,
    /// Optional "Padrão: ..." line shown at the top of the Opções list.
    pub default_label: Option<String>,
    /// Selectable choices shown under "Opções"; `true` marks the current value.
    pub options: Vec<(String, bool)>,
    /// Pink status/apply line, e.g. "Passa a valer imediatamente."
    pub apply_note: Option<String>,
    /// Explanatory note shown below the pink apply line.
    pub footnote: Option<String>,
    /// Offers "Restaurar padrão".
    pub reset: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub text: String,
    /// Something went wrong.
    pub problem: bool,
}

/// What the pointer is on. Rows are indices in [`SettingsView::rows`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Target {
    Tab(usize),
    PrevTab,
    NextTab,
    Close,
    /// A setting's row, beside its control.
    Row(usize),
    Previous(usize),
    Next(usize),
    Switch(usize),
    /// A slider, and the fraction the pointer means.
    Slider(usize, f32),
    /// A key binding or a button.
    Press(usize),
    /// A clickable choice inside the right-hand "Opções" list.
    OptionChoice(usize),
    Reset,
    ResetTab,
    ConfirmSelection,
    CancelReset,
    /// The scroll bar, and the scroll the pointer means.
    Scrollbar(f32),
}

impl SettingsView {
    pub fn draw(&self, theme: &Theme, scale: f32) -> Picture {
        self.draw_with_opacity(theme, scale, 82)
    }

    pub fn draw_with_opacity(&self, theme: &Theme, scale: f32, opacity: u32) -> Picture {
        draw::panel(self, theme, scale, opacity)
    }

    /// What is at `at`, in design units from the top left corner (`0..1920, 0..1080`).
    pub fn target(&self, at: Point) -> Option<Target> {
        layout::target(self, at)
    }

    /// The fraction a pointer at `at` means on the slider of `row`, also
    /// when it has left the row during a drag.
    pub fn slider_fraction(&self, row: usize, at: Point) -> f32 {
        match self.rows.get(row) {
            Some(Row::Setting(setting)) if matches!(setting.control, Control::Slider { .. }) => {
                let rect = layout::control_rect(&setting.control, at.y);
                layout::slider_fraction(rect, at.x)
            }
            _ => 0.0,
        }
    }

    /// The scroll a pointer at `at` means while the scroll bar is dragged.
    pub fn scroll_at(&self, at: Point) -> f32 {
        layout::List::new(self).scroll_at(at)
    }

    /// The furthest the list scrolls.
    pub fn scroll_most(&self) -> f32 {
        layout::List::new(self).most
    }

    /// The scroll nearest to the present one that shows `row` whole, with
    /// its heading when it is the first under one.
    pub fn scroll_to(&self, row: usize) -> f32 {
        layout::List::new(self).scroll_to(row)
    }
}
