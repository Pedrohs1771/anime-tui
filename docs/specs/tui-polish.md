# Spec: Anime-TUI Product and Visual Polish

## Objective

Preserve manga-tui's existing composition, information density, navigation, borders, and visual hierarchy while adapting every workflow to anime browsing and external mpv playback. This is an evolutionary domain conversion, not a visual redesign.

The application should feel like a finished terminal product rather than a provider fixture. A user must be able to launch anime-tui, discover real titles, search, inspect metadata and episodes, and start playback without encountering placeholder content or unexplained empty panels.

## Product assumptions

- Treat manga-tui's existing TUI as the visual baseline: preserve its panel composition, transparent background, thin borders, yellow focus and shortcut accents, blue selection, and semantic status colors.
- mpv owns video playback. Ratatui remains the browsing, metadata, episode selection, status, and recovery interface.
- The live provider is the runtime default. The fixture provider is limited to deterministic tests and an explicit development/fallback mode.
- Desktop terminals are the primary target, with a minimum graceful layout at 80 columns by 24 rows.
- Existing Ratatui components and `ratatui-image` are sufficient; no additional UI dependency is required.
- UI copy remains in English during this pass. Localization is a separate feature.

## Tech stack

- Rust 2024, Tokio, Reqwest, Scraper
- Ratatui 0.29 and Crossterm 0.29
- ratatui-image for cover art only
- mpv/yt-dlp for external playback
- SQLite through rusqlite for local history and resume state

## Commands

```shell
# Run
cargo run

# Quality gate
cargo fmt --all -- --check
cargo check --all-targets
cargo test --all-targets
cargo clippy --all-targets --all-features -- -D warnings
```

## Project structure

- `src/view/app.rs`: top-level routing, navigation, and shared modal behavior
- `src/view/pages/`: page state, events, loading, empty, and error behavior
- `src/view/widgets/`: visual rendering and reusable terminal components
- `src/backend/anime_provider/`: provider contracts and implementations
- `src/backend/mpv.rs`: playback IPC boundary
- `src/global.rs`: shared visual tokens and semantic styles
- `docs/specs/`: product specifications and acceptance criteria

## Visual system

### Color and emphasis

- Default foreground follows the terminal theme.
- Yellow marks the active tab, focused border, shortcut key, or pending/loading state.
- Blue marks the selected list row and completed state.
- Green marks ongoing/available/success.
- Red is reserved for actionable errors and destructive confirmation.
- Dim text is used for secondary metadata, never for required instructions.

### Layout

- Global tabs occupy one compact row plus a divider.
- Context actions remain adjacent to the panel they affect.
- Lists and detail panels share the available height; avoid large empty rectangles around a single item.
- Covers use a stable aspect-ratio area so loading does not shift adjacent text.
- Text wraps inside its panel and must never overwrite borders or adjacent panels.

### States

Every network-backed panel must render one of:

1. Loading: named operation and animated/progress feedback.
2. Content: stable list/detail geometry.
3. Empty: plain explanation and next action.
4. Error: concise cause, retry action, and access to details in the error log.

## Page requirements

### Home

- Show real popular and recently added titles, not fixture labels.
- The popular section combines selected cover, title, status, genres, and a short synopsis.
- Recently added content is a dense navigable strip/list with visible selection.
- An empty provider response renders an explicit empty state rather than a blank bordered panel.

### Search

- Search input and advanced-filter affordance remain visible at the top.
- Results use a stable list/detail split similar to manga-tui.
- Detail includes cover, title, status, genres, language/source metadata, and wrapped synopsis.
- While typing or loading, stale results remain visually distinguishable from current results.

### Anime detail

- Header shows cover, canonical title, status, genres, synopsis, source/language, and season context.
- Episodes are the primary lower panel and display number, title, language, watched/resume state, and availability.
- Playback action uses anime terminology (`Play`, `Resume`, `Watched`), never reader/page/scanlator language.

### Feed/history

- Use `Watch history` and `Plan to watch` terminology.
- Show an informative empty state with navigation back to search.
- Preserve search, paging, and destructive confirmation behavior.

### Player handoff

- The TUI displays which title/episode is opening, launch failure details, and a return action.
- mpv launch never uses a placeholder stream or `--no-video`.
- Closing or failing mpv returns the user to the anime detail page without orphaning a process or socket.

## Code style

Page state owns behavior and asynchronous transitions; widgets only render state. Layout calculations should use named areas and shared helpers rather than hard-coded coordinates.

```rust
match &self.state {
    LoadState::Loading(message) => render_loading(frame, area, message),
    LoadState::Ready(content) => render_content(frame, area, content),
    LoadState::Empty(message) => render_empty(frame, area, message),
    LoadState::Error(error) => render_error(frame, area, error),
}
```

## Testing strategy

- Provider parsers use saved HTML/JSON fixtures and malformed-response cases.
- Player tests use a mock launcher and never start a real mpv process.
- Ratatui `TestBackend` tests render key pages at 120×40 and 80×24, checking for panics, border corruption, and required labels.
- Navigation tests cover keyboard focus, retry, empty results, provider errors, and return from playback.
- Manual QA runs in Kitty with images enabled and in a terminal without image support.

## Boundaries

### Always

- Preserve terminal restoration on every exit/error path.
- Validate provider responses and surface HTTP/parser failures.
- Keep covers and video responsibilities separate.
- Run the full quality gate before handoff.

### Ask first

- Add a UI dependency.
- Replace the visual identity with a new theme.
- Change database schema without a migration.

### Never

- Ship fixture or sample media URLs as runtime defaults.
- Spawn mpv from unit tests.
- Hide provider failures behind empty successful responses.
- Render video through ratatui-image.
- Commit credentials, signed media URLs, cookies, or user history.

## Success criteria

- `cargo run` starts with the live provider and no `Fixture` copy appears.
- Home, search, anime detail, history, and player handoff all have loading, empty, content, and error states.
- At 120×40, the information density and panel balance are recognizably consistent with the manga-tui demo.
- At 80×24, no text overlaps borders and primary navigation remains usable.
- A real search result can be opened, its cover and episodes load, and selecting an episode passes its actual URL to mpv.
- Missing mpv/yt-dlp and provider outages produce recoverable UI errors.
- No unit test launches external playback.
- Format, all-target check, tests, and strict Clippy pass.

## Known current gaps

- `main.rs` still wires `FixtureAnimeProvider`.
- `AnimesOnline` identifies itself as `Fixture` and returns empty home collections.
- Bookmarked playback and direct episode playback return `Not implemented`.
- mpv still uses `--no-video`, a global socket, and a sample fallback stream.
- IPC progress is observed but discarded and not persisted.
- The crate-wide lint allowances hide dead and placeholder code.
