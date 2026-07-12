import re

def replace_in_file(filepath, replacements):
    try:
        with open(filepath, 'r', encoding='utf-8') as f:
            content = f.read()
    except:
        return
    for old, new in replacements:
        content = content.replace(old, new)
    with open(filepath, 'w', encoding='utf-8') as f:
        f.write(content)

replace_in_file("src/view/pages/anime.rs", [
    ("Read episode", "Play episode"),
    ("Read bookmark", "Play bookmark"),
    ("read a episode", "play an episode"),
    ("ReadEpisode", "PlayEpisode"),
    ("read_episode", "play_episode"),
    ("read_error", "play_error"),
    ("ReadError", "PlayError"),
    ("reader_page", "player_page"),
])

replace_in_file("src/view/app.rs", [
    ("anime_reader", "anime_player"),
    ("reader_page", "player_page"),
    ("Reader tab", "Player tab"),
])
