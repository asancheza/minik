#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include <stdlib.h>

typedef struct {
    uint8_t *memory, *output;
    size_t capacity, used;
    uint32_t width, height;
    uint64_t samples[4];
    int failed, rgb565;
} image_arena;
/* The Rust entry point serializes calls; nothing survives a decode. */
static image_arena *active;

static void *image_allocate(size_t size) {
    if (size > SIZE_MAX - 31) { active->failed = 1; return NULL; }
    size_t total = (size + 31) & ~(size_t)15;
    if (total > active->capacity - active->used) {
        active->failed = 1; return NULL;
    }
    uint8_t *result = active->memory + active->used;
    active->used += total;
    *(size_t *)result = size;
    return result + 16;
}
static void *image_reallocate(void *old, size_t size) {
    void *next = image_allocate(size);
    if (next && old) {
        size_t previous = *(size_t *)((uint8_t *)old - 16);
        memcpy(next, old, previous < size ? previous : size);
    }
    return next;
}
static void image_idct(void *jpeg, int component, int x, int y, short *coefficients);
#define STBI_ONLY_JPEG
#define STBI_ONLY_PNG
#define STBI_ONLY_GIF
#define STBI_NO_STDIO
#define STBI_NO_HDR
#define STBI_NO_LINEAR
#define STBI_NO_SIMD
#define STBI_NO_THREAD_LOCALS
#define STBI_MAX_DIMENSIONS 8192
#define STBI_MALLOC image_allocate
#define STBI_REALLOC image_reallocate
#define STBI_FREE(p) ((void)(p))
#define STBI_ASSERT(p) ((void)0)
#define STBI_MINIK_PLANE_ALLOC() image_allocate((size_t)active->width * active->height + 15)
#define STBI_MINIK_IDCT image_idct
#define STB_IMAGE_IMPLEMENTATION
#include "stb_image.h"

/* Keep only samples requested by the viewport, not three full-size planes.
   Entropy decoding still visits every block, so DC prediction/restarts are real. */
static void image_idct(void *jpeg, int component, int x, int y, short *coefficients) {
    stbi__jpeg *j = jpeg;
    uint8_t block[64];
    j->idct_block_kernel(block, 8, coefficients);
    uint32_t cw = (uint32_t)j->img_comp[component].x;
    uint32_t ch = (uint32_t)j->img_comp[component].y;
    uint32_t left = ((uint64_t)x * active->width + cw - 1) / cw;
    uint32_t right = ((uint64_t)(x + 8) * active->width + cw - 1) / cw;
    uint32_t top = ((uint64_t)y * active->height + ch - 1) / ch;
    uint32_t bottom = ((uint64_t)(y + 8) * active->height + ch - 1) / ch;
    if (right > active->width) right = active->width;
    if (bottom > active->height) bottom = active->height;
    if (left < right && top < bottom)
        active->samples[component] += (uint64_t)(right-left) * (bottom-top);
    uint8_t *plane = j->img_comp[component].data;
    for (uint32_t oy = top; oy < bottom; oy++)
        for (uint32_t ox = left; ox < right; ox++) {
            uint32_t sx = (uint64_t)ox * cw / active->width - (uint32_t)x;
            uint32_t sy = (uint64_t)oy * ch / active->height - (uint32_t)y;
            plane[(size_t)oy * active->width + ox] = block[sy * 8 + sx];
        }
}
static int image_jpeg(const uint8_t *input, size_t length, int *w, int *h) {
    stbi__context context;
    stbi__start_mem(&context, input, (int)length);
    stbi__jpeg *j = image_allocate(sizeof(*j));
    if (!j) return 0;
    memset(j, 0, sizeof(*j));
    j->s = &context;
    stbi__setup_jpeg(j);
    if (!stbi__decode_jpeg_image(j) || active->failed ||
        (j->s->img_n != 1 && j->s->img_n != 3)) return 0;
    for (int component = 0; component < j->s->img_n; component++)
        if (active->samples[component] != (uint64_t)active->width * active->height) return 0;
    int rgb = j->s->img_n == 3 &&
        (j->rgb == 3 || (j->app14_color_transform == 0 && !j->jfif));
    uint8_t converted[640 * 4];
    for (uint32_t y = 0; y < active->height; y++) {
        size_t at = (size_t)y * active->width;
        uint8_t *out = active->rgb565 ? converted : active->output + at * 4;
        if (j->s->img_n == 3 && !rgb) {
            j->YCbCr_to_RGB_kernel(out, j->img_comp[0].data + at,
                j->img_comp[1].data + at, j->img_comp[2].data + at, active->width, 4);
        } else {
            for (uint32_t x = 0; x < active->width; x++) {
                out[x*4] = j->img_comp[0].data[at+x];
                out[x*4+1] = j->img_comp[rgb ? 1 : 0].data[at+x];
                out[x*4+2] = j->img_comp[rgb ? 2 : 0].data[at+x];
                out[x*4+3] = 255;
            }
        }
        if (active->rgb565) {
            for (uint32_t x = 0; x < active->width; x++) {
                uint16_t v = (uint16_t)((out[x*4] >> 3) << 11 |
                    (out[x*4+1] >> 2) << 5 | out[x*4+2] >> 3);
                active->output[(at+x)*2] = (uint8_t)v;
                active->output[(at+x)*2+1] = (uint8_t)(v >> 8);
            }
        }
    }
    *w = (int)context.img_x; *h = (int)context.img_y;
    return 1;
}
static uint32_t big_endian(const uint8_t *p) {
    return (uint32_t)p[0]<<24 | (uint32_t)p[1]<<16 | (uint32_t)p[2]<<8 | p[3];
}
static int valid_png(const uint8_t *input, size_t length) {
    if (length < 8 || memcmp(input, "\x89PNG\r\n\x1a\n", 8)) return 0;
    size_t at = 8;
    int first = 1, data = 0, ended_data = 0;
    while (length - at >= 12) {
        uint32_t size = big_endian(input + at);
        if (size > length - at - 12) return 0;
        const uint8_t *type = input + at + 4;
        if (first && (size != 13 || memcmp(type, "IHDR", 4))) return 0;
        if (!first && !memcmp(type, "IHDR", 4)) return 0;
        first = 0;
        if (!memcmp(type, "IDAT", 4)) {
            if (ended_data) return 0;
            data = 1;
        } else if (data) ended_data = 1;
        uint32_t crc = UINT32_MAX;
        for (size_t i = 0; i < (size_t)size + 4; i++) {
            crc ^= type[i];
            for (int bit = 0; bit < 8; bit++)
                crc = (crc >> 1) ^ (0xedb88320u & (0u - (crc & 1u)));
        }
        if (~crc != big_endian(type + 4 + size)) return 0;
        at += (size_t)size + 12;
        if (!memcmp(type, "IEND", 4)) return size == 0 && data && at == length;
    }
    return 0;
}
/* 1 success, -1 corrupt/unsupported, -2 bounded working memory exhausted. */
static int image_decode(const uint8_t *input, size_t length,
                       uint8_t *scratch, size_t capacity,
                       uint8_t *rgba, uint32_t width, uint32_t height,
                       uint32_t *natural_width, uint32_t *natural_height, int rgb565) {
    if (!length || length > 256 * 1024 || !width || !height) return -1;
    if (rgb565 && width > 640) return -1;
    int jpeg = length >= 2 && input[0] == 255 && input[1] == 216;
    int gif = length >= 14 && (!memcmp(input, "GIF87a", 6) || !memcmp(input, "GIF89a", 6));
    if (gif && input[length-1] != 0x3b) return -1;
    if (!jpeg && !gif && !valid_png(input, length)) return -1;
    size_t padding = (16 - ((uintptr_t)scratch & 15)) & 15;
    if (capacity < padding) return -2;
    image_arena arena = { .memory=scratch+padding, .output=rgba, .capacity=capacity-padding,
        .width=width, .height=height, .rgb565=rgb565 };
    active = &arena;
    int w = 0, h = 0, channels = 0;
    if (!stbi_info_from_memory(input, (int)length, &w, &h, &channels) ||
        w <= 0 || h <= 0 || w > 8192 || h > 8192 ||
        (uint64_t)w * h > 8 * 1024 * 1024) {
        active = NULL; return arena.failed ? -2 : -1;
    }
    /* Baseline and progressive JPEG must end cleanly; stb tolerates missing EOI. */
    if (jpeg && (length < 4 || input[length-2] != 255 || input[length-1] != 217)) {
        active = NULL; return -1;
    }
    arena.used = 0;
    if (jpeg) {
        if (!image_jpeg(input, length, &w, &h)) {
            active = NULL; return arena.failed ? -2 : -1;
        }
        *natural_width = (uint32_t)w; *natural_height = (uint32_t)h;
        active = NULL; return 1;
    }
    uint8_t *decoded = stbi_load_from_memory(input, (int)length, &w, &h, &channels, 4);
    if (!decoded || arena.failed) { active = NULL; return arena.failed ? -2 : -1; }
    if (!jpeg) {
        if (rgb565) {
            for (size_t i = 0; i < (size_t)w * h; i++)
                if (decoded[i*4+3] != 255) { active = NULL; return -1; }
        }
        for (uint32_t y = 0; y < height; y++) {
            const uint8_t *row = decoded + ((uint64_t)y * h / height) * w * 4;
            for (uint32_t x = 0; x < width; x++) {
                const uint8_t *p = row + ((uint64_t)x * w / width) * 4;
                size_t at = (size_t)y * width + x;
                if (rgb565) {
                    uint16_t v = (uint16_t)((p[0] >> 3) << 11 | (p[1] >> 2) << 5 | p[2] >> 3);
                    rgba[at*2] = (uint8_t)v; rgba[at*2+1] = (uint8_t)(v >> 8);
                } else memcpy(rgba + at * 4, p, 4);
            }
        }
    }
    *natural_width = (uint32_t)w;
    *natural_height = (uint32_t)h;
    active = NULL;
    return 1;
}
int minik_image_decode(const uint8_t *input, size_t length, uint8_t *scratch,
                      size_t capacity, uint8_t *rgba, uint32_t width, uint32_t height,
                      uint32_t *natural_width, uint32_t *natural_height) {
    return image_decode(input,length,scratch,capacity,rgba,width,height,natural_width,natural_height,0);
}
int minik_image_decode565(const uint8_t *input, size_t length, uint8_t *scratch,
                         size_t capacity, uint8_t *pixels, uint32_t width, uint32_t height,
                         uint32_t *natural_width, uint32_t *natural_height) {
    return image_decode(input,length,scratch,capacity,pixels,width,height,natural_width,natural_height,1);
}
