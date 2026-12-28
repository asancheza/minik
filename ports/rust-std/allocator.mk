# Reuse the checked native allocator; keep its symbols private to Rust std.
.PHONY: rust-std-allocator
rust-std-allocator: build/rust-std-native/libminikalloc.a

build/rust-std-native/minikalloc.o: user/c/memory.c user/c/include/stdlib.h user/c/include/errno.h ports/rust-std/allocator.mk
	mkdir -p build/rust-std-native
	$(MINIK_CC) $(MINIK_CFLAGS) -Dmalloc=minik_alloc_malloc -Dfree=minik_alloc_free \
		-Dcalloc=minik_alloc_calloc -Drealloc=minik_alloc_realloc \
		-Dreallocarray=minik_alloc_reallocarray -Derrno=minik_alloc_errno \
		-Dminik_c_pages=minik_alloc_pages -Dminik_heap_pages=minik_alloc_heap_pages \
		-Dminik_heap_live_bytes=minik_alloc_heap_live_bytes \
		-Dminik_heap_peak_bytes=minik_alloc_heap_peak_bytes -c $< -o $@

build/rust-std-native/libminikalloc.a: build/rust-std-native/minikalloc.o
	$(MINIK_AR) rcs $@ $<

.PHONY: rust-std-strings
rust-std-strings: build/rust-std-native/libminikstrings.a

# Keep real libc string functions without bringing its C startup into Rust.
build/rust-std-native/minikstrings-all.o: user/c/libc.c ports/rust-std/allocator.mk
	mkdir -p build/rust-std-native
	$(MINIK_CC) $(MINIK_CFLAGS) -ffunction-sections -fdata-sections -c $< -o $@

build/rust-std-native/minikstrings.o: build/rust-std-native/minikstrings-all.o
	$(MINIK_CC) -nostdlib -no-pie -r -Wl,--gc-sections \
		-Wl,-u,strlen,-u,memcpy,-u,memmove,-u,memset $< -o $@

build/rust-std-native/libminikstrings.a: build/rust-std-native/minikstrings.o
	$(MINIK_AR) rcs $@ $<
