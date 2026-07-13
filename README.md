# anime-tui

Anime no terminal, com catálogo AniList, fontes PT-BR/English em fallback automático e reprodução direta no MPV.

## Instalação Linux em um comando

```sh
curl -fsSL https://raw.githubusercontent.com/Pedrohs1771/anime-tui/main/install.sh | sh
```

Depois, abra em qualquer terminal:

```sh
anime-tui
```

O instalador:

- detecta Debian/Ubuntu, Arch/Manjaro, Fedora, openSUSE, Alpine ou Void Linux;
- instala automaticamente MPV, yt-dlp, FFmpeg e certificados;
- verifica o binário de release com SHA-256;
- usa uma compilação release local quando não houver um binário compatível;
- instala `anime-tui` em `/usr/local/bin` (ou `~/.local/bin` sem acesso administrativo).

Para conferir o ambiente e a saúde dos componentes:

```sh
anime-tui doctor
```

## Recursos

- Home, busca e feed editorial com metadados e capas do AniList.
- Preferência global PT-BR ou English aplicada ao catálogo, episódios e fontes.
- Malha de provedores com fallback automático por episódio e isolamento de fontes instáveis.
- Reprodução direta no MPV com headers específicos de cada CDN e resolução de embeds Blogger.
- Histórico, retomada no segundo exato, próximo episódio e sincronização opcional com AniList.
- Lista contínua de episódios, sem paginação ou novas requisições ao rolar.
- Perfis opcionais de upscale para MPV, incluindo shaders empacotados no próprio binário.
- Cache local de capas e catálogo para navegação responsiva.

## Atalhos principais

| Tecla | Ação |
| --- | --- |
| `F1` | Início |
| `F2` | Buscar |
| `F3` | Feed |
| `F4` | Configurações |
| `j` / `k` ou setas | Descer / subir |
| `Enter` | Abrir ou reproduzir |
| `f` | Ir diretamente a um episódio |
| `t` | Inverter a ordem dos episódios |
| `l` | Escolher idioma disponível |
| `Esc` / `q` | Voltar |

Os controles de reprodução permanecem disponíveis na janela do MPV.

## Configuração e dados

Os caminhos usados pelo aplicativo podem ser consultados com:

```sh
anime-tui --data-dir
anime-tui --config-dir
```

No Linux, os dados ficam normalmente em `~/.local/share/anime-tui`. Para mudar o local:

```sh
export ANIME_TUI_DATA_DIR="$HOME/.local/share/anime-tui"
```

O AniList é opcional:

```sh
anime-tui anilist init
anime-tui anilist check
```

## Desenvolvimento

```sh
git clone https://github.com/Pedrohs1771/anime-tui.git
cd anime-tui
cargo run --release
```

Gate local completo:

```sh
cargo fmt --all -- --check
cargo check --all-targets
cargo test --all-targets
cargo clippy --all-targets --all-features -- -D warnings
```

Novas fontes podem ser implementadas pelo SDK documentado em [docs/PROVIDER_SDK.md](docs/PROVIDER_SDK.md). Os adaptadores ficam em `src/backend/provider_sdk/providers/` e o registro central em `src/backend/provider_sdk/providers/registry.rs`.

## Aviso

Fontes externas podem mudar ou ficar indisponíveis sem aviso. O anime-tui trata falhas como recuperáveis e tenta a próxima fonte compatível. Acesse apenas conteúdo que você tenha autorização para assistir e respeite os termos aplicáveis.

## Créditos

anime-tui é derivado do [manga-tui](https://github.com/josueBarretogit/manga-tui) e mantém a licença MIT. Obrigado às comunidades Rust, Ratatui, MPV, AniList e ao projeto original.
