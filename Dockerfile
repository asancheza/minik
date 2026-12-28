FROM rust:1.85.1-bookworm

RUN apt-get update && apt-get install -y --no-install-recommends \
    make xorriso qemu-system-x86 qemu-user python3 git ca-certificates \
    gcc-x86-64-linux-gnu libc6-dev-amd64-cross openssl bison \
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
RUN git clone --depth 1 --branch mbedtls-3.6.8 \
    https://github.com/Mbed-TLS/mbedtls.git /opt/mbedtls \
    && test "$(git -C /opt/mbedtls rev-parse HEAD)" = 82e69999f91126589a28b70dd75b69fbcabe2711
RUN git clone https://github.com/certifi/python-certifi.git /opt/certifi \
    && git -C /opt/certifi checkout bf6a4859116b0cba96673893e394298bbe529b1f \
    && test "$(git -C /opt/certifi rev-parse HEAD)" = bf6a4859116b0cba96673893e394298bbe529b1f

WORKDIR /work
CMD ["make", "image"]
