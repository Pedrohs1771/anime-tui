import os

# Fix player.rs
with open("src/view/pages/player.rs", "r") as f:
    c = f.read()

c = c.replace("use crate::view::app::{AppActions, SelectedPage};", 
              "use crate::view::app::AppActions;\nuse crate::view::pages::SelectedPage;")

with open("src/view/pages/player.rs", "w") as f:
    f.write(c)

# Clean up tasks/anime.rs
import re
with open("src/view/tasks/anime.rs", "r") as f:
    c = f.read()

# Replace any usages of downloader
# It has DownloadEpisode, DownloadAllEpisodes logic
# I'll just clear the match arms for those and return Ok(TaskState::Finished)
c = re.sub(
    r"AnimePageEvents::DownloadEpisode\(id_episode\) => \{[\s\S]*?\}",
    "AnimePageEvents::DownloadEpisode(id_episode) => {}",
    c
)

c = re.sub(
    r"AnimePageEvents::DownloadAllEpisodes => \{[\s\S]*?\}",
    "AnimePageEvents::DownloadAllEpisodes => {}",
    c
)

with open("src/view/tasks/anime.rs", "w") as f:
    f.write(c)
