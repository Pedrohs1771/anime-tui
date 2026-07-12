import re

with open("src/backend/anime_provider.rs", "r") as f:
    c = f.read()

c = c.replace("impl SortedInstallments { kind: InstallmentKind::Season,", "impl SortedInstallments {")
c = c.replace("kind: InstallmentKind::Season,", "kind: InstallmentKind::TvSeason,")

with open("src/backend/anime_provider.rs", "w") as f:
    f.write(c)

with open("src/view/app.rs", "r") as f:
    c = f.read()

c = c.replace("SortedInstallments::ne(", "SortedInstallments::new(")
c = c.replace("Installments { kind: InstallmentKind::Season,", "Installments { kind: InstallmentKind::TvSeason,")
c = c.replace("number: EpisodeNumber { sort_key: 1.0, human_readable: \"1\".to_string() },", "number: EpisodeNumber { sort_key: 1.0, human_readable: \"1\".to_string() },")

with open("src/view/app.rs", "w") as f:
    f.write(c)
