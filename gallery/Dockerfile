FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN useradd --system gallery && install -d -o gallery /data
COPY --from=build /src/target/release/metal-gallery /usr/local/bin/
USER gallery
ENV METAL_GALLERY_LISTEN=0.0.0.0:8480 METAL_GALLERY_DATA=/data
VOLUME /data
EXPOSE 8480
CMD ["metal-gallery"]
