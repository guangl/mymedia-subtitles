FROM rust:slim-bookworm AS build
WORKDIR /src
RUN apt-get update && apt-get install -y --no-install-recommends cmake g++ make
COPY Cargo.toml Cargo.lock build.rs ./
COPY core/ core/
COPY src/ src/
RUN cargo build --locked --release --bin mymedia-subtitles
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates ffmpeg && rm -rf /var/lib/apt/lists/*
COPY LICENSE NOTICE THIRD_PARTY.md /usr/share/doc/mymedia-subtitles/
COPY --from=build /src/target/release/mymedia-subtitles /usr/local/bin/
USER 65532:65532
EXPOSE 8791
ENTRYPOINT ["mymedia-subtitles"]
CMD ["serve", "0.0.0.0:8791"]
