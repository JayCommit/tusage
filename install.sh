#!/usr/bin/env sh
# tusage installer for Linux and macOS
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/JayCommit/tusage/main/install.sh | sh

set -eu

REPO="JayCommit/tusage"
BASE_URL="https://github.com/$REPO"
INSTALL_DIR="${TUSAGE_INSTALL_DIR:-$HOME/.local/bin}"

NL='
'
CR="$(printf '\r')"
case "$INSTALL_DIR" in
  *'"'*|*"'"*|*'`'*|*"$NL"*|*"$CR"*)
    printf '  Error: TUSAGE_INSTALL_DIR must not contain quotes or newlines.\n' >&2
    exit 1
    ;;
esac

OS="$(uname -s)"
ARCH="$(uname -m)"

printf '\n  tusage installer (%s / %s)\n' "$OS" "$ARCH"

mkdir -p "$INSTALL_DIR"
TARGET="$INSTALL_DIR/tusage"

# Resolve the latest release tag by following the /releases/latest redirect.
latest_tag() {
  LOCATION="$(curl -fsSL -o /dev/null -w '%{url_effective}' "$BASE_URL/releases/latest" 2>/dev/null || true)"
  case "$LOCATION" in
    */releases/tag/*) printf '%s' "${LOCATION##*/}" ;;
    *) printf '' ;;
  esac
}

ASSET_NAME=""
if [ "$OS" = "Linux" ] && [ "$ARCH" = "x86_64" ]; then
  ASSET_NAME="tusage-linux-x86_64"
fi

INSTALLED_VERSION=""

if [ -n "$ASSET_NAME" ]; then
  TAG="$(latest_tag)"
  if [ -z "$TAG" ]; then
    printf '  Error: Could not find a release at %s/releases/latest.\n' "$BASE_URL" >&2
    exit 1
  fi

  DOWNLOAD_URL="$BASE_URL/releases/download/$TAG/$ASSET_NAME"
  SUMS_URL="$BASE_URL/releases/download/$TAG/SHA256SUMS.txt"

  printf '  Downloading tusage %s...\n' "$TAG"
  TMP_FILE="$TARGET.tmp"
  TMP_SUMS="$TARGET.sha256.tmp"
  trap 'rm -f "$TMP_FILE" "$TMP_SUMS"' EXIT INT TERM
  rm -f "$TMP_FILE" "$TMP_SUMS"
  if ! curl -fsSL "$DOWNLOAD_URL" -o "$TMP_FILE"; then
    printf '  Error: Could not download %s.\n' "$ASSET_NAME" >&2
    exit 1
  fi
  if ! curl -fsSL "$SUMS_URL" -o "$TMP_SUMS"; then
    printf '  Error: Could not download SHA256SUMS.txt for release %s.\n' "$TAG" >&2
    exit 1
  fi

  EXPECTED_SHA="$(awk -v asset="$ASSET_NAME" '{ sub(/\r$/, ""); f=$2; sub(/^\*/, "", f); if (f == asset && $1 ~ /^[0-9a-fA-F]{64}$/) { print tolower($1); exit } }' "$TMP_SUMS")"
  rm -f "$TMP_SUMS"
  if [ -z "$EXPECTED_SHA" ]; then
    rm -f "$TMP_FILE"
    printf '  Error: Could not find SHA-256 checksum for %s in SHA256SUMS.txt.\n' "$ASSET_NAME" >&2
    exit 1
  fi

  if command -v sha256sum >/dev/null 2>&1; then
    ACTUAL_SHA="$(sha256sum "$TMP_FILE" | awk '{print tolower($1)}')"
  elif command -v shasum >/dev/null 2>&1; then
    ACTUAL_SHA="$(shasum -a 256 "$TMP_FILE" | awk '{print tolower($1)}')"
  else
    rm -f "$TMP_FILE"
    printf '  Error: Neither sha256sum nor shasum is installed; cannot verify checksum.\n' >&2
    exit 1
  fi

  if [ "$ACTUAL_SHA" != "$EXPECTED_SHA" ]; then
    rm -f "$TMP_FILE"
    printf '  Error: SHA-256 checksum mismatch for %s!\n    Expected: %s\n    Actual:   %s\n' "$ASSET_NAME" "$EXPECTED_SHA" "$ACTUAL_SHA" >&2
    exit 1
  fi
  printf '  Verified SHA-256 checksum.\n'

  chmod +x "$TMP_FILE"
  mv -f "$TMP_FILE" "$TARGET"
  INSTALLED_VERSION="$TAG"
else
  # macOS or non-x86_64 Linux: build from source if git and Cargo are available
  printf '  No prebuilt binary for %s/%s yet. Building from source with Cargo...\n' "$OS" "$ARCH"
  if ! command -v git >/dev/null 2>&1; then
    printf '  Error: git is required to build tusage from source on %s/%s.\n' "$OS" "$ARCH" >&2
    printf '  Install git and then re-run this installer.\n' >&2
    exit 1
  fi
  if ! command -v cargo >/dev/null 2>&1; then
    printf '  Error: Rust/Cargo is required to build tusage from source on %s/%s.\n' "$OS" "$ARCH" >&2
    printf '  Install Rust from https://rustup.rs and then re-run this installer.\n' >&2
    exit 1
  fi

  TAG="$(latest_tag)"
  BUILD_DIR="$(mktemp -d)"
  trap 'rm -rf "$BUILD_DIR"' EXIT INT TERM
  CLONE_URL="$BASE_URL.git"

  INSTALLED_VERSION="source"
  if [ -n "$TAG" ]; then
    if git clone --depth 1 --branch "$TAG" "$CLONE_URL" "$BUILD_DIR"; then
      INSTALLED_VERSION="$TAG"
    else
      rm -rf "$BUILD_DIR"
      git clone --depth 1 "$CLONE_URL" "$BUILD_DIR"
    fi
  else
    git clone --depth 1 "$CLONE_URL" "$BUILD_DIR"
  fi

  (cd "$BUILD_DIR" && cargo build --release)
  TMP_BIN="$TARGET.tmp"
  rm -f "$TMP_BIN"
  if ! (cp "$BUILD_DIR/target/release/tusage" "$TMP_BIN" && chmod +x "$TMP_BIN" && mv -f "$TMP_BIN" "$TARGET"); then
    rm -f "$TMP_BIN"
    exit 1
  fi
fi

# Add INSTALL_DIR to shell rc files so `tusage` works in future shells
PATH_LINE="export PATH=\"$INSTALL_DIR:\$PATH\""
UPDATED_RC=""
for RC in "$HOME/.zshrc" "$HOME/.bashrc" "$HOME/.profile"; do
  if [ -f "$RC" ]; then
    if ! grep -F "$INSTALL_DIR" "$RC" >/dev/null 2>&1; then
      printf '\n# Added by tusage installer\n%s\n' "$PATH_LINE" >> "$RC"
      UPDATED_RC="$UPDATED_RC $RC"
    fi
  fi
done

if [ "$OS" = "Darwin" ] && [ ! -f "$HOME/.zshrc" ] && [ ! -f "$HOME/.bashrc" ]; then
  case "${SHELL:-}" in
    *zsh)
      printf '\n# Added by tusage installer\n%s\n' "$PATH_LINE" >> "$HOME/.zshrc"
      UPDATED_RC="$UPDATED_RC $HOME/.zshrc"
      ;;
  esac
fi

if [ -d "$HOME/.config/fish" ]; then
  FISH_CFG="$HOME/.config/fish/config.fish"
  if ! grep -F "$INSTALL_DIR" "$FISH_CFG" >/dev/null 2>&1; then
    printf '\n# Added by tusage installer\nfish_add_path "%s"\n' "$INSTALL_DIR" >> "$FISH_CFG"
    UPDATED_RC="$UPDATED_RC $FISH_CFG"
  fi
fi

printf '\n  Installed tusage (%s) -> %s\n' "$INSTALLED_VERSION" "$TARGET"
if [ -n "$UPDATED_RC" ]; then
  printf '  Added %s to PATH in:%s\n' "$INSTALL_DIR" "$UPDATED_RC"
fi

case ":$PATH:" in
  *":$INSTALL_DIR:"*)
    printf "  Run 'tusage' now!\n\n"
    ;;
  *)
    printf '  Restart your terminal or run:  export PATH="%s:$PATH" && tusage\n\n' "$INSTALL_DIR"
    ;;
esac
