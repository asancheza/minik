//! Compile as a host library: native_console includes this same production file.
#![no_std]

#[path = "../apps/src/ui.rs"]
#[allow(dead_code)]
mod font;
