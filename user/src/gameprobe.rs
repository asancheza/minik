use crate::{
    self as os,
    games::*,
    terminal::{Key, Keys},
};

fn check(condition: bool, message: &str) {
    if !condition {
        os::println!("probe games: FAILED: {}", message);
        os::exit(1);
    }
}

pub fn run() -> i32 {
    let mut keys = Keys::default();
    for (sequence, expected, legacy) in [
        (&b"\x1b[A"[..], Key::Up, b'k'),
        (&b"\x1bOB"[..], Key::Down, b'j'),
        (&b"\x1b[C"[..], Key::Right, b'\r'),
        (&b"\x1bOD"[..], Key::Left, 127),
        (&b"\x1b[5~"[..], Key::PageUp, b'K'),
        (&b"\x1b[6~"[..], Key::PageDown, b'J'),
    ] {
        for &byte in &sequence[..sequence.len() - 1] {
            check(keys.decode_key(byte).is_none(), "partial typed sequence");
        }
        check(
            keys.decode_key(sequence[sequence.len() - 1]) == Some(expected),
            "typed arrow",
        );
        let mut old = Keys::default();
        let mut result = None;
        for &byte in sequence {
            result = old.decode(byte);
        }
        check(result == Some(legacy), "legacy mappings");
    }
    check(
        keys.decode_key(b'\r') == Some(Key::Byte(b'\r')),
        "Enter is not Right",
    );
    for prefix in [&b"\x1b"[..], &b"\x1b["[..], &b"\x1bO"[..], &b"\x1b[5"[..]] {
        for quit in [b'q', 3] {
            for &byte in prefix {
                keys.decode_key(byte);
            }
            check(
                keys.decode_key(quit) == Some(Key::Byte(quit)),
                "quit partial sequence",
            );
        }
    }
    let mut random = Random::new(1);
    let mut snake = Snake::new(&mut random);
    snake.food = Some(CELLS - 1);
    let start = snake.body[0];
    snake.turn(Direction::Left);
    snake.tick(&mut random);
    check(snake.body[0] == start + 1, "reject reversal");
    snake.turn(Direction::Up);
    snake.turn(Direction::Left);
    snake.turn(Direction::Down);
    snake.tick(&mut random);
    check(snake.body[0] == start + 1 - WIDTH, "one turn per tick");
    snake.len = 4;
    snake.body[..4].copy_from_slice(&[WIDTH + 1, WIDTH, 2 * WIDTH, 2 * WIDTH + 1]);
    // At the next tick the tail leaves this cell.
    snake = tail_fixture(snake, Direction::Down);
    snake.tick(&mut random);
    check(
        snake.state == State::Playing && snake.body[0] == 2 * WIDTH + 1,
        "vacating tail",
    );
    snake = Snake::new(&mut random);
    snake.food = Some(snake.body[0] + 1);
    snake.tick(&mut random);
    check(
        snake.len == 4 && !snake.body[..snake.len].contains(&snake.food.unwrap()),
        "growth and food",
    );
    for _ in 0..WIDTH {
        snake.tick(&mut random);
    }
    check(snake.state == State::Lost, "wall collision");
    snake = Snake::new(&mut random);
    snake.len = 4;
    snake.body[..4].copy_from_slice(&[WIDTH + 1, WIDTH, 2 * WIDTH, 2 * WIDTH + 1]);
    snake = tail_fixture(snake, Direction::Left);
    snake.tick(&mut random);
    check(snake.state == State::Lost, "self collision");
    snake = Snake::new(&mut random);
    // A continuous serpentine body covers every cell except the food at (0,0).
    let mut index = 0;
    for y in 0..HEIGHT {
        for col in 0..WIDTH {
            let x = if y % 2 == 0 { col } else { WIDTH - 1 - col };
            if y != 0 || x != 0 {
                snake.body[index] = y * WIDTH + x;
                index += 1;
            }
        }
    }
    snake.len = CELLS - 1;
    snake.food = Some(0);
    snake = tail_fixture(snake, Direction::Left);
    snake.tick(&mut random);
    check(
        snake.state == State::Won && snake.len == CELLS && snake.food.is_none(),
        "full board win",
    );
    os::println!("probe games: snake reversals, tail, growth, collisions and full-board win OK");

    let mut mines = Mines {
        generated: true,
        ..Mines::default()
    };
    for cell in MINE_CELLS - MINE_COUNT..MINE_CELLS {
        mines.mines[cell] = true;
        super::neighbors(cell, |neighbor| mines.adjacent[neighbor] += 1);
    }
    mines.flag(1);
    mines.reveal(0, &mut random);
    check(
        !mines.revealed[1]
            && mines.safe_revealed == MINE_CELLS - MINE_COUNT - 1
            && mines.state == State::Playing,
        "bounded zero flood preserves flags and counts each cell once",
    );
    mines.flag(1);
    mines.reveal(1, &mut random);
    check(
        mines.state == State::Won,
        "last flagged safe cell prevents win",
    );
    for first in 0..MINE_CELLS {
        let mut mines = Mines::default();
        mines.flag(first);
        mines.reveal(first, &mut random);
        check(
            mines.safe_revealed == 0 && !mines.generated,
            "flag blocks first reveal",
        );
        mines.flag(first);
        mines.reveal(first, &mut random);
        check(
            !mines.mines[first] && mines.revealed[first] && mines.state != State::Lost,
            "first reveal safe",
        );
        check(
            mines.mines.iter().filter(|&&m| m).count() == MINE_COUNT,
            "mine count",
        );
        for cell in 0..MINE_CELLS {
            let (x, y) = (cell % MINE_WIDTH, cell / MINE_WIDTH);
            let mut count = 0;
            for row in y.saturating_sub(1)..=(y + 1).min(MINE_WIDTH - 1) {
                for col in x.saturating_sub(1)..=(x + 1).min(MINE_WIDTH - 1) {
                    if row * MINE_WIDTH + col != cell && mines.mines[row * MINE_WIDTH + col] {
                        count += 1;
                    }
                }
            }
            check(mines.adjacent[cell] == count, "adjacency counts and edges");
        }
        for cell in 0..MINE_CELLS {
            if !mines.mines[cell] {
                mines.reveal(cell, &mut random);
            }
        }
        check(
            mines.state == State::Won && mines.safe_revealed == MINE_CELLS - MINE_COUNT,
            "all safe win",
        );
        let revealed = mines.safe_revealed;
        mines.reveal(first, &mut random);
        check(mines.safe_revealed == revealed, "no double counting");
    }
    let mut mines = Mines::default();
    mines.reveal(0, &mut random);
    let mine = mines.mines.iter().position(|&m| m).unwrap();
    mines.flag(mine);
    mines.reveal(mine, &mut random);
    check(mines.state == State::Playing, "flag blocks mine");
    mines.flag(mine);
    mines.reveal(mine, &mut random);
    check(mines.state == State::Lost, "mine loss");
    os::println!("probe games: first-reveal safety, flags, adjacency, flood fill and win/loss OK");
    connect4();
    os::println!("probe games: typed keys, legacy mappings and partial-sequence quit OK");
    0
}

fn connect4() {
    let mut game = Connect4::default();
    check(
        game.drop_piece(CONNECT_WIDTH) == Err(MoveError::InvalidColumn)
            && game.moves == 0
            && game.player == 1,
        "invalid column preserves turn",
    );
    for row in (0..CONNECT_HEIGHT).rev() {
        check(game.drop_piece(2) == Ok(row * CONNECT_WIDTH + 2), "gravity");
    }
    let board = game.board;
    check(
        game.drop_piece(2) == Err(MoveError::FullColumn)
            && game.board == board
            && game.moves == 6
            && game.player == 1,
        "full column preserves board, count and turn",
    );
    for sequence in [
        &[0, 0, 1, 1, 2, 2, 3][..],
        &[0, 1, 0, 1, 0, 1, 0][..],
        &[0, 1, 1, 2, 4, 2, 2, 3, 4, 3, 5, 3, 3][..],
        &[6, 5, 5, 4, 2, 4, 4, 3, 2, 3, 1, 3, 3][..],
        &[6, 0, 6, 1, 5, 2, 5, 3][..],
    ] {
        game = Connect4::default();
        for (index, &column) in sequence.iter().enumerate() {
            check(game.state == ConnectState::Playing, "no premature win");
            check(
                game.drop_piece(column as usize).is_ok(),
                "legal winning sequence",
            );
            if index + 1 < sequence.len() {
                check(
                    game.player == (index as u8 + 1) % 2 + 1,
                    "alternating turns",
                );
            }
        }
        check(
            game.state == ConnectState::Won((sequence.len() as u8 - 1) % 2 + 1),
            "four win directions and both players",
        );
        let board = game.board;
        check(
            game.drop_piece(4) == Err(MoveError::Finished) && game.board == board,
            "finished board frozen",
        );
    }
    game = Connect4::default();
    let draw = [
        1, 1, 6, 6, 2, 3, 1, 6, 6, 6, 3, 3, 2, 1, 3, 4, 4, 3, 1, 6, 3, 4, 1, 0, 0, 5, 4, 2, 0, 0,
        0, 2, 2, 0, 4, 5, 5, 5, 2, 4, 5, 5,
    ];
    for column in draw {
        check(
            game.state == ConnectState::Playing,
            "draw remains live until last move",
        );
        check(game.drop_piece(column).is_ok(), "legal draw sequence");
    }
    check(
        game.state == ConnectState::Draw && game.moves == CONNECT_CELLS && !game.board.contains(&0),
        "full-board draw without four",
    );
    game = Connect4::default();
    check(
        game.board == [0; CONNECT_CELLS]
            && game.player == 1
            && game.moves == 0
            && game.state == ConnectState::Playing,
        "restart resets round",
    );
    os::println!("probe games: Connect4 gravity, turns, full columns, four win directions, draw and restart OK");
}

fn tail_fixture(mut snake: Snake, direction: Direction) -> Snake {
    snake.direction = direction;
    snake.pending = direction;
    snake.turned = false;
    snake
}
