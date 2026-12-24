#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    os::println!("init: pid 1 ready; launching /bin/sh");
    loop {
        let pid = os::require(os::spawn("/bin/sh"), "init: spawn shell");
        let status = os::require(os::wait(pid), "init: wait shell");
        os::println!("init: shell exited ({}); restarting", status);
    }
}
