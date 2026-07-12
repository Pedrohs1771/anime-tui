import os

replacements = [
    ("chapter.manga_id", "chapter.anime_id"),
    ("history.mangas", "history.animes"),
    ("get_chapters_history_status", "get_episodes_history_status"),
    ("chapter_id:", "episode_id:"),
    ("manga_id:", "anime_id:"),
    ("chapter_title:", "episode_title:"),
    ("manga_title:", "anime_title:"),
    (".mangas", ".animes"),
]

files = [
    "/home/pedrohs/anime-tui/src/backend/manga_provider/mangadex.rs",
    "/home/pedrohs/anime-tui/src/backend/manga_provider/mangapill.rs",
    "/home/pedrohs/anime-tui/src/backend/manga_provider/weebcentral.rs",
    "/home/pedrohs/anime-tui/src/view/pages/feed.rs",
    "/home/pedrohs/anime-tui/src/view/pages/manga.rs",
    "/home/pedrohs/anime-tui/src/view/pages/reader.rs",
    "/home/pedrohs/anime-tui/src/view/widgets/feed.rs",
]

for filepath in files:
    try:
        with open(filepath, 'r', encoding='utf-8') as f:
            content = f.read()
    except:
        continue
    
    new_content = content
    for old, new in replacements:
        new_content = new_content.replace(old, new)
        
    if new_content != content:
        with open(filepath, 'w', encoding='utf-8') as f:
            f.write(new_content)
        print(f"Fixed {filepath}")
