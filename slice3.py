import os
import subprocess

replacements = [
    ("Manga", "Anime"),
    ("manga", "anime"),
    ("MANGA", "ANIME"),
    ("Chapter", "Episode"),
    ("chapter", "episode"),
    ("CHAPTER", "EPISODE"),
    ("Volume", "Installment"),
    ("volume", "installment"),
    ("VOLUME", "INSTALLMENT"),
]

restorations = [
    ("animedex", "mangadex"),
    ("Animedex", "Mangadex"),
    ("animepill", "mangapill"),
    ("Animepill", "Mangapill"),
    ("animenato", "manganato"),
    ("Animenato", "Manganato"),
]

def replace_in_file(filepath):
    try:
        with open(filepath, 'r', encoding='utf-8') as f:
            content = f.read()
    except:
        return False
    
    new_content = content
    for old, new in replacements:
        new_content = new_content.replace(old, new)
        
    for old, new in restorations:
        new_content = new_content.replace(old, new)
        
    if new_content != content:
        with open(filepath, 'w', encoding='utf-8') as f:
            f.write(new_content)
        return True
    return False

def rename_file_or_dir(path):
    dirname, basename = os.path.split(path)
    new_basename = basename
    for old, new in replacements:
        new_basename = new_basename.replace(old, new)
    for old, new in restorations:
        new_basename = new_basename.replace(old, new)
        
    if new_basename != basename:
        new_path = os.path.join(dirname, new_basename)
        try:
            subprocess.run(["git", "mv", path, new_path], check=True, stderr=subprocess.DEVNULL)
        except subprocess.CalledProcessError:
            os.rename(path, new_path)
        return new_path
    return path

for dirpath, dirnames, filenames in os.walk("/home/pedrohs/anime-tui/src"):
    for filename in filenames:
        replace_in_file(os.path.join(dirpath, filename))

for dirpath, dirnames, filenames in os.walk("/home/pedrohs/anime-tui/src", topdown=False):
    for filename in filenames:
        rename_file_or_dir(os.path.join(dirpath, filename))
    for dirname in dirnames:
        rename_file_or_dir(os.path.join(dirpath, dirname))
