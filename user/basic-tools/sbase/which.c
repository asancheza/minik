/* See LICENSE file for copyright and license details. */
#include <sys/stat.h>
#include <sys/types.h>

#include <fcntl.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <errno.h>

#include "util.h"
#include "../native.h"

static int aflag;

static int
canexec(const char *name)
{
	int result = basic_canexec(name);
	if (result < 0 && errno != ENOENT && errno != ENOTDIR && errno != EACCES)
		eprintf("stat %s:", name);
	return result == 1;
}

static int
which(const char *path, const char *name)
{
	char *ptr, *p;
	size_t i, len;
	int found = 0;
	char candidate[129];

	if (strchr(name, '/')) {
		found = canexec(name);
		if (found)
			puts(name);
		return found;
	}

	ptr = p = enstrdup(3, path);
	len = strlen(p);
	for (i = 0; i < len + 1; i++) {
		if (ptr[i] != ':' && ptr[i] != '\0')
			continue;
		ptr[i] = '\0';
		int n = snprintf(candidate, sizeof(candidate), "%s%s%s", p,
		                 *p && p[strlen(p) - 1] != '/' ? "/" : "", name);
		if (n < 0 || (size_t)n >= sizeof(candidate))
			eprintf("path exceeds native 128-byte limit\n");
		if (canexec(candidate)) {
			found = 1;
			puts(candidate);
			if (!aflag)
				break;
		}
		p = ptr + i + 1;
	}
	free(ptr);

	return found;
}

static void
usage(void)
{
	eprintf("usage: %s [-a] name ...\n", argv0);
}

int
main(int argc, char *argv[])
{
	char *path;
	int found = 0, foundall = 1;

	ARGBEGIN {
	case 'a':
		aflag = 1;
		break;
	default:
		usage();
	} ARGEND

	if (!argc)
		usage();

	if (!(path = getenv("PATH")))
		enprintf(3, "$PATH is not set\n");

	for (; *argv; argc--, argv++) {
		if (which(path, *argv)) {
			found = 1;
		} else {
			weprintf("%s: not an external command\n", *argv);
			foundall = 0;
		}
	}

	return fshut(stdout, "<stdout>") ? 3 : found ? foundall ? 0 : 1 : 2;
}
