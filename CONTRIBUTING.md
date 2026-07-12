# Contributing to anime-tui

Thanks for helping improve anime-tui. The project is being migrated from manga-tui, so changes should preserve working behavior while using anime-domain terminology and abstractions.

## Development setup

Install Rust using the toolchain declared in `rust-toolchain.toml`. On Linux, the keyring dependency also needs D-Bus development headers:

```shell
# Debian/Ubuntu
sudo apt install libdbus-1-dev pkg-config

# Fedora
sudo dnf install dbus-devel pkgconf-pkg-config

# Arch Linux
sudo pacman -S dbus pkgconf
```

Install `mpv` to exercise video playback. A terminal with an image protocol, such as Kitty, WezTerm, iTerm2, or Ghostty, is required to display cover art; the rest of the application must remain usable without image support.

## Quality checks

Run the complete local gate before opening a pull request:

```shell
cargo fmt --all -- --check
cargo check --all-targets
cargo test --all-targets
cargo clippy --all-targets --all-features -- -D warnings
```

If `cargo-make` is installed, `cargo make` runs the project task suite.

## Reporting bugs

Include:

- anime-tui version and operating system;
- terminal emulator and version;
- `mpv --version` when playback is involved;
- provider and anime/episode involved, without including private tokens or signed stream URLs;
- exact reproduction steps;
- the relevant message from `anime-tui-error-logs.txt`.

Use `anime-tui --data-dir` to locate application data and logs. Never attach AniList credentials, cookies, API tokens, or the complete local database.

## Pull requests

Keep changes focused, add tests for behavior with meaningful failure risk, and document externally visible changes. Provider parsers should use saved fixtures in tests rather than relying exclusively on a live website. Preserve keyboard navigation, useful error states, and operation without terminal image support.
