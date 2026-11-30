# Chess Pluss: web build + room server in one small image.
#
#   docker build -t chess-pluss .
#   docker run -p 8080:8080 chess-pluss      # then open http://localhost:8080
#
# DigitalOcean App Platform builds this file directly (see README, "Deploying").

# ---- build ---------------------------------------------------------------
FROM rust:1.100-bookworm AS build

RUN rustup target add wasm32-unknown-unknown
# Prebuilt trunk (building it from source takes minutes). It fetches the matching
# wasm-bindgen CLI itself during the build.
ARG TRUNK_VERSION=0.22.2
RUN curl -fsSL "https://github.com/trunk-rs/trunk/releases/download/v${TRUNK_VERSION}/trunk-x86_64-unknown-linux-gnu.tar.gz" \
    | tar -xz -C /usr/local/bin trunk

WORKDIR /src
COPY . .

# Web build, then pre-compress it so the server can send .gz files without
# compressing on every request (the wasm drops from ~8 MB to ~3 MB).
RUN trunk build --release \
    && find dist -type f \( -name '*.wasm' -o -name '*.js' -o -name '*.html' \) -exec gzip -k -9 {} \;
RUN cargo build --release -p server

# ---- run -----------------------------------------------------------------
FROM debian:bookworm-slim
RUN useradd --system --no-create-home chess
WORKDIR /app
COPY --from=build /src/target/release/chess-pluss-server /usr/local/bin/chess-pluss-server
COPY --from=build /src/dist /app/dist
ENV PORT=8080 \
    DIST_DIR=/app/dist
EXPOSE 8080
USER chess
CMD ["chess-pluss-server"]
