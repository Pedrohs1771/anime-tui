import os

replacements = [
    ("mangas", "animes"),
    ("chapters", "episodes"),
    ("manga_history_union", "anime_history_union"),
    ("manga_id", "anime_id"),
    ("chapter_id", "episode_id"),
    ("chapter_title", "episode_title"),
    ("manga_title", "anime_title"),
    ("chapter_number", "episode_number"),
]

def replace_in_file(filepath):
    try:
        with open(filepath, 'r', encoding='utf-8') as f:
            content = f.read()
    except:
        return
    
    new_content = content
    for old, new in replacements:
        new_content = new_content.replace(old, new)
        
    if new_content != content:
        with open(filepath, 'w', encoding='utf-8') as f:
            f.write(new_content)
        print(f"Updated {filepath}")

replace_in_file("/home/pedrohs/anime-tui/src/backend/database.rs")
replace_in_file("/home/pedrohs/anime-tui/src/backend/migration.rs")
replace_in_file("/home/pedrohs/anime-tui/src/backend/database_scheme.md")
