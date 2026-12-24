#!/usr/bin/env python3
"""Verify descriptors, pipelines, byte preservation and Python files in QEMU."""

import sys
import threading

from commands import Http
from smoke import Minik, contains, free_pages


def main():
    http = Http()
    thread = threading.Thread(target=http.serve_forever, daemon=True)
    thread.start()
    guest = Minik(capture="io-test.pcap")
    base = f"http://10.0.2.2:{http.server_address[1]}"
    try:
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        contains(guest.command("probe io"), "exit/fault reclamation OK")
        assert free_pages(guest.command("mem")) == baseline
        assert guest.command("echo hello > /tmp/note") == "minik> "
        assert guest.command("wc < /tmp/note") == "1 1 6 -\nminik> "
        guest.command("echo again >> /tmp/note")
        assert guest.command("cat /tmp/note | wc -lc") == "2 12 -\nminik> "
        assert guest.command("echo HELLO | grep -ni hello") == "1:HELLO\nminik> "
        assert guest.command("echo eight | cat | cat | cat | cat | cat | cat | wc -c") == "6 -\nminik> "
        contains(guest.command("echo ninth | cat | cat | cat | cat | cat | cat | cat | wc"),
                 "input too large")
        guest.command("echo cap > /tmp/note > /tmp/note > /tmp/note > /tmp/note")
        assert guest.command("cat /tmp/note") == "cap\nminik> "
        contains(guest.command("echo cap > /tmp/note > /tmp/note > /tmp/note > /tmp/note > /tmp/note"),
                 "input too large")
        assert guest.command(f"curl {base}/limit | cat | wc -c") == "32768 -\nminik> "
        assert guest.command(f"curl {base}/lines | head -n 2 | wc -c") == "19 -\nminik> "
        assert guest.command(f"curl {base}/lines | tail -n 2 | wc -c") == "16 -\nminik> "
        assert guest.command(f"curl {base}/lines | grep last | wc -c") == "4 -\nminik> "
        assert guest.command(
            "python -c print('x'*5000+' y') | wc") == "1 2 5003 -\nminik> "
        assert guest.command(
            "python -c print('prefix\\n'+'x'*4095) | tail -n 1 | wc -c") == "4096 -\nminik> "
        assert guest.command(
            "python -c print('x'*4095) | grep x | wc -c") == "4096 -\nminik> "
        contains(guest.command("python -c print('x'*4096) | grep x"), "input too large")
        contains(guest.command("python -c print('x'*4096) | tail -n 1"), "input too large")
        guest.command(f"curl {base}/binary > /tmp/binary")
        contains(guest.command(
            "python -c print(open('/tmp/binary','rb').read()==b'before\\x1b[2J\\x00\\xffafter')"),
            "True\n")
        guest.command("python -c print('string | > < >> 2> and \\'quotes\\'', 6 * 7) > /tmp/source")
        contains(guest.command("cat /tmp/source"), "string | > < >> 2> and 'quotes' 42\n")
        contains(guest.command("python -c print(1 > 0, (1 | 2), {'>':'|'})"),
                 "True 3 {'>': '|'}")
        guest.command("python -c f=open('/tmp/raw','wb'); f.write(bytes(range(256))); f.close()")
        guest.command("cat /tmp/raw | head -n 100 | tail -n 100 > /tmp/copy")
        contains(guest.command(
            "python -c print(open('/tmp/raw','rb').read()==open('/tmp/copy','rb').read())"),
            "True\n")
        contains(guest.command(
            "python -c exec(\"with open('/tmp/with','w') as f:\\n f.write('context')\\n"
            "print(open('/tmp/with').read())\")"), "context\n")
        contains(guest.command(
            "python -c f=open('/tmp/with','r+'); print(f.read(3),f.tell()); "
            "f.seek(0); print(f.write('C')); f.close(); print(open('/tmp/with').read())"),
            "con 3\n1\nContext\n")
        contains(guest.command(
            "python -c f=open('/tmp/with','a'); f.seek(0); f.write('!'); f.close(); "
            "print(open('/tmp/with').read())"), "Context!\n")
        contains(guest.command(
            "python -c import sys; print(sys.stdin.read()) < /tmp/with"), "Context!\n")
        guest.command("python -c import sys; sys.stderr.write('stderr\\n') 2> /tmp/err")
        assert guest.command("cat /tmp/err") == "stderr\nminik> "
        guest.command("python -c import sys; sys.stderr.write('both\\n') > /tmp/both 2>&1")
        assert guest.command("cat /tmp/both") == "both\nminik> "
        output = guest.command(
            "python -c import sys; sys.stderr.write('console\\n') 2>&1 > /tmp/both")
        assert output == "console\nminik> ", output
        assert guest.command("wc -c /tmp/both") == "0 /tmp/both\nminik> "
        for source in ("open('/missing')", "open('/tmp','r')", "open('/bin/sh','w')",
                       "f=open('/tmp/with'); f.close(); f.read()"):
            contains(guest.command("python -c " + source), "OSError")
        for source in ("open('/tmp/with','')", "open('/tmp/with','rbb')",
                       "open('/tmp/with\\x00extra')"):
            contains(guest.command("python -c " + source), "ValueError")
        contains(guest.command(
            "python -c import gc; exec(\"for i in range(100):\\n"
            " f=open('/tmp/with'); f.close()\\ngc.collect()\\nprint('closed')\")"), "closed\n")
        contains(guest.command(
            "python -c import gc; exec(\"for i in range(60):\\n"
            " f=open('/tmp/with'); f=None; gc.collect()\\nprint('finalized')\")"), "finalized\n")
        contains(guest.command(f"curl {base}/limit | grep z"), "input too large")
        contains(guest.command(f"curl {base}/limit | tail -n 1"), "input too large")
        contains(guest.command("echo hello > /missing/child"), "not found")
        contains(guest.command("echo hello > /bin/sh"), "read-only executable")
        for command in ("echo hello |", "| wc", "echo x > /tmp/note extra", "echo x >"):
            contains(guest.command(command), "invalid argument")
        # A failed downstream spawn must close the upstream pipe and reap it.
        contains(guest.command("probe io-produce | missing"), "not found")
        contains(guest.command("probe io-produce | head -n 0"), "sh: exit status 1")
        for _ in range(24):
            assert guest.command("echo repeated | cat | wc -c") == "9 -\nminik> "
        assert free_pages(guest.command("mem")) == baseline, "I/O process pages leaked"
        contains(guest.command("echo still-running"), "still-running\n")
        guest.halt()
        assert not http.errors, http.errors
        print("PASS: descriptor ownership/offsets/bounds, cooperative pipes/EOF/faults, "
              "shell redirects, exact binary streams and upstream Python files/GC")
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace")[-24000:])
        raise
    finally:
        guest.close()
        http.shutdown()
        http.server_close()
        thread.join(timeout=5)


if __name__ == "__main__":
    main()
