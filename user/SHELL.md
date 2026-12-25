# Shell-local state

Minik retains raw command text. Quotes and balanced `()[]{}` protect spaced
pipeline/redirection operators but remain literal arguments, including for
`python -c`, to original raw consumers. New argv consumers receive the decoded
vector described below. This is not a POSIX shell.

Up/Down recalls the last eight nonempty commands, coalescing consecutive
duplicates. Down past the newest entry restores the draft. Tab completes only
the first command word from shell builtins and actual `/bin` entries. A unique
match adds a space; ambiguous matches extend only the common prefix and beep.
Completion does not unquote arguments or complete filenames. Ctrl-C discards
the current input, including an overflowed line. Input and expanded commands
are limited to 256 bytes.

`set NAME=VALUE` stores one of eight shell-local variables; `set` lists them,
and `unset NAME` removes an existing entry. Names match `[A-Za-z_][A-Za-z0-9_]*`
and are at most 16 bytes. Values are at most 128 bytes, including an empty
value; permitted characters are ASCII letters/digits, space, and
`_-./:@%,+=!?`. Metacharacters are rejected rather than injected into commands.
Variables remain shell-local unless explicitly exported.

`export NAME=VALUE` sets a process environment entry; `export NAME` copies an
existing shell-local variable, and `export` lists inherited/exported entries.
`unset NAME` removes both local and exported state. Environment names have the
same 16-byte name bound, values have a 128-byte UTF-8/non-NUL bound, and there
are eight entries. Children inherit a snapshot, including through the original
spawn calls; a child's changes do not mutate its parent. `set` alone does not
change an exported value. Environment contents are not recursively expanded.
The right side of `export NAME=VALUE` is literal, including any quotes; spaces
do not require quotes in this bounded non-POSIX builtin.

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
paths with dot components remain invalid. Bare executable names search exported
`PATH`, defaulting to `/bin` when absent.
There are at most eight colon-separated directories within the environment's
128-byte value limit. Empty components mean cwd, relative components resolve
from cwd, and names containing a slash, such as `../bin/echo`, bypass PATH.
Each candidate uses the real kernel namespace/jail/DAC loader; only `NOT_FOUND`
continues the search, while permission, invalid-ELF and capacity errors stop it.
Completion still enumerates `/bin` and builtins, not custom PATH directories.
Neither the shell nor scripts maintain a competing pathname resolver.

The additive `user::argv()` returns an owned `ArgVector`; `.iter()` yields
argument slices, including argv[0] and empty arguments. Shell quotes concatenate
and protect spaces, and backslash escapes outside single quotes remove the
escape byte in this vector. Unclosed quotes/escapes fail explicitly. There are
at most 128 entries in 512 encoded bytes. This does **not** alter original
`GET_ARGS`, `SPAWN`, `SPAWN_IO`, or C startup: their raw strings/whitespace
semantics remain available. Existing raw consumers are not silently migrated.
For `python -c`, the vector contains the entire unchanged source as its third
entry, while Python continues consuming its original raw command. Operators,
redirections and protected source retain the existing parser contract.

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

On the first background or explicitly cooked launch the shell opts into
`CONSOLE_OWNER`. Original raw foreground-only execution does not claim a
controller, preserving programs which establish their own native controller.
Background
children cannot consume console input; pipe/file reads are unaffected.
`fg %ID` selects the job's first still-live child for console input and waits
for **all** its stages. Live descendants of the selected child inherit the
input lease. The shell reacquires its lease afterward, and subsequent normal
foreground programs use the same transfer/reap path.
When the selected stage completes, the next still-live direct stage receives
the foreground lease; an early producer exit cannot strand a later input
reader or hide Ctrl-C from a cooked infinite tail.
Background completion polling resumes when foreground execution returns.
There is no multi-shell terminal controller, PTY, stop/resume, signal delivery
or POSIX session support.
The optional [MinikWM graphical console](../docs/minikwm.md#native-graphical-terminal)
now supplies one separately controlled native virtual console; this is not a
POSIX PTY or an arbitrary multi-terminal session API. Original UART behavior
and the raw/cooked shell contract below remain unchanged.
The shell editor always stays raw. Default `terminal raw` preserves original
native/immutable ABI-1 games, editors and Python REPL input: foreground Ctrl-C
belongs to the program. `terminal` reports the mode; `terminal cooked` explicitly
opts subsequent children into bounded line input and foreground cancellation,
including scripts/background jobs later promoted with `fg`.

Cooked console FD_READ echoes/edit-backs a line, returns newline on Enter, and
accepts 255 data bytes plus newline (excess bytes beep). Ctrl-D delivers the
pending short line without newline, or a zero-byte EOF when empty. EOF is one
read event, not permanent console shutdown. Pipe/file reads are unaffected.
An additional bounded 256-byte typeahead queue holds bytes behind an unread
line; excess typeahead beeps, but Ctrl-C is still recognized even when full.
While waiting in cooked mode the controller services input and Ctrl-C cancels
**all tracked direct pipeline stages** with native kill, waits for real drain/
reap, and restores its input lease. Init/controller/background siblings are
not targets; descendants retain the existing eligibility but are not added as
job members or recursively killed. There are no signals or PTYs.

New TUIs explicitly select raw with `terminal::mode(TERMINAL_RAW)` (Screen
does this). The original console READ_KEY also retains its raw byte contract
when used after cooked opt-in. Until that first raw request, Ctrl-C is still
cooked cancellation: an old TUI's first screen paint is not a mode declaration.
Use the default `terminal raw` for raw input from the start of an old executable.
Switching cooked to raw preserves already buffered bytes in order, without a
second echo. Pending empty EOF or cancellation
cannot be represented as a raw key: mode change returns `BUSY` rather than
discarding it. Changing the selected input owner or retiring it resets the
old lease's buffered bytes/events so another owner cannot receive them.
`terminal::info()` supplies the actual mode for save/restore, not dimensions.
`terminal::read_timeout` provides bounded cooperative console reads: timeout
returns `WOULD_BLOCK`, distinct from cooked empty EOF. UART has no native window
size or resize-event query.
At the shell prompt Ctrl-D on an empty line shuts down/reaps jobs and lets init
restart the shell; on a nonempty line it submits that line.

`kill %ID` requests safe native cancellation of every still-live pipeline
child. `kill PID` uses native root-or-same-UID authorization for a single
process. Requests are not POSIX signals, and acceptance does not imply
immediate reclamation: active kernel I/O drains under the runtime contract,
then `WAIT_POLL` yields its real status (normally 137 after cancellation).
Pipeline setup failure cancels/reaps already published children, including
blocked console readers and infinite producers, after closing owned pipe ends.
`exit` cancels and reaps outstanding direct children before init restarts
the shell. Whole descendant trees are not killed or tracked as job members.
