#!/usr/bin/env python3
"""Exercise the ported upstream engines, including unsupported shell operations."""
import os
from pathlib import Path
import subprocess
import tempfile

BIN = Path("build/text-tools/host").resolve()
ENV = {**os.environ, "LC_ALL": "C"}
count = 0
subprocess.run([str(BIN / "regex-test")], check=True, env=ENV, timeout=10)
subprocess.run([str(BIN / "heap-contract-test")], check=True, env=ENV, timeout=10)


def check(tool, args, data, expected=None, error=None):
    global count
    programs = (tool, "awk-minik-heap") if tool == "awk" else (tool,)
    for program in programs:
        proc = subprocess.run([str(BIN / program), *args], input=data, text=True,
                              capture_output=True, env=ENV, timeout=10)
        if error:
            assert proc.returncode != 0 and error in proc.stderr, proc
        else:
            assert proc.returncode == 0, proc.stderr
            assert proc.stdout == expected, (args, proc.stdout, expected)
        count += 1


check("sed", [r"s/\([a-z]*\)=\([0-9]*\)/\2:\1/g"],
      "abc=12 def=34\n", "12:abc 34:def\n")
check("sed", ["-E", r"s/(ab|cd){2}/X/g"], "abcd cdab xx\n", "X X xx\n")
check("sed", ["s/ab/X/g"], "ab\n", "X\n")
check("sed", ["s/ab/X/g\ns/X/Y/"], "ab\n", "Y\n")
check("sed", ["-e", "s/ab/X/", "-e", "s/X/Y/"], "ab\n", "Y\n")
check("sed", ["-n", "/^start$/,/^end$/p"],
      "skip\nstart\none\nend\nskip\n", "start\none\nend\n")
check("sed", [r"/^[[:digit:]]/d"], "1a\nb2\n", "b2\n")
check("sed", ["-n", "1h;2{G;p;}"], "a\nb\nc\n", "b\na\n")
check("sed", ["s/x/y/;t done;d;:done"], "x\nz\n", "y\n")
check("sed", [r"s/\(/x/"], "", error="invalid regex")
check("sed", ["-n", "p", "/no-such-minik-text-input"], "",
      error="fopen")
check("awk", ["{sum += $2} END {print sum}"], "a 1.25\nb 2.5\n", "3.75\n")
check("awk", ["-F=", '{sum += $2} END {printf "total=%.2f\\n'
              'sin(1)=%.6f\\n",sum,sin(1)}'],
      "alpha=2\nbeta=3\n", "total=5.00\nsin(1)=0.841471\n")
check("awk-minik-heap-baseline", ["-F=", "{sum += $2} END {print sum}"],
      "alpha=2\nbeta=3\n", error="out of memory (request=262144 bytes, errno=22)")
check("awk", ["{print length($0)}"], "a" * 65536 + "\n", "65536\n")
check("awk", ['BEGIN {printf "%08.2f %.*g\\n", 1.25, 3, 1234.5}'],
      "", "00001.25 1.23e+03\n")
check("awk", ['BEGIN {print match("xxababyy", /(ab){2}/), RSTART, RLENGTH}'],
      "", "3 3 4\n")
check("awk", ['BEGIN {s="a12b34"; print gsub(/[0-9]+/,"X",s),s}'],
      "", "2 aXbX\n")
check("awk", ['BEGIN {print split("a::b::c", a, /::/), a[2]}'],
      "", "3 b\n")
check("awk", ['{a[$1]++} END {print a["x"], a["y"]}'],
      "x\nx\ny\n", "2 1\n")
check("awk", ['function fact(n) {return n < 2 ? 1 : n*fact(n-1)} '
              'BEGIN {print fact(6)}'], "", "720\n")
check("awk", ['BEGIN {printf "%.6f %.6f %.6f\\n",sin(1),cos(1),atan2(1,1)}'],
      "", "0.841471 0.540302 0.785398\n")
check("awk", ['BEGIN {system("echo must-not-run")}'], "",
      error="system() is not supported")
check("awk", ['BEGIN {print "must-not-run" | "cat"}'], "",
      error="pipes not supported")
check("awk", ['BEGIN {"echo must-not-run" | getline x}'], "",
      error="pipes not supported")
check("awk", ['BEGIN {print /[bad/}'], "", error="regular expression")
check("awk", ['BEGIN {print strftime()}'], "", error="never defined")
check("awk", ['BEGIN {print mktime("2026 12 26 0 0 0")}'], "",
      error="never defined")
with tempfile.TemporaryDirectory() as tmp:
    input_file = Path(tmp) / "ports.txt"
    input_file.write_text("alpha=2\nbeta=3\n")
    check("awk", ["-F=", '{sum += $2} END {printf "total=%.2f\\n'
                  'sin(1)=%.6f\\n",sum,sin(1)}', str(input_file)],
          "", "total=5.00\nsin(1)=0.841471\n")
    check("awk-minik-heap-baseline", ["-F=", "{sum += $2} END {print sum}",
                                    str(input_file)],
          "", error="out of memory (request=262144 bytes, errno=22)")
    path = str(Path(tmp) / "out")
    check("awk", [f'BEGIN {{print "one" > "{path}"; close("{path}"); '
                  f'print "two" >> "{path}"; close("{path}"); '
                  f'while ((getline x < "{path}") > 0) print x}}'],
          "", "one\ntwo\n")
    script = Path(tmp) / "script.sed"
    script.write_text("s/old/new/g\n")
    check("sed", ["-f", str(script)], "old old\n", "new new\n")
print(f"{count} text-tool port cases passed")
