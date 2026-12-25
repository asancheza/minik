/* SPDX-License-Identifier: MIT */
#include "platform.h"
#include <curses.h>
#include <errno.h>
#include <stdarg.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define MAX_ROWS 48
#define MAX_COLS 120
#define MAX_WINDOWS 4
#define SUPPORTED_ATTRIBUTES (A_BOLD | A_REVERSE | A_UNDERLINE | A_DIM)
struct cell { unsigned char byte; unsigned short attr; };
struct editor_window {
    int rows, cols, top, left, y, x;
    unsigned int attr;
    bool immediate, scrolling;
    struct cell *cells;
};
int LINES, COLS;
WINDOW *stdscr;
static WINDOW physical_screen;
WINDOW *curscr = &physical_screen;
static struct cell screen[MAX_ROWS * MAX_COLS];
static WINDOW *windows[MAX_WINDOWS];
static bool ended = true;
static int cursor_y, cursor_x, cursor_visible = 1, pushed = ERR;

static int failure(int error) { errno = error; return ERR; }
static bool valid(const WINDOW *win) {
    for (int i = 0; i < MAX_WINDOWS; ++i)
        if (windows[i] == win && win != NULL) return true;
    return false;
}
WINDOW *newwin(int rows, int cols, int y, int x) {
    if (rows <= 0 || cols <= 0 || y < 0 || x < 0 ||
        rows > LINES - y || cols > COLS - x) {
        failure(EINVAL);
        return NULL;
    }
    int slot;
    for (slot = 0; slot < MAX_WINDOWS && windows[slot]; ++slot) {}
    if (slot == MAX_WINDOWS) { failure(ENOMEM); return NULL; }
    WINDOW *win = calloc(1, sizeof(*win));
    if (!win) return NULL;
    win->cells = calloc((size_t)rows * cols, sizeof(struct cell));
    if (!win->cells) { free(win); return NULL; }
    win->rows = rows; win->cols = cols; win->top = y; win->left = x;
    windows[slot] = win;
    werase(win);
    return win;
}
int delwin(WINDOW *win) {
    if (!valid(win)) return failure(EINVAL);
    for (int i = 0; i < MAX_WINDOWS; ++i)
        if (windows[i] == win) windows[i] = NULL;
    if (stdscr == win) stdscr = NULL;
    free(win->cells);
    free(win);
    return OK;
}
WINDOW *initscr(void) {
    if (stdscr) return stdscr;
    if (editor_terminal_enter() < 0) return NULL;
    if (editor_terminal_size(&LINES, &COLS) < 0) goto failed;
    if (LINES < 5 || LINES > MAX_ROWS || COLS < 20 || COLS > MAX_COLS) {
        failure(EOVERFLOW);
        goto failed;
    }
    stdscr = newwin(LINES, COLS, 0, 0);
    if (!stdscr) goto failed;
    ended = false;
    wnoutrefresh(stdscr);
    return stdscr;
failed:
    editor_terminal_leave();
    return NULL;
}
int endwin(void) {
    int result = editor_write_all(1, "\x1b[0m\x1b[?25h", 10);
    if (editor_terminal_leave() < 0) result = ERR;
    ended = true;
    return result;
}
bool isendwin(void) { return ended; }
int raw(void) { return editor_terminal_enter(); }
int nonl(void) {
    /* Minik raw input is byte-preserving; no CR/LF translation exists. */
    return ended ? failure(ENOTTY) : OK;
}
int noecho(void) { return ended ? failure(ENOTTY) : OK; }
int keypad(WINDOW *win, bool enabled) {
    if (!valid(win)) return failure(EINVAL);
    /* Nano's RAW_SEQUENCES mode owns the real CSI/SS3 decoding. */
    return enabled ? failure(ENOTSUP) : OK;
}
int nodelay(WINDOW *win, bool enabled) {
    if (!valid(win)) return failure(EINVAL);
    win->immediate = enabled;
    return OK;
}
int wgetch(WINDOW *win) {
    if (!valid(win)) return failure(EINVAL);
    if (pushed != ERR) { int result = pushed; pushed = ERR; return result; }
    unsigned char byte;
    int result = editor_terminal_read(&byte, win->immediate ? 0 : -1);
    if (result == 1) return byte;
    if (result == 0) errno = EAGAIN;
    return ERR;
}
int ungetch(int byte) {
    if (pushed != ERR || byte < 0 || byte > KEY_MAX) return failure(EINVAL);
    pushed = byte;
    return OK;
}
int napms(int milliseconds) { return editor_terminal_delay(milliseconds); }
int curs_set(int visibility) {
    if (visibility != 0 && visibility != 1) return failure(ENOTSUP);
    int previous = cursor_visible;
    if (editor_write_all(1, visibility ? "\x1b[?25h" : "\x1b[?25l", 6) < 0)
        return ERR;
    cursor_visible = visibility;
    return previous;
}
int beep(void) { return editor_write_all(1, "\a", 1); }
int wmove(WINDOW *win, int y, int x) {
    if (!valid(win) || y < 0 || y >= win->rows || x < 0 || x >= win->cols)
        return failure(EINVAL);
    win->y = y; win->x = x;
    return OK;
}
int waddch(WINDOW *win, chtype ch) {
    if (!valid(win)) return failure(EINVAL);
    if (ch & ~(A_CHARTEXT | SUPPORTED_ATTRIBUTES)) return failure(ENOTSUP);
    unsigned char byte = ch & A_CHARTEXT;
    if (byte == '\n') {
        wclrtoeol(win);
        win->x = 0;
        if (++win->y == win->rows) {
            win->y--;
            return win->scrolling ? wscrl(win, 1) : ERR;
        }
        return OK;
    }
    if (byte == '\r') { win->x = 0; return OK; }
    if (byte < 32 || byte > 126) return failure(ENOTSUP);
    struct cell *cell = &win->cells[win->y * win->cols + win->x];
    cell->byte = byte;
    cell->attr = win->attr | (ch & A_ATTRIBUTES);
    if (++win->x == win->cols) {
        win->x = 0;
        if (++win->y == win->rows) {
            win->y--;
            if (win->scrolling) return wscrl(win, 1);
            win->x = win->cols - 1;
            return ERR; /* ncurses also reports the lower-right edge. */
        }
    }
    return OK;
}
int waddnstr(WINDOW *win, const char *text, int count) {
    if (!valid(win) || !text) return failure(EINVAL);
    for (int i = 0; text[i] && (count < 0 || i < count); ++i)
        if (waddch(win, (unsigned char)text[i]) == ERR) return ERR;
    return OK;
}
int waddstr(WINDOW *win, const char *text) { return waddnstr(win, text, -1); }
int mvwaddch(WINDOW *win, int y, int x, chtype ch) {
    return wmove(win, y, x) < 0 ? ERR : waddch(win, ch);
}
int mvwaddnstr(WINDOW *win, int y, int x, const char *text, int count) {
    return wmove(win, y, x) < 0 ? ERR : waddnstr(win, text, count);
}
int mvwaddstr(WINDOW *win, int y, int x, const char *text) {
    return mvwaddnstr(win, y, x, text, -1);
}
int mvwprintw(WINDOW *win, int y, int x, const char *format, ...) {
    char text[512];
    va_list args;
    va_start(args, format);
    int count = vsnprintf(text, sizeof(text), format, args);
    va_end(args);
    if (count < 0 || (size_t)count >= sizeof(text)) return failure(EOVERFLOW);
    return mvwaddnstr(win, y, x, text, count);
}
int wattron(WINDOW *win, int attr) {
    if (!valid(win)) return failure(EINVAL);
    if (attr & ~SUPPORTED_ATTRIBUTES) return failure(ENOTSUP);
    win->attr |= attr;
    return OK;
}
int wattroff(WINDOW *win, int attr) {
    if (!valid(win)) return failure(EINVAL);
    if (attr & ~SUPPORTED_ATTRIBUTES) return failure(ENOTSUP);
    win->attr &= ~attr;
    return OK;
}
int wattrset(WINDOW *win, int attr) {
    if (!valid(win)) return failure(EINVAL);
    if (attr & ~SUPPORTED_ATTRIBUTES) return failure(ENOTSUP);
    win->attr = attr;
    return OK;
}
int werase(WINDOW *win) {
    if (!valid(win)) return failure(EINVAL);
    for (int i = 0; i < win->rows * win->cols; ++i)
        win->cells[i] = (struct cell){' ', win->attr};
    win->x = win->y = 0;
    return OK;
}
int wclrtoeol(WINDOW *win) {
    if (!valid(win)) return failure(EINVAL);
    for (int x = win->x; x < win->cols; ++x)
        win->cells[win->y * win->cols + x] = (struct cell){' ', win->attr};
    return OK;
}
int wnoutrefresh(WINDOW *win) {
    if (!valid(win)) return failure(EINVAL);
    for (int y = 0; y < win->rows; ++y)
        memcpy(&screen[(y + win->top) * COLS + win->left],
               &win->cells[y * win->cols], win->cols * sizeof(struct cell));
    cursor_y = win->top + win->y;
    cursor_x = win->left + win->x;
    return OK;
}
int doupdate(void) {
    if (ended) return failure(ENOTTY);
    char position[32], run[MAX_COLS];
    for (int y = 0; y < LINES; ++y) {
        int size = snprintf(position, sizeof(position), "\x1b[%d;1H", y + 1);
        if (editor_write_all(1, position, size) < 0) return ERR;
        for (int x = 0; x < COLS;) {
            unsigned int attr = screen[y * COLS + x].attr;
            int count = 0;
            do {
                run[count++] = screen[y * COLS + x].byte;
                ++x;
            } while (x < COLS && screen[y * COLS + x].attr == attr);
            size = snprintf(position, sizeof(position), "\x1b[0%s%s%s%sm",
                attr & A_BOLD ? ";1" : "", attr & A_DIM ? ";2" : "",
                attr & A_UNDERLINE ? ";4" : "", attr & A_REVERSE ? ";7" : "");
            if (editor_write_all(1, position, size) < 0 ||
                editor_write_all(1, run, count) < 0) return ERR;
        }
    }
    int size = snprintf(position, sizeof(position), "\x1b[0m\x1b[%d;%dH",
                        cursor_y + 1, cursor_x + 1);
    return editor_write_all(1, position, size);
}
int wrefresh(WINDOW *win) {
    if (win == curscr) return doupdate();
    return wnoutrefresh(win) < 0 ? ERR : doupdate();
}
int wredrawln(WINDOW *win, int first, int count) {
    if (!valid(win) || first < 0 || count < 0 || count > win->rows - first)
        return failure(EINVAL);
    /* Every update renders all staged rows, so invalidation is immediate. */
    return wnoutrefresh(win);
}
int clearok(WINDOW *win, bool enabled) {
    if (!valid(win)) return failure(EINVAL);
    return enabled ? wnoutrefresh(win) : OK;
}
int scrollok(WINDOW *win, bool enabled) {
    if (!valid(win)) return failure(EINVAL);
    win->scrolling = enabled;
    return OK;
}
int wscrl(WINDOW *win, int count) {
    if (!valid(win) || !win->scrolling || count < -win->rows || count > win->rows)
        return failure(EINVAL);
    int first = count < 0 ? -count : 0;
    int last = count > 0 ? win->rows - count : win->rows;
    if (count > 0)
        memmove(win->cells, win->cells + count * win->cols,
                (size_t)last * win->cols * sizeof(struct cell));
    else if (count < 0)
        memmove(win->cells + first * win->cols, win->cells,
                (size_t)(win->rows - first) * win->cols * sizeof(struct cell));
    for (int y = 0; y < win->rows; ++y)
        if (y < first || y >= last)
            for (int x = 0; x < win->cols; ++x)
                win->cells[y * win->cols + x] = (struct cell){' ', win->attr};
    return OK;
}
bool has_colors(void) { return false; }
int editor_window_y(const WINDOW *win) { return valid(win) ? win->y : ERR; }
int editor_window_x(const WINDOW *win) { return valid(win) ? win->x : ERR; }
