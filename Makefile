.DEFAULT_GOAL := help
include ports/rust-std/allocator.mk
IMAGE ?= minik-dev
DISK := build/minik-data.img
DOCKER_NETWORK ?= bridge
CPUS ?= 2
USB ?= 0
ifneq ($(words $(USB)),1)
$(error USB must be 0 or 1)
endif
ifneq ($(filter $(USB),0 1),$(USB))
$(error USB must be 0 or 1)
endif
USB_DEVICES :=
ifeq ($(USB),1)
USB_DEVICES := -device qemu-xhci,id=xhci -device usb-kbd,bus=xhci.0,port=1 -device usb-mouse,bus=xhci.0,port=2
endif
export CPUS
ifneq ($(words $(CPUS)),1)
$(error CPUS must be 1, 2 or 4)
endif
ifneq ($(filter $(CPUS),1 2 4),$(CPUS))
$(error CPUS must be 1, 2 or 4)
endif
TARGET := x86_64-unknown-none
OUT := target/$(TARGET)/release
EMBEDDED_USER_DIR ?= $(OUT)/embedded
MICROPYTHON_BUILD ?= $(CURDIR)/build/micropython-port
OBJCOPY ?= x86_64-linux-gnu-objcopy
MINIK_CC ?= x86_64-linux-gnu-gcc
MINIK_AR ?= x86_64-linux-gnu-ar
MINIK_CFLAGS := -std=c11 -O2 -Wall -Wextra -Werror -ffreestanding -fno-builtin \
	-fno-stack-protector -fno-pie -mno-red-zone -march=x86-64 -mno-avx -mno-avx2 \
	-fno-asynchronous-unwind-tables -fno-unwind-tables -fno-tree-loop-distribute-patterns \
	-nostdinc -Iuser/c/include -isystem $(shell $(MINIK_CC) -print-file-name=include 2>/dev/null)
MINIK_LDFLAGS := -nostdlib -static -no-pie -Wl,--build-id=none,-T,user/linker.ld
ISO_ROOT ?= build/iso
ISO ?= build/minik.iso
FRAMEBUFFER ?=
ifneq ($(FRAMEBUFFER),)
ifneq ($(words $(FRAMEBUFFER)),1)
$(error FRAMEBUFFER must be empty, 1280x800 or 2560x1600)
endif
ifeq ($(filter 1280x800 2560x1600,$(FRAMEBUFFER)),)
$(error FRAMEBUFFER must be empty, 1280x800 or 2560x1600)
endif
endif
USER_FLAGS := -C link-arg=-Tuser/linker.ld -C relocation-model=static -C code-model=small -C no-redzone=yes
KERNEL_FLAGS := -C link-arg=-Tkernel/linker.ld -C relocation-model=static -C code-model=kernel -C no-redzone=yes
KERNEL_FEATURES ?=
DOCKER := docker run --rm --network none -e CPUS=$(CPUS) -v "$(CURDIR):/work" $(IMAGE)
QEMU = qemu-system-x86_64 -machine pc -cpu qemu64,+nx,+rdrand -rtc base=utc -m 128M -smp $(CPUS) \
	-display none -chardev stdio,id=console,signal=off,mux=on \
	-serial chardev:console -monitor none -no-reboot \
	-netdev user,id=net0 -device rtl8139,netdev=net0 \
	$(USB_DEVICES) \
	-device isa-debug-exit,iobase=0xf4,iosize=0x04 -cdrom $(ISO)

.PHONY: help docker-image build run test fmt image boot check python check-python disk-image optional-apps check-app-rules
help:
	@printf 'make run-macos   Run locally imported macOS commands\nmake check-darwin-originals  Verify original macOS binaries in private disks\n'
	@printf 'make darwin      Build a separate ISO and prepare the Darwin MVP disk\nmake run-darwin  Boot the Darwin MVP with Mach-O examples installed\n'
	@printf 'make build  Build the bootable ISO in Docker\nmake run    Boot Minik (Ctrl-a x exits QEMU)\nmake test   Run OS, network, Python, HTTP and TUI guest checks\nmake fmt    Format Rust sources using Docker\nCPUS=1|2|4  Select CPUs for run/test (default 2; 128 MiB)\n'
	@printf 'USB=1       Add emulated xHCI/keyboard/mouse for boot-time enumeration\n'

docker-image:
	docker build -t $(IMAGE) .

build: docker-image
	$(DOCKER) make image

run: docker-image
	docker run --rm --network $(DOCKER_NETWORK) -e CPUS=$(CPUS) -e USB=$(USB) -it -v "$(CURDIR):/work" $(IMAGE) make boot

test: docker-image
	$(DOCKER) make check

fmt: docker-image
	$(DOCKER) cargo fmt --all

image:
	@if [ -n "$(findstring irq-test,$(KERNEL_FEATURES))$(findstring irq-read-test,$(KERNEL_FEATURES))" ]; then \
		test "$(abspath $(ISO))" != "$(abspath build/minik.iso)" && \
		test "$(abspath $(ISO_ROOT))" != "$(abspath build/iso)" || \
		{ echo "IRQ test harness requires a separate ISO and ISO_ROOT" >&2; exit 1; }; fi
	@if [ -n "$(findstring uncached,$(KERNEL_FEATURES))" ]; then \
		test "$(abspath $(ISO))" != "$(abspath build/minik.iso)" && \
		test "$(abspath $(ISO_ROOT))" != "$(abspath build/iso)" || \
		{ echo "Uncached benchmarks require a separate ISO and ISO_ROOT" >&2; exit 1; }; fi
	@if [ -n "$(findstring guard-fault,$(KERNEL_FEATURES))" ]; then \
		test "$(abspath $(ISO))" != "$(abspath build/minik.iso)" && \
		test "$(abspath $(ISO_ROOT))" != "$(abspath build/iso)" || \
		{ echo "Guard fault harness requires a separate ISO and ISO_ROOT" >&2; exit 1; }; fi
	@if [ -n "$(MINIK_FS_CRASH_PHASE)" ]; then \
		test "$(abspath $(ISO))" != "$(abspath build/minik.iso)" && \
		test "$(abspath $(ISO_ROOT))" != "$(abspath build/iso)" || \
		{ echo "Filesystem crash tests require a separate ISO and ISO_ROOT" >&2; exit 1; }; fi
	@if [ -n "$(MINIK_TLS_TEST_CA)" ]; then \
		test "$(ISO)" != build/minik.iso && test "$(ISO_ROOT)" != build/iso || \
		{ echo "Test trust requires a separate ISO and ISO_ROOT" >&2; exit 1; }; fi
	mkdir -p $(ISO_ROOT)/boot/limine
	CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS="$(USER_FLAGS)" cargo build --offline --release --target $(TARGET) -p minik-user --bins
	CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS="$(USER_FLAGS)" cargo build --offline --release --target $(TARGET) -p minik-pkg --features native --bin pkg
	$(MAKE) python
	python3 tools/stage_user.py "$(OUT)" "$(EMBEDDED_USER_DIR)" --objcopy "$(OBJCOPY)"
	MINIK_USER_DIR="$(abspath $(EMBEDDED_USER_DIR))" CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS="$(KERNEL_FLAGS)" cargo build --offline --release --target $(TARGET) -p minik-kernel --features "$(KERNEL_FEATURES)"
	cp $(OUT)/minik-kernel $(ISO_ROOT)/boot/minik
	cp boot/limine.conf $(ISO_ROOT)/boot/limine/limine.conf
	@if [ -n "$(FRAMEBUFFER)" ]; then \
		printf '    resolution: %sx32\n' "$(FRAMEBUFFER)" >> $(ISO_ROOT)/boot/limine/limine.conf; \
	fi
	@if [ "$(FRAMEBUFFER)" = 2560x1600 ]; then \
		printf '\n/Minik CPU fallback 1280x800\n    protocol: limine\n    path: boot():/boot/minik\n    kaslr: no\n    resolution: 1280x800x32\n' >> $(ISO_ROOT)/boot/limine/limine.conf; \
	fi
	cp user/micropython/LICENSE $(ISO_ROOT)/MICROPYTHON-LICENSE.txt
	cp /opt/mbedtls/LICENSE $(ISO_ROOT)/MBEDTLS-LICENSE.txt
	cp /opt/certifi/LICENSE $(ISO_ROOT)/MOZILLA-ROOTS-LICENSE.txt
	cp user/tls/NOTICE $(ISO_ROOT)/TLS-NOTICE.txt
	cp /opt/libssh2/COPYING $(ISO_ROOT)/LIBSSH2-LICENSE.txt
	cp user/ssh/NOTICE $(ISO_ROOT)/SSH-NOTICE.txt
	cp $(ISO_ROOT)/MBEDTLS-LICENSE.txt $(ISO_ROOT)/MOZILLA-ROOTS-LICENSE.txt $(ISO_ROOT)/TLS-NOTICE.txt $(OUT)/
	cp $(ISO_ROOT)/LIBSSH2-LICENSE.txt $(ISO_ROOT)/SSH-NOTICE.txt $(OUT)/
	cp /opt/limine/limine-bios.sys /opt/limine/limine-bios-cd.bin /opt/limine/limine-uefi-cd.bin $(ISO_ROOT)/boot/limine/
	xorriso -as mkisofs -quiet -b boot/limine/limine-bios-cd.bin \
		-no-emul-boot -boot-load-size 4 -boot-info-table \
		--efi-boot boot/limine/limine-uefi-cd.bin -efi-boot-part \
		--efi-boot-image --protective-msdos-label $(ISO_ROOT) -o $(ISO)
	/opt/limine/limine bios-install $(ISO)

disk-image:
	mkdir -p build
	python3 tools/disk-image.py --if-missing $(DISK)

# Optional executables are not kernel resources. Keep debug originals here;
# the package publisher stages and strips separate distribution copies.
optional-apps: pdf-preview
	CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS="$(USER_FLAGS)" cargo build --offline --release --target $(TARGET) -p minik-apps --bins

.PHONY: pdf-preview
pdf-preview:
	CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS='$(USER_FLAGS) --cfg poly1305_backend="soft"' \
		cargo build --locked --offline --release --target $(TARGET) -p minik-preview --bin preview \
		--config 'profile.release.package."*".opt-level="z"' \
		--config 'profile.release.package.minik-preview.opt-level="z"' \
		--config 'profile.release.package.pdf-toolkit-core.opt-level="z"' \
		--config 'profile.release.package.pdf-toolkit-text.opt-level="z"' \
		--config 'profile.release.package.pdf-toolkit-render.opt-level="z"'

check-app-rules:
	cargo test --offline -p minik-apps --lib

boot: image disk-image
	@$(QEMU) -drive if=none,id=data,format=raw,file=$(DISK),cache=writeback \
		-device virtio-blk-pci,drive=data,disable-modern=on; result=$$?; test $$result -eq 0 -o $$result -eq 33

check: image optional-apps
	python3 tools/test-stage-user.py
	python3 tools/test-groups.py
	python3 tools/test-scheduler.py
	python3 tools/test-filetools.py
	python3 tools/smoke.py
	python3 tools/network.py
	EMBEDDED_USER_DIR="$(EMBEDDED_USER_DIR)" python3 tools/network-cli.py --iso "$(ISO)" --cpus $(CPUS)
	python3 tools/dhcp.py
	python3 tools/servers.py
	python3 tools/python-smoke.py
	EMBEDDED_USER_DIR="$(EMBEDDED_USER_DIR)" python3 tools/commands.py
	EMBEDDED_USER_DIR="$(EMBEDDED_USER_DIR)" python3 tools/games.py
	python3 tools/io.py
	python3 tools/shell.py
	python3 tools/shell-cwd.py
	python3 tools/shell-jobs.py
	python3 tools/test-shell-terminal.py
	python3 tools/shell-terminal.py
	python3 tools/shell-terminal-published.py
	python3 tools/runtime.py --cpus $(CPUS)
	python3 tools/memory.py
	python3 tools/runtime.py --disk --cpus $(CPUS)
	python3 tools/filetools.py
	python3 tools/io-progress.py --cpus $(CPUS)
	python3 tools/io-disk-progress.py --cpus $(CPUS)
	python3 tools/device-irqs.py --cpus $(CPUS)
	python3 tools/threads.py
	python3 tools/scheduling.py --cpus $(CPUS) --disk
	python3 tools/smp.py
	python3 tools/fpu.py
	python3 tools/tls.py
	python3 tools/storage.py
	python3 tools/filesystem.py
	python3 tools/cache.py --cpus $(CPUS) --iso "$(ISO)"
	python3 tools/test-filesystem-build.py
	python3 tools/test-minikfs5.py
	python3 tools/groups.py
	python3 tools/jails.py --cpus $(CPUS)
	python3 tools/disk-exec.py
	$(MAKE) check-macho
	$(MAKE) check-linux
	$(MAKE) check-c
	cargo test --offline -p minik-json -p minik-pkg
	cargo test --offline -p minik-apps --lib
	python3 tools/pkg-publisher-test.py
	python3 tools/pkg-lifecycle.py
	python3 tools/optional-apps.py --install-packages --apps-dir "$(OUT)"
	python3 tools/optional-apps.py --published-apps

.PHONY: check-filesystem-crash
check-filesystem-crash: image
	python3 tools/test-filesystem-build.py
	python3 tools/filesystem-crash.py

.PHONY: check-device-irqs
check-device-irqs: image
	$(MAKE) image KERNEL_FEATURES=irq-test ISO_ROOT=build/irq-test-iso ISO=build/irq-test.iso
	python3 tools/device-irqs.py --cpus $(CPUS) --spurious-iso build/irq-test.iso --progress

.PHONY: check-usb
check-usb: image
	rustc --edition 2021 --test kernel/src/usb_descriptor.rs -o /tmp/minik-usb-descriptors
	/tmp/minik-usb-descriptors
	python3 tools/usb.py --iso "$(ISO)" --cpus $(CPUS)

.PHONY: check-irq-read-health
check-irq-read-health:
	$(MAKE) image KERNEL_FEATURES=irq-read-test ISO_ROOT=build/irq-read-health-iso ISO=build/irq-read-health.iso
	python3 tools/irq-read-health.py --iso build/irq-read-health.iso

.PHONY: disk-examples
disk-examples:
	mkdir -p build/disk-examples
	x86_64-linux-gnu-gcc -nostdlib -static -ffreestanding -fno-stack-protector \
		-fno-pie -no-pie -mno-red-zone -mgeneral-regs-only -O2 -Wl,--build-id=none,-T,user/linker.ld \
		user/examples/disk-hello.c -o build/disk-examples/hello-c
	@for program in cat probe control fault; do \
		x86_64-linux-gnu-strip -o build/disk-examples/$$program $(OUT)/$$program || exit; done
	x86_64-linux-gnu-gcc -nostdlib -static -ffreestanding -fno-stack-protector \
		-fno-pie -no-pie -mno-red-zone -mgeneral-regs-only -O2 -DTEST_NX -Wl,--build-id=none,-T,user/linker.ld \
		user/examples/disk-hello.c -o build/disk-examples/nx
	x86_64-linux-gnu-gcc -nostdlib -static -ffreestanding -fno-stack-protector \
		-fno-pie -no-pie -mno-red-zone -mgeneral-regs-only -O2 -DTEST_TEXT -Wl,--build-id=none,-T,user/linker.ld \
		user/examples/disk-hello.c -o build/disk-examples/text

.PHONY: linux-examples check-linux
linux-examples:
	python3 tools/linux-build.py

check-linux: linux-examples
	EMBEDDED_USER_DIR="$(EMBEDDED_USER_DIR)" python3 tools/linux.py --iso "$(ISO)" --cpus $(CPUS)

.PHONY: macho-example check-macho
macho-example:
	python3 tools/macho-build.py

check-macho: macho-example
	python3 tools/macho.py

.PHONY: darwin run-darwin darwin-image darwin-console
darwin: docker-image
	docker run --rm --network $(DOCKER_NETWORK) -e CPUS=$(CPUS) -v "$(CURDIR):/work" $(IMAGE) \
		sh -c 'cargo fetch --locked && make darwin-image'

run-darwin: darwin
	docker run --rm --network none -e CPUS=$(CPUS) -it -v "$(CURDIR):/work" $(IMAGE) make darwin-console

darwin-image:
	CARGO_TARGET_DIR=target/darwin $(MAKE) image OUT=target/darwin/$(TARGET)/release \
		MICROPYTHON_BUILD=$(CURDIR)/build/darwin/micropython-port \
		ISO_ROOT=build/darwin/iso ISO=build/darwin/minik.iso
	python3 tools/macho-build.py --output build/darwin/apps
	python3 tools/darwin.py

darwin-console: ISO := build/darwin/minik.iso
darwin-console: DISK := build/darwin/minik-data.img
darwin-console:
	@$(QEMU) -drive if=none,id=data,format=raw,file=$(DISK),cache=writeback \
		-device virtio-blk-pci,drive=data,disable-modern=on; result=$$?; test $$result -eq 0 -o $$result -eq 33

.PHONY: check-darwin-originals check-darwin-compat darwin-originals run-macos macos-console
check-darwin-originals: darwin
	IMAGE=$(IMAGE) python3 tools/darwin-originals.py

darwin-originals: darwin
	IMAGE=$(IMAGE) python3 tools/darwin-compat.py --prepare

check-darwin-compat: darwin
	IMAGE=$(IMAGE) python3 tools/darwin-originals.py
	IMAGE=$(IMAGE) python3 tools/darwin-compat.py

run-macos: darwin-originals
	docker run --rm --network none -e CPUS=$(CPUS) -it -v "$(CURDIR):/work" $(IMAGE) make macos-console

macos-console: ISO := build/darwin/minik.iso
macos-console: DISK := build/darwin/macos-data.img
macos-console:
	@$(QEMU) -drive if=none,id=data,format=raw,file=$(DISK),cache=writeback \
		-device virtio-blk-pci,drive=data,disable-modern=on; result=$$?; test $$result -eq 0 -o $$result -eq 33

# Static C programs remain disk-only, outside the embedded RAMFS manifest.
.PHONY: c-library c-program c-examples check-c
c-library: build/c/crt0.o build/c/libminikc.a

build/c/crt0.o: user/c/crt0.S
	mkdir -p build/c
	$(MINIK_CC) $(MINIK_CFLAGS) -c $< -o $@

build/c/crt0-legacy.o: user/c/crt0.S
	mkdir -p build/c
	$(MINIK_CC) $(MINIK_CFLAGS) -Dminik_c_start=minik_c_start_legacy -c $< -o $@

C_RUNTIME := libc memory strings ctype stdio format convert environment time paths getopt math locale
MUSL_MATH := user/c/upstream/musl-math
MUSL_MATH_NAMES := pow pow_data exp_data __math_oflow __math_uflow __math_invalid __math_xflow \
	sin cos atan atan2 __sin __cos __rem_pio2 __rem_pio2_large
MUSL_MATH_OBJECTS := $(addprefix build/c/musl-math/,$(addsuffix .o,$(MUSL_MATH_NAMES)))
C_OBJECTS := $(addprefix build/c/,$(addsuffix .o,$(C_RUNTIME))) $(MUSL_MATH_OBJECTS)

# GCC cannot prove the pinned reducer's positive-term-count invariant.
build/c/musl-math/__rem_pio2_large.o: MINIK_CFLAGS += -Wno-maybe-uninitialized

build/c/musl-math/%.o: $(MUSL_MATH)/%.c $(wildcard $(MUSL_MATH)/*.h) user/c/include/math.h
	mkdir -p $(dir $@)
	$(MINIK_CC) $(MINIK_CFLAGS) -Wno-parentheses -I$(MUSL_MATH) -Dpow=minik_math_pow -c $< -o $@

build/c/format.o: user/c/format-fp.inc

build/c/%.o: user/c/%.c $(wildcard user/c/include/*.h user/c/include/sys/*.h)
	mkdir -p build/c
	$(MINIK_CC) $(MINIK_CFLAGS) -c $< -o $@

build/c/libminikc.a: $(C_OBJECTS)
	$(MINIK_AR) rcs $@ $^

build/c/libc-legacy.o: user/c/libc.c $(wildcard user/c/include/*.h user/c/include/sys/*.h)
	mkdir -p build/c
	$(MINIK_CC) $(MINIK_CFLAGS) -DMINIK_LEGACY_OPEN -c $< -o $@

build/c/libminikc-legacy.a: build/c/libc-legacy.o $(filter-out build/c/libc.o,$(C_OBJECTS))
	$(MINIK_AR) rcs $@ $^

C_STARTUP ?= build/c/crt0.o
C_LIBRARY ?= $(if $(filter build/c/crt0-legacy.o,$(C_STARTUP)),build/c/libminikc-legacy.a,build/c/libminikc.a)
c-program: c-library $(C_STARTUP) $(C_LIBRARY)
	@test -n "$(C_SOURCE)" -a -n "$(C_OUTPUT)" || \
		{ echo "Set C_SOURCE and C_OUTPUT for c-program" >&2; exit 1; }
	$(MINIK_CC) $(MINIK_CFLAGS) $(CFLAGS) $(MINIK_LDFLAGS) "$(C_STARTUP)" \
		"$(C_SOURCE)" "$(C_LIBRARY)" -o "$(C_OUTPUT)"

c-examples: c-library
	$(MAKE) c-program C_STARTUP=build/c/crt0-legacy.o C_SOURCE=user/c/examples/check.c C_OUTPUT=build/c/check
	$(MAKE) c-program C_STARTUP=build/c/crt0-legacy.o C_SOURCE=user/c/examples/copy.c C_OUTPUT=build/c/copy

check-c: c-examples
	python3 tools/c-compat.py --cpus $(CPUS)

.PHONY: c-numeric check-fpu
c-numeric: c-library
	$(MAKE) c-program C_SOURCE=user/c/examples/numeric.c C_OUTPUT=build/c/numeric \
		MINIK_CFLAGS="$(filter-out -mgeneral-regs-only,$(MINIK_CFLAGS))" \
		CFLAGS="-msse2 -mfpmath=sse"

check-fpu: c-numeric
	python3 tools/fpu.py --disk --cpus 1 2 4

SBASE := user/c/upstream/sbase
SBASE_UTF := $(wildcard $(SBASE)/libutf/*.c)
SBASE_UTIL := $(wildcard $(SBASE)/libutil/*.c)
SBASE_OBJECTS := $(patsubst $(SBASE)/%.c,build/c/sbase/%.o,$(SBASE_UTF) $(SBASE_UTIL))

.PHONY: c-tools
c-tools: build/c/c-wc build/c/c-sort

.PHONY: c-foundation check-c-foundation
c-foundation: c-tools
	$(MAKE) c-program C_SOURCE=user/c/examples/foundation.c C_OUTPUT=build/c/foundation
check-c-foundation: c-foundation
	python3 tools/c-foundation.py --cpus $(CPUS)

build/c/sbase/%.o: $(SBASE)/%.c $(wildcard $(SBASE)/*.h) $(wildcard user/c/include/*.h)
	mkdir -p $(dir $@)
	$(MINIK_CC) $(MINIK_CFLAGS) -Wno-error=sign-compare -c $< -o $@

build/c/libsbase.a: $(SBASE_OBJECTS)
	$(MINIK_AR) rcs $@ $^

build/c/c-%: $(SBASE)/%.c build/c/libsbase.a c-library
	$(MINIK_CC) $(MINIK_CFLAGS) -Wno-error=sign-compare $(MINIK_LDFLAGS) \
		build/c/crt0.o $< build/c/libsbase.a build/c/libminikc.a -o $@

python:
	$(MAKE) -C user/micropython BUILD=$(MICROPYTHON_BUILD) OUTPUT=$(CURDIR)/$(OUT)/python

check-python: image
	python3 tools/python-smoke.py

include user/editors/editor.mk
include user/editors/vim.mk
include user/basic-tools/basic.mk
include user/text-tools/text-tools.mk
include user/tmux/tmux.mk
