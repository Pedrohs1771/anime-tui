# anime-tui

A terminal anime browser, player, and progress tracker built with Rust, Ratatui, and mpv.

> anime-tui is an active migration of manga-tui. The application shell, local history, AniList integration, and offline fixture provider are working; live metadata, cover, streaming, and precise mpv-resume support are being integrated and hardened.

## What it does

- Browse popular and recently added anime in a keyboard-driven TUI.
- Search a provider and inspect anime details, seasons, and episodes.
- Render cover art in terminals with a supported image protocol.
- Launch video playback through mpv instead of attempting to render video in the terminal.
- Store history and bookmarks in a local SQLite database.
- Optionally synchronize list status and completed episode progress with AniList.
- Continue to operate with deterministic fixture data while a live provider is unavailable.

## Requirements

- Rust toolchain from `rust-toolchain.toml`.
- `mpv` for video playback.
- D-Bus development packages on Linux for system-keyring support.
- Optional: Kitty, WezTerm, iTerm2, or Ghostty for cover images.

On Debian or Ubuntu:

```shell
sudo apt install libdbus-1-dev pkg-config mpv
```

On Fedora:

```shell
sudo dnf install dbus-devel pkgconf-pkg-config mpv
```

On Arch Linux:

```shell
sudo pacman -S dbus pkgconf mpv
```

## Run from source

```shell
git clone https://github.com/josueBarretogit/manga-tui anime-tui
cd anime-tui
cargo run
```

Use `cargo run -- --help` to list command-line options. Common paths can be inspected with:

```shell
cargo run -- --data-dir
cargo run -- --config-dir
```

The default Linux data directory is typically `~/.local/share/anime-tui`. Set `ANIME_TUI_DATA_DIR` to override it:

```shell
export ANIME_TUI_DATA_DIR="$HOME/.local/share/anime-tui"
```

## Controls

The main sections are available from the keyboard:

- `u` or `F1`: home
- `i` or `F2`: search
- `o` or `F3`: history and plan-to-watch
- `Ctrl+C`: quit

Screen-specific actions are shown in the interface. Playback controls remain in the mpv window.

## Cover rendering

Cover images use `ratatui-image`. If the terminal does not expose a supported graphics protocol, anime-tui should remain usable without covers. Video is always delegated to mpv and is never rendered through `ratatui-image`.

## AniList

Set up and verify AniList credentials with:

```shell
cargo run -- anilist init
cargo run -- anilist check
```

See [the AniList guide](docs/anilist.md) for credential storage and synchronization behavior. Never commit an access token or include one in a bug report.

## Provider reliability

Catalog and streaming websites can change without notice. Provider failures must surface as recoverable UI errors and must not corrupt local history. Tests for scrapers should rely on saved response fixtures where possible rather than requiring a live third-party service.

Only access media you are authorized to watch. Users are responsible for complying with provider terms and applicable law.

## Development

Run the full local quality gate before submitting changes:

```shell
cargo fmt --all -- --check
cargo check --all-targets
cargo test --all-targets
cargo clippy --all-targets --all-features -- -D warnings
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for development and bug-reporting guidance.

## Acknowledgements

anime-tui is derived from [manga-tui](https://github.com/josueBarretogit/manga-tui) and retains its MIT license. Thanks to the original contributors and to the Ratatui, ratatui-image, mpv, AniList, and Rust communities.
