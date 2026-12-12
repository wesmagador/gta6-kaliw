#!/bin/bash
set -euo pipefail

rid=z2K8fticzSEZb5PF9YDFk2GHY3V3b
export GIT_TERMINAL_PROMPT=0 GIT_NO_REPLACE_OBJECTS=1
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_OBJECT_DIRECTORY GIT_ALTERNATE_OBJECT_DIRECTORIES GIT_COMMON_DIR GIT_NAMESPACE

stop() {
  printf '%s\n' "$1" >&2
  exit "${2:-12}"
}

step() {
  printf '\n==> %s\n' "$1"
}

require_build_tools() {
  if ! command -v cc >/dev/null; then
    local id
    for id in $(. /etc/os-release && echo "${ID:-} ${ID_LIKE:-}"); do
      case $id in
        arch | cachyos | manjaro | endeavouros) stop "Install GCC first: sudo pacman -S --needed gcc" ;;
        fedora | nobara | rhel | centos) stop "Install GCC first: sudo dnf install gcc" ;;
        debian | ubuntu | linuxmint | pop) stop "Install GCC first: sudo apt install gcc" ;;
      esac
    done
    stop "Install a C compiler first."
  fi
  if ! command -v rustup >/dev/null || ! command -v cargo >/dev/null; then
    stop "Install Rustup first: https://rustup.rs"
  fi
}

fetch_release() {
  local output retries=0
  until output=$(timeout --foreground -k 3 35 rad "$@" 2>&1); do
    [[ $output == *'no candidate seeds'* ]] || stop "${output:-Could not fetch PengVIn from Radicle.}" 20
    (( retries < 12 )) || stop "No PengVIn seed is reachable. Check your connections with 'rad node status' and try again." 20
    if (( retries == 0 )); then
      printf 'Waiting for Radicle to find a PengVIn seed…\n' >&2
    fi
    ((++retries))
    timeout -k 1 5 rad node events 2>/dev/null | grep -Fm1 "rad:$rid" >/dev/null || :
  done
}

sync_release() {
  command -v rad >/dev/null || stop "Install Radicle to get PengVIn updates."
  rad node status --only nid >/dev/null 2>&1 || stop "Start Radicle with 'rad node start'."
  local fresh=false
  if [[ $mode != --check && ! -e $src ]]; then
    fetch_release clone --signed-refs-feature-level parent "rad:$rid" "$src"
    fresh=true
  fi
  if [[ $fresh == false || $mode != install || -e $data/current ]]; then
    fetch_release sync --fetch --signed-refs-feature-level parent "rad:$rid"
  fi
  local ref
  ref=$(git ls-remote --exit-code "rad://$rid" refs/heads/main) || stop "Radicle has no main branch for PengVIn." 20
  release=${ref%%[[:space:]]*}
  [[ $release =~ ^[a-f0-9]{40}$ ]] || stop "Invalid Radicle revision." 20
}

fetch_source() {
  if ! git -C "$src" cat-file -e "$release^{commit}" 2>/dev/null; then
    git -C "$src" -c fetch.fsckObjects=true fetch -q --no-tags --no-write-fetch-head --no-recurse-submodules \
      "rad://$rid" "$release" || stop "Could not read the signed source from Radicle." 20
  fi
  if git -C "$src" rev-parse --verify -q HEAD >/dev/null; then
    git -C "$src" merge-base --is-ancestor HEAD "$release" || stop "The release would roll back or replace your source history." 30
  fi
}

build_release() {
  require_build_tools
  local changes
  changes=$(git -C "$src" status --porcelain --untracked-files=normal) || stop "Cannot inspect $src" 30
  [[ -z $changes ]] || stop "Save your changes in $src before updating." 30
  git -C "$src" checkout -q --no-overwrite-ignore --detach "$release" || stop "Cannot check out the signed source." 30
  step "Building PengVIn"
  (cd "$src" && CARGO_TARGET_DIR=$src/target cargo build --release --locked -p pengvin) || stop "Build failed." 40
  "$src/target/release/pengvin" install || stop "Installation failed." 40
}

installed() {
  local current
  current=$(readlink -f "$data/current") || return 1
  [[ -x $pengvin && ${current##*/} == "${release:0:12}-"* ]] &&
    [[ $(git -C "$src" rev-parse --verify -q HEAD) == "$release" ]]
}

main() {
  [[ $(uname -sm) == 'Linux x86_64' ]] || stop "PengVIn runs on x86-64 Linux, and this is $(uname -sm)"
  [[ $(id -u) != 0 ]] || stop "Run this as your own user, not as root."
  local data=${XDG_DATA_HOME:-}
  [[ $data == /* ]] || data=$HOME/.local/share
  data=$data/PengVIn
  local src=$data/src pengvin=$data/current/pengvin mode=${1:-install} tool release
  PATH=${RAD_HOME:-$HOME/.radicle}/bin:${CARGO_HOME:-$HOME/.cargo}/bin:$PATH
  for tool in git timeout flock; do
    command -v "$tool" >/dev/null || stop "Install $tool first."
  done
  mkdir -p "$data"
  if [[ $mode != --check ]]; then
    exec 9>>"$data/update.lock"
    flock -n 9 || stop "Another update is running." 14
  fi
  sync_release
  if [[ $mode == --check ]]; then
    if [[ -d $src/.git ]]; then fetch_source; fi
    echo "$release"
    return
  fi
  [[ -d $src/.git ]] || stop "Not a Git checkout: $src" 30
  fetch_source
  if ! installed; then
    build_release
    installed || stop "The installed version does not match the signed release." 40
  fi
  [[ $mode == install ]] || return 0
  exec 9>&-
  if [[ -n ${WAYLAND_DISPLAY:-}${DISPLAY:-} ]]; then
    setsid -f "$pengvin" gui </dev/null >/dev/null 2>&1
    step "PengVIn is open, and it is in your application menu from now on"
  else
    step "PengVIn is in your application menu"
  fi
}

main "$@"
