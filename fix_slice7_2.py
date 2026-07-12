import re

with open("src/view/app.rs", "r") as f:
    c = f.read()

c = c.replace(
    'number: crate::backend::anime_provider::EpisodeNumber { sort_key: 1.0, human_readable: "1".to_string() },',
    'number: crate::backend::anime_provider::EpisodeNumber { sort_key: 1.0, raw: "1".to_string() },'
)

with open("src/view/app.rs", "w") as f:
    f.write(c)
