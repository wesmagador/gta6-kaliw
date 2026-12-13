use std::path::{Path, PathBuf};
use std::process::Command;

use pengvin_hle::modules::fidelityfx::{DLL, FRAMEGEN_DLL};

use super::tool;
use crate::run::Reporter;
use crate::run::failure::{At, Failure};
use crate::settings::Settings;

const FSR: &str = "https://raw.githubusercontent.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK/7539ae8b6568ad29ed78a753404351daf3b5cca7/Kits/FidelityFX";
const CURL: [tool::Need; 1] = [tool::tool("curl", "curl", "curl", "curl")];

struct Piece {
    name: &'static str,
    folder: &'static str,
    sha256: &'static str,
}

const AMD: [Piece; 3] = [
    Piece {
        name: DLL,
        folder: "signedbin",
        sha256: "4a7e895af6e0b615d40a84d59eb8c2b1054ad91cdd0c739567940270d51bdab7",
    },
    Piece {
        name: FRAMEGEN_DLL,
        folder: "signedbin",
        sha256: "d002dabff8c5e71eaa715fc99438cd4dc81230262a7897b16bc402efec3498b4",
    },
    Piece {
        name: "license.md",
        folder: "docs",
        sha256: "32357259b965d6a8001e9e508ba60eda6034027c5923a7d226ffbaff813c2bfb",
    },
];

const XESS: &str = "https://raw.githubusercontent.com/intel/xess/8fe81bdbbaf00b3c1b733fd0d830c333dc84e6f0";
const INTEL: [Piece; 3] = [
    Piece {
        name: "LICENSE.txt",
        folder: "",
        sha256: "784be42c39a4a4d03cf85d88e15e59d75828fca773ce45b8dbfffbd7eaf208df",
    },
    Piece {
        name: "third-party-programs.txt",
        folder: "",
        sha256: "e8d8899dbfc4de0e8ca25560be9358e03c1405d7c956d20a1838c3c709b9b51c",
    },
    Piece {
        name: pengvin_hle::modules::fidelityfx::xess::DLL,
        folder: "bin",
        sha256: "251659dd84a3e84de67c886a4186e01f3eca49b00641906fe38bb6b807e5d5b7",
    },
];

pub fn verified(path: &Path, digest: &str) -> bool {
    use std::collections::HashMap;
    use std::os::unix::fs::MetadataExt;
    use std::sync::{LazyLock, Mutex};
    type Identity = (u64, u64, i64, i64, u64);
    static HASHES: LazyLock<Mutex<HashMap<PathBuf, (Identity, String)>>> = LazyLock::new(Default::default);
    let Ok(m) = path.metadata() else { return false };
    if !m.is_file() {
        return false;
    }
    let id = (m.dev(), m.ino(), m.ctime(), m.ctime_nsec(), m.len());
    let mut hashes = HASHES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((old, hash)) = hashes.get(path)
        && *old == id
    {
        return hash == digest;
    }
    let Ok(hash) = tool::sha256_of(path) else {
        return false;
    };
    let matches = hash == digest;
    hashes.insert(path.to_owned(), (id, hash));
    matches
}

pub fn fetch(url: &str, digest: &str, path: &Path, reporter: &Reporter) -> Result<(), Failure> {
    tool::require("download", &CURL)?;
    let mut curl = Command::new("curl");
    curl.args([
        "-q",
        "-fL",
        "--proto",
        "=https",
        "--retry",
        "3",
        "--connect-timeout",
        "30",
        if reporter.terminal() { "-#" } else { "-sS" },
        "-o",
    ])
    .arg(path)
    .arg(url);
    tool::shows(&mut curl, reporter).map_err(Failure::Fetch)?;
    if tool::sha256_of(path).at(path.display())? != digest {
        return Err(Failure::Fetch(format!("SHA-256 mismatch for {url}")));
    }
    Ok(())
}

pub struct Sdk {
    dir: PathBuf,
    name: &'static str,
    url: &'static str,
    pieces: &'static [Piece],
}

impl Sdk {
    pub fn fsr4(settings: &Settings) -> Self {
        Self {
            dir: settings.paths.fsr4(),
            name: "AMD FSR",
            url: FSR,
            pieces: &AMD,
        }
    }

    pub fn xess(settings: &Settings) -> Self {
        Self {
            dir: settings.paths.xess(),
            name: "Intel XeSS",
            url: XESS,
            pieces: &INTEL,
        }
    }

    fn lacking(&self) -> impl Iterator<Item = &'static Piece> + '_ {
        self.pieces
            .iter()
            .filter(|p| !verified(&self.dir.join(p.name), p.sha256))
    }

    pub fn installed(&self) -> bool {
        self.lacking().next().is_none()
    }

    pub fn plan(&self) -> String {
        let names: Vec<_> = self.lacking().map(|piece| piece.name).collect();
        if names.is_empty() {
            return format!("current in {}", self.dir.display());
        }
        let text = format!("would fetch {} into {}", names.join(", "), self.dir.display());
        match tool::missing(&CURL) {
            Some(missing) => format!("{text}\n{missing}"),
            None => text,
        }
    }

    pub fn run(&self, reporter: &Reporter) -> Result<(), Failure> {
        let missing: Vec<_> = self.lacking().collect();
        if missing.is_empty() {
            reporter.note(&format!("{}: current in {}", self.name, self.dir.display()));
            return Ok(());
        }
        std::fs::create_dir_all(&self.dir).at(self.dir.display())?;
        let staging = tempfile::tempdir_in(&self.dir).at(self.dir.display())?;
        reporter.installing(&format!("Downloading {}…", self.name));
        for p in &missing {
            let relative = if p.folder.is_empty() {
                p.name.to_owned()
            } else {
                format!("{}/{}", p.folder, p.name)
            };
            let url = format!("{}/{relative}", self.url);
            reporter.note(&format!("{}: downloading {}", self.name, p.name));
            fetch(&url, p.sha256, &staging.path().join(p.name), reporter)?;
        }
        if crate::run::child::stopped() {
            return Err(Failure::Tool("Installation cancelled".into()));
        }
        for p in missing {
            let to = self.dir.join(p.name);
            std::fs::rename(staging.path().join(p.name), &to).at(to.display())?;
        }
        reporter.note(&format!("{}: installed in {}", self.name, self.dir.display()));
        Ok(())
    }
}
