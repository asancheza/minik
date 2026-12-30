#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    os::println!("Minik commands (independent Rust ELF programs plus upstream MicroPython):");
    os::println!("  ls [-laAhSr1d] [--] [PATH...]  sorted files/dirs, names-only or real metadata");
    os::println!("  echo [TEXT]         print text");
    os::println!("  cat [-nbs] [--] [PATH|-]  stream/number/squeeze a file or stdin");
    os::println!("  mkdir [-p] [--] PATH...  create directories, -p creates parents");
    os::println!("  touch PATH          create an empty file");
    os::println!("  write PATH TEXT     create/replace a text file");
    os::println!("  disk [flush]        show /data status or flush the disk");
    os::println!("  control             identities, stat/chmod/chown, groups and quotas (help)");
    os::println!("  control run UID GID GROUP COMMAND  drop identity; group 0 keeps membership");
    os::println!("  ps                  show processes and parents");
    os::println!("  mem                 show pages and test a user allocation");
    os::println!("  ip                  show IPv4, MAC, link state and packet counters");
    os::println!("  ip addr|link        show/configure eth0 address or administrative state");
    os::println!("  ip route|neigh      show/add/replace/del/flush real routes and neighbors");
    os::println!("  usb                 native xHCI boot descriptors (no Wi-Fi/Bluetooth)");
    os::println!("  linux PATH [ARG...]  experimental static Linux x86_64 ABI (not libc/Claude)");
    os::println!("  ip dhcp|renew [MS]   explicit bounded DHCP (UID 0, no open sockets)");
    os::println!("  ip static [CIDR [GW [DNS]]]  static IPv4, or restore QEMU defaults (UID 0)");
    os::println!("  ip sockets [--all]   own sockets; --all is UID 0 diagnostics");
    os::println!("  arp [-n|-a]         show ARP cache; -s IP MAC sets, -d IP deletes (UID 0)");
    os::println!("  ping [HOST] [COUNT]  resolve a name and send ICMP echoes");
    os::println!("  nslookup NAME [DNS_IPV4 [PORT]]  resolve an IPv4 DNS record");
    os::println!("  udp HOST PORT TEXT  send a datagram and print one reply");
    os::println!("  tcp HOST PORT TEXT  connect, send text, read until peer EOF");
    os::println!("  tcp --listen PORT [COUNT]  echo 1..100 TCP clients (default 1)");
    os::println!("  netprobe [PORT]     exercise socket ownership and transport");
    os::println!("  netprobe server     exercise native listen/accept and cleanup");
    os::println!("  python              upstream MicroPython REPL (Ctrl-D exits)");
    os::println!("  python -c SOURCE    execute Python source; no outer shell quotes");
    os::println!("  python /PATH.py     guest source script; imports search its directory, /tmp");
    os::println!("  Python imports      .py modules/packages; opt in to /data/lib via sys.path");
    os::println!("  curl [-iIf] [-o PATH] [-X METHOD] [-H HEADER] [-d DATA] [-m SECONDS] URL");
    os::println!(
        "                       HTTP/verified HTTPS; --help for bounds and redirect rules"
    );
    os::println!("  browse [--dump] URL  text browser: arrows/Enter, back, PgUp/PgDn, q");
    os::println!("                       --dump or non-console stdio: text without interaction");
    os::println!("  explore [PATH|--processes]  ANSI file/process explorer; q exits");
    os::println!("  snake               native Snake; arrows/WASD, p pauses, q exits");
    os::println!("  mines               native Minesweeper; arrows/WASD, Enter reveals, f flags");
    os::println!("  connect4            two local players; Left/Right or A/D, Enter drops");
    os::println!("  wc [-lwc] [PATH|-]  count newlines, ASCII words and bytes");
    os::println!("  head [-n COUNT] [PATH|-]  first lines (default 10)");
    os::println!("  tail [-n COUNT] [PATH|-]  last lines (4096-byte suffix limit)");
    os::println!("  grep [-nivcq] [-e TEXT]... [--] [TEXT] [PATH|-]  literal match/count/quiet");
    os::println!("  ls/cat/grep/mkdir --help: flags, limits; native argv preserves quoted spaces");
    os::println!("  free                report physical memory in KiB");
    os::println!("Disk-only native file tools: cp, mv, rm, find, diff, hexdump, tar.");
    os::println!(
        "Disk-only native network tools: dig, nc, ssh, ss, telnet, traceroute, ifconfig, route."
    );
    os::println!("  ifconfig [eth0 [IP[/PREFIX]|up|down]]; route -n (see --help)");
    os::println!("Invoke /data/bin/NAME after installing their standalone ELFs on a private disk.");
    os::println!(
        "Network tools: user/NETWORK.md documents installation, native behavior and limits."
    );
    os::println!(
        "File tools: user/FILETOOLS.md documents bounds and failure/partial-output rules."
    );
    os::println!("  probe               test syscall pointer validation");
    os::println!("  probe io            test descriptors, pipes and cleanup");
    os::println!("  probe threads       timer preemption, shared memory, join and mutex demo");
    os::println!("  probe groups        hierarchical frame/task quotas and cleanup checks");
    os::println!("  probe groups-cpu    real CPU throttling and scheduler wake checks");
    os::println!("  probe games         bounded game rules and shared terminal key checks");
    os::println!("  fault [kernel|nx]   test process isolation");
    os::println!("  halt                stop the virtual machine (UID 0 only)");
    os::println!("  exit                shell builtin; init restarts the shell");
    os::println!("Shell: spaced | pipelines; suffix < > >> 2> 2>> 2>&1 1>&2");
    os::println!(
        "Quotes protect operators: raw consumers retain quotes; native argv decodes them."
    );
    os::println!(
        "Shell: Up/Down history, Tab command completion; history, set NAME=VALUE, unset NAME."
    );
    os::println!("Standalone ${{NAME}} expands outside quotes/delimiters, never in python -c.");
    os::println!(
        "cd [PATH] changes process cwd (default /); pwd prints it; paths may be relative."
    );
    os::println!("source PATH runs bounded shell scripts; see user/SHELL.md for exact rules.");
    os::println!("export NAME=VALUE inherits an environment; PATH searches up to 8 directories (default /bin).");
    os::println!(
        "Final & backgrounds a pipeline (4 jobs); jobs lists PIDs/status; fg %ID transfers input."
    );
    os::println!(
        "kill %ID cancels all job children; kill PID uses native cancellation, not signals."
    );
    os::println!(
        "terminal raw|cooked: raw default preserves TUIs; cooked adds line input, Ctrl-D EOF and all-stage Ctrl-C."
    );
    os::println!(
        "No stop/resume/PTY; raw foreground Ctrl-C belongs to the program; exit cleans up jobs."
    );
    0
}
