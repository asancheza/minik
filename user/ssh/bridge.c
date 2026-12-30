#include "libssh2.h"
#include "mbedtls/memory_buffer_alloc.h"
#include "mbedtls/platform_util.h"
#include "entropy_poll.h"
#include <stdint.h>

extern long minik_ssh_io(uint64_t, unsigned char *, size_t, int);
extern int minik_ssh_entropy(unsigned char *, size_t);
extern long minik_ssh_millis(void);
extern int minik_ssh_output(int, const unsigned char *, size_t);
extern void minik_ssh_yield(void);

enum { MINIK_SSH_PIN = -1001, MINIK_SSH_TIMEOUT = -1002,
       MINIK_SSH_LIMIT = -1003, MINIK_SSH_PLATFORM = -1004 };
static LIBSSH2_SESSION *session;
static LIBSSH2_CHANNEL *channel;
static uint64_t socket_handle;
static long started;
static size_t transferred;
static int initialized;
static int verified;

void mbedtls_platform_zeroize(void *data, size_t length) {
    volatile unsigned char *p = data;
    while (length--) *p++ = 0;
}

int mbedtls_hardware_poll(void *context, unsigned char *data, size_t length,
                         size_t *written) {
    (void)context;
    *written = 0;
    if (minik_ssh_entropy(data, length)) return -1;
    *written = length;
    return 0;
}

static LIBSSH2_SEND_FUNC(transport_send) {
    (void)socket; (void)flags; (void)abstract;
    return minik_ssh_io(socket_handle, (unsigned char *)buffer, length, 1);
}
static LIBSSH2_RECV_FUNC(transport_recv) {
    (void)socket; (void)flags; (void)abstract;
    return minik_ssh_io(socket_handle, buffer, length, 0);
}

static int budget(void) {
    long now = minik_ssh_millis();
    if (now < 0 || now < started) return MINIK_SSH_PLATFORM;
    if (now - started >= 30000) return MINIK_SSH_TIMEOUT;
    minik_ssh_yield();
    return 0;
}
#define RETRY(call) do { \
    do { result = (call); if (result == LIBSSH2_ERROR_EAGAIN) { \
        int check = budget(); if (check) return check; \
    } } while (result == LIBSSH2_ERROR_EAGAIN); \
    if (result) return result; \
} while (0)

int minik_ssh_open(uint64_t handle, unsigned char *arena, size_t arena_length,
                   const unsigned char pin[32]) {
    verified = 0;
    socket_handle = handle;
    started = minik_ssh_millis();
    transferred = 0;
    if (started < 0) return MINIK_SSH_PLATFORM;
    mbedtls_memory_buffer_alloc_init(arena, arena_length);
    int result = libssh2_init(0);
    if (result) return result;
    initialized = 1;
    session = libssh2_session_init();
    if (!session) return LIBSSH2_ERROR_ALLOC;
    libssh2_session_set_blocking(session, 0);
    libssh2_session_callback_set2(session, LIBSSH2_CALLBACK_SEND,
                                  (libssh2_cb_generic *)transport_send);
    libssh2_session_callback_set2(session, LIBSSH2_CALLBACK_RECV,
                                  (libssh2_cb_generic *)transport_recv);
    RETRY(libssh2_session_method_pref(session, LIBSSH2_METHOD_KEX,
                                      "ecdh-sha2-nistp256"));
    RETRY(libssh2_session_method_pref(session, LIBSSH2_METHOD_HOSTKEY,
                                      "ecdsa-sha2-nistp256,rsa-sha2-512,rsa-sha2-256"));
    RETRY(libssh2_session_method_pref(session, LIBSSH2_METHOD_CRYPT_CS,
                                      "aes128-ctr,aes256-ctr"));
    RETRY(libssh2_session_method_pref(session, LIBSSH2_METHOD_CRYPT_SC,
                                      "aes128-ctr,aes256-ctr"));
    RETRY(libssh2_session_method_pref(session, LIBSSH2_METHOD_MAC_CS, "hmac-sha2-256"));
    RETRY(libssh2_session_method_pref(session, LIBSSH2_METHOD_MAC_SC, "hmac-sha2-256"));
    RETRY(libssh2_session_handshake(session, 0));
    const unsigned char *actual = (const unsigned char *)
        libssh2_hostkey_hash(session, LIBSSH2_HOSTKEY_HASH_SHA256);
    if (!actual) return MINIK_SSH_PIN;
    unsigned difference = 0;
    for (size_t i = 0; i < 32; i++) difference |= actual[i] ^ pin[i];
    if (difference) return MINIK_SSH_PIN;
    verified = 1;
    return 0;
}

int minik_ssh_exec(const char *user, size_t user_length, const char *password,
                   size_t password_length, const char *command, size_t command_length) {
    int result;
    if (!verified) return MINIK_SSH_PIN;
    RETRY(libssh2_userauth_password_ex(session, user, (unsigned)user_length,
                                       password, (unsigned)password_length, NULL));
    do {
        channel = libssh2_channel_open_session(session);
        if (channel) break;
        result = libssh2_session_last_errno(session);
        if (result != LIBSSH2_ERROR_EAGAIN) return result ? result : LIBSSH2_ERROR_ALLOC;
        result = budget();
        if (result) return result;
    } while (!channel);
    RETRY(libssh2_channel_exec(channel, command));
    (void)command_length; /* Rust supplies a NUL-terminated, bounded command. */
    RETRY(libssh2_channel_send_eof(channel));
    unsigned char buffer[2048];
    for (;;) {
        int progress = 0;
        for (int stream = 0; stream < 2; stream++) {
            ssize_t count = libssh2_channel_read_ex(channel, stream, (char *)buffer, sizeof(buffer));
            if (count > 0) {
                transferred += (size_t)count;
                if (transferred > 256 * 1024) return MINIK_SSH_LIMIT;
                if (minik_ssh_output(stream, buffer, (size_t)count)) return MINIK_SSH_PLATFORM;
                progress = 1;
            } else if (count < 0 && count != LIBSSH2_ERROR_EAGAIN) return (int)count;
        }
        if (!progress && libssh2_channel_eof(channel)) break;
        result = budget();
        if (result) return result;
    }
    RETRY(libssh2_channel_close(channel));
    size_t signal_length = 0;
    result = libssh2_channel_get_exit_signal(channel, NULL, &signal_length,
                                             NULL, NULL, NULL, NULL);
    if (result) return result;
    if (signal_length) return 255;
    return libssh2_channel_get_exit_status(channel);
}

void minik_ssh_destroy(void) {
    /* Local teardown only: never wait for an untrusted peer during cleanup. */
    if (session) libssh2_session_free(session);
    session = NULL;
    channel = NULL;
    if (initialized) libssh2_exit();
    initialized = 0;
    verified = 0;
    mbedtls_memory_buffer_alloc_free();
}

const char *minik_ssh_last_error(void) {
    char *message = NULL;
    if (session) libssh2_session_last_error(session, &message, NULL, 0);
    return message ? message : "SSH initialization failed";
}
