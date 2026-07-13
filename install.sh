#!/bin/sh

set -eu

REPOSITORY="Pedrohs1771/anime-tui"
REPOSITORY_URL="https://github.com/${REPOSITORY}"
SOURCE_REF="${ANIME_TUI_REF:-main}"
TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/anime-tui-install.XXXXXX")"

cleanup() {
    rm -rf "$TMP_DIR"
}
trap cleanup EXIT INT TERM

info() {
    printf '\033[1;36m[anime-tui]\033[0m %s\n' "$*"
}

warn() {
    printf '\033[1;33m[anime-tui]\033[0m %s\n' "$*" >&2
}

fail() {
    printf '\033[1;31m[anime-tui]\033[0m %s\n' "$*" >&2
    exit 1
}

if [ "$(uname -s)" != "Linux" ]; then
    fail "Este instalador é exclusivo para Linux por enquanto."
fi

if [ "$(id -u)" -eq 0 ]; then
    PRIVILEGE="root"
elif command -v sudo >/dev/null 2>&1; then
    PRIVILEGE="sudo"
else
    PRIVILEGE="user"
fi

as_root() {
    case "$PRIVILEGE" in
        root) "$@" ;;
        sudo) sudo "$@" ;;
        *) return 1 ;;
    esac
}

install_runtime_packages() {
    info "Preparando MPV, yt-dlp, FFmpeg e certificados..."
    if command -v apt-get >/dev/null 2>&1; then
        as_root apt-get update
        as_root env DEBIAN_FRONTEND=noninteractive apt-get install -y ca-certificates curl mpv ffmpeg yt-dlp
    elif command -v pacman >/dev/null 2>&1; then
        as_root pacman -S --needed --noconfirm ca-certificates curl mpv ffmpeg yt-dlp
    elif command -v dnf >/dev/null 2>&1; then
        as_root dnf install -y ca-certificates curl mpv ffmpeg yt-dlp
    elif command -v zypper >/dev/null 2>&1; then
        as_root zypper --non-interactive install ca-certificates curl mpv ffmpeg yt-dlp
    elif command -v apk >/dev/null 2>&1; then
        as_root apk add ca-certificates curl mpv ffmpeg yt-dlp
    elif command -v xbps-install >/dev/null 2>&1; then
        as_root xbps-install -Sy ca-certificates curl mpv ffmpeg yt-dlp
    else
        fail "Gerenciador de pacotes não reconhecido. Instale mpv, yt-dlp, ffmpeg e curl e execute novamente."
    fi
}

runtime_missing=false
for command_name in curl mpv yt-dlp ffmpeg; do
    if ! command -v "$command_name" >/dev/null 2>&1; then
        runtime_missing=true
    fi
done

if [ "$runtime_missing" = true ]; then
    if [ "$PRIVILEGE" = "user" ]; then
        fail "São necessárias permissões administrativas para instalar MPV, yt-dlp e FFmpeg. Instale sudo ou execute como root."
    fi
    install_runtime_packages || fail "Não foi possível instalar as dependências. Verifique os repositórios da sua distro e tente novamente."
fi

for command_name in curl mpv yt-dlp ffmpeg; do
    command -v "$command_name" >/dev/null 2>&1 || fail "Dependência obrigatória ausente após a instalação: $command_name"
done

if [ "$PRIVILEGE" = "user" ]; then
    INSTALL_DIR="${HOME}/.local/bin"
    mkdir -p "$INSTALL_DIR"
else
    INSTALL_DIR="/usr/local/bin"
fi
INSTALL_PATH="${INSTALL_DIR}/anime-tui"

install_binary() {
    binary_path="$1"
    chmod 755 "$binary_path"
    if [ "$PRIVILEGE" = "user" ]; then
        install -m 755 "$binary_path" "$INSTALL_PATH"
    else
        as_root install -m 755 "$binary_path" "$INSTALL_PATH"
    fi
}

try_prebuilt_release() {
    machine="$(uname -m)"
    [ "$machine" = "x86_64" ] || [ "$machine" = "amd64" ] || return 1

    archive="anime-tui-linux-x86_64.tar.gz"
    download_url="${REPOSITORY_URL}/releases/latest/download/${archive}"
    info "Procurando o binário Linux mais recente..."
    curl -fL --retry 3 --connect-timeout 10 "$download_url" -o "$TMP_DIR/$archive" || return 1
    curl -fL --retry 3 --connect-timeout 10 "${download_url}.sha256" -o "$TMP_DIR/${archive}.sha256" || return 1

    (
        cd "$TMP_DIR"
        sha256sum -c "${archive}.sha256"
        tar -xzf "$archive"
    ) || return 1

    [ -x "$TMP_DIR/anime-tui" ] || return 1
    install_binary "$TMP_DIR/anime-tui"
    "$INSTALL_PATH" --version >/dev/null 2>&1
}

install_build_packages() {
    info "Preparando o compilador Rust e as bibliotecas nativas..."
    if command -v apt-get >/dev/null 2>&1; then
        as_root apt-get update
        as_root env DEBIAN_FRONTEND=noninteractive apt-get install -y build-essential pkg-config libdbus-1-dev libssl-dev
    elif command -v pacman >/dev/null 2>&1; then
        as_root pacman -S --needed --noconfirm base-devel pkgconf dbus openssl
    elif command -v dnf >/dev/null 2>&1; then
        as_root dnf install -y gcc gcc-c++ make pkgconf-pkg-config dbus-devel openssl-devel
    elif command -v zypper >/dev/null 2>&1; then
        as_root zypper --non-interactive install gcc gcc-c++ make pkg-config dbus-1-devel libopenssl-devel
    elif command -v apk >/dev/null 2>&1; then
        as_root apk add build-base pkgconf dbus-dev openssl-dev
    elif command -v xbps-install >/dev/null 2>&1; then
        as_root xbps-install -Sy base-devel pkg-config dbus-devel openssl-devel
    else
        fail "Gerenciador de pacotes não reconhecido para preparar a compilação."
    fi
}

install_from_source() {
    warn "Release compatível não encontrada; usando a compilação otimizada para este computador."
    if [ "$PRIVILEGE" = "user" ]; then
        fail "A compilação requer dependências nativas. Instale sudo ou execute o instalador como root."
    fi
    install_build_packages

    if ! command -v cargo >/dev/null 2>&1; then
        info "Instalando a versão estável do Rust..."
        curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs -o "$TMP_DIR/rustup-init.sh"
        sh "$TMP_DIR/rustup-init.sh" -y --profile minimal --default-toolchain stable
        # shellcheck disable=SC1091
        . "${CARGO_HOME:-$HOME/.cargo}/env"
    fi

    source_archive="$TMP_DIR/source.tar.gz"
    source_dir="$TMP_DIR/source"
    mkdir -p "$source_dir"
    info "Baixando o código do anime-tui..."
    curl -fL --retry 3 --connect-timeout 10 \
        "${REPOSITORY_URL}/archive/refs/heads/${SOURCE_REF}.tar.gz" \
        -o "$source_archive"
    tar -xzf "$source_archive" -C "$source_dir" --strip-components=1

    info "Compilando a versão release (isso acontece somente na instalação)..."
    (
        cd "$source_dir"
        cargo build --release --locked
    )
    install_binary "$source_dir/target/release/anime-tui"
}

if ! try_prebuilt_release; then
    install_from_source
fi

"$INSTALL_PATH" --version >/dev/null 2>&1 || fail "O binário instalado não pôde ser iniciado."

if [ "$PRIVILEGE" = "user" ]; then
    case ":${PATH}:" in
        *":${INSTALL_DIR}:"*) ;;
        *)
            profile_file="${HOME}/.profile"
            path_line='export PATH="$HOME/.local/bin:$PATH"'
            if [ ! -f "$profile_file" ] || ! grep -F "$path_line" "$profile_file" >/dev/null 2>&1; then
                printf '\n%s\n' "$path_line" >> "$profile_file"
            fi
            warn "Adicionei ~/.local/bin ao PATH. Abra um novo terminal antes do primeiro uso."
            ;;
    esac
fi

info "Instalação concluída em $INSTALL_PATH"
info "Execute: anime-tui"
info "Diagnóstico opcional: anime-tui doctor"
