/* SPDX-License-Identifier: MIT */
#include <assert.h>
#include <regex.h>
#include <stdio.h>
#include <string.h>

int main(void)
{
    regex_t re;
    regmatch_t match[3];
    assert(regcomp(&re, "(a|aa)", REG_EXTENDED) == 0);
    assert(regexec(&re, "xaa", 3, match, 0) == 0);
    assert(match[0].rm_so == 1 && match[0].rm_eo == 3);
    assert(match[1].rm_so == 1 && match[1].rm_eo == 3);
    regfree(&re);
    assert(regcomp(&re, "^\\([a-z]*\\)-\\1$", 0) == 0);
    assert(regexec(&re, "abc-abc", 3, match, 0) == 0);
    assert(regexec(&re, "abc-ab", 3, match, 0) == REG_NOMATCH);
    regfree(&re);
    assert(regcomp(&re, "^[[:upper:]]{2}$", REG_EXTENDED | REG_ICASE) == 0);
    assert(regexec(&re, "aB", 3, match, 0) == 0);
    regfree(&re);
    assert(regcomp(&re, "^a$", REG_NEWLINE) == 0);
    assert(regexec(&re, "b\na\nc", 3, match, 0) == 0);
    assert(match[0].rm_so == 2 && match[0].rm_eo == 3);
    assert(regexec(&re, "a", 3, match, REG_NOTBOL) == REG_NOMATCH);
    assert(regexec(&re, "a", 3, match, REG_NOTEOL) == REG_NOMATCH);
    regfree(&re);
    assert(regcomp(&re, ".", REG_NOSUB) == 0);
    match[0].rm_so = 99;
    assert(regexec(&re, "\xff", 3, match, 0) == 0);
    assert(match[0].rm_so == 99);
    regfree(&re);
    int error = regcomp(&re, "[bad", 0);
    assert(error != 0);
    char message[128];
    assert(regerror(error, &re, message, sizeof(message)) > 1);
    assert(strstr(message, "Missing"));
    puts("TRE regex flags, groups, longest match, C bytes and errors passed");
    return 0;
}
