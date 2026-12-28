FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY apps/ ./apps/
COPY crates/ ./crates/
RUN cargo build --locked --release -p server --bin lumenshot-server

FROM debian:bookworm-slim
# A new Docker volume inherits this private directory tree on first mount.
RUN install -d -m 0700 -o 10001 -g 10001 /data /data/images /data/revoked
COPY --from=build /src/target/release/lumenshot-server /usr/local/bin/lumenshot-server
ENV LUMENSHOT_DATA_DIR=/data
USER 10001:10001
ENTRYPOINT ["/usr/local/bin/lumenshot-server"]
CMD ["serve"]
