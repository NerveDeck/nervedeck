#!/bin/sh
# Installs or updates NerveDeck on macOS or Linux from its GitHub releases.
#
#   curl -fsSL https://raw.githubusercontent.com/NerveDeck/nervedeck/master/install.sh | sh
#
# Read it first if you like: it downloads the release file for this system and SHA256SUMS.txt,
# stops if the checksum doesn't match, and installs. It says what it will do before any sudo.
#
# Settings (environment variables):
#   NERVEDECK_VERSION=0.6.0   install this version instead of the latest
#
# Flags:
#   --uninstall               remove NerveDeck (your profiles and settings stay)
#
# macOS: NerveDeck.app goes to /Applications (or ~/Applications without write access there).
# Linux (x86_64, GNOME or KDE): the .deb (apt), .rpm (dnf/zypper) or Arch package (pacman).
# Windows: download the installer from the latest release page instead.
set -eu

REPO="NerveDeck/nervedeck"
APP="NerveDeck.app"

say() { printf '%s\n' "$*"; }
fail() {
  printf 'nervedeck install: %s\n' "$*" >&2
  exit 1
}
has() { command -v "$1" >/dev/null 2>&1; }

fetch() { # fetch <url> <file>
  if has curl; then
    curl -fL --progress-bar -o "$2" "$1"
  elif has wget; then
    wget -q --show-progress -O "$2" "$1"
  else
    fail "curl or wget is needed"
  fi
}

latest_tag() {
  # /releases/latest redirects to /releases/tag/<tag>; no API call, so no rate limit.
  url=""
  if has curl; then
    url=$(curl -fsSLI -o /dev/null -w '%{url_effective}' "https://github.com/$REPO/releases/latest") || true
  else
    url=$(wget -S --spider "https://github.com/$REPO/releases/latest" 2>&1 | sed -n 's/^ *[Ll]ocation: //p' | tail -n 1) || true
  fi
  tag=${url##*/tag/}
  [ -n "$url" ] && [ "$tag" != "$url" ] || fail "could not find the latest release of $REPO"
  printf '%s' "$tag" | tr -d '\r'
}

sha256() {
  if has sha256sum; then
    sha256sum "$1" | cut -d' ' -f1
  elif has shasum; then
    shasum -a 256 "$1" | cut -d' ' -f1
  else
    fail "sha256sum or shasum is needed to check the download"
  fi
}

download() { # download <asset name>; sets FILE. Stops unless SHA256SUMS.txt has the same checksum.
  FILE="$TMP/$1"
  say "Downloading $1"
  fetch "https://github.com/$REPO/releases/download/$TAG/$1" "$FILE" ||
    fail "$1 is not in release $TAG (https://github.com/$REPO/releases/tag/$TAG)"
  expected=$(awk -v f="$1" '{ n = $2; sub(/^\*/, "", n) } n == f { print tolower($1); exit }' "$SUMS")
  [ -n "$expected" ] || fail "SHA256SUMS.txt of $TAG doesn't list $1"
  actual=$(sha256 "$FILE")
  [ "$expected" = "$actual" ] || fail "$1 does not match its published checksum (expected $expected, got $actual)"
  say "  checksum ok"
}

as_root() {
  if [ "$(id -u)" -eq 0 ]; then
    "$@"
  elif has sudo; then
    sudo "$@"
  else
    fail "this needs root and sudo is not installed; rerun as root"
  fi
}

# ── macOS ─────────────────────────────────────────────────────────────────────

mac_dest() {
  if [ -d "/Applications/$APP" ] || [ -w /Applications ]; then
    printf '/Applications'
  else
    printf '%s/Applications' "$HOME"
  fi
}

install_macos() {
  download "NerveDeck_${VERSION}_universal.app.tar.gz"
  dest=$(mac_dest)
  mkdir -p "$dest"
  say "Installing $APP $VERSION to $dest"
  rm -rf "$TMP/unpacked" && mkdir "$TMP/unpacked"
  tar -xzf "$FILE" -C "$TMP/unpacked"
  [ -d "$TMP/unpacked/$APP" ] || fail "the download has no $APP in it"
  if [ "$(osascript -e 'application "NerveDeck" is running' 2>/dev/null)" = true ]; then
    say "Quitting the running NerveDeck"
    osascript -e 'quit app "NerveDeck"' >/dev/null 2>&1 || true
    sleep 2
  fi
  rm -rf "${dest:?}/$APP"
  mv "$TMP/unpacked/$APP" "$dest/$APP"
  # curl sets no quarantine flag, but a browser download would; clear it either way.
  xattr -dr com.apple.quarantine "$dest/$APP" 2>/dev/null || true
  say "Installed $dest/$APP"
  say "NerveDeck is ad-hoc signed (no Apple Developer ID). macOS may ask you again for Accessibility"
  say "and Input Monitoring after an update: allow NerveDeck in System Settings > Privacy & Security."
  open "$dest/$APP" || true
}

uninstall_macos() {
  for dest in /Applications "$HOME/Applications"; do
    if [ -d "$dest/$APP" ]; then
      say "Removing $dest/$APP"
      rm -rf "${dest:?}/$APP"
    fi
  done
  say "Your profiles and settings are in ~/Library/Application Support; delete them yourself if you want."
}

# ── Linux ─────────────────────────────────────────────────────────────────────

linux_kind() {
  if has pacman; then
    printf 'arch'
  elif has apt-get; then
    printf 'deb'
  elif has dnf || has zypper; then
    printf 'rpm'
  else
    fail "no apt, dnf, zypper or pacman found; NerveDeck ships deb, rpm and Arch packages"
  fi
}

check_desktop() {
  desktop=$(printf '%s' "${XDG_CURRENT_DESKTOP:-}" | tr '[:upper:]' '[:lower:]')
  case "$desktop" in
    *gnome* | *kde* | *plasma* | *ubuntu*) ;;
    "") say "Note: no desktop session detected. NerveDeck supports GNOME and KDE Plasma." ;;
    *) fail "NerveDeck supports GNOME and KDE Plasma; this session is '$XDG_CURRENT_DESKTOP'. Set XDG_CURRENT_DESKTOP=GNOME to install anyway." ;;
  esac
}

install_linux() {
  [ "$(uname -m)" = x86_64 ] || fail "NerveDeck for Linux is built for x86_64 only (this is $(uname -m))"
  check_desktop
  kind=$(linux_kind)
  case "$kind" in
    deb) asset="NerveDeck_${VERSION}_amd64.deb" ;;
    rpm) asset="NerveDeck-${VERSION}-1.x86_64.rpm" ;;
    arch) asset="nervedeck-bin-${VERSION}-1-x86_64.pkg.tar.zst" ;;
  esac
  download "$asset"
  case "$kind" in
    deb) cmd="apt-get install -y $FILE" ;;
    rpm) if has dnf; then cmd="dnf install -y $FILE"; else cmd="zypper --non-interactive install --allow-unsigned-rpm $FILE"; fi ;;
    arch) cmd="pacman -U --noconfirm $FILE" ;;
  esac
  say "Installing with root rights: $cmd"
  # shellcheck disable=SC2086 # cmd is split on purpose; FILE has no spaces (a temp folder)
  as_root $cmd
  say "Installed NerveDeck $VERSION. Start it from your applications menu."
}

uninstall_linux() {
  cmd=""
  if has pacman && pacman -Qq nervedeck-bin >/dev/null 2>&1; then
    cmd="pacman -R --noconfirm nervedeck-bin"
  fi
  for name in nervedeck NerveDeck; do
    [ -z "$cmd" ] || break
    if has dpkg && dpkg -s "$name" >/dev/null 2>&1; then
      cmd="apt-get remove -y $name"
    elif has rpm && rpm -q "$name" >/dev/null 2>&1; then
      if has dnf; then cmd="dnf remove -y $name"; else cmd="zypper --non-interactive remove $name"; fi
    fi
  done
  [ -n "$cmd" ] || fail "NerveDeck isn't installed from a package"
  say "Removing with root rights: $cmd"
  # shellcheck disable=SC2086
  as_root $cmd
  say "Your profiles and settings are in ~/.config; delete them yourself if you want."
}

# ── Main ──────────────────────────────────────────────────────────────────────

OS=$(uname -s)
case "${1:-}" in
  --uninstall)
    case "$OS" in
      Darwin) uninstall_macos ;;
      Linux) uninstall_linux ;;
      *) fail "unsupported system: $OS" ;;
    esac
    exit 0
    ;;
  "") ;;
  *) fail "unknown option: $1 (the only option is --uninstall)" ;;
esac

case "$OS" in
  Darwin | Linux) ;;
  *) fail "on Windows, download NerveDeck_<version>_x64-setup.exe from https://github.com/$REPO/releases/latest" ;;
esac

if [ -n "${NERVEDECK_VERSION:-}" ]; then
  VERSION=${NERVEDECK_VERSION#v}
  TAG="v$VERSION"
else
  TAG=$(latest_tag)
  VERSION=${TAG#v}
fi

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT INT TERM
SUMS="$TMP/SHA256SUMS.txt"
fetch "https://github.com/$REPO/releases/download/$TAG/SHA256SUMS.txt" "$SUMS" 2>/dev/null ||
  fail "release $TAG has no SHA256SUMS.txt (https://github.com/$REPO/releases/tag/$TAG)"

say "NerveDeck $VERSION from https://github.com/$REPO/releases/tag/$TAG"
case "$OS" in
  Darwin) install_macos ;;
  Linux) install_linux ;;
esac
