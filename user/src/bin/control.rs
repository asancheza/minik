#![no_std]
#![no_main]
use minik_user::{self as os, control as ctl};
os::entry!(main);

fn number(value: Option<&str>, radix: u32) -> u64 {
    value
        .and_then(|s| u64::from_str_radix(s, radix).ok())
        .unwrap_or_else(|| os::fail("control: numeric argument", os::INVALID))
}
fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "control: args");
    let mut words = args.split_whitespace().skip(1);
    let result = match words.next() {
        Some("jail-info") => {
            let info = os::require(os::jail_info(), "control: jail info");
            os::println!("jail={} network={}", info.handle, info.network);
            Ok(())
        }
        Some("id") => {
            let id = os::require(ctl::identity(), "control: identity");
            let g = os::require(ctl::group_info(0), "control: group");
            os::println!("uid={} gid={} group={}", id.uid, id.gid, g.handle);
            Ok(())
        }
        Some("stat") => {
            let path = words.next().unwrap_or("/");
            let s = os::require(ctl::stat(path), "control: stat");
            os::println!(
                "node={} kind={} size={} uid={} gid={} mode={:03o}",
                s.node,
                s.kind,
                s.size,
                s.uid,
                s.gid,
                s.mode
            );
            Ok(())
        }
        Some("chmod") => {
            let mode = number(words.next(), 8);
            ctl::chmod(words.next().unwrap_or(""), mode)
        }
        Some("chown") => {
            let uid = number(words.next(), 10);
            let gid = number(words.next(), 10);
            ctl::chown(words.next().unwrap_or(""), uid, gid)
        }
        Some("create") => {
            let handle = os::require(
                ctl::group_create(number(words.next(), 10)),
                "control: create",
            );
            os::println!("group={}", handle);
            Ok(())
        }
        Some("remove") => ctl::group_remove(number(words.next(), 10)),
        Some("limit") => {
            let handle = number(words.next(), 10);
            ctl::group_limit(
                handle,
                os::GroupLimits {
                    pages: number(words.next(), 10),
                    tasks: number(words.next(), 10),
                    cpu_ms: number(words.next(), 10),
                },
            )
        }
        Some("attach") => {
            let pid = number(words.next(), 10);
            ctl::group_attach(pid, number(words.next(), 10))
        }
        Some("group") => {
            let handle = words.next().map(|s| number(Some(s), 10)).unwrap_or(0);
            let g = os::require(ctl::group_info(handle), "control: group");
            os::println!("group={} parent={} pages={}/{} tasks={}/{} processes={} cpu_total_ms={} cpu_period_ms={}/{} period_ms={}",
                g.handle, g.parent, g.pages, g.limits.pages, g.tasks, g.limits.tasks, g.processes,
                g.cpu_total_ms, g.cpu_period_ms, g.limits.cpu_ms, os::GROUP_PERIOD_MS);
            Ok(())
        }
        Some("run") => {
            let mut fields = args.splitn(6, ' ').skip(2);
            let uid = number(fields.next(), 10);
            let gid = number(fields.next(), 10);
            let group = number(fields.next(), 10);
            let command = fields.next().unwrap_or("");
            if group != 0 {
                os::require(ctl::group_attach(0, group), "control: attach");
            }
            os::require(ctl::set_identity(uid, gid), "control: drop identity");
            let pid = os::require(os::spawn(command), "control: spawn");
            return os::require(os::wait(pid), "control: wait");
        }
        Some("profile") => {
            let mut fields = args.splitn(4, ' ').skip(2);
            let profile = match fields.next() {
                Some("light") => os::NATIVE_PROFILE_LIGHT,
                Some("large") => os::NATIVE_PROFILE_LARGE,
                _ => os::fail("control: profile must be light or large", os::INVALID),
            };
            let command = fields.next().unwrap_or("");
            let argv = os::require(os::arguments::parse(command), "control: profile argv");
            let program = argv.iter().next().unwrap_or("");
            let pid = os::require(
                os::spawn_profile_vector(program, command, &argv, None, profile),
                "control: profile spawn",
            );
            let status = os::require(os::pty::wait(pid), "control: profile wait");
            os::println!(
                "profile: wait kind={} status={} detail={}",
                status.kind,
                status.status,
                status.detail
            );
            return status.status as i32;
        }
        Some("jail") => {
            let mut fields = args.splitn(7, ' ').skip(2);
            let root = fields.next().unwrap_or("");
            let uid = u32::try_from(number(fields.next(), 10))
                .unwrap_or_else(|_| os::fail("control: uid", os::INVALID));
            let gid = u32::try_from(number(fields.next(), 10))
                .unwrap_or_else(|_| os::fail("control: gid", os::INVALID));
            let group = number(fields.next(), 10);
            let command = fields.next().unwrap_or("");
            if command.is_empty() {
                os::fail("control: command", os::INVALID);
            }
            if group != 0 {
                os::require(ctl::group_attach(0, group), "control: attach");
            }
            os::require(os::jail_enter(root, uid, gid), "control: jail");
            let pid = os::require(os::spawn(command), "control: spawn");
            return os::require(os::wait(pid), "control: wait");
        }
        _ => {
            os::println!("control id | stat PATH | chmod OCTAL PATH | chown UID GID PATH\ncontrol create PARENT | remove GROUP | limit GROUP PAGES TASKS CPU_MS\ncontrol attach PID GROUP | group [GROUP] | run UID GID GROUP COMMAND\ncontrol profile light|large COMMAND\ncontrol jail ROOT UID GID GROUP COMMAND | jail-info\nJail: nonzero UID/GID, fresh console FDs, no network, irreversible.\nZero limits mean unlimited; CPU period is 100 ms. Run/jail group 0 keeps membership.");
            Ok(())
        }
    };
    os::require(result, "control");
    0
}
