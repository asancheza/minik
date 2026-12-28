# Disk-only text tools; usable without editing the root Makefile:
# make -f Makefile -f user/text-tools/text-tools.mk c-text-tools
.PHONY: c-text-tools check-text-tools-host
c-text-tools: c-library
	MINIK_CC="$(MINIK_CC)" python3 user/text-tools/build.py
	python3 user/text-tools/verify.py

check-text-tools-host:
	python3 user/text-tools/build.py --host
	python3 user/text-tools/test.py
