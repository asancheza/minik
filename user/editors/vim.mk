VIM_DIR := build/vim
VIM_SRC := $(VIM_DIR)/vim-9.1.0000/src
VIM_FLAGS := $(filter-out -Werror,$(MINIK_CFLAGS)) -Os -U__linux__ \
	-ffunction-sections -fdata-sections -DHAVE_CONFIG_H -DMINIK \
	-Werror=implicit-function-declaration -Werror=incompatible-pointer-types \
	-I$(VIM_SRC) -I$(VIM_SRC)/proto -Iuser/editors
VIM_HEADERS := $(wildcard user/c/include/*.h user/c/include/sys/*.h) \
	user/editors/platform.h user/editors/minik-dirent.h
ifneq ($(filter vim-sources c-vim check-vim-guest,$(MAKECMDGOALS)),)
-include $(VIM_DIR)/sources.mk
endif
VIM_OBJECTS = $(addprefix $(VIM_DIR)/native/,$(VIM_SOURCES:.c=.o)) \
	$(VIM_DIR)/native/vim-compat.o $(VIM_DIR)/native/os_minik.o \
	$(EDITOR_DIR)/native/platform.o

.PHONY: vim-sources c-vim check-vim-guest
vim-sources: $(VIM_DIR)/.sources-ready
$(VIM_DIR)/sources.mk: user/editors/vim-prepare.py user/editors/vim-config.h user/editors/os_minik.h \
	user/editors/upstream/VIM-LICENSE
	python3 user/editors/vim-prepare.py
$(VIM_DIR)/.sources-ready: $(VIM_DIR)/sources.mk
	@test -f $@

$(VIM_DIR)/native/%.o: $(VIM_SRC)/%.c $(VIM_DIR)/.sources-ready user/editors/vim.mk $(VIM_HEADERS)
	mkdir -p $(dir $@)
	$(MINIK_CC) $(VIM_FLAGS) -c $< -o $@

$(VIM_DIR)/native/vim-compat.o: user/editors/vim-compat.c user/editors/vim.mk $(VIM_HEADERS)
	mkdir -p $(dir $@)
	$(MINIK_CC) $(VIM_FLAGS) -c $< -o $@

$(VIM_DIR)/native/os_minik.o: user/editors/os_minik.c $(VIM_DIR)/.sources-ready user/editors/vim.mk $(VIM_HEADERS)
	mkdir -p $(dir $@)
	$(MINIK_CC) $(VIM_FLAGS) -c $< -o $@

$(OUT)/vim: c-library $(VIM_OBJECTS)
	mkdir -p $(OUT)
	$(MINIK_CC) $(MINIK_LDFLAGS) -Wl,--gc-sections build/c/crt0.o \
		$(VIM_OBJECTS) build/c/libminikc.a -o $@

c-vim: $(OUT)/vim
	mkdir -p $(VIM_DIR)/dist
	x86_64-linux-gnu-strip -o $(VIM_DIR)/dist/vim $(OUT)/vim
	cp $(VIM_DIR)/VIM-LICENSE $(VIM_DIR)/dist/VIM-LICENSE

check-vim-guest: c-vim
	@test -f build/vim/minik.iso || { echo "Build the private Vim proof ISO first" >&2; exit 1; }
	PYTHONPATH="build/editors/test-python:$(PYTHONPATH)" python3 tools/vim-guest.py --cpus $(CPUS)
