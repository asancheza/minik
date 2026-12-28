#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include <stdlib.h>
#define STBI_ONLY_ZLIB
#define STBI_NO_STDIO
#define STBI_NO_HDR
#define STBI_NO_LINEAR
#define STBI_NO_SIMD
#define STBI_NO_THREAD_LOCALS
#define STBI_NO_FAILURE_STRINGS
#define STBI_MALLOC(n) NULL
#define STBI_REALLOC(p,n) NULL
#define STBI_FREE(p) ((void)(p))
#define STBI_ASSERT(p) ((void)0)
#define STB_IMAGE_STATIC
#define STB_IMAGE_IMPLEMENTATION
#include "../image/stb_image.h"

/* Fixed output buffer; the expandable/allocating zlib API is never used. */
int minik_font_inflate(const uint8_t *input, size_t length,
                       uint8_t *output, size_t capacity) {
    if (length > 524288 || capacity > 524288) return -1;
    return stbi_zlib_decode_buffer((char *)output, (int)capacity,
                                  (const char *)input, (int)length);
}
