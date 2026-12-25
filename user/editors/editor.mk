# Disk-only genuine upstream editors. No embedded manifest changes.
EDITOR_DIR := build/editors
EDITOR_SRCS := chars cut files global help move nano prompt search text utils winio
EDITOR_FLAGS := $(filter-out -Werror,$(MINIK_CFLAGS)) -Os \
	-ffunction-sections -fdata-sections -U__linux__ \
	-Werror=implicit-function-declaration -Werror=incompatible-pointer-types \
	-Iuser/editors -Iuser/editors/include
EDITOR_OBJECTS := $(addprefix $(EDITOR_DIR)/native/,$(addsuffix .o,$(EDITOR_SRCS)))
EDITOR_INPUTS := $(wildcard user/editors/upstream/* user/editors/patches/*) \
	user/editors/manifest.json user/editors/nano-config.h user/editors/prepare.py

.PHONY: editor-sources c-editors check-editors-host
editor-sources: $(EDITOR_DIR)/.sources-ready
$(EDITOR_DIR)/.sources-ready: $(EDITOR_INPUTS)
	python3 user/editors/prepare.py

$(EDITOR_DIR)/native/%.o: $(EDITOR_DIR)/.sources-ready
	mkdir -p $(EDITOR_DIR)/native
	$(MINIK_CC) $(EDITOR_FLAGS) -DHAVE_CONFIG_H -I$(EDITOR_DIR)/nano-9.4 \
		-c $(EDITOR_DIR)/nano-9.4/src/$*.c -o $@

$(EDITOR_DIR)/native/window.o: user/editors/window.c user/editors/include/curses.h user/editors/platform.h
	mkdir -p $(EDITOR_DIR)/native
	$(MINIK_CC) $(EDITOR_FLAGS) -c $< -o $@

$(EDITOR_DIR)/native/platform.o: user/editors/platform.c user/editors/platform.h user/c/include/minik.h
	mkdir -p $(EDITOR_DIR)/native
	$(MINIK_CC) $(EDITOR_FLAGS) -c $< -o $@

$(OUT)/kilo: $(EDITOR_DIR)/.sources-ready c-library $(EDITOR_DIR)/native/platform.o
	mkdir -p $(OUT)
	$(MINIK_CC) $(EDITOR_FLAGS) $(MINIK_LDFLAGS) -Wl,--gc-sections \
		build/c/crt0.o $(EDITOR_DIR)/kilo.c $(EDITOR_DIR)/native/platform.o \
		build/c/libminikc.a -o $@

$(OUT)/nano: c-library $(EDITOR_OBJECTS) $(EDITOR_DIR)/native/window.o $(EDITOR_DIR)/native/platform.o
	mkdir -p $(OUT)
	$(MINIK_CC) $(MINIK_LDFLAGS) -Wl,--gc-sections build/c/crt0.o \
		$(EDITOR_OBJECTS) $(EDITOR_DIR)/native/window.o $(EDITOR_DIR)/native/platform.o \
		build/c/libminikc.a -o $@

c-editors: $(OUT)/kilo $(OUT)/nano
	mkdir -p $(EDITOR_DIR)/dist
	x86_64-linux-gnu-strip -o $(EDITOR_DIR)/dist/kilo $(OUT)/kilo
	x86_64-linux-gnu-strip -o $(EDITOR_DIR)/dist/nano $(OUT)/nano
	python3 tools/editor-footprint.py $(EDITOR_DIR)/dist/kilo $(EDITOR_DIR)/dist/nano

check-editors-host: editor-sources
	mkdir -p $(EDITOR_DIR)/host
	@for program in $(EDITOR_SRCS); do \
		gcc -std=c11 -D_GNU_SOURCE -U__linux__ -DHAVE_CONFIG_H \
			-Iuser/editors/include -Iuser/editors -I$(EDITOR_DIR)/nano-9.4 \
			-Os -ffunction-sections -fdata-sections -Werror=implicit-function-declaration \
			-c $(EDITOR_DIR)/nano-9.4/src/$$program.c \
			-o $(EDITOR_DIR)/host/$$program.o || exit; done
	gcc -std=c11 -D_GNU_SOURCE -Iuser/editors/include -Iuser/editors \
		-Wall -Wextra -Werror -c user/editors/window.c -o $(EDITOR_DIR)/host/window.o
	gcc -std=c11 -D_GNU_SOURCE -Iuser/editors -Wall -Wextra -Werror \
		-c tools/editor-host-terminal.c -o $(EDITOR_DIR)/host/terminal.o
	gcc -Wl,--gc-sections $(addprefix $(EDITOR_DIR)/host/,$(addsuffix .o,$(EDITOR_SRCS))) \
		$(EDITOR_DIR)/host/window.o $(EDITOR_DIR)/host/terminal.o -o $(EDITOR_DIR)/host/nano
	gcc -std=c11 -D_GNU_SOURCE -Iuser/editors -Os $(EDITOR_DIR)/kilo.c \
		$(EDITOR_DIR)/host/terminal.o -o $(EDITOR_DIR)/host/kilo
	python3 tools/test-editors-host.py
