//! `kaliw.env` beside the executable: `LARP_` switches for this run, one
//! `NAME=value` a line, `#` before a remark. Launchers know no switches of
//! ours, and with the file a comparison needs no new build. What the
//! environment already sets wins. No file, no change.

use std::ffi::OsString;

/// The switches in `text`, in order. Other names are not ours to set.
fn switches(text: &str) -> Vec<(&str, &str)> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(name, value)| (name.trim(), value.trim()))
        .filter(|(name, value)| {
            name.strip_prefix("LARP_").is_some_and(|rest| {
                !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
            }) && !value.contains('\0')
        })
        .collect()
}

/// The first of each name that `set` does not already have.
fn missing<'a>(found: Vec<(&'a str, &'a str)>, set: impl Fn(&str) -> Option<OsString>) -> Vec<(&'a str, &'a str)> {
    let mut taken: Vec<(&str, &str)> = Vec::new();
    for (name, value) in found {
        if set(name).is_none() && !taken.iter().any(|(n, _)| *n == name) {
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
    let Some(text) = std::env::current_exe()
        .ok()
        .and_then(|exe| std::fs::read_to_string(exe.with_file_name("kaliw.env")).ok())
    else {
        return Vec::new();
    };
    missing(switches(&text), |name| std::env::var_os(name))
        .into_iter()
        .map(|(name, value)| {
            // SAFETY: the caller's promise, and no NUL or `=` in the name.
            unsafe { std::env::set_var(name, value) };
            format!("{name}={value}")
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{missing, switches};

    #[test]
    fn only_our_switches_are_read_and_the_environment_wins() {
        let text = "\u{feff}# a test\r\nLARP_CARD_TIMES=1\r\n PATH=C:\\x\nLARP_=1\nlarp_low=1\nLARP_NO_MODS = 1 \n#LARP_RT=off\nLARP_CARD_TIMES=0\nnothing\nLARP_X=a=b\n";
        let found = switches(text);
        assert_eq!(
            found,
            [("LARP_CARD_TIMES", "1"), ("LARP_NO_MODS", "1"), ("LARP_CARD_TIMES", "0"), ("LARP_X", "a=b")]
        );
        let new = missing(found, |name| (name == "LARP_NO_MODS").then(|| "0".into()));
        assert_eq!(new, [("LARP_CARD_TIMES", "1"), ("LARP_X", "a=b")]);
    }
}
