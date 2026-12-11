### Builder stage: compile cigen from source
FROM rust:1.88 AS builder
WORKDIR /app

# build.rs generates the plugin protocol with protoc
RUN apt-get update && apt-get install -y --no-install-recommends protobuf-compiler \
 && rm -rf /var/lib/apt/lists/*

# Copy source and build cigen with its provider plugins, and cigen-starlark (outside the workspace)
COPY . .
RUN cargo build --release --locked -p cigen -p cigen-provider-github -p cigen-provider-circleci --bins \
 && cargo build --release --locked --manifest-path crates/cigen-starlark/Cargo.toml --target-dir target

### Runtime stage
FROM debian:bookworm-slim

RUN apt-get update && apt-get install -y --no-install-recommends --no-upgrade \
    ca-certificates curl jq bash git \
 && rm -rf /var/lib/apt/lists/* /var/cache/apt/archives/*

# cigen finds its providers and its `.star` evaluator beside its own executable
COPY --from=builder /app/target/release/cigen /app/target/release/cigen-provider-github \
     /app/target/release/cigen-provider-circleci /app/target/release/cigen-starlark /usr/local/bin/

ENTRYPOINT ["cigen"]
