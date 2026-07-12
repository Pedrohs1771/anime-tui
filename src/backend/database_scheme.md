# Anime-tui sqlite database

# app_version

This table is used to keep track of what version the user has installed on their machines, maybe this will be useful for future updates idk 

- version
    - type: TEXT PRIMARY KEY 


# history_types

The types of history, which are : `ReadingHistory` and `PlanToRead`

- id 
    - type: INTEGER PRIMARY KEY AUTOINCREMENT 
- name 
    - type: TEXT NOT NULL UNIQUE 

# animes

To store which animes the user is reading        

- id
    - type : TEXT  PRIMARY KEY
- title
    - type: TEXT  NOT NULL,
- created_at
    - type: DATETIME DEFAULT (datetime('now'))
- updated_at
    - type: DATETIME DEFAULT (datetime('now'))
- last_read
    - type: DATETIME DEFAULT (datetime('now'))
- deleted_at
    - type: DATETIME NULL
- img_url
    - type: TEXT NULL

# episodes 

To know which episodes the user has read

- id
    - type: TEXT  PRIMARY KEY
- title
    - type: TEXT  NOT NULL
- anime_id
    - type: TEXT  NOT NULL
- is_read
    - type: BOOLEAN NOT NULL DEFAULT 0
- is_downloaded
    - type: BOOLEAN NOT NULL DEFAULT 0

FOREIGN KEY (anime_id) REFERENCES animes (id)

# anime_history_union

To query animes that are in reading history or plan to read

- anime_id
    - type: TEXT 
- type_id
    - type: INTEGER 

PRIMARY KEY (anime_id, type_id),
FOREIGN KEY (anime_id) REFERENCES animes (id),
FOREIGN KEY (type_id) REFERENCES history_types (id)
