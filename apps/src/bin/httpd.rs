#![no_std]
#![no_main]
minik_user::entry!(main);
fn main() -> i32 {
    minik_apps::runtime::entry("httpd", minik_apps::runtime::server::httpd)
}
