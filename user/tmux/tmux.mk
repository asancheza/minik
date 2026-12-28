# Genuine upstream sources and dependencies; no embedded or host-server target.
.PHONY: tmux-sources c-tmux tmux-host-version check-tmux-port tmux-private-image check-tmux-startup tmux-terminfo check-tmux-session check-tmux-ncurses check-tmux-attach
tmux-sources:
	python3 user/tmux/prepare.py

c-tmux: tmux-sources c-library
	python3 user/tmux/build.py --native --cc "$(MINIK_CC)"

tmux-host-version: tmux-sources
	python3 user/tmux/build.py --host

tmux-terminfo: tmux-sources
	python3 user/tmux/build.py --terminfo

check-tmux-port: tmux-sources
	python3 user/tmux/test-port.py

check-tmux-ncurses: tmux-terminfo
	python3 user/tmux/test-port.py --ncurses

tmux-private-image:
	$(MAKE) image ISO=build/tmux/minik-tmux.iso ISO_ROOT=build/tmux/iso

check-tmux-startup: c-tmux tmux-private-image
	python3 tools/tmux-startup.py --cpus 2 4

check-tmux-session: c-tmux tmux-private-image tmux-terminfo
	python3 tools/tmux-session.py --cpus 2
	python3 tools/tmux-session.py --cpus 4

check-tmux-attach: c-tmux tmux-private-image tmux-terminfo
	$(MAKE) c-program C_SOURCE=user/tmux/test-tty.c C_OUTPUT=build/tmux/tty-probe CFLAGS=-Iuser/tmux/include
	$(MAKE) c-program C_SOURCE=user/tmux/test-attach.c C_OUTPUT=build/tmux/attach-probe CFLAGS="-Iuser/tmux/include build/tmux/native/native.o build/tmux/native/process.o"
	python3 tools/tmux-session.py --cpus 2 --probe-tty --attach-probe
	python3 tools/tmux-session.py --cpus 4 --probe-tty --attach-probe
