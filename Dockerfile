# 多阶段构建：Node 构建 Vue 3.6 Vapor 前端 -> Rust 构建 Axum 后端 -> 精简运行时
# 本地存储模式（storage_type=local）：不需要 R2 / 对象存储，图片/PDF/Word/视频落盘到 uploads/

FROM node:22-bookworm-slim AS frontend
WORKDIR /src/msxtfronted
COPY msxtfronted/package*.json ./
RUN npm ci
COPY msxtfronted/ ./
ARG VITE_ADMIN_ENTRY=/change-me-admin-entry
ENV VITE_ADMIN_ENTRY=${VITE_ADMIN_ENTRY}
RUN npm run build

FROM rust:1-bookworm AS backend
WORKDIR /src/msxtbackend
COPY msxtbackend/Cargo.toml msxtbackend/Cargo.lock ./
COPY msxtbackend/src ./src
RUN cargo build --release

FROM debian:bookworm-slim AS runtime
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates tzdata \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 msxt
WORKDIR /app/msxtbackend
COPY --from=backend /src/msxtbackend/target/release/msxt-backend ./msxt-backend
COPY --from=frontend /src/msxtfronted/dist /app/msxtfronted/dist
RUN mkdir -p data uploads && chown -R msxt:msxt /app
USER msxt
# 容器内监听 0.0.0.0 才能被 docker-proxy 转发；宿主机侧只发布到 127.0.0.1
ENV ADDR=0.0.0.0:3001 \
    DATA_DIR=data \
    FRONTEND_DIST=/app/msxtfronted/dist \
    LOCAL_ADMIN_ADDR=127.0.0.1:3002 \
    TZ=Asia/Shanghai
EXPOSE 3001
VOLUME ["/app/msxtbackend/data", "/app/msxtbackend/uploads"]
CMD ["/app/msxtbackend/msxt-backend"]
