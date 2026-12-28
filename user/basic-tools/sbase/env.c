/* See LICENSE file for copyright and license details. */
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "util.h"
#include "../native.h"

extern char **environ;

static void
usage(void)
{
	eprintf("usage: %s [-i] [-u var] ... [var=value] ... [cmd [arg ...]]\n", argv0);
}

int
main(int argc, char *argv[])
{
	int savederrno, status;

	ARGBEGIN {
	case 'i':
		if (basic_clearenv() < 0)
			eprintf("clear environment:");
		break;
	case 'u':
		if (unsetenv(EARGF(usage())) < 0)
			eprintf("unsetenv:");
		break;
	default:
		usage();
	} ARGEND

	for (; *argv && strchr(*argv, '='); argc--, argv++) {
		char *equal = strchr(*argv, '=');
		*equal = 0;
		if (setenv(*argv, equal + 1, 1) < 0)
			eprintf("setenv:");
		*equal = '=';
	}

	if (*argv) {
		pid_t pid = basic_spawn(argv);
		if (pid < 0) {
			savederrno = errno;
			weprintf("spawn %s:", *argv);
			return 126 + (savederrno == ENOENT);
		}
		if ((status = basic_wait(pid)) < 0)
			eprintf("wait child:");
		return status;
	}

	for (char **p = environ; p && *p; p++)
		puts(*p);

	return fshut(stdout, "<stdout>");
}
