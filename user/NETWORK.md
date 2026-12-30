# Native network utilities

These are real native Rust programs using Minik's IPv4 stack, not wrappers
around host Linux commands. The freestanding SSH backend uses established
upstream libraries; see `user/ssh/NOTICE` for its source and license details.

The eight new binaries are **disk-only**, like `cp` and `tar`. `make image`
builds and stages them but does not spend the deliberately bounded 64 RAMFS
nodes on additional embedded commands. Existing embedded tools and their
pagination/resource budgets remain unchanged.

## Installation

Use the existing offline installer on a **stopped private v4 image**, never a
running or production disk. Provision and boot it once as described in
`FILETOOLS.md`, then create a different image:

```sh
python3 tools/upgrade-image.py build/private-v4.img build/private-network.img --format 4 \
  --add /data/bin/dig=target/x86_64-unknown-none/release/embedded/dig \
  --add /data/bin/nc=target/x86_64-unknown-none/release/embedded/nc \
  --add /data/bin/ssh=target/x86_64-unknown-none/release/embedded/ssh \
  --add /data/bin/ss=target/x86_64-unknown-none/release/embedded/ss \
  --add /data/bin/telnet=target/x86_64-unknown-none/release/embedded/telnet \
  --add /data/bin/traceroute=target/x86_64-unknown-none/release/embedded/traceroute \
  --add /data/bin/ifconfig=target/x86_64-unknown-none/release/embedded/ifconfig \
  --add /data/bin/route=target/x86_64-unknown-none/release/embedded/route
```

Invoke `/data/bin/dig`, or run `export PATH=/bin:/data/bin` in the guest.
Quoted arguments use Minik's native argv; existing 512-byte argument limits
apply. `--help` describes each command's exact supported syntax.

| Command | Behavior and bounds |
| --- | --- |
| `ssh --host-key-sha256 HEX --password-file /PATH [-p PORT] USER@HOST -- COMMAND...` | Real SSHv2 remote-command execution using pinned libssh2/Mbed TLS. A trusted 64-hex SHA-256 host-key pin is checked before one password authentication attempt. Passwords are read from a file, not argv. Remote stdout/stderr and status are propagated; stdin is EOF. Bound: 30-second session and 256-KiB combined output. No interactive shell, public-key authentication, Ed25519, forwarding, SFTP or verification bypass. See [SSH details](ssh/README.md) for precise algorithms, password-file protection and deadline limits. |
| `dig [@SERVER] NAME [TYPE] [-p PORT] [+tcp]` | A, AAAA, NS, MX, TXT, SOA, PTR, CNAME, SRV and CAA records, with TTL, answer/authority/additional sections, server, transport, timing, flags and RCODE. `-x IPV4` forms a reverse PTR query. Queries use IPv4 UDP with truncation-to-TCP fallback; `+tcp` forces TCP. Checked compression, question/ID correlation and 4096-byte responses. AAAA is DNS data, not IPv6 connectivity. No DNSSEC validation. Nonzero DNS RCODE exits 3; malformed/I/O errors exit 1. |
| `nc [-v] [-z] [-w MS] HOST PORT` | Bounded bidirectional TCP. Piped stdin EOF sends FIN without dropping received bytes, so a server can reply after EOF. `-z` tests a TCP connection without application payload. `nc -l [-w MS] PORT` accepts one client. `-u` selects a UDP client, not UDP port-open detection or a UDP listener. After stdin EOF, UDP receives until its idle bound; no reply is an error. `-w` bounds connect/accept/I/O and idle time, 1..5000 ms, default 5000. `-n` requires a numeric IPv4 target. |
| `telnet [-w MS] HOST [PORT]` | Port 23 by default; real NVT CR/LF and escaped IAC processing, incremental ECHO/suppress-go-ahead negotiation, bounded subnegotiation, refusal of unsupported options. Console Ctrl-] disconnects. Plaintext, not secure remote access. No terminal-type/window-size negotiation or remote ANSI execution; use SSH for secure sessions. |
| `ss [-t] [-u] [-l\|-a] [-n] [-p] [--all-users]` | Numeric TCP/UDP state, buffered receive bytes, unacknowledged bytes, local/peer, PID, handle and last error. Root sees all socket owners; other identities can inspect only the command's current process under the existing ABI. `--all-users` requires root. RX is a current queue size, not cumulative traffic. No invented throughput. |
| `traceroute [-n] [-m HOPS] [-q PROBES] [-w MS] HOST` | Native ICMP echo with increasing IPv4 TTL; correlates ICMP time-exceeded/unreachable quotations and echo replies by addresses, identifier and sequence. Prints actual responding router addresses, RTT, unreachable codes and `*` timeouts. Defaults: 30 hops, one probe, 1000 ms. Limits: 64 hops, three probes, 5000 ms/probe. Exit 0 only when destination responds; no UDP/TCP traceroute, reverse lookup or IPv6. |

`traceroute -f FIRST_HOP` starts at a selected TTL between 1 and `-m`,
without pretending an earlier hop was observed. Short boolean options can
combine in `nc` (for example `-vz`) and `ss` (for example `-lnt`).

Stream payloads are byte-preserving in pipes/files. Console output escapes
untrusted control bytes rather than executing terminal control sequences.
The kernel still has 16 global socket slots and stop-and-wait TCP; these
commands do not imply Linux performance or a general POSIX networking ABI.

## Enhanced curl

The existing embedded `curl` retains `-i`, `-f`, `-o`, verified HTTPS,
bounded bodies and its legacy GET redirect behavior. It now supports:

```text
curl -I https://example.com/
curl -X POST -H "Content-Type: application/json" -d '{"hello":"world"}' URL
curl -m 5 --connect-timeout 1.5 --no-location URL
```

`-X` supports GET, HEAD, POST, PUT, PATCH, DELETE and OPTIONS. `-d`/`--data`
and `--data-raw` are literal data, not host file expansion; repeated data flags
are rejected. `-H` supports up to 16 checked custom headers. Host, framing,
connection, encoding and upgrade overrides are refused. `-I` prints headers
without waiting for a body even when Content-Length describes a GET response.

Combined boolean flags such as `-fsSL` are accepted. `-s` suppresses status
and runtime diagnostics without changing exit status; `-S` restores diagnostics
with `-s`, as in `-sS`.

`-m`/`--max-time` is an end-to-end deadline covering DNS, TCP, TLS and response
work (default 30 seconds, maximum 300); `--connect-timeout` caps each TCP
connection (default 3 seconds, maximum 5). Durations accept up to three
fractional decimal digits. `-L` retains the existing maximum of five redirects;
`--no-location` prints the redirect response instead. Mutation methods and
requests with bodies are never replayed on redirect. All custom headers are
permanently removed when a redirect changes origin. HTTPS-to-HTTP redirects
are refused; explicit HTTP requests are plaintext.

The separate browser/mail API's HTTPS-only credential policy is unchanged.
No `-k`, automatic credential replay, compression or unbounded download is
introduced. Responses remain capped at 256 KiB; `-f` checks status before
opening/truncating an output file. Existing non-`-f` HTTP error-body behavior
and exit 22 are retained.

## Native IPv4 configuration

`ip` shows the single RTL8139 interface, IP/netmask, gateway, DNS, DHCP lease,
administrative link state and real packet counters. `ifconfig`, `route`, `ip`
and `arp` share the same native kernel state; they are not display-only aliases.
Examples:

```text
ip addr show dev eth0
ip addr replace 10.0.2.16/24 dev eth0
ifconfig eth0 10.0.2.15 netmask 255.255.255.0
ip link set dev eth0 down
ifconfig eth0 up
route -n
ip route get 198.51.100.7
ip route add 198.51.100.0/24 via 10.0.2.2 dev eth0 metric 10
ip route replace default via 10.0.2.2
route del -net 198.51.100.0 netmask 255.255.255.0
ip neigh show dev eth0
ip neigh replace 10.0.2.90 lladdr 02:00:00:00:00:90 nud permanent dev eth0
arp -n
arp -d 10.0.2.90
ip neigh flush dev eth0
ip dhcp 1500
ip renew 1500
ip static 10.0.2.15/24 10.0.2.2 10.0.2.3
```

All changes require UID 0 and no open sockets, pending probes or DHCP
transaction. Busy/unauthorized/invalid requests leave configuration unchanged.
Read-only inspection remains unprivileged outside network-disabled jails.
Settings are volatile, not a persistent startup configuration.

- **Address:** one primary IPv4 address, prefixes 1..32. `ip addr add` refuses
  an existing address; `replace` or `ifconfig` changes it. `del ADDRESS/PREFIX`
  requires an exact match; `flush dev eth0` removes it. No address means
  ordinary networking is down, but DHCP can acquire a new one. `ifconfig eth0
  0.0.0.0` also removes the address. Address/static/DHCP commits clear manual
  routes and all neighbors. A gateway is retained by address replacement only
  when still valid on the new subnet; otherwise configure a new one. `/31`
  accepts both point-to-point hosts; `/32` is a host-only connected route.
- **Link:** administrative `up`/`down`, not hardware carrier detection.
  Down blocks packet receive/transmit and clears neighbors while retaining the
  address/routes. Static configuration can be prepared while down; DHCP requires
  link up. No fake loopback device, changeable MTU or MAC programming.
- **Routes:** connected subnet, optional default gateway and eight manual
  prefixes. The actual send path uses longest-prefix matching; metric is
  displayed/stored (one entry per prefix, not ECMP or parallel alternatives).
  `via` must be a usable on-link gateway, distinct from the local address.
  Delivery to the interface's own address stays local, before route selection.
  A non-default route without `via` resolves the destination directly by ARP.
  Prefixes must be canonical network addresses, not silently masked host bits.
  The connected route cannot be manually replaced/deleted.
  `ip route flush` removes manual/default routes, keeping the connected route.
  No match fails immediately without ARP for `0.0.0.0`.
  Legacy `route add|del default gw IP`, `-net NETWORK netmask MASK` and
  `-host IP` operate on the same table. All output is numeric.
- **Neighbors:** eight real entries. Learned entries expire after 60 seconds;
  `arp -s` and `ip neigh add|replace ... lladdr MAC` install permanent entries.
  Only on-link peers and nonzero unicast MACs are accepted. Permanent entries
  cannot be overwritten by incoming traffic or evicted by dynamic learning.
  Add refuses duplicates; replace upserts; delete requires an existing entry.
  Flush, link down, address reconfiguration and reboot remove permanent entries.
  Full fixed tables produce an explicit error.
- **DNS/DHCP:** `ip dns` reads the resolver; `ip dns IP` switches to static
  configuration with that resolver, clearing manual routes/neighbors.
  `ip static` without operands still restores QEMU defaults; explicit static
  configuration accepts optional gateway/DNS (omitted means disabled).
  DHCP renewal/expiry retains its existing bounded transaction semantics;
  a successful lease commit resets manual routes/neighbors.

`ip sockets [--all]`, `ping`, `nslookup`, `tcp` and `udp` remain available.
This is a supported subset, not the whole Linux networking suite: multiple
NICs/addresses, IPv6, bridges/VLANs, policy routing, nftables, ethtool, mtr and
tcpdump are not implemented. Unsupported syntax fails instead of pretending
to configure unsupported kernel features.

## Local fixtures

After building an ISO, run `python3 tools/network-cli.py --iso build/minik.iso`
inside the Docker `/work` container. It provisions disposable private disks,
installs the staged command ELFs, and uses loopback-only DNS/TCP/UDP/Telnet/HTTP
fixtures. It checks actual guest protocol behavior, packet TTL/checksums,
post-FIN payloads, redirect/deadline policies and resource reclamation.
Configuration cases cover real packet source/MAC changes, longest-prefix
routing, bounded tables, permanent-neighbor protection, address/link changes,
DHCP recovery, root/jail/busy checks and exact page reclamation.
`tools/ssh.py` provides separate local OpenSSH interoperability fixtures.
