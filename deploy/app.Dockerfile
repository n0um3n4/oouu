FROM docker.io/library/node:22.22.2-bookworm-slim@sha256:868499d55378719bffa87b0ed1f099591823c029b543043c09c2483468e93201 AS browser

WORKDIR /source
COPY apps/ui/package.json apps/ui/package-lock.json ./
RUN npm ci --ignore-scripts --no-audit --no-fund
COPY apps/ui/ ./
RUN --network=none npm run build

FROM docker.io/library/rust:1.95.0-bookworm@sha256:6258907abe69656e41cd992e0b705cdcfabcbbe3db374f92ed2d47121282d4a1 AS build

WORKDIR /source
COPY Cargo.toml Cargo.lock ./
COPY crates/api/Cargo.toml crates/api/
COPY crates/core/Cargo.toml crates/core/
RUN cargo fetch --locked
RUN --network=none --mount=type=bind,target=/inputs --mount=type=cache,id=oouu-release-target,target=/build \
    cargo build --manifest-path /inputs/Cargo.toml --target-dir /build \
      --release --locked --offline --jobs 2 --bin oouu-api && cp /build/release/oouu-api /oouu-api

FROM docker.io/library/debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e
RUN install -d -m 0700 -o 10001 -g 10001 /state /ipc /web /model-ipc /models
COPY --from=build /oouu-api /usr/local/bin/oouu-api
COPY --from=browser /source/dist /ui
COPY apps/ui/icons/LICENSE /licenses/Heroicons-MIT
USER 10001:10001
ENTRYPOINT ["/usr/local/bin/oouu-api"]
CMD ["8787", "/state", "/ui", "--run-demos", "--import-socket", "/ipc/sales.sock", "--retain-imports", "--packaged"]
