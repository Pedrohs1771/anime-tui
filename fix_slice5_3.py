import re

with open("src/view/tasks/anime.rs", "r") as f:
    c = f.read()

# Remove downloader imports
c = re.sub(r"use crate::backend::anime_downloader::.*?\n", "", c)

# Empty download_all_episodes
c = re.sub(
    r"pub async fn download_all_episodes<T: AnimePageProvider>\(args: DownloadAllEpisodes<T>\) \{[\s\S]*?\n\}",
    "pub async fn download_all_episodes<T: AnimePageProvider>(args: DownloadAllEpisodes<T>) {\n    // Download logic removed for player MVP\n    args.tx.send(AnimePageEvents::DownloadAllEpisodesError).ok();\n}",
    c
)

# Empty download_single_episode
c = re.sub(
    r"pub async fn download_single_episode<T: AnimePageProvider, S: AnimeTracker>\(args: DownloadSingleEpisode<T, S>\) \{[\s\S]*?\n\}",
    "pub async fn download_single_episode<T: AnimePageProvider, S: AnimeTracker>(args: DownloadSingleEpisode<T, S>) {\n    // Download logic removed for player MVP\n    args.tx.send(AnimePageEvents::DownloadError(args.episode.id)).ok();\n}",
    c
)

with open("src/view/tasks/anime.rs", "w") as f:
    f.write(c)
