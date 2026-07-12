# AniList integration

anime-tui can synchronize anime list status and episode progress with AniList. Precise playback time remains local because AniList tracks completed episode numbers, not seconds watched.

## Setup using the system keyring

1. Sign in to AniList and create a client under **Settings → Developer**.
2. Run the setup command and follow the prompts:

   ```shell
   anime-tui anilist init
   ```

3. Verify the stored credentials:

   ```shell
   anime-tui anilist check
   ```

Credentials entered through the setup command are stored through the operating system keyring.

## Setup using the config file

Run `anime-tui --config-dir` to locate `config.toml`, then configure:

```toml
track_reading_history = true

[anilist]
client_id = ""
access_token = ""
```

Leave either credential empty, or set `track_reading_history = false`, to disable synchronization from the config file. Do not commit or share a config file containing an access token.
