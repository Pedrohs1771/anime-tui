import os

def replace_in_file(filepath):
    try:
        with open(filepath, 'r', encoding='utf-8') as f:
            content = f.read()
    except:
        return
    
    new_content = content.replace("MangaDownloads", "AnimeDownloads")
    new_content = new_content.replace("mangaDownloads", "animeDownloads")
    
    if new_content != content:
        with open(filepath, 'w', encoding='utf-8') as f:
            f.write(new_content)

for dirpath, _, filenames in os.walk("/home/pedrohs/anime-tui/src"):
    for filename in filenames:
        replace_in_file(os.path.join(dirpath, filename))
