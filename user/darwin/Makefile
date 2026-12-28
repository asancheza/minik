CC := x86_64-linux-gnu-gcc
CFLAGS := -std=c11 -O2 -Wall -Wextra -Werror -ffreestanding -fno-builtin \
	-fno-stack-protector -fno-pie -mno-red-zone -msse2 -mno-avx \
	-ffunction-sections -fdata-sections -Iinclude -I../c/include \
	-fno-asynchronous-unwind-tables -fno-unwind-tables

CORE := libc strings ctype memory stdio format getopt locale paths convert math
HEADERS := $(wildcard include/*.h ../c/include/*.h ../c/include/sys/*.h)
OBJECTS := $(OUT)/runtime.o $(OUT)/stdio.o $(OUT)/start.o $(CORE:%=$(OUT)/c-%.o)
KEEP := $(shell awk 'NF == 2 && $$1 !~ /^\#/ { print "-Wl,--undefined=" $$2 }' exports.txt)

.PHONY: all
all: $(OUT)/darwin-text.bin $(OUT)/darwin-data.bin

$(OUT)/runtime.o: runtime.c Makefile $(HEADERS)
	mkdir -p "$(OUT)"
	$(CC) $(CFLAGS) -c $< -o $@

$(OUT)/stdio.o: stdio.c Makefile $(HEADERS)
	mkdir -p "$(OUT)"
	$(CC) $(CFLAGS) -c $< -o $@

$(OUT)/c-%.o: ../c/%.c Makefile $(HEADERS)
	mkdir -p "$(OUT)"
	$(CC) $(CFLAGS) -DMINIK_C_PRIMITIVES_ONLY -c $< -o $@

$(OUT)/c-format.o: ../c/format-fp.inc

$(OUT)/start.o: runtime.S Makefile
	mkdir -p "$(OUT)"
	$(CC) $(CFLAGS) -c $< -o $@

$(OUT)/darwin-runtime.elf: $(OBJECTS) runtime.ld exports.txt
	$(CC) -nostdlib -static -no-pie -Wl,--build-id=none,--gc-sections,-T,runtime.ld \
		$(KEEP) $(OBJECTS) -o $@

$(OUT)/darwin-text.bin: $(OUT)/darwin-runtime.elf
	x86_64-linux-gnu-objcopy -O binary --only-section=.text $< $@

$(OUT)/darwin-data.bin: $(OUT)/darwin-runtime.elf
	x86_64-linux-gnu-objcopy -O binary --only-section=.data $< $@
