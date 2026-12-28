/* SPDX-License-Identifier: MIT */
#ifndef MINIK_TMUX_TERMIOS_H
#define MINIK_TMUX_TERMIOS_H
typedef unsigned long tcflag_t;
typedef unsigned int speed_t;
typedef unsigned char cc_t;
#define NCCS 20
struct termios { tcflag_t c_iflag, c_oflag, c_cflag, c_lflag; cc_t c_cc[NCCS]; };
#define VINTR 0
#define VQUIT 1
#define VERASE 2
#define VKILL 3
#define VEOF 4
#define VTIME 5
#define VMIN 6
#define VSTART 8
#define VSTOP 9
#define VSUSP 10
#define VEOL 11
#define IGNBRK 1
#define BRKINT 2
#define IGNPAR 4
#define PARMRK 8
#define INPCK 16
#define ISTRIP 32
#define INLCR 64
#define IGNCR 128
#define ICRNL 256
#define IXON 512
#define IXOFF 1024
#define IXANY 8192
#define _POSIX_VDISABLE 0
#define IMAXBEL 2048
#define IUTF8 4096
#define OPOST 1
#define ONLCR 2
#define OCRNL 4
#define ONOCR 8
#define ONLRET 16
#define CSIZE 3
#define CS5 0
#define CS6 1
#define CS7 2
#define CS8 3
#define CREAD 4
#define PARENB 8
#define PARODD 16
#define HUPCL 32
#define CLOCAL 64
#define CSTOPB 128
#define ISIG 1
#define ICANON 2
#define ECHO 4
#define ECHOE 8
#define ECHOK 16
#define ECHONL 32
#define ECHOCTL 64
#define ECHOPRT 128
#define ECHOKE 256
#define IEXTEN 512
#define NOFLSH 1024
#define TOSTOP 2048
#define TCSANOW 0
#define TCSADRAIN 1
#define TCSAFLUSH 2
#define TCIFLUSH 0
#define TCOFLUSH 1
#define TCIOFLUSH 2
#define B0 0
#define B50 50
#define B75 75
#define B110 110
#define B134 134
#define B150 150
#define B200 200
#define B300 300
#define B600 600
#define B1200 1200
#define B1800 1800
#define B2400 2400
#define B4800 4800
#define B9600 9600
#define B19200 19200
#define B38400 38400
int tcgetattr(int, struct termios *);
int tcsetattr(int, int, const struct termios *);
int tcflush(int, int);
int tcdrain(int);
speed_t cfgetospeed(const struct termios *);
speed_t cfgetispeed(const struct termios *);
int cfsetospeed(struct termios *, speed_t);
int cfsetispeed(struct termios *, speed_t);
void cfmakeraw(struct termios *);
#endif
