FROM rust:1.85.1-bookworm

RUN apt-get update && apt-get install -y --no-install-recommends \
    make xorriso qemu-system-x86 python3 git ca-certificates \
    gcc-x86-64-linux-gnu libc6-dev-amd64-cross \
    && apt-get clean
RUN rustup target add x86_64-unknown-none \
    && rustup component add rustfmt clippy
RUN git clone --depth 1 --branch v8.7.0-binary \
    https://github.com/limine-bootloader/limine.git /opt/limine \
    && test "$(git -C /opt/limine rev-parse HEAD)" = aad3edd370955449717a334f0289dee10e2c5f01 \
    && make -C /opt/limine
RUN git clone --depth 1 --branch v1.24.1 \
    https://github.com/micropython/micropython.git /opt/micropython \
    && test "$(git -C /opt/micropython rev-parse HEAD)" = ecfdd5d6f9be971852003c2049600dc7b3e2a838

WORKDIR /work
CMD ["make", "image"]
