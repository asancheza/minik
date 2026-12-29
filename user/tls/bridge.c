#include "mbedtls/ssl.h"
#include "mbedtls/ctr_drbg.h"
#include "mbedtls/memory_buffer_alloc.h"
#include "mbedtls/platform_util.h"
#include "mbedtls/x509_crt.h"
#include "mbedtls/asn1.h"
#include "mbedtls/sha256.h"
#include "roots.h"
#include <string.h>

extern long minik_tls_send(uint64_t, const unsigned char *, size_t);
extern long minik_tls_recv(uint64_t, unsigned char *, size_t);
extern int minik_tls_entropy(unsigned char *, size_t);
extern long minik_tls_millis(void);

enum { ARENA_BYTES = 512 * 1024 };
static unsigned char *arena;
static mbedtls_ssl_context ssl;
static mbedtls_ssl_config config;
static mbedtls_x509_crt authorities;
static mbedtls_ctr_drbg_context drbg;
static uint64_t socket_handle;
static unsigned io_calls;
static size_t io_bytes;
static int active;
static long started;

int minik_crypto_sha256(const unsigned char *data, size_t length,
                        unsigned char output[32]) {
    return mbedtls_sha256(data, length, output, 0);
}

_Static_assert(sizeof(mbedtls_sha256_context) <= 128, "Rust SHA context capacity");
_Static_assert(_Alignof(mbedtls_sha256_context) <= 8, "Rust SHA context alignment");

int minik_crypto_sha256_start(void *context) {
    mbedtls_sha256_init(context);
    return mbedtls_sha256_starts(context, 0);
}

int minik_crypto_sha256_update(void *context, const unsigned char *data, size_t length) {
    return mbedtls_sha256_update(context, data, length);
}

int minik_crypto_sha256_finish(void *context, unsigned char output[32]) {
    return mbedtls_sha256_finish(context, output);
}

void minik_crypto_sha256_free(void *context) {
    mbedtls_sha256_free(context);
}

int minik_crypto_verify(const unsigned char *key, size_t key_length,
                        const unsigned char digest[32],
                        const unsigned char *signature, size_t signature_length,
                        unsigned char *buffer) {
    if (active || key_length != 91 || signature_length < 8 || signature_length > 72)
        return MBEDTLS_ERR_PK_BAD_INPUT_DATA;
    if (!buffer)
        return MBEDTLS_ERR_PK_BAD_INPUT_DATA;
    mbedtls_memory_buffer_alloc_init(buffer, ARENA_BYTES);
    mbedtls_pk_context pk;
    mbedtls_pk_init(&pk);
    int result = mbedtls_pk_parse_public_key(&pk, key, key_length);
    if (result == 0 &&
        (!mbedtls_pk_can_do(&pk, MBEDTLS_PK_ECDSA) ||
         mbedtls_pk_ec(pk)->MBEDTLS_PRIVATE(grp).id != MBEDTLS_ECP_DP_SECP256R1))
        result = MBEDTLS_ERR_PK_BAD_INPUT_DATA;
    if (result == 0)
        result = mbedtls_pk_verify(&pk, MBEDTLS_MD_SHA256, digest, 32,
                                   signature, signature_length);
    mbedtls_pk_free(&pk);
    mbedtls_memory_buffer_alloc_free();
    mbedtls_platform_zeroize(buffer, ARENA_BYTES);
    return result;
}

void mbedtls_platform_zeroize(void *data, size_t length) {
    volatile unsigned char *bytes = data;
    while (length--)
        *bytes++ = 0;
}

struct tm *mbedtls_platform_gmtime_r(const long *seconds, struct tm *out) {
    if (*seconds < 0 || *seconds > 4102444799L)
        return NULL;
    memset(out, 0, sizeof(*out));
    long days = *seconds / 86400;
    long rest = *seconds % 86400;
    out->tm_sec = rest % 60;
    out->tm_min = rest / 60 % 60;
    out->tm_hour = rest / 3600;
    int year = 1970;
    for (;;) {
        int leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        if (days < 365 + leap)
            break;
        days -= 365 + leap;
        year++;
    }
    out->tm_year = year - 1900;
    out->tm_yday = days;
    const int months[] = {31,28,31,30,31,30,31,31,30,31,30,31};
    int month = 0;
    for (;;) {
        int count = months[month] + (month == 1 && year % 4 == 0 &&
                                    (year % 100 != 0 || year % 400 == 0));
        if (days < count)
            break;
        days -= count;
        month++;
    }
    out->tm_mon = month;
    out->tm_mday = days + 1;
    return out;
}

static int entropy(void *context, unsigned char *data, size_t length) {
    (void)context;
    return minik_tls_entropy(data, length);
}

static int budget(size_t length) {
    io_calls++;
    io_bytes += length;
    return io_calls <= 8192 && io_bytes <= 1024 * 1024 &&
           minik_tls_millis() - started <= 60000;
}

static int send_data(void *context, const unsigned char *data, size_t length) {
    uint64_t handle = *(uint64_t *)context;
    if (!budget(length))
        return MBEDTLS_ERR_SSL_TIMEOUT;
    long result = minik_tls_send(handle, data, length);
    return result < 0 ? MBEDTLS_ERR_SSL_INTERNAL_ERROR : (int)result;
}

static int recv_data(void *context, unsigned char *data, size_t length) {
    uint64_t handle = *(uint64_t *)context;
    if (++io_calls > 8192 || minik_tls_millis() - started > 60000)
        return MBEDTLS_ERR_SSL_TIMEOUT;
    long result = minik_tls_recv(handle, data, length);
    if (result > 0) {
        io_bytes += result;
        if (io_bytes > 1024 * 1024)
            return MBEDTLS_ERR_SSL_TIMEOUT;
    }
    return result < 0 ? MBEDTLS_ERR_SSL_INTERNAL_ERROR : (int)result;
}

void minik_tls_free(void) {
    if (!active)
        return;
    mbedtls_ssl_free(&ssl);
    mbedtls_ssl_config_free(&config);
    mbedtls_x509_crt_free(&authorities);
    mbedtls_ctr_drbg_free(&drbg);
    mbedtls_memory_buffer_alloc_free();
    mbedtls_platform_zeroize(arena, ARENA_BYTES);
    arena = NULL;
    active = 0;
}

static int open_session(uint64_t handle, const char *hostname, uint32_t *flags,
                        unsigned char *buffer, const unsigned char *ca,
                        size_t ca_length) {
    if (active || !buffer)
        return MBEDTLS_ERR_SSL_BAD_INPUT_DATA;
    arena = buffer;
    mbedtls_memory_buffer_alloc_init(arena, ARENA_BYTES);
    mbedtls_ssl_init(&ssl);
    mbedtls_ssl_config_init(&config);
    mbedtls_x509_crt_init(&authorities);
    mbedtls_ctr_drbg_init(&drbg);
    active = 1;
    io_calls = 0;
    io_bytes = 0;
    socket_handle = handle;
    started = minik_tls_millis();
    *flags = 0;
    int result = mbedtls_ctr_drbg_seed(&drbg, entropy, NULL,
                                     (const unsigned char *)"Minik TLS", 9);
    if (result != 0)
        return result;
    if (ca) {
        /* Copy into this session's arena; caller storage need not outlive open.
           This chain replaces (never appends to) the compiled trust bundle. */
        if ((result = mbedtls_x509_crt_parse_der(&authorities, ca, ca_length)) != 0)
            return result;
        if (!authorities.MBEDTLS_PRIVATE(ca_istrue) || authorities.next)
            return MBEDTLS_ERR_X509_BAD_INPUT_DATA;
    } else {
        size_t offset = 0;
        while (offset < sizeof(roots)) {
            size_t length = ((size_t)roots[offset] << 24) |
                            ((size_t)roots[offset + 1] << 16) |
                            ((size_t)roots[offset + 2] << 8) | roots[offset + 3];
            offset += 4;
            if ((result = mbedtls_x509_crt_parse_der_nocopy(&authorities,
                                                          roots + offset, length)) != 0)
                return result;
            offset += length;
        }
    }
    if ((result = mbedtls_ssl_config_defaults(&config, MBEDTLS_SSL_IS_CLIENT,
                                             MBEDTLS_SSL_TRANSPORT_STREAM,
                                             MBEDTLS_SSL_PRESET_DEFAULT)) != 0)
        return result;
    mbedtls_ssl_conf_authmode(&config, MBEDTLS_SSL_VERIFY_REQUIRED);
    mbedtls_ssl_conf_ca_chain(&config, &authorities, NULL);
    mbedtls_ssl_conf_rng(&config, mbedtls_ctr_drbg_random, &drbg);
    static const char *protocols[] = {"http/1.1", NULL};
    if ((result = mbedtls_ssl_conf_alpn_protocols(&config, protocols)) != 0 ||
        (result = mbedtls_ssl_setup(&ssl, &config)) != 0 ||
        (result = mbedtls_ssl_set_hostname(&ssl, hostname)) != 0)
        return result;
    mbedtls_ssl_set_bio(&ssl, &socket_handle, send_data, recv_data, NULL);
    result = mbedtls_ssl_handshake(&ssl);
    *flags = mbedtls_ssl_get_verify_result(&ssl);
    return result;
}

int minik_tls_open(uint64_t handle, const char *hostname, uint32_t *flags,
                  unsigned char *buffer) {
    return open_session(handle, hostname, flags, buffer, NULL, 0);
}

int minik_tls_open_with_ca(uint64_t handle, const char *hostname, uint32_t *flags,
                          unsigned char *buffer, const unsigned char *ca,
                          size_t ca_length) {
    if (!hostname || !hostname[0] || !flags || !ca || !ca_length || ca_length > 8192)
        return MBEDTLS_ERR_SSL_BAD_INPUT_DATA;
    unsigned char *cursor = (unsigned char *)ca;
    size_t content_length = 0;
    if (mbedtls_asn1_get_tag(&cursor, ca + ca_length, &content_length,
                            MBEDTLS_ASN1_CONSTRUCTED | MBEDTLS_ASN1_SEQUENCE) != 0 ||
        content_length != (size_t)(ca + ca_length - cursor))
        return MBEDTLS_ERR_X509_BAD_INPUT_DATA;
    return open_session(handle, hostname, flags, buffer, ca, ca_length);
}

int minik_tls_read(unsigned char *data, size_t length) {
    int result = mbedtls_ssl_read(&ssl, data, length);
    if (result == MBEDTLS_ERR_SSL_PEER_CLOSE_NOTIFY)
        return 0;
    // Transport EOF without close_notify is not an authenticated end of stream.
    return result == 0 ? MBEDTLS_ERR_SSL_CONN_EOF : result;
}

int minik_tls_write(const unsigned char *data, size_t length) {
    return mbedtls_ssl_write(&ssl, data, length);
}

int minik_tls_next_request(const unsigned char *data, size_t length) {
    if (!active || !length)
        return MBEDTLS_ERR_SSL_BAD_INPUT_DATA;
    unsigned previous_calls = io_calls;
    size_t previous_bytes = io_bytes;
    long next_started = minik_tls_millis();
    while (length) {
        int result = minik_tls_write(data, length);
        if (result <= 0)
            return result == 0 ? MBEDTLS_ERR_SSL_INTERNAL_ERROR : result;
        data += result;
        length -= (size_t)result;
    }
    /* Charge this header to the new transaction only after it is fully sent.
       The first request never enters here: its handshake stays in its budget. */
    io_calls -= previous_calls;
    io_bytes -= previous_bytes;
    started = next_started;
    return 0;
}

int minik_tls_close(void) {
    return mbedtls_ssl_close_notify(&ssl);
}

int minik_tls_test_trust(void) {
    return MINIK_TEST_TRUST;
}

size_t strlen(const char *text) {
    size_t length = 0;
    while (text[length])
        length++;
    return length;
}

int strcmp(const char *a, const char *b) {
    while (*a && *a == *b) { a++; b++; }
    return (unsigned char)*a - (unsigned char)*b;
}

char *strchr(const char *text, int character) {
    do {
        if (*text == (char)character)
            return (char *)text;
    } while (*text++);
    return NULL;
}
