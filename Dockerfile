FROM rust:1.85.1-bookworm

RUN apt-get update && apt-get install -y --no-install-recommends \
    make xorriso qemu-system-x86 python3 git ca-certificates \
    && apt-get clean
RUN rustup target add x86_64-unknown-none \
    && rustup component add rustfmt clippy
RUN git clone --depth 1 --branch v8.7.0-binary \
    https://github.com/limine-bootloader/limine.git /opt/limine \
    && test "$(git -C /opt/limine rev-parse HEAD)" = aad3edd370955449717a334f0289dee10e2c5f01 \
    && make -C /opt/limine

WORKDIR /work
CMD ["make", "image"]
