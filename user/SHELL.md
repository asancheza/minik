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

## Native process controls

A final, standalone, unquoted `&` starts a background pipeline. The same
quote/balanced-delimiter rules protect it as other operators. Only the final
token is special: internal `&` remains raw program text, preserving Python
bitwise expressions. This is not a command separator or POSIX shell grammar.
Shell builtins cannot run in the background.

There are four job slots, each tracking every direct child of its pipeline.
`[ID] PID...` reports a successful launch; IDs are monotonic, not slot numbers.
`jobs` lists live PIDs and completed last-stage statuses, then removes displayed
completed jobs. Completion is also announced while the shell reads input.
Completed slots can be reused by a new background launch; expired IDs report
an error, not a different job. Stages are reaped with native `WAIT_POLL` before
a job becomes done. Nonzero stage statuses are reported, including failure in
an earlier stage when the last-stage status is zero. Background stdout/stderr
remain shared with the shell, so output can interleave with prompts.

On the first background launch the shell opts into `CONSOLE_OWNER`. Background
children cannot consume console input; pipe/file reads are unaffected.
`fg %ID` selects the job's first still-live child for console input and waits
for **all** its stages. Live descendants of the selected child inherit the
input lease. The shell reacquires its lease afterward, and subsequent normal
foreground programs use the same transfer/reap path. Background completion
polling resumes when foreground execution returns. There is no multi-shell
terminal controller, PTY, stop/resume, signal delivery or POSIX session support.
Ctrl-C cancels shell input; while a foreground program owns the console,
Ctrl-C belongs to that program and the shell does not intercept or forward it.

`kill %ID` requests safe native cancellation of every still-live pipeline
child. `kill PID` uses native root-or-same-UID authorization for a single
process. Requests are not POSIX signals, and acceptance does not imply
immediate reclamation: active kernel I/O drains under the runtime contract,
then `WAIT_POLL` yields its real status (normally 137 after cancellation).
Pipeline setup failure cancels/reaps already published children, including
blocked console readers and infinite producers, after closing owned pipe ends.
`exit` cancels and reaps outstanding direct children before init restarts
the shell. Whole descendant trees are not killed or tracked as job members.
