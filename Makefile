.DEFAULT_GOAL := help
IMAGE := minik-dev
DOCKER_NETWORK ?= bridge
TARGET := x86_64-unknown-none
OUT := target/$(TARGET)/release
USER_FLAGS := -C link-arg=-Tuser/linker.ld -C relocation-model=static -C code-model=small -C no-redzone=yes
KERNEL_FLAGS := -C link-arg=-Tkernel/linker.ld -C relocation-model=static -C code-model=kernel -C no-redzone=yes
DOCKER := docker run --rm --network none -v "$(CURDIR):/work" $(IMAGE)
QEMU := qemu-system-x86_64 -machine pc -cpu qemu64,+nx -m 128M -smp 1 \
	-display none -chardev stdio,id=console,signal=off,mux=on \
	-serial chardev:console -monitor none -no-reboot \
	-netdev user,id=net0 -device rtl8139,netdev=net0 \
	-device isa-debug-exit,iobase=0xf4,iosize=0x04 -cdrom build/minik.iso

.PHONY: help docker-image build run test fmt image boot check python check-python
help:
	@printf 'make build  Build the bootable ISO in Docker\nmake run    Boot Minik (Ctrl-a x exits QEMU)\nmake test   Run OS, network, Python, HTTP and TUI guest checks\nmake fmt    Format Rust sources using Docker\n'

docker-image:
	docker build -t $(IMAGE) .

build: docker-image
	$(DOCKER) make image

run: docker-image
	docker run --rm --network $(DOCKER_NETWORK) -it -v "$(CURDIR):/work" $(IMAGE) make boot

test: docker-image
	$(DOCKER) make check

fmt: docker-image
	$(DOCKER) cargo fmt --all

image:
	mkdir -p build/iso/boot/limine
	CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS="$(USER_FLAGS)" cargo build --offline --release --target $(TARGET) -p minik-user --bins
	$(MAKE) python
	MINIK_USER_DIR="$(CURDIR)/$(OUT)" CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS="$(KERNEL_FLAGS)" cargo build --offline --release --target $(TARGET) -p minik-kernel
	cp $(OUT)/minik-kernel build/iso/boot/minik
	cp boot/limine.conf build/iso/boot/limine/limine.conf
	cp user/micropython/LICENSE build/iso/MICROPYTHON-LICENSE.txt
	cp /opt/limine/limine-bios.sys /opt/limine/limine-bios-cd.bin /opt/limine/limine-uefi-cd.bin build/iso/boot/limine/
	xorriso -as mkisofs -quiet -b boot/limine/limine-bios-cd.bin \
		-no-emul-boot -boot-load-size 4 -boot-info-table \
		--efi-boot boot/limine/limine-uefi-cd.bin -efi-boot-part \
		--efi-boot-image --protective-msdos-label build/iso -o build/minik.iso
	/opt/limine/limine bios-install build/minik.iso

boot: image
	@$(QEMU); result=$$?; test $$result -eq 0 -o $$result -eq 33

check: image
	python3 tools/smoke.py
	python3 tools/network.py
	python3 tools/python-smoke.py
	python3 tools/commands.py
	python3 tools/io.py

python:
	$(MAKE) -C user/micropython BUILD=$(CURDIR)/build/micropython-port OUTPUT=$(CURDIR)/$(OUT)/python

check-python: image
	python3 tools/python-smoke.py
