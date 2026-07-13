# Fontes de anime do anime-tui

A pasta oficial dos adapters é:

```text
src/backend/provider_sdk/providers/
├── example.rs          # modelo copiável
├── registry.rs         # ordem e registro da malha
├── blogger.rs          # resolvedor compartilhado Blogger → GoogleVideo
├── anitube.rs
├── betterflix.rs
├── gogoanime.rs
├── goyabu.rs
├── anroll.rs
├── anime_fire.rs
├── anime_world.rs
└── animes_online.rs
```

A TUI consulta apenas `SourceRegistry`. Busca e detalhes são executados em
paralelo, resultados iguais são agrupados, episódios de aliases são unidos e a
reprodução tenta os candidatos diretos por saúde. Uma fonte que falhar não
impede as demais nem recebe permissão para enviar uma página HTML ao MPV.

## Como adicionar uma fonte

1. Copie `providers/example.rs` para um novo módulo.
2. Implemente `CatalogSource::search` e `CatalogSource::details` com IDs estáveis.
3. Declare idioma BCP-47, capacidade, prioridade e timeout no manifesto.
4. Só declare `Playable` e implemente `resolve` quando retornar mídia direta.
5. Exporte o módulo em `providers/mod.rs`.
6. Registre uma instância em `SourceRegistry::bundled`, em `registry.rs`.
7. Adicione testes de parser e um teste ao vivo ignorado que abra um frame no MPV.

O arquivo `example.rs` é deliberadamente `CatalogOnly`: copiar o exemplo nunca
faz uma fonte não validada entrar por engano na reprodução.

## Gates para reprodução

Uma fonte reproduzível precisa:

1. usar HTTPS com validação TLS normal;
2. entregar HLS/MP4/DASH ou resolver o host para mídia direta;
3. carregar no candidato seus próprios headers, áudio e legendas;
4. ter timeout curto e não segurar lock durante rede;
5. nunca inventar episódio, temporada, qualidade ou disponibilidade;
6. passar um probe real no MPV.

`CatalogOnly` pesquisa e lista episódios, mas não emite mídia. `External`
representa um adapter que ainda devolve página, trailer ou associação insegura.
Essas fontes aumentam a descoberta sem contaminar o player; se só elas tiverem
um título, a malha ainda tenta o fallback AllAnime pelo título canônico.

## Blogger

Goyabu e AnimesOnlineCC usam o resolvedor comum de `blogger.rs`. Ele não envia
o iframe ao MPV: extrai o token, chama o RPC atual `WcwnYd`, ordena os formatos
assinados GoogleVideo e preserva `Referer` e `User-Agent`. O player traduz
`User-Agent` para o argumento próprio do MPV, necessário porque o stream é
assinado também para esse cabeçalho.

## Registro atual — 13 de julho de 2026

| Ordem | Fonte | Idioma | Capacidade na malha |
|---:|---|---|---|
| 1 | AniTube | PT-BR | reproduzível, HLS direto |
| 2 | Betterflix | PT-BR/INT | catálogo; player ainda não é mídia direta confiável |
| 3 | Gogoanime | inglês | externa; página 9AnimeTV não entra no MPV |
| 4 | Goyabu | PT-BR | reproduzível via Blogger RPC |
| 5 | Anroll | PT-BR | externa; Playerflix ainda precisa de resolver dedicado |
| 6 | AnimeFire | PT-BR | reproduzível, MP4 direto |
| 7 | AnimeWorld | italiano/inglês | externa; adapter entregue pode retornar trailer |
| 8 | AnimesOnlineCC | PT-BR | reproduzível via Blogger RPC |

AllAnime é o fallback direto em inglês e fica na camada de playback porque
também resolve hosts como WixMP, MP4Upload e OK.ru. Portanto o estado agregado
é: **5 reproduzíveis, 1 somente catálogo e 3 externas**.

Os adapters continuam na ordem solicitada em `SourceRegistry::bundled`. A
ordem não promete que todo site estará sempre online; ela garante que uma
quebra isolada seja limitada por timeout, cache, health score e fallback.
