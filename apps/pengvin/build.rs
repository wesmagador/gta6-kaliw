use std::path::Path;
use std::process::Command;

fn git(args: &[&str]) -> String {
    git_in(None, args)
}

fn git_in(root: Option<&Path>, args: &[&str]) -> String {
    let mut command = Command::new("git");
    if let Some(root) = root {
        command.arg("-C").arg(root);
    }
    command
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| String::from("unknown"))
}

/// Whether tracked files had uncommitted changes at build time (untracked ones are not watched), or `None`.
fn dirty(root: &Path) -> Option<bool> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["--no-optional-locks", "status", "--porcelain", "--untracked-files=no"])
        .output()
        .ok()?;
    output.status.success().then(|| !output.stdout.is_empty())
}

fn main() {
    let hash = git(&["rev-parse", "--short=8", "HEAD"]);
    let commit = git(&["rev-parse", "HEAD"]);
    let branch = git(&["rev-parse", "--abbrev-ref", "HEAD"]);
    let count = git(&["rev-list", "--count", "HEAD"]);
    let commit_date = git(&["log", "-1", "--format=%cs"]);

    let root = std::env::var_os("CARGO_MANIFEST_DIR")
        .map(|dir| Path::new(&dir).join("..").join(".."))
        .unwrap_or_else(|| Path::new(".").to_path_buf());
    // Baked beside the revision: a copied install has no tree to ask, and the tree it came from
    // may have moved on. `None` says git could not tell, which is not the same as clean.
    let dirty = match dirty(&root) {
        Some(true) => "Some(true)",
        Some(false) => "Some(false)",
        None => "None",
    };

    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("git.rs");
    std::fs::write(
        out,
        format!(
            "const GIT_HASH: &str = {hash:?};\nconst GIT_COMMIT: &str = {commit:?};\nconst GIT_BRANCH: &str = {branch:?};\nconst GIT_COUNT: &str = {count:?};\nconst COMMIT_DATE: &str = {commit_date:?};\nconst GIT_DIRTY: Option<bool> = {dirty};\n"
        ),
    )
    .unwrap();
    for file in ["HEAD", "logs/HEAD", "index"] {
        let path = git_in(
            Some(&root),
            &["rev-parse", "--path-format=absolute", "--git-path", file],
        );
        if path != "unknown" {
            println!("cargo:rerun-if-changed={path}");
        }
    }
    // An edit to anything the repository tracks changes the dirty state, and data outside the
    // workspace members (routes, first uses, patches) is built in too. The repository root itself
    // is not watched: it holds `target/`, which would rerun the build script on every build.
    let tracked = git_in(Some(&root), &["ls-tree", "--name-only", "HEAD"]);
    let entries: Vec<&str> = if tracked == "unknown" {
        vec!["apps", "crates", "Cargo.toml", "Cargo.lock"]
    } else {
        tracked.lines().collect()
    };
    for relative in entries {
        println!("cargo:rerun-if-changed={}", root.join(relative).display());
    }
}
