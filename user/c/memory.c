/* SPDX-License-Identifier: MIT */
#include <errno.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

/* Native pages are retained until process exit, never claimed as unmapped.
 * Reserve room inside the 512-owned-frame budget for ELF and stacks. */
#define HEAP_PAGES 384
#define PAGE_SIZE 4096
typedef struct block {
    size_t size;
    struct block *next;
    int available;
    int padding[3];
} block;
_Static_assert(sizeof(block) % 16 == 0, "malloc alignment");
static block *blocks;
static block *hint;
static size_t pages;
static size_t live_bytes, peak_bytes;
extern void *minik_c_pages(size_t);
extern void *minik_alloc_extend_tail(void *, size_t) __attribute__((weak));
extern size_t minik_alloc_page_limit(void) __attribute__((weak));
size_t minik_heap_pages(void) { return pages; }
size_t minik_heap_live_bytes(void) { return live_bytes; }
size_t minik_heap_peak_bytes(void) { return peak_bytes; }
static void account(size_t size) {
    live_bytes += size;
    if (live_bytes > peak_bytes) peak_bytes = live_bytes;
}

static void merge(block *b) {
    while (b->next && b->next->available &&
           (char *)(b + 1) + b->size == (char *)b->next) {
        if (hint == b->next) hint = b;
        b->size += sizeof(block) + b->next->size;
        b->next = b->next->next;
    }
}
static void split(block *b, size_t size) {
    if (b->size - size < sizeof(block) + 16) return;
    block *tail = (block *)((char *)(b + 1) + size);
    tail->size = b->size - size - sizeof(block);
    tail->next = b->next;
    tail->available = 1;
    memset(tail->padding, 0, sizeof(tail->padding));
    b->next = tail;
    b->size = size;
    merge(tail);
}
static void *take(block *b, size_t size) {
    split(b, size);
    b->available = 0;
    hint = b->next;
    account(b->size);
    return b + 1;
}
void *malloc(size_t size) {
    if (!size) size = 1;
    if (size > SIZE_MAX - 15) { errno = ENOMEM; return NULL; }
    size = (size + 15) & ~(size_t)15;
    if (hint && hint->available) {
        merge(hint);
        if (hint->size >= size) return take(hint, size);
    }
    block **link = &blocks;
    block *last = NULL;
    for (; *link; link = &(*link)->next) {
        block *b = *link;
        last = b;
        if (b->available) {
            merge(b);
            if (b->size >= size) {
                return take(b, size);
            }
        }
    }
    size_t max_pages = minik_alloc_page_limit ? minik_alloc_page_limit() : HEAP_PAGES;
    if (!max_pages || size > max_pages * PAGE_SIZE - sizeof(block) || pages >= max_pages) {
        errno = ENOMEM; return NULL;
    }
    if (last && last->available && minik_alloc_extend_tail) {
        size_t extra = (size - last->size + PAGE_SIZE - 1) / PAGE_SIZE;
        if (extra <= max_pages - pages &&
            minik_alloc_extend_tail((char *)(last + 1) + last->size, extra)) {
            pages += extra;
            last->size += extra * PAGE_SIZE;
            return take(last, size);
        }
    }
    size_t count = (size + sizeof(block) + PAGE_SIZE - 1) / PAGE_SIZE;
    if (count > max_pages - pages) { errno = ENOMEM; return NULL; }
    block *b = minik_c_pages(count);
    if (!b) return NULL;
    pages += count;
    b->size = count * PAGE_SIZE - sizeof(block);
    b->next = NULL;
    b->available = 0;
    memset(b->padding, 0, sizeof(b->padding));
    *link = b;
    return take(b, size);
}
void free(void *ptr) {
    if (!ptr) return;
    block *b = (block *)ptr - 1;
    live_bytes -= b->size;
    b->available = 1;
    merge(b);
    hint = b;
    for (block *prev = blocks; prev && prev->next; prev = prev->next)
        if (prev->next == b && prev->available) { merge(prev); hint = prev; break; }
}
void *realloc(void *ptr, size_t size) {
    if (!ptr) return malloc(size);
    if (!size) { free(ptr); return NULL; }
    if (size > SIZE_MAX - 15) { errno = ENOMEM; return NULL; }
    block *b = (block *)ptr - 1;
    size_t old_size = b->size;
    size_t aligned = (size + 15) & ~(size_t)15;
    size_t possible = b->size;
    block *tail = b;
    while (tail->next && tail->next->available &&
           (char *)(tail + 1) + tail->size == (char *)tail->next) {
        tail = tail->next;
        possible += sizeof(block) + tail->size;
    }
    if (aligned <= possible) merge(b);
    if (aligned <= b->size) {
        split(b, aligned);
        hint = b->next;
        live_bytes -= old_size;
        account(b->size);
        return ptr;
    }
    void *out = malloc(size);
    if (!out) return NULL;
    memcpy(out, ptr, old_size);
    free(ptr);
    return out;
}
void *calloc(size_t count, size_t size) {
    if (size && count > SIZE_MAX / size) { errno = ENOMEM; return NULL; }
    size *= count;
    void *out = malloc(size);
    if (out) memset(out, 0, size);
    return out;
}
void *reallocarray(void *ptr, size_t count, size_t size) {
    if (size && count > SIZE_MAX / size) { errno = ENOMEM; return NULL; }
    return realloc(ptr, count * size);
}
