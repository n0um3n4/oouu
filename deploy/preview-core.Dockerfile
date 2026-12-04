FROM docker.io/library/rust:1.95.0-bookworm@sha256:6258907abe69656e41cd992e0b705cdcfabcbbe3db374f92ed2d47121282d4a1 AS build

WORKDIR /source
COPY Cargo.toml Cargo.lock ./
COPY crates/api/Cargo.toml crates/api/
COPY crates/core/Cargo.toml crates/core/
RUN cargo fetch --locked

COPY crates/core/src/ crates/core/src/
COPY examples/demos/ examples/demos/
COPY examples/sales.fixture.csv examples/spreadsheet_report_deterministic.json examples/
COPY models/catalog/qwen2.5-0.5b-q4-k-m.json models/catalog/
COPY quality/demo-result.json quality/
RUN --network=none cargo build --locked --offline --release --jobs 2 -p oouu-core --bin sales_fixture

FROM docker.io/library/debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e

COPY --from=build /source/target/release/sales_fixture /usr/local/bin/sales_fixture
USER 10001:10001
ENTRYPOINT ["/usr/local/bin/sales_fixture"]
