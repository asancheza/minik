/* SPDX-License-Identifier: MIT */
#include <errno.h>
#include <string.h>
#include <wchar.h>
#include <wctype.h>
#include "../c/upstream/sbase/utf.h"
int mbtowc(wchar_t *out, const char *text, size_t size) {
    if (!text) return 0;
    mbstate_t state = {0};
    size_t result = mbrtowc(out, text, size, &state);
    if (result == (size_t)-1) return -1;
    if (result == (size_t)-2) { errno = EILSEQ; return -1; }
    return result;
}
int wctomb(char *out, wchar_t code) {
    if (!out) return 0;
    mbstate_t state = {0};
    size_t result = wcrtomb(out, code, &state);
    return result == (size_t)-1 ? -1 : (int)result;
}
static int (*const classes[])(Rune) = {
    NULL, isalnumrune, isalpharune, isblankrune, iscntrlrune, isdigitrune,
    isgraphrune, islowerrune, isprintrune, ispunctrune, isspacerune,
    isupperrune, isxdigitrune
};
wctype_t wctype(const char *name) {
    static const char *const names[] = {
        "", "alnum", "alpha", "blank", "cntrl", "digit", "graph", "lower",
        "print", "punct", "space", "upper", "xdigit"
    };
    if (!name) { errno = EINVAL; return 0; }
    for (unsigned i = 1; i < sizeof(names) / sizeof(names[0]); ++i)
        if (!strcmp(name, names[i])) return i;
    return 0;
}
int iswctype(wint_t code, wctype_t kind) {
    if (!kind || kind >= sizeof(classes) / sizeof(classes[0]) ||
        code > 0x10ffff || (code >= 0xd800 && code <= 0xdfff)) return 0;
    return classes[kind](code);
}
wint_t towlower(wint_t code) {
    return code <= 0x10ffff ? (wint_t)tolowerrune(code) : code;
}
wint_t towupper(wint_t code) {
    return code <= 0x10ffff ? (wint_t)toupperrune(code) : code;
}
