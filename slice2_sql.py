import re

files = [
    "/home/pedrohs/anime-tui/src/backend/database.rs",
    "/home/pedrohs/anime-tui/src/backend/migration.rs",
    "/home/pedrohs/anime-tui/src/backend/database_scheme.md"
]

def replace_sql(filepath):
    try:
        with open(filepath, 'r', encoding='utf-8') as f:
            content = f.read()
    except:
        return
        
    content = content.replace('TABLE if not exists mangas', 'TABLE if not exists animes')
    content = content.replace('TABLE mangas', 'TABLE animes')
    content = content.replace('TABLE if not exists chapters', 'TABLE if not exists episodes')
    content = content.replace('TABLE chapters', 'TABLE episodes')
    content = content.replace('manga_history_union', 'anime_history_union')
    content = content.replace('FROM mangas', 'FROM animes')
    content = content.replace('INTO mangas', 'INTO animes')
    content = content.replace('UPDATE mangas', 'UPDATE animes')
    content = content.replace('FROM chapters', 'FROM episodes')
    content = content.replace('INTO chapters', 'INTO episodes')
    content = content.replace('UPDATE chapters', 'UPDATE episodes')
    content = content.replace('JOIN chapters', 'JOIN episodes')
    
    with open(filepath, 'w', encoding='utf-8') as f:
        f.write(content)

for f in files:
    replace_sql(f)
