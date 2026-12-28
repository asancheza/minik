ROOT := $(abspath ../..)
OUT := $(ROOT)/build/ports-compression
SOURCE := $(OUT)/source/zlib-1.3.1
CC := x86_64-linux-gnu-gcc
AR := x86_64-linux-gnu-ar
STRIP := x86_64-linux-gnu-strip
NM := x86_64-linux-gnu-nm
CPPFLAGS := -DMINIK -DZ_HAVE_UNISTD_H -DUSE_FILE32API -DNOUNCRYPT \
	-DMINIZIP_FOPEN_NO_64 -Dftello=ftell -Dfseeko=fseek \
	-I$(ROOT)/user/c/include -I$(SOURCE) -I$(SOURCE)/contrib/minizip \
	-isystem $(shell $(CC) -print-file-name=include)
CFLAGS := -std=c11 -O2 -Wall -Wextra -Werror=implicit-function-declaration \
	-ffreestanding -fno-builtin -fno-stack-protector -fno-pie -mno-red-zone \
	-march=x86-64 -mno-avx -mno-avx2 -nostdinc -ffunction-sections -fdata-sections \
	-fno-asynchronous-unwind-tables -fno-unwind-tables \
	-fno-tree-loop-distribute-patterns \
	-ffile-prefix-map=$(ROOT)=. -ffile-prefix-map=$(OUT)/source=upstream \
	-fstack-usage
LDFLAGS := -nostdlib -static -no-pie -Wl,--build-id=none,--gc-sections \
	-Wl,-T,$(ROOT)/user/linker.ld
ZLIB := adler32 crc32 deflate trees zutil inflate inffast inftrees infback \
	compress uncompr gzclose gzlib gzread gzwrite
OBJECTS := $(addprefix $(OUT)/obj/,$(addsuffix .o,$(ZLIB)))
C_RUNTIME := $(ROOT)/build/c/crt0.o $(ROOT)/build/c/libminikc.a

.PHONY: all prepare runtime clean
all: runtime prepare $(OUT)/gzip $(OUT)/gunzip $(OUT)/unzip

runtime:
	$(MAKE) -C $(ROOT) c-library MINIK_CC=$(CC) MINIK_AR=$(AR)

$(C_RUNTIME): runtime
	@test -f $@

prepare: $(SOURCE)/.prepared
$(SOURCE)/.prepared: manifest.json prepare.py minik.patch upstream/zlib-1.3.1.tar.gz
	python3 prepare.py "$(OUT)/source"
	touch $@

$(addprefix $(SOURCE)/,$(addsuffix .c,$(ZLIB))) \
		$(SOURCE)/contrib/minizip/unzip.c $(SOURCE)/contrib/minizip/ioapi.c: $(SOURCE)/.prepared
	@test -f $@

$(OUT)/obj/%.o: $(SOURCE)/%.c $(SOURCE)/.prepared
	mkdir -p $(dir $@)
	$(CC) $(CPPFLAGS) $(CFLAGS) -c $< -o $@

$(OUT)/obj/gzip-adapter.o: gzip.c bounds.h $(SOURCE)/.prepared
	mkdir -p $(dir $@)
	$(CC) $(CPPFLAGS) $(CFLAGS) -c $< -o $@
$(OUT)/obj/unzip-adapter.o: unzip.c $(SOURCE)/.prepared
	mkdir -p $(dir $@)
	$(CC) $(CPPFLAGS) $(CFLAGS) -c $< -o $@
$(OUT)/obj/bounds.o: bounds.c bounds.h
	mkdir -p $(dir $@)
	$(CC) $(CPPFLAGS) $(CFLAGS) -c $< -o $@
$(OUT)/obj/minizip-%.o: $(SOURCE)/contrib/minizip/%.c $(SOURCE)/.prepared
	mkdir -p $(dir $@)
	$(CC) $(CPPFLAGS) $(CFLAGS) -c $< -o $@

$(OUT)/gzip: $(OUT)/obj/gzip-adapter.o $(OUT)/obj/bounds.o $(OBJECTS) $(C_RUNTIME)
	$(CC) $(LDFLAGS) -Wl,--wrap=read,--wrap=write \
		$(ROOT)/build/c/crt0.o $(filter-out $(C_RUNTIME),$^) \
		$(ROOT)/build/c/libminikc.a -lgcc \
		-Wl,-Map,$@.map -o $@.debug
	$(STRIP) --strip-all -o $@ $@.debug
	test -z "$$($(NM) -u $@.debug)"

$(OUT)/gunzip: $(OUT)/gzip
	cp $< $@

$(OUT)/unzip: $(OUT)/obj/unzip-adapter.o $(OUT)/obj/minizip-unzip.o \
		$(OUT)/obj/minizip-ioapi.o $(OBJECTS) $(C_RUNTIME)
	$(CC) $(LDFLAGS) $(ROOT)/build/c/crt0.o $(filter-out $(C_RUNTIME),$^) \
		$(ROOT)/build/c/libminikc.a \
		-lgcc -Wl,-Map,$@.map -o $@.debug
	$(STRIP) --strip-all -o $@ $@.debug
	test -z "$$($(NM) -u $@.debug)"

clean:
	$(RM) $(OUT)/gzip $(OUT)/gunzip $(OUT)/unzip $(OUT)/*.debug
