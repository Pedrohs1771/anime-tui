import re

with open("src/backend/tracker/anilist.rs", "r") as f:
    c = f.read()

# Fix struct MarkAnimeAsReadQuery
c = re.sub(
    r"pub struct MarkAnimeAsReadQuery \{\n    id: u32,\n    episode_count: u32,\n    installment_number: u32,\n\}",
    "pub struct MarkAnimeAsReadQuery {\n    id: u32,\n    episode_count: u32,\n}",
    c
)

c = re.sub(
    r"fn new\(id: u32, episode_count: u32, installment_number: u32\) -> Self \{\n        Self \{\n            id,\n            episode_count,\n            installment_number,\n        \}\n    \}",
    "fn new(id: u32, episode_count: u32) -> Self {\n        Self {\n            id,\n            episode_count,\n        }\n    }",
    c
)

# Fix graphql mutation
c = re.sub(
    r"mutation \(\$id: Int, \$progress: Int, \$progressInstallments : Int\) \{",
    "mutation ($id: Int, $progress: Int) {",
    c
)

c = re.sub(
    r"SaveMediaListEntry\(mediaId: \$id, progress: \$progress, progressInstallments : \$progressInstallments, status: CURRENT\) \{",
    "SaveMediaListEntry(mediaId: $id, progress: $progress, status: CURRENT) {",
    c
)

c = re.sub(
    r"\"id\" : self\.id,\n            \"progress\" : self\.episode_count,\n            \"progressInstallments\" : self\.installment_number",
    '"id" : self.id,\n            "progress" : self.episode_count',
    c
)

c = re.sub(
    r"\"id\" : 123,\n                  \"progress\" : 2,\n                  \"progressInstallments\" : 1",
    '"id" : 123,\n                  "progress" : 2',
    c
)

# Fix instantiation
c = c.replace(
    "MarkAnimeAsReadQuery::new(anime.id.parse().unwrap_or(0), anime.episode_number, anime.installment_number.unwrap_or(0))",
    "MarkAnimeAsReadQuery::new(anime.id.parse().unwrap_or(0), anime.episode_number)"
)

c = c.replace(
    "let mark_as_read_query = MarkAnimeAsReadQuery::new(123, 2, 1);",
    "let mark_as_read_query = MarkAnimeAsReadQuery::new(123, 2);"
)

c = c.replace(
    "let expected_body_sent = MarkAnimeAsReadQuery::new(anime_id, episode, installment_number).into_json();",
    "let expected_body_sent = MarkAnimeAsReadQuery::new(anime_id, episode).into_json();"
)

with open("src/backend/tracker/anilist.rs", "w") as f:
    f.write(c)
