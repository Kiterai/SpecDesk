FROM node:24-bookworm-slim AS frontend
WORKDIR /app/frontend
COPY frontend/package*.json ./
RUN npm ci
COPY frontend/ ./
RUN npm run build

FROM rust:1.99-bookworm AS backend
WORKDIR /app
COPY backend/ ./
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/* && useradd --system --uid 10001 specdesk && mkdir /data && chown specdesk /data
WORKDIR /app
COPY --from=backend /app/target/release/specdesk /app/specdesk
COPY --from=frontend /app/frontend/dist /app/public
USER specdesk
ENV DATABASE_PATH=/data/specdesk.db BIND_ADDRESS=0.0.0.0:8080 STATIC_PATH=/app/public
EXPOSE 8080
CMD ["/app/specdesk"]
