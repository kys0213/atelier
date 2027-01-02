#!/bin/bash
# ensure-binary.sh — atelier CLI 바이너리 버전 확인 및 조건부 빌드/설치
set -euo pipefail

# shellcheck source=SCRIPTDIR/absolute-path.sh
source "${BASH_SOURCE[0]%/*}/absolute-path.sh" || exit 1
# shellcheck source=SCRIPTDIR/version-order.sh
source "${BASH_SOURCE[0]%/*}/version-order.sh" || exit 1
if ! keep_absolute_path_entries; then
  echo "ERROR: PATH has no absolute entry. Set PATH to absolute folders such as /usr/bin." >&2
  exit 1
fi

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
PLUGIN_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
CLI_DIR="$PLUGIN_DIR/cli"
PLUGIN_JSON="$PLUGIN_DIR/.claude-plugin/plugin.json"
INSTALL_DIR="$HOME/.local/bin"
BINARY_NAME="atelier"
BINARY_PATH="$INSTALL_DIR/$BINARY_NAME"

if [ ! -f "$PLUGIN_JSON" ]; then
  echo "ERROR: plugin.json not found: $PLUGIN_JSON" >&2
  exit 1
fi

PLUGIN_VERSION=$(grep -o '"version"[[:space:]]*:[[:space:]]*"[^"]*"' "$PLUGIN_JSON" | head -1 | sed 's/.*"version"[[:space:]]*:[[:space:]]*"\([^"]*\)"/\1/')

if [ -z "$PLUGIN_VERSION" ]; then
  echo "ERROR: Failed to read version from plugin.json" >&2
  exit 1
fi

INSTALLED_VERSION=""
if [ -x "$BINARY_PATH" ]; then
  INSTALLED_VERSION=$("$BINARY_PATH" --version 2>/dev/null | awk '{print $NF}' || echo "")
fi

ACTION=""
if [ -z "$INSTALLED_VERSION" ]; then
  ACTION="install"
  echo "atelier CLI not found. Installing v${PLUGIN_VERSION}..."
else
  ORDER=$(compare_versions "$INSTALLED_VERSION" "$PLUGIN_VERSION")

  case "$ORDER" in
    -1)
      ACTION="update"
      echo "atelier CLI outdated: v${INSTALLED_VERSION} → v${PLUGIN_VERSION}. Rebuilding..."
      ;;
    0 | 1)
      echo "atelier CLI is up to date (v${INSTALLED_VERSION})."
      exit 0
      ;;
    *)
      echo "ERROR: Cannot compare installed v${INSTALLED_VERSION} with plugin v${PLUGIN_VERSION}. $BINARY_PATH was not changed." >&2
      if [ "$(compare_versions "$INSTALLED_VERSION" 1.0.0)" = invalid ]; then
        echo "The installed CLI's version is not valid. Move it aside:" >&2
        QUOTED=$(printf '%s\n' "$BINARY_PATH" | LC_ALL=C sed "s/'/'\\\\''/g")
        echo "  mv -i '$QUOTED' '$QUOTED.old'" >&2
        echo "If atelier.old already exists, use another name." >&2
      fi
      if [ "$(compare_versions "$PLUGIN_VERSION" 1.0.0)" = invalid ]; then
        echo "The plugin version is not valid. Update the plugin." >&2
      fi
      echo "Then run this again." >&2
      exit 1
      ;;
  esac
fi

if ! command -v cargo &> /dev/null; then
  echo "ERROR: Rust toolchain not found." >&2
  echo "Install from: https://rustup.rs/" >&2
  exit 1
fi

echo "Building atelier CLI..."
# cargo 는 .cargo/config.toml 을, rustup 은 rust-toolchain.toml 을 현재 폴더와 그 상위에서 찾고, 거기 적힌 프로그램을 실행한다.
(cd "$CLI_DIR" && cargo build --release --manifest-path "$CLI_DIR/Cargo.toml" --target-dir "$CLI_DIR/target")

mkdir -p "$INSTALL_DIR"
TMP_BINARY=$(mktemp "$INSTALL_DIR/.$BINARY_NAME.XXXXXX")
trap 'rm -f "$TMP_BINARY"' EXIT
cp "$CLI_DIR/target/release/$BINARY_NAME" "$TMP_BINARY"
chmod 755 "$TMP_BINARY"

if ! VERSION_OUTPUT=$("$TMP_BINARY" --version 2>/dev/null); then
  echo "ERROR: Installation verification failed." >&2
  exit 1
fi
NEW_VERSION=$(echo "$VERSION_OUTPUT" | awk '{print $NF}')
if [ "$NEW_VERSION" != "$PLUGIN_VERSION" ]; then
  echo "ERROR: Built binary is v${NEW_VERSION}, but plugin.json is v${PLUGIN_VERSION}." >&2
  exit 1
fi

# macOS 는 실행된 적 있는 바이너리를 제자리에서 덮어쓰면 캐시된 코드 서명과 어긋나 실행 시 SIGKILL 할 수 있다. mv 는 파일을 새 것으로 바꾼다.
mv -f "$TMP_BINARY" "$BINARY_PATH"

if [ "$ACTION" = "install" ]; then
  echo "atelier CLI installed successfully (v${NEW_VERSION})."
else
  echo "atelier CLI updated successfully: v${INSTALLED_VERSION} → v${NEW_VERSION}."
fi
