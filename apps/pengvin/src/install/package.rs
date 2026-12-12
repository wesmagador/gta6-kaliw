use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use super::{Updated, installed, short};
use crate::run::Reporter;
use crate::run::failure::{At, Failure};
use crate::setup::tool;

const REPO: &str = "lobomfz/PengVIn";
const ASSET: &str = "pengvin-linux-x86_64";

struct Release {
    commit: String,
    sha256: String,
    delta: Option<(String, String)>,
}

fn download(suffix: &str, path: Option<&Path>, reporter: Option<&Reporter>) -> Result<String, Failure> {
    let asset = format!("{ASSET}{suffix}");
    let mut curl = Command::new("curl");
    curl.args(["-fsSL", "--proto", "=https", "--connect-timeout", "10", "--max-time", if path.is_some() { "600" } else { "20" }])
        .arg(format!("https://github.com/{REPO}/releases/latest/download/{asset}"));
    let mut gh = Command::new("gh");
    gh.args(["release", "download", "-R", REPO, "-p", &asset, "--clobber"])
        .env("GH_HOST", "github.com")
        .env("GH_PROMPT_DISABLED", "1");
    let fetch = |mut command: Command| match (path, reporter) {
        (Some(path), Some(reporter)) => {
            command.arg("--output").arg(path);
            tool::shows(command, reporter).map(|_| String::new())
        }
        _ => tool::output(command),
    };
    if path.is_none() {
        gh.args(["--output", "-"]);
    }
    fetch(gh).or_else(|_| fetch(curl)).map_err(Failure::Fetch)
}

fn latest() -> Result<Release, Failure> {
    let manifest = download(".txt", None, None)?;
    let fields = manifest.split_whitespace().collect::<Vec<_>>();
    let valid = |value: &str, len| value.len() == len && value.bytes().all(|byte| byte.is_ascii_hexdigit());
    let invalid = || Failure::Fetch("Invalid release manifest".into());
    let [commit, sha256, base, patch] = fields.as_slice() else { return Err(invalid()) };
    if !valid(commit, 40) || !valid(sha256, 64) {
        return Err(invalid());
    }
    let delta = match (*base, *patch) {
        ("-", "-") => None,
        (base, patch) if valid(base, 64) && valid(patch, 64) => Some((base.to_owned(), patch.to_owned())),
        _ => return Err(invalid()),
    };
    Ok(Release { commit: short(commit).to_owned(), sha256: (*sha256).to_owned(), delta })
}

pub fn available() -> Result<Option<String>, Failure> {
    let release = latest()?;
    Ok((!installed().is_some_and(|current| current.commit == release.commit)).then_some(release.commit))
}

fn matches(file: &Path, digest: &str) -> bool {
    tool::sha256_of(file).is_ok_and(|actual| actual == digest)
}

fn apply(release: &Release, current: &Path, output: &Path, reporter: &Reporter) -> bool {
    let Some((base, digest)) = &release.delta else { return false };
    if !matches(current, base) {
        return false;
    }
    let patch = output.with_extension("zst");
    if download(".zst", Some(&patch), Some(reporter)).is_err() || !matches(&patch, digest) {
        return false;
    }
    let mut zstd = Command::new("zstd");
    let mut from = std::ffi::OsString::from("--patch-from=");
    from.push(current);
    zstd.args(["-dq", "--long=30"]).arg(from).arg(patch).arg("-o").arg(output);
    tool::shows(zstd, reporter).is_ok() && matches(output, &release.sha256)
}

pub fn update(reporter: &Reporter) -> Result<Updated, Failure> {
    let release = latest()?;
    let current = installed().ok_or_else(super::unmanaged)?;
    if current.commit == release.commit {
        return Ok(Updated::Already(release.commit));
    }
    let dir = tempfile::tempdir_in(pengvin_core::paths::data_home()).at("update folder")?;
    let exe = dir.path().join("pengvin");
    reporter.note("update: downloading PengVIn");
    if !apply(&release, &current.exe, &exe, reporter) {
        download("", Some(&exe), Some(reporter))?;
        if !matches(&exe, &release.sha256) {
            return Err(Failure::Fetch("Update checksum mismatch".into()));
        }
    }
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).at(exe.display())?;
    let mut install = Command::new(&exe);
    install.arg("install");
    tool::shows(install, reporter).map_err(Failure::Build)?;
    Ok(Updated::To(release.commit))
}
