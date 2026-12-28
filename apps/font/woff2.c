#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include <freetype/internal/ftstream.h>
#include <freetype/internal/tttypes.h>
#include "vendor/freetype/src/sfnt/sfwoff2.h"
#include "vendor/brotli/c/dec/state.h"
#include "vendor/brotli/c/common/shared_dictionary_internal.h"

typedef struct {
    uint8_t *bytes;
    size_t capacity, used, peak, steps;
    int failed;
    BrotliDictionary dictionary;
} font_arena;
typedef struct {
    size_t size, free;
} font_block;
static int font_step(font_arena *arena) {
    if (++arena->steps > 16 * 1024 * 1024) { arena->failed = 2; return 0; }
    return 1;
}
static font_block *font_block_at(font_arena *arena,size_t offset) {
    if (!font_step(arena) || offset > arena->used || arena->used-offset < sizeof(font_block)) {
        arena->failed=2;return NULL;
    }
    font_block *block=(font_block *)(arena->bytes+offset);
    if (block->size<sizeof(font_block)+16 || block->size>arena->used-offset ||
        (block->size&15) || block->free>1) {arena->failed=2;return NULL;}
    return block;
}
void minik_font_brotli_dictionary(BrotliDecoderState *state, FT_Memory memory) {
    font_arena *arena = memory->user;
    state->dictionary->words[0] = &arena->dictionary;
}
static void *font_alloc(FT_Memory memory, long length) {
    font_arena *arena = memory->user;
    if (length <= 0) return NULL;
    size_t size = (size_t)length;
    if (size > SIZE_MAX - 15) { arena->failed = 1; return NULL; }
    size = ((size + 15) & ~(size_t)15) + sizeof(font_block);
    for (size_t at=0;at<arena->used;) {
        font_block *block=font_block_at(arena,at);
        if (!block) return NULL;
        if (block->free && block->size>=size) {
            if (block->size-size>=sizeof(font_block)+16) {
                font_block *next=(font_block *)(arena->bytes+at+size);
                next->size=block->size-size;next->free=1;
                block->size=size;
            }
            block->free=0;
            return block+1;
        }
        at+=block->size;
    }
    if (!font_step(arena)) return NULL;
    if (size > arena->capacity - arena->used) { arena->failed = 1; return NULL; }
    font_block *block=(font_block *)(arena->bytes+arena->used);
    block->size=size;block->free=0;
    arena->used+=size;
    if(arena->used>arena->peak) arena->peak=arena->used;
    return block+1;
}
static font_block *font_find(font_arena *arena,void *pointer,size_t *offset,size_t *previous) {
    *previous=SIZE_MAX;
    for(size_t at=0;at<arena->used;) {
        font_block *block=font_block_at(arena,at);
        if(!block) return NULL;
        if(block+1==pointer && !block->free) {*offset=at;return block;}
        *previous=at;at+=block->size;
    }
    arena->failed=2;return NULL;
}
static void font_free(FT_Memory memory, void *pointer) {
    if(!pointer) return;
    font_arena *arena=memory->user;
    size_t at,previous;
    font_block *block=font_find(arena,pointer,&at,&previous);
    if(!block) return;
    block->free=1;
    while(at+block->size<arena->used) {
        font_block *next=font_block_at(arena,at+block->size);
        if(!next || !next->free) break;
        block->size+=next->size;
    }
    if(previous!=SIZE_MAX) {
        font_block *before=font_block_at(arena,previous);
        if(!before) return;
        if(before->free) {before->size+=block->size;block=before;at=previous;}
    }
    if(at+block->size==arena->used) arena->used=at;
}
static void *font_realloc(FT_Memory memory, long old_size, long size, void *old) {
    font_arena *arena=memory->user;
    size_t at,previous;
    font_block *block=old ? font_find(arena,old,&at,&previous):NULL;
    if(old && (!block || old_size<0 || (size_t)old_size>block->size-sizeof(font_block))) {
        arena->failed=2;return NULL;
    }
    if(size<=0) {font_free(memory,old);return NULL;}
    if(block && (size_t)size<=block->size-sizeof(font_block)) return old;
    void *next = font_alloc(memory, size);
    if (next && old && old_size > 0)
        memcpy(next, old, old_size < size ? (size_t)old_size : (size_t)size);
    if(next) font_free(memory,old);
    return next;
}
/* Only a stack-owned input or an arena-owned output stream reaches this bridge. */
void FT_Stream_Free(FT_Stream stream, FT_Int external) {
    if (!stream) return;
    FT_Stream_Close(stream);
    if (!external) stream->memory->free(stream->memory, stream);
}
void *minik_font_no_malloc(size_t size) { (void)size; return NULL; }
void minik_font_no_free(void *block) { (void)block; }
void minik_font_qsort(void *base, size_t count, size_t size,
                       int (*compare)(const void *, const void *)) {
    uint8_t *bytes = base;
    for (size_t i = 1; i < count; i++)
        for (size_t j = i; j && compare(bytes+(j-1)*size, bytes+j*size) > 0; j--)
            for (size_t k = 0; k < size; k++) {
                uint8_t temporary = bytes[(j-1)*size+k];
                bytes[(j-1)*size+k] = bytes[j*size+k];
                bytes[j*size+k] = temporary;
            }
}

int minik_font_woff2(const uint8_t *input, size_t length, uint8_t *output,
                      size_t capacity, uint8_t *scratch, size_t scratch_size,
                      const uint8_t *dictionary, size_t dictionary_size,
                      size_t *written, size_t *peak) {
    if (length > 524288 || capacity > 524288 || scratch_size > 2097152)
        return -2;
    size_t padding=(-(uintptr_t)scratch)&15;
    if(padding>scratch_size) return -2;
    font_arena arena = {.bytes=scratch+padding,.capacity=scratch_size-padding};
    arena.dictionary = *BrotliGetDictionary();
    if (dictionary_size) {
        if (dictionary_size != arena.dictionary.data_size) return -3;
        arena.dictionary.data = dictionary;
    }
    if (!arena.dictionary.data) return -3;
    struct FT_MemoryRec_ memory = { &arena, font_alloc, font_free, font_realloc };
    FT_StreamRec stream;
    TT_FaceRec face;
    memset(&stream, 0, sizeof(stream));
    memset(&face, 0, sizeof(face));
    FT_Stream_OpenMemory(&stream, input, (unsigned long)length);
    stream.memory = &memory;
    face.root.stream = &stream;
    face.root.face_flags = FT_FACE_FLAG_EXTERNAL_STREAM;
    int index = 0;
    long faces = 0;
    int error = woff2_open_font(&stream, &face, &index, &faces);
    *peak = arena.peak+padding;
    if (arena.failed) return arena.failed==2 ? -4 : -2;
    if (error || faces > 1 || face.root.stream == &stream) return -1;
    if (face.root.stream->size > capacity) return -2;
    *written = face.root.stream->size;
    memcpy(output, face.root.stream->base, *written);
    return 0;
}
