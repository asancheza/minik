MICROPYTHON ?= /opt/micropython
CROSS_COMPILE = x86_64-linux-gnu-
include $(MICROPYTHON)/py/mkenv.mk

QSTR_DEFS = qstrdefsport.h
MICROPY_ROM_TEXT_COMPRESSION = 1
include $(TOP)/py/py.mk

INC = -I. -I$(TOP) -I$(BUILD)
CFLAGS = $(INC) -std=gnu99 -Os -Wall -Werror -DNDEBUG \
	-ffreestanding -fno-builtin -fno-stack-protector -fno-pie \
	-mno-red-zone -mgeneral-regs-only -fdata-sections -ffunction-sections
LDFLAGS = -nostdlib -static -no-pie -Wl,--build-id=none,--gc-sections \
	-Wl,-T,../linker.ld -Wl,-Map,$(BUILD)/python.map
SRC_C = main.c shared/libc/string0.c shared/libc/printf.c \
	shared/readline/readline.c shared/runtime/stdout_helpers.c \
	shared/runtime/gchelper_generic.c
SRC_QSTR += main.c shared/readline/readline.c
OBJ = $(PY_CORE_O) $(addprefix $(BUILD)/,$(SRC_C:.c=.o))

.PHONY: all
all: $(OUTPUT)

$(OUTPUT): $(OBJ) ../linker.ld
	$(Q)mkdir -p $(dir $@)
	$(Q)$(CC) $(LDFLAGS) -o $@ $(OBJ) -lgcc
	$(Q)$(SIZE) $@

include $(TOP)/py/mkrules.mk
