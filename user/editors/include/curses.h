/* SPDX-License-Identifier: MIT
 * A Minik ASCII window backend. This is not ncurses or terminfo. */
#ifndef MINIK_EDITOR_CURSES_H
#define MINIK_EDITOR_CURSES_H
#include <stdbool.h>
#include <stddef.h>
#include <stdio.h>
#include <stdint.h>
#define TRUE 1
#define FALSE 0
#define OK 0
#define ERR (-1)
typedef unsigned int chtype;
typedef struct editor_window WINDOW;
extern WINDOW *stdscr;
extern WINDOW *curscr;
extern int LINES, COLS;
#define A_NORMAL 0u
#define A_BOLD 0x100u
#define A_REVERSE 0x200u
#define A_UNDERLINE 0x400u
#define A_DIM 0x800u
#define A_ATTRIBUTES 0xff00u
#define A_CHARTEXT 0xffu
#define KEY_CODE_YES 0x100
#define KEY_DOWN 0x102
#define KEY_UP 0x103
#define KEY_LEFT 0x104
#define KEY_RIGHT 0x105
#define KEY_HOME 0x106
#define KEY_BACKSPACE 0x107
#define KEY_F0 0x108
#define KEY_F(n) (KEY_F0 + (n))
#define KEY_DC 0x14a
#define KEY_IC 0x14b
#define KEY_NPAGE 0x152
#define KEY_PPAGE 0x153
#define KEY_ENTER 0x157
#define KEY_A1 0x15c
#define KEY_A3 0x15d
#define KEY_B2 0x15e
#define KEY_C1 0x15f
#define KEY_C3 0x160
#define KEY_END 0x168
#define KEY_BTAB 0x161
#define KEY_BEG 0x162
#define KEY_CANCEL 0x163
#define KEY_SBEG 0x17a
#define KEY_SCANCEL 0x17b
#define KEY_SDC 0x17f
#define KEY_SLEFT 0x189
#define KEY_SRIGHT 0x192
#define KEY_SSUSPEND 0x195
#define KEY_SUSPEND 0x197
#define KEY_RESIZE 0x19a
#define KEY_MAX 0x1ff
#define COLOR_BLACK 0
#define COLOR_RED 1
#define COLOR_GREEN 2
#define COLOR_YELLOW 3
#define COLOR_BLUE 4
#define COLOR_MAGENTA 5
#define COLOR_CYAN 6
#define COLOR_WHITE 7
WINDOW *initscr(void);
WINDOW *newwin(int rows, int cols, int y, int x);
int delwin(WINDOW *win);
int endwin(void);
bool isendwin(void);
int raw(void);
int nonl(void);
int noecho(void);
int keypad(WINDOW *win, bool enabled);
int nodelay(WINDOW *win, bool enabled);
int wgetch(WINDOW *win);
int ungetch(int byte);
int napms(int milliseconds);
int curs_set(int visibility);
int beep(void);
int wmove(WINDOW *win, int y, int x);
int waddch(WINDOW *win, chtype ch);
int waddnstr(WINDOW *win, const char *text, int count);
int waddstr(WINDOW *win, const char *text);
int mvwaddch(WINDOW *win, int y, int x, chtype ch);
int mvwaddnstr(WINDOW *win, int y, int x, const char *text, int count);
int mvwaddstr(WINDOW *win, int y, int x, const char *text);
int mvwprintw(WINDOW *win, int y, int x, const char *format, ...);
int wattron(WINDOW *win, int attributes);
int wattroff(WINDOW *win, int attributes);
int wattrset(WINDOW *win, int attributes);
int werase(WINDOW *win);
int wclrtoeol(WINDOW *win);
int wnoutrefresh(WINDOW *win);
int wrefresh(WINDOW *win);
int doupdate(void);
int wredrawln(WINDOW *win, int first, int count);
int clearok(WINDOW *win, bool enabled);
int scrollok(WINDOW *win, bool enabled);
int wscrl(WINDOW *win, int count);
bool has_colors(void);
int editor_window_y(const WINDOW *win);
int editor_window_x(const WINDOW *win);
#define getyx(win, y, x) ((y) = editor_window_y(win), (x) = editor_window_x(win))
#define refresh() wrefresh(stdscr)
#define erase() werase(stdscr)
#define move(y, x) wmove(stdscr, y, x)
#endif
