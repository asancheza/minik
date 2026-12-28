# Disk-only commands: never add these to the embedded resource manifest.
BASIC_ROOT := user/basic-tools
BASIC_SBASE := $(BASIC_ROOT)/sbase
BASIC_NAMES := cut tr uniq tee printf env which date
BASIC_UTIL := $(addprefix build/basic/obj/,$(addsuffix .o,strtonum estrtod writeall))
BASIC_FLAGS := -I$(BASIC_ROOT) -I$(SBASE) -Wno-error=sign-compare

.PHONY: basic-tools basic-tools-c basic-tools-rust basic-tools-stage check-basic-tools
basic-tools: basic-tools-c basic-tools-rust
basic-tools-stage: basic-tools
	python3 user/basic-tools/footprint.py
basic-tools-c: $(addprefix build/basic/bin/,$(BASIC_NAMES)) build/basic/bin/xargs
basic-tools-rust:
	CARGO_BUILD_JOBS=2 CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS="$(USER_FLAGS)" \
		cargo build --offline --release --target $(TARGET) -p minik-user --bin du --bin df
	mkdir -p build/basic/bin
	cp $(OUT)/du $(OUT)/df build/basic/bin/

build/basic/obj/%.o: $(BASIC_SBASE)/libutil/%.c $(wildcard $(SBASE)/*.h)
	mkdir -p $(dir $@)
	$(MINIK_CC) $(MINIK_CFLAGS) $(BASIC_FLAGS) -c $< -o $@

build/basic/obj/native.o: $(BASIC_ROOT)/native.c $(BASIC_ROOT)/native.h
	mkdir -p $(dir $@)
	$(MINIK_CC) $(MINIK_CFLAGS) $(BASIC_FLAGS) -c $< -o $@

build/basic/bin/%: $(BASIC_SBASE)/%.c $(BASIC_UTIL) build/basic/obj/native.o build/c/libsbase.a c-library
	mkdir -p $(dir $@)
	$(MINIK_CC) $(MINIK_CFLAGS) $(BASIC_FLAGS) $(MINIK_LDFLAGS) build/c/crt0.o \
		$< $(BASIC_UTIL) build/basic/obj/native.o build/c/libsbase.a build/c/libminikc.a -o $@

build/basic/bin/xargs: $(BASIC_ROOT)/xargs.c $(BASIC_UTIL) build/basic/obj/native.o build/c/libsbase.a c-library
	mkdir -p $(dir $@)
	$(MINIK_CC) $(MINIK_CFLAGS) $(BASIC_FLAGS) $(MINIK_LDFLAGS) build/c/crt0.o \
		$< $(BASIC_UTIL) build/basic/obj/native.o build/c/libsbase.a build/c/libminikc.a -o $@

check-basic-tools:
	python3 user/basic-tools/test.py
