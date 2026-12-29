use crate::game2048::Random;
pub use crate::mines::State;
#[path = "../../user/src/board_games.rs"]
mod model;
pub use model::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Local,
    Cpu,
}
impl Mode {
    pub fn toggled(self) -> Self {
        match self {
            Self::Local => Self::Cpu,
            Self::Cpu => Self::Local,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Local => "2 local players",
            Self::Cpu => "Human vs light CPU",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snake_turn_queue_growth_walls_and_finished_input() {
        let mut rng = Random::new(2);
        let mut game = Snake::new(&mut rng);
        let head = game.body[0];
        game.food = Some(head - WIDTH);
        game.turn(Direction::Left);
        game.tick(&mut rng);
        assert_eq!(game.body[0], head + 1, "reversal must not take effect");
        game.turn(Direction::Up);
        game.turn(Direction::Left);
        game.tick(&mut rng);
        assert_eq!(game.body[0], head + 1 - WIDTH);
        game.food = Some(game.body[0] - WIDTH);
        game.tick(&mut rng);
        assert_eq!(game.len, 4);
        for _ in 0..HEIGHT {
            game.tick(&mut rng);
        }
        assert_eq!(game.state, State::Lost);
        let before = game.body;
        game.tick(&mut rng);
        assert_eq!(game.body, before);
    }

    #[test]
    fn connect_gravity_full_columns_wins_and_restart() {
        let mut game = Connect4::default();
        for row in (0..6).rev() {
            assert_eq!(game.drop_piece(0), Ok(row * 7));
        }
        let before = game.moves;
        assert_eq!(game.drop_piece(0), Err(MoveError::FullColumn));
        assert_eq!(game.moves, before);
        assert_eq!(game.drop_piece(7), Err(MoveError::InvalidColumn));
        game = Connect4::default();
        for col in [0, 1, 0, 1, 0, 1, 0] {
            game.drop_piece(col).unwrap();
        }
        assert_eq!(game.state, ConnectState::Won(1));
        assert_eq!(game.drop_piece(2), Err(MoveError::Finished));
    }
}
