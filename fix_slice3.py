import os

# 1. Add FromStr to EpisodeNumber in src/backend/anime_provider.rs
with open("src/backend/anime_provider.rs", "r") as f:
    content = f.read()

from_str_impl = """
impl std::str::FromStr for EpisodeNumber {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let sort_key = s.parse::<f64>().unwrap_or(0.0);
        Ok(Self {
            raw: s.to_string(),
            sort_key,
        })
    }
}
"""

if "impl std::str::FromStr for EpisodeNumber" not in content:
    content = content.replace("impl std::fmt::Display for EpisodeNumber {", from_str_impl + "\nimpl std::fmt::Display for EpisodeNumber {")
    with open("src/backend/anime_provider.rs", "w") as f:
        f.write(content)

# 2. Fix missing kind in Installments
for fpath in [
    "src/backend/anime_provider/mangadex/api_responses.rs",
    "src/backend/anime_provider/mangapill/response.rs",
    "src/backend/anime_provider/weebcentral/response.rs"
]:
    try:
        with open(fpath, "r") as f:
            c = f.read()
        if "kind:" not in c and "Installments {" in c:
            c = c.replace("Installments {", "Installments { kind: InstallmentKind::TvSeason,")
            with open(fpath, "w") as f:
                f.write(c)
    except:
        pass

# 3. Fix mismatched type in mangapill.rs
try:
    with open("src/backend/anime_provider/mangapill.rs", "r") as f:
        c = f.read()
    c = c.replace("number: episode.number,", "number: episode.number.to_string().parse().unwrap(),")
    with open("src/backend/anime_provider/mangapill.rs", "w") as f:
        f.write(c)
except:
    pass

# 4. Fix view pages anime.rs and reader.rs for .number as u32
try:
    with open("src/view/pages/anime.rs", "r") as f:
        c = f.read()
    c = c.replace("episode_to_read.number as u32", "episode_to_read.number.sort_key as u32")
    with open("src/view/pages/anime.rs", "w") as f:
        f.write(c)
except:
    pass

try:
    with open("src/view/pages/reader.rs", "r") as f:
        c = f.read()
    c = c.replace("episode_to_track.number as u32", "episode_to_track.number.sort_key as u32")
    c = c.replace("self.current_episode.number)", "self.current_episode.number.sort_key)")
    with open("src/view/pages/reader.rs", "w") as f:
        f.write(c)
except:
    pass
