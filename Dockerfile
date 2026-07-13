FROM rust:latest AS builder
WORKDIR /app

RUN apt-get update \
    && apt-get install -y --no-install-recommends libdbus-1-dev libssl-dev pkg-config \
    && rm -rf /var/lib/apt/lists/*

COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release

FROM debian:bookworm-slim
WORKDIR /app

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates libdbus-1-3 mpv yt-dlp \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/target/release/anime-tui /usr/local/bin/anime-tui

ENV TERM=xterm-256color
ENTRYPOINT ["anime-tui"]
