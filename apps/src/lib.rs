#![no_std]

pub mod arcade;
pub mod arcade_menu;
#[cfg(test)]
mod arcade_view_tests;
pub mod board_games;
pub mod breakout;
pub mod browser;
pub mod calculator;
pub mod calculator_client;
pub mod calculator_frontend;
pub mod calculator_ui;
pub mod calendar;
pub mod checkers;
pub mod chess;
pub mod classic_games;
pub mod console;
pub mod defense;
pub mod desktop;
pub mod document;
pub mod engine;
pub mod font;
pub mod game2048;
pub mod graphical_games;
pub mod image;
pub mod json;
pub mod mail_view;
pub mod markdown;
pub mod match3;
pub mod media;
#[cfg(feature = "modern-media")]
pub mod media_modern;
pub mod messages;
#[cfg(target_os = "none")]
pub mod messages_native;
pub mod messages_view;
pub mod mines;
pub mod music;
pub mod notes;
pub mod office_client;
pub mod office_decimal;
pub mod office_docs;
pub mod office_sheets;
pub mod office_storage;
pub mod office_ui;
pub mod paint_trace;
pub mod photo_booth;
pub mod photos;
pub mod quick_search;
pub mod recorder;
pub mod retained_surface;
pub mod sokoban;
pub mod solitaire;
pub mod store;
pub mod sudoku;
pub mod tetris;
pub mod ui;
pub mod utilities;
pub mod voice_memos;
pub mod web;
pub mod weather;
pub mod weather_view;
#[cfg(target_os = "none")]
pub mod weather_native;
pub mod whiteboard;
pub mod whiteboard_client;
pub mod wm;
pub mod world;

#[cfg(test)]
mod wm_menu_tests;

#[cfg(target_os = "none")]
pub mod runtime;
