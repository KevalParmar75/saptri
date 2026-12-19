#!/usr/bin/env sh
set -eu

VERSION="latest"
REPO="${SAPTRI_REPO:-}"
INSTALL_DIR="${SAPTRI_INSTALL_DIR:-$HOME/.local/bin}"
FROM_LOCAL=0
SKIP_BUILD=0
SKIP_PYTHON=0

while [ $# -gt 0 ]; do
    case "$1" in
        --version)
            VERSION="$2"
            shift 2
            ;;
        --repo)
            REPO="$2"
            shift 2
            ;;
        --install-dir)
            INSTALL_DIR="$2"
            shift 2
            ;;
        --from-local)
            FROM_LOCAL=1
            shift
            ;;
        --skip-build)
            SKIP_BUILD=1
            shift
            ;;
        --skip-python)
            SKIP_PYTHON=1
            shift
            ;;
        -h|--help)
            cat <<'EOF'
Usage: install.sh [--from-local] [--skip-build] [--skip-python] [--repo <owner/repo>] [--version <tag|latest>] [--install-dir <dir>]

Installs the `saptri` binary, co-located `obscura` browser runtime, and Python workers (report + scrapling).
EOF
            exit 0
            ;;
        *)
            echo "Unknown argument: $1" >&2
            exit 1
            ;;
    esac
done

SCRIPT_DIR="$(CDPATH= cd -- "$(dirname -- "$0")" 2>/dev/null && pwd || pwd)"
HAS_LOCAL_REPO=0
if [ -f "$SCRIPT_DIR/Cargo.toml" ] && [ -f "$SCRIPT_DIR/crates/cli/Cargo.toml" ]; then
    HAS_LOCAL_REPO=1
fi

verify_sha256() {
    file_path="$1"
    expected="$2"
    if command -v sha256sum >/dev/null 2>&1; then
        actual="$(sha256sum "$file_path" | awk '{print $1}')"
    elif command -v shasum >/dev/null 2>&1; then
        actual="$(shasum -a 256 "$file_path" | awk '{print $1}')"
    else
        echo "Warning: neither sha256sum nor shasum found; skipping checksum verification." >&2
        return 0
    fi
    if [ "$(printf '%s' "$actual" | tr '[:upper:]' '[:lower:]')" != "$(printf '%s' "$expected" | tr '[:upper:]' '[:lower:]')" ]; then
        echo "SHA256 mismatch for $file_path (expected $expected, got $actual)" >&2
        exit 1
    fi
}

append_path_if_missing() {
    case ":$PATH:" in
        *":$INSTALL_DIR:"*) ;;
        *)
            export PATH="$INSTALL_DIR:$PATH"
            line="export PATH=\"$INSTALL_DIR:\$PATH\""
            for rc in "$HOME/.zshrc" "$HOME/.bashrc" "$HOME/.profile"; do
                if [ -f "$rc" ]; then
                    if ! grep -F "$INSTALL_DIR" "$rc" >/dev/null 2>&1; then
                        printf '\n# Added by Saptri installer\n%s\n' "$line" >> "$rc"
                        echo "Added $INSTALL_DIR to $rc"
                    fi
                fi
            done
            ;;
    esac
}

mkdir -p "$INSTALL_DIR"

if [ "$FROM_LOCAL" -eq 1 ] || { [ "$HAS_LOCAL_REPO" -eq 1 ] && [ -z "$REPO" ]; }; then
    if [ "$HAS_LOCAL_REPO" -ne 1 ]; then
        echo "Local install requested, but Cargo.toml was not found in $SCRIPT_DIR" >&2
        exit 1
    fi

    RELEASE_BIN="$SCRIPT_DIR/target/release/saptri"
    if [ "$SKIP_BUILD" -eq 0 ] || [ ! -f "$RELEASE_BIN" ]; then
        echo "Building release binary (saptri)..."
        (cd "$SCRIPT_DIR" && cargo build --release --bin saptri)
    fi

    cp "$RELEASE_BIN" "$INSTALL_DIR/saptri"
    chmod 0755 "$INSTALL_DIR/saptri"

    if [ -d "$SCRIPT_DIR/.toolchain/obscura" ]; then
        mkdir -p "$INSTALL_DIR/obscura"
        cp -R "$SCRIPT_DIR/.toolchain/obscura/." "$INSTALL_DIR/obscura/"
        if [ -f "$INSTALL_DIR/obscura/obscura" ]; then
            chmod 0755 "$INSTALL_DIR/obscura/obscura"
        fi
    else
        echo "Warning: .toolchain/obscura not found; JS SPA escalation will be unavailable unless Obscura is installed." >&2
    fi

    if [ "$SKIP_PYTHON" -eq 0 ] && { [ -d "$SCRIPT_DIR/workers/report" ] || [ -d "$SCRIPT_DIR/workers/scrapling" ]; }; then
        mkdir -p "$INSTALL_DIR/workers"
        for w in report scrapling; do
            if [ -d "$SCRIPT_DIR/workers/$w" ]; then
                mkdir -p "$INSTALL_DIR/workers/$w"
                cp "$SCRIPT_DIR/workers/$w/worker.py" "$INSTALL_DIR/workers/$w/worker.py"
                cp "$SCRIPT_DIR/workers/$w/requirements.txt" "$INSTALL_DIR/workers/$w/requirements.txt"
            fi
        done

        if command -v python3 >/dev/null 2>&1; then
            TARGET_VENV="$INSTALL_DIR/.venv"
            VENV_PY="$TARGET_VENV/bin/python"
            if [ ! -x "$VENV_PY" ]; then
                echo "Creating Python virtual environment in $TARGET_VENV..."
                python3 -m venv "$TARGET_VENV" || echo "Warning: failed creating .venv; core Saptri still works." >&2
            fi
            if [ -x "$VENV_PY" ]; then
                for req in "$INSTALL_DIR/workers/report/requirements.txt" "$INSTALL_DIR/workers/scrapling/requirements.txt"; do
                    if [ -f "$req" ]; then
                        echo "Installing Python worker dependencies from $req..."
                        "$VENV_PY" -m pip install -r "$req" || echo "Warning: pip install failed for $req" >&2
                    fi
                done
                if ! command -v google-chrome >/dev/null 2>&1 && ! command -v chromium >/dev/null 2>&1 && ! command -v microsoft-edge >/dev/null 2>&1; then
                    echo "Installing Playwright Chromium..."
                    "$VENV_PY" -m playwright install chromium || echo "Warning: playwright install chromium failed." >&2
                fi
            fi
        else
            echo "Warning: python3 not found; core Saptri works normally. Install python3 and re-run install.sh to enable PDF/DOCX/charts and Scrapling." >&2
        fi
    fi
else
    TARGET_REPO="${REPO:-KevalParmar75/saptri}"

    OS="$(uname -s)"
    ARCH="$(uname -m)"
    case "$OS" in
        Linux) os_triple="unknown-linux-gnu" ;;
        Darwin) os_triple="apple-darwin" ;;
        *) echo "Unsupported OS: $OS" >&2; exit 1 ;;
    esac
    case "$ARCH" in
        x86_64|amd64) arch_triple="x86_64" ;;
        arm64|aarch64) arch_triple="aarch64" ;;
        *) echo "Unsupported architecture: $ARCH" >&2; exit 1 ;;
    esac

    TARGET_TRIPLE="${arch_triple}-${os_triple}"
    ASSET_NAME="saptri-${TARGET_TRIPLE}.tar.gz"
    if [ "$VERSION" = "latest" ]; then
        BASE_URL="https://github.com/$TARGET_REPO/releases/latest/download"
    else
        BASE_URL="https://github.com/$TARGET_REPO/releases/download/$VERSION"
    fi

    TMP_DIR="$(mktemp -d)"
    trap 'rm -rf "$TMP_DIR"' EXIT INT TERM

    echo "Downloading $ASSET_NAME from $TARGET_REPO ($VERSION)..."
    curl -fsSL "$BASE_URL/$ASSET_NAME" -o "$TMP_DIR/$ASSET_NAME"
    curl -fsSL "$BASE_URL/SHA256SUMS" -o "$TMP_DIR/SHA256SUMS"

    EXPECTED_HASH="$(grep -F "$ASSET_NAME" "$TMP_DIR/SHA256SUMS" | head -n 1 | awk '{print $1}')"
    if [ -z "$EXPECTED_HASH" ]; then
        echo "Could not find checksum for $ASSET_NAME in SHA256SUMS" >&2
        exit 1
    fi
    verify_sha256 "$TMP_DIR/$ASSET_NAME" "$EXPECTED_HASH"

    mkdir -p "$TMP_DIR/extracted"
    tar -xzf "$TMP_DIR/$ASSET_NAME" -C "$TMP_DIR/extracted"

    FOUND_BIN="$(find "$TMP_DIR/extracted" -type f -name saptri | head -n 1)"
    if [ -z "$FOUND_BIN" ]; then
        echo "Archive $ASSET_NAME did not contain saptri binary" >&2
        exit 1
    fi
    PAYLOAD_ROOT="$(dirname "$FOUND_BIN")"

    cp "$FOUND_BIN" "$INSTALL_DIR/saptri"
    chmod 0755 "$INSTALL_DIR/saptri"

    if [ -d "$PAYLOAD_ROOT/obscura" ]; then
        mkdir -p "$INSTALL_DIR/obscura"
        cp -R "$PAYLOAD_ROOT/obscura/." "$INSTALL_DIR/obscura/"
        if [ -f "$INSTALL_DIR/obscura/obscura" ]; then
            chmod 0755 "$INSTALL_DIR/obscura/obscura"
        fi
    fi
fi

append_path_if_missing

echo ""
"$INSTALL_DIR/saptri" doctor
echo ""
echo "Done! Run 'saptri' from any directory (restart shell if PATH was just updated)."
