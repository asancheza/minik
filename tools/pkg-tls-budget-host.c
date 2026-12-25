/* Host-only checks of the actual bridge; no Minik guest or TLS handshake claim. */
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include "../user/tls/bridge.c"

long minik_tls_send(uint64_t fd, const unsigned char *data, size_t length) {
    (void)fd;
    (void)data;
    return (long)length;
}

long minik_tls_recv(uint64_t fd, unsigned char *data, size_t length) {
    (void)fd;
    memset(data, 0, length);
    return (long)length;
}

long minik_tls_millis(void) { return 0; }

int main(int argc, char **argv) {
    assert(argc == 2);
    FILE *file = fopen(argv[1], "rb");
    assert(file && fseek(file, 0, SEEK_END) == 0);
    long size = ftell(file);
    assert(size > 262144 && size <= 1048576 && fseek(file, 0, SEEK_SET) == 0);
    io_bytes = 4096;
    io_calls = 0;
    started = 0;
    assert(budget((size_t)size));
    io_bytes = 4096;
    io_calls = 0;
    assert(!budget(1024 * 1024));
    unsigned char buffer[4096];
    io_bytes = 1024 * 1024 - 1;
    io_calls = 0;
    uint64_t fd = 0;
    assert(recv_data(&fd, buffer, sizeof buffer) == MBEDTLS_ERR_SSL_TIMEOUT);

    uint64_t context[16] = {0};
    unsigned char digest[32];
    static const unsigned char abc[32] = {
        0xba,0x78,0x16,0xbf,0x8f,0x01,0xcf,0xea,
        0x41,0x41,0x40,0xde,0x5d,0xae,0x22,0x23,
        0xb0,0x03,0x61,0xa3,0x96,0x17,0x7a,0x9c,
        0xb4,0x10,0xff,0x61,0xf2,0x00,0x15,0xad
    };
    assert(minik_crypto_sha256_start(context) == 0);
    assert(minik_crypto_sha256_update(context, (const unsigned char *)"a", 1) == 0);
    assert(minik_crypto_sha256_update(context, (const unsigned char *)"bc", 2) == 0);
    assert(minik_crypto_sha256_finish(context, digest) == 0);
    assert(memcmp(digest, abc, sizeof abc) == 0);
    minik_crypto_sha256_free(context);

    assert(minik_crypto_sha256_start(context) == 0);
    size_t count;
    while ((count = fread(buffer, 1, sizeof buffer, file)) != 0)
        assert(minik_crypto_sha256_update(context, buffer, count) == 0);
    assert(!ferror(file));
    assert(fclose(file) == 0);
    assert(minik_crypto_sha256_finish(context, digest) == 0);
    minik_crypto_sha256_free(context);
    for (size_t i = 0; i < sizeof digest; i++) printf("%02x", digest[i]);
    puts("");
    return 0;
}
