/* SPDX-License-Identifier: MIT */
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <unistd.h>

int main(int argc, char **argv) {
    if (argc != 3) {
        puts("usage: c-copy SOURCE DESTINATION (no quoted filenames)");
        return 2;
    }
    int source = open(argv[1], O_RDONLY);
    if (source < 0) { perror("source"); return 1; }
    int target = open(argv[2], O_WRONLY | O_CREAT | O_TRUNC, 0644u);
    if (target < 0) {
        perror("destination");
        if (close(source) < 0) perror("close source");
        return 1;
    }
    int failed = 0;
    char buffer[512];
    ssize_t count;
    while ((count = read(source, buffer, sizeof(buffer))) > 0) {
        ssize_t offset = 0;
        while (offset < count) {
            ssize_t n = write(target, buffer + offset, (size_t)(count - offset));
            if (n <= 0) {
                if (!n) errno = EIO;
                perror("write"); failed = 1; break;
            }
            offset += n;
        }
        if (failed) break;
    }
    if (count < 0) { perror("read"); failed = 1; }
    if (close(source) < 0) { perror("close source"); failed = 1; }
    if (close(target) < 0) { perror("close destination"); failed = 1; }
    if (!failed && puts("C copy: complete") < 0) failed = 1;
    return failed;
}
