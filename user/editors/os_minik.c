/* SPDX-License-Identifier: MIT */
#include "vim.h"
#include "platform.h"
#include <minik.h>

static int pending = -1;
static int terminal_active;
static int known_rows, known_cols;

static void terminal_failure(const char *operation) {
    int error = errno;
    editor_terminal_leave();
    fprintf(stderr, "Vim: Minik %s: %s\n", operation, strerror(error));
    _exit(1);
}
void mch_write(char_u *text, int length) {
    if (length > 0 && editor_write_all(1, text, (size_t)length) < 0)
        terminal_failure("terminal write");
}
int mch_inchar(char_u *buffer, int maximum, long timeout, int change UNUSED) {
    int count = 0;
    if (maximum <= 0) return 0;
    if (pending >= 0) { buffer[count++] = pending; pending = -1; }
    while (count < maximum) {
        unsigned char byte;
        int result = editor_terminal_read(&byte, count ? 0 :
                                          timeout > 60000 ? 60000 : (int)timeout);
        if (result < 0) terminal_failure("terminal read");
        if (!result) break;
        buffer[count++] = byte;
    }
    return count;
}
int mch_char_avail(void) {
    if (pending >= 0) return TRUE;
    unsigned char byte;
    int result = editor_terminal_read(&byte, 0);
    if (result < 0) terminal_failure("terminal poll");
    if (result) pending = byte;
    return result > 0;
}
void mch_breakcheck(int force UNUSED) {
    if (terminal_active && mch_char_avail() && pending == 3) {
        pending = -1;
        got_int = TRUE;
    }
}
void mch_delay(long milliseconds, int flags UNUSED) {
    if (milliseconds < 0 || milliseconds > 60000 ||
        editor_terminal_delay((int)milliseconds) < 0)
        terminal_failure("delay");
}
void mch_early_init(void) {
    /* The native startup already supplies argv, environment and stdio. */
}
int mch_check_win(int argc UNUSED, char **argv UNUSED) { return isatty(1); }
int mch_input_isatty(void) { return isatty(0); }
void mch_init(void) {
    if (editor_terminal_enter() < 0) terminal_failure("raw mode");
    terminal_active = 1;
    if (editor_terminal_size(&known_rows, &known_cols) < 0)
        terminal_failure("ANSI DSR size");
    Rows = known_rows;
    Columns = known_cols;
}
void mch_settmode(tmode_T mode) {
    if (mode == TMODE_RAW || mode == TMODE_SLEEP) {
        if (editor_terminal_enter() < 0) terminal_failure("raw mode");
        terminal_active = 1;
    } else if (mode == TMODE_COOK) {
        if (editor_terminal_leave() < 0) terminal_failure("restore mode");
        terminal_active = 0;
    }
}
void mch_exit(int status) {
    if (editor_terminal_leave() < 0) {
        fprintf(stderr, "Vim: cannot restore Minik terminal: %s\n", strerror(errno));
        status = 1;
    }
    _exit(status);
}
int mch_get_shellsize(void) {
    if (!terminal_active || !known_rows) { errno = ENOTTY; return FAIL; }
    Rows = known_rows;
    Columns = known_cols;
    return OK;
}
void mch_set_shellsize(void) {
    emsg("Minik: changing the external terminal size is unavailable");
}
void mch_new_shellsize(void) {
    if (editor_terminal_size(&known_rows, &known_cols) < 0)
        terminal_failure("ANSI DSR resize");
    Rows = known_rows;
    Columns = known_cols;
}
void mch_suspend(void) { emsg("Minik: process suspension is unavailable"); }
int mch_call_shell(char_u *command UNUSED, int options UNUSED) {
    errno = ENOTSUP;
    emsg("Minik: Vim shell commands and filters are unavailable");
    return -1;
}
void mch_setmouse(int on) {
    if (on) emsg("Minik: Vim mouse input is unavailable");
}
int mch_can_restore_title(void) { return FALSE; }
int mch_can_restore_icon(void) { return FALSE; }
void mch_settitle(char_u *title, char_u *icon) {
    if (title || icon) emsg("Minik: title/icon changes are unavailable");
}
void mch_restore_title(int which UNUSED) {
    /* Never claimed ownership: both capability predicates return FALSE. */
}
long mch_get_pid(void) { return getpid(); }
int mch_get_user_name(char_u *name UNUSED, int length UNUSED) {
    errno = ENOTSUP;
    return FAIL;
}
int mch_dirname(char_u *path, int size) {
    return size > 0 && getcwd((char *)path, (size_t)size) ? OK : FAIL;
}
int mch_isFullName(char_u *path) { return path[0] == '/'; }
int mch_FullName(char_u *name, char_u *output, int size, int force UNUSED) {
    char combined[MAXPATHL];
    if (size <= 1) { errno = ENAMETOOLONG; return FAIL; }
    if (mch_isFullName(name)) {
        if (strlen((char *)name) >= sizeof(combined)) {
            errno = ENAMETOOLONG; return FAIL;
        }
        strcpy(combined, (char *)name);
    } else {
        if (!getcwd(combined, sizeof(combined))) return FAIL;
        size_t length = strlen(combined);
        if (length + strlen((char *)name) + 2 > sizeof(combined)) {
            errno = ENAMETOOLONG; return FAIL;
        }
        if (length > 1) strcat(combined, "/");
        strcat(combined, (char *)name);
    }
    /* Minik has no symlinks; canonicalize actual slash/dot path components. */
    size_t used = 1;
    output[0] = '/';
    char *part = combined;
    while (*part) {
        while (*part == '/') ++part;
        char *end = part;
        while (*end && *end != '/') ++end;
        size_t length = (size_t)(end - part);
        if (length == 1 && part[0] == '.') {
        } else if (length == 2 && part[0] == '.' && part[1] == '.') {
            if (used > 1) {
                --used;
                while (used > 1 && output[used - 1] != '/') --used;
            }
        } else if (length) {
            if (used > 1 && output[used - 1] != '/') {
                if (used >= (size_t)size) { errno = ENAMETOOLONG; return FAIL; }
                output[used++] = '/';
            }
            if (used + length >= (size_t)size) { errno = ENAMETOOLONG; return FAIL; }
            memcpy(output + used, part, length);
            used += length;
        }
        part = end;
    }
    if (used > 1 && output[used - 1] == '/') --used;
    if (size <= 0 || used >= (size_t)size) { errno = ENAMETOOLONG; return FAIL; }
    output[used] = 0;
    return OK;
}
long mch_getperm(char_u *path) {
    struct stat st;
    return stat((char *)path, &st) < 0 ? -1 : (long)(st.st_mode & 0777);
}
int mch_setperm(char_u *path, long mode) {
    struct stat st;
    if (stat((char *)path, &st) < 0) {
        emsg(strerror(errno));
        return FAIL;
    }
    if ((st.st_mode & 0777) == (mode_t)mode) return OK;
    if (chmod((char *)path, (mode_t)mode) < 0) {
        emsg(strerror(errno));
        return FAIL;
    }
    return OK;
}
int mch_isdir(char_u *path) {
    struct stat st;
    return stat((char *)path, &st) == 0 && S_ISDIR(st.st_mode);
}
int mch_nodetype(char_u *path) {
    struct stat st;
    if (stat((char *)path, &st) < 0) return NODE_NORMAL; /* May be a new file. */
    return S_ISREG(st.st_mode) || S_ISDIR(st.st_mode) ? NODE_NORMAL : NODE_OTHER;
}
int mch_can_exe(char_u *name, char_u **path, int use_path UNUSED) {
    struct stat st;
    if (path) *path = NULL;
    return stat((char *)name, &st) == 0 && S_ISREG(st.st_mode) && (st.st_mode & 0111);
}
void mch_hide(char_u *name UNUSED) {
    emsg("Minik: hidden-file attributes are unavailable");
}
int mch_has_exp_wildcard(char_u *text) {
    return strpbrk((char *)text, "*?[") != NULL;
}
int mch_has_wildcard(char_u *text) {
    return strpbrk((char *)text, "*?[~$`") != NULL;
}
int mch_expandpath(garray_T *array, char_u *path, int flags) {
    return unix_expandpath(array, path, 0, flags, FALSE);
}
