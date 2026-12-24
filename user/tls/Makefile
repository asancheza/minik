MBEDTLS ?= /opt/mbedtls
OUT ?= ../../build/tls
CC = x86_64-linux-gnu-gcc
AR = x86_64-linux-gnu-ar
FLAGS = -std=c99 -Os -Wall -Wextra -Werror -ffreestanding -fno-builtin \
	-fno-stack-protector -fno-pie -mno-red-zone -mgeneral-regs-only \
	-ffunction-sections -fdata-sections -I. -I$(OUT) -I$(MBEDTLS)/include \
	-I$(MBEDTLS)/library -DMBEDTLS_CONFIG_FILE='"config.h"' -D_DEFAULT_SOURCE
SOURCES = aes asn1parse asn1write bignum bignum_core bignum_mod bignum_mod_raw \
	cipher cipher_wrap constant_time ctr_drbg ecdh ecdsa ecp ecp_curves \
	gcm md memory_buffer_alloc oid pk pk_ecc pk_wrap pkparse platform \
	platform_util rsa rsa_alt_helpers sha1 sha256 sha512 ssl_ciphersuites \
	ssl_client ssl_msg ssl_tls ssl_tls12_client x509 x509_crt
OBJECTS = $(addprefix $(OUT)/,$(addsuffix .o,$(SOURCES))) $(OUT)/bridge.o
ROOT_SOURCE = $(if $(MINIK_TLS_TEST_CA),$(MINIK_TLS_TEST_CA),/opt/certifi/certifi/cacert.pem)

.PHONY: all
all: $(OUT)/libminik_tls.a

$(OUT)/roots.h: roots.py $(ROOT_SOURCE)
	mkdir -p $(OUT)
	python3 roots.py /opt/certifi/certifi/cacert.pem $@

$(OUT)/bridge.o: bridge.c config.h $(OUT)/roots.h
	$(CC) $(FLAGS) -c $< -o $@

$(OUT)/%.o: $(MBEDTLS)/library/%.c config.h
	mkdir -p $(OUT)
	$(CC) $(FLAGS) -c $< -o $@

$(OUT)/libminik_tls.a: $(OBJECTS)
	$(AR) rcs $@ $^
