/* SPDX-License-Identifier: MIT */
#include <getopt.h>
#include <stdio.h>
#include <string.h>
char *optarg;
int optind = 1, opterr = 1, optopt;
static const char *cursor;
static int cursor_index;
static int option_error(const char *options, const char *message, const char *arg, int missing) {
    optopt = arg && *arg ? (unsigned char)*arg : 0;
    if (opterr && options[0] != ':') fprintf(stderr, "%s: %s\n", message, arg ? arg : "");
    return missing && options[0] == ':' ? ':' : '?';
}
int getopt_long(int argc, char *const argv[], const char *options,
                 const struct option *longs, int *index) {
    optarg = NULL;
    if (optind == 0) { optind = 1; cursor = NULL; }
    if (cursor_index != optind) cursor = NULL;
    const char *opts = options;
    if (*opts == '+' || *opts == '-') ++opts;
    if (!cursor || !*cursor) {
        cursor = NULL;
        if (optind >= argc || !argv[optind]) return -1;
        const char *arg = argv[optind];
        if (*arg != '-' || !arg[1]) {
            if (*options == '-') { optarg = argv[optind++]; return 1; }
            return -1; /* POSIX order: never permute the caller's argv. */
        }
        if (!strcmp(arg, "--")) { ++optind; return -1; }
        if (arg[1] == '-' && longs) {
            ++optind;
            const char *name = arg + 2, *equal = strchr(name, '=');
            size_t len = equal ? (size_t)(equal - name) : strlen(name);
            int match = -1, ambiguous = 0;
            for (int i = 0; longs[i].name; ++i) {
                if (!strncmp(longs[i].name, name, len)) {
                    if (strlen(longs[i].name) == len) { match = i; ambiguous = 0; break; }
                    if (match >= 0) ambiguous = 1;
                    match = i;
                }
            }
            if (match < 0 || ambiguous)
                return option_error(opts, "unknown or ambiguous option", arg, 0);
            const struct option *o = longs + match;
            if (equal && o->has_arg == no_argument)
                return option_error(opts, "option takes no argument", arg, 0);
            if (equal) optarg = (char *)equal + 1;
            else if (o->has_arg == required_argument) {
                if (optind == argc) return option_error(opts, "option requires an argument", arg, 1);
                optarg = argv[optind++];
            }
            if (index) *index = match;
            optopt = 0;
            if (o->flag) { *o->flag = o->val; return 0; }
            return o->val;
        }
        cursor = arg + 1;
        cursor_index = optind;
    }
    int c = (unsigned char)*cursor++;
    const char *option = strchr(opts, c);
    if (!option || c == ':') {
        if (!*cursor) { ++optind; cursor = NULL; }
        char text[2] = {(char)c, 0};
        return option_error(opts, "unknown option", text, 0);
    }
    if (option[1] == ':') {
        if (*cursor) optarg = (char *)cursor;
        else if (option[2] != ':') {
            if (optind + 1 >= argc) {
                ++optind; cursor = NULL;
                char text[2] = {(char)c, 0};
                return option_error(opts, "option requires an argument", text, 1);
            }
            optarg = argv[++optind];
        }
        ++optind; cursor = NULL;
    } else if (!*cursor) { ++optind; cursor = NULL; }
    return c;
}
int getopt(int argc, char *const argv[], const char *options) {
    return getopt_long(argc, argv, options, NULL, NULL);
}
