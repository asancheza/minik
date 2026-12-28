#include <stddef.h>
#include <stdint.h>

typedef struct {
    uint8_t *memory;
    size_t capacity, used;
    int failed, corrupt;
} arena;
/* Rust holds a process-wide atomic guard during every call into this file. */
static arena *active;
static void *media_allocate(size_t size) {
    size_t aligned = (size + 15) & ~(size_t)15;
    if (size > SIZE_MAX - 15 || aligned > active->capacity - active->used) {
        active->failed = 1;
        return NULL;
    }
    void *result = active->memory + active->used;
    active->used += aligned;
    return result;
}
static void *media_copy(void *dest, const void *src, size_t n) {
    uint8_t *d = dest;
    const uint8_t *s = src;
    for (size_t i = 0; i < n; i++) d[i] = s[i];
    return dest;
}
static void *media_move(void *dest, const void *src, size_t n) {
    uint8_t *d = dest;
    const uint8_t *s = src;
    if (d < s) return media_copy(dest, src, n);
    for (size_t i = n; i; i--) d[i-1] = s[i-1];
    return dest;
}
static void *media_zero(void *dest, int value, size_t n) {
    uint8_t *d = dest;
    for (size_t i = 0; i < n; i++) d[i] = (uint8_t)value;
    return dest;
}
static void *media_reallocate(void *ptr, size_t size) {
    (void)ptr; (void)size;
    active->failed = 1;
    return NULL;
}
#include <string.h>
#include <stdlib.h>
#define abs(value) ((value) < 0 ? -(value) : (value))
#define memcpy media_copy
#define memmove media_move
#define memset media_zero
#define PLM_NO_STDIO
#define PLM_MALLOC media_allocate
#define PLM_REALLOC media_reallocate
#define PLM_FREE(p) ((void)(p))
#define PLM_VIDEO_INVALID() ((void)(active->corrupt = 1))
#define PLM_VIDEO_VALID() (!active->corrupt)
#define PL_MPEG_IMPLEMENTATION
#include "pl_mpeg.h"

typedef struct {
    arena allocation;
    plm_video_t *video;
    uint32_t width, height;
#if defined(__x86_64__)
    int profiling;
    uint64_t decode_ticks, rgb_ticks, decoded, converted;
#endif
} decoder;

#if defined(__x86_64__)
static uint64_t media_ticks(void) {
    uint32_t low, high;
    __asm__ volatile("lfence\nrdtsc" : "=a"(low), "=d"(high) : : "memory");
    return ((uint64_t)high << 32) | low;
}
void minik_media_profile(void *handle, uint64_t *values, int reset) {
    decoder *d = handle;
    values[0] = d->decode_ticks;
    values[1] = d->rgb_ticks;
    values[2] = d->decoded;
    values[3] = d->converted;
    if (reset) {
        d->decode_ticks = d->rgb_ticks = d->decoded = d->converted = 0;
        d->profiling = 1;
    }
}
#endif

void *minik_media_open(uint8_t *memory, size_t capacity, uint8_t *input,
                      size_t length, uint32_t *width, uint32_t *height, double *rate) {
    if (capacity < sizeof(decoder) + 16 || !length) return NULL;
    decoder *d = (decoder *)memory;
    media_zero(d, 0, sizeof(*d));
    d->allocation.memory = memory + ((sizeof(*d) + 15) & ~(size_t)15);
    d->allocation.capacity = capacity - ((sizeof(*d) + 15) & ~(size_t)15);
    active = &d->allocation;
    plm_buffer_t *buffer = plm_buffer_create_with_memory(input, length, 0);
    if (!buffer) return NULL;
    d->video = plm_video_create_with_buffer(buffer, 0);
    if (!d->video || d->allocation.failed || !plm_video_has_header(d->video)) return NULL;
    d->width = (uint32_t)plm_video_get_width(d->video);
    d->height = (uint32_t)plm_video_get_height(d->video);
    if (!d->width || !d->height || d->width > 320 || d->height > 240) return NULL;
    *width = d->width; *height = d->height;
    *rate = plm_video_get_framerate(d->video);
    return d;
}

int minik_media_next(void *handle, uint8_t *rgb, size_t capacity, double *time) {
    decoder *d = handle;
    active = &d->allocation;
    if (capacity < (size_t)d->width * d->height * 3) return -1;
#if defined(__x86_64__)
    uint64_t start = d->profiling ? media_ticks() : 0;
#endif
    plm_frame_t *frame = plm_video_decode(d->video);
#if defined(__x86_64__)
    if (d->profiling) d->decode_ticks += media_ticks() - start;
#endif
    if (d->allocation.corrupt) return -5;
    if (d->allocation.failed) return -2;
    if (!frame) return plm_buffer_has_ended(d->video->buffer) ? 0 : -3;
    if (frame->width != d->width || frame->height != d->height) return -4;
#if defined(__x86_64__)
    if (d->profiling) { d->decoded++; start = media_ticks(); }
#endif
    plm_frame_to_rgb(frame, rgb, (int)d->width * 3);
#if defined(__x86_64__)
    if (d->profiling) {
        d->rgb_ticks += media_ticks() - start;
        d->converted++;
    }
#endif
    *time = frame->time;
    return 1;
}

void minik_media_rewind(void *handle) {
    decoder *d = handle;
    active = &d->allocation;
    plm_video_rewind(d->video);
}
