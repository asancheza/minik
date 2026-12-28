#![no_std]

pub mod browser;
pub mod calculator;
pub mod console;
pub mod desktop;
pub mod document;
pub mod engine;
pub mod font;
pub mod game2048;
pub mod graphical_games;
pub mod image;
pub mod json;
pub mod markdown;
pub mod media;
pub mod mines;
pub mod sudoku;
pub mod tetris;
pub mod ui;
pub mod web;
pub mod wm;

#[cfg(target_os = "none")]
pub mod runtime;
