//! The mods in the folders of a run, and what switches one on or off. The native renderer's menu compiles this file as well
//! (`native/crates/hustler-pc/src/panels/mods.rs`): what differs between the two programs is in each one's `host`.
use std::{fs, path::{Path, PathBuf}, sync::OnceLock};

use super::{bindings, host};

#[derive(Default)]
struct Roots {
    native: Vec<PathBuf>,
    vise: Option<PathBuf>,
}

static ROOTS: OnceLock<Roots> = OnceLock::new();

pub(crate) fn configure(native: Vec<PathBuf>, vise: Option<PathBuf>) {
    let _ = ROOTS.set(Roots { native, vise });
    bindings::refresh_shortcuts(&inventory());
}

pub(crate) fn native_roots() -> &'static [PathBuf] {
    ROOTS.get().map_or(&[], |roots| &roots.native)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Native,
    Plugin,
    Script,
}

#[derive(Debug, Clone)]
pub(super) struct Entry {
    pub(super) name: String,
    pub(super) kind: Kind,
    pub(super) root: PathBuf,
    pub(super) active: bool,
    pub(super) parked: PathBuf,
    pub(super) source: String,
    pub(super) conflict: bool,
    pub(super) key: Option<bindings::Hotkey>,
    pub(super) combo: u32,
}

impl Entry {
    fn live(&self) -> PathBuf {
        self.root.join(&self.name)
    }

    pub(super) fn id(&self) -> String {
        self.live().to_string_lossy().to_ascii_lowercase()
    }

    pub(super) fn stage(&mut self, enable: bool) -> Result<(), String> {
        if self.active == enable {
            return Ok(());
        }
        if self.conflict {
            return Err("Há duas cópias nesta pasta. Resolva o conflito antes de alterar.".into());
        }
        let live = self.live();
        let (from, to) = if enable { (&self.parked, &live) } else { (&live, &self.parked) };
        let dir = to.parent().ok_or("Pasta inválida.")?;
        if !plain(&self.root, true) || !plain(from, false) {
            return Err("O mod mudou no disco. Reabra Mods para atualizar a lista.".into());
        }
        if !dir.exists() {
            fs::create_dir(dir).map_err(|e| format!("Falha ao criar a pasta: {e}"))?;
        }
        if !plain(dir, true) || !plain(from.parent().unwrap(), true) || to.try_exists().unwrap_or(true) {
            return Err("Destino ocupado ou pasta redirecionada. Nenhum arquivo substituído.".into());
        }
        // Windows rename refuses to replace an existing destination. Do not
        // unload a running library or change its extension inside the loader.
        fs::rename(from, to).map_err(|e| format!("Não foi possível mover o mod: {e}"))?;
        self.active = enable;
        Ok(())
    }
}

pub(super) fn plain(path: &Path, dir: bool) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else { return false };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 { return false }
    }
    if dir { meta.is_dir() } else { meta.is_file() }
}

pub(super) fn folder(root: &Path, kind: Kind, source: &str, out: &mut Vec<Entry>) {
    if !plain(root, true) { return }
    let start = out.len();
    for parked in [false, true] {
        if parked && kind == Kind::Native { continue }
        let dir = if parked { root.join(".disabled") } else { root.to_owned() };
        if !plain(&dir, true) { continue }
        let Ok(files) = fs::read_dir(&dir) else { continue };
        for file in files.flatten() {
            let Ok(original) = file.file_name().into_string() else { continue };
            let lower = original.to_ascii_lowercase();
            let suffix = [".off", ".disabled"].into_iter().find(|ext| lower.ends_with(ext));
            if parked && suffix.is_some() { continue }
            let name = &original[..original.len() - suffix.map_or(0, str::len)];
            let Some((stem, ext)) = name.rsplit_once('.') else { continue };
            let ext = ext.to_ascii_lowercase();
            let valid = match kind {
                Kind::Native => matches!(ext.as_str(), "dll" | "asi"),
                Kind::Plugin => ext == "asi",
                Kind::Script => ext == "luau",
            };
            if !valid || stem.is_empty() || stem.starts_with('.') || !plain(&file.path(), false) { continue }
            let active = !parked && suffix.is_none();
            let disabled = if !active {
                file.path()
            } else if kind == Kind::Native {
                root.join(format!("{name}.disabled"))
            } else {
                root.join(".disabled").join(name)
            };
            let key = bindings::discover(root, stem, kind);
            out.push(Entry {
                name: name.into(), root: root.into(), kind, active, parked: disabled,
                source: source.into(), conflict: false, key, combo: 0,
            });
        }
    }
    for i in start..out.len() {
        out[i].conflict = (start..out.len()).any(|j| i != j && out[i].name.eq_ignore_ascii_case(&out[j].name));
    }
}

pub(super) fn inventory() -> Vec<Entry> {
    let Some(roots) = ROOTS.get() else { return Vec::new() };
    let mut list = Vec::new();
    for path in &roots.native {
        let source = match path.parent().and_then(Path::file_name).and_then(|p| p.to_str()) {
            Some(p) if p.eq_ignore_ascii_case("vodka") => "Vodka",
            _ if host::home().map(|p| p.join("mods")).as_ref() == Some(path) => "Kaliw",
            _ => "Externo",
        };
        folder(path, Kind::Native, source, &mut list);
    }
    if let Some(base) = &roots.vise {
        let ini = fs::read_to_string(base.join("vise.ini")).unwrap_or_default();
        for (key, default, kind, source) in [
            ("plugins_dir", "plugins", Kind::Plugin, "VISE"),
            ("scripts_dir", "scripts", Kind::Script, "Luau"),
        ] {
            let value = bindings::value(&ini, key).unwrap_or(default);
            let sub = Path::new(value);
            if !sub.components().all(|p| matches!(p, std::path::Component::Normal(_))) || sub.as_os_str().is_empty() {
                continue;
            }
            folder(&base.join(sub), kind, source, &mut list);
        }
    }
    // Keep plugins with a known menu shortcut first in the binding tabs.
    // Use the same stable order on every page to retain selection.
    list.sort_by_cached_key(|e| (e.key.is_none(), e.name.to_ascii_lowercase(), e.id()));
    let combos = bindings::saved();
    for entry in &mut list {
        entry.combo = combos.get(&entry.id()).copied().unwrap_or_default();
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_and_vise_round_trip_while_preserving_unrelated_files() {
        let root = std::env::temp_dir().join(format!("kaliw-mods-test-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        for (kind, file, parked) in [
            (Kind::Native, "Example.dll", "Example.dll.disabled"),
            (Kind::Plugin, "Example.asi", ".disabled/Example.asi"),
            (Kind::Script, "Example.luau", ".disabled/Example.luau"),
        ] {
            let path = root.join(file);
            fs::write(&path, "fixture").unwrap();
            let mut list = Vec::new();
            folder(&root, kind, "Kaliw", &mut list);
            let entry = list.iter_mut().find(|m| m.name == file).unwrap();
            entry.stage(false).unwrap();
            assert!(!path.exists() && root.join(parked).is_file());
            fs::write(&path, "outra cópia").unwrap();
            assert!(entry.stage(true).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), "outra cópia");
            fs::remove_file(&path).unwrap();
            entry.stage(true).unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), "fixture");
        }
        fs::remove_dir_all(root).unwrap();
    }
}
