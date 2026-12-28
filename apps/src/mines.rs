pub use crate::game2048::Random;
pub const MINE_WIDTH: usize = 9;
pub const MINE_CELLS: usize = MINE_WIDTH * MINE_WIDTH;
pub const MINE_COUNT: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Playing,
    Lost,
    Won,
}

#[path = "../../user/src/mines.rs"]
mod model;
pub use model::Mines;
