/* SPDX-License-Identifier: MIT */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <ctype.h>
#include <unistd.h>
#include <fcntl.h>
#include <errno.h>
#include <sys/stat.h>
#include <time.h>
#include <math.h>
#include "minik-dirent.h"
/* Upstream stores these types even when signals and channels are disabled. */
typedef int sig_atomic_t;
struct timeval { long tv_sec; long tv_usec; };
#define MAXPATHL 256
#define USE_UNIXFILENAME
#define BASENAMELEN 250
#define CMDBUFFSIZE 1024
#define DEFAULT_TERM ((char_u *)"ansi")
#define DFLT_MAXMEM 128
#define DFLT_MAXMEMTOT 128
#define SYS_VIMRC_FILE "/etc/vimrc"
#define USR_VIMRC_FILE "$HOME/.vimrc"
#define USR_EXRC_FILE "$HOME/.exrc"
#define EXRC_FILE ".exrc"
#define VIMRC_FILE ".vimrc"
#define VIM_DEFAULTS_FILE "$VIMRUNTIME/defaults.vim"
#define EVIM_FILE "$VIMRUNTIME/evim.vim"
#define DFLT_HELPFILE "$VIMRUNTIME/doc/help.txt"
#define DFLT_RUNTIMEPATH "$VIMRUNTIME"
#define CLEAN_RUNTIMEPATH "$VIMRUNTIME"
#define DFLT_BDIR "."
#define DFLT_DIR "."
#define DFLT_VDIR "."
#define DFLT_ERRORFILE "errors.err"
#define TEMPDIRNAMES "/tmp", "."
#define TEMPNAMELEN 256
#define mch_memmove(to, from, len) memmove(to, from, len)
#define mch_getenv(name) ((char_u *)getenv((char *)name))
#define mch_setenv(name, value, overwrite) setenv(name, value, overwrite)
#define mch_rename(from, to) rename(from, to)
#define mch_remove(name) unlink((char *)name)
#define mch_rmdir(name) rmdir((char *)name)
#define mch_chdir(name) chdir(name)
#define vim_mkdir(name, mode) mkdir((char *)name, mode)
#define strcoll(a, b) strcmp(a, b)
