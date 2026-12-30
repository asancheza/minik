LIBSSH2 ?= /opt/libssh2
MBEDTLS ?= /opt/mbedtls
OUT ?= ../../target/ssh-backend
CC = x86_64-linux-gnu-gcc
AR = x86_64-linux-gnu-ar
NM = x86_64-linux-gnu-nm
OBJCOPY = x86_64-linux-gnu-objcopy
FLAGS = -std=c99 -Os -Wall -Wextra -ffreestanding -fno-builtin \
	-fno-stack-protector -fno-pie -mno-red-zone -mgeneral-regs-only \
	-ffunction-sections -fdata-sections -D_DEFAULT_SOURCE -DHAVE_CONFIG_H -DNDEBUG \
	-include port.h -Iinclude -I. -I$(LIBSSH2)/include -I$(LIBSSH2)/src \
	-I$(MBEDTLS)/include -I$(MBEDTLS)/library \
	-DMBEDTLS_CONFIG_FILE='"ssh_crypto_config.h"'
CRYPTO = aes asn1parse asn1write bignum bignum_core bignum_mod bignum_mod_raw \
	cipher cipher_wrap constant_time ctr_drbg ecdh ecdsa ecp ecp_curves entropy error \
	md memory_buffer_alloc oid pk pk_ecc pk_wrap pkparse pkwrite platform \
	platform_util rsa rsa_alt_helpers sha1 sha256 sha512
SSH = bcrypt_pbkdf chacha cipher-chachapoly poly1305 channel comp crypt crypto global hostkey keepalive kex mac misc packet \
	pem session transport userauth userauth_kbd_packet
OBJECTS = $(addprefix $(OUT)/crypto/,$(addsuffix .o,$(CRYPTO))) \
	$(addprefix $(OUT)/ssh/,$(addsuffix .o,$(SSH))) $(OUT)/bridge.o $(OUT)/port.o $(OUT)/no-files.o

.PHONY: all
all: $(OUT)/libminik_ssh.a

$(OBJECTS): Makefile include/ctype.h

$(OUT)/crypto/%.o: $(MBEDTLS)/library/%.c ssh_crypto_config.h port.h
	@mkdir -p $(@D)
	$(CC) $(FLAGS) -c $< -o $@

$(OUT)/ssh/%.o: $(LIBSSH2)/src/%.c libssh2_config.h port.h
	@mkdir -p $(@D)
	$(CC) $(FLAGS) -c $< -o $@

# Libssh2's Mbed TLS backend allocates some context objects with LIBSSH2_ALLOC
# and frees them with mbedtls_free. Keep those top-level allocations in the
# same domain; Mbed TLS's own internal allocations still use its native arena.
$(OUT)/ssh/crypto.o: $(LIBSSH2)/src/crypto.c libssh2_config.h port.h Makefile
	@mkdir -p $(@D)
	$(CC) $(FLAGS) -c $< -o $@
	$(OBJCOPY) --redefine-sym mbedtls_calloc=minik_ssh_calloc \
		--redefine-sym mbedtls_free=minik_ssh_free $@

$(OUT)/%.o: %.c port.h libssh2_config.h ssh_crypto_config.h
	@mkdir -p $(@D)
	$(CC) $(FLAGS) -c $< -o $@

# Isolate all upstream symbols from the existing, differently configured TLS
# instance. Rename definitions AND references, but leave Minik callbacks intact.
$(OUT)/libminik_ssh.a: $(OBJECTS)
	$(NM) -g --defined-only $(OBJECTS) | awk '$$2 ~ /^[A-Z]$$/ && $$3 ~ /^(_?libssh2_|mbedtls_)/ { print $$3, "minik_ssh_private_" $$3 }' | sort -u > $(OUT)/symbols
	@mkdir -p $(OUT)/private
	@set -e; i=0; for obj in $(OBJECTS); do \
		$(OBJCOPY) --redefine-syms=$(OUT)/symbols $$obj $(OUT)/private/$$i.o; i=$$((i+1)); done
	rm -f $@
	$(AR) rcs $@ $(OUT)/private/*.o
