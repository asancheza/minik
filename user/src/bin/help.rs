#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    os::println!("Minik commands (independent Rust ELF programs plus upstream MicroPython):");
    os::println!("  ls [PATH]           list a directory (default /)");
    os::println!("  echo [TEXT]         print text");
    os::println!("  cat PATH            print a file (up to 4096 bytes)");
    os::println!("  mkdir PATH          create a RAM directory");
    os::println!("  touch PATH          create an empty RAM file");
    os::println!("  write PATH TEXT     create/replace a RAM text file");
    os::println!("  ps                  show processes and parents");
    os::println!("  mem                 show pages and test a user allocation");
    os::println!("  ip                  show IPv4, MAC and packet counters");
    os::println!("  arp                 show the ARP neighbor cache");
    os::println!("  ping [HOST] [COUNT]  resolve a name and send ICMP echoes");
    os::println!("  nslookup NAME [DNS_IPV4 [PORT]]  resolve an IPv4 DNS record");
    os::println!("  udp HOST PORT TEXT  send a datagram and print one reply");
    os::println!("  tcp HOST PORT TEXT  connect, send text, read until peer EOF");
    os::println!("  netprobe [PORT]     exercise socket ownership and transport");
    os::println!("  python              upstream MicroPython REPL (Ctrl-D exits)");
    os::println!("  python -c SOURCE    execute Python source; no outer shell quotes");
    os::println!("  python /PATH.py     run a Python source file from RAMFS");
    os::println!("  probe               test syscall pointer validation");
    os::println!("  fault [kernel|nx]   test process isolation");
    os::println!("  halt                stop the virtual machine");
    os::println!("  exit                shell builtin; init restarts the shell");
    0
}
