#include <stdint.h>
#include <string.h>

#include "py/builtin.h"
#include "py/compile.h"
#include "py/cstack.h"
#include "py/gc.h"
#include "py/mphal.h"
#include "py/objlist.h"
#include "py/reader.h"
#include "py/repl.h"
#include "py/runtime.h"
#include "py/stream.h"
#include "shared/readline/readline.h"
#include "shared/runtime/gchelper.h"

enum {
    SYS_WRITE = 1, SYS_READ_KEY = 2, SYS_EXIT = 3, SYS_YIELD = 6,
    SYS_GET_ARGS = 9, SYS_ALLOC_PAGES = 11,
    SYS_FD_OPEN = 26, SYS_FD_READ = 27, SYS_FD_WRITE = 28,
    SYS_FD_CLOSE = 29, SYS_FD_SEEK = 33,
    FILE_CAPACITY = 4096, MAX_PATH = 128, MAX_ARGS = 256, HEAP_PAGES = 64,
    ERR_NOT_FOUND = 2, ERR_IS_DIR = 6,
};

static long syscall4(long number, uintptr_t a, uintptr_t b, uintptr_t c, uintptr_t d) {
    register uintptr_t r10 __asm__("r10") = d;
    __asm__ volatile ("int $0x80"
        : "+a"(number)
        : "D"(a), "S"(b), "d"(c), "r"(r10)
        : "memory", "cc");
    return number;
}

typedef struct {
    mp_obj_base_t base;
    long fd;
} minik_file_t;

static mp_uint_t stream_result(long result, int *error) {
    if (result < 0) {
        *error = -result;
        return MP_STREAM_ERROR;
    }
    return result;
}

static mp_uint_t file_read(mp_obj_t obj, void *buffer, mp_uint_t size, int *error) {
    minik_file_t *file = MP_OBJ_TO_PTR(obj);
    return stream_result(syscall4(SYS_FD_READ, file->fd, (uintptr_t)buffer, size, 0), error);
}

static mp_uint_t file_write(mp_obj_t obj, const void *buffer, mp_uint_t size, int *error) {
    minik_file_t *file = MP_OBJ_TO_PTR(obj);
    return stream_result(syscall4(SYS_FD_WRITE, file->fd, (uintptr_t)buffer, size, 0), error);
}

static mp_uint_t file_ioctl(mp_obj_t obj, mp_uint_t request, uintptr_t arg, int *error) {
    minik_file_t *file = MP_OBJ_TO_PTR(obj);
    if (request == MP_STREAM_CLOSE) {
        if (file->fd < 0) {
            return 0;
        }
        long result = syscall4(SYS_FD_CLOSE, file->fd, 0, 0, 0);
        if (result >= 0) {
            file->fd = -1;
        }
        return stream_result(result, error);
    }
    if (file->fd < 0) {
        *error = 24;
        return MP_STREAM_ERROR;
    }
    if (request == MP_STREAM_FLUSH) {
        return 0;
    }
    if (request == MP_STREAM_GET_FILENO) {
        return file->fd;
    }
    if (request == MP_STREAM_SEEK) {
        struct mp_stream_seek_t *seek = (void *)arg;
        long result = syscall4(SYS_FD_SEEK, file->fd, seek->offset, seek->whence, 0);
        if (result >= 0) {
            seek->offset = result;
            return 0;
        }
        return stream_result(result, error);
    }
    *error = MP_EINVAL;
    return MP_STREAM_ERROR;
}

static const mp_rom_map_elem_t file_locals[] = {
    { MP_ROM_QSTR(MP_QSTR_read), MP_ROM_PTR(&mp_stream_read_obj) },
    { MP_ROM_QSTR(MP_QSTR_readinto), MP_ROM_PTR(&mp_stream_readinto_obj) },
    { MP_ROM_QSTR(MP_QSTR_readline), MP_ROM_PTR(&mp_stream_unbuffered_readline_obj) },
    { MP_ROM_QSTR(MP_QSTR_readlines), MP_ROM_PTR(&mp_stream_unbuffered_readlines_obj) },
    { MP_ROM_QSTR(MP_QSTR_write), MP_ROM_PTR(&mp_stream_write_obj) },
    { MP_ROM_QSTR(MP_QSTR_close), MP_ROM_PTR(&mp_stream_close_obj) },
    { MP_ROM_QSTR(MP_QSTR___del__), MP_ROM_PTR(&mp_stream_close_obj) },
    { MP_ROM_QSTR(MP_QSTR_flush), MP_ROM_PTR(&mp_stream_flush_obj) },
    { MP_ROM_QSTR(MP_QSTR_seek), MP_ROM_PTR(&mp_stream_seek_obj) },
    { MP_ROM_QSTR(MP_QSTR_tell), MP_ROM_PTR(&mp_stream_tell_obj) },
    { MP_ROM_QSTR(MP_QSTR___enter__), MP_ROM_PTR(&mp_identity_obj) },
    { MP_ROM_QSTR(MP_QSTR___exit__), MP_ROM_PTR(&mp_stream___exit___obj) },
};
static MP_DEFINE_CONST_DICT(file_locals_dict, file_locals);
static const mp_stream_p_t text_protocol = {
    .read = file_read, .write = file_write, .ioctl = file_ioctl, .is_text = 1,
};
static const mp_stream_p_t binary_protocol = {
    .read = file_read, .write = file_write, .ioctl = file_ioctl, .is_text = 0,
};
static MP_DEFINE_CONST_OBJ_TYPE(minik_text_type, MP_QSTR_TextIO, MP_TYPE_FLAG_ITER_IS_STREAM,
    protocol, &text_protocol, locals_dict, &file_locals_dict);
static MP_DEFINE_CONST_OBJ_TYPE(minik_binary_type, MP_QSTR_FileIO, MP_TYPE_FLAG_ITER_IS_STREAM,
    protocol, &binary_protocol, locals_dict, &file_locals_dict);

minik_file_t mp_sys_stdin_obj = { { &minik_text_type }, 0 };
minik_file_t mp_sys_stdout_obj = { { &minik_text_type }, 1 };
minik_file_t mp_sys_stderr_obj = { { &minik_text_type }, 2 };

static mp_obj_t minik_open(size_t n_args, const mp_obj_t *args) {
    size_t path_len;
    const char *path = mp_obj_str_get_data(args[0], &path_len);
    if (strlen(path) != path_len) {
        mp_raise_ValueError(MP_ERROR_TEXT("NUL in path"));
    }
    size_t mode_len = 1;
    const char *mode = n_args == 2 ? mp_obj_str_get_data(args[1], &mode_len) : "r";
    if (!*mode || strlen(mode) != mode_len) {
        mp_raise_ValueError(MP_ERROR_TEXT("invalid file mode"));
    }
    unsigned flags;
    switch (*mode++) {
        case 'r': flags = 1; break;
        case 'w': flags = 2 | 4 | 8; break;
        case 'a': flags = 2 | 4 | 16; break;
        default: mp_raise_ValueError(MP_ERROR_TEXT("use r, w or a with optional + and b/t"));
    }
    bool binary = false, format = false, plus = false;
    for (; *mode; ++mode) {
        if (*mode == '+' && !plus) {
            flags |= 3;
            plus = true;
        } else if ((*mode == 'b' || *mode == 't') && !format) {
            binary = *mode == 'b';
            format = true;
        } else {
            mp_raise_ValueError(MP_ERROR_TEXT("invalid file mode"));
        }
    }
    // Allocate before opening so an allocation failure cannot leak an fd.
    minik_file_t *file = mp_obj_malloc_with_finaliser(minik_file_t,
        binary ? &minik_binary_type : &minik_text_type);
    file->fd = -1;
    long fd = syscall4(SYS_FD_OPEN, (uintptr_t)path, path_len, flags, 0);
    if (fd < 0) {
        mp_raise_OSError(-fd);
    }
    file->fd = fd;
    return MP_OBJ_FROM_PTR(file);
}
MP_DEFINE_CONST_FUN_OBJ_VAR_BETWEEN(mp_builtin_open_obj, 1, 2, minik_open);

// Upstream joins sys.path entries with '/', including entries such as '/'.
// Only redundant separators are normalized; there is no guest cwd or '..'.
static void import_path(const char *source, char path[MAX_PATH + 1]) {
    if (*source != '/') {
        mp_raise_ValueError(MP_ERROR_TEXT("import paths must be absolute"));
    }
    size_t len = 0;
    for (; *source; ++source) {
        if (*source == '/' && len && path[len - 1] == '/') {
            continue;
        }
        if (len == MAX_PATH) {
            mp_raise_OSError(1);
        }
        path[len++] = *source;
    }
    if (len > 1 && path[len - 1] == '/') {
        --len;
    }
    path[len] = '\0';
}

mp_import_stat_t mp_import_stat(const char *source) {
    char path[MAX_PATH + 1];
    import_path(source, path);
    long fd = syscall4(SYS_FD_OPEN, (uintptr_t)path, strlen(path), 1, 0);
    if (fd == -ERR_NOT_FOUND) {
        return MP_IMPORT_STAT_NO_EXIST;
    }
    if (fd == -ERR_IS_DIR) {
        return MP_IMPORT_STAT_DIR;
    }
    if (fd < 0) {
        mp_raise_OSError(-fd);
    }
    long result = syscall4(SYS_FD_CLOSE, fd, 0, 0, 0);
    if (result < 0) {
        mp_raise_OSError(-result);
    }
    return MP_IMPORT_STAT_FILE;
}

typedef struct {
    minik_file_t file;
    size_t pos, len;
    byte buffer[128];
} minik_reader_t;

static mp_uint_t source_readbyte(void *data) {
    minik_reader_t *reader = data;
    if (reader->pos == reader->len) {
        int error;
        mp_uint_t result = file_read(MP_OBJ_FROM_PTR(&reader->file),
            reader->buffer, sizeof(reader->buffer), &error);
        if (result == MP_STREAM_ERROR) {
            mp_raise_OSError(error);
        }
        if (!result) {
            return MP_READER_EOF;
        }
        reader->pos = 0;
        reader->len = result;
    }
    return reader->buffer[reader->pos++];
}

static void source_close(void *data) {
    minik_reader_t *reader = data;
    int error;
    mp_uint_t result = file_ioctl(MP_OBJ_FROM_PTR(&reader->file), MP_STREAM_CLOSE, 0, &error);
    m_del_obj(minik_reader_t, reader);
    if (result == MP_STREAM_ERROR) {
        mp_raise_OSError(error);
    }
}

mp_lexer_t *mp_lexer_new_from_file(qstr filename) {
    char path[MAX_PATH + 1];
    import_path(qstr_str(filename), path);
    minik_reader_t *reader = m_new_obj(minik_reader_t);
    reader->pos = reader->len = 0;
    reader->file.base.type = &minik_text_type;
    reader->file.fd = syscall4(SYS_FD_OPEN, (uintptr_t)path, strlen(path), 1, 0);
    if (reader->file.fd < 0) {
        long error = -reader->file.fd;
        m_del_obj(minik_reader_t, reader);
        mp_raise_OSError(error);
    }
    // mp_parse owns a completed lexer's reader. Protect the earlier allocations
    // and initial token read too, before that parser cleanup is registered.
    MP_DEFINE_NLR_JUMP_CALLBACK_FUNCTION_1(cleanup, source_close, reader);
    nlr_push_jump_callback(&cleanup.callback, mp_call_function_1_from_nlr_jump_callback);
    mp_reader_t input = { reader, source_readbyte, source_close };
    mp_lexer_t *lexer = mp_lexer_new(filename, input);
    nlr_pop_jump_callback(false);
    return lexer;
}

static void __attribute__((noreturn)) process_exit(int status) {
    syscall4(SYS_EXIT, status, 0, 0, 0);
    for (;;) {
        __asm__ volatile ("pause");
    }
}

static void __attribute__((noreturn)) fatal(const char *message) {
    mp_hal_stdout_tx_str("python: ");
    mp_hal_stdout_tx_str(message);
    mp_hal_stdout_tx_str("\n");
    process_exit(1);
}

mp_uint_t mp_hal_stdout_tx_strn(const char *str, size_t len) {
    size_t written = 0;
    while (written < len) {
        size_t count = len - written;
        if (count > FILE_CAPACITY) {
            count = FILE_CAPACITY;
        }
        long result = syscall4(SYS_FD_WRITE, 1, (uintptr_t)(str + written), count, 0);
        if (result <= 0) {
            process_exit(1);
        }
        written += result;
    }
    return written;
}

int mp_hal_stdin_rx_chr(void) {
    unsigned char byte;
    long result = syscall4(SYS_FD_READ, 0, (uintptr_t)&byte, 1, 0);
    if (result < 0) {
        fatal("stdin read failed");
    }
    return result == 0 ? CHAR_CTRL_D : byte == '\n' ? '\r' : byte;
}

void gc_collect(void) {
    gc_collect_start();
    gc_helper_collect_regs_and_stack();
    gc_collect_end();
}

void __attribute__((noreturn)) nlr_jump_fail(void *value) {
    (void)value;
    fatal("unhandled interpreter exception");
}

static void execute_lexer(mp_lexer_t *lexer, bool repl) {
    qstr name = lexer->source_name;
    mp_parse_tree_t tree = mp_parse(lexer, repl ? MP_PARSE_SINGLE_INPUT : MP_PARSE_FILE_INPUT);
    mp_obj_t function = mp_compile(&tree, name, repl);
    mp_call_function_0(function);
}

static void execute(const char *source, size_t len, qstr name, bool repl) {
    execute_lexer(mp_lexer_new_from_str_len(name, source, len, 0), repl);
}

static char *skip_space(char *text) {
    while (*text == ' ' || *text == '\t') {
        ++text;
    }
    return text;
}

static char *next_word(char **text) {
    char *start = skip_space(*text);
    char *end = start;
    while (*end && *end != ' ' && *end != '\t') {
        ++end;
    }
    *text = *end ? end + 1 : end;
    if (*end) {
        *end = '\0';
    }
    return start;
}

static int exception_status(mp_obj_t exception, bool repl) {
    if (mp_obj_is_subclass_fast(MP_OBJ_FROM_PTR(mp_obj_get_type(exception)),
        MP_OBJ_FROM_PTR(&mp_type_SystemExit))) {
        mp_obj_t value = mp_obj_exception_get_value(exception);
        mp_int_t status = 0;
        if (value != mp_const_none && !mp_obj_get_int_maybe(value, &status)) {
            mp_obj_print(value, PRINT_STR);
            mp_hal_stdout_tx_str("\n");
            status = 1;
        }
        process_exit(status & 255);
    }
    const mp_print_t error_print = { &mp_sys_stderr_obj, mp_stream_write_adaptor };
    mp_obj_print_exception(&error_print, exception);
    return repl ? 0 : 1;
}

static int run_command(char *arguments) {
    char *cursor = arguments;
    char *option = next_word(&cursor);
    bool command = strcmp(option, "-c") == 0;
    if (!*option || (command && !*skip_space(cursor)) || (*option == '-' && !command)) {
        mp_hal_stdout_tx_str("usage: python [-c source | /absolute/script.py [args...]]\n");
        return 2;
    }
    nlr_buf_t nlr;
    if (nlr_push(&nlr) == 0) {
        mp_obj_list_append(mp_sys_argv, mp_obj_new_str(command ? "-c" : option,
            command ? 2 : strlen(option)));
        if (command) {
            char *source = skip_space(cursor);
            execute(source, strlen(source), MP_QSTR__lt_string_gt_, false);
        } else {
            if (*option != '/') {
                mp_raise_msg(&mp_type_ValueError, MP_ERROR_TEXT("script path must be absolute"));
            }
            while (*skip_space(cursor)) {
                char *argument = next_word(&cursor);
                mp_obj_list_append(mp_sys_argv, mp_obj_new_str(argument, strlen(argument)));
            }
            const char *separator = option;
            for (const char *p = option; *p; ++p) {
                if (*p == '/') {
                    separator = p;
                }
            }
            size_t dir_len = separator == option ? 1 : (size_t)(separator - option);
            if (dir_len != 4 || memcmp(option, "/tmp", 4) != 0) {
                mp_obj_t paths[] = {
                    mp_obj_new_str(option, dir_len),
                    mp_obj_new_str("/tmp", 4),
                };
                mp_sys_path = mp_obj_new_list(MP_ARRAY_SIZE(paths), paths);
            }
            qstr filename = qstr_from_str(option);
            mp_store_global(MP_QSTR___file__, MP_OBJ_NEW_QSTR(filename));
            execute_lexer(mp_lexer_new_from_file(filename), false);
        }
        nlr_pop();
        return 0;
    }
    return exception_status(MP_OBJ_FROM_PTR(nlr.ret_val), false);
}

static void repl(void) {
    mp_hal_stdout_tx_str("MicroPython " MICROPY_VERSION_STRING " on Minik x86_64\n"
        "Ctrl-D exits; Ctrl-C cancels input. Integer-only, guest .py imports.\n");
    readline_init0();
    for (;;) {
        nlr_buf_t nlr;
        if (nlr_push(&nlr) == 0) {
            vstr_t line;
            vstr_init(&line, 64);
            int control = readline(&line, ">>> ");
            while (!control && mp_repl_continue_with_input(vstr_null_terminated_str(&line))) {
                vstr_add_char(&line, '\n');
                control = readline(&line, "... ");
            }
            if (control == CHAR_CTRL_D) {
                mp_hal_stdout_tx_str("\n");
                vstr_clear(&line);
                nlr_pop();
                return;
            }
            if (!control && line.len) {
                execute(line.buf, line.len, MP_QSTR__lt_stdin_gt_, true);
            } else if (control) {
                mp_hal_stdout_tx_str("\n");
            }
            vstr_clear(&line);
            nlr_pop();
        } else {
            exception_status(MP_OBJ_FROM_PTR(nlr.ret_val), true);
        }
    }
}

void __attribute__((noreturn)) _start(void) {
    char arguments[MAX_ARGS + 1];
    mp_cstack_init_with_sp_here(48 * 1024);
    long heap = syscall4(SYS_ALLOC_PAGES, HEAP_PAGES, 0, 0, 0);
    if (heap < 0) {
        fatal("cannot allocate interpreter heap");
    }
    gc_init((void *)heap, (void *)(heap + HEAP_PAGES * 4096));
    mp_init();
    mp_obj_list_store(mp_sys_path, MP_OBJ_NEW_SMALL_INT(0), mp_obj_new_str("/tmp", 4));
    long length = syscall4(SYS_GET_ARGS, (uintptr_t)arguments, MAX_ARGS, 0, 0);
    if (length < 0 || length > MAX_ARGS) {
        fatal("cannot read command arguments");
    }
    arguments[length] = '\0';
    char *cursor = arguments;
    next_word(&cursor);
    int status = 0;
    if (*skip_space(cursor)) {
        status = run_command(cursor);
    } else {
        repl();
    }
    mp_deinit();
    process_exit(status);
}
