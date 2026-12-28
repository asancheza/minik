/* SPDX-License-Identifier: MIT */
#include "../../c/include/errno.h"
#undef EAGAIN
#undef EOVERFLOW
#undef ETIMEDOUT
#undef ENAMETOOLONG
#undef ENOSYS
#undef ENOTEMPTY
#undef ENOTSUP
#undef EDQUOT
#undef EDEADLK
#define EAGAIN 35
#define EOVERFLOW 84
#define ETIMEDOUT 60
#define ENAMETOOLONG 63
#define ENOSYS 78
#define ENOTEMPTY 66
#define ENOTSUP 45
#define EDQUOT 69
#define EDEADLK 11
#define EILSEQ 92
