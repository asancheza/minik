#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    let mut buffer = [0; os::MAX_ARGS];
    let args = os::require(os::args(&mut buffer), "browse: args");
    let mut parts = args.split_whitespace().skip(1);
    let Some(url) = parts.next().filter(|_| parts.next().is_none()) else {
        os::println!("usage: browse http[s]://HOST[:PORT]/PATH");
        return 2;
    };
    match os::http::get(url) {
        Ok(response) => {
            os::println!("HTTP {} | {}", response.status, response.url);
            os::html::render(response.body(), &response.url);
            if response.status >= 400 {
                os::println!("browse: HTTP status {}", response.status);
                22
            } else {
                0
            }
        }
        Err(error) => {
            os::println!("browse: {}", error);
            1
        }
    }
}
