#ifndef MINIK_LIBSSH2_CONFIG_H
#define MINIK_LIBSSH2_CONFIG_H
#define LIBSSH2_MBEDTLS
#define LIBSSH2_NO_MD5
#define LIBSSH2_NO_MD5_PEM
#define LIBSSH2_NO_HMAC_RIPEMD
/* Keep upstream's ssh-rsa wire-key parser for RSA-SHA2 signatures. The bridge
   never offers ssh-rsa/SHA1 as a signature algorithm. */
#define LIBSSH2_NO_AES_CBC
#define LIBSSH2_NO_3DES
#define LIBSSH2_NO_BLOWFISH
#define LIBSSH2_NO_RC4
#define LIBSSH2_NO_CAST
#define LIBSSH2_NO_DEPRECATED
#define HAVE_INTTYPES_H
#define HAVE_SYS_SOCKET_H
#define HAVE_SYS_TIME_H
#define HAVE_SYS_SELECT_H
#define HAVE_GETTIMEOFDAY
#define HAVE_SNPRINTF
#define HAVE_STRTOLL
#define HAVE_STDINT_H
#define SIZEOF_LONG_LONG 8
#define SIZEOF_SIZE_T 8
#define SIZEOF_INT 4
#define SIZEOF_LONG 8
#endif
