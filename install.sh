#!/bin/bash
set -euo pipefail

rid=z2K8fticzSEZb5PF9YDFk2GHY3V3b
seed=https://iris.radicle.network

needs=(
  "git|git|git|git"
  "cc|gcc|gcc|gcc"
)

stop() {
  printf 'PengVIn install: %s\n' "$1" >&2
  exit 1
}

step() {
  printf '\n==> %s\n' "$1"
}

family() {
  local id
  [ -r /etc/os-release ] || return 0
  for id in $(. /etc/os-release && echo "${ID:-} ${ID_LIKE:-}"); do
    case $id in
      arch | cachyos | manjaro | endeavouros) echo arch && return ;;
      fedora | nobara | rhel | centos) echo fedora && return ;;
      debian | ubuntu | linuxmint | pop) echo debian && return ;;
    esac
  done
}

missing() {
  local need what arch fedora debian
  local lacking=() on_arch=() on_fedora=() on_debian=()
  for need in "${needs[@]}"; do
    IFS='|' read -r what arch fedora debian <<<"$need"
    command -v "$what" >/dev/null && continue
    lacking+=("$what")
    on_arch+=("$arch")
    on_fedora+=("$fedora")
    on_debian+=("$debian")
  done
  if [ ${#lacking[@]} -gt 0 ]; then
    local names
    names=$(printf ', %s' "${lacking[@]}")
    echo "install first: ${names#, }"
    case $(family) in
      arch) echo "  sudo pacman -S --needed ${on_arch[*]}" ;;
      fedora) echo "  sudo dnf install ${on_fedora[*]}" ;;
      debian) echo "  sudo apt install ${on_debian[*]}" ;;
      *)
        echo "  Arch: ${on_arch[*]}"
        echo "  Fedora: ${on_fedora[*]}"
        echo "  Debian or Ubuntu: ${on_debian[*]}"
        ;;
    esac
  fi
  if ! command -v rustup >/dev/null || ! command -v cargo >/dev/null; then
    echo "install first: rustup, from https://rustup.rs"
  fi
}

asset() {
  local repo=lobomfz/PengVIn
  if command -v gh >/dev/null && GH_HOST=github.com GH_PROMPT_DISABLED=1 gh release download -R "$repo" -p "$1" --clobber -O "$2" 2>/dev/null; then
    return 0
  fi
  curl --proto '=https' --connect-timeout 10 -fsSL "https://github.com/$repo/releases/latest/download/$1" -o "$2"
}

package() (
  local file=pengvin-linux-x86_64 tmp commit digest base patch
  mkdir -p "$1" || exit 2
  tmp=$(mktemp -d "$1/package.XXXXXXXX") || exit 2
  trap 'rm -rf "$tmp"' EXIT
  asset "$file.txt" "$tmp/manifest" 2>/dev/null || exit 1
  read -r commit digest base patch < "$tmp/manifest" || exit 2
  [[ $commit =~ ^[a-f0-9]{40}$ && $digest =~ ^[a-f0-9]{64}$ ]] || exit 2
  step "Downloading PengVIn"
  asset "$file" "$tmp/$file" || exit 2
  (cd "$tmp" && printf '%s  %s\n' "$digest" "$file" | sha256sum --check --status) || exit 2
  chmod +x "$tmp/$file" && "$tmp/$file" install || exit 2
)

main() {
  [ "$(uname -sm)" = "Linux x86_64" ] || stop "PengVIn runs on x86-64 Linux, and this is $(uname -sm)"
  [ "$(id -u)" != 0 ] || stop "run this as your own user, not as root"

  local data=${XDG_DATA_HOME:-$HOME/.local/share}/PengVIn
  local src=$data/src
  local pengvin=$data/current/pengvin
  local cargo_bin=${CARGO_HOME:-$HOME/.cargo}/bin
  [ ! -d "$cargo_bin" ] || PATH=$cargo_bin:$PATH

  if [ -x "$pengvin" ]; then
    step "Updating PengVIn"
    "$pengvin" update
  else
    local result=0
    package "$data" || result=$?
    if [ "$result" = 2 ]; then
      stop "Could not verify or install the package."
    fi
    if [ "$result" = 1 ]; then
      step "No release available. Building from source."
      local lacking
      lacking=$(missing)
      [ -z "$lacking" ] || stop "$lacking"$'\n'"Then run this again."

      if [ ! -d "$src/.git" ]; then
        step "Fetching PengVIn into $src"
        mkdir -p "$data"
        GIT_TERMINAL_PROMPT=0 git clone "$seed/$rid.git" "$src"
      fi

      step "Building PengVIn, which takes a few minutes"
      (cd "$src" && CARGO_TARGET_DIR=$src/target cargo build --release --locked -p pengvin)

      step "Installing PengVIn"
      "$src/target/release/pengvin" install
    fi
  fi

  if [ -n "${WAYLAND_DISPLAY:-}${DISPLAY:-}" ]; then
    setsid -f "$pengvin" gui </dev/null >/dev/null 2>&1
    step "PengVIn is open, and it is in your application menu from now on"
  else
    step "PengVIn is in your application menu"
  fi
}

main "$@"
