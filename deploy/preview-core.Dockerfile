FROM docker.io/library/rust:1.95.0-bookworm@sha256:6258907abe69656e41cd992e0b705cdcfabcbbe3db374f92ed2d47121282d4a1 AS build

WORKDIR /source
COPY Cargo.toml Cargo.lock ./
COPY crates/api/Cargo.toml crates/api/
COPY crates/core/Cargo.toml crates/core/
RUN cargo fetch --locked

# The launcher supplies a build context containing only the reviewed source inventory.
RUN --network=none --mount=type=bind,target=/inputs \
    cargo build --manifest-path /inputs/Cargo.toml --target-dir /build \
      --locked --offline --release --jobs 2 -p oouu-core --bin sales_fixture

FROM docker.io/library/debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e

COPY --from=build /build/release/sales_fixture /usr/local/bin/sales_fixture
USER 10001:10001
ENTRYPOINT ["/usr/local/bin/sales_fixture"]
