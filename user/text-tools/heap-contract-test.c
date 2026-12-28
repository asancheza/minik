/* SPDX-License-Identifier: MIT */
#include <assert.h>
#include <errno.h>
#include <stddef.h>
#include <stdio.h>

void *minik_test_malloc(size_t);
void minik_test_free(void *);
size_t minik_heap_pages(void);

int main(void)
{
    errno = 0;
    assert(minik_test_malloc(4096 * 64) == NULL);
    assert(errno == EINVAL);
    assert(minik_heap_pages() == 0);
    void *input = minik_test_malloc(4096);
    assert(input != NULL);
    assert(minik_heap_pages() == 2);
    minik_test_free(input);
    puts("native malloc: old 262144-byte FIN buffer requests 65 pages/EINVAL; "
         "4096-byte buffer succeeds with 2 pages");
    return 0;
}
