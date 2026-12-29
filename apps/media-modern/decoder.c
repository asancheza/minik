#include <limits.h>
#include <stdint.h>
#include <stddef.h>
#include <stdarg.h>
#include <stdlib.h>
#include <string.h>
#include <setjmp.h>
#include "nestegg/nestegg.h"
#include "vpx/vpx_decoder.h"
#include "vpx/vp8dx.h"
#include "opus.h"
#if __STDC_HOSTED__
#include <time.h>
static uint64_t preflight_ns;
static uint64_t host_clock_ns(void) {
    struct timespec value;
    if(clock_gettime(CLOCK_MONOTONIC,&value)) return UINT64_MAX;
    return (uint64_t)value.tv_sec*1000000000ULL+(uint64_t)value.tv_nsec;
}
uint64_t minik_modern_last_preflight_ns(void) { return preflight_ns; }
#endif

#define WIDTH 320
#define HEIGHT 240
#define PCM_FRAMES 5760
#define INPUT_LIMIT (1024 * 1024)
#define STEP_LIMIT 100000
typedef struct { size_t size, free; } block;
typedef struct {
    uint8_t *bytes;
    size_t capacity, used, peak, operations;
    int failed;
} arena;
typedef struct {
    arena allocation;
    const uint8_t *input;
    size_t length, offset, reads;
    nestegg *demux;
    nestegg_packet *packet;
    unsigned chunk, chunks, video_track, audio_track, width, height, channels;
    vpx_codec_ctx_t video;
    int video_ready;
    OpusDecoder *audio;
    uint64_t duration, audio_frames, video_frames, pts, codec_delay;
    uint64_t total_packets, total_audio_packets, audio_packets, packets_read;
    unsigned skip;
    size_t pcm_samples;
    int ended;
    jmp_buf fatal;
    uint8_t rgb[WIDTH * HEIGHT * 3];
    int16_t pcm[PCM_FRAMES * 2];
} decoder;
static decoder *active;
static uintptr_t stack_top, stack_low;

__attribute__((no_instrument_function))
void __cyg_profile_func_enter(void *function, void *caller) {
    (void)function; (void)caller;
    uintptr_t here = (uintptr_t)&function;
    if (stack_top && here < stack_low) stack_low = here;
}
__attribute__((no_instrument_function))
void __cyg_profile_func_exit(void *function, void *caller) {
    (void)function; (void)caller;
}
static int step(arena *a) {
    if (++a->operations > STEP_LIMIT) { a->failed = 2; return 0; }
    return 1;
}
static block *at(arena *a, size_t offset) {
    if (!step(a) || offset > a->used || a->used-offset < sizeof(block)) {
        a->failed=2; return NULL;
    }
    block *b=(block *)(a->bytes+offset);
    if (b->size < sizeof(block)+16 || b->size > a->used-offset ||
        (b->size&15) || b->free>1) { a->failed=2; return NULL; }
    return b;
}
/* Same checked split/coalesce mechanism as the existing WOFF2 arena. */
void *minik_modern_malloc(size_t size) {
    if (!active || !size || size > SIZE_MAX-31) return NULL;
    arena *a=&active->allocation;
    size=((size+15)&~(size_t)15)+sizeof(block);
    for (size_t offset=0;offset<a->used;) {
        block *b=at(a,offset);
        if (!b) return NULL;
        if (b->free && b->size>=size) {
            if (b->size-size>=sizeof(block)+16) {
                block *next=(block *)(a->bytes+offset+size);
                next->size=b->size-size; next->free=1; b->size=size;
            }
            b->free=0; return b+1;
        }
        offset+=b->size;
    }
    if (!step(a)) return NULL;
    if (size>a->capacity-a->used) { a->failed=1; return NULL; }
    block *b=(block *)(a->bytes+a->used);
    b->size=size; b->free=0; a->used+=size;
    if (a->used>a->peak) a->peak=a->used;
    return b+1;
}
static block *find(arena *a, void *pointer, size_t *offset, size_t *previous) {
    *previous=SIZE_MAX;
    for (size_t p=0;p<a->used;) {
        block *b=at(a,p);
        if (!b) return NULL;
        if (b+1==pointer && !b->free) { *offset=p; return b; }
        *previous=p; p+=b->size;
    }
    a->failed=2; return NULL;
}
void minik_modern_free(void *pointer) {
    if (!pointer || !active) return;
    arena *a=&active->allocation;
    size_t offset,previous;
    block *b=find(a,pointer,&offset,&previous);
    if (!b) return;
    b->free=1;
    while (offset+b->size<a->used) {
        block *next=at(a,offset+b->size);
        if (!next || !next->free) break;
        b->size+=next->size;
    }
    if (previous!=SIZE_MAX) {
        block *before=at(a,previous);
        if (!before) return;
        if (before->free) { before->size+=b->size; b=before; offset=previous; }
    }
    if (offset+b->size==a->used) a->used=offset;
}
void *minik_modern_calloc(size_t count, size_t size) {
    if (count && size>SIZE_MAX/count) return NULL;
    void *p=minik_modern_malloc(count*size);
    if (p) memset(p,0,count*size);
    return p;
}
void *minik_modern_realloc(void *old, size_t size) {
    if (!old) return minik_modern_malloc(size);
    if (!size) { minik_modern_free(old); return NULL; }
    size_t offset,previous;
    block *b=find(&active->allocation,old,&offset,&previous);
    if (!b) return NULL;
    if (size<=b->size-sizeof(block)) return old;
    void *p=minik_modern_malloc(size);
    if (p) { memcpy(p,old,b->size-sizeof(block)); minik_modern_free(old); }
    return p;
}
_Noreturn void celt_fatal(const char *text, const char *file, int line) {
    (void)text; (void)file; (void)line;
    active->allocation.failed=2;
    longjmp(active->fatal,1);
}
int minik_modern_abs(int value) { return value<0 ? -value : value; }
/* nestegg uses strtod solely to initialize absent colour metadata to NaN. */
double minik_modern_nan(const char *text,char **end) {
    if(strcmp(text,"NaN")) celt_fatal("unexpected numeric conversion",__FILE__,__LINE__);
    if(end) *end=(char *)text+3;
    return __builtin_nan("");
}
void minik_modern_qsort(void *base,size_t count,size_t size,
                        int (*compare)(const void *,const void *)) {
    if (count>1024 || size>1024) celt_fatal("sort bound",__FILE__,__LINE__);
    uint8_t *p=base;
    for (size_t i=1;i<count;i++)
        for (size_t j=i;j && compare(p+(j-1)*size,p+j*size)>0;j--)
            for(size_t k=0;k<size;k++) {
                uint8_t tmp=p[(j-1)*size+k];p[(j-1)*size+k]=p[j*size+k];p[j*size+k]=tmp;
            }
}
/* The selected VP9 decoder's error formats contain only literal text and %d. */
int minik_modern_vsnprintf(char *output,size_t capacity,const char *format,va_list args) {
    size_t n=0;
    for (size_t i=0;format[i];i++) {
        char digits[12]; const char *text=digits; size_t length=1;
        digits[0]=format[i];
        if (format[i]=='%') {
            if (format[i+1]!='d') return -1;
            ++i;
            int value=va_arg(args,int);
            unsigned number=value<0 ? 0u-(unsigned)value : (unsigned)value;
            size_t end=sizeof(digits),start=end;
            do { digits[--start]=(char)('0'+number%10);number/=10; } while(number);
            if(value<0) digits[--start]='-';
            text=digits+start;length=end-start;
        }
        for(size_t k=0;k<length;k++) {
            if(n+1<capacity) output[n]=text[k];
            ++n;
        }
    }
    if(capacity) output[n<capacity?n:capacity-1]=0;
    return n>INT_MAX ? -1 : (int)n;
}
static int64_t read_bytes(void *output,size_t length,void *opaque) {
    decoder *d=opaque;
    if (++d->reads>STEP_LIMIT) return -1;
    if(length>d->length-d->offset) length=d->length-d->offset;
    memcpy(output,d->input+d->offset,length);d->offset+=length;
    return (int64_t)length;
}
static int seek_bytes(int64_t offset,int whence,void *opaque) {
    decoder *d=opaque;
    if (++d->reads>STEP_LIMIT) return -1;
    int64_t base=whence==NESTEGG_SEEK_SET ? 0 :
        whence==NESTEGG_SEEK_CUR ? (int64_t)d->offset :
        whence==NESTEGG_SEEK_END ? (int64_t)d->length : -1;
    if (base<0 || offset < -base || offset > (int64_t)d->length-base) return -1;
    d->offset=(size_t)(base+offset);return 0;
}
static int64_t tell_bytes(void *opaque) { return (int64_t)((decoder *)opaque)->offset; }
static unsigned le16(const uint8_t *p) { return p[0]|((unsigned)p[1]<<8); }
static int element_size(const uint8_t *input,size_t length,size_t *position,size_t *value) {
    if(*position>=length) return -1;
    unsigned mask=128,bytes=1;
    while(bytes<=8 && !(input[*position]&mask)) { mask>>=1;bytes++; }
    if(bytes>8 || bytes>length-*position) return -1;
    uint64_t size=input[*position]&((unsigned)mask-1);
    for(unsigned n=1;n<bytes;n++) size=(size<<8)|input[*position+n];
    if(size==((1ULL<<(bytes*7))-1)) size=SIZE_MAX;
    else if(size>INPUT_LIMIT) return -1;
    *position+=bytes;*value=(size_t)size;return 0;
}
static int element_id(const uint8_t *input,size_t end,size_t *position,uint32_t *id) {
    if(*position==end) return -1;
    unsigned mask=128,bytes=1;
    while(bytes<=4 && !(input[*position]&mask)) { mask>>=1;bytes++; }
    if(bytes>4 || bytes>end-*position) return -1;
    *id=0;
    for(unsigned n=0;n<bytes;n++) *id=(*id<<8)|input[(*position)++];
    return 0;
}
static int level_one(uint32_t id) {
    return id==0x1a45dfa3 || id==0x18538067 || id==0x114d9b74 ||
        id==0x1549a966 || id==0x1654ae6b || id==0x1043a770 ||
        id==0x1f43b675 || id==0x1c53bb6b || id==0x1941a469 || id==0x1254c367;
}
/* Check media element extents independently of nestegg's EOF return, which can
 * also occur inside a truncated BlockGroup. Recursion is only Segment->Cluster
 * ->BlockGroup; opaque packet payloads remain nestegg's responsibility. */
static int packet_extents(const uint8_t *input,size_t *position,size_t end,
                          unsigned level,int unknown,uint64_t *packets,unsigned *steps) {
    while(*position<end) {
        size_t begin=*position,size=0;uint32_t id=0;
        if(++*steps>STEP_LIMIT || element_id(input,end,position,&id)) return -1;
        if(unknown && level_one(id)) { *position=begin;return 0; }
        if(element_size(input,end,position,&size)) return -1;
        int open_cluster=size==SIZE_MAX && level==0 && id==0x1f43b675;
        if(!open_cluster && size>end-*position) return -1;
        size_t child_end=open_cluster ? end : *position+size;
        if((level==0 && id==0x1f43b675) || (level==1 && id==0xa0)) {
            if(packet_extents(input,position,child_end,level+1,open_cluster,packets,steps))
                return -1;
        } else {
            if((level==1 && id==0xa3) || (level==2 && id==0xa1)) ++*packets;
            *position=child_end;
        }
    }
    return 0;
}
/* Require a complete finite Segment before checking media element extents.
 * nestegg remains responsible for demuxing the validated boundaries.
 * Unknown-size/live Segments intentionally require a future incremental API. */
static int complete_segment(const uint8_t *input,size_t length,uint64_t *packets) {
    if(length<5 || memcmp(input,"\x1a\x45\xdf\xa3",4)) return -1;
    size_t position=4,size=0;
    if(element_size(input,length,&position,&size) || size>length-position) return -1;
    position+=size;
    if(length-position<5 || memcmp(input+position,"\x18\x53\x80\x67",4)) return -1;
    position+=4;
    if(element_size(input,length,&position,&size) || size!=length-position) return -1;
    unsigned steps=0;
    return packet_extents(input,&position,length,0,0,packets,&steps);
}

static int next_packet(decoder *d);
static int packet_fields(decoder *d,unsigned *track,uint8_t **data,size_t *length) {
    if(nestegg_packet_track(d->packet,track) ||
       nestegg_packet_tstamp(d->packet,&d->pts) ||
       d->pts>d->duration+1000000000ULL ||
       nestegg_packet_data(d->packet,d->chunk++,data,length) ||
       !*length || *length>262144) return -1;
    return 0;
}
static int preflight_audio(decoder *d) {
    for(unsigned attempts=0;attempts<STEP_LIMIT;attempts++) {
        d->allocation.operations=0;
        int result=next_packet(d);
        if(result<0) return -1;
        if(!result) return d->packets_read==d->total_packets && d->total_audio_packets ? 0 : -1;
        unsigned track=UINT_MAX;uint8_t *data=NULL;size_t length=0;
        if(packet_fields(d,&track,&data,&length)) return -1;
        if(track==d->audio_track) ++d->total_audio_packets;
        else if(track!=d->video_track) return -1;
        if(d->allocation.failed) return -1;
    }
    return -1;
}
size_t minik_modern_header_size(void) { return (sizeof(decoder)+15)&~(size_t)15; }
void *minik_modern_open(uint8_t *memory,size_t capacity,const uint8_t *input,size_t length,int *error) {
    *error=-1;
    size_t header=minik_modern_header_size();
    if (capacity<header || !length || length>INPUT_LIMIT) return NULL;
    decoder *d=(decoder *)memory;
    memset(d,0,sizeof(*d));
    d->allocation.bytes=memory+header;d->allocation.capacity=capacity-header;
    d->input=input;d->length=length;d->video_track=UINT_MAX;d->audio_track=UINT_MAX;
    active=d;stack_top=(uintptr_t)&memory;stack_low=stack_top;
    if (setjmp(d->fatal)) { *error=-8;return NULL; }
#if __STDC_HOSTED__
    uint64_t preflight_start=host_clock_ns();preflight_ns=UINT64_MAX;
#endif
    if (complete_segment(input,length,&d->total_packets)) return NULL;
    nestegg_io io={read_bytes,seek_bytes,tell_bytes,d};
    if (nestegg_init(&d->demux,io,NULL,(int64_t)length)) return NULL;
    unsigned tracks=0;
    if (nestegg_track_count(d->demux,&tracks) || tracks!=2 ||
        nestegg_duration(d->demux,&d->duration) || !d->duration ||
        d->duration>60000000000ULL) { *error=-2;return NULL; }
    for(unsigned t=0;t<tracks;t++) {
        if(nestegg_track_encoding(d->demux,t)==NESTEGG_ENCODING_ENCRYPTION) {
            *error=-3;return NULL;
        }
        int codec=nestegg_track_codec_id(d->demux,t);
        if (codec==NESTEGG_CODEC_VP9 && d->video_track==UINT_MAX) {
            nestegg_video_params p;
            if(nestegg_track_video_params(d->demux,t,&p) ||
               !p.width || !p.height || p.width>WIDTH || p.height>HEIGHT ||
               (p.width&1) || (p.height&1) || p.alpha_mode || p.stereo_mode ||
               p.crop_bottom || p.crop_top || p.crop_left || p.crop_right ||
               p.display_width!=p.width || p.display_height!=p.height ||
               p.projection_type || p.projection_pose_yaw ||
               p.projection_pose_pitch || p.projection_pose_roll) { *error=-2;return NULL; }
            if((p.matrix_coefficients!=0 && p.matrix_coefficients!=2 &&
                p.matrix_coefficients!=5 && p.matrix_coefficients!=6) ||
               p.range>1 ||
               (p.transfer_characteristics!=0 && p.transfer_characteristics!=1 &&
                p.transfer_characteristics!=2 && p.transfer_characteristics!=6) ||
               (p.primaries!=0 && p.primaries!=1 && p.primaries!=2 &&
                p.primaries!=5 && p.primaries!=6) ||
               p.max_cll || p.max_fall ||
               !__builtin_isnan(p.luminance_max) || !__builtin_isnan(p.luminance_min)) {
                *error=-3;return NULL;
            }
            d->video_track=t;d->width=p.width;d->height=p.height;
        } else if(codec==NESTEGG_CODEC_OPUS && d->audio_track==UINT_MAX) {
            nestegg_audio_params p;
            uint8_t *data=NULL;size_t bytes=0;
            if(nestegg_track_audio_params(d->demux,t,&p) || p.rate!=48000 ||
               p.channels!=2 || nestegg_track_codec_data(d->demux,t,0,&data,&bytes) ||
               bytes!=19 || memcmp(data,"OpusHead",8) || data[8]!=1 ||
               data[9]!=2 || data[18]!=0 || le16(data+16)!=0) {
                *error=-3;return NULL;
            }
            d->audio_track=t;d->channels=2;d->skip=le16(data+10);d->codec_delay=p.codec_delay;
            if(d->skip>3840) { *error=-3;return NULL; }
            if(p.codec_delay!=((uint64_t)d->skip*1000000000ULL/48000)) {
                *error=-3;return NULL;
            }
        } else { *error=-3;return NULL; }
    }
    if(d->video_track==UINT_MAX || d->audio_track==UINT_MAX) { *error=-3;return NULL; }
    if(preflight_audio(d)) { *error=-1;return NULL; }
    nestegg_destroy(d->demux);d->demux=NULL;
#if __STDC_HOSTED__
    uint64_t preflight_end=host_clock_ns();
    if(preflight_start!=UINT64_MAX && preflight_end!=UINT64_MAX &&
       preflight_end>=preflight_start) preflight_ns=preflight_end-preflight_start;
#endif
    d->offset=0;d->reads=0;d->packets_read=0;d->allocation.operations=0;
    if(nestegg_init(&d->demux,io,NULL,(int64_t)length)) return NULL;
    vpx_codec_dec_cfg_t config={1,d->width,d->height};
    if(vpx_codec_dec_init(&d->video,vpx_codec_vp9_dx(),&config,0)) {
        *error=-4;return NULL;
    }
    d->video_ready=1;
    int size=opus_decoder_get_size(2);
    d->audio=minik_modern_malloc((size_t)size);
    if(!d->audio || opus_decoder_init(d->audio,48000,2)) { *error=-5;return NULL; }
    if(d->allocation.failed) { *error=-6;return NULL; }
    *error=0;return d;
}
static uint8_t clip(int value) { return value<0 ? 0 : value>255 ? 255 : (uint8_t)value; }
static int next_packet(decoder *d) {
    if(d->packet && d->chunk>=d->chunks) {
        nestegg_free_packet(d->packet);d->packet=NULL;
    }
    if(!d->packet) {
        int result=nestegg_read_packet(d->demux,&d->packet);
        if(result<=0) return result;
        if(++d->packets_read>d->total_packets) return -1;
        d->chunk=0;
        if(nestegg_packet_count(d->packet,&d->chunks) || d->chunks!=1)
            return -1;
    }
    return 1;
}
int minik_modern_next(void *handle,uint64_t *pts,size_t *samples) {
    decoder *d=handle;active=d;
    d->allocation.operations=0;d->reads=0;d->pcm_samples=0;
    stack_top=(uintptr_t)&handle;
    if(setjmp(d->fatal)) return -8;
    if(d->ended) return 0;
    for(unsigned attempts=0;attempts<256;attempts++) {
        int result=next_packet(d);
        if(result<=0) {
            if(!result && (!d->video_frames || !d->audio_frames ||
               d->packets_read!=d->total_packets ||
               d->audio_packets!=d->total_audio_packets)) return -1;
            d->ended=result==0;return result;
        }
        unsigned track=UINT_MAX;
        uint8_t *data=NULL;size_t length=0;
        if(packet_fields(d,&track,&data,&length)) return -1;
        *pts=d->pts;
        if(track==d->video_track) {
            vpx_codec_stream_info_t info;memset(&info,0,sizeof(info));info.sz=sizeof(info);
            if(!d->video_frames &&
               (vpx_codec_peek_stream_info(vpx_codec_vp9_dx(),data,(unsigned)length,&info) ||
                !info.is_kf || info.w!=d->width || info.h!=d->height)) return -3;
            if(vpx_codec_decode(&d->video,data,(unsigned)length,NULL,0)) return -4;
            vpx_codec_iter_t iter=NULL;
            vpx_image_t *image=vpx_codec_get_frame(&d->video,&iter);
            if(!image) continue;
            if(image->fmt!=VPX_IMG_FMT_I420 || image->d_w!=d->width ||
               image->d_h!=d->height || image->bit_depth!=8 ||
               image->range!=VPX_CR_STUDIO_RANGE ||
               (image->cs!=VPX_CS_UNKNOWN && image->cs!=VPX_CS_BT_601 &&
                image->cs!=VPX_CS_SMPTE_170)) return -3;
            for(unsigned y=0;y<d->height;y++) for(unsigned x=0;x<d->width;x++) {
                int Y=image->planes[0][y*image->stride[0]+x]-16;
                int U=image->planes[1][(y/2)*image->stride[1]+x/2]-128;
                int V=image->planes[2][(y/2)*image->stride[2]+x/2]-128;
                size_t p=((size_t)y*d->width+x)*3;
                d->rgb[p]=clip((298*Y+409*V+128)>>8);
                d->rgb[p+1]=clip((298*Y-100*U-208*V+128)>>8);
                d->rgb[p+2]=clip((298*Y+516*U+128)>>8);
            }
            if(vpx_codec_get_frame(&d->video,&iter)) return -3;
            if(++d->video_frames>1800) return -2;
            if(d->allocation.failed) return -6;
            *pts=d->pts>d->codec_delay ? d->pts-d->codec_delay : 0;
            return 1;
        }
        if(track!=d->audio_track) return -3;
        uint64_t expected=d->audio_frames*1000000000ULL/48000+d->codec_delay
                          -(uint64_t)d->skip*1000000000ULL/48000;
        uint64_t difference=d->pts>expected ? d->pts-expected : expected-d->pts;
        if(difference>2000000ULL) return -3;
        int frames=opus_packet_get_nb_samples(data,(opus_int32)length,48000);
        if(frames<=0 || frames>960) return -3;
        frames=opus_decode(d->audio,data,(opus_int32)length,d->pcm,PCM_FRAMES,0);
        if(frames<=0) return -5;
        unsigned skip=d->skip<(unsigned)frames ? d->skip : (unsigned)frames;
        d->skip-=skip;
        int64_t discard=0;
        /* -1 means the optional DiscardPadding element is absent. */
        if(d->chunk==d->chunks)
            (void)nestegg_packet_discard_padding(d->packet,&discard);
        if(discard<0 || (uint64_t)discard>120000000ULL) return -3;
        unsigned trim=(unsigned)((uint64_t)discard*48000ULL/1000000000ULL);
        if(trim>(unsigned)frames-skip) return -3;
        unsigned count=(unsigned)frames-skip-trim;
        memmove(d->pcm,d->pcm+skip*2,count*2*sizeof(int16_t));
        d->pcm_samples=count*2;*samples=d->pcm_samples;
        *pts=d->audio_frames*1000000000ULL/48000;
        d->audio_frames+=count;
        if(d->audio_frames>60*48000) return -2;
        if(d->allocation.failed) return -6;
        if(++d->audio_packets>d->total_audio_packets) return -1;
        if(count) return 2;
    }
    return -2;
}
const uint8_t *minik_modern_rgb(void *handle) { return ((decoder *)handle)->rgb; }
const int16_t *minik_modern_pcm(void *handle) { return ((decoder *)handle)->pcm; }
void minik_modern_info(void *handle,uint64_t *values) {
    decoder *d=handle;
    values[0]=d->width;values[1]=d->height;values[2]=d->duration;
    values[3]=d->allocation.peak;values[4]=d->video_frames;values[5]=d->audio_frames;
#ifdef MINIK_MODERN_STACK_PROFILE
    values[6]=stack_top && stack_low<stack_top ? stack_top-stack_low : 0;
#else
    values[6]=0;
#endif
    values[7]=d->total_audio_packets;values[8]=d->audio_packets;
    values[9]=d->total_packets;
}
void minik_modern_close(void *handle) {
    decoder *d=handle;active=d;d->allocation.operations=0;
    if(d->packet) { nestegg_free_packet(d->packet);d->packet=NULL; }
    if(d->demux) { nestegg_destroy(d->demux);d->demux=NULL; }
    if(d->video_ready) { vpx_codec_destroy(&d->video);d->video_ready=0; }
    if(d->audio) { minik_modern_free(d->audio);d->audio=NULL; }
    active=NULL;
}
