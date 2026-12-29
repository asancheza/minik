/* Host-only checks of the actual bridge; no Minik guest or TLS handshake claim. */
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
/* Exercise bridge accounting with a fallible, partial transport, not a TLS handshake. */
#define mbedtls_ssl_write fixture_ssl_write
#include "../user/tls/bridge.c"
#undef mbedtls_ssl_write

static long now;
static size_t write_chunk = 16;
static unsigned writes;
static unsigned fail_write;
static long send_error;

int fixture_ssl_write(mbedtls_ssl_context *context, const unsigned char *data,
                      size_t length) {
    (void)context;
    if (++writes == fail_write)
        return MBEDTLS_ERR_SSL_INTERNAL_ERROR;
    if (length > write_chunk)
        length = write_chunk;
    return send_data(&socket_handle, data, length);
}

long minik_tls_send(uint64_t fd, const unsigned char *data, size_t length) {
    (void)fd;
    (void)data;
    return send_error ? send_error : (long)length;
}

long minik_tls_recv(uint64_t fd, unsigned char *data, size_t length) {
    (void)fd;
    memset(data, 0, length);
    return (long)length;
}

long minik_tls_millis(void) { return now; }

static void transactions(void) {
    const unsigned char head[] = "GET / HTTP/1.1\r\nHost: fixture\r\n\r\n";
    const size_t payload = 400 * 1024;
    active = 1;
    io_bytes = 4096; /* The first transaction still pays for its handshake. */
    io_calls = 2;
    started = 0;
    assert(budget(payload));
    assert(io_bytes == 4096 + payload);
    size_t aggregate = payload;
    for (unsigned i = 0; i < 3; i++) {
        now += 1000;
        writes = 0;
        assert(minik_tls_next_request(head, sizeof head - 1) == 0);
        assert(io_bytes == sizeof head - 1);
        assert(io_calls == writes);
        assert(started == now);
        assert(budget(payload));
        aggregate += payload;
    }
    assert(aggregate > 1024 * 1024);
    /* A single oversized transaction is still rejected, even after renewal. */
    assert(!budget(1024 * 1024));

    io_calls = 12;
    io_bytes = 4096;
    started = 10;
    now = 20;
    writes = 0;
    fail_write = 2;
    assert(minik_tls_next_request(head, sizeof head - 1) != 0);
    assert(started == 10 && io_calls == 13 && io_bytes == 4096 + write_chunk);
    fail_write = 0;

    /* Header failure/cancellation never resets the old counters or clock. */
    io_calls = 12;
    io_bytes = 4096;
    writes = 0;
    send_error = -23;
    assert(minik_tls_next_request(head, sizeof head - 1) != 0);
    assert(started == 10 && io_calls == 13 && io_bytes == 4096 + write_chunk);
    send_error = 0;

    /* Nor can a new header amnesty an exhausted call/byte/time budget. */
    io_calls = 8192;
    io_bytes = 4096;
    writes = 0;
    assert(minik_tls_next_request(head, sizeof head - 1) != 0);
    assert(started == 10 && io_calls == 8193);
    io_calls = 0;
    io_bytes = 1024 * 1024 - 1;
    assert(minik_tls_next_request(head, sizeof head - 1) != 0);
    assert(started == 10 && io_bytes > 1024 * 1024);
    io_calls = 0;
    io_bytes = 0;
    now = 60011;
    assert(minik_tls_next_request(head, sizeof head - 1) != 0);
    assert(started == 10);
    active = 0;
    assert(minik_tls_next_request(head, sizeof head - 1) != 0);
    now = 0;
}

int main(int argc, char **argv) {
    transactions();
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
