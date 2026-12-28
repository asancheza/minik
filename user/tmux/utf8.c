/* SPDX-License-Identifier: MIT */
#include <errno.h>
#include <stdint.h>
#include <limits.h>
#include <stdio.h>
#include <string.h>
#include <wchar.h>

static mbstate_t implicit_state;

size_t mbrtowc(wchar_t *restrict output, const char *restrict text, size_t length,
              mbstate_t *restrict state) {
    if (!state) state = &implicit_state;
    if (!text) { memset(state, 0, sizeof(*state)); return 0; }
    size_t used = 0;
    if (!state->remaining) {
        if (!length) return (size_t)-2;
        unsigned char byte = text[used++];
        if (byte < 0x80) {
            if (output) *output = byte;
            return byte ? 1 : 0;
        }
        if (byte >= 0xc2 && byte <= 0xdf) {
            state->code = byte & 31; state->remaining = 1; state->minimum = 0x80;
        } else if (byte >= 0xe0 && byte <= 0xef) {
            state->code = byte & 15; state->remaining = 2; state->minimum = 0x800;
        } else if (byte >= 0xf0 && byte <= 0xf4) {
            state->code = byte & 7; state->remaining = 3; state->minimum = 0x10000;
        } else goto invalid;
    }
    while (state->remaining) {
        if (used == length) return (size_t)-2;
        unsigned char byte = text[used++];
        if ((byte & 0xc0) != 0x80) goto invalid;
        if (state->remaining == 2 && state->minimum == 0x800 &&
            ((!state->code && byte < 0xa0) || (state->code == 13 && byte >= 0xa0))) goto invalid;
        if (state->remaining == 3 && state->minimum == 0x10000 &&
            ((!state->code && byte < 0x90) || (state->code == 4 && byte >= 0x90))) goto invalid;
        state->code = state->code << 6 | (byte & 63);
        --state->remaining;
    }
    if (state->code < state->minimum || state->code > 0x10ffff ||
        (state->code >= 0xd800 && state->code <= 0xdfff)) goto invalid;
    if (output) *output = state->code;
    memset(state, 0, sizeof(*state));
    return used;
invalid:
    memset(state, 0, sizeof(*state));
    errno = EILSEQ;
    return (size_t)-1;
}
size_t mbrlen(const char *restrict text, size_t length, mbstate_t *restrict state) {
    return mbrtowc(NULL, text, length, state);
}
int mbsinit(const mbstate_t *state) { return !state || !state->remaining; }
int wctob(wint_t value) { return value < 0x80 ? (int)value : EOF; }
wint_t btowc(int value) { return (unsigned)value < 0x80 ? (wint_t)value : WEOF; }
size_t wcrtomb(char *restrict text, wchar_t value, mbstate_t *restrict state) {
    if (state) memset(state, 0, sizeof(*state));
    if (!text) return 1;
    uint32_t code = value;
    if (code > 0x10ffff || (code >= 0xd800 && code <= 0xdfff)) {
        errno = EILSEQ; return (size_t)-1;
    }
    if (code < 0x80) { text[0] = code; return 1; }
    if (code < 0x800) {
        text[0] = 0xc0 | code >> 6; text[1] = 0x80 | (code & 63); return 2;
    }
    if (code < 0x10000) {
        text[0] = 0xe0 | code >> 12; text[1] = 0x80 | (code >> 6 & 63);
        text[2] = 0x80 | (code & 63); return 3;
    }
    text[0] = 0xf0 | code >> 18; text[1] = 0x80 | (code >> 12 & 63);
    text[2] = 0x80 | (code >> 6 & 63); text[3] = 0x80 | (code & 63); return 4;
}
extern int minik_unicode_width(wchar_t);
int wcwidth(wchar_t code) {
    if ((uint32_t)code > 0x10ffff || (code >= 0xd800 && code <= 0xdfff)) return -1;
    return minik_unicode_width(code);
}
int wcswidth(const wchar_t *text, size_t limit) {
    int total = 0;
    for (size_t i = 0; i < limit && text[i]; ++i) {
        int width = wcwidth(text[i]);
        if (width < 0) return -1;
        if (width > INT_MAX - total) { errno = EOVERFLOW; return -1; }
        total += width;
    }
    return total;
}
size_t wcslen(const wchar_t *text) { size_t n = 0; while (text[n]) ++n; return n; }
int wcscmp(const wchar_t *a, const wchar_t *b) {
    while (*a && *a == *b) { ++a; ++b; }
    return (*a > *b) - (*a < *b);
}
wchar_t *wmemcpy(wchar_t *restrict out, const wchar_t *restrict in, size_t n) {
    for (size_t i = 0; i < n; ++i) out[i] = in[i];
    return out;
}
wchar_t *wmemmove(wchar_t *out, const wchar_t *in, size_t n) {
    memmove(out, in, n * sizeof(*out)); return out;
}
wchar_t *wmemset(wchar_t *out, wchar_t value, size_t n) {
    for (size_t i = 0; i < n; ++i) out[i] = value;
    return out;
}
wchar_t *wcscpy(wchar_t *restrict out, const wchar_t *restrict in) {
    wmemcpy(out, in, wcslen(in) + 1); return out;
}
wchar_t *wcsncpy(wchar_t *restrict out, const wchar_t *restrict in, size_t n) {
    size_t i = 0;
    while (i < n && in[i]) { out[i] = in[i]; ++i; }
    while (i < n) out[i++] = 0;
    return out;
}
size_t mbstowcs(wchar_t *restrict out, const char *restrict in, size_t n) {
    mbstate_t state = {0};
    size_t count = 0;
    while (!out || count < n) {
        wchar_t code;
        size_t available = strnlen(in, 4);
        size_t used = mbrtowc(&code, in, available ? available : 1, &state);
        if (used == (size_t)-1 || used == (size_t)-2) { errno = EILSEQ; return (size_t)-1; }
        if (out) out[count] = code;
        if (!used) break;
        in += used; ++count;
    }
    return count;
}
size_t wcstombs(char *restrict out, const wchar_t *restrict in, size_t n) {
    char bytes[4];
    size_t count = 0;
    for (;;) {
        size_t used = wcrtomb(bytes, *in, NULL);
        if (used == (size_t)-1) return used;
        if (out && used > n - count) break;
        if (out) memcpy(out + count, bytes, used);
        if (!*in++) break;
        count += used;
    }
    return count;
}
