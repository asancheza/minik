#!/usr/bin/env python3
"""Exercise shell-local state and raw command compatibility in actual QEMU."""

import sys

from smoke import Minik, contains, free_pages


def main():
    guest = Minik(network=False)
    try:
        guest.until("minik> ")
        assert guest.command("echo fresh\x1b[B") == "fresh\nminik> "
        baseline = free_pages(guest.command("mem"))
        assert guest.command("set WORD=hello world") == "minik> "
        assert guest.command("echo ${WORD}") == "hello world\nminik> "
        assert guest.command("echo '${WORD}'") == "'${WORD}'\nminik> "
        assert guest.command("python -c print('${WORD}', {'>':'|'})") == (
            "${WORD} {'>': '|'}\nminik> ")
        assert guest.command("echo ${WORD} | wc -c") == "12 -\nminik> "
        contains(guest.command("set BAD=hello | cat"), "invalid argument")
        contains(guest.command("echo ${UNKNOWN}"), "not found")
        guest.command("unset WORD")
        contains(guest.command("echo ${WORD}"), "not found")
        for i in range(8):
            guest.command(f"set V{i}=a")
        contains(guest.command("set NINTH=a"), "input too large")
        guest.command("set V0=" + "a" * 128)
        contains(guest.command("echo ${V0} ${V0}"), "input too large")
        guest.command("unset V0")
        guest.command("unset V1")
        guest.command("set PATH=/tmp/shell-script")
        guest.command(
            "python -c open('/tmp/shell-script','w').write("
            "'# comment\\nset RESULT=from script\\necho ${RESULT}\\n"
            "echo pipe | wc -c\\n')")
        output = guest.command("source ${PATH}")
        contains(output, "from script\n5 -\n")
        contains(guest.command("echo ${RESULT}"), "from script\n")
        guest.command(
            "python -c open('/tmp/shell-script','w').write("
            "'missing\\necho SHOULD_NOT_RUN\\n')")
        output = guest.command("source /tmp/shell-script")
        contains(output, "/tmp/shell-script:1: not found")
        assert "SHOULD_NOT_RUN" not in output
        guest.command(
            "python -c open('/tmp/shell-script','w').write("
            "'echo SHOULD_NOT_RUN\\n'+'x'*257)")
        output = guest.command("source /tmp/shell-script")
        contains(output, "input too large")
        assert "SHOULD_NOT_RUN" not in output
        assert guest.command(
            "python -c open('/tmp/shell-script','w').write(('#'+'x'*254+'\\n')*16)"
        ) == "minik> "
        assert guest.command("source /tmp/shell-script") == "minik> "
        guest.command(
            "python -c open('/tmp/shell-script','w').write('source /tmp/shell-script')")
        contains(guest.command("source /tmp/shell-script"), "input too large")
        guest.command(
            "python -c open('/tmp/shell-script','w').write("
            "'python -c import sys; sys.exit(7)\\necho SHOULD_NOT_RUN')")
        output = guest.command("source /tmp/shell-script")
        contains(output, "/tmp/shell-script:1: exit status 7")
        assert "SHOULD_NOT_RUN" not in output
        guest.command("echo recalled")
        assert guest.command("echo kept\x1b[B") == "kept\nminik> "
        guest.command("echo recalled")
        assert guest.command("\x1b[A") == "recalled\nminik> "
        assert guest.command("echo draft\x1b[A\x1b[B") == "draft\nminik> "
        guest.process.stdin.write(b"\x1b[A\x1b[A\x03")
        guest.process.stdin.flush()
        contains(guest.until("minik> "), "^C\nminik> ")
        assert guest.command("\x1b[A") == "draft\nminik> "
        assert guest.command("ech\tcompleted") == "completed\nminik> "
        contains(guest.command("echo " + "x" * 252), "command too long")
        assert guest.command("echo " + "x" * 251) == "x" * 251 + "\nminik> "
        guest.process.stdin.write(b"echo " + b"x" * 252 + b"\x03")
        guest.process.stdin.flush()
        contains(guest.until("minik> "), "^C\nminik> ")
        guest.command("echo history-visible")
        contains(guest.command("history"), "echo history-visible")
        for _ in range(12):
            assert guest.command("echo stable | cat | wc -c") == "7 -\nminik> "
        for command in (
            "python -c import sys; sys.exit(7) | cat",
            "echo input | python -c import sys; sys.exit(7)",
            "python -c import sys; sys.exit(-1) | cat | cat",
        ):
            output = guest.command(command)
            status = 255 if "sys.exit(-1)" in command else 7
            contains(output, f"sh: exit status {status}\n")
            assert guest.command("echo after-wait") == "after-wait\nminik> "
        assert free_pages(guest.command("mem")) == baseline
        guest.halt()
        print("PASS: shell history, completion, bounded variables/scripts, raw Python, "
              "input limits, statuses and page reclamation (128 MiB)")
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace")[-16000:])
        raise
    finally:
        guest.close()


if __name__ == "__main__":
    main()
