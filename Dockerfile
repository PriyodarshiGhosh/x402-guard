FROM node:24-bookworm-slim AS gateway-build
WORKDIR /app
COPY package.json package-lock.json ./
RUN npm ci
COPY tsconfig.json ./
COPY src ./src
RUN npm run build

FROM node:24-bookworm-slim AS gateway
ENV NODE_ENV=production
WORKDIR /app
COPY --from=gateway-build /app/node_modules ./node_modules
COPY --from=gateway-build /app/dist ./dist
COPY package.json ./package.json
RUN mkdir -p /app/data && chown -R node:node /app
USER node
EXPOSE 4024
CMD ["node", "dist/proxy.js"]

FROM rust:1.94-bookworm AS rust-build
WORKDIR /app
COPY rust ./rust
RUN cargo build --manifest-path rust/Cargo.toml --release --locked \
    -p x402-guard-control-plane \
    --bin x402-guard-control-plane --bin approval_admin --bin bootstrap_tenant --bin policy_admin --bin credential_admin

FROM debian:bookworm-slim AS control-plane
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --create-home x402guard
WORKDIR /app
COPY --from=rust-build /app/rust/target/release/x402-guard-control-plane /app/x402-guard-control-plane
COPY --from=rust-build /app/rust/target/release/approval_admin /app/approval_admin
COPY --from=rust-build /app/rust/target/release/bootstrap_tenant /app/bootstrap_tenant
COPY --from=rust-build /app/rust/target/release/policy_admin /app/policy_admin
COPY --from=rust-build /app/rust/target/release/credential_admin /app/credential_admin
USER x402guard
EXPOSE 4025
CMD ["/app/x402-guard-control-plane"]
