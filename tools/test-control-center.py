#!/usr/bin/env python3
"""Host-test the actual widget sampler; native APIs and drawing are explicit stubs."""
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent


def main():
    (ROOT / "build").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="control-center-", dir=ROOT / "build") as directory:
        source = Path(directory) / "checks.rs"
        source.write_text(
            "#![allow(dead_code)]\nextern crate self as minik_apps;\n"
            f'#[path = "{ROOT / "apps/src/desktop.rs"}"] pub mod desktop;\n'
            f'#[path = "{ROOT / "apps/src/wm.rs"}"] mod wm;\n'
            "use wm::Rect;\n"
            f'#[path = "{ROOT / "apps/src/bin/minikwm/widgets.rs"}"] mod widgets;\n'
            r"""
mod os {
    pub use std::{eprintln, println};
    pub type Result<T> = core::result::Result<T, i64>;
    pub const UNAVAILABLE: i64 = -1;
    pub const INVALID: i64 = -2;
    pub const TOO_LARGE: i64 = -3;
    pub fn unix_time() -> Result<u64> { Err(UNAVAILABLE) }
    pub fn error_message(_: i64) -> &'static str { "stubbed unavailable" }
    pub struct Network { pub address: [u8; 4] }
    pub fn network_info() -> Result<Network> { Err(UNAVAILABLE) }
    pub struct Memory { pub free_pages: u64, pub total_pages: u64 }
    pub fn memory_info() -> Result<Memory> { Err(UNAVAILABLE) }
    pub mod audio {
        pub fn master() -> super::Result<(u16, bool)> { Err(super::UNAVAILABLE) }
        pub fn set_master(_: u16, _: bool) -> super::Result<()> { Err(super::UNAVAILABLE) }
    }
    pub mod runtime {
        pub struct Cpu { pub user_us: u64, pub kernel_us: u64 }
        pub fn cpu_info(_: u64) -> super::Result<Option<Cpu>> { Ok(None) }
    }
}
mod ui { pub fn ui_advance(_: u8) -> i32 { 1 } }
struct Row<'a> { x: i32, y: i32, scale: i32, pixels: &'a mut [u32] }
impl Row<'_> {
    fn rounded(&mut self, _: Rect, _: i32, _: u32, _: u8) {}
    fn ui_text(&mut self, _: i32, _: i32, _: &str, _: u32) {}
    fn sized_text(&mut self, _: i32, _: i32, _: &str, _: u32, _: u16) {}
    fn circle(&mut self, _: i32, _: i32, _: i32, _: u32) {}
    fn icon_round(&mut self, _: Rect, _: i32, _: u32, _: u8) {}
}
fn clock_damage(update: &widgets::Update) -> Rect {
    let header = Rect { x: 0, y: 0, w: 1280, h: 32 };
    if update.attention { header.union(widgets::Widgets::attention_bounds(1280)) }
    else { header }
}
#[test]
fn widgets_idle_seconds_do_not_invalidate_attention() {
    let mut widgets = widgets::Widgets::default();
    for now in [0, 1000, 2000, 3000, 10_000] {
        let update = widgets.sample(now, false).unwrap();
        assert!(update.telemetry);
        assert!(!update.attention, "no attention change at {now}");
        let damage = clock_damage(&update);
        assert_eq!((damage.w, damage.h, damage.w * damage.h), (1280, 32, 40960));
        let unchanged = widgets.sample(now + 1, false).unwrap();
        assert!(!unchanged.telemetry && !unchanged.attention);
    }
}
#[test]
fn widgets_notice_and_focus_expiry_invalidate_once_between_samples() {
    let mut widgets = widgets::Widgets::default();
    widgets.sample(0, false).unwrap();
    assert!(widgets.attention.observe(1, 25));
    widgets.sample(3000, false).unwrap();
    let expiry = widgets.sample(3025, false).unwrap();
    assert!(!expiry.telemetry && expiry.attention);
    let damage = clock_damage(&expiry);
    assert_eq!((damage.w, damage.h, damage.w * damage.h), (1280, 102, 130560));
    assert!(!widgets.sample(3026, false).unwrap().attention);
    widgets.select_focus(2, 4000).unwrap();
    assert!(widgets.attention.observe(2, 4001));
    widgets.sample(3_603_000, false).unwrap();
    let summary = widgets.sample(3_604_000, false).unwrap();
    assert!(summary.telemetry && summary.attention);
    assert!(widgets.attention.summary && widgets.attention.visible(3_604_000));
    assert!(!widgets.sample(3_604_001, false).unwrap().attention);
    assert!(widgets.sample(3_607_000, false).unwrap().attention);
    assert!(!widgets.sample(3_608_000, false).unwrap().attention);
}
""")
        binary = Path(directory) / "checks"
        subprocess.run(["rustc", "--test", "--edition=2021", str(source),
                        "-o", str(binary)], cwd=ROOT, check=True)
        subprocess.run([str(binary), "widgets_"], check=True)


if __name__ == "__main__":
    main()
