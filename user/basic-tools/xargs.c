/* See sbase/LICENSE for copyright and license details.
 * Bounded native adaptation of sbase's streaming argument parser. */
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "util.h"
#include "native.h"

static int nulflag, trace, strict;
static char token[512];

static int inputc(void) {
    int ch = getc(stdin);
    if (ch == EOF && ferror(stdin)) eprintf("read <stdin>:");
    return ch;
}

static char *poparg(void) {
    size_t used = 0;
    int ch, quote = 0, escaped = 0, started = 0;
    while ((ch = inputc()) != EOF) {
        if (nulflag) {
            if (!ch) { token[used] = 0; return token; }
        } else if (escaped) {
            escaped = 0;
        } else if (quote) {
            if (ch == quote) { quote = 0; continue; }
        } else if (ch == '\'' || ch == '"') {
            quote = ch; started = 1; continue;
        } else if (ch == '\\') {
            escaped = 1; started = 1; continue;
        } else if (ch == ' ' || ch == '\t' || ch == '\n') {
            if (!started) continue;
            token[used] = 0;
            return token;
        }
        if (!ch) eprintf("NUL input requires -0\n");
        if (used == sizeof(token) - 1) eprintf("argument exceeds native vector\n");
        token[used++] = ch;
        started = 1;
    }
    if (quote) eprintf("unterminated quote\n");
    if (escaped) eprintf("backslash at EOF\n");
    if (!started) return NULL;
    token[used] = 0;
    return token;
}

static int run(char **cmd) {
    if (trace) {
        for (size_t i = 0; cmd[i]; ++i)
            fprintf(stderr, "%s%s", i ? " " : "", cmd[i]);
        if (fputc('\n', stderr) == EOF || fflush(stderr)) eprintf("trace:");
    }
    pid_t pid = basic_spawn(cmd);
    if (pid < 0) {
        int status = errno == ENOENT ? 127 : 126;
        weprintf("spawn %s:", cmd[0]);
        return status;
    }
    int status = basic_wait(pid);
    if (status < 0) eprintf("wait child:");
    return status == 255 ? 124 : status ? 123 : 0;
}

static void usage(void) {
    eprintf("usage: %s [-0rtx] [-n 1..127] [-s 1..512] [-E eof] [cmd [arg ...]]\n", argv0);
}

int main(int argc, char *argv[]) {
    size_t maxargs = 127, limit = 512, basebytes = 0, basecount;
    int noempty = 0, any = 0, ret = 0;
    char *eof = NULL, *cmd[129], storage[512], *default_cmd[] = {"/bin/echo", NULL};
    ARGBEGIN {
    case '0': nulflag = 1; break;
    case 'r': noempty = 1; break;
    case 't': trace = 1; break;
    case 'x': strict = 1; break;
    case 'n': maxargs = estrtonum(EARGF(usage()), 1, 127); break;
    case 's': limit = estrtonum(EARGF(usage()), 1, 512); break;
    case 'E': eof = EARGF(usage()); break;
    default: usage();
    } ARGEND
    if (!argc) { argv = default_cmd; argc = 1; }
    basecount = argc;
    if (basecount >= 128) eprintf("no space for input arguments\n");
    for (size_t i = 0; i < basecount; ++i) {
        size_t length = strlen(argv[i]) + 1;
        if (length > limit - basebytes) eprintf("command exceeds native vector\n");
        basebytes += length;
        cmd[i] = argv[i];
    }
    size_t count = basecount, bytes = basebytes, stored = 0;
    char *arg;
    while ((arg = poparg())) {
        if (eof && !strcmp(arg, eof)) break;
        size_t length = strlen(arg) + 1;
        if (length > limit - basebytes) eprintf("argument cannot fit beside command\n");
        if (length > limit - bytes || count == 128 || count - basecount == maxargs) {
            if (strict && count - basecount < maxargs) eprintf("argument space exceeded (-x)\n");
            cmd[count] = NULL;
            int status = run(cmd);
            if (status >= 124) return status;
            ret |= status;
            any = 1;
            count = basecount; bytes = basebytes; stored = 0;
        }
        memcpy(storage + stored, arg, length);
        cmd[count++] = storage + stored;
        stored += length;
        bytes += length;
    }
    if (count > basecount || (!any && !noempty)) {
        cmd[count] = NULL;
        int status = run(cmd);
        if (status >= 124) return status;
        ret |= status;
    }
    return (fshut(stdin, "<stdin>") | fshut(stdout, "<stdout>")) ? 123 : ret;
}
