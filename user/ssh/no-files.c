/* The exposed SSH interface has no filesystem or key-file authentication API.
   Upstream method tables retain these routines; refuse every such access. */
#include "port.h"
#include "mbedtls/pk.h"
FILE *minik_ssh_no_stderr;
FILE *minik_ssh_no_fopen(const char *path, const char *mode) {
    (void)path; (void)mode; return NULL;
}
int minik_ssh_no_fclose(FILE *file) { (void)file; return EOF; }
char *minik_ssh_no_fgets(char *p, int n, FILE *file) {
    (void)p; (void)n; (void)file; return NULL;
}
size_t minik_ssh_no_fread(void *p, size_t n, size_t count, FILE *file) {
    (void)p; (void)n; (void)count; (void)file; return 0;
}
int minik_ssh_no_feof(FILE *file) { (void)file; return 1; }
void minik_ssh_no_rewind(FILE *file) { (void)file; }
int minik_ssh_no_fprintf(FILE *file, const char *format, ...) {
    (void)file; (void)format; return -1;
}
int mbedtls_pk_load_file(const char *path, unsigned char **out, size_t *length) {
    (void)path;
    *out = NULL;
    *length = 0;
    return MBEDTLS_ERR_PK_FEATURE_UNAVAILABLE;
}
int mbedtls_pk_parse_keyfile(mbedtls_pk_context *key, const char *path,
                            const char *password,
                            int (*rng)(void *, unsigned char *, size_t), void *context) {
    (void)key; (void)path; (void)password; (void)rng; (void)context;
    return MBEDTLS_ERR_PK_FEATURE_UNAVAILABLE;
}
