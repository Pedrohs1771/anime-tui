import re

with open("src/view/app.rs", "r") as f:
    c = f.read()

c = c.replace("self.anilist_client.clone()", "anime_tracker")

with open("src/view/app.rs", "w") as f:
    f.write(c)

with open("src/view/pages/player.rs", "r") as f:
    c = f.read()

c = c.replace("anilist_client: Option<Anilist>", "anime_tracker: Option<S>")
c = c.replace("pub anilist_client: Option<Anilist>,", "pub anime_tracker: Option<S>,")
c = c.replace("pub struct AnimePlayer {", "pub struct AnimePlayer<S: crate::backend::tracker::AnimeTracker> {")
c = c.replace("impl AnimePlayer {", "impl<S: crate::backend::tracker::AnimeTracker> AnimePlayer<S> {")
c = c.replace("type State = AnimePlayer;", "type State = AnimePlayer<S>;")
c = c.replace("Events::GoToPreviousTab", "Events::GoToHome")

with open("src/view/pages/player.rs", "w") as f:
    f.write(c)

with open("src/view/widgets/player.rs", "r") as f:
    c = f.read()

c = c.replace("type State = AnimePlayer;", "type State = AnimePlayer<S>;")
c = c.replace("impl StatefulWidget for PlayerWidget {", "impl<S: crate::backend::tracker::AnimeTracker> StatefulWidget for PlayerWidget<S> {")
c = c.replace("pub struct PlayerWidget;", "pub struct PlayerWidget<S: crate::backend::tracker::AnimeTracker> { _marker: std::marker::PhantomData<S> }")
c = c.replace("#[derive(Default)]\npub struct PlayerWidget", "pub struct PlayerWidget")
c = c.replace("PlayerWidget::default()", "PlayerWidget { _marker: std::marker::PhantomData }")

with open("src/view/widgets/player.rs", "w") as f:
    f.write(c)
