# Build from the repository root: docker compose -f gateway/compose.yaml build
FROM rust:1.95-bookworm AS build
WORKDIR /src
ENV CARGO_TARGET_DIR=/target
COPY contracts contracts
COPY gateway gateway
COPY node node
COPY client client
RUN cd gateway && cargo build --release --bin uncle-gateway \
 && cd ../node && cargo build --release \
 && cd ../client && cargo build --release --example probe

FROM debian:bookworm-slim
COPY --from=build /target/release/uncle-gateway /target/release/uncle-node /target/release/examples/probe /usr/local/bin/
