/* SPDX-License-Identifier: MIT */
/* Actual patched ncurses reader with host-only allocation-failure injection. */
#include <curses.priv.h>
#include <tic.h>
#include <assert.h>
#include <dirent.h>
#include <errno.h>
#include <stdlib.h>

static void *large[4];
static unsigned allocations, reject;
static int live;

void *tmux_ncurses_malloc(size_t size)
{
    if (size == MAX_ENTRY_SIZE + 1 || size == MAX_ENTRY_SIZE + 2) {
        if (++allocations == reject) {
            errno = ENOMEM;
            return NULL;
        }
        void *p = malloc(size);
        assert(p != NULL && live < 4);
        large[live++] = p;
        return p;
    }
    return malloc(size);
}

void tmux_ncurses_free(void *p)
{
    for (int i = 0; i < live; ++i) {
        if (large[i] == p) {
            large[i] = large[--live];
            break;
        }
    }
    free(p);
}

static unsigned descriptors(void)
{
    DIR *dir = opendir("/proc/self/fd");
    unsigned count = 0;
    assert(dir != NULL);
    while (readdir(dir) != NULL)
        ++count;
    assert(closedir(dir) == 0);
    return count;
}

int main(int argc, char **argv)
{
    TERMTYPE2 type = {0};
    char bad[12] = {0};
    assert(argc == 2);
    unsigned initial = descriptors();
    assert(_nc_read_file_entry(argv[1], &type) == TGETENT_YES);
    assert(allocations == 2 && live == 0);
    _nc_free_termtype2(&type);
    assert(descriptors() == initial);

    for (reject = 1; reject <= 2; ++reject) {
        allocations = 0;
        memset(&type, 0, sizeof type);
        errno = 0;
        assert(_nc_read_file_entry(argv[1], &type) == TGETENT_ERR);
        assert(errno == ENOMEM && live == 0 && descriptors() == initial);
    }
    reject = allocations = 0;
    assert(_nc_read_termtype(&type, bad, sizeof bad) == TGETENT_NO && live == 0);
    reject = 1;
    allocations = 0;
    assert(_nc_read_termtype(&type, bad, sizeof bad) == TGETENT_ERR);
    assert(errno == ENOMEM && live == 0);
    puts("PASS actual ncurses: valid/malformed entry, both heap failures, per-call buffers and FD cleanup");
    return 0;
}
