#include <stdint.h>
#include <string.h>

#include "py/compile.h"
#include "py/cstack.h"
#include "py/gc.h"
#include "py/mphal.h"
#include "py/objlist.h"
#include "py/repl.h"
#include "py/runtime.h"
#include "shared/readline/readline.h"
#include "shared/runtime/gchelper.h"

enum {
    SYS_WRITE = 1, SYS_READ_KEY = 2, SYS_EXIT = 3, SYS_YIELD = 6,
    SYS_READ_FILE = 8, SYS_GET_ARGS = 9, SYS_ALLOC_PAGES = 11,
    FILE_CAPACITY = 4096, MAX_ARGS = 256, HEAP_PAGES = 64,
};

static long syscall4(long number, uintptr_t a, uintptr_t b, uintptr_t c, uintptr_t d) {
    register uintptr_t r10 __asm__("r10") = d;
    __asm__ volatile ("int $0x80"
        : "+a"(number)
        : "D"(a), "S"(b), "d"(c), "r"(r10)
        : "memory", "cc");
    return number;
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
        long result = syscall4(SYS_WRITE, (uintptr_t)(str + written), count, 0, 0);
        if (result <= 0) {
            process_exit(1);
        }
        written += result;
    }
    return written;
}

int mp_hal_stdin_rx_chr(void) {
    for (;;) {
        long result = syscall4(SYS_READ_KEY, 0, 0, 0, 0);
        if (result == -11) {
            if (syscall4(SYS_YIELD, 0, 0, 0, 0) < 0) {
                fatal("yield failed");
            }
        } else if (result < 0) {
            fatal("console read failed");
        } else {
            return result == '\n' ? '\r' : result;
        }
    }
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

static char script[FILE_CAPACITY];

static void execute(const char *source, size_t len, qstr name, bool repl) {
    mp_lexer_t *lexer = mp_lexer_new_from_str_len(name, source, len, 0);
    mp_parse_tree_t tree = mp_parse(lexer, repl ? MP_PARSE_SINGLE_INPUT : MP_PARSE_FILE_INPUT);
    mp_obj_t function = mp_compile(&tree, name, repl);
    mp_call_function_0(function);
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
    mp_obj_print_exception(&mp_plat_print, exception);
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
            long len = syscall4(SYS_READ_FILE, (uintptr_t)option, strlen(option),
                (uintptr_t)script, sizeof(script));
            if (len < 0) {
                mp_raise_OSError(-len);
            }
            execute(script, len, qstr_from_str(option), false);
        }
        nlr_pop();
        return 0;
    }
    return exception_status(MP_OBJ_FROM_PTR(nlr.ret_val), false);
}

static void repl(void) {
    mp_hal_stdout_tx_str("MicroPython " MICROPY_VERSION_STRING " on Minik x86_64\n"
        "Ctrl-D exits; Ctrl-C cancels input. Integer-only, no filesystem imports.\n");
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
