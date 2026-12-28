/* SPDX-License-Identifier: MIT */
#include <ctype.h>
#include <string.h>
#include <wchar.h>
#include <wctype.h>

/* An explicit single-byte C locale, independent of host locale installation. */
int mbtowc(wchar_t *out, const char *s, size_t n)
{
    if (!s) return 0;
    if (!n) return -1;
    if (out) *out = (unsigned char)*s;
    return *s ? 1 : 0;
}

size_t wcslen(const wchar_t *s)
{
    const wchar_t *end = s;
    while (*end) ++end;
    return (size_t)(end - s);
}

#define CLASS(name) \
int isw##name(wint_t c) { return c < 128 ? is##name((int)c) : 0; }
CLASS(alnum)
CLASS(alpha)
CLASS(blank)
CLASS(cntrl)
CLASS(digit)
CLASS(graph)
CLASS(lower)
CLASS(print)
CLASS(punct)
CLASS(space)
CLASS(upper)
CLASS(xdigit)

wint_t towlower(wint_t c) { return c < 128 ? (wint_t)tolower((int)c) : c; }
wint_t towupper(wint_t c) { return c < 128 ? (wint_t)toupper((int)c) : c; }

static const char *const names[] = {
    "alnum", "alpha", "blank", "cntrl", "digit", "graph",
    "lower", "print", "punct", "space", "upper", "xdigit"
};

wctype_t wctype(const char *name)
{
    for (unsigned i = 0; i < sizeof(names) / sizeof(*names); ++i)
        if (!strcmp(name, names[i])) return i + 1;
    return 0;
}

int iswctype(wint_t c, wctype_t type)
{
    switch (type) {
    case 1: return iswalnum(c);
    case 2: return iswalpha(c);
    case 3: return iswblank(c);
    case 4: return iswcntrl(c);
    case 5: return iswdigit(c);
    case 6: return iswgraph(c);
    case 7: return iswlower(c);
    case 8: return iswprint(c);
    case 9: return iswpunct(c);
    case 10: return iswspace(c);
    case 11: return iswupper(c);
    case 12: return iswxdigit(c);
    default: return 0;
    }
}
