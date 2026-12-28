pub const WIDTH: i32 = 480;
pub const HEIGHT: i32 = 300;
pub const BRICK_COLS: usize = 10;
pub const BRICK_ROWS: usize = 4;
pub const BRICKS: usize = BRICK_COLS * BRICK_ROWS;
pub const PADDLE_WIDTH: i32 = 72;
const RADIUS: i32 = 4;
const UNIT: i32 = 256;

pub struct Board {
    pub bricks: [bool; BRICKS],
    pub paddle: i32,
    pub x: i32,
    pub y: i32,
    pub score: u64,
    pub lives: u8,
    pub won: bool,
    pub lost: bool,
    pub serving: bool,
    vx: i32,
    vy: i32,
}

impl Default for Board {
    fn default() -> Self {
        Self {
            bricks: [true; BRICKS],
            paddle: (WIDTH - PADDLE_WIDTH) / 2,
            x: WIDTH / 2 * UNIT,
            y: (HEIGHT - 24) * UNIT,
            vx: 2 * UNIT,
            vy: -3 * UNIT,
            score: 0,
            lives: 3,
            won: false,
            lost: false,
            serving: true,
        }
    }
}

impl Board {
    pub fn move_paddle(&mut self, x: i32) {
        if self.won || self.lost {
            return;
        }
        self.paddle = x.clamp(0, WIDTH - PADDLE_WIDTH);
        if self.serving {
            self.x = (self.paddle + PADDLE_WIDTH / 2) * UNIT;
        }
    }
    pub fn launch(&mut self) {
        if !self.won && !self.lost {
            self.serving = false;
        }
    }
    pub fn ball(&self) -> (i32, i32) {
        (self.x / UNIT, self.y / UNIT)
    }
    pub fn tick(&mut self) {
        if self.serving || self.won || self.lost {
            return;
        }
        let (old_x, old_y) = self.ball();
        self.x += self.vx;
        self.y += self.vy;
        let (mut x, mut y) = self.ball();
        if x < RADIUS || x > WIDTH - RADIUS {
            self.vx = -self.vx;
            x = x.clamp(RADIUS, WIDTH - RADIUS);
            self.x = x * UNIT;
        }
        if y < RADIUS {
            self.vy = self.vy.abs();
            y = RADIUS;
            self.y = y * UNIT;
        }
        if self.vy > 0
            && old_y + RADIUS <= HEIGHT - 16
            && y + RADIUS >= HEIGHT - 16
            && x + RADIUS >= self.paddle
            && x - RADIUS <= self.paddle + PADDLE_WIDTH
        {
            self.y = (HEIGHT - 16 - RADIUS) * UNIT;
            self.vy = -self.vy.abs();
            self.vx = ((x - self.paddle - PADDLE_WIDTH / 2) * UNIT / 12).clamp(-3 * UNIT, 3 * UNIT);
            if self.vx.abs() < UNIT / 2 {
                self.vx = UNIT / 2;
            }
        }
        for i in 0..BRICKS {
            if !self.bricks[i] {
                continue;
            }
            let bx = (i % BRICK_COLS) as i32 * 46 + 12;
            let by = (i / BRICK_COLS) as i32 * 20 + 24;
            if x + RADIUS >= bx && x - RADIUS < bx + 42 && y + RADIUS >= by && y - RADIUS < by + 16
            {
                self.bricks[i] = false;
                self.score += 10;
                if old_x + RADIUS <= bx || old_x - RADIUS >= bx + 42 {
                    self.vx = -self.vx;
                } else {
                    self.vy = -self.vy;
                }
                break;
            }
        }
        self.won = !self.bricks.iter().any(|v| *v);
        if y - RADIUS > HEIGHT {
            self.lives -= 1;
            self.lost = self.lives == 0;
            self.serving = !self.lost;
            self.x = (self.paddle + PADDLE_WIDTH / 2) * UNIT;
            self.y = (HEIGHT - 24) * UNIT;
            self.vx = 2 * UNIT;
            self.vy = -3 * UNIT;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paddle_walls_brick_win_and_lives() {
        let mut b = Board::default();
        b.move_paddle(-100);
        assert_eq!(b.paddle, 0);
        b.launch();
        b.x = 4 * UNIT;
        b.vx = -2 * UNIT;
        b.tick();
        assert!(b.vx > 0);
        b.x = (b.paddle + 20) * UNIT;
        b.y = (HEIGHT - 22) * UNIT;
        b.vy = 3 * UNIT;
        b.tick();
        assert!(b.vy < 0);
        b.bricks.fill(false);
        b.bricks[0] = true;
        b.x = 25 * UNIT;
        b.y = 44 * UNIT;
        b.vy = -3 * UNIT;
        b.tick();
        b.tick();
        assert!(b.won);
        assert_eq!(b.score, 10);
        let frozen = b.ball();
        b.tick();
        assert_eq!(b.ball(), frozen);
        let mut b = Board::default();
        for life in (0..3).rev() {
            b.launch();
            b.y = (HEIGHT + 8) * UNIT;
            b.vy = 3 * UNIT;
            b.tick();
            assert_eq!(b.lives, life);
        }
        assert!(b.lost);
        b.launch();
        assert!(!b.serving);
    }
}
