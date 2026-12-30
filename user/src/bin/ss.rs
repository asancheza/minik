#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let args = os::require(os::argv(), "ss: args");
    let (mut tcp, mut udp, mut listen, mut all) = (false, false, false, false);
    let mut owners = os::require(os::control::identity(), "ss: identity").uid == 0;
    for arg in args.iter().skip(1) {
        match arg {
            "--help" | "-h" => {
                os::println!("usage: ss [-t] [-u] [-l|-a] [-n] [-p] [--all-users]");
                os::println!(
                    "Numeric native sockets; -l listeners, -a all states; root sees all owners."
                );
                os::println!(
                    "Other users see only their current process; --all-users requires UID 0."
                );
                os::println!("RX is currently buffered bytes, not lifetime traffic. PID and handle are always shown.");
                return 0;
            }
            "--all-users" => owners = true,
            value if value.starts_with('-') => {
                for flag in value[1..].bytes() {
                    match flag {
                        b't' => tcp = true,
                        b'u' => udp = true,
                        b'l' => listen = true,
                        b'a' => all = true,
                        b'n' | b'p' => {}
                        _ => {
                            os::eprintln!("ss: unsupported option {}", arg);
                            return 2;
                        }
                    }
                }
            }
            _ => {
                os::eprintln!("ss: unexpected argument {}", arg);
                return 2;
            }
        }
    }
    os::println!("PROTO STATE RX-BYTES UNACK LOCAL PEER PID HANDLE ERROR");
    for index in 0..16 {
        let Some(s) = os::require(os::socket_diagnostic(index, owners), "ss: sockets") else {
            break;
        };
        if (tcp || udp) && !(tcp && s.kind == os::TCP || udp && s.kind == os::UDP) {
            continue;
        }
        let listening = s.state == 3 || s.kind == os::UDP && s.state == 0 && s.local.port != 0;
        if listen && !listening || !listen && !all && s.kind == os::TCP && s.state != 2 {
            continue;
        }
        let state = match s.state {
            0 => "UNCONN",
            1 => "SYN-SENT",
            2 => "ESTAB",
            3 => "LISTEN",
            4 => "CLOSING",
            _ => "ERROR",
        };
        os::println!(
            "{} {} {} {} {}:{} {}:{} {} {} {}",
            if s.kind == os::TCP { "tcp" } else { "udp" },
            state,
            s.received_bytes,
            s.unacknowledged_bytes,
            os::Ipv4(s.local.address),
            s.local.port,
            os::Ipv4(s.peer.address),
            s.peer.port,
            s.owner,
            s.handle,
            s.error
        );
    }
    0
}
