#ifndef MINIK_TMUX_WCTYPE_H
#define MINIK_TMUX_WCTYPE_H
#include <wchar.h>
typedef unsigned int wctype_t;
wctype_t wctype(const char *);
int iswctype(wint_t, wctype_t);
wint_t towlower(wint_t);
wint_t towupper(wint_t);
#endif
