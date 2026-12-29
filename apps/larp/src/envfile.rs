//! `gta6.env` (or `kaliw.env`, its old name) beside the executable: switches
//! for this run, one `NAME=value` a line, `#` before a remark. A name begins
//! with `GTA6_`, or with `LARP_` as mods, VI:MP and launchers know it. The
//! environment may use either name too. Launchers know no switches of
//! ours, and with the file a comparison needs no new build. What the
//! environment already sets wins. No file, no change.

use std::ffi::OsString;

/// The switches in `text`, in order. Other names are not ours to set.
fn switches(text: &str) -> Vec<(String, &str)> {
    text.lines()
        .map(|line| line.trim_start_matches('\u{feff}').trim())
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .filter_map(|(name, value)| {
            let (name, value) = (name.trim(), value.trim());
            let rest = name.strip_prefix("GTA6_").or_else(|| name.strip_prefix("LARP_"))?;
            (!rest.is_empty() && rest.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_') && !value.contains('\0'))
                .then(|| (format!("LARP_{rest}"), value))
        })
        .collect()
}

/// The first of each name that `set` does not already have.
fn missing<'a>(found: Vec<(String, &'a str)>, set: impl Fn(&str) -> Option<OsString>) -> Vec<(String, &'a str)> {
    let mut taken: Vec<(String, &str)> = Vec::new();
    for (name, value) in found {
        if set(&name).is_none() && !taken.iter().any(|(n, _)| *n == name) {
            taken.push((name, value));
        }
    }
    taken
}

/// Sets the file's switches and returns them for the log, which reads its own
/// from the environment and so starts after this.
///
/// # Safety
/// Call it first in `main`: no other thread may read or write the environment.
pub unsafe fn apply() -> Vec<String> {
    let named: Vec<(String, OsString)> = std::env::vars_os()
        .filter_map(|(name, value)| Some((format!("LARP_{}", name.to_str()?.strip_prefix("GTA6_")?), value)))
        .collect();
    for (name, value) in named {
        if std::env::var_os(&name).is_none() {
            // SAFETY: the caller's promise; a variable's name has no NUL or `=`.
            unsafe { std::env::set_var(name, value) };
        }
    }
    let read = |name: &str| std::fs::read_to_string(std::env::current_exe().ok()?.with_file_name(name)).ok();
    let text = ["gta6.env", "kaliw.env"].into_iter().filter_map(read).collect::<Vec<_>>().join("\n");
    missing(switches(&text), |name| std::env::var_os(name))
        .into_iter()
        .map(|(name, value)| {
            // SAFETY: the caller's promise, and no NUL or `=` in the name.
            unsafe { std::env::set_var(&name, value) };
            format!("{name}={value}")
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{missing, switches};

    #[test]
    fn only_our_switches_are_read_and_the_environment_wins() {
        let text = "\u{feff}# a test\r\nLARP_CARD_TIMES=1\r\n PATH=C:\\x\nLARP_=1\nlarp_low=1\nLARP_NO_MODS = 1 \n#LARP_RT=off\nLARP_CARD_TIMES=0\nnothing\nGTA6_X=a=b\n";
        let found = switches(text);
        assert_eq!(
            found,
            [("LARP_CARD_TIMES", "1"), ("LARP_NO_MODS", "1"), ("LARP_CARD_TIMES", "0"), ("LARP_X", "a=b")].map(|(n, v)| (n.to_owned(), v))
        );
        let new = missing(found, |name| (name == "LARP_NO_MODS").then(|| "0".into()));
        assert_eq!(new, [("LARP_CARD_TIMES", "1"), ("LARP_X", "a=b")].map(|(n, v)| (n.to_owned(), v)));
    }
}
