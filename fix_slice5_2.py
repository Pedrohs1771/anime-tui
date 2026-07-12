import re

with open("src/view/app.rs", "r") as f:
    c = f.read()

# Fix AnimePlayer::new invocation
c = re.sub(
    r"let mut anime_reader = AnimePlayer::new\([\s\S]*?\.with_anime_title\([^)]*\)\s*(\.with_tracker\([^)]*\))?;",
    r"""let mut anime_reader = AnimePlayer::new(
            episode_to_read,
            anime_to_read.list.clone(),
            self.anilist_client.clone(),
        )
        .with_global_sender(self.global_event_tx.clone());""",
    c
)

with open("src/view/app.rs", "w") as f:
    f.write(c)

with open("src/view/pages/player.rs", "r") as f:
    c = f.read()

c = c.replace("use crate::view::app::AppActions;", "")
c = c.replace("AppActions", "Events")

with open("src/view/pages/player.rs", "w") as f:
    f.write(c)
