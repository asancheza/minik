# Shell-local state

Minik retains raw command text. Quotes and balanced `()[]{}` protect spaced
pipeline/redirection operators but remain literal arguments, including for
`python -c`. This is not a POSIX shell.

Up/Down recalls the last eight nonempty commands, coalescing consecutive
duplicates. Down past the newest entry restores the draft. Tab completes only
the first command word from shell builtins and actual `/bin` entries. A unique
match adds a space; ambiguous matches extend only the common prefix and beep.
No filename completion or argument unquoting is performed. Ctrl-C discards
the current input, including an overflowed line. Input and expanded commands
are limited to 256 bytes.

`set NAME=VALUE` stores one of eight shell-local variables; `set` lists them,
and `unset NAME` removes an existing entry. Names match `[A-Za-z_][A-Za-z0-9_]*`
and are at most 16 bytes. Values are at most 128 bytes, including an empty
value; permitted characters are ASCII letters/digits, space, and
`_-./:@%,+=!?`. Metacharacters are rejected rather than injected into commands.
Variables are not an inherited environment.

Only a complete whitespace-delimited `${NAME}` token expands, outside quotes,
backslash escapes and balanced delimiters. Undefined names fail explicitly;
values are inserted once without recursive expansion. `$NAME`, embedded
`prefix${NAME}` and quoted references remain literal. Each pipeline stage
starting with `python -c` or `/bin/python -c` is entirely exempt from expansion,
including its redirections: Python source is never rewritten. Use literal
paths for those redirections. `set` values are stored literally, not expanded.

`cd [PATH]` changes the shell's real process cwd; omitted PATH selects `/`.
`pwd` prints the kernel's current path, including renames. Failed changes leave
the cwd unchanged. `cd` accepts a standalone variable reference, not multiple
arguments or shell-unquoted paths. These builtins cannot be piped/redirected.
The `minik> ` prompt stays stable; use `pwd` to display the directory.
Children inherit cwd: relative file paths, redirections and `source` resolve
there, and relative paths normalize `.` and `..` in the filesystem. Absolute
paths with dot components remain invalid. Bare executable names still search
`/bin`; names containing a slash, such as `../bin/echo`, resolve from cwd.
Neither the shell nor scripts maintain a competing pathname resolver.

`source PATH` executes a shell script in the same shell-local variable state.
Its path can be a standalone variable reference, but must resolve to a
nonempty path without whitespace. Scripts are ASCII, at most 4096 bytes,
with at most 256 bytes per line and four nested source files. Empty lines and
lines whose first nonspace character is `#` are skipped; inline comments,
loops, conditionals and `exit` inside scripts are not supported. Oversized
files/lines fail before any line executes. Execution stops at the first shell
error or nonzero last-stage pipeline status and reports the script line.
Interactive history does not include individual script lines.

Pipelines remain limited to eight stages and four redirections per stage.
All spawned children are reaped even after partial setup failure.
This checkpoint does not implement background jobs,
foreground console transfer, kill, POSIX signals, sessions or job control.
The remaining process controls require the separately owned runtime API contract.
